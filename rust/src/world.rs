//! The Typst [`World`]: project files, pinned fonts and `sys.inputs`.
//!
//! It mirrors the options that the paper's steps give the `typst` command: a root, no
//! system fonts, one font directory, a fixed creation time and the
//! `claim-marks` input. Typst packages are read from where the `typst` command
//! keeps them, but nothing is downloaded.

use std::collections::BTreeSet;
use std::path::PathBuf;

use typst::diag::{FileError, FileResult};
use typst::foundations::{Bytes, Datetime, Dict, Duration, IntoValue};
use typst::syntax::{FileId, RootedPath, Source, VirtualPath, VirtualRoot};
use typst::text::{Font, FontBook};
use typst::utils::LazyHash;
use typst::{Feature, Library, LibraryExt, World};
use typst_kit::datetime::Time;
use typst_kit::diagnostics::DiagnosticWorld;
use typst_kit::files::{FileLoader, FileStore, FsRoot};
use typst_kit::fonts::{self, FontStore};
use typst_kit::packages::FsPackages;

/// What a document is compiled with.
#[derive(Debug, Clone)]
pub struct Options {
    /// The project root (`typst --root`).
    pub root: PathBuf,
    /// The document, relative to the root.
    pub document: String,
    /// A directory of extra fonts (`typst --font-path`).
    pub font_dir: Option<PathBuf>,
    /// Show a tick after each claim (`--claim-marks`).
    pub claim_marks: bool,
    /// The checks that are relaxed, as the paper shows them. Empty for none.
    pub relaxed: String,
    /// The state of its signatures, as the paper is told. Empty without a list.
    pub signed: String,
    /// Mark every page as an unverified preview (`mpdf watch`).
    pub preview: bool,
}

/// Reads project files only. `draft` can replace the main document in memory.
struct ProjectFiles {
    root: FsRoot,
    /// Where Typst keeps packages.
    packages: Vec<FsPackages>,
    draft: Option<(FileId, Bytes)>,
}

impl FileLoader for ProjectFiles {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        if let Some((_, text)) = self.draft.as_ref().filter(|(draft, _)| *draft == id) {
            return Ok(text.clone());
        }
        match id.root() {
            VirtualRoot::Project => self.root.load(id.vpath()),
            VirtualRoot::Package(package) => {
                let mut places = self.packages.iter();
                let root = places.find_map(|place| place.obtain(package));
                let missing = || {
                    let message = format!(
                        "the Typst package {package} is not on this computer yet; \
                         run mpdf verify once to download it"
                    );
                    FileError::Other(Some(message.into()))
                };
                root.ok_or_else(missing)?.load(id.vpath())
            }
        }
    }
}

/// A project that can be compiled repeatedly. Fonts and unchanged files stay
/// in memory between compiles.
pub struct ProjectWorld {
    library: LazyHash<Library>,
    fonts: FontStore,
    files: FileStore<ProjectFiles>,
    main: FileId,
    time: Time,
}

impl ProjectWorld {
    pub fn new(options: &Options) -> Result<Self, String> {
        let mut inputs = Dict::new();
        let marks = if options.claim_marks { "on" } else { "off" };
        inputs.insert("claim-marks".into(), marks.into_value());
        if !options.relaxed.is_empty() {
            inputs.insert("relaxed".into(), options.relaxed.clone().into_value());
        }
        if !options.signed.is_empty() {
            inputs.insert("signed".into(), options.signed.clone().into_value());
        }
        if options.preview {
            inputs.insert("preview".into(), "on".into_value());
        }
        let library = Library::builder()
            .with_inputs(inputs)
            .with_features([Feature::Html].into_iter().collect())
            .build();

        // The order matters where two fonts match equally well.
        let mut fonts = FontStore::new();
        fonts.extend(fonts::embedded());
        if let Some(dir) = &options.font_dir {
            fonts.extend(fonts::scan(dir));
        }

        let path = VirtualPath::new(&options.document).map_err(|e| format!("{e:?}"))?;
        Ok(Self {
            library: LazyHash::new(library),
            fonts,
            files: FileStore::new(ProjectFiles {
                root: FsRoot::new(options.root.clone()),
                packages: package_folders(),
                draft: None,
            }),
            main: RootedPath::new(VirtualRoot::Project, path).intern(),
            time: Time::fixed_timestamp(0).map_err(|e| e.to_string())?,
        })
    }

    /// The document's source.
    pub fn document(&self) -> Result<Source, String> {
        self.files.source(self.main).map_err(|e| e.to_string())
    }

    /// Forget file contents, so the next compile sees edits on disk.
    pub fn reset(&mut self) {
        self.files.reset();
    }

    /// The project files read since the last `reset`, relative to the root.
    /// Files that were asked for but are missing are included.
    pub fn files_read(&mut self) -> BTreeSet<String> {
        let (_, files) = self.files.dependencies();
        files
            .filter(|id| matches!(id.root(), VirtualRoot::Project))
            .map(|id| id.vpath().get_without_slash().into())
            .collect()
    }

    /// Use `text` as the document instead of the file on disk, as an editor
    /// with unsaved changes would.
    pub fn set_draft(&mut self, text: String) {
        self.files.loader_mut().draft = Some((self.main, Bytes::from_string(text)));
        self.reset();
    }
}

/// The folders of the `typst` command: the user's own packages, then those it
/// downloaded.
fn package_folders() -> Vec<FsPackages> {
    let set = |name: &str| {
        let value = std::env::var_os(name).filter(|value| !value.is_empty());
        value.map(PathBuf::from)
    };
    let folder = |given: &str, xdg: &str, linux: &str, mac: &str| {
        let system = || {
            let home = || set("HOME");
            let base = if cfg!(target_os = "macos") {
                home()?.join(mac)
            } else {
                let xdg = set(xdg).filter(|path| path.is_absolute());
                xdg.or_else(|| Some(home()?.join(linux)))?
            };
            Some(base.join("typst/packages"))
        };
        set(given).or_else(system).map(FsPackages::new)
    };
    [
        folder(
            "TYPST_PACKAGE_PATH",
            "XDG_DATA_HOME",
            ".local/share",
            "Library/Application Support",
        ),
        folder(
            "TYPST_PACKAGE_CACHE_PATH",
            "XDG_CACHE_HOME",
            ".cache",
            "Library/Caches",
        ),
    ]
    .into_iter()
    .flatten()
    .collect()
}

impl World for ProjectWorld {
    fn library(&self) -> &LazyHash<Library> {
        &self.library
    }
    fn book(&self) -> &LazyHash<FontBook> {
        self.fonts.book()
    }
    fn main(&self) -> FileId {
        self.main
    }
    fn source(&self, id: FileId) -> FileResult<Source> {
        self.files.source(id)
    }
    fn file(&self, id: FileId) -> FileResult<Bytes> {
        self.files.file(id)
    }
    fn font(&self, index: usize) -> Option<Font> {
        self.fonts.font(index)
    }
    fn today(&self, offset: Option<Duration>) -> Option<Datetime> {
        self.time.today(offset)
    }
}

impl DiagnosticWorld for ProjectWorld {
    fn name(&self, id: FileId) -> String {
        id.vpath().get_without_slash().into()
    }
}
