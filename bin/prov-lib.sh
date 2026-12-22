# prov-lib.sh: shared POSIX sh helpers for the prov-pdf tools.
# Source this file; do not execute it. Function names carry a 'p_' prefix and
# their working variables a '_' prefix, because POSIX sh has no 'local'.

PROV_HOME=${PROV_HOME:-$(cd "$(dirname "$0")/.." && pwd)}
PROV_DB=${PROV_DB:-provenance.db}
PROV_CAS=${PROV_CAS:-.cas}
PROV_SCHEMA=5
LC_ALL=C
TZ=UTC
export LC_ALL TZ PROV_DB PROV_CAS

p_die() {
  printf '%s: error: %s\n' "${0##*/}" "$*" >&2
  # Also a finding for verify-manuscript's report, unless this run already
  # recorded a more specific one.
  [ -n "${_p_found:-}" ] || p_finding error "${P_CHECK:-build}" "${P_KEY:-}" "${0##*/}: $*"
  exit 1
}

# p_finding SEVERITY CHECK KEY MESSAGE [EXPECTED [ACTUAL [DETAIL [HINT]]]]
# Records a finding for verify-manuscript's JSON report: a build-time check
# runs before verify, so it leaves its findings in PROV_FINDINGS (set by the
# Makefile to build/findings; nothing is written when it is unset). The
# columns are those of the report: severity, check, key, page (empty here),
# message, expected, actual, detail, hint.
p_finding() {
  [ -n "${PROV_FINDINGS:-}" ] || return 0
  mkdir -p "$PROV_FINDINGS" 2>/dev/null || return 0
  _p_found=1
  printf '%s\t%s\t%s\t\t%s\t%s\t%s\t%s\t%s\n' "$1" "$2" "$(_p_flat "$3")" "$(_p_flat "$4")" \
    "$(_p_flat "${5:-}")" "$(_p_flat "${6:-}")" "$(_p_flat "${7:-}")" "$(_p_flat "${8:-}")" \
    >> "$PROV_FINDINGS/${0##*/}.tsv"
}
# Tabs -> spaces, newlines -> RS (restored in the report). Most values have
# neither, and skip the tr process.
_p_flat() {
  case $1 in
    *"$_p_tab"*|*"$_p_nl"*) printf '%s' "$1" | tr '\t\n' ' \036' ;;
    *) printf '%s' "$1" ;;
  esac
}
_p_tab='	'
_p_nl='
'

p_log() { printf '%s: %s\n' "${0##*/}" "$*" >&2; }

# Run SQL against the store. Statements come from stdin or from the arguments.
p_sql() { sqlite3 -batch -bail -cmd '.timeout 15000' "$PROV_DB" "$@"; }

# Quote a string as an SQL literal.
p_q() {
  case $1 in
    *"'"*) printf "'%s'" "$(printf '%s' "$1" | sed "s/'/''/g")" ;;
    *) printf "'%s'" "$1" ;;
  esac
}

# The first 12 characters of $1 (a short digest), without a cut process.
p_short() { printf '%s' "${1%"${1#????????????}"}"; }

# Write a hex digest as an SQL BLOB literal.
p_x() { printf "X'%s'" "$1"; }

p_now() { date -u +%Y-%m-%dT%H:%M:%SZ; }

# Create the store on first use. The Makefile does this too; this covers the
# scripts when they are run on their own.
# One query reads the schema version and the hash algorithm (p_algo reuses
# it); a store without a meta table is created from schema/init.sql.
p_init() {
  command -v sqlite3 >/dev/null 2>&1 || p_die "sqlite3 not found in PATH"
  _m=$(sqlite3 -batch -cmd '.timeout 15000' "$PROV_DB" "SELECT coalesce((SELECT value FROM meta WHERE key='schema_version'), '')
    || '|' || coalesce((SELECT value FROM meta WHERE key='hash_algo'), '');" 2>/dev/null || echo '|')
  case $_m in
    '|'*)
      p_sql < "$PROV_HOME/schema/init.sql" >/dev/null
      _m="$(p_sql "SELECT value FROM meta WHERE key='schema_version';")|" ;;
  esac
  _sv=${_m%%|*}
  _p_meta_algo=${_m#*|}
  if [ "$_sv" = 2 ]; then
    # v2 -> v3: metrics gained optional unit and description columns.
    p_sql "BEGIN IMMEDIATE;
      ALTER TABLE metrics ADD COLUMN unit TEXT;
      ALTER TABLE metrics ADD COLUMN description TEXT;
      UPDATE meta SET value = '3' WHERE key = 'schema_version';
      COMMIT;" >/dev/null
    _sv=3
  fi
  if [ "$_sv" = 3 ]; then
    # v3 -> v4: metrics gained optional limits (bounds the value must meet).
    p_sql "BEGIN IMMEDIATE;
      ALTER TABLE metrics ADD COLUMN limits TEXT;
      UPDATE meta SET value = '4' WHERE key = 'schema_version';
      COMMIT;" >/dev/null
    _sv=4
  fi
  if [ "$_sv" = 4 ]; then
    # v4 -> v5: the lineage view no longer counts depth, so a loop ends.
    p_sql "BEGIN IMMEDIATE;
      DROP VIEW IF EXISTS v_lineage;
      $(sed -n '/^CREATE VIEW.* v_lineage /,/;$/p' "$PROV_HOME/schema/init.sql")
      UPDATE meta SET value = '5' WHERE key = 'schema_version';
      COMMIT;" >/dev/null
    _sv=5
  fi
  [ "$_sv" = "$PROV_SCHEMA" ] ||
    p_die "$PROV_DB uses schema v${_sv:-?}, this version needs v$PROV_SCHEMA; rebuild it with 'make distclean all'"
  mkdir -p "$PROV_CAS/objects" "$PROV_CAS/tmp"
}

# Choose the hash algorithm once per store (b3sum if present, otherwise
# SHA-256; PROV_HASH=blake3|sha256 overrides the choice for a new store),
# record it in meta, and refuse to continue later if its tool is missing.
p_algo() {
  [ -n "${PROV_ALGO:-}" ] && return 0
  if [ -n "${_p_meta_algo:-}" ]; then PROV_ALGO=$_p_meta_algo
  else PROV_ALGO=$(p_sql "SELECT value FROM meta WHERE key='hash_algo';"); fi
  if [ -z "$PROV_ALGO" ]; then
    _a=${PROV_HASH:-}
    if [ -z "$_a" ]; then
      if command -v b3sum >/dev/null 2>&1; then _a=blake3; else _a=sha256; fi
    fi
    case $_a in blake3|sha256) ;; *) p_die "PROV_HASH must be blake3 or sha256" ;; esac
    p_sql "INSERT OR IGNORE INTO meta(key, value) VALUES ('hash_algo', '$_a');"
    PROV_ALGO=$(p_sql "SELECT value FROM meta WHERE key='hash_algo';")
  fi
  case $PROV_ALGO in
    blake3)
      command -v b3sum >/dev/null 2>&1 ||
        p_die "this store uses BLAKE3 but 'b3sum' is not installed (apt/apk/brew install b3sum)"
      PROV_HASHCMD=b3sum ;;
    sha256)
      if command -v sha256sum >/dev/null 2>&1; then PROV_HASHCMD=sha256sum
      elif command -v shasum >/dev/null 2>&1; then PROV_HASHCMD='shasum -a 256'
      else p_die "this store uses SHA-256 but neither sha256sum nor shasum is installed"
      fi ;;
    *) p_die "unknown hash_algo '$PROV_ALGO' in $PROV_DB" ;;
  esac
  export PROV_ALGO
}

# Hash stdin and print the lowercase 64-hex digest.
p_hash() {
  _h=$($PROV_HASHCMD | cut -d' ' -f1)
  case $_h in
    *[!0-9a-f]*|'') p_die "hash tool produced unexpected output: '$_h'" ;;
  esac
  [ ${#_h} -eq 64 ] || p_die "expected a 256-bit digest, got '$_h'"
  printf '%s\n' "$_h"
}

p_hash_file() { p_hash < "$1"; }

# p_hash_files FILE...: the digest of each file, one per line in argument
# order, from a single run of the hash tool (one process instead of one per
# file). Fails unless every file gives a well-formed digest.
p_hash_files() {
  [ $# -gt 0 ] || return 0
  _p_hash_many "$PROV_HASHCMD" "$@"
}
# p_sha256_files FILE...: the same with SHA-256, whatever the store uses.
p_sha256_files() {
  [ $# -gt 0 ] || return 0
  if command -v sha256sum >/dev/null 2>&1; then _p_hash_many sha256sum "$@"
  elif command -v shasum >/dev/null 2>&1; then _p_hash_many 'shasum -a 256' "$@"
  else p_die "neither sha256sum nor shasum is installed"
  fi
}
_p_hash_many() {
  _hc=$1; shift
  _hn=$#
  # A name starting with '-' would read as an option; ./ keeps it a path.
  _hi=0
  for _hf in "$@"; do
    case $_hf in -*) _hf=./$_hf ;; esac
    [ "$_hi" -gt 0 ] || set --
    set -- "$@" "$_hf"
    _hi=$((_hi + 1))
    [ "$_hi" -lt "$_hn" ] || break
  done
  _ho=$($_hc "$@") || p_die "hashing failed: $*"
  printf '%s\n' "$_ho" | awk -v want="$_hn" '
    { h = $1; sub(/^\\/, "", h)
      if (length(h) != 64 || h ~ /[^0-9a-f]/) { bad = 1; exit }
      print h; n++ }
    END { if (bad || n != want) exit 1 }' || p_die "hash tool produced unexpected output for: $*"
}

# SHA-256 of a file, whatever the store's algorithm (used by the results lock,
# so a lock reads the same in BLAKE3 and SHA-256 stores).
p_sha256_file() {
  if command -v sha256sum >/dev/null 2>&1; then sha256sum < "$1" | cut -d' ' -f1
  elif command -v shasum >/dev/null 2>&1; then shasum -a 256 < "$1" | cut -d' ' -f1
  else p_die "neither sha256sum nor shasum is installed"
  fi
}

# Object path for a digest: .cas/objects/<2 hex>/<full hash>
p_obj() { printf '%s/objects/%s/%s' "$PROV_CAS" "${1%"${1#??}"}" "$1"; }

# Put a file into the CAS and print its digest.
# $2 = move: consume $1 (it must already be on the CAS filesystem); copy: leave $1 alone.
p_ingest() {
  _ih=$(p_hash_file "$1")
  _io=$(p_obj "$_ih")
  if [ -f "$_io" ]; then
    [ "$2" = move ] && rm -f "$1"
  else
    mkdir -p "${_io%/*}"
    if [ "$2" = move ]; then
      chmod 444 "$1"; mv -f "$1" "$_io"
    else
      _it=$(mktemp "$PROV_CAS/tmp/in.XXXXXX")
      cp "$1" "$_it"; chmod 444 "$_it"; mv -f "$_it" "$_io"
    fi
  fi
  printf '%s\n' "$_ih"
}

p_size() { wc -c < "$1" | tr -d ' '; }

# Point the working path $1 at the CAS object for digest $2 through a relative
# symlink, replaced atomically (ln to a temporary name, then mv).
p_link() {
  case $1 in */*) _ld=${1%/*} ;; *) _ld=. ;; esac
  [ -d "$_ld" ] || mkdir -p "$_ld"
  _lo=$(p_obj "$2")
  # One '..' per directory component of the link's own directory.
  _lr=$_lo _lp=$_ld
  while [ "$_lp" != . ] && [ -n "$_lp" ]; do
    _lr="../$_lr"
    case $_lp in */*) _lp=${_lp%/*} ;; *) _lp=. ;; esac
  done
  _lt="$_ld/.${1##*/}.lnk.$$"
  if [ -e "$_lt" ] || [ -L "$_lt" ]; then rm -f "$_lt"; fi
  ln -s "$_lr" "$_lt"
  mv -f "$_lt" "$1"
}

# p_limits VALUE LIMITS: check a metric value against its declared limits, a
# space-separated list of: int, >=N, >N, <=N, <N, [A,B], (A,B), [A,B), (A,]
# (an empty side is unbounded). Prints one line per problem, `syntax TOKEN`
# for a malformed limit or `fail TOKEN` for one the value breaks; prints
# nothing when the value is within every limit ('-' or empty means none).
p_limits() {
  awk -v v="$1" -v lim="$2" 'BEGIN {
    num = "^[-+]?([0-9]+[.]?[0-9]*|[.][0-9]+)([eE][-+]?[0-9]+)?$"
    isnum = (v ~ num); x = v + 0
    n = split(lim, t, /[ \t]+/)
    for (i = 1; i <= n; i++) {
      k = t[i]
      if (k == "" || k == "-") continue
      if (k == "int") { if (!isnum || v !~ /^[-+]?[0-9]+$/) print "fail " k; continue }
      if (k ~ /^(>=|<=|>|<)/) {
        op = substr(k, 1, (substr(k, 2, 1) == "=") ? 2 : 1); b = substr(k, length(op) + 1)
        if (b !~ num) { print "syntax " k; continue }
        b += 0
        ok = isnum && ((op == ">=" && x >= b) || (op == ">" && x > b) || (op == "<=" && x <= b) || (op == "<" && x < b))
        if (!ok) print "fail " k
        continue
      }
      if (k ~ /^[[(][^,]*,[^,]*[])]$/) {
        lo = substr(k, 2); sub(/,.*/, "", lo); hi = k; sub(/^[^,]*,/, "", hi); hi = substr(hi, 1, length(hi) - 1)
        if ((lo != "" && lo !~ num) || (hi != "" && hi !~ num)) { print "syntax " k; continue }
        ok = isnum
        if (ok && lo != "") ok = (substr(k, 1, 1) == "[") ? x >= lo + 0 : x > lo + 0
        if (ok && hi != "") ok = (substr(k, length(k), 1) == "]") ? x <= hi + 0 : x < hi + 0
        if (!ok) print "fail " k
        continue
      }
      print "syntax " k
    }
  }'
}

# p_nearest KEY CANDIDATES: the candidate (one per line) closest to KEY by
# edit distance, if it is close enough to be a likely typo (at most 2 edits,
# or a third of KEY's length); prints nothing otherwise. Ties go to the first
# in sorted order. The same rule as _nearest in manuscript/prov.typ.
p_nearest() {
  printf '%s\n' "$2" | LC_ALL=C sort -u | awk -v key="$1" '
    function lev(a, b,   la, lb, i, j, c, prev, cur, x, y, z) {
      la = length(a); lb = length(b)
      for (j = 0; j <= lb; j++) prev[j] = j
      for (i = 1; i <= la; i++) {
        cur[0] = i
        for (j = 1; j <= lb; j++) {
          c = (substr(a, i, 1) == substr(b, j, 1)) ? 0 : 1
          x = prev[j] + 1; y = cur[j - 1] + 1; z = prev[j - 1] + c
          cur[j] = (x < y ? (x < z ? x : z) : (y < z ? y : z))
        }
        for (j = 0; j <= lb; j++) prev[j] = cur[j]
      }
      return prev[lb]
    }
    NF { d = lev(tolower(key), tolower($0)); if (best == "" || d < bd) { best = $0; bd = d } }
    END {
      lim = int(length(key) / 3); if (lim < 2) lim = 2
      if (best != "" && bd <= lim) print best
    }'
}
