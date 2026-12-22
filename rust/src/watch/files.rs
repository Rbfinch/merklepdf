//! Which files a draft depends on, and whether their contents changed.
//!
//! Folders are watched rather than files, because many editors save by putting
//! a new file in the old one's place. A notification only says that it is worth
//! looking: what counts as a change is decided by content.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use notify::event::{AccessKind, AccessMode, ModifyKind};
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher as _};
use sha2::{Digest, Sha256};

/// The SHA-256 of each file, or `None` for one that is missing.
pub type Hashes = BTreeMap<String, Option<String>>;

/// The size and times of a file, which tell that it needs no new look.
type Stamp = (u64, SystemTime);

#[derive(Default)]
pub struct Contents {
    known: BTreeMap<String, (Stamp, String)>,
}

impl Contents {
    pub fn look<'p>(&mut self, paths: impl IntoIterator<Item = &'p String>) -> Hashes {
        paths
            .into_iter()
            .map(|path| (path.clone(), self.hash(path)))
            .collect()
    }

    fn hash(&mut self, path: &str) -> Option<String> {
        let stamp = |file: &fs::Metadata| Some((file.len(), file.modified().ok()?));
        let mut file = File::open(path).ok()?;
        let before = file.metadata().ok().filter(fs::Metadata::is_file)?;
        let before = stamp(&before);
        if let (Some(stamp), Some((known, hash))) = (before, self.known.get(path))
            && stamp == *known
        {
            return Some(hash.clone());
        }
        self.known.remove(path);
        let mut hasher = Sha256::new();
        std::io::copy(&mut file, &mut hasher).ok()?;
        let hash: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        // A file that changed a moment ago can change again and keep its time.
        if let Some(stamp) = before
            && stamp.1.elapsed().is_ok_and(|age| age > SETTLED)
        {
            self.known.insert(path.into(), (stamp, hash.clone()));
        }
        Some(hash)
    }
}

const SETTLED: Duration = Duration::from_secs(1);

pub struct Watcher {
    watcher: RecommendedWatcher,
    root: PathBuf,
    /// The folders being watched, by their real paths.
    folders: BTreeSet<PathBuf>,
    /// The files that matter, by their real paths.
    names: HashSet<PathBuf>,
    /// Folders in which every file matters.
    whole: Vec<PathBuf>,
}

impl Watcher {
    pub fn new(handler: impl notify::EventHandler) -> Result<Self, String> {
        Ok(Self {
            watcher: notify::recommended_watcher(handler)
                .map_err(|e| format!("could not watch files: {e}"))?,
            root: fs::canonicalize(".").map_err(|e| format!("could not find this folder: {e}"))?,
            folders: BTreeSet::new(),
            names: HashSet::new(),
            whole: Vec::new(),
        })
    }

    /// Watch these files, and every file in the `whole` folders.
    pub fn update<'p>(
        &mut self,
        files: impl IntoIterator<Item = &'p String>,
        whole: impl IntoIterator<Item = &'static str>,
    ) -> Result<(), String> {
        let mut folders = BTreeSet::from([self.root.clone()]);
        self.names.clear();
        for file in files {
            let path = self.root.join(file);
            let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
                continue;
            };
            match fs::canonicalize(folder) {
                Ok(real) => {
                    self.names.insert(real.join(name));
                    folders.insert(real);
                }
                Err(_) => {
                    // Its folder is missing: wait for that to appear.
                    folders.extend(folder.ancestors().find_map(|up| fs::canonicalize(up).ok()));
                    self.names.insert(path.clone());
                }
            }
            // The file may be a link to one elsewhere.
            if let Ok(real) = fs::canonicalize(&path)
                && self.names.insert(real.clone())
            {
                folders.extend(real.parent().map(Path::to_path_buf));
            }
        }
        self.whole.clear();
        for folder in whole {
            let path = self.root.join(folder);
            match fs::canonicalize(&path) {
                Ok(real) => {
                    folders_under(&real, &mut folders);
                    self.whole.push(real);
                }
                Err(_) => _ = self.names.insert(path),
            }
        }
        for gone in self.folders.difference(&folders) {
            let _ = self.watcher.unwatch(gone);
        }
        self.folders.retain(|folder| folders.contains(folder));
        for new in folders {
            if self.folders.contains(&new) {
                continue;
            }
            match self.watcher.watch(&new, RecursiveMode::NonRecursive) {
                Ok(()) => _ = self.folders.insert(new),
                // It was removed just now; the next look finds out.
                Err(_) if !new.exists() => {}
                Err(e) => return Err(format!("could not watch {}: {e}", new.display())),
            }
        }
        Ok(())
    }

    /// Whether an event may have changed a file that matters.
    pub fn matters(&mut self, event: &Event) -> bool {
        if event.need_rescan() {
            return true;
        }
        match event.kind {
            EventKind::Access(AccessKind::Close(AccessMode::Write)) => {}
            // Reading a file, which checking does all the time.
            EventKind::Access(_) | EventKind::Modify(ModifyKind::Metadata(_)) => return false,
            _ => {}
        }
        let mut matters = false;
        for path in &event.paths {
            // A watched folder that was moved or replaced has to be watched anew.
            if !matches!(event.kind, EventKind::Access(_)) && *path != self.root {
                let moved = self.folders.iter().filter(|f| f.starts_with(path));
                let moved: Vec<PathBuf> = moved.cloned().collect();
                for folder in moved {
                    let _ = self.watcher.unwatch(&folder);
                    self.folders.remove(&folder);
                }
            }
            matters |= self.names.iter().any(|name| name.starts_with(path))
                || !temporary(path) && self.whole.iter().any(|folder| path.starts_with(folder));
        }
        matters
    }
}

/// Files that editors keep beside the real one.
pub fn temporary(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.starts_with(['.', '#']) || name.ends_with('~')
}

fn folders_under(folder: &Path, folders: &mut BTreeSet<PathBuf>) {
    if !folders.insert(folder.into()) {
        return;
    }
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            folders_under(&entry.path(), folders);
        }
    }
}
