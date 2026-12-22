//! The Typst [`World`]: project files, pinned fonts and `sys.inputs`.
//!
//! It mirrors the flags the Makefile gives the `typst` command: a root, no
//! system fonts, one font directory, a fixed creation time and the
//! `claim-marks` input. Typst packages are refused, so nothing is downloaded.

use std::path::{Path, PathBuf};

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

/// What a document is compiled with.
#[derive(Debug, Clone)]
pub struct Options {
    /// The project root (`typst --root`).
    pub root: PathBuf,
    /// The document, relative to the root.
    pub document: String,
    /// A directory of extra fonts (`typst --font-path`).
    pub font_dir: Option<PathBuf>,
    /// Show a tick after each claim (`make CLAIM_MARKS=on`).
    pub claim_marks: bool,
}

/// Reads project files only. `draft` can replace the main document in memory.
struct ProjectFiles {
    root: FsRoot,
    draft: Option<(FileId, Bytes)>,
}

impl FileLoader for ProjectFiles {
    fn load(&self, id: FileId) -> FileResult<Bytes> {
        if let Some((_, text)) = self.draft.as_ref().filter(|(draft, _)| *draft == id) {
            return Ok(text.clone());
        }
        match id.root() {
            VirtualRoot::Project => self.root.load(id.vpath()),
            VirtualRoot::Package(_) => Err(FileError::Other(Some(
                "Typst packages are not available in this trial".into(),
            ))),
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

    /// Use `text` as the document instead of the file on disk, as an editor
    /// with unsaved changes would.
    pub fn set_draft(&mut self, text: String) {
        self.files.loader_mut().draft = Some((self.main, Bytes::from_string(text)));
        self.reset();
    }

    /// The font directory the Makefile would choose under `root`.
    pub fn default_font_dir(root: &Path) -> Option<PathBuf> {
        let mut pinned: Vec<PathBuf> = std::fs::read_dir(root.join(".toolchain/fonts"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.file_name()
                    .is_some_and(|name| name.to_string_lossy().starts_with("dejavu"))
            })
            .collect();
        pinned.sort();
        let system = [
            "/usr/share/fonts/truetype/dejavu",
            "/usr/share/fonts/dejavu",
            "/usr/share/fonts/TTF",
            "/usr/share/fonts/truetype",
            "/usr/local/share/fonts",
            "/opt/homebrew/share/fonts",
            "/Library/Fonts",
        ];
        pinned
            .into_iter()
            .chain(system.into_iter().map(PathBuf::from))
            .find(|dir| dir.join("DejaVuSans.ttf").is_file())
    }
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
