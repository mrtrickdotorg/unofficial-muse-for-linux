//! Durable local notes: the app's own address-book-free notebook.
//!
//! Scope: notes this app owns. No network, no account, no sync. A note is a
//! title and a plain-text body in one JSON file under
//! `$HOME/.config/unofficial-muse-for-linux/notes`, written atomically
//! (temporary file + rename) with mode 0600 inside a 0700 directory, following
//! the reminder store's `muse-tasks` conventions.
//!
//! Opening fails closed on a corrupt store rather than reporting an empty
//! notebook: a page that showed "no notes" for a store it could not read would
//! be lying about the reader's own data.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// File name of the store inside its directory.
pub const STORE_FILE_NAME: &str = "notes.json";
/// Maximum title length in Unicode scalar values.
pub const TITLE_MAX_CHARS: usize = 200;
/// Maximum body length in bytes.
pub const BODY_MAX_BYTES: usize = 64 * 1024;

/// The store directory the app owns:
/// `$HOME/.config/unofficial-muse-for-linux/notes`. `None` when HOME is unset
/// or empty.
pub fn default_store_dir() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok().filter(|home| !home.is_empty())?;
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("unofficial-muse-for-linux")
            .join("notes"),
    )
}

/// One note as the store holds it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub id: u64,
    pub title: String,
    pub body: String,
    pub created_unix_secs: u64,
    pub updated_unix_secs: u64,
}

/// One row of the listing: enough to choose a note, not the whole body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSummary {
    pub id: u64,
    pub title: String,
    pub updated_unix_secs: u64,
    /// Body length in bytes, as the note carries it.
    pub chars: u64,
}

/// Every failure in this crate. Note text never travels in an error, and no
/// error names anything but the store's own state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoteError {
    /// The fields a caller supplied are not note fields.
    Validation(String),
    NotFound(u64),
    Io(&'static str),
    /// The store file exists but cannot be understood. Never treated as empty.
    CorruptStore(&'static str),
}

impl std::fmt::Display for NoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Validation(message) => write!(f, "{message}"),
            Self::NotFound(id) => write!(f, "note {id} is not in the store"),
            Self::Io(message) => {
                write!(f, "the notes store could not be read or written: {message}")
            }
            Self::CorruptStore(message) => write!(f, "the notes store is corrupt: {message}"),
        }
    }
}

impl std::error::Error for NoteError {}

/// Check the two editable fields. Shared with the pages, so an empty title is
/// refused in the same words before anything is written.
pub fn validate_note_fields(title: &str, body: &str) -> Result<(), NoteError> {
    let title = title.trim();
    if title.is_empty() {
        return Err(NoteError::Validation("Type the note's title first.".into()));
    }
    if title.chars().count() > TITLE_MAX_CHARS {
        return Err(NoteError::Validation(format!(
            "A note title is at most {TITLE_MAX_CHARS} characters."
        )));
    }
    if title.contains('\0') {
        return Err(NoteError::Validation(
            "A note title cannot carry a NUL byte.".into(),
        ));
    }
    if body.len() > BODY_MAX_BYTES {
        return Err(NoteError::Validation(format!(
            "A note body is at most {BODY_MAX_BYTES} bytes."
        )));
    }
    if body.contains('\0') {
        return Err(NoteError::Validation(
            "A note body cannot carry a NUL byte.".into(),
        ));
    }
    Ok(())
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Stored {
    next_id: u64,
    notes: Vec<Note>,
}

/// The notes store. Opening reads the file; failing to understand it is an
/// error, never an empty notebook. Every mutation is persisted before the call
/// returns, so dropping the handle without a close step loses nothing.
#[derive(Debug)]
pub struct NoteStore {
    dir: PathBuf,
    next_id: u64,
    notes: Vec<Note>,
}

impl NoteStore {
    /// Open (or create) the store in `dir`, creating it with mode 0700.
    pub fn open(dir: &Path) -> Result<NoteStore, NoteError> {
        match std::fs::symlink_metadata(dir) {
            Ok(md) => {
                if md.file_type().is_symlink() {
                    return Err(NoteError::Io("directory refused"));
                }
                if !md.file_type().is_dir() {
                    return Err(NoteError::Io("directory refused"));
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                std::fs::create_dir_all(dir)
                    .map_err(|_| NoteError::Io("directory create failed"))?;
                std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                    .map_err(|_| NoteError::Io("directory create failed"))?;
            }
            Err(_) => return Err(NoteError::Io("directory unavailable")),
        }
        let md = std::fs::metadata(dir).map_err(|_| NoteError::Io("directory unavailable"))?;
        if !md.file_type().is_dir() {
            return Err(NoteError::Io("directory refused"));
        }
        // Notes are the reader's own writing: a store others can read is
        // refused rather than silently widened.
        if md.mode() & 0o077 != 0 {
            return Err(NoteError::Io("directory refused"));
        }

        let store_path = dir.join(STORE_FILE_NAME);
        if std::fs::symlink_metadata(&store_path)
            .map(|meta| meta.file_type().is_symlink())
            .unwrap_or(false)
        {
            return Err(NoteError::Io("store is a symlink"));
        }
        let stored = if store_path.exists() {
            let content = std::fs::read_to_string(&store_path)
                .map_err(|_| NoteError::CorruptStore("store is not valid text"))?;
            let stored: Stored = serde_json::from_str(&content)
                .map_err(|_| NoteError::CorruptStore("store is not valid JSON"))?;
            let mut seen = std::collections::HashSet::new();
            if !stored.notes.iter().all(|note| seen.insert(note.id)) {
                return Err(NoteError::CorruptStore("two notes share an id"));
            }
            stored
        } else {
            Stored::default()
        };
        let highest = stored.notes.iter().map(|note| note.id).max().unwrap_or(0);
        Ok(NoteStore {
            dir: dir.to_path_buf(),
            next_id: stored.next_id.max(highest + 1),
            notes: stored.notes,
        })
    }

    /// The directory backing this store.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Create a note from a title and body, persisted before the call returns.
    pub fn create(&mut self, title: &str, body: &str) -> Result<Note, NoteError> {
        validate_note_fields(title, body)?;
        let now = now_unix_secs();
        let note = Note {
            id: self.next_id,
            title: title.trim().to_string(),
            body: body.to_string(),
            created_unix_secs: now,
            updated_unix_secs: now,
        };
        self.next_id += 1;
        self.notes.push(note.clone());
        self.persist()?;
        Ok(note)
    }

    /// Every note, most recently edited first.
    pub fn list(&self) -> Vec<NoteSummary> {
        let mut rows: Vec<NoteSummary> = self
            .notes
            .iter()
            .map(|note| NoteSummary {
                id: note.id,
                title: note.title.clone(),
                updated_unix_secs: note.updated_unix_secs,
                chars: note.body.len() as u64,
            })
            .collect();
        rows.sort_by(|a, b| {
            b.updated_unix_secs
                .cmp(&a.updated_unix_secs)
                .then(b.id.cmp(&a.id))
        });
        rows
    }

    /// One note in full.
    pub fn get(&self, id: u64) -> Result<Note, NoteError> {
        self.notes
            .iter()
            .find(|note| note.id == id)
            .cloned()
            .ok_or(NoteError::NotFound(id))
    }

    /// Replace a note's title and body, persisted before the call returns.
    pub fn edit(&mut self, id: u64, title: &str, body: &str) -> Result<Note, NoteError> {
        validate_note_fields(title, body)?;
        let note = self
            .notes
            .iter_mut()
            .find(|note| note.id == id)
            .ok_or(NoteError::NotFound(id))?;
        note.title = title.trim().to_string();
        note.body = body.to_string();
        note.updated_unix_secs = now_unix_secs();
        let updated = note.clone();
        self.persist()?;
        Ok(updated)
    }

    /// Delete a note, persisted before the call returns.
    pub fn delete(&mut self, id: u64) -> Result<(), NoteError> {
        let index = self
            .notes
            .iter()
            .position(|note| note.id == id)
            .ok_or(NoteError::NotFound(id))?;
        self.notes.remove(index);
        self.persist()?;
        Ok(())
    }

    fn persist(&self) -> Result<(), NoteError> {
        let stored = Stored {
            next_id: self.next_id,
            notes: self.notes.clone(),
        };
        let content = serde_json::to_string_pretty(&stored)
            .map_err(|_| NoteError::Io("store write failed"))?;
        let tmp = self
            .dir
            .join(format!("{STORE_FILE_NAME}.tmp.{}", std::process::id()));
        let target = self.dir.join(STORE_FILE_NAME);
        let result = (|| -> Result<(), NoteError> {
            {
                let mut file =
                    File::create(&tmp).map_err(|_| NoteError::Io("store write failed"))?;
                std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))
                    .map_err(|_| NoteError::Io("store write failed"))?;
                file.write_all(content.as_bytes())
                    .map_err(|_| NoteError::Io("store write failed"))?;
                file.sync_all()
                    .map_err(|_| NoteError::Io("store write failed"))?;
            }
            std::fs::rename(&tmp, &target).map_err(|_| NoteError::Io("store write failed"))?;
            Ok(())
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}
