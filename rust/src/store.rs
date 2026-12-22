//! The provenance store: `provenance.db` and the objects in `.cas/`.
//!
//! The shell scripts use the same store, so the schema, the object layout and
//! the locking rules are shared with `bin/prov-lib.sh`.

use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use rusqlite::{
    Connection, OpenFlags, OptionalExtension, Transaction, TransactionBehavior, params,
};
use sha2::Digest;

/// A copy of `schema/init.sql` (see the tests).
pub const SCHEMA: &str = include_str!("../schema.sql");
const VERSION: &str = "4";
/// How long to wait for another writer, as the shell version does.
const WAIT: Duration = Duration::from_secs(15);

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
        match File::open(self.object(hash)) {
            Ok(file) => self
                .digest(file, std::io::sink())
                .map(|(hash, _)| Some(hash))
                .map_err(|e| format!("could not read object {hash}: {e}")),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("could not read object {hash}: {e}")),
        }
    }

    /// Open a store for writing. Creates it on first use and brings an older
    /// one up to date.
    pub fn open_or_create(db: &Path, cas: &Path) -> Result<Self> {
        let name = db.display();
        let mut conn = Connection::open(db).map_err(|e| format!("could not open {name}: {e}"))?;
        conn.busy_timeout(WAIT).map_err(text)?;
        if version(&conn).is_empty() {
            create(&conn).map_err(|e| format!("could not create {name}: {e}"))?;
        }
        migrate(&mut conn).map_err(|e| format!("could not update {name}: {e}"))?;
        let found = version(&conn);
        if found != VERSION {
            let found = if found.is_empty() { "?" } else { &found };
            return Err(format!(
                "{name} uses schema v{found}, this version needs v{VERSION}; \
                 rebuild it with 'make distclean all'"
            ));
        }
        let algorithm = choose_algorithm(&conn, &name.to_string())?;
        for dir in ["objects", "tmp"] {
            let dir = cas.join(dir);
            fs::create_dir_all(&dir)
                .map_err(|e| format!("could not create {}: {e}", dir.display()))?;
        }
        Ok(Self {
            db: conn,
            cas: cas.into(),
            algorithm,
        })
    }

    /// Start a transaction that holds the write lock from the beginning.
    pub fn begin(&mut self) -> Result<Transaction<'_>> {
        self.db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(text)
    }

    /// The time now, as the store records it.
    pub fn now(&self) -> Result<String> {
        self.db
            .query_row("SELECT strftime('%Y-%m-%dT%H:%M:%SZ', 'now')", [], |r| {
                r.get(0)
            })
            .map_err(text)
    }

    /// The outputs of an action that succeeded, in order.
    pub fn outputs_of(&self, action: &str) -> Result<Vec<String>> {
        self.strings(
            "SELECT lower(hex(e.dst)) FROM edges e
             JOIN executions x ON x.action_hash = e.src AND x.exit_code = 0
             WHERE e.src = unhex(?1) AND e.kind = 'out' ORDER BY e.ord",
            &[&action],
        )
    }

    /// All that the manifest says about a working path, as rows of text: its
    /// reference, the step that made it, that step's inputs and the roots.
    pub fn manifest_rows(&self, path: &str) -> Result<Vec<String>> {
        self.strings(
            "SELECT 'ref ' || r.key || ' ' || hex(r.hash) || ' ' || coalesce(hex(r.action_hash), '')
                    || ' ' || a.media_type || ' ' || a.kind || ' ' || coalesce(x.step, '')
             FROM refs r JOIN artifacts a ON a.hash = r.hash
             LEFT JOIN executions x ON x.action_hash = r.action_hash WHERE r.name = ?1
             UNION SELECT 'in ' || e.label FROM refs r
             JOIN edges e ON e.dst = r.action_hash AND e.kind = 'in' WHERE r.name = ?1
             UNION SELECT 'root ' || hex(v.root) FROM refs r
             JOIN v_roots v ON v.hash = r.hash WHERE r.name = ?1
             ORDER BY 1",
            &[&path],
        )
    }

    /// Hash a string with the store's algorithm.
    pub fn hash_text(&self, text: &str) -> String {
        let mut hasher = Hasher::new(&self.algorithm);
        hasher.update(text.as_bytes());
        hasher.finish()
    }

    /// Hash a file's contents.
    pub fn hash_file(&self, path: &Path) -> std::io::Result<String> {
        self.digest(File::open(path)?, std::io::sink())
            .map(|(hash, _)| hash)
    }

    /// Copy `from` to `to`, returning the hash and size of what was copied.
    fn digest(&self, mut from: impl Read, mut to: impl Write) -> std::io::Result<(String, u64)> {
        let mut hasher = Hasher::new(&self.algorithm);
        let mut buffer = vec![0; 1 << 17];
        let mut size = 0;
        loop {
            let n = match from.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            hasher.update(&buffer[..n]);
            to.write_all(&buffer[..n])?;
            size += n as u64;
        }
        Ok((hasher.finish(), size))
    }

    /// Store a copy of a file. Returns its hash and size, which always
    /// describe the stored object, even if the file changes meanwhile.
    pub fn ingest_copy(&self, path: &Path) -> std::io::Result<(String, u64)> {
        let (hash, size) = self.digest(File::open(path)?, std::io::sink())?;
        if self.object(&hash).is_file() {
            return Ok((hash, size));
        }
        let temporary = self.temporary("in");
        let result = File::create_new(&temporary)
            .and_then(|to| self.digest(File::open(path)?, to))
            .and_then(|(hash, size)| {
                self.adopt(&temporary, &hash)?;
                Ok((hash, size))
            });
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }

    /// Move a file that is already under `.cas/tmp` into the store.
    pub fn ingest_move(&self, path: &Path) -> std::io::Result<(String, u64)> {
        // A tool may leave a link to a file elsewhere: store what it points at.
        if fs::symlink_metadata(path)?.is_symlink() {
            return self.ingest_copy(path);
        }
        let (hash, size) = self.digest(File::open(path)?, std::io::sink())?;
        self.adopt(path, &hash)?;
        Ok((hash, size))
    }

    /// Give a finished temporary file its place, read-only.
    fn adopt(&self, temporary: &Path, hash: &str) -> std::io::Result<()> {
        let object = self.object(hash);
        if object.is_file() {
            return fs::remove_file(temporary);
        }
        fs::create_dir_all(object.parent().expect("objects have a directory"))?;
        fs::set_permissions(temporary, fs::Permissions::from_mode(0o444))?;
        fs::rename(temporary, object)
    }

    /// A new name under `.cas/tmp`, on the same file system as the objects.
    fn temporary(&self, prefix: &str) -> PathBuf {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let count = COUNT.fetch_add(1, Ordering::Relaxed);
        // The time keeps names apart when process numbers are reused, as they
        // are between containers that share a directory.
        let time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        self.cas
            .join("tmp")
            .join(format!("{prefix}.{}-{count}-{time:x}", std::process::id()))
    }

    /// A new, empty directory for a step's temporary outputs.
    pub fn run_dir(&self) -> std::io::Result<PathBuf> {
        let dir = self.temporary("run");
        fs::create_dir(&dir)?;
        Ok(dir)
    }

    /// Point a working path at an object, replacing what was there in one step.
    pub fn link(&self, path: &str, hash: &str) -> std::io::Result<()> {
        let path = Path::new(path);
        let name = path.file_name().ok_or(std::io::ErrorKind::InvalidInput)?;
        let dir = path.parent().unwrap_or(Path::new(""));
        if !dir.as_os_str().is_empty() {
            fs::create_dir_all(dir)?;
        }
        let object = self.object(hash);
        let plain = |c| matches!(c, Component::Normal(_) | Component::CurDir);
        let target = if object.is_absolute() {
            object
        } else if dir.components().all(plain) {
            // One '..' per directory between here and the link.
            let depth = dir
                .components()
                .filter(|c| matches!(c, Component::Normal(_)))
                .count();
            PathBuf::from("../".repeat(depth) + &object.to_string_lossy())
        } else {
            std::env::current_dir()?.join(object)
        };
        let temporary = dir.join(format!(
            ".{}.lnk.{}",
            name.to_string_lossy(),
            std::process::id()
        ));
        match fs::remove_file(&temporary) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        symlink(target, &temporary)?;
        fs::rename(&temporary, path)
    }
}

/// The schema version, or nothing for a database without one.
fn version(db: &Connection) -> String {
    db.query_row(
        "SELECT value FROM meta WHERE key = 'schema_version'",
        [],
        |r| r.get(0),
    )
    .unwrap_or_default()
}

/// Several processes may create the store at once. Switching to WAL mode can
/// report "busy" without waiting, so try again until the time is up.
fn create(db: &Connection) -> rusqlite::Result<()> {
    let start = std::time::Instant::now();
    loop {
        match db.execute_batch(SCHEMA) {
            Err(e)
                if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy)
                    && start.elapsed() < WAIT =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            result => return result,
        }
    }
}

/// Bring a v2 or v3 store to v4. The version is read again under the write
/// lock, so that two processes cannot both apply a change.
fn migrate(db: &mut Connection) -> rusqlite::Result<()> {
    if !matches!(version(db).as_str(), "2" | "3") {
        return Ok(());
    }
    let change = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if version(&change) == "2" {
        change.execute_batch(
            "ALTER TABLE metrics ADD COLUMN unit TEXT;
             ALTER TABLE metrics ADD COLUMN description TEXT;
             UPDATE meta SET value = '3' WHERE key = 'schema_version';",
        )?;
    }
    if version(&change) == "3" {
        change.execute_batch(
            "ALTER TABLE metrics ADD COLUMN limits TEXT;
             UPDATE meta SET value = '4' WHERE key = 'schema_version';",
        )?;
    }
    change.commit()
}

/// The store's hash algorithm, chosen once. While the shell scripts share the
/// store, a new one uses BLAKE3 only where they can too (`b3sum` installed).
fn choose_algorithm(db: &Connection, name: &str) -> Result<String> {
    let read = || {
        db.query_row("SELECT value FROM meta WHERE key = 'hash_algo'", [], |r| {
            r.get::<_, String>(0)
        })
        .optional()
        .map_err(text)
    };
    let algorithm = match read()? {
        Some(algorithm) => algorithm,
        None => {
            let wanted = std::env::var("PROV_HASH").unwrap_or_default();
            let wanted = match wanted.as_str() {
                "blake3" | "sha256" => wanted.as_str(),
                "" if on_path("b3sum") => "blake3",
                "" => "sha256",
                _ => return Err("PROV_HASH must be blake3 or sha256".into()),
            };
            db.execute(
                "INSERT OR IGNORE INTO meta(key, value) VALUES ('hash_algo', ?1)",
                [wanted],
            )
            .map_err(text)?;
            read()?.unwrap_or_default()
        }
    };
    match algorithm.as_str() {
        "blake3" | "sha256" => Ok(algorithm),
        _ => Err(format!("unknown hash_algo '{algorithm}' in {name}")),
    }
}

fn on_path(tool: &str) -> bool {
    let executable = |path: PathBuf| {
        fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|dir| executable(dir.join(tool))))
}

enum Hasher {
    Blake3(Box<blake3::Hasher>),
    Sha256(sha2::Sha256),
}

impl Hasher {
    fn new(algorithm: &str) -> Self {
        match algorithm {
            "blake3" => Self::Blake3(Box::new(blake3::Hasher::new())),
            _ => Self::Sha256(sha2::Sha256::new()),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Blake3(hasher) => {
                hasher.update(bytes);
            }
            Self::Sha256(hasher) => hasher.update(bytes),
        }
    }

    fn finish(self) -> String {
        match self {
            Self::Blake3(hasher) => hasher.finalize().to_hex().to_string(),
            Self::Sha256(hasher) => hasher
                .finalize()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        }
    }
}
