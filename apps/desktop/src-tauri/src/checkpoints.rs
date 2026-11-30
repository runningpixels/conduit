//! Undo a chat turn's file changes.
//!
//! Before a turn first writes to its chat's folder (a file tool or a command
//! that isn't read-only), the folder is snapshotted: each file's content goes
//! into a content-addressed store, `<data>/checkpoints/objects`, shared by
//! every chat, so a file already saved costs nothing the next time. When the
//! turn ends the folder is read again and the difference is saved as the
//! turn's change list, `<data>/checkpoints/<chat>/<turn>.json`.
//!
//! Undo puts each changed file back the way it was before the turn, but only
//! while it is still the way the turn left it. A file changed since, by a later
//! turn or by the person, is left alone and named in the report. Redo is the
//! same in the other direction.
//!
//! Not covered, and said so in the UI: heavy folders such as `node_modules`
//! and `target` (see [`SKIP_DIRS`]), files over [`MAX_FILE_BYTES`], anything
//! outside the folder, and side effects such as a push or a database.

use provider_core::schema::{ChangedFile, FileChangeKind, UndoUnavailable};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

/// Files larger than this are not saved, so a turn's change to one can't be undone.
pub const MAX_FILE_BYTES: u64 = 10 * 1024 * 1024;
/// A folder with more files than this gets no snapshot.
pub const MAX_FILES: usize = 20_000;
/// The most one snapshot may add to the store.
pub const MAX_NEW_BYTES: u64 = 512 * 1024 * 1024;
/// The changed files a [`provider_core::schema::ProviderEvent::FilesChanged`] lists.
pub const EVENT_FILES: usize = 200;
/// Largest file the diff view shows as text.
const MAX_DIFF_BYTES: u64 = 1024 * 1024;

/// Folders a snapshot leaves out: version control, dependencies and build
/// output. They are big and can be made again.
pub const SKIP_DIRS: &[&str] = &[
    ".git",
    ".svn",
    ".hg",
    "node_modules",
    "target",
    "dist",
    "build",
    ".next",
    ".nuxt",
    ".output",
    ".svelte-kit",
    ".turbo",
    ".parcel-cache",
    ".cache",
    ".venv",
    "venv",
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".gradle",
    "coverage",
];

/// One saved file: its content's hash, and what it looked like on disk when
/// it was read, so the next snapshot can skip reading it again.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    hash: String,
    size: u64,
    modified: u128,
}

/// A folder's files by path (relative, with `/`).
type Manifest = BTreeMap<String, Entry>;

/// A snapshot that could not be taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SnapshotError {
    TooManyFiles,
    TooLarge,
    Failed,
}

impl From<SnapshotError> for UndoUnavailable {
    fn from(e: SnapshotError) -> Self {
        match e {
            SnapshotError::TooManyFiles => UndoUnavailable::TooManyFiles,
            SnapshotError::TooLarge => UndoUnavailable::TooLarge,
            SnapshotError::Failed => UndoUnavailable::Failed,
        }
    }
}

/// One file a turn changed: its content hash before and after (`None` when
/// it didn't exist).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub path: String,
    pub before: Option<String>,
    pub after: Option<String>,
}

impl Change {
    pub fn kind(&self) -> FileChangeKind {
        match (&self.before, &self.after) {
            (None, _) => FileChangeKind::Added,
            (_, None) => FileChangeKind::Deleted,
            _ => FileChangeKind::Modified,
        }
    }
}

/// A turn's saved change list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub root: PathBuf,
    pub changes: Vec<Change>,
    /// Whether the changes are undone right now.
    pub undone: bool,
}

/// What a turn changed, for the event and the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnChanges {
    pub files: Vec<ChangedFile>,
    pub total: u32,
    pub unavailable: Option<UndoUnavailable>,
}

/// What an undo or redo did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyReport {
    /// Files put back.
    pub applied: u32,
    /// Files changed since, left as they are.
    pub kept: Vec<String>,
    /// Files that could not be written, with the reason.
    pub failed: Vec<(String, String)>,
    /// Whether the turn's changes are undone now.
    pub undone: bool,
}

/// Both sides of one changed file, for the diff view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileSides {
    pub before: Option<String>,
    pub after: Option<String>,
    /// Not shown as text: binary, or too large.
    pub binary: bool,
}

struct Active {
    turn: String,
    root: PathBuf,
    before: Result<Manifest, SnapshotError>,
}

pub struct Checkpoints {
    dir: PathBuf,
    /// The before-snapshot of each conversation's turn in progress.
    active: Mutex<HashMap<String, Active>>,
    /// The last snapshot of each folder, so the next one only reads files
    /// whose size or time changed.
    last: Mutex<HashMap<PathBuf, Manifest>>,
}

static STORE: OnceLock<Checkpoints> = OnceLock::new();

/// Set up the store under `data_dir` and clear out content no turn uses.
/// Called once at startup, before any turn runs.
pub fn init(data_dir: &Path) {
    let store = STORE.get_or_init(|| Checkpoints::new(data_dir.join("checkpoints")));
    let dir = store.dir.clone();
    std::thread::spawn(move || {
        if let Err(e) = collect_garbage(&dir) {
            tracing::warn!(error = %e, "checkpoint cleanup failed");
        }
    });
}

/// The store, once [`init`] ran.
pub fn store() -> Option<&'static Checkpoints> {
    STORE.get()
}

impl Checkpoints {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            active: Mutex::new(HashMap::new()),
            last: Mutex::new(HashMap::new()),
        }
    }

    fn objects(&self) -> PathBuf {
        self.dir.join("objects")
    }

    fn record_path(&self, conversation: &str, turn: &str) -> PathBuf {
        self.dir
            .join(safe_name(conversation))
            .join(format!("{}.json", safe_name(turn)))
    }

    /// Snapshot `root` before `turn` first writes to it. Does nothing when
    /// this turn already has one for the same folder. Blocking.
    pub fn begin(&self, conversation: &str, turn: &str, root: &Path) {
        {
            let active = self.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(a) = active.get(conversation) {
                if a.turn == turn && a.root == root {
                    return;
                }
            }
        }
        let cached = self.cached(root);
        let before = snapshot(&self.objects(), root, cached.as_ref());
        if let Ok(manifest) = &before {
            self.remember(root, manifest.clone());
        }
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                conversation.to_string(),
                Active {
                    turn: turn.to_string(),
                    root: root.to_path_buf(),
                    before,
                },
            );
    }

    /// End `turn`: read the folder again and save what changed. `None` when
    /// the turn never wrote, or nothing changed. Blocking.
    pub fn finish(&self, conversation: &str, turn: &str) -> Option<TurnChanges> {
        let active = {
            let mut map = self.active.lock().unwrap_or_else(|e| e.into_inner());
            match map.get(conversation) {
                Some(a) if a.turn == turn => map.remove(conversation)?,
                _ => return None,
            }
        };
        let before = match active.before {
            Ok(m) => m,
            Err(e) => {
                return Some(TurnChanges {
                    files: Vec::new(),
                    total: 0,
                    unavailable: Some(e.into()),
                })
            }
        };
        let after = match snapshot(&self.objects(), &active.root, Some(&before)) {
            Ok(m) => m,
            Err(e) => {
                return Some(TurnChanges {
                    files: Vec::new(),
                    total: 0,
                    unavailable: Some(e.into()),
                })
            }
        };
        let changes = compare(&before, &after);
        self.remember(&active.root, after);
        if changes.is_empty() {
            return None;
        }
        let record = Record {
            root: active.root,
            changes,
            undone: false,
        };
        if let Err(e) = self.save(conversation, turn, &record) {
            tracing::warn!(error = %e, "could not save a turn's changes");
            return Some(TurnChanges {
                files: Vec::new(),
                total: 0,
                unavailable: Some(UndoUnavailable::Failed),
            });
        }
        Some(summary(&record))
    }

    /// The saved change list of `turn`.
    pub fn load(&self, conversation: &str, turn: &str) -> Option<Record> {
        let text = fs::read_to_string(self.record_path(conversation, turn)).ok()?;
        serde_json::from_str(&text).ok()
    }

    fn save(&self, conversation: &str, turn: &str, record: &Record) -> std::io::Result<()> {
        let path = self.record_path(conversation, turn);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        write_atomic(&path, serde_json::to_string(record)?.as_bytes())
    }

    /// Undo (`undo` true) or redo `turn`'s changes. A file is only touched
    /// while it is still the way the other side left it. Blocking.
    pub fn apply(&self, conversation: &str, turn: &str, undo: bool) -> Result<ApplyReport, String> {
        let mut record = self
            .load(conversation, turn)
            .ok_or_else(|| "This turn's changes are no longer saved.".to_string())?;
        if record.undone == undo {
            return Ok(ApplyReport {
                undone: record.undone,
                ..ApplyReport::default()
            });
        }
        let mut report = ApplyReport::default();
        for change in &record.changes {
            let (from, to) = if undo {
                (&change.after, &change.before)
            } else {
                (&change.before, &change.after)
            };
            let Some(path) = inside(&record.root, &change.path) else {
                report
                    .failed
                    .push((change.path.clone(), "not inside the folder".into()));
                continue;
            };
            match current_hash(&path) {
                Ok(now) if now == *from => {}
                Ok(_) => {
                    report.kept.push(change.path.clone());
                    continue;
                }
                Err(e) => {
                    report.failed.push((change.path.clone(), e));
                    continue;
                }
            }
            let result = match to {
                Some(hash) => self.restore_object(hash, &path),
                None => fs::remove_file(&path)
                    .map(|_| prune_empty_dirs(&record.root, &path))
                    .map_err(|e| e.to_string()),
            };
            match result {
                Ok(()) => report.applied += 1,
                Err(e) => report.failed.push((change.path.clone(), e)),
            }
        }
        record.undone = undo;
        report.undone = undo;
        self.save(conversation, turn, &record)
            .map_err(|e| format!("Could not save the undo: {e}"))?;
        // The folder changed under the cache's feet; the sizes and times
        // catch it, but a fresh read is cheap insurance.
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&record.root);
        Ok(report)
    }

    /// Both sides of `path` in `turn`'s changes.
    pub fn sides(&self, conversation: &str, turn: &str, path: &str) -> Result<FileSides, String> {
        let record = self
            .load(conversation, turn)
            .ok_or_else(|| "This turn's changes are no longer saved.".to_string())?;
        let change = record
            .changes
            .iter()
            .find(|c| c.path == path)
            .ok_or_else(|| "This file isn't in the turn's changes.".to_string())?;
        let mut binary = false;
        let mut read = |hash: &Option<String>| -> Option<String> {
            let hash = hash.as_ref()?;
            let file = self.object_path(hash);
            if fs::metadata(&file).map(|m| m.len()).unwrap_or(0) > MAX_DIFF_BYTES {
                binary = true;
                return None;
            }
            let bytes = fs::read(file).ok()?;
            if bytes.contains(&0) {
                binary = true;
                return None;
            }
            match String::from_utf8(bytes) {
                Ok(s) => Some(s),
                Err(_) => {
                    binary = true;
                    None
                }
            }
        };
        let before = read(&change.before);
        let after = read(&change.after);
        Ok(FileSides {
            before,
            after,
            binary,
        })
    }

    /// Drop every saved change list of `conversation` (it was deleted). The
    /// content they used is cleared at the next start.
    pub fn forget(&self, conversation: &str) {
        self.active
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(conversation);
        let _ = fs::remove_dir_all(self.dir.join(safe_name(conversation)));
    }

    fn object_path(&self, hash: &str) -> PathBuf {
        object_path(&self.objects(), hash)
    }

    fn restore_object(&self, hash: &str, to: &Path) -> Result<(), String> {
        if let Some(parent) = to.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let bytes =
            fs::read(self.object_path(hash)).map_err(|e| format!("saved copy missing: {e}"))?;
        fs::write(to, bytes).map_err(|e| e.to_string())
    }

    fn cached(&self, root: &Path) -> Option<Manifest> {
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(root)
            .cloned()
    }

    fn remember(&self, root: &Path, manifest: Manifest) {
        self.last
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(root.to_path_buf(), manifest);
    }
}

/// The event's view of a record.
pub fn summary(record: &Record) -> TurnChanges {
    TurnChanges {
        files: record
            .changes
            .iter()
            .take(EVENT_FILES)
            .map(|c| ChangedFile {
                path: c.path.clone(),
                change: c.kind(),
            })
            .collect(),
        total: record.changes.len() as u32,
        unavailable: None,
    }
}

/// The files that differ between two snapshots.
fn compare(before: &Manifest, after: &Manifest) -> Vec<Change> {
    let mut changes = Vec::new();
    for (path, b) in before {
        match after.get(path) {
            Some(a) if a.hash == b.hash => {}
            Some(a) => changes.push(Change {
                path: path.clone(),
                before: Some(b.hash.clone()),
                after: Some(a.hash.clone()),
            }),
            None => changes.push(Change {
                path: path.clone(),
                before: Some(b.hash.clone()),
                after: None,
            }),
        }
    }
    for (path, a) in after {
        if !before.contains_key(path) {
            changes.push(Change {
                path: path.clone(),
                before: None,
                after: Some(a.hash.clone()),
            });
        }
    }
    changes.sort_by(|x, y| x.path.cmp(&y.path));
    changes
}

/// Read every file under `root` into the store. A file whose size and time
/// match `cached` keeps its hash without being read.
fn snapshot(
    objects: &Path,
    root: &Path,
    cached: Option<&Manifest>,
) -> Result<Manifest, SnapshotError> {
    let mut files = Vec::new();
    walk(root, root, &mut files)?;
    let mut manifest = Manifest::new();
    let mut new_bytes = 0u64;
    for (rel, path, size, modified) in files {
        if size > MAX_FILE_BYTES {
            continue;
        }
        if let Some(old) = cached.and_then(|c| c.get(&rel)) {
            if old.size == size
                && old.modified == modified
                && object_path(objects, &old.hash).exists()
            {
                manifest.insert(rel, old.clone());
                continue;
            }
        }
        // A file that vanished or is locked mid-read is left out: the turn
        // can't be undone for it, the rest still can.
        let Ok(bytes) = fs::read(&path) else { continue };
        let hash = hex(&Sha256::digest(&bytes));
        let object = object_path(objects, &hash);
        if !object.exists() {
            new_bytes += bytes.len() as u64;
            if new_bytes > MAX_NEW_BYTES {
                return Err(SnapshotError::TooLarge);
            }
            if let Some(parent) = object.parent() {
                fs::create_dir_all(parent).map_err(|_| SnapshotError::Failed)?;
            }
            write_atomic(&object, &bytes).map_err(|_| SnapshotError::Failed)?;
        }
        manifest.insert(
            rel,
            Entry {
                hash,
                size: bytes.len() as u64,
                modified,
            },
        );
    }
    Ok(manifest)
}

type Found = (String, PathBuf, u64, u128);

/// Every file under `dir`, skipping [`SKIP_DIRS`] and links.
fn walk(root: &Path, dir: &Path, out: &mut Vec<Found>) -> Result<(), SnapshotError> {
    let entries = fs::read_dir(dir).map_err(|_| SnapshotError::Failed)?;
    for entry in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(entry.path()) else {
            continue;
        };
        let kind = meta.file_type();
        if kind.is_symlink() {
            continue;
        }
        let path = entry.path();
        if kind.is_dir() {
            let name = entry.file_name();
            if SKIP_DIRS.contains(&name.to_string_lossy().as_ref()) {
                continue;
            }
            // A subfolder that can't be read is left out, not fatal.
            let _ = walk(root, &path, out);
        } else if kind.is_file() {
            if out.len() >= MAX_FILES {
                return Err(SnapshotError::TooManyFiles);
            }
            let Ok(rel) = path.strip_prefix(root) else {
                continue;
            };
            let rel = rel
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            let modified = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            out.push((rel, path, meta.len(), modified));
        }
    }
    Ok(())
}

/// The content hash of the file at `path` now, `None` when it doesn't exist.
fn current_hash(path: &Path) -> Result<Option<String>, String> {
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
        Ok(meta) if !meta.is_file() => Err("not a plain file now".into()),
        Ok(meta) if meta.len() > MAX_FILE_BYTES => Ok(Some(String::new())),
        Ok(_) => fs::read(path)
            .map(|b| Some(hex(&Sha256::digest(&b))))
            .map_err(|e| e.to_string()),
    }
}

/// `rel` under `root`, refused when it would step outside.
fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let rel = Path::new(rel);
    if rel.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    Some(root.join(rel))
}

/// Remove folders left empty by deleting `file`, up to (not including) `root`.
fn prune_empty_dirs(root: &Path, file: &Path) {
    let mut dir = file.parent();
    while let Some(d) = dir {
        if d == root || !d.starts_with(root) || fs::remove_dir(d).is_err() {
            break;
        }
        dir = d.parent();
    }
}

fn object_path(objects: &Path, hash: &str) -> PathBuf {
    let (a, b) = hash.split_at(hash.len().min(2));
    objects.join(a).join(b)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(bytes)?;
    }
    fs::rename(&tmp, path).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A conversation or turn id as a file name: kept when plain, hashed otherwise.
fn safe_name(id: &str) -> String {
    let plain = !id.is_empty()
        && id.len() <= 100
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if plain {
        id.to_string()
    } else {
        hex(&Sha256::digest(id.as_bytes()))
    }
}

/// Delete stored content no saved change list uses. Run at startup only,
/// when no turn holds a before-snapshot.
fn collect_garbage(dir: &Path) -> std::io::Result<()> {
    let objects = dir.join("objects");
    if !objects.exists() {
        return Ok(());
    }
    let mut used = std::collections::HashSet::new();
    for chat in fs::read_dir(dir)?.flatten() {
        if chat.file_name() == "objects" || !chat.path().is_dir() {
            continue;
        }
        for file in fs::read_dir(chat.path())?.flatten() {
            let Ok(text) = fs::read_to_string(file.path()) else {
                continue;
            };
            let Ok(record) = serde_json::from_str::<Record>(&text) else {
                continue;
            };
            for c in record.changes {
                used.extend(c.before);
                used.extend(c.after);
            }
        }
    }
    for shard in fs::read_dir(&objects)?.flatten() {
        let prefix = shard.file_name().to_string_lossy().to_string();
        for object in fs::read_dir(shard.path())?.flatten() {
            let hash = format!("{prefix}{}", object.file_name().to_string_lossy());
            if !used.contains(&hash) {
                let _ = fs::remove_file(object.path());
            }
        }
        let _ = fs::remove_dir(shard.path());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, tempfile::TempDir, Checkpoints) {
        let data = tempfile::tempdir().unwrap();
        let folder = tempfile::tempdir().unwrap();
        let store = Checkpoints::new(data.path().join("checkpoints"));
        (data, folder, store)
    }

    fn write(root: &Path, rel: &str, text: &str) {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, text).unwrap();
    }

    fn read(root: &Path, rel: &str) -> Option<String> {
        fs::read_to_string(root.join(rel)).ok()
    }

    #[test]
    fn a_turn_records_added_modified_and_deleted_files_and_undo_puts_them_back() {
        let (_d, folder, store) = setup();
        let root = folder.path();
        write(root, "keep.txt", "same");
        write(root, "edit.txt", "old");
        write(root, "gone/old.txt", "bye");
        write(root, "node_modules/x.js", "dep");

        store.begin("c1", "t1", root);
        write(root, "edit.txt", "new");
        fs::remove_file(root.join("gone/old.txt")).unwrap();
        write(root, "src/added.txt", "hi");
        fs::remove_file(root.join("node_modules/x.js")).unwrap();
        let changes = store.finish("c1", "t1").unwrap();

        assert_eq!(changes.total, 3);
        let kinds: Vec<_> = changes
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.change))
            .collect();
        assert_eq!(
            kinds,
            vec![
                ("edit.txt", FileChangeKind::Modified),
                ("gone/old.txt", FileChangeKind::Deleted),
                ("src/added.txt", FileChangeKind::Added),
            ]
        );

        let report = store.apply("c1", "t1", true).unwrap();
        assert_eq!(report.applied, 3);
        assert!(report.undone);
        assert_eq!(read(root, "edit.txt").as_deref(), Some("old"));
        assert_eq!(read(root, "gone/old.txt").as_deref(), Some("bye"));
        assert!(
            !root.join("src").exists(),
            "the folder the turn made goes too"
        );
        assert_eq!(read(root, "keep.txt").as_deref(), Some("same"));

        let report = store.apply("c1", "t1", false).unwrap();
        assert_eq!(report.applied, 3);
        assert_eq!(read(root, "edit.txt").as_deref(), Some("new"));
        assert_eq!(read(root, "src/added.txt").as_deref(), Some("hi"));
        assert!(!root.join("gone/old.txt").exists());
    }

    #[test]
    fn a_file_changed_since_the_turn_is_left_alone() {
        let (_d, folder, store) = setup();
        let root = folder.path();
        write(root, "a.txt", "1");
        write(root, "b.txt", "1");
        store.begin("c1", "t1", root);
        write(root, "a.txt", "2");
        write(root, "b.txt", "2");
        store.finish("c1", "t1").unwrap();
        // The person edits a.txt after the turn.
        write(root, "a.txt", "mine");

        let report = store.apply("c1", "t1", true).unwrap();
        assert_eq!(report.applied, 1);
        assert_eq!(report.kept, vec!["a.txt".to_string()]);
        assert_eq!(read(root, "a.txt").as_deref(), Some("mine"));
        assert_eq!(read(root, "b.txt").as_deref(), Some("1"));
    }

    #[test]
    fn nothing_changed_means_no_record() {
        let (_d, folder, store) = setup();
        write(folder.path(), "a.txt", "1");
        store.begin("c1", "t1", folder.path());
        assert!(store.finish("c1", "t1").is_none());
        assert!(store.load("c1", "t1").is_none());
        // And a turn that never began has nothing to finish.
        assert!(store.finish("c1", "t2").is_none());
    }

    #[test]
    fn begin_twice_in_a_turn_keeps_the_first_snapshot() {
        let (_d, folder, store) = setup();
        let root = folder.path();
        write(root, "a.txt", "1");
        store.begin("c1", "t1", root);
        write(root, "a.txt", "2");
        store.begin("c1", "t1", root);
        write(root, "a.txt", "3");
        let changes = store.finish("c1", "t1").unwrap();
        assert_eq!(changes.total, 1);
        store.apply("c1", "t1", true).unwrap();
        assert_eq!(read(root, "a.txt").as_deref(), Some("1"));
    }

    #[test]
    fn diff_sides_read_back_both_versions() {
        let (_d, folder, store) = setup();
        let root = folder.path();
        write(root, "a.txt", "before");
        fs::write(root.join("bin.dat"), [0u8, 1, 2]).unwrap();
        store.begin("c1", "t1", root);
        write(root, "a.txt", "after");
        fs::write(root.join("bin.dat"), [0u8, 9]).unwrap();
        store.finish("c1", "t1").unwrap();
        let sides = store.sides("c1", "t1", "a.txt").unwrap();
        assert_eq!(sides.before.as_deref(), Some("before"));
        assert_eq!(sides.after.as_deref(), Some("after"));
        assert!(!sides.binary);
        assert!(store.sides("c1", "t1", "bin.dat").unwrap().binary);
        assert!(store.sides("c1", "t1", "nope.txt").is_err());
    }

    #[test]
    fn too_many_files_says_so() {
        let (_d, folder, store) = setup();
        let root = folder.path();
        for i in 0..=MAX_FILES {
            fs::write(root.join(format!("{i}.txt")), "").unwrap();
        }
        store.begin("c1", "t1", root);
        let changes = store.finish("c1", "t1").unwrap();
        assert_eq!(changes.unavailable, Some(UndoUnavailable::TooManyFiles));
    }

    #[test]
    fn records_outside_the_folder_are_refused_and_garbage_goes() {
        assert!(inside(Path::new("C:/x"), "../evil").is_none());
        assert!(inside(Path::new("C:/x"), "a/../../evil").is_none());
        assert!(inside(Path::new("C:/x"), "a/b.txt").is_some());

        let (data, folder, store) = setup();
        let root = folder.path();
        write(root, "a.txt", "1");
        write(root, "unused.txt", "never changes");
        store.begin("c1", "t1", root);
        write(root, "a.txt", "2");
        store.finish("c1", "t1").unwrap();
        collect_garbage(&data.path().join("checkpoints")).unwrap();
        let unused = hex(&Sha256::digest(b"never changes"));
        assert!(!store.object_path(&unused).exists());
        // What undo needs stays.
        store.apply("c1", "t1", true).unwrap();
        assert_eq!(read(root, "a.txt").as_deref(), Some("1"));
    }

    #[test]
    fn safe_names() {
        assert_eq!(safe_name("conv-1_a"), "conv-1_a");
        assert_eq!(safe_name("../x").len(), 64);
    }
}
