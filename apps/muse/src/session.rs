//! Account session for the rewrite: saved-connection persistence with the
//! same file contract as the shipped client, plus a single-flight ticket
//! discipline for service reads. Transport itself stays in `muse-account`;
//! this module owns sequencing, never protocol shapes.
//!
//! Milestone 3 wires this into the chat surface; until then the live app
//! does not reference it yet.
#![allow(dead_code)]

use std::path::{Path, PathBuf};

/// What the transcript compares to decide whether its rows still match
/// the held history: row count, the newest row's id, the preview
/// version, and a hash of the newest row's words. The last part is
/// what makes a streaming turn visible: it keeps its id and its place
/// while its text grows.
pub type HistoryFingerprint = (usize, Option<String>, u64, u64);

/// Which service read currently owns the session's one in-flight slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    Connect,
    Identity,
    History,
    Send,
    /// Panel writes beside the chat (approvals, policy, schedules):
    /// one shared slot so presses serialize instead of stacking.
    Panel,
    /// One slot per data page: fills run beside each other, so a slow
    /// goals read never starves ideas and switching pages never
    /// cancels anything. Only a second fill of the SAME page waits.
    Tasks,
    Library,
    Ideas,
    Goals,
    Feed,
    Search,
    /// The model picker read and write. One slot: a set never races
    /// a listing.
    Model,
    /// A dictation turn: the recorded take out, the transcript back.
    /// Its own slot so talking never blocks a send.
    Voice,
}

/// A held in-flight slot. Only the completion carrying a matching ticket
/// may apply its answer -- a late reply from a superseded read owns
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ticket {
    op: Op,
    serial: u64,
}

/// The saved link: interpreter, session folder, and the standing grant
/// from an explicitly consented connect. Same JSON contract as the
/// shipped client (`account-connection.json`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedConnection {
    pub python: PathBuf,
    pub config_dir: PathBuf,
    pub consent: bool,
}

fn valid_saved_path(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 4096
        && !value.contains('\0')
        && Path::new(value).is_absolute()
}

fn saved_connection_text(python: &str, config_dir: &str, consent: bool) -> String {
    serde_json::json!({
        "python": python,
        "config_dir": config_dir,
        "consent": consent,
    })
    .to_string()
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedConnectionFile {
    python: String,
    config_dir: String,
    #[serde(default)]
    consent: bool,
}

fn saved_connection_from_text(text: &str) -> Option<SavedConnection> {
    let saved: SavedConnectionFile = serde_json::from_str(text).ok()?;
    if !valid_saved_path(&saved.python) || !valid_saved_path(&saved.config_dir) {
        return None;
    }
    Some(SavedConnection {
        python: PathBuf::from(saved.python),
        config_dir: PathBuf::from(saved.config_dir),
        consent: saved.consent,
    })
}

/// Read the saved link from `dir`/`account-connection.json`. The file must
/// be a uid-owned regular file with no group/other permission bits, exactly
/// like the shipped client demands -- a lax file reads as absent, never as
/// a link.
#[cfg(unix)]
pub fn load_saved_connection_in(dir: &Path) -> Option<SavedConnection> {
    use std::os::unix::fs::MetadataExt;
    let path = dir.join("account-connection.json");
    let metadata = std::fs::symlink_metadata(&path).ok()?;
    if !metadata.is_file() || metadata.uid() != libc_geteuid() || metadata.mode() & 0o077 != 0 {
        return None;
    }
    let bytes = std::fs::read(&path).ok()?;
    if bytes.len() > 16 * 1024 {
        return None;
    }
    let text = String::from_utf8(bytes).ok()?;
    saved_connection_from_text(&text)
}

#[cfg(unix)]
fn libc_geteuid() -> u32 {
    // SAFETY: geteuid has no preconditions; it only reads the credential.
    unsafe { libc::geteuid() }
}

/// True when `path` passes the bridge's own privacy rule for a session
/// folder: every component owned by this user (or root) and not group/other
/// writable, no symlinks, and the final folder owner-only (0700 or tighter).
/// The bridge refuses anything else with `insecure_config`, so the app asks the
/// same question before it saves a link: a folder the app accepts is one the
/// bridge will read, and one the bridge would refuse is refused here with the
/// sentence that says what to fix rather than a link that loads nothing.
#[cfg(unix)]
pub fn folder_is_private(path: &Path) -> bool {
    unsafe_folder_part(path).is_none()
}

/// The first part of `path` the bridge's folder rule refuses, with the
/// folder's own path and mode. None when every part passes.
///
/// The walk stops at the part that fails, because that is the folder
/// somebody has to fix: a group-writable `~/.config` on the way is
/// reported as itself, with its own mode, and never as the account folder
/// inside it -- the app repairs its own folder and must not repair one
/// above it. The reasons are the bridge's own `insecure_config` details,
/// so this sentence and the bridge's line name the same fault.
#[cfg(unix)]
pub(crate) fn unsafe_folder_part(path: &Path) -> Option<UnsafeFolder> {
    use std::os::unix::fs::MetadataExt;
    if !path.is_absolute() {
        return None;
    }
    let uid = libc_geteuid();
    let mut names: Vec<&std::ffi::OsStr> = Vec::new();
    for component in path.components() {
        match component {
            std::path::Component::RootDir => continue,
            std::path::Component::Normal(name) => names.push(name),
            // A relative path or `..` is refused by the caller's own checks.
            _ => return None,
        }
    }
    let mut current = std::path::PathBuf::from("/");
    for (index, name) in names.iter().enumerate() {
        current.push(name);
        let last = index + 1 == names.len();
        let part = |mode: u32, reason: FolderRefusal| UnsafeFolder {
            path: current.clone(),
            mode: mode & 0o777,
            last,
            reason,
        };
        let Ok(metadata) = std::fs::symlink_metadata(&current) else {
            return Some(part(0, FolderRefusal::Missing));
        };
        let mode = metadata.mode();
        if metadata.file_type().is_symlink() {
            return Some(part(mode, FolderRefusal::Symlink));
        }
        if !metadata.is_dir() {
            return Some(part(mode, FolderRefusal::NotAFolder));
        }
        if last {
            if metadata.uid() != uid {
                return Some(part(mode, FolderRefusal::NotYours));
            }
            if mode & 0o077 != 0 {
                return Some(part(mode, FolderRefusal::NotOwnerOnly));
            }
            continue;
        }
        if metadata.uid() != 0 && metadata.uid() != uid {
            return Some(part(mode, FolderRefusal::Owner));
        }
        let sticky_root = metadata.uid() == 0 && mode & 0o1000 != 0;
        if mode & 0o022 != 0 && !sticky_root {
            return Some(part(mode, FolderRefusal::Writable));
        }
    }
    None
}

/// One part of a session folder the bridge's rule refuses: where the walk
/// stopped, that folder's mode, whether it is the session folder itself,
/// and why.
pub(crate) struct UnsafeFolder {
    pub path: PathBuf,
    pub mode: u32,
    /// The session folder itself, rather than a folder above it. Only the
    /// session folder can be replaced by choosing another one, so the
    /// sentence's advice turns on this.
    pub last: bool,
    pub reason: FolderRefusal,
}

/// Why the rule refuses that part, in the bridge's own words.
pub(crate) enum FolderRefusal {
    /// Nothing at that path yet. Saving a link creates it privately, so
    /// only a saved link treats this as a refusal.
    Missing,
    Symlink,
    NotAFolder,
    /// A folder above the session folder owned by another user.
    Owner,
    /// A folder above the session folder that others may write to.
    Writable,
    /// The session folder itself owned by another user.
    NotYours,
    /// The session folder itself readable or writable by others.
    NotOwnerOnly,
}

impl UnsafeFolder {
    /// The mode as the bridge prints it, or None when there is no folder to
    /// read a mode from.
    pub(crate) fn mode_text(&self) -> Option<String> {
        (!matches!(self.reason, FolderRefusal::Missing)).then(|| format!("{:04o}", self.mode))
    }

    /// No folder at that path yet: sign-in creates it privately, so only a
    /// saved link treats it as a refusal.
    pub(crate) fn is_missing(&self) -> bool {
        matches!(self.reason, FolderRefusal::Missing)
    }
}

impl FolderRefusal {
    /// The bridge's own wording for this fault, so the app's sentence and
    /// the bridge's `insecure_config` line name it the same way.
    pub(crate) fn text(&self) -> &'static str {
        match self {
            FolderRefusal::Missing => "the folder is not there",
            FolderRefusal::Symlink => "a symlink is refused here",
            FolderRefusal::NotAFolder => "that is a file, not a folder",
            FolderRefusal::Owner => "the folder must be owned by you or root",
            FolderRefusal::Writable => "group or other write is refused",
            FolderRefusal::NotYours => "the folder must be owned by you",
            FolderRefusal::NotOwnerOnly => "owner-only 0700 is required",
        }
    }
}

/// True when the saved link's cookie jar in `dir` is private or absent, on
/// the bridge's own rule for the jar it reads: an owner-owned regular file
/// with no group/other bits and no symlinks. A jar a fresh install has not
/// written yet is fine -- the bridge restores it from the keychain, or asks
/// for sign-in -- so only a jar that exists and is not private is refused.
#[cfg(unix)]
pub fn cookie_jar_is_private(dir: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(metadata) = std::fs::symlink_metadata(dir.join("cookies.txt")) else {
        return true;
    };
    metadata.is_file() && metadata.uid() == libc_geteuid() && metadata.mode() & 0o077 == 0
}

/// A non-Unix host has no owner or mode bits to check; the account bridge
/// runs on Linux only, so a saved folder is accepted here.
#[cfg(not(unix))]
pub fn folder_is_private(_path: &Path) -> bool {
    true
}

#[cfg(not(unix))]
pub(crate) fn unsafe_folder_part(_path: &Path) -> Option<UnsafeFolder> {
    None
}

#[cfg(not(unix))]
pub fn cookie_jar_is_private(_dir: &Path) -> bool {
    true
}

/// Tighten the app's own account folder to the bridge's private modes: the
/// folder owner-only (0700), the session jar and the held transcript private
/// files (0600), and a nonsecret `config.json` not group/other writable
/// (0644). Best-effort, and only for this app's own folder -- never an
/// arbitrary folder a saved link names -- and never for a symlink or a file
/// owned by someone else. An older install, or a sharing client, can leave the
/// app's own folder readable, and the bridge reads such a folder as unsafe and
/// refuses every account operation; the app repairs its own before it reads
/// the link, so upgrading does not strand a working session. The folder
/// above the account is this app's own too, and a chain this app creates
/// is made 0700 from the start: a first run under umask 0002 used to leave
/// `unofficial-muse-for-linux` at 0775, and both this app's own sign-in
/// rule and the bridge refused the default folder.
pub fn secure_account_dir() {
    if let Some(dir) = account_dir() {
        // The folder above the account is this app's own too. A first run
        // under a group-writable umask (0002) left it 0775, which this
        // app's own sign-in rule and the bridge both refuse -- so sign-in
        // failed on its own default folder. Repaired before the leaf is
        // read, exactly like the leaf below.
        if let Some(parent) = dir.parent() {
            repair_account_parent(parent);
        }
        secure_account_dir_in(&dir);
    }
}

/// Create `dir` and every missing folder above it owner-only (0700), so a
/// new chain is never group-writable whatever the umask says.
///
/// `create_dir_all` applies the umask, and a seat with umask 0002 got
/// `~/.config/unofficial-muse-for-linux` at 0775 -- a folder the bridge
/// refuses -- because this app now creates the chain before sign-in runs;
/// the login helper used to create it 0700 itself, so nothing noticed.
/// `DirBuilder::mode` is masked by the umask too, but 0700 carries no
/// group or other bits, so the folder made here is owner-only on every
/// seat. A component that already exists is left exactly as it is.
fn create_private_dir(dir: &Path) {
    if !dir.is_absolute() {
        return;
    }
    let mut path = std::path::PathBuf::new();
    for component in dir.components() {
        match component {
            std::path::Component::RootDir => path.push(std::path::MAIN_SEPARATOR_STR),
            std::path::Component::Normal(name) => {
                path.push(name);
                if path.is_dir() {
                    continue;
                }
                #[cfg(unix)]
                {
                    use std::os::unix::fs::DirBuilderExt;
                    let mut builder = std::fs::DirBuilder::new();
                    builder.mode(0o700);
                    let _ = builder.create(&path);
                }
                #[cfg(not(unix))]
                let _ = std::fs::create_dir(&path);
            }
            // A relative path or `..` is not a chain this app creates.
            _ => return,
        }
    }
}

/// Repair the app's own folder above the account when it is group- or
/// other-writable: under umask 0002 a new chain was group-writable, and
/// the bridge refuses every operation in such a folder. Only a real folder
/// this user owns is touched -- never a symlink, never someone else's
/// folder, and never one that is already private.
pub(crate) fn repair_account_parent(parent: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let Ok(metadata) = std::fs::symlink_metadata(parent) else {
            return;
        };
        if metadata.file_type().is_symlink()
            || !metadata.is_dir()
            || metadata.uid() != libc_geteuid()
            || metadata.mode() & 0o022 == 0
        {
            return;
        }
        let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
    }
    #[cfg(not(unix))]
    let _ = parent;
}

pub(crate) fn secure_account_dir_in(dir: &Path) {
    create_private_dir(dir);
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let tighten = |path: &Path, mode: u32, directory: bool| {
            let Ok(metadata) = std::fs::symlink_metadata(path) else {
                return;
            };
            if metadata.uid() != libc_geteuid()
                || metadata.file_type().is_symlink()
                || metadata.is_dir() != directory
            {
                return;
            }
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
        };
        tighten(dir, 0o700, true);
        tighten(&dir.join("cookies.txt"), 0o600, false);
        tighten(&dir.join("held-transcript.json"), 0o600, false);
        tighten(&dir.join("config.json"), 0o644, false);
    }
}

/// Persist the link atomically (temp file + rename, mode 0600) into `dir`,
/// creating it and every missing folder above it private (0700).
pub fn save_saved_connection_in(dir: &Path, connection: &SavedConnection) -> Result<(), String> {
    create_private_dir(dir);
    if !dir.is_dir() {
        return Err("could not create config directory".to_owned());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|_| "could not lock down config directory")?;
    }
    let text = saved_connection_text(
        &connection.python.display().to_string(),
        &connection.config_dir.display().to_string(),
        connection.consent,
    );
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let temporary = dir.join(format!(".account-connection.{nonce}.tmp"));
    std::fs::write(&temporary, text.as_bytes())
        .map_err(|_| "could not write persistent config file")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temporary, std::fs::Permissions::from_mode(0o600))
            .map_err(|_| "could not lock down persistent config file")?;
    }
    std::fs::rename(&temporary, dir.join("account-connection.json"))
        .map_err(|_| "could not install persistent config file")?;
    clear_unsafe_saved_link();
    Ok(())
}

/// Live account state: the linked identity plus the newest transcript
/// read. Each stream holds its own in-flight slot — a second press on
/// the same stream waits instead of stacking a duplicate dispatch,
/// while an unrelated stream (the chat pump beside a page fill)
/// proceeds on its own ticket.
pub struct Session {
    client: Option<muse_account::AccountClient>,
    config: Option<muse_account::BridgeConfig>,
    held: std::collections::HashMap<Op, (Ticket, std::time::Instant)>,
    serial: u64,
    pub account: Option<muse_account::AccountSnapshot>,
    pub history: Vec<muse_account::HistoryMessage>,
    /// The latest usage-limit sentence the service sent, verbatim. Feeds
    /// the notice line so every at-limit send visibly returns the
    /// service's own reset message even before the next history lands.
    pub latest_quota: Option<String>,
    /// The last connect's failure sentence, with the bridge's detail. The
    /// drawer's History shows it while no account is loaded, so a failed
    /// launch never looks like an empty account.
    pub connect_error: Option<String>,
    /// Model picker state: the selection plus the generation it came
    /// with. A listing only lands when its generation is newer than
    /// what is held, so a late answer can never move the picker
    /// backwards.
    pub model_generation: Option<i64>,
    pub selected_model: Option<String>,
    /// The name the service gives the selection ("Auto"), which is what a
    /// composer prints; the id stays the thing a pick names.
    pub model_display: Option<String>,
    /// The listing, each entry an id and the name to print. The service sends
    /// these as objects; the adapter keeps the two fields a picker needs.
    pub available_models: Vec<muse_account::ModelOption>,
    /// Held link-preview cards by url: the card plus its cached
    /// thumbnail file, if the artwork fetched. Cards repaint with the
    /// transcript; the version bumps on every fill so an arrival
    /// repaints rows that already showed text-only.
    pub previews:
        std::collections::HashMap<String, (muse_account::LinkPreview, Option<std::path::PathBuf>)>,
    /// Urls the service refused to preview. A refusal is remembered so
    /// the pump stops asking: every transcript tick re-derived the same
    /// links and paid a fresh round trip for each one (op-timing,
    /// Dec 1, 2026: eleven refusals in two minutes, six seconds each,
    /// none of them ever going to succeed).
    pub preview_refused: std::collections::HashSet<String>,
    pub preview_version: u64,
}

impl Session {
    pub fn new() -> Self {
        Self {
            client: None,
            config: None,
            held: std::collections::HashMap::new(),
            serial: 0,
            account: None,
            history: Vec::new(),
            latest_quota: None,
            connect_error: None,
            model_generation: None,
            selected_model: None,
            model_display: None,
            available_models: Vec::new(),
            previews: std::collections::HashMap::new(),
            preview_refused: std::collections::HashSet::new(),
            preview_version: 0,
        }
    }

    /// True while any stream holds its slot.
    pub fn is_busy(&self) -> bool {
        !self.held.is_empty()
    }

    /// A hold longer than any legitimate operation (the longest
    /// deadlines run ~100 s) is a stuck slot, never a slow reader:
    /// it releases with a log line instead of wedging the app.
    pub const STALE_SLOT_AFTER: std::time::Duration = std::time::Duration::from_secs(120);

    /// True when a hold has outlived every legitimate operation.
    /// Pure over its inputs so tests never sleep.
    pub fn slot_stale(since: std::time::Instant, now: std::time::Instant) -> bool {
        now.duration_since(since) > Self::STALE_SLOT_AFTER
    }

    /// Take a stream's in-flight slot for one read. A second press on
    /// the same stream while its slot is held gets nothing -- it
    /// waits instead of dispatching twice. A hold older than every
    /// legitimate operation is released as stuck, with a log line, so
    /// one wedged read cannot silence its own stream forever. Other
    /// streams are unaffected.
    pub fn try_begin(&mut self, op: Op) -> Option<Ticket> {
        if let Some((held, since)) = self.held.get(&op) {
            if !Self::slot_stale(*since, std::time::Instant::now()) {
                return None;
            }
            eprintln!(
                "muse: releasing a stuck {:?} slot held past {:?}",
                held.op,
                Self::STALE_SLOT_AFTER
            );
            self.held.remove(&op);
        }
        self.serial = self.serial.wrapping_add(1);
        let ticket = Ticket {
            op,
            serial: self.serial,
        };
        self.held.insert(op, (ticket, std::time::Instant::now()));
        Some(ticket)
    }

    /// Drop this stream's hold without its completion: the read belongs to a
    /// transcript the app no longer shows (a thread switch), so the late answer
    /// finds no hold of its own and paints nothing. The slot is free at once.
    pub fn abandon(&mut self, op: Op) {
        self.held.remove(&op);
    }

    /// Release the slot for a completion carrying its own ticket. A
    /// stale or foreign ticket owns nothing and releases nothing --
    /// and never touches another stream's slot.
    pub fn accept(&mut self, ticket: &Ticket) -> bool {
        match self.held.get(&ticket.op) {
            Some((held, _)) if held == ticket => {
                self.held.remove(&ticket.op);
                true
            }
            _ => false,
        }
    }

    /// Attach a linked client. Called once the bridge proves the saved
    /// session belongs to the expected account.
    pub fn attach(
        &mut self,
        client: muse_account::AccountClient,
        config: muse_account::BridgeConfig,
    ) {
        self.client = Some(client);
        self.config = Some(config);
    }

    /// Record a finished connect: the account lands only on success.
    pub fn finish_connect(
        &mut self,
        ticket: &Ticket,
        result: Result<muse_account::AccountSnapshot, muse_account::AccountError>,
    ) -> bool {
        if !self.accept(ticket) {
            return false;
        }
        match result {
            Ok(account) => {
                self.account = Some(account);
                self.connect_error = None;
                true
            }
            Err(error) => {
                self.connect_error = Some(error.to_string());
                false
            }
        }
    }

    /// Prepend an older window ahead of the loaded rows, dropping rows
    /// already held. Used by Load-older; the ticket discipline is the
    /// caller's (the window read holds the History slot).
    pub fn prepend_history(&mut self, rows: Vec<muse_account::HistoryMessage>) {
        use std::collections::HashSet;
        let known: HashSet<&str> = self
            .history
            .iter()
            .map(|row| row.message_id.as_str())
            .collect();
        let fresh: Vec<_> = rows
            .into_iter()
            .filter(|row| !known.contains(row.message_id.as_str()))
            .collect();
        let mut combined = Vec::with_capacity(fresh.len() + self.history.len());
        combined.extend(fresh);
        combined.append(&mut self.history);
        self.history = combined;
    }

    /// Remember the service's usage-limit sentence verbatim. Only the
    /// recognized sentence lands here, never reader text.
    pub fn note_quota(&mut self, text: String) {
        self.latest_quota = Some(text);
    }

    /// Record a model listing when its generation is newer than what
    /// is held. Stale answers own nothing.
    pub fn note_model(&mut self, info: &muse_account::ModelInfo) {
        let newer = match (self.model_generation, info.generation) {
            (_, None) => true,
            (None, Some(_)) => true,
            (Some(held), Some(seen)) => seen > held,
        };
        if newer {
            self.model_generation = info.generation;
            self.selected_model = info
                .selected_model
                .clone()
                .or_else(|| info.default_model.clone());
            self.model_display = info.display_name.clone();
            self.available_models = info.available_models.clone();
        }
    }

    /// Whether the model read has to be asked again: true until a selection is
    /// held. The read runs once after connect, and one that failed used to
    /// leave the composer naming nothing for the whole launch (the service
    /// answered `timeout` after 32s on a shell launch, Dec 2, 2026), so the
    /// slow beat asks while this is true and stops once an answer lands.
    pub fn needs_model_read(&self) -> bool {
        self.selected_model.is_none()
    }

    /// A cheap fingerprint of the held history: row count, the newest
    /// row's id, the preview version, and the newest row's own words.
    /// The transcript skips its full widget rebuild when this is
    /// unchanged -- rebuilding hundreds of labels every poll is what
    /// made long threads stutter. A newly arrived link card bumps the
    /// version so its row repaints without a history change.
    ///
    /// The words ride the fingerprint because a reply that streams in
    /// keeps its id, its seq and its place: without its text the
    /// transcript could not tell a growing answer from a settled one,
    /// and would either miss the growth or rebuild the log for it.
    pub fn history_fingerprint(&self) -> HistoryFingerprint {
        let last = self.history.last();
        let id = last.map(|row| row.message_id.clone());
        let words = last.map_or(0, |row| {
            use std::hash::{Hash, Hasher as _};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            row.text.hash(&mut hasher);
            hasher.finish()
        });
        (self.history.len(), id, self.preview_version, words)
    }

    /// Record a finished history read: the rows land only on success.
    pub fn finish_history(
        &mut self,
        ticket: &Ticket,
        result: Result<Vec<muse_account::HistoryMessage>, muse_account::AccountError>,
    ) -> bool {
        if !self.accept(ticket) {
            return false;
        }
        match result {
            Ok(rows) => {
                self.history = rows;
                true
            }
            Err(_) => false,
        }
    }
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

/// The account folder both clients share: `$XDG_CONFIG_HOME` (or
/// `~/.config`) plus `unofficial-muse-for-linux/account`. The new app
/// reads the same saved link, so signing in once links both.
pub fn account_dir() -> Option<std::path::PathBuf> {
    config_base().map(|base| base.join("unofficial-muse-for-linux/account"))
}

fn config_base() -> Option<std::path::PathBuf> {
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    config_base_in(config_home, home)
}

/// The config root with explicit inputs, so tests never touch the
/// process environment.
fn config_base_in(
    config_home: Option<std::path::PathBuf>,
    home: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    config_home.or_else(|| home.map(|home| home.join(".config")))
}

/// The first-run completion marker, beside the account folder: a fresh
/// config means a fresh setup, and deleting it re-runs setup once.
pub fn first_run_marker() -> Option<std::path::PathBuf> {
    config_base().map(|base| base.join("unofficial-muse-for-linux/first-run-done"))
}

/// The marker path under an explicit config root, for tests.
fn first_run_marker_in(config_base: Option<std::path::PathBuf>) -> Option<std::path::PathBuf> {
    config_base.map(|base| base.join("unofficial-muse-for-linux/first-run-done"))
}

/// The one-time work a fresh install pays: the config folder sign-in
/// needs, plus a warm interpreter probe so linking doesn't pay the
/// first scan. Idempotent -- a completed setup re-runs silently.
pub fn first_run_setup() {
    if let Some(base) = config_base() {
        first_run_setup_in(&base);
    }
    secure_account_dir();
    let _ = detect_python();
}

fn first_run_setup_in(config_base: &std::path::Path) {
    let dir = config_base.join("unofficial-muse-for-linux");
    let _ = std::fs::create_dir_all(dir);
}

/// Record a completed first run so the setup dialog shows once.
pub fn note_first_run_done() {
    if let Some(marker) = first_run_marker() {
        if let Some(parent) = marker.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(marker, "done\n");
    }
}

/// The saved link as a launch uses it: repair the app's own folder first,
/// then use the link only when its folder and cookie jar are private. A
/// custom folder is never repaired; one whose folder or jar is not private
/// is refused here, so the drawer cannot say "Sign in" over a session that
/// can never load. The refused part is remembered for sign-in, which names
/// it to fix.
pub fn load_saved_link() -> Option<SavedConnection> {
    launch_saved_link_in(&account_dir()?)
}

pub(crate) fn launch_saved_link_in(dir: &Path) -> Option<SavedConnection> {
    secure_account_dir_in(dir);
    load_saved_link_in(dir)
}

pub(crate) fn load_saved_link_in(dir: &Path) -> Option<SavedConnection> {
    let link = load_saved_connection_in(dir);
    match link {
        // The log names the component the rule stopped at, with that
        // folder's own path and mode: a group-writable `~/.config` on the
        // way is that folder, not the account folder inside it -- which the
        // launch repaired and a folder above it the app must not repair.
        Some(link) => match unsafe_folder_part(&link.config_dir) {
            Some(part) => {
                eprintln!(
                    "muse: the saved session folder is refused at {}: {}; treating the link as unusable",
                    match part.mode_text() {
                        Some(mode) => format!("{mode} {}", part.path.display()),
                        None => part.path.display().to_string(),
                    },
                    part.reason.text()
                );
                note_unsafe_saved_link(Some(UnsafeSavedLink::Folder(part)));
                None
            }
            None if !cookie_jar_is_private(&link.config_dir) => {
                // A private custom folder can still hold a jar the bridge
                // refuses at connect, so the launch refuses the link here
                // rather than loading it and failing later.
                let jar = link.config_dir.join("cookies.txt");
                eprintln!(
                    "muse: the saved session's cookie jar {} is not private; treating the link as unusable",
                    jar.display()
                );
                note_unsafe_saved_link(Some(UnsafeSavedLink::CookieJar(jar)));
                None
            }
            None => {
                note_unsafe_saved_link(None);
                Some(link)
            }
        },
        None => {
            note_unsafe_saved_link(None);
            None
        }
    }
}

/// A part of a saved link the launch skipped because it is not private: the
/// session folder itself, or the cookie jar inside it. Both are remembered
/// the same way, so neither can leave the app on a "Sign in" drawer.
enum UnsafeSavedLink {
    Folder(UnsafeFolder),
    CookieJar(PathBuf),
}

thread_local! {
    static UNSAFE_SAVED_LINK: std::cell::RefCell<Option<UnsafeSavedLink>> =
        const { std::cell::RefCell::new(None) };
}

fn note_unsafe_saved_link(part: Option<UnsafeSavedLink>) {
    UNSAFE_SAVED_LINK.with(|slot| *slot.borrow_mut() = part);
}

/// The path of the saved link's folder the launch refused -- the session
/// folder itself or a folder above it. None when the launch skipped the
/// link over its cookie jar instead.
pub fn unsafe_saved_folder() -> Option<PathBuf> {
    UNSAFE_SAVED_LINK.with(|slot| match slot.borrow().as_ref() {
        Some(UnsafeSavedLink::Folder(part)) => Some(part.path.clone()),
        _ => None,
    })
}

/// The cookie jar of the saved link the launch skipped because it is not
/// private, named the way the bridge names the file it refused to read. None
/// when the launch skipped the link over its folder instead.
pub fn unsafe_saved_jar() -> Option<PathBuf> {
    UNSAFE_SAVED_LINK.with(|slot| match slot.borrow().as_ref() {
        Some(UnsafeSavedLink::CookieJar(jar)) => Some(jar.clone()),
        _ => None,
    })
}

/// Forget a skipped link: after sign-out, or after a link is saved, there is
/// no unusable part left to name.
pub fn clear_unsafe_saved_link() {
    note_unsafe_saved_link(None);
}

/// One sentence for a session folder the bridge's rule refuses: the part
/// the walk stopped at, with that folder's own path and mode and the
/// bridge's own reason, so a group-writable `~/.config` is named as itself
/// and not as the account folder inside it. The launch's notice and
/// sign-in's refusal both say these words, so a link is not refused with
/// one sentence and then explained with another.
pub fn unsafe_folder_sentence(part: &UnsafeFolder) -> String {
    let place = match part.mode_text() {
        Some(mode) => format!("{mode} {}", part.path.display()),
        None => part.path.display().to_string(),
    };
    let advice = if part.last {
        "Pick a new empty folder -- the app's own folder already qualifies -- or make this \
folder owner-only (0700, no group or other access, and no symlinks) if it holds \
nothing else."
    } else {
        "This is a folder above the session folder, and the app never repairs one of \
those: make it yours and not group- or other-writable yourself (no symlinks), then \
sign in again or restart -- or pick a folder under one that already qualifies."
    };
    format!(
        "The session folder cannot be used -- {place}: {}. {advice}",
        part.reason.text()
    )
}

/// One sentence for a saved link's cookie jar that is not private, shared
/// the same way: the launch skips the link over it, and sign-in refuses to
/// save one that would be skipped.
pub fn unsafe_jar_sentence(jar: &Path) -> String {
    format!(
        "The saved session's cookie jar {} is not private, so the app opened sign-in \
instead: make that file owner-only (0600, no group or other access, and no symlinks) \
and restart, or sign in again to use the app's own folder.",
        jar.display()
    )
}

/// One sentence for both sign-in surfaces, so the native form and the page
/// cannot say different words: the part the launch skipped, and how to make
/// it usable. None when the launch used the saved link.
pub fn unsafe_saved_sentence() -> Option<String> {
    UNSAFE_SAVED_LINK.with(|slot| {
        slot.borrow().as_ref().map(|part| match part {
            UnsafeSavedLink::Folder(part) => unsafe_folder_sentence(part),
            UnsafeSavedLink::CookieJar(jar) => unsafe_jar_sentence(jar),
        })
    })
}

/// The transcript the last session left open, kept beside the account so a
/// relaunch paints those rows at once instead of an empty window. Message
/// text is the reader's own content: the file sits in the owner-only account
/// folder (directory 0700, file 0600) and holds nothing else — no credentials,
/// no ids beyond the one thread it names.
#[derive(Default, serde::Serialize, serde::Deserialize)]
struct HeldTranscript {
    thread: String,
    /// The primary chat the launch opens. The held rows are painted only when
    /// they belong to it, so restoring a side chat never overrides the
    /// launch's own choice of conversation.
    #[serde(default)]
    master: String,
    rows: Vec<muse_account::HistoryMessage>,
}

/// Rows one thread may keep: enough to fill a window without holding a whole
/// conversation on disk.
const HELD_ROWS: usize = 64;

fn held_transcript_path(dir: &Path) -> PathBuf {
    dir.join("held-transcript.json")
}

// What the last successful write held, so the poll that reads the same
// transcript again does not rewrite the file.
thread_local! {
    static LAST_STORED: std::cell::RefCell<Option<(String, usize, String, usize)>> =
        const { std::cell::RefCell::new(None) };
}

/// Replace the held transcript after a successful read. Best-effort: a cache
/// that cannot be written never fails the read that produced it.
pub fn remember_transcript(thread: &str, master: &str, rows: &[muse_account::HistoryMessage]) {
    let Some(dir) = account_dir() else {
        return;
    };
    // A growing reply changes the last row's length; everything else stays.
    let newest = rows.last();
    let key = (
        thread.to_owned(),
        rows.len(),
        newest.map(|row| row.message_id.clone()).unwrap_or_default(),
        newest.map(|row| row.text.len()).unwrap_or_default(),
    );
    if LAST_STORED.with(|slot| slot.borrow().as_ref() == Some(&key)) {
        return;
    }
    remember_transcript_in(&dir, thread, master, rows);
    LAST_STORED.with(|slot| *slot.borrow_mut() = Some(key));
}

pub(crate) fn remember_transcript_in(
    dir: &Path,
    thread: &str,
    master: &str,
    rows: &[muse_account::HistoryMessage],
) {
    let path = held_transcript_path(dir);
    if thread.is_empty() || rows.is_empty() {
        return;
    }
    let kept: Vec<muse_account::HistoryMessage> = rows
        .iter()
        .skip(rows.len().saturating_sub(HELD_ROWS))
        .cloned()
        .collect();
    let held = HeldTranscript {
        thread: thread.to_owned(),
        master: master.to_owned(),
        rows: kept,
    };
    let Ok(body) = serde_json::to_vec(&held) else {
        return;
    };
    if body.len() > 4 * 1024 * 1024 {
        return;
    }
    let temp = path.with_extension("json.tmp");
    if std::fs::write(&temp, &body).is_err() {
        return;
    }
    // Owner-only, like the session the folder already holds.
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600));
    let _ = std::fs::rename(&temp, &path);
}

fn read_held(dir: &Path) -> Option<HeldTranscript> {
    let body = std::fs::read(held_transcript_path(dir)).ok()?;
    if body.len() > 4 * 1024 * 1024 {
        return None;
    }
    let held: HeldTranscript = serde_json::from_slice(&body).ok()?;
    if held.thread.is_empty() || held.rows.is_empty() {
        return None;
    }
    Some(held)
}

/// The rows a launch would paint, for a directory: the store is testable
/// without the process environment.
pub(crate) fn held_launch_rows_in(
    dir: &Path,
) -> Option<(String, Vec<muse_account::HistoryMessage>)> {
    let held = read_held(dir)?;
    if held.thread != held.master {
        return None;
    }
    Some((held.thread, held.rows))
}

/// The held rows one thread keeps, for a directory.
pub(crate) fn held_rows_in(dir: &Path, thread: &str) -> Vec<muse_account::HistoryMessage> {
    match read_held(dir) {
        Some(held) if held.thread == thread => held.rows,
        _ => Vec::new(),
    }
}

/// What the window paints before its first read: the rows the reader left,
/// when the thread they belong to is the launch's own primary chat. A side
/// chat is never restored over the master chat the launch opens.
pub fn held_launch_rows() -> Option<(String, Vec<muse_account::HistoryMessage>)> {
    held_launch_rows_in(&account_dir()?)
}

/// The held rows for one thread, when the held file names it.
pub fn held_rows(thread: &str) -> Vec<muse_account::HistoryMessage> {
    match account_dir() {
        Some(dir) => held_rows_in(&dir, thread),
        None => Vec::new(),
    }
}

/// Locate a bridge script the way the shipped client does: packaged
/// install first, source checkout second. Same search order, so the
/// new app runs wherever the old one does.
pub fn bridge_script(name: &str) -> std::path::PathBuf {
    let mut roots = Vec::new();
    if let Some(appdir) = std::env::var_os("APPDIR")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        roots.push(appdir);
    }
    if let Ok(executable) = std::env::current_exe() {
        roots.extend(
            executable
                .ancestors()
                .skip(1)
                .map(std::path::Path::to_path_buf),
        );
    }
    roots.push(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."));
    for root in &roots {
        for path in [
            root.join("usr/share/unofficial-muse-for-linux/account")
                .join(name),
            root.join("scripts").join(name),
        ] {
            if path.is_file() {
                return path;
            }
        }
    }
    std::path::PathBuf::from("/usr/share/unofficial-muse-for-linux/account").join(name)
}

/// Roots under which a session folder is fragile: a cache cleaner or
/// a temp sweep can delete the sign-in the app depends on. Ported from
/// the shipped client (found Nov 10, 2026): a saved preference pointing
/// there was a fallback, never a real choice.
pub fn fragile_roots() -> Vec<std::path::PathBuf> {
    let mut roots = vec![
        std::env::temp_dir(),
        std::env::var_os("XDG_CACHE_HOME")
            .map(std::path::PathBuf::from)
            .filter(|path| path.is_absolute())
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(std::path::PathBuf::from)
                    .map(|home| home.join(".cache"))
                    .unwrap_or_default()
            }),
    ];
    if let Some(tmpdir) = std::env::var_os("TMPDIR")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        roots.push(tmpdir);
    }
    roots
}

/// True when `path` sits under a cache or temp root.
pub fn is_fragile_session_dir(path: &std::path::Path, roots: &[std::path::PathBuf]) -> bool {
    roots.iter().any(|root| path.starts_with(root))
}

/// Copy the session files from `old` into `new` (created 0700, files
/// 0600). When `new` already holds a cookies file at least as fresh as
/// the old one, the destination is the live session and nothing is
/// copied. Fails only when the old folder holds a cookies file the copy
/// could not reproduce: relocation must never strand a working sign-in
/// in an empty folder.
pub fn copy_session_dir(old: &std::path::Path, new: &std::path::Path) -> Result<(), String> {
    std::fs::create_dir_all(new).map_err(|_| "could not create the app session folder")?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(new, std::fs::Permissions::from_mode(0o700));
    }
    let modified = |base: &std::path::Path| {
        std::fs::metadata(base.join("cookies.txt"))
            .and_then(|meta| meta.modified())
            .ok()
    };
    if let (Some(source), Some(dest)) = (modified(old), modified(new))
        && dest >= source
    {
        return Ok(());
    }
    let entries = match std::fs::read_dir(old) {
        Ok(entries) => entries,
        Err(_) => return Ok(()), // No old folder: nothing to carry over.
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let dest = new.join(entry.file_name());
        if std::fs::copy(&path, &dest).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&dest, std::fs::Permissions::from_mode(0o600));
            }
        }
    }
    if old.join("cookies.txt").is_file() && !new.join("cookies.txt").is_file() {
        return Err("could not copy the saved session into the app folder".into());
    }
    Ok(())
}

/// The session folder the app should actually use for a saved link. A
/// fragile (cache/temp) location relocates to the app's own folder,
/// carrying the session with it, and the link is re-saved so the move
/// happens once. Any failure leaves the saved path untouched: a working
/// sign-in in a bad place beats a broken sign-in in a good one.
pub fn effective_config_dir(
    python: &std::path::Path,
    saved: &std::path::Path,
    consent: bool,
) -> std::path::PathBuf {
    if !is_fragile_session_dir(saved, &fragile_roots()) {
        return saved.to_owned();
    }
    let Some(app_dir) = account_dir() else {
        return saved.to_owned();
    };
    if app_dir == saved {
        return saved.to_owned();
    }
    match copy_session_dir(saved, &app_dir) {
        Ok(()) => {
            let link = SavedConnection {
                python: python.to_owned(),
                config_dir: app_dir.clone(),
                consent,
            };
            let _ = save_saved_connection_in(&app_dir, &link);
            app_dir
        }
        Err(_) => saved.to_owned(),
    }
}

/// The bridge venv's interpreter, when the setup script has run:
/// `<data-home>/unofficial-muse-for-linux/account-bridge/.venv/bin/python`.
/// This one runs both the bridge and the login helper.
pub fn bridge_venv_python() -> Option<std::path::PathBuf> {
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    let home = std::env::var_os("HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute());
    bridge_venv_python_in(data_home, home)
}

/// The venv lookup with explicit roots, so tests never touch the
/// process environment.
pub fn bridge_venv_python_in(
    data_home: Option<std::path::PathBuf>,
    home: Option<std::path::PathBuf>,
) -> Option<std::path::PathBuf> {
    // A bridge installed under the standard data home is still the right
    // interpreter when this launch was pointed elsewhere (a throwaway
    // XDG_DATA_HOME, a test home): the venv carries the packages the bridge
    // needs, and a system python on this machine does not. So both roots are
    // tried, the launch's own first.
    let mut bases: Vec<std::path::PathBuf> = Vec::new();
    if let Some(base) = data_home {
        bases.push(base);
    }
    if let Some(home) = home {
        let standard = home.join(".local/share");
        if !bases.contains(&standard) {
            bases.push(standard);
        }
    }
    bases
        .into_iter()
        .map(|base| base.join("unofficial-muse-for-linux/account-bridge/.venv/bin/python"))
        .find(|python| python.is_file())
}

/// First `python3` found in the given directories. The login helper is
/// stdlib-only, so any working python3 signs in; the bridge needs the
/// venv above.
pub fn find_python_in(dirs: &[std::path::PathBuf]) -> Option<std::path::PathBuf> {
    dirs.iter()
        .map(|dir| dir.join("python3"))
        .find(|path| path.is_file())
}

/// System pythons in the usual places, plus whatever `PATH` offers.
pub fn system_pythons() -> Vec<std::path::PathBuf> {
    let mut roots = vec![
        std::path::PathBuf::from("/usr/bin"),
        std::path::PathBuf::from("/usr/local/bin"),
    ];
    if let Some(path) = std::env::var_os("PATH") {
        roots.extend(std::env::split_paths(&path));
    }
    let mut seen = std::collections::HashSet::new();
    roots
        .into_iter()
        .filter(|root| seen.insert(root.clone()))
        .collect()
}

/// The interpreter to offer: the bridge venv when set up, else the
/// first system python3. Nobody should have to know these paths.
pub fn detect_python() -> Option<std::path::PathBuf> {
    bridge_venv_python().or_else(|| find_python_in(&system_pythons()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_setup_is_idempotent_under_a_temp_root() {
        let root = unique_root("first-run");
        let base = root.join("config");
        first_run_setup_in(&base);
        first_run_setup_in(&base);
        assert!(base.join("unofficial-muse-for-linux").is_dir());
        assert_eq!(
            first_run_marker_in(Some(base)),
            Some(root.join("config/unofficial-muse-for-linux/first-run-done"))
        );
        assert_eq!(config_base_in(None, None), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn bridge_venv_python_is_found_under_a_temp_data_home() {
        let root = unique_root("detect-venv");
        let venv = root.join("data/unofficial-muse-for-linux/account-bridge/.venv/bin");
        std::fs::create_dir_all(&venv).unwrap();
        std::fs::write(venv.join("python"), "fake").unwrap();
        assert_eq!(
            bridge_venv_python_in(Some(root.join("data")), None),
            Some(venv.join("python"))
        );
        assert_eq!(
            bridge_venv_python_in(None, Some(root.clone())),
            None,
            "no venv seeded under this home"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_launch_pointed_at_another_data_home_still_finds_the_installed_venv() {
        let root = unique_root("detect-venv-fallback");
        let installed =
            root.join("home/.local/share/unofficial-muse-for-linux/account-bridge/.venv/bin");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::write(installed.join("python"), "fake").unwrap();
        // A throwaway data home with no bridge in it: the installed venv is
        // what a fresh home must resolve to, not a system python.
        let throwaway = root.join("throwaway/data");
        std::fs::create_dir_all(&throwaway).unwrap();
        assert_eq!(
            bridge_venv_python_in(Some(throwaway.clone()), Some(root.join("home"))),
            Some(installed.join("python"))
        );
        // And its own venv wins when both exist.
        let local = throwaway.join("unofficial-muse-for-linux/account-bridge/.venv/bin");
        std::fs::create_dir_all(&local).unwrap();
        std::fs::write(local.join("python"), "fake").unwrap();
        assert_eq!(
            bridge_venv_python_in(Some(throwaway), Some(root.join("home"))),
            Some(local.join("python"))
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn python_search_takes_the_first_hit_in_order() {
        let root = unique_root("detect-path");
        let first = root.join("first");
        let second = root.join("second");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(first.join("python3"), "fake").unwrap();
        assert_eq!(
            find_python_in(&[first.clone(), second]),
            Some(first.join("python3"))
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn saved_connection_text_round_trips_python_config_dir_and_consent() {
        // Ported contract: the new app reads links the shipped client
        // saved, and vice versa. Non-secret paths only, by construction.
        let text = saved_connection_text("/usr/bin/python3", "/home/test/.config/muse", true);
        let back = saved_connection_from_text(&text).expect("round trip");
        assert_eq!(back.python, PathBuf::from("/usr/bin/python3"));
        assert_eq!(back.config_dir, PathBuf::from("/home/test/.config/muse"));
        assert!(back.consent);
    }

    #[test]
    fn saved_connection_text_rejects_garbage_and_wild_paths() {
        assert!(saved_connection_from_text("not json").is_none());
        assert!(saved_connection_from_text("{}").is_none());
        let unknown = serde_json::json!({
            "python": "/usr/bin/python3",
            "config_dir": "/tmp/x",
            "consent": true,
            "extra": "nope",
        })
        .to_string();
        assert!(saved_connection_from_text(&unknown).is_none());
        for bad in ["", "relative/path", "x\0y", &"x".repeat(4097)] {
            let text = serde_json::json!({
                "python": bad,
                "config_dir": "/tmp/x",
                "consent": false,
            })
            .to_string();
            assert!(saved_connection_from_text(&text).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn save_then_load_round_trips_through_a_private_dir() {
        let root = std::env::temp_dir().join(format!(
            "muse-session-test-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let connection = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: PathBuf::from("/tmp/muse-session"),
            consent: true,
        };
        save_saved_connection_in(&root, &connection).expect("save");
        let back = load_saved_connection_in(&root).expect("load");
        assert_eq!(back, connection);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_failed_connect_keeps_its_sentence_for_history() {
        let mut session = Session::new();
        let ticket = session.try_begin(Op::Connect).expect("slot");
        let failure: muse_account::AccountError = serde_json::from_value(serde_json::json!({
            "code": "timeout",
            "uncertain": false
        }))
        .expect("failure");
        assert!(!session.finish_connect(&ticket, Err(failure)));
        assert_eq!(
            session.connect_error.as_deref(),
            Some("The account bridge exceeded its time limit.")
        );
    }

    #[test]
    fn a_folder_above_the_session_folder_is_the_one_the_launch_names() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &Path| std::fs::metadata(path).expect("stat").permissions().mode() & 0o777;
        // `~/.config`'s role: a group-writable folder above the session
        // folder, which the app must not repair. The launch names that
        // folder and its mode, not the private session folder inside it.
        let root = unique_root("above-named");
        let above = root.join("config");
        std::fs::create_dir_all(&above).expect("above");
        std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o775)).expect("mode");
        let folder = above.join("unofficial-muse-for-linux/account");
        std::fs::create_dir_all(&folder).expect("folder");
        for path in [&folder, folder.parent().expect("own folder")] {
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700)).expect("mode");
        }
        let link = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: folder.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &link).expect("save");
        assert!(
            launch_saved_link_in(&root).is_none(),
            "the launch refuses it"
        );
        assert_eq!(
            unsafe_saved_folder(),
            Some(above.clone()),
            "the folder above is the one named"
        );
        let sentence = unsafe_saved_sentence().expect("the launch names it");
        assert!(
            sentence.contains(&above.display().to_string()),
            "the sentence names the folder above: {sentence}"
        );
        assert!(sentence.contains("0775"), "and the mode it saw: {sentence}");
        assert!(
            sentence.contains("group or other write"),
            "and why it is refused: {sentence}"
        );
        assert!(
            !sentence.contains(&folder.display().to_string()),
            "not the private session folder inside it: {sentence}"
        );
        assert_eq!(
            mode(&above),
            0o775,
            "the app never repairs a folder above its own"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_launch_repairs_a_saved_links_own_folder_or_cookie_jar_and_refuses_a_custom_folder() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &Path| std::fs::metadata(path).expect("stat").permissions().mode() & 0o777;

        // The app's own folder at 0755: the launch repairs it before it
        // reads the link, then uses it.
        let root = unique_root("launch-folder");
        let own = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: root.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &own).expect("save");
        std::fs::write(root.join("cookies.txt"), "jar").expect("jar");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).expect("folder");
        let launched = launch_saved_link_in(&root).expect("the launch repairs its own folder");
        assert_eq!(launched.config_dir, root);
        assert_eq!(mode(&root), 0o700, "the launch repairs the folder");
        std::fs::remove_dir_all(&root).ok();

        // The app's own cookie jar at 0644, with its folder already private:
        // the launch repairs the jar before it reads the link, then uses it.
        let root = unique_root("launch-jar");
        let own = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: root.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &own).expect("save");
        std::fs::write(root.join("cookies.txt"), "jar").expect("jar");
        std::fs::set_permissions(
            root.join("cookies.txt"),
            std::fs::Permissions::from_mode(0o644),
        )
        .expect("jar");
        let launched = launch_saved_link_in(&root).expect("the launch repairs its own jar");
        assert_eq!(launched.config_dir, root);
        assert_eq!(
            mode(&root.join("cookies.txt")),
            0o600,
            "the launch repairs the cookie jar"
        );
        std::fs::remove_dir_all(&root).ok();

        // A custom folder the app did not create at 0755: the launch refuses
        // the link before any account read, and sign-in can name the folder.
        let root = unique_root("launch-custom");
        let custom = root.join("session");
        std::fs::create_dir_all(&custom).expect("custom folder");
        std::fs::set_permissions(&custom, std::fs::Permissions::from_mode(0o755))
            .expect("custom mode");
        let link = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: custom.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &link).expect("save");
        assert!(
            launch_saved_link_in(&root).is_none(),
            "the launch refuses it"
        );
        assert_eq!(unsafe_saved_folder(), Some(custom.clone()));
        assert!(
            unsafe_saved_sentence()
                .expect("the launch names the folder")
                .contains(&custom.display().to_string()),
            "the sentence names the folder to fix"
        );
        clear_unsafe_saved_link();
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_launch_refuses_a_saved_links_custom_folder_whose_cookie_jar_is_not_private() {
        use std::os::unix::fs::PermissionsExt;
        // A private custom folder at 0700 whose jar is at 0644: the bridge
        // refuses that jar at connect, so the launch must refuse the link
        // first and name the jar, not the folder.
        let root = unique_root("launch-custom-jar");
        let custom = root.join("session");
        std::fs::create_dir_all(&custom).expect("custom folder");
        std::fs::set_permissions(&custom, std::fs::Permissions::from_mode(0o700))
            .expect("custom mode");
        let jar = custom.join("cookies.txt");
        std::fs::write(&jar, "jar").expect("jar");
        std::fs::set_permissions(&jar, std::fs::Permissions::from_mode(0o644)).expect("jar mode");
        let link = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: custom.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &link).expect("save");
        assert!(
            launch_saved_link_in(&root).is_none(),
            "the launch refuses the link"
        );
        assert_eq!(unsafe_saved_jar(), Some(jar.clone()));
        assert_eq!(
            unsafe_saved_folder(),
            None,
            "the folder itself is private, so the jar is the part to name"
        );
        assert!(
            unsafe_saved_sentence()
                .expect("the launch names the jar")
                .contains(&jar.display().to_string()),
            "the sentence names the jar to fix"
        );
        // The launch never repairs a custom folder's jar; once the person
        // makes it private, the same link loads.
        std::fs::set_permissions(&jar, std::fs::Permissions::from_mode(0o600)).expect("jar mode");
        assert!(launch_saved_link_in(&root).is_some(), "the link loads");
        assert_eq!(unsafe_saved_sentence(), None);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_saved_link_in_a_folder_that_is_not_private_is_unusable_and_named() {
        use std::os::unix::fs::PermissionsExt;
        let root = unique_root("unsafe-link");
        let folder = root.join("session");
        std::fs::create_dir_all(&folder).expect("folder");
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let link = SavedConnection {
            python: PathBuf::from("/usr/bin/python3"),
            config_dir: folder.clone(),
            consent: true,
        };
        save_saved_connection_in(&root, &link).expect("save");
        assert!(load_saved_link_in(&root).is_some());
        assert_eq!(unsafe_saved_folder(), None);
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).expect("mode");
        assert!(load_saved_link_in(&root).is_none());
        assert_eq!(unsafe_saved_folder(), Some(folder.clone()));
        assert!(
            unsafe_saved_sentence()
                .expect("the launch names the folder")
                .contains(&folder.display().to_string()),
            "the sentence names the folder to fix"
        );
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).expect("mode");
        assert!(load_saved_link_in(&root).is_some());
        assert_eq!(unsafe_saved_folder(), None);
        clear_unsafe_saved_link();
        std::fs::remove_dir_all(&root).ok();
    }

    fn unique_root(tag: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!(
            "muse-session-{tag}-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn the_held_transcript_round_trips_and_only_paints_the_master_chat() {
        let root = unique_root("held");
        std::fs::create_dir_all(&root).expect("dir");
        let rows = vec![history_row("kept-words", 1)];
        remember_transcript_in(&root, "master-1", "master-1", &rows);
        let held = read_held(&root).expect("held");
        assert_eq!(held.thread, "master-1");
        assert_eq!(held.rows[0].text, "kept-words");
        // The file is owner-only, like the session it sits beside.
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(held_transcript_path(&root))
            .expect("stat")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        // A side chat is never restored over the master chat.
        remember_transcript_in(&root, "side-2", "master-1", &rows);
        assert_eq!(held_launch_rows_in(&root), None);
        // The rows are still there for the switch back to that thread.
        assert_eq!(held_rows_in(&root, "side-2").len(), 1);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn cache_and_temp_session_dirs_count_as_fragile() {
        let roots = fragile_roots();
        // Whatever the environment calls temp, a session under it is fragile.
        let fragile = std::env::temp_dir().join("muse-session");
        assert!(is_fragile_session_dir(&fragile, &roots));
        assert!(!is_fragile_session_dir(
            std::path::Path::new("/home/test/.config/muse"),
            &roots
        ));
    }

    #[test]
    fn session_copy_carries_cookies_and_leaves_the_live_one_alone() {
        let old = unique_root("copy-old");
        let new = unique_root("copy-new");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join("cookies.txt"), "live-session").unwrap();
        copy_session_dir(&old, &new).expect("copy");
        assert_eq!(
            std::fs::read_to_string(new.join("cookies.txt")).unwrap(),
            "live-session"
        );
        // A destination already holding a live session is not clobbered.
        copy_session_dir(&new, &new).expect("no-op");
        assert_eq!(
            std::fs::read_to_string(new.join("cookies.txt")).unwrap(),
            "live-session"
        );
        std::fs::remove_dir_all(&old).ok();
        std::fs::remove_dir_all(&new).ok();
    }

    fn history_row(id: &str, seq: u64) -> muse_account::HistoryMessage {
        muse_account::HistoryMessage {
            message_id: id.to_owned(),
            seq,
            role: "user".to_owned(),
            text: id.to_owned(),
            timestamp: None,
            status: None,
            options: Vec::new(),
            selected_option: None,
            attachments: Vec::new(),
            reply_to_message_id: None,
            reply_to_text: None,
        }
    }

    #[test]
    fn older_windows_prepend_without_duplicating_held_rows() {
        let mut session = Session::new();
        session.history = vec![history_row("b", 2), history_row("c", 3)];
        session.prepend_history(vec![history_row("a", 1), history_row("b", 2)]);
        let ids: Vec<&str> = session
            .history
            .iter()
            .map(|row| row.message_id.as_str())
            .collect();
        assert_eq!(ids, vec!["a", "b", "c"]);
    }

    #[test]
    fn the_model_read_is_asked_again_until_a_selection_is_held() {
        use muse_account::{ModelInfo, ModelOption};
        let mut session = Session::new();
        assert!(session.needs_model_read());
        // A listing that names no selection keeps the question open, so an
        // account whose read failed is asked again rather than left blank.
        session.note_model(&ModelInfo {
            generation: Some(1),
            selected_model: None,
            default_model: None,
            available_models: Vec::new(),
            display_name: None,
        });
        assert!(session.needs_model_read());
        session.note_model(&ModelInfo {
            generation: Some(2),
            selected_model: Some("auto/auto".to_owned()),
            default_model: None,
            available_models: vec![ModelOption {
                id: "auto/auto".to_owned(),
                display_name: Some("Auto".to_owned()),
            }],
            display_name: Some("Auto".to_owned()),
        });
        assert!(!session.needs_model_read());
    }

    #[test]
    fn model_listings_land_only_on_newer_generations() {
        use muse_account::ModelInfo;
        let mut session = Session::new();
        session.note_model(&ModelInfo {
            generation: Some(3),
            selected_model: Some("m3".to_owned()),
            default_model: None,
            available_models: Vec::new(),
            display_name: None,
        });
        assert_eq!(session.selected_model.as_deref(), Some("m3"));
        session.note_model(&ModelInfo {
            generation: Some(2),
            selected_model: Some("m2".to_owned()),
            default_model: None,
            available_models: Vec::new(),
            display_name: None,
        });
        assert_eq!(session.selected_model.as_deref(), Some("m3"));
        session.note_model(&ModelInfo {
            generation: None,
            selected_model: Some("m0".to_owned()),
            default_model: None,
            available_models: Vec::new(),
            display_name: None,
        });
        assert_eq!(session.selected_model.as_deref(), Some("m0"));
    }

    #[test]
    fn history_fingerprint_moves_with_rows_and_with_the_newest_words() {
        let mut session = Session::new();
        let empty = session.history_fingerprint();
        session.history = vec![history_row("b", 2), history_row("c", 3)];
        let loaded = session.history_fingerprint();
        assert_ne!(empty, loaded);
        session.prepend_history(vec![history_row("a", 1)]);
        let older = session.history_fingerprint();
        assert_ne!(loaded, older);
        assert_eq!(older.0, 3);
        assert_eq!(older.1.as_deref(), Some("c"));
        session.preview_version += 1;
        assert_ne!(older, session.history_fingerprint());

        // A reply that grows keeps every other part of the fingerprint:
        // same count, same id, same previews. Only its words move, and
        // that is what tells the transcript to rewrite one label
        // instead of rebuilding the log.
        let settled = session.history_fingerprint();
        session.history.last_mut().unwrap().text = "c, and then some".to_owned();
        let grown = session.history_fingerprint();
        assert_eq!(grown.0, settled.0);
        assert_eq!(grown.1, settled.1);
        assert_eq!(grown.2, settled.2);
        assert_ne!(grown.3, settled.3);
    }

    #[test]
    fn quota_cache_holds_the_services_own_sentence() {
        let mut session = Session::new();
        assert!(session.latest_quota.is_none());
        session.note_quota("limit reached".to_owned());
        assert_eq!(session.latest_quota.as_deref(), Some("limit reached"));
    }

    #[test]
    fn the_bridge_privacy_rule_is_the_apps_own_question() {
        use std::os::unix::fs::PermissionsExt;
        let root = unique_root("private-folder");
        std::fs::create_dir_all(&root).expect("dir");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o755)).expect("mode");
        assert!(!folder_is_private(&root), "a readable folder is refused");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o750)).expect("mode");
        assert!(!folder_is_private(&root), "group access is refused");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("mode");
        assert!(folder_is_private(&root));
        assert!(!folder_is_private(&root.join("missing")));
        // A symlinked folder is not private, even when its target is.
        let link = root.join("link");
        std::os::unix::fs::symlink(&root, &link).expect("symlink");
        assert!(!folder_is_private(&link));
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_apps_own_chain_is_created_private_and_its_parent_repaired() {
        use std::os::unix::fs::PermissionsExt;
        let mode =
            |path: &Path| std::fs::metadata(path).expect("stat").permissions().mode() & 0o777;
        // A missing chain is made private from the first folder down: a seat
        // with umask 0002 must not get a folder the bridge refuses.
        let root = unique_root("own-chain");
        std::fs::create_dir_all(&root).expect("parent");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let dir = root.join("unofficial-muse-for-linux/account");
        secure_account_dir_in(&dir);
        assert!(dir.is_dir(), "the chain is created");
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(
            mode(dir.parent().expect("parent")),
            0o700,
            "the folder above the account is private too"
        );
        assert!(
            folder_is_private(&dir),
            "the app's own folder passes the rule"
        );
        std::fs::remove_dir_all(&root).ok();

        // A chain an older install left at 0775 under umask 0002: the app's
        // own parent is repaired, so the default folder is usable again.
        let root = unique_root("own-parent");
        std::fs::create_dir_all(&root).expect("parent");
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).expect("mode");
        let parent = root.join("unofficial-muse-for-linux");
        let dir = parent.join("account");
        std::fs::create_dir_all(&dir).expect("chain");
        std::fs::set_permissions(&parent, std::fs::Permissions::from_mode(0o775)).expect("mode");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).expect("mode");
        assert!(
            !folder_is_private(&dir),
            "a group-writable folder above the account is refused"
        );
        repair_account_parent(&parent);
        assert_eq!(mode(&parent), 0o700);
        assert!(
            folder_is_private(&dir),
            "the app's own folder passes the rule after the repair"
        );
        // A folder that is already private is left alone, and so is the one
        // above it: only a group- or other-writable folder is repaired.
        let above = root.join("repaired-parent");
        std::fs::create_dir_all(&above).expect("parent");
        std::fs::set_permissions(&above, std::fs::Permissions::from_mode(0o755)).expect("mode");
        repair_account_parent(&above);
        assert_eq!(
            mode(&above),
            0o755,
            "an already-private folder is untouched"
        );
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn the_apps_own_folder_is_repaired_to_the_bridge_modes() {
        use std::os::unix::fs::PermissionsExt;
        let root = unique_root("repair-folder");
        std::fs::create_dir_all(&root).expect("dir");
        std::fs::write(root.join("cookies.txt"), "jar").expect("jar");
        std::fs::write(root.join("held-transcript.json"), "{}").expect("held");
        std::fs::write(root.join("config.json"), "{}").expect("settings");
        for (path, mode) in [
            (root.clone(), 0o755),
            (root.join("cookies.txt"), 0o644),
            (root.join("held-transcript.json"), 0o644),
            (root.join("config.json"), 0o664),
        ] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).expect("mode");
        }
        secure_account_dir_in(&root);
        let mode =
            |path: &Path| std::fs::metadata(path).expect("stat").permissions().mode() & 0o777;
        assert_eq!(mode(&root), 0o700);
        assert_eq!(mode(&root.join("cookies.txt")), 0o600);
        assert_eq!(mode(&root.join("held-transcript.json")), 0o600);
        assert_eq!(mode(&root.join("config.json")), 0o644);
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn lax_saved_connection_files_read_as_absent() {
        let root = std::env::temp_dir().join(format!(
            "muse-session-lax-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("account-connection.json");
        std::fs::write(
            &path,
            saved_connection_text("/usr/bin/python3", "/tmp/x", false),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
            assert!(load_saved_connection_in(&root).is_none());
        }
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn stale_slots_release_but_fresh_ones_hold() {
        let past = std::time::Instant::now()
            - (Session::STALE_SLOT_AFTER + std::time::Duration::from_secs(1));
        assert!(Session::slot_stale(past, std::time::Instant::now()));
        assert!(!Session::slot_stale(
            std::time::Instant::now(),
            std::time::Instant::now()
        ));
    }

    #[test]
    fn second_press_while_busy_waits_and_stale_tickets_release_nothing() {
        let mut session = Session::new();
        let first = session.try_begin(Op::History).expect("slot");
        assert!(session.try_begin(Op::History).is_none());
        // A different stream is not the same press: connect proceeds
        // while a history read is in flight, on its own ticket.
        let connect = session.try_begin(Op::Connect).expect("other stream");
        // A foreign ticket releases nothing...
        let foreign = Ticket {
            op: Op::History,
            serial: first.serial.wrapping_add(1),
        };
        assert!(!session.accept(&foreign));
        assert!(session.try_begin(Op::History).is_none());
        // ...while the real completion frees the slot exactly once.
        assert!(session.accept(&first));
        assert!(!session.accept(&first));
        assert!(session.try_begin(Op::History).is_some());
        assert!(session.accept(&connect));
    }

    #[test]
    fn unrelated_streams_hold_independent_slots() {
        // The chat pump must never starve a page fill: a held History
        // slot leaves Page dispatchable, and each completion releases
        // only its own stream.
        let mut session = Session::new();
        let history = session.try_begin(Op::History).expect("history slot");
        let page = session
            .try_begin(Op::Goals)
            .expect("page slot beside history");
        assert!(session.accept(&history));
        assert!(session.try_begin(Op::History).is_some());
        assert!(!session.accept(&history));
        assert!(session.accept(&page));
        assert!(session.try_begin(Op::Goals).is_some());
    }

    #[test]
    fn page_fills_run_beside_each_other_but_not_over_themselves() {
        // Switching pages never stalls: a goals fill in flight leaves
        // ideas dispatchable (each paints on its own ticket, so the
        // late answer owns only its own page). A second fill of the
        // same page still waits instead of stacking.
        let mut session = Session::new();
        let history = session.try_begin(Op::History).expect("history slot");
        let goals = session
            .try_begin(Op::Goals)
            .expect("goals fill beside the pump");
        let ideas = session
            .try_begin(Op::Ideas)
            .expect("ideas fill beside goals");
        assert!(session.try_begin(Op::Goals).is_none());
        assert!(session.accept(&history));
        assert!(session.accept(&goals));
        assert!(session.accept(&ideas));
        assert!(session.try_begin(Op::Goals).is_some());
    }

    #[test]
    fn an_abandoned_history_read_cannot_paint_another_threads_rows() {
        // A switch clears the transcript while its read is still on the wire:
        // the answer must land nowhere, or the old thread's words would appear
        // under the new chat's header.
        let mut session = Session::new();
        let ticket = session.try_begin(Op::History).expect("history slot");
        session.abandon(Op::History);
        assert!(!session.finish_history(&ticket, Ok(Vec::new())));
        assert!(session.history.is_empty());
        assert!(session.try_begin(Op::History).is_some());
    }
}
