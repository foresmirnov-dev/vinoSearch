//! What a filter can ask of a file, and how each is decided.

use crate::config::{DEFAULT_IMAGE_EXTENSIONS, VIDEO_EXTENSIONS};
use crate::extract;
use crate::index::{Kind, openable_kind};
use rusqlite::types::Value;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Over,
    Under,
}

impl Side {
    fn operator(self) -> &'static str {
        match self {
            Self::Over => ">",
            Self::Under => "<",
        }
    }
}

/// Which end of a period a time is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Since,
    Before,
}

impl End {
    fn operator(self) -> &'static str {
        match self {
            Self::Since => ">=",
            Self::Before => "<",
        }
    }
}

/// When a photo was taken, or any other file last modified: copying or
/// syncing a photo can change when it was modified. Of `files f`.
pub const DATE: &str = "coalesce((SELECT p.taken FROM photos p WHERE p.file_id = f.id), f.mtime)";

fn photo_clause(holds: &str) -> String {
    format!("EXISTS (SELECT 1 FROM photos p WHERE p.file_id = f.id AND {holds})")
}

/// Each is decided by `sql` or by `on_path`, never both (pinned by
/// `index::filter::tests::every_condition_is_decided_once`).
#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Type(FileType),
    Screenshot,
    /// This word in the file's name, singular or plural. What the file says
    /// isn't looked at.
    Named(String),
    /// Bytes.
    Size(Side, i64),
    /// Seconds of audio or video.
    Length(Side, f64),
    /// Taken at this Unix time or later, for a photo that says when it was;
    /// else modified.
    Since(i64),
    Before(i64),
    /// Modified, whatever a photo says.
    Modified(End, i64),
    /// Taken, by a photo that says when.
    Taken(End, i64),
    /// Taken with a camera of these words in a row, as `photos::camera_words`.
    Camera(String),
    /// Width times height.
    Pixels(Side, i64),
    /// Code with one of these extensions.
    Language(&'static [&'static str]),
    /// Anywhere in one of these folders.
    In(Vec<PathBuf>),
    Not(Box<Condition>),
}

/// A clause over `files f` with one `?`, and the value for it.
pub struct Sql {
    pub clause: String,
    pub value: Value,
}

impl Condition {
    pub fn not(self) -> Self {
        Self::Not(Box::new(self))
    }

    /// The one kind of file this holds for. None for more than one:
    /// "documents" are text files too.
    pub fn only_kind(&self) -> Option<Kind> {
        match self {
            Self::Type(t) => t.only_kind(),
            Self::Language(_) => Some(Kind::Code),
            Self::Length(..) => Some(Kind::Media),
            Self::Taken(..) | Self::Camera(_) | Self::Pixels(..) => Some(Kind::Image),
            Self::Screenshot
            | Self::Named(_)
            | Self::Size(..)
            | Self::Since(_)
            | Self::Before(_)
            | Self::Modified(..)
            | Self::In(_)
            | Self::Not(_) => None,
        }
    }

    pub fn sql(&self) -> Option<Sql> {
        let (clause, value) = match self {
            Self::Size(side, n) => (format!("f.size {} ?", side.operator()), Value::from(*n)),
            Self::Length(side, s) => (length_clause(*side), Value::from(*s)),
            Self::Since(t) => (format!("{DATE} >= ?"), Value::from(*t)),
            Self::Before(t) => (format!("{DATE} < ?"), Value::from(*t)),
            Self::Modified(end, t) => (format!("f.mtime {} ?", end.operator()), Value::from(*t)),
            Self::Taken(end, t) => (
                photo_clause(&format!("p.taken {} ?", end.operator())),
                Value::from(*t),
            ),
            Self::Camera(words) => (
                photo_clause("instr(' ' || p.camera || ' ', ?) > 0"),
                Value::from(format!(" {words} ")),
            ),
            Self::Pixels(side, n) => (
                photo_clause(&format!("p.width * p.height {} ?", side.operator())),
                Value::from(*n),
            ),
            Self::Not(inner) => {
                let Sql { clause, value } = inner.sql()?;
                (format!("NOT ({clause})"), value)
            }
            Self::Type(_) | Self::Screenshot | Self::Named(_) | Self::Language(_) | Self::In(_) => {
                return None;
            }
        };
        Some(Sql { clause, value })
    }

    /// `kind` is what `path` is listed as; None for a type never indexed.
    pub fn on_path(&self, path: &Path, kind: Option<Kind>) -> Option<bool> {
        match self {
            Self::Type(t) => Some(t.holds(path, kind)),
            Self::Screenshot => Some(is_screenshot(path)),
            Self::Named(word) => {
                let name = path.file_stem().unwrap_or_default().to_string_lossy();
                Some(words_in(&name).iter().any(|w| same_noun(w, word)))
            }
            Self::Language(extensions) => Some(extensions.contains(&extension(path).as_str())),
            Self::In(folders) => Some(folders.iter().any(|f| path.starts_with(f))),
            Self::Not(inner) => inner.on_path(path, kind).map(|holds| !holds),
            Self::Size(..)
            | Self::Length(..)
            | Self::Since(_)
            | Self::Before(_)
            | Self::Modified(..)
            | Self::Taken(..)
            | Self::Camera(_)
            | Self::Pixels(..) => None,
        }
    }
}

/// A copy has no length of its own: the file it copies does.
fn length_clause(side: Side) -> String {
    format!(
        "EXISTS (SELECT 1 FROM files g JOIN media m ON m.file_id = g.id
                 WHERE (g.id = f.id OR g.sha256 = f.sha256) AND m.seconds {} ?)",
        side.operator()
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Pdf,
    Image,
    Video,
    Audio,
    Spreadsheet,
    Presentation,
    /// Text or a document of any format.
    Document,
    /// Only what a `code:` query searches.
    Code,
}

impl FileType {
    pub fn has_length(self) -> bool {
        matches!(self, Self::Video | Self::Audio)
    }

    fn only_kind(self) -> Option<Kind> {
        match self {
            Self::Pdf | Self::Spreadsheet | Self::Presentation => Some(Kind::Document),
            Self::Image => Some(Kind::Image),
            Self::Video | Self::Audio => Some(Kind::Media),
            Self::Code => Some(Kind::Code),
            Self::Document => None,
        }
    }

    fn holds(self, path: &Path, kind: Option<Kind>) -> bool {
        match self {
            Self::Pdf => extension(path) == "pdf",
            Self::Image => kind == Some(Kind::Image),
            Self::Video => is_video(path),
            Self::Audio => kind == Some(Kind::Media) && !is_video(path),
            Self::Spreadsheet => extract::unit(path) == "row",
            Self::Presentation => extract::unit(path) == "slide",
            Self::Document => matches!(kind, Some(Kind::Text | Kind::Document)),
            Self::Code => kind == Some(Kind::Code),
        }
    }
}

fn extension(path: &Path) -> String {
    let ext = path.extension().and_then(|e| e.to_str());
    ext.unwrap_or_default().to_ascii_lowercase()
}

fn is_video(path: &Path) -> bool {
    VIDEO_EXTENSIONS.contains(&extension(path).as_str())
}

/// The kind an indexed file is listed as, by its name. Image extensions are a
/// setting, so an image is whatever is no other kind.
pub fn listed_kind(path: &Path) -> Kind {
    openable_kind(path).unwrap_or(Kind::Image)
}

/// The kind of a file found by its name: None for one of no type indexed, as
/// `scene.blend`.
pub fn kind_by_name(path: &Path) -> Option<Kind> {
    let image = DEFAULT_IMAGE_EXTENSIONS.contains(&extension(path).as_str());
    openable_kind(path).or(image.then_some(Kind::Image))
}

/// Going by its name or a folder's, as screenshot tools write them:
/// `Screenshot_20261227.png`, `Screenshot From 2026-12-27.png`, `Pictures/Screenshots/`.
fn is_screenshot(path: &Path) -> bool {
    path.iter().any(|part| {
        let letters: String = part
            .to_string_lossy()
            .chars()
            .filter(|c| c.is_alphabetic())
            .collect();
        letters.to_lowercase().contains("screenshot")
    })
}

/// The words of a file name, lowercase: `TaxInvoice_2026-march` is tax, invoice, march.
fn words_in(name: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut after_lowercase = false;
    for c in name.chars() {
        let starts_word = !c.is_alphabetic() || c.is_uppercase() && after_lowercase;
        if starts_word {
            words.push(String::new());
        }
        if c.is_alphabetic() {
            words.last_mut().unwrap().extend(c.to_lowercase());
        }
        after_lowercase = c.is_lowercase();
    }
    words.retain(|w| !w.is_empty());
    words
}

fn same_noun(a: &str, b: &str) -> bool {
    let b = singulars(b);
    singulars(a).iter().any(|form| b.contains(form))
}

/// `word`, and what it may be the plural of.
fn singulars(word: &str) -> Vec<String> {
    const SHORTEST: usize = 3;
    let mut forms = vec![word.to_owned()];
    let stems = [
        word.strip_suffix('s').map(str::to_owned),
        word.strip_suffix("es").map(str::to_owned),
        word.strip_suffix("ies").map(|stem| format!("{stem}y")),
    ];
    forms.extend(
        stems
            .into_iter()
            .flatten()
            .filter(|s| s.chars().count() >= SHORTEST),
    );
    forms
}
