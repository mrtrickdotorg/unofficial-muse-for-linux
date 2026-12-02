//! The notes store's own gate: create, list, read back, edit that survives a
//! reopen, delete, and an empty store kept distinct from a corrupt one.
//!
//! Each test gets its own directory under the system temp dir, so these run in
//! parallel and leave nothing behind that another test depends on.

use muse_notes::{NoteError, NoteStore, STORE_FILE_NAME};
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn tmpdir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "muse-notes-test-{}-{}-{}",
        tag,
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("store")
}

fn open(tag: &str) -> (NoteStore, PathBuf) {
    let dir = tmpdir(tag);
    let store = NoteStore::open(&dir).expect("open should succeed");
    (store, dir)
}

#[test]
fn create_then_list_returns_the_note() {
    let (mut store, dir) = open("list");
    let created = store.create("Groceries", "Milk\nEggs").expect("create");
    drop(store);

    // The listing comes from a second handle on the same file, so what it
    // shows is the store's record rather than the first handle's memory.
    let store = NoteStore::open(&dir).expect("reopen");
    let rows = store.list();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].id, created.id);
    assert_eq!(rows[0].title, "Groceries");
    assert_eq!(rows[0].chars, created.body.len() as u64);
}

#[test]
fn read_back_returns_the_fields_written() {
    let (mut store, dir) = open("read");
    let created = store
        .create("  Trip plan  ", "Ferry at 09:00, back Sunday.")
        .expect("create");
    drop(store);

    let store = NoteStore::open(&dir).expect("reopen");
    let note = store.get(created.id).expect("get");
    // The title is trimmed on write; the body is kept exactly.
    assert_eq!(note.title, "Trip plan");
    assert_eq!(note.body, "Ferry at 09:00, back Sunday.");
    assert_eq!(note.id, created.id);
    assert_eq!(note.created_unix_secs, created.created_unix_secs);
}

#[test]
fn an_edit_is_visible_on_re_read_and_after_reopening() {
    let (mut store, dir) = open("edit");
    let created = store.create("Draft", "first").expect("create");
    // Persist a distinct instant so the re-read cannot be mistaken for the
    // original record.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let edited = store
        .edit(created.id, "Final", "second line")
        .expect("edit");
    assert_eq!(store.get(created.id).expect("get").title, "Final");
    assert_eq!(store.get(created.id).expect("get").body, "second line");
    assert!(edited.updated_unix_secs > created.created_unix_secs);
    drop(store);

    // Reopening from disk is the proof the edit was persisted, not held in
    // memory: nothing about this handle existed when the edit happened.
    let reopened = NoteStore::open(&dir).expect("reopen");
    let note = reopened.get(created.id).expect("the note survived");
    assert_eq!(note.title, "Final");
    assert_eq!(note.body, "second line");
    assert_eq!(note.updated_unix_secs, edited.updated_unix_secs);
    // And a second note gets a fresh id after the reopen.
    let mut reopened = reopened;
    let next = reopened
        .create("Another", "body")
        .expect("create after reopen");
    assert!(next.id > created.id);
}

#[test]
fn a_delete_removes_the_note_and_survives_reopening() {
    let (mut store, dir) = open("delete");
    let first = store.create("Keep", "one").expect("create");
    let second = store.create("Remove", "two").expect("create");
    store.delete(second.id).expect("delete");
    assert_eq!(store.list().len(), 1);
    assert_eq!(store.get(second.id), Err(NoteError::NotFound(second.id)));
    assert!(store.get(first.id).is_ok());
    drop(store);

    let reopened = NoteStore::open(&dir).expect("reopen");
    assert_eq!(reopened.list().len(), 1);
    assert_eq!(reopened.list()[0].title, "Keep");
}

#[test]
fn an_empty_store_is_not_a_corrupt_one() {
    // A store that does not exist yet is empty, not an error.
    let (store, dir) = open("empty");
    assert!(store.list().is_empty());
    assert_eq!(
        store.get(1),
        Err(NoteError::NotFound(1)),
        "an empty store still answers NotFound for an id"
    );
    drop(store);

    // A store that cannot be understood is an error, never an empty list.
    std::fs::write(dir.join(STORE_FILE_NAME), b"this is not json").expect("write junk");
    match NoteStore::open(&dir) {
        Err(NoteError::CorruptStore(_)) => {}
        other => panic!("a corrupt store must fail closed, got {other:?}"),
    }
    let error = NoteStore::open(&dir).unwrap_err();
    assert!(error.to_string().contains("corrupt"));
    assert!(!error.to_string().contains("this is not json"));
}

#[test]
fn a_note_needs_a_title_and_stays_within_its_bounds() {
    let (mut store, dir) = open("validate");
    assert!(matches!(
        store.create("   ", "body"),
        Err(NoteError::Validation(_))
    ));
    assert!(matches!(
        store.create("title", &"x".repeat(muse_notes::BODY_MAX_BYTES + 1)),
        Err(NoteError::Validation(_))
    ));
    assert!(matches!(
        store.create(&"t".repeat(muse_notes::TITLE_MAX_CHARS + 1), "body"),
        Err(NoteError::Validation(_))
    ));
    assert!(matches!(
        store.create("nul\0title", "body"),
        Err(NoteError::Validation(_))
    ));
    // A refused create writes nothing.
    assert!(store.list().is_empty());
    let real = store.create("real", "").expect("an empty body is a note");
    assert_eq!(store.list().len(), 1);
    drop(store);

    // On disk there is exactly the one accepted note: none of the refused
    // field sets left a record behind.
    let store = NoteStore::open(&dir).expect("reopen");
    let on_disk = store.list();
    assert_eq!(on_disk.len(), 1);
    assert_eq!(on_disk[0].title, "real");
    let mut store = store;
    // Editing keeps the same rules.
    assert!(matches!(
        store.edit(real.id, "", "body"),
        Err(NoteError::Validation(_))
    ));
    assert!(matches!(
        store.edit(999, "title", "body"),
        Err(NoteError::NotFound(999))
    ));
}

#[test]
fn the_store_is_private_on_disk() {
    let (mut store, dir) = open("perms");
    store.create("Private", "body").expect("create");
    drop(store);

    // Reopening is what a later process does; the permissions still hold and
    // the note is still readable through them.
    let store = NoteStore::open(&dir).expect("reopen");
    assert_eq!(store.list()[0].title, "Private");
    let dir_mode = std::fs::metadata(&dir).expect("dir").permissions().mode();
    assert_eq!(dir_mode & 0o777, 0o700, "the store directory is private");
    let file_mode = std::fs::metadata(dir.join(STORE_FILE_NAME))
        .expect("file")
        .permissions()
        .mode();
    assert_eq!(file_mode & 0o777, 0o600, "the store file is private");
}
