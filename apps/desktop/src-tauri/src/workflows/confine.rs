//! Keeping an agent's commands inside a folder, on Windows, without admin
//! rights or an install (computer-use spec §8; shell plan §11, S0 spike
//! 2026-11-29).
//!
//! A command runs under a **Low integrity** copy of the user's own token. It
//! can read what the user can, but Windows' "no write up" rule stops it
//! writing anything labelled higher — which is everything the user owns,
//! unless it is labelled Low. Conduit labels the work folder Low (inherited by
//! everything inside it, including files made later) and a per-run temp
//! folder. The process runs in a **job object** that kills every process it
//! started when the command ends or runs out of time, and whose network rate
//! is throttled to almost nothing; proxy variables pointing nowhere make most
//! tools fail at once instead of timing out (a soft "no network": real
//! blocking needs AppContainer, which also stops reading the user's profile).
//!
//! Labelling walks the whole tree (about 15 s per 50,000 files), so a folder
//! is labelled once and **stays labelled** until [`release`] or
//! [`release_all`] (when commands are turned off). The labelled folders are
//! listed in a file in the app's data folder ([`init`]), so a crash or
//! restart doesn't forget them. Setting a label needs `WRITE_OWNER` on the
//! folder; where the user only has Modify (a typical second drive), Conduit
//! first grants the user that one right on the folder, and takes it back on
//! release.
//!
//! The S0 spike chose this over the earlier write-restricted token, which
//! broke node's piped child processes (named pipes get a fixed default DACL
//! the restricted check can't pass) and rustc's named objects. Known limits:
//! Git Bash (MSYS) can't start, since it creates objects in
//! `BaseNamedObjects`; `%USERPROFILE%\AppData\LocalLow` is writable, as for
//! every Low process; other Low-integrity programs could write a labelled
//! folder; a command can end (not tamper with) the user's other processes;
//! and Windows' own TLS (curl over HTTPS, PowerShell web requests) needs the
//! network anyway. A workflow can turn confinement off for programs that break
//! (`ComputerConfig::allow_outside`), and the runner recognises such failures
//! (`computer::kept_in_failure`).

use std::collections::BTreeMap;
use std::ffi::{c_void, OsString};
use std::io::Read;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::FromRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
    HLOCAL, WAIT_TIMEOUT,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSidToSidW, GetExplicitEntriesFromAclW, GetNamedSecurityInfoW, SetEntriesInAclW,
    SetNamedSecurityInfoW, EXPLICIT_ACCESS_W, GRANT_ACCESS, REVOKE_ACCESS, SE_FILE_OBJECT,
    TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows::Win32::Security::{
    AddMandatoryAce, DuplicateTokenEx, EqualSid, GetLengthSid, GetTokenInformation, InitializeAcl,
    SecurityImpersonation, SetTokenInformation, TokenIntegrityLevel, TokenPrimary, TokenUser, ACL,
    ACL_REVISION, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, LABEL_SECURITY_INFORMATION,
    OBJECT_INHERIT_ACE, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES, SID_AND_ATTRIBUTES,
    SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT,
    TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL, TOKEN_QUERY, TOKEN_USER,
};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    JobObjectNetRateControlInformation, SetInformationJobObject, TerminateJobObject,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECT_NET_RATE_CONTROL_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_NET_RATE_CONTROL_ENABLE,
    JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH,
};
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::{
    CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken, ResumeThread,
    WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOW,
};

/// The Low mandatory level.
const LOW_INTEGRITY_SID: &str = "S-1-16-4096";
/// `SYSTEM_MANDATORY_LABEL_NO_WRITE_UP`.
const NO_WRITE_UP: u32 = 0x1;
/// The one right the user is granted on a folder they can't relabel.
const WRITE_OWNER: u32 = 0x0008_0000;
const GENERIC_READ: u32 = 0x8000_0000;
/// `MAXIMUM_ALLOWED`, for duplicating this process's token.
const MAXIMUM_ALLOWED: u32 = 0x0200_0000;
/// The job's network cap, in bytes a second: low enough to count as off.
const NET_BYTES_PER_SEC: u64 = 8;
/// A proxy nothing listens on: tools that honour proxy variables fail at once
/// instead of waiting out the throttled connection.
const DEAD_PROXY: &str = "http://127.0.0.1:9";

/// What a confined command produced.
pub struct Confined {
    pub exit_code: Option<i32>,
    pub output: Vec<u8>,
    pub timed_out: bool,
    pub stopped: bool,
}

/// Called with each piece of output as it arrives.
pub type OnOutput = Arc<dyn Fn(&[u8]) + Send + Sync>;

fn wide(s: &std::ffi::OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

/// A path without the `\\?\` prefix, as Win32 APIs and people expect it.
fn plain(p: &Path) -> PathBuf {
    let text = p.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text).to_string())
}

/// A SID from its string form; freed with `LocalFree` by [`Sid`]'s drop.
struct Sid(PSID);

impl Sid {
    fn parse(text: &str) -> Result<Self, String> {
        let w = wide(std::ffi::OsStr::new(text));
        let mut sid = PSID::default();
        unsafe { ConvertStringSidToSidW(PCWSTR(w.as_ptr()), &mut sid) }
            .map_err(|e| format!("SID {text}: {e}"))?;
        Ok(Self(sid))
    }
}

impl Drop for Sid {
    fn drop(&mut self) {
        unsafe {
            let _ = LocalFree(Some(HLOCAL(self.0 .0)));
        }
    }
}

/// An owned handle, closed on drop.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

/// The current user's SID.
fn user_sid() -> Result<Sid, String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)
            .map_err(|e| e.to_string())?;
        let token = Owned(token);
        let mut length = 0u32;
        let _ = GetTokenInformation(token.0, TokenUser, None, 0, &mut length);
        let mut buffer = vec![0u8; length as usize];
        GetTokenInformation(
            token.0,
            TokenUser,
            Some(buffer.as_mut_ptr() as *mut c_void),
            length,
            &mut length,
        )
        .map_err(|e| e.to_string())?;
        let user = &*(buffer.as_ptr() as *const TOKEN_USER);
        let mut text = PWSTR::null();
        windows::Win32::Security::Authorization::ConvertSidToStringSidW(user.User.Sid, &mut text)
            .map_err(|e| e.to_string())?;
        let string = text.to_string().map_err(|e| e.to_string())?;
        let _ = LocalFree(Some(HLOCAL(text.0 as *mut c_void)));
        Sid::parse(&string)
    }
}

fn user_entry(
    sid: PSID,
    rights: u32,
    mode: windows::Win32::Security::Authorization::ACCESS_MODE,
) -> EXPLICIT_ACCESS_W {
    EXPLICIT_ACCESS_W {
        grfAccessPermissions: rights,
        grfAccessMode: mode,
        grfInheritance: SUB_CONTAINERS_AND_OBJECTS_INHERIT,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: PWSTR(sid.0 as *mut u16),
            ..Default::default()
        },
    }
}

/// Whether the folder's own (explicit, not inherited) DACL names `sid`.
fn has_explicit_entry(path: &[u16], sid: &Sid) -> Result<bool, String> {
    unsafe {
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        GetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut dacl),
            None,
            &mut descriptor,
        )
        .ok()
        .map_err(|e| format!("reading the folder's permissions: {e}"))?;
        let mut count = 0u32;
        let mut entries: *mut EXPLICIT_ACCESS_W = std::ptr::null_mut();
        let read = GetExplicitEntriesFromAclW(dacl, &mut count, &mut entries);
        let mut found = false;
        if read.is_ok() && !entries.is_null() {
            for entry in std::slice::from_raw_parts(entries, count as usize) {
                if entry.Trustee.TrusteeForm == TRUSTEE_IS_SID
                    && EqualSid(PSID(entry.Trustee.ptstrName.0 as *mut c_void), sid.0).is_ok()
                {
                    found = true;
                }
            }
            let _ = LocalFree(Some(HLOCAL(entries as *mut c_void)));
        }
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        read.ok()
            .map_err(|e| format!("reading the folder's permissions: {e}"))?;
        Ok(found)
    }
}

/// Grant or revoke the user's explicit, inherited `WRITE_OWNER` on `dir`.
fn user_write_owner(path: &[u16], user: &Sid, grant: bool) -> Result<(), String> {
    unsafe {
        let mut old: *mut ACL = std::ptr::null_mut();
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        GetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            None,
            None,
            Some(&mut old),
            None,
            &mut descriptor,
        )
        .ok()
        .map_err(|e| format!("reading the folder's permissions: {e}"))?;
        let entry = user_entry(
            user.0,
            WRITE_OWNER,
            if grant { GRANT_ACCESS } else { REVOKE_ACCESS },
        );
        let mut updated: *mut ACL = std::ptr::null_mut();
        let set = SetEntriesInAclW(Some(&[entry]), Some(old), &mut updated)
            .ok()
            .map_err(|e| format!("changing the folder's permissions: {e}"))
            .and_then(|()| {
                SetNamedSecurityInfoW(
                    PCWSTR(path.as_ptr()),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    None,
                    None,
                    Some(updated),
                    None,
                )
                .ok()
                .map_err(|e| format!("saving the folder's permissions: {e}"))
            });
        if !updated.is_null() {
            let _ = LocalFree(Some(HLOCAL(updated as *mut c_void)));
        }
        let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        set
    }
}

/// Label `dir` Low, inherited by everything in it (`low`), or take the label
/// off (`!low`). Walks the whole tree. `Err(true)` means access was denied.
fn set_label(path: &[u16], low: bool) -> Result<(), (bool, String)> {
    unsafe {
        let mut buffer = [0u8; 64];
        let acl = buffer.as_mut_ptr() as *mut ACL;
        InitializeAcl(acl, buffer.len() as u32, ACL_REVISION)
            .map_err(|e| (false, format!("making a label: {e}")))?;
        if low {
            let sid = Sid::parse(LOW_INTEGRITY_SID).map_err(|e| (false, e))?;
            AddMandatoryAce(
                acl,
                ACL_REVISION,
                OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                NO_WRITE_UP,
                sid.0,
            )
            .map_err(|e| (false, format!("making a label: {e}")))?;
        }
        let result = SetNamedSecurityInfoW(
            PCWSTR(path.as_ptr()),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            None,
            None,
            None,
            Some(acl),
        );
        if result.is_ok() {
            Ok(())
        } else {
            let denied = result.0 == 5;
            Err((
                denied,
                format!("labelling the folder: {}", result.to_hresult().message()),
            ))
        }
    }
}

/// A folder that must never be labelled: a drive root, the user's profile or
/// anything above it, or a system folder. Labelling those would let every
/// Low process write them.
fn refuse_reason(folder: &Path) -> Option<&'static str> {
    let lower = |p: &Path| p.to_string_lossy().trim_end_matches('\\').to_lowercase();
    let target = lower(folder);
    if folder.parent().is_none() || target.len() <= 3 {
        return Some("a whole drive can't be a sandboxed folder");
    }
    for var in [
        "USERPROFILE",
        "SystemRoot",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
    ] {
        if let Some(dir) = std::env::var_os(var) {
            let dir = lower(Path::new(&dir));
            let inside_system =
                var != "USERPROFILE" && (target == dir || target.starts_with(&format!("{dir}\\")));
            let above_profile =
                var == "USERPROFILE" && (dir == target || dir.starts_with(&format!("{target}\\")));
            if inside_system {
                return Some("system folders can't be sandboxed folders");
            }
            if above_profile {
                return Some("your whole user folder can't be a sandboxed folder");
            }
        }
    }
    None
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
struct Labelled {
    /// Whether Conduit granted the user `WRITE_OWNER` to set the label.
    #[serde(default)]
    write_owner_added: bool,
}

#[derive(Default)]
struct Registry {
    file: Option<PathBuf>,
    /// Lower-cased folder path → its record.
    folders: BTreeMap<String, (PathBuf, Labelled)>,
}

impl Registry {
    fn save(&self) {
        let Some(file) = &self.file else { return };
        let list: BTreeMap<String, Labelled> = self
            .folders
            .values()
            .map(|(path, entry)| (path.to_string_lossy().to_string(), entry.clone()))
            .collect();
        match serde_json::to_vec_pretty(&list) {
            Ok(bytes) => {
                if let Err(e) = std::fs::write(file, bytes) {
                    tracing::warn!(error = %e, "could not save the sandboxed folder list");
                }
            }
            Err(e) => tracing::warn!(error = %e, "could not save the sandboxed folder list"),
        }
    }
}

static LABELLED: Mutex<Option<Registry>> = Mutex::new(None);

fn key(folder: &Path) -> String {
    folder
        .to_string_lossy()
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Read the list of labelled folders from `data_dir` (call once at startup).
pub fn init(data_dir: &Path) {
    let file = data_dir.join("sandboxed-folders.json");
    let mut registry = Registry {
        file: Some(file.clone()),
        folders: BTreeMap::new(),
    };
    if let Ok(bytes) = std::fs::read(&file) {
        if let Ok(list) = serde_json::from_slice::<BTreeMap<String, Labelled>>(&bytes) {
            for (path, entry) in list {
                let path = PathBuf::from(path);
                registry.folders.insert(key(&path), (path, entry));
            }
        }
    }
    if let Ok(mut slot) = LABELLED.lock() {
        *slot = Some(registry);
    }
}

/// The folders labelled for confined commands.
pub fn labelled_folders() -> Vec<PathBuf> {
    LABELLED
        .lock()
        .ok()
        .and_then(|slot| {
            slot.as_ref()
                .map(|r| r.folders.values().map(|(p, _)| p.clone()).collect())
        })
        .unwrap_or_default()
}

/// Label `folder` for confined commands, unless it already is. Slow the first
/// time on a big folder (it walks the tree); instant afterwards.
pub fn prepare(folder: &Path) -> Result<(), String> {
    let folder = plain(folder);
    let mut slot = LABELLED
        .lock()
        .map_err(|_| "the sandboxed folder list is unavailable".to_string())?;
    let registry = slot.get_or_insert_with(Registry::default);
    if registry.folders.contains_key(&key(&folder)) {
        return Ok(());
    }
    if let Some(reason) = refuse_reason(&folder) {
        return Err(format!(
            "{} can't be sandboxed: {reason}.",
            folder.display()
        ));
    }
    let path = wide(folder.as_os_str());
    let mut entry = Labelled::default();
    match set_label(&path, true) {
        Ok(()) => {}
        Err((true, _)) => {
            // Modify but not Full control: grant the user WRITE_OWNER on this
            // folder, unless the folder already names them (then a later
            // revoke would take away more than Conduit added).
            let user = user_sid()?;
            if has_explicit_entry(&path, &user)? {
                return Err(format!(
                    "{} can't be sandboxed: you need full control of it.",
                    folder.display()
                ));
            }
            user_write_owner(&path, &user, true)?;
            entry.write_owner_added = true;
            if let Err((_, e)) = set_label(&path, true) {
                let _ = user_write_owner(&path, &user, false);
                return Err(format!("{} can't be sandboxed: {e}", folder.display()));
            }
        }
        Err((false, e)) => return Err(format!("{} can't be sandboxed: {e}", folder.display())),
    }
    registry.folders.insert(key(&folder), (folder, entry));
    registry.save();
    Ok(())
}

fn unlabel(folder: &Path, entry: &Labelled) -> Result<(), String> {
    let path = wide(folder.as_os_str());
    if !folder.exists() {
        return Ok(());
    }
    let label = set_label(&path, false).map_err(|(_, e)| e);
    if entry.write_owner_added {
        user_write_owner(&path, &user_sid()?, false)?;
    }
    label
}

/// Take the label off `folder` (when commands stop using it).
pub fn release(folder: &Path) -> Result<(), String> {
    let folder = plain(folder);
    let mut slot = LABELLED
        .lock()
        .map_err(|_| "the sandboxed folder list is unavailable".to_string())?;
    let Some(registry) = slot.as_mut() else {
        return Ok(());
    };
    let Some((path, entry)) = registry.folders.remove(&key(&folder)) else {
        return Ok(());
    };
    let result = unlabel(&path, &entry);
    if result.is_err() {
        registry.folders.insert(key(&path), (path, entry));
    }
    registry.save();
    result
}

/// Take the label off every folder (when commands are turned off).
pub fn release_all() -> Result<(), String> {
    let folders = labelled_folders();
    let mut first_error = None;
    for folder in folders {
        if let Err(e) = release(&folder) {
            tracing::warn!(error = %e, folder = %folder.display(), "could not take a sandbox label off");
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// A Low integrity copy of this process's token.
fn low_token() -> Result<Owned, String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &mut token,
        )
        .map_err(|e| e.to_string())?;
        let token = Owned(token);
        let mut low = HANDLE::default();
        DuplicateTokenEx(
            token.0,
            TOKEN_ACCESS_MASK(MAXIMUM_ALLOWED),
            None,
            SecurityImpersonation,
            TokenPrimary,
            &mut low,
        )
        .map_err(|e| format!("copying the token: {e}"))?;
        let low = Owned(low);
        let sid = Sid::parse(LOW_INTEGRITY_SID)?;
        let label = TOKEN_MANDATORY_LABEL {
            Label: SID_AND_ATTRIBUTES {
                Sid: sid.0,
                // SE_GROUP_INTEGRITY
                Attributes: 0x20,
            },
        };
        SetTokenInformation(
            low.0,
            TokenIntegrityLevel,
            &label as *const _ as *const c_void,
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32 + GetLengthSid(sid.0),
        )
        .map_err(|e| format!("lowering the token: {e}"))?;
        Ok(low)
    }
}

/// Quote one argument the way Windows programs split their command line.
pub(crate) fn quote(arg: &str) -> String {
    if !arg.is_empty() && !arg.contains([' ', '\t', '"']) {
        return arg.to_string();
    }
    let mut quoted = String::from("\"");
    let mut slashes = 0;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                quoted.push_str(&"\\".repeat(slashes * 2 + 1));
                quoted.push('"');
                slashes = 0;
            }
            _ => {
                quoted.push_str(&"\\".repeat(slashes));
                slashes = 0;
                quoted.push(c);
            }
        }
    }
    quoted.push_str(&"\\".repeat(slashes * 2));
    quoted.push('"');
    quoted
}

/// The command line for `program args`. A batch file (`npm.cmd`) runs through
/// `cmd /c`, which reads `&`, `|`, `%` and the like as commands, so an
/// argument with any of them is refused rather than escaped.
fn command_line(program: &Path, args: &[String]) -> Result<String, String> {
    let is_batch = program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    let shown = program.to_string_lossy();
    let mut line = quote(&shown);
    for arg in args {
        if is_batch && arg.contains(['&', '|', '<', '>', '^', '%', '!', '"', '\n', '\r']) {
            return Err(format!(
                "\u{201c}{}\u{201d} is a batch file, and an argument has characters it would treat as commands.",
                program.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()
            ));
        }
        line.push(' ');
        line.push_str(&quote(arg));
    }
    if is_batch {
        let cmd =
            std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".to_string());
        Ok(format!("{} /d /s /c \"{line}\"", quote(&cmd)))
    } else {
        Ok(line)
    }
}

/// A Windows environment block: `NAME=value\0…\0\0`, sorted by name.
fn environment_block(env: &[(OsString, OsString)]) -> Vec<u16> {
    let mut sorted: Vec<&(OsString, OsString)> = env.iter().collect();
    sorted.sort_by_key(|(name, _)| name.to_string_lossy().to_uppercase());
    let mut block = Vec::new();
    for (name, value) in sorted {
        block.extend(name.encode_wide());
        block.push('=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

/// Run `program args` in `cwd` (inside `folder`), able to write only in
/// `folder` and a temp folder of its own, with `env`, no input, and almost no
/// network; the whole process tree ends when it does, runs out of `timeout`,
/// or `stop` is cancelled. `on_output` sees the output as it comes. Labels
/// `folder` first if it isn't yet ([`prepare`]). Blocking: call it from a
/// blocking thread.
#[allow(clippy::too_many_arguments)]
pub fn run(
    program: &Path,
    args: &[String],
    cwd: &Path,
    folder: &Path,
    mut env: Vec<(OsString, OsString)>,
    timeout: Duration,
    max_output: usize,
    stop: &tokio_util::sync::CancellationToken,
    on_output: Option<OnOutput>,
) -> Result<Confined, String> {
    let folder = plain(folder);
    let cwd = plain(cwd);
    let line = command_line(&plain(program), args)?;
    prepare(&folder)?;

    // A temp folder of its own, the only other place it may write; caches
    // that would go under the user's profile go there too.
    let temp = std::env::temp_dir().join(format!("conduit-run-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&temp).map_err(|e| format!("making a temp folder: {e}"))?;
    struct Remove(PathBuf);
    impl Drop for Remove {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _remove = Remove(temp.clone());
    set_label(&wide(temp.as_os_str()), true).map_err(|(_, e)| e)?;
    let dead = PathBuf::from(DEAD_PROXY);
    let redirect = [
        ("TEMP", temp.clone()),
        ("TMP", temp.clone()),
        ("npm_config_cache", temp.join("npm-cache")),
        ("PIP_CACHE_DIR", temp.join("pip-cache")),
        ("HTTP_PROXY", dead.clone()),
        ("HTTPS_PROXY", dead.clone()),
        ("ALL_PROXY", dead.clone()),
        ("NODE_USE_ENV_PROXY", PathBuf::from("1")),
        // Loopback skips the dead proxy, so a command can reach a dev server
        // the chat started (the job throttle still applies).
        ("NO_PROXY", PathBuf::from("localhost,127.0.0.1,::1")),
    ];
    env.retain(|(name, _)| {
        !redirect
            .iter()
            .any(|(r, _)| name.to_string_lossy().eq_ignore_ascii_case(r))
    });
    env.extend(
        redirect
            .iter()
            .map(|(name, path)| (OsString::from(name), path.clone().into_os_string())),
    );

    let token = low_token()?;

    unsafe {
        let job = Owned(CreateJobObjectW(None, PCWSTR::null()).map_err(|e| e.to_string())?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job.0,
            JobObjectExtendedLimitInformation,
            &limits as *const _ as *const c_void,
            std::mem::size_of_val(&limits) as u32,
        )
        .map_err(|e| e.to_string())?;
        let net = JOBOBJECT_NET_RATE_CONTROL_INFORMATION {
            MaxBandwidth: NET_BYTES_PER_SEC,
            ControlFlags: JOB_OBJECT_NET_RATE_CONTROL_ENABLE
                | JOB_OBJECT_NET_RATE_CONTROL_MAX_BANDWIDTH,
            ..Default::default()
        };
        if let Err(e) = SetInformationJobObject(
            job.0,
            JobObjectNetRateControlInformation,
            &net as *const _ as *const c_void,
            std::mem::size_of_val(&net) as u32,
        ) {
            tracing::warn!(error = %e, "could not cap a confined command's network");
        }

        // Its output (stdout and stderr together) comes through one pipe;
        // its input is NUL.
        let inherit = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: true.into(),
        };
        let (mut read, mut write) = (HANDLE::default(), HANDLE::default());
        CreatePipe(&mut read, &mut write, Some(&inherit), 0).map_err(|e| e.to_string())?;
        let write = Owned(write);
        SetHandleInformation(read, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))
            .map_err(|e| e.to_string())?;
        let reader_handle = read.0 as usize;
        let null = Owned(
            CreateFileW(
                PCWSTR(wide(std::ffi::OsStr::new("NUL")).as_ptr()),
                GENERIC_READ,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                Some(&inherit),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
            .map_err(|e| e.to_string())?,
        );

        let startup = STARTUPINFOW {
            cb: std::mem::size_of::<STARTUPINFOW>() as u32,
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: null.0,
            hStdOutput: write.0,
            hStdError: write.0,
            ..Default::default()
        };
        let mut line = wide(std::ffi::OsStr::new(&line));
        let cwd = wide(cwd.as_os_str());
        let block = environment_block(&env);
        let mut process = PROCESS_INFORMATION::default();
        let created = CreateProcessAsUserW(
            Some(token.0),
            PCWSTR::null(),
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            CREATE_SUSPENDED | CREATE_NO_WINDOW | CREATE_UNICODE_ENVIRONMENT,
            Some(block.as_ptr() as *const c_void),
            PCWSTR(cwd.as_ptr()),
            &startup,
            &mut process,
        );
        drop(write);
        drop(null);
        // From here the reader owns the read end.
        let reader = std::thread::spawn(move || {
            let mut file = std::fs::File::from_raw_handle(reader_handle as *mut c_void);
            let mut output = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                match file.read(&mut chunk) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(on_output) = &on_output {
                            on_output(&chunk[..n]);
                        }
                        let room = max_output.saturating_sub(output.len());
                        output.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
            output
        });
        if let Err(e) = created {
            let _ = reader.join();
            return Err(format!("The command couldn't start: {e}"));
        }
        let process_handle = Owned(process.hProcess);
        let _thread = Owned(process.hThread);
        if let Err(e) = AssignProcessToJobObject(job.0, process_handle.0) {
            let _ = TerminateJobObject(job.0, 1);
            return Err(format!("The command couldn't be contained: {e}"));
        }
        ResumeThread(process.hThread);

        let started = Instant::now();
        let mut timed_out = false;
        let mut stopped = false;
        loop {
            if WaitForSingleObject(process_handle.0, 200) != WAIT_TIMEOUT {
                break;
            }
            if stop.is_cancelled() {
                stopped = true;
                break;
            }
            if started.elapsed() >= timeout {
                timed_out = true;
                break;
            }
        }
        let mut code = 0u32;
        let exited =
            !timed_out && !stopped && GetExitCodeProcess(process_handle.0, &mut code).is_ok();
        // Whatever it left running goes too.
        let _ = TerminateJobObject(job.0, 1);
        drop(job);
        let output = reader.join().unwrap_or_default();
        Ok(Confined {
            exit_code: exited.then_some(code as i32),
            output,
            timed_out,
            stopped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env() -> Vec<(OsString, OsString)> {
        std::env::vars_os().collect()
    }

    fn cmd() -> PathBuf {
        PathBuf::from(
            std::env::var("ComSpec").unwrap_or_else(|_| r"C:\Windows\System32\cmd.exe".into()),
        )
    }

    #[test]
    fn writes_go_only_inside_the_folder() {
        let folder = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let inside_file = folder.path().join("ok.txt");
        std::fs::create_dir(folder.path().join("sub")).unwrap();
        let nested = folder.path().join("sub").join("old.txt");
        std::fs::write(&nested, "before").unwrap();
        let outside_file = outside.path().join("nope.txt");
        // (Temp paths have no spaces; cmd reads quotes its own way.)
        let script = format!(
            "echo in> {} & echo out> {} & echo after> {}",
            inside_file.display(),
            outside_file.display(),
            nested.display()
        );
        let ran = run(
            &cmd(),
            &["/c".to_string(), script],
            folder.path(),
            folder.path(),
            env(),
            Duration::from_secs(20),
            1 << 20,
            &stop,
            None,
        )
        .unwrap();
        assert!(!ran.timed_out);
        assert!(
            inside_file.exists(),
            "{}",
            String::from_utf8_lossy(&ran.output)
        );
        assert!(
            !outside_file.exists(),
            "a write outside the folder got through"
        );
        assert!(
            std::fs::read_to_string(&nested)
                .unwrap()
                .starts_with("after"),
            "a file that was already in the folder couldn't be changed"
        );
        // The folder stays labelled until it's released.
        assert!(labelled_folders()
            .iter()
            .any(|p| key(p) == key(&plain(folder.path()))));
        release(folder.path()).unwrap();
        assert!(!labelled_folders()
            .iter()
            .any(|p| key(p) == key(&plain(folder.path()))));
    }

    #[test]
    fn output_arrives_while_it_runs() {
        let folder = tempfile::tempdir().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let sink = seen.clone();
        let ran = run(
            &cmd(),
            &["/c".to_string(), "echo hello".to_string()],
            folder.path(),
            folder.path(),
            env(),
            Duration::from_secs(20),
            1 << 20,
            &stop,
            Some(Arc::new(move |bytes: &[u8]| {
                sink.lock().unwrap().extend_from_slice(bytes)
            })),
        )
        .unwrap();
        release(folder.path()).unwrap();
        assert_eq!(ran.exit_code, Some(0));
        assert!(String::from_utf8_lossy(&seen.lock().unwrap()).contains("hello"));
    }

    /// A folder where the user has Modify but not Full control (a typical
    /// second drive) gets `WRITE_OWNER` first, and loses it on release.
    /// `CONFINE_MODIFY_ONLY_DIR=E:\some\scratch cargo test -- --ignored`.
    #[test]
    #[ignore = "needs a folder with Modify-only rights"]
    fn a_modify_only_folder_is_labelled_and_restored() {
        let base = PathBuf::from(std::env::var("CONFINE_MODIFY_ONLY_DIR").unwrap());
        let folder = base.join(format!("confine-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        let nested = folder.join("sub").join("old.txt");
        std::fs::write(&nested, "before").unwrap();
        let user = user_sid().unwrap();
        let path = wide(folder.as_os_str());
        assert!(!has_explicit_entry(&path, &user).unwrap());
        let stop = tokio_util::sync::CancellationToken::new();
        let ran = run(
            &cmd(),
            &[
                "/c".to_string(),
                format!("echo after> {}", nested.display()),
            ],
            &folder,
            &folder,
            env(),
            Duration::from_secs(20),
            1 << 20,
            &stop,
            None,
        )
        .unwrap();
        assert_eq!(
            ran.exit_code,
            Some(0),
            "{}",
            String::from_utf8_lossy(&ran.output)
        );
        assert!(std::fs::read_to_string(&nested)
            .unwrap()
            .starts_with("after"));
        let added = LABELLED.lock().unwrap().as_ref().unwrap().folders[&key(&folder)]
            .1
            .write_owner_added;
        assert!(
            added,
            "the folder was labelled without the WRITE_OWNER step"
        );
        release(&folder).unwrap();
        assert!(
            !has_explicit_entry(&path, &user).unwrap(),
            "WRITE_OWNER was left behind"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn whole_drives_and_the_profile_are_refused() {
        assert!(refuse_reason(Path::new(r"C:\")).is_some());
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            let profile = PathBuf::from(profile);
            assert!(refuse_reason(&profile).is_some());
            assert!(refuse_reason(profile.parent().unwrap()).is_some());
            assert!(refuse_reason(&profile.join("code").join("app")).is_none());
        }
        if let Some(windows) = std::env::var_os("SystemRoot") {
            assert!(refuse_reason(&PathBuf::from(windows).join("Temp")).is_some());
        }
    }

    #[test]
    fn a_timeout_ends_the_whole_tree() {
        let folder = tempfile::tempdir().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let started = Instant::now();
        let ran = run(
            &cmd(),
            &["/c".to_string(), "ping -n 30 127.0.0.1 > nul".to_string()],
            folder.path(),
            folder.path(),
            env(),
            Duration::from_millis(800),
            1 << 20,
            &stop,
            None,
        )
        .unwrap();
        release(folder.path()).unwrap();
        assert!(ran.timed_out);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn batch_files_refuse_arguments_cmd_would_run() {
        let line = command_line(Path::new(r"C:\x\npm.cmd"), &["test".to_string()]).unwrap();
        assert!(line.contains("/d /s /c"), "{line}");
        assert!(command_line(Path::new(r"C:\x\npm.cmd"), &["a&calc".to_string()]).is_err());
        assert!(command_line(Path::new(r"C:\x\git.exe"), &["a&b".to_string()]).is_ok());
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote(r#"say "hi""#), r#""say \"hi\"""#);
    }
}
