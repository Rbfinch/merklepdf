-- Provenance PDF: single-file provenance store.
--
-- Every hash is a raw 32-byte BLOB (BLAKE3 or SHA-256, pinned per store in
-- meta.hash_algo). Write them as X'<64 hex>' literals and read them back
-- with lower(hex(col)). This script is idempotent: running it again on an
-- existing store changes nothing.

PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

-- Store-wide settings: hash_algo ('blake3' | 'sha256'), schema_version.
CREATE TABLE IF NOT EXISTS meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
) WITHOUT ROWID;

INSERT OR IGNORE INTO meta (key, value) VALUES ('schema_version', '5');

-- Immutable content-addressed blobs. kind is how the blob entered the DAG:
--   dataset : a registered raw input (a lineage root)
--   source  : code or configuration consumed by a step (SQL, gnuplot, Typst)
--   derived : produced by an execution
CREATE TABLE IF NOT EXISTS artifacts (
  hash       BLOB PRIMARY KEY CHECK (length(hash) = 32),
  size       INTEGER NOT NULL,
  media_type TEXT NOT NULL,
  kind       TEXT NOT NULL CHECK (kind IN ('dataset', 'source', 'derived'))
) WITHOUT ROWID;

-- One node per distinct action (step + argv + input hashes + params).
-- The timestamps are informational and never flow into an output.
CREATE TABLE IF NOT EXISTS executions (
  action_hash BLOB PRIMARY KEY CHECK (length(action_hash) = 32),
  step        TEXT NOT NULL,
  tool        TEXT NOT NULL,
  command     TEXT NOT NULL,
  exit_code   INTEGER NOT NULL,
  output_hash BLOB,
  started_at  TEXT NOT NULL,
  ended_at    TEXT NOT NULL
) WITHOUT ROWID;

-- Directed edges between artifacts and executions:
--   kind 'in'  : artifact  -> execution (src = artifact hash, dst = action hash)
--   kind 'out' : execution -> artifact  (src = action hash,   dst = artifact hash)
-- label is the working path the blob was seen under; ord is the input or
-- output position. ord is part of the key, so a step can produce the same
-- bytes in two of its outputs.
CREATE TABLE IF NOT EXISTS edges (
  src   BLOB NOT NULL,
  dst   BLOB NOT NULL,
  kind  TEXT NOT NULL CHECK (kind IN ('in', 'out')),
  ord   INTEGER NOT NULL DEFAULT 0,
  label TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (src, dst, kind, ord)
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS edges_dst ON edges (dst, kind);

-- Execution parameters (tool versions, etc.). They are part of the action hash.
CREATE TABLE IF NOT EXISTS params (
  action_hash BLOB NOT NULL,
  name        TEXT NOT NULL,
  value       TEXT NOT NULL,
  PRIMARY KEY (action_hash, name)
) WITHOUT ROWID;

-- Mutable pointers, like git refs: a working path in build/ maps to its current
-- blob. key is the optional logical name published in build/provenance.json.
CREATE TABLE IF NOT EXISTS refs (
  name        TEXT PRIMARY KEY,
  key         TEXT,
  hash        BLOB NOT NULL,
  action_hash BLOB
) WITHOUT ROWID;

CREATE INDEX IF NOT EXISTS refs_key ON refs (key);

-- Scalar values the manuscript cites inline, each tied to the blob it was
-- read from and to that blob's logical key (source). unit, description and
-- limits are optional (NULL when the metrics table leaves them out). limits
-- holds the bounds the value must meet (see p_limits in bin/prov-lib.sh).
CREATE TABLE IF NOT EXISTS metrics (
  key           TEXT PRIMARY KEY,
  value         TEXT NOT NULL,
  artifact_hash BLOB NOT NULL,
  source        TEXT NOT NULL,
  unit          TEXT,
  description   TEXT,
  limits        TEXT
) WITHOUT ROWID;

-- Transitive closure upwards: every node (artifact or execution) reachable
-- from an artifact by following edges backwards, including the artifact itself.
-- A step whose output is identical to an input makes a loop here. UNION drops
-- rows already seen, so the search ends as long as no column counts the steps.
CREATE VIEW IF NOT EXISTS v_lineage AS
WITH RECURSIVE up (node, ancestor) AS (
  SELECT hash, hash FROM artifacts
  UNION
  SELECT up.node, e.src
  FROM up JOIN edges e ON e.dst = up.ancestor
)
SELECT node, ancestor FROM up;

-- Dataset roots of every artifact.
CREATE VIEW IF NOT EXISTS v_roots AS
SELECT l.node AS hash, l.ancestor AS root
FROM v_lineage l
JOIN artifacts a ON a.hash = l.ancestor
WHERE a.kind = 'dataset';

-- Executions upstream of every artifact (used to assert exit_code = 0).
CREATE VIEW IF NOT EXISTS v_upstream_exec AS
SELECT l.node AS hash, x.action_hash, x.step, x.exit_code
FROM v_lineage l
JOIN executions x ON x.action_hash = l.ancestor;
