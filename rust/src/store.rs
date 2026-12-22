//! Read-only access to `provenance.db` and `.cas/`.

use std::path::{Path, PathBuf};

use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use sha2::Digest;

/// What the store knows about one artifact.
pub struct Lineage {
    pub kind: String,
    /// Successful steps that produced it.
    pub producers: i64,
    /// Failed steps upstream, as `step (exit N)`.
    pub failed: Vec<String>,
    /// The datasets it derives from.
    pub roots: Vec<String>,
}

pub struct Store {
    db: Connection,
    cas: PathBuf,
    pub algorithm: String,
}

type Result<T> = std::result::Result<T, String>;

fn text(error: rusqlite::Error) -> String {
    error.to_string()
}

impl Store {
    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join("provenance.db");
        let db = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(|_| format!("no provenance store at {}", path.display()))?;
        let algorithm: String = db
            .query_row("SELECT value FROM meta WHERE key = 'hash_algo'", [], |r| {
                r.get(0)
            })
            .map_err(text)?;
        if !matches!(algorithm.as_str(), "blake3" | "sha256") {
            return Err(format!("unknown hash algorithm '{algorithm}' in the store"));
        }
        Ok(Self {
            db,
            cas: root.join(".cas"),
            algorithm,
        })
    }

    /// Everything about one artifact, or `None` if the store lacks it.
    pub fn lineage(&self, hash: &str) -> Result<Option<Lineage>> {
        const UP: &str = "WITH RECURSIVE up(node) AS (
            SELECT unhex(?1) UNION SELECT e.src FROM up JOIN edges e ON e.dst = up.node) ";
        let Some(kind) = self
            .db
            .prepare_cached("SELECT kind FROM artifacts WHERE hash = unhex(?1)")
            .and_then(|mut q| q.query_row([hash], |r| r.get::<_, String>(0)).optional())
            .map_err(text)?
        else {
            return Ok(None);
        };
        let producers = self
            .db
            .prepare_cached(
                "SELECT count(*) FROM edges e JOIN executions x ON x.action_hash = e.src
                 WHERE e.dst = unhex(?1) AND e.kind = 'out' AND x.exit_code = 0",
            )
            .and_then(|mut q| q.query_row([hash], |r| r.get(0)))
            .map_err(text)?;
        let list = |sql: &str| -> Result<Vec<String>> {
            let mut query = self
                .db
                .prepare_cached(&format!("{UP}{sql}"))
                .map_err(text)?;
            let rows = query.query_map([hash], |r| r.get(0)).map_err(text)?;
            rows.collect::<rusqlite::Result<_>>().map_err(text)
        };
        Ok(Some(Lineage {
            kind,
            producers,
            failed: list(
                "SELECT x.step || ' (exit ' || x.exit_code || ')' FROM up
                 JOIN executions x ON x.action_hash = up.node
                 WHERE x.exit_code <> 0 ORDER BY x.action_hash",
            )?,
            roots: list(
                "SELECT lower(hex(a.hash)) FROM up JOIN artifacts a ON a.hash = up.node
                 WHERE a.kind = 'dataset' ORDER BY a.hash",
            )?,
        }))
    }

    /// The content hash a working path currently has, according to the store.
    pub fn current(&self, path: &str) -> Result<Option<String>> {
        self.db
            .prepare_cached("SELECT lower(hex(hash)) FROM refs WHERE name = ?1")
            .and_then(|mut q| q.query_row(params![path], |r| r.get(0)).optional())
            .map_err(text)
    }

    /// Datasets registered under a key.
    pub fn datasets(&self, key: &str) -> Result<Vec<String>> {
        self.strings(
            "SELECT lower(hex(r.hash)) FROM refs r JOIN artifacts a ON a.hash = r.hash
             WHERE r.key = ?1 AND a.kind = 'dataset' ORDER BY r.name",
            &[&key],
        )
    }

    pub fn dataset_keys(&self) -> Result<Vec<String>> {
        self.strings(
            "SELECT DISTINCT r.key FROM refs r JOIN artifacts a ON a.hash = r.hash
             WHERE a.kind = 'dataset' AND r.key IS NOT NULL ORDER BY r.key",
            &[],
        )
    }

    fn strings(&self, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Result<Vec<String>> {
        let mut query = self.db.prepare_cached(sql).map_err(text)?;
        let rows = query.query_map(args, |r| r.get(0)).map_err(text)?;
        rows.collect::<rusqlite::Result<_>>().map_err(text)
    }

    /// Where an object is stored.
    pub fn object(&self, hash: &str) -> PathBuf {
        self.cas.join("objects").join(&hash[..2]).join(hash)
    }

    /// Hash an object's actual bytes. `None` if the file is missing.
    pub fn rehash(&self, hash: &str) -> Result<Option<String>> {
        let bytes = match std::fs::read(self.object(hash)) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("could not read object {hash}: {e}")),
        };
        Ok(Some(if self.algorithm == "blake3" {
            blake3::hash(&bytes).to_hex().to_string()
        } else {
            sha2::Sha256::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect()
        }))
    }
}
