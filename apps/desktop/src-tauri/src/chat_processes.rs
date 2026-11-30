//! Background commands in chat (shell plan S5): dev servers, watchers and
//! other commands that keep running after the tool call returns.
//!
//! `shell` with `background: true` starts one here and answers after a few
//! seconds with its first output. The model reads more, or stops it, with
//! `shell_process`; the person sees each chat's processes in its Running
//! list, with their output and Stop. A process runs like any chat command
//! (in the sandbox unless allowed otherwise) and stops when Stop is pressed,
//! the chat is deleted, or Conduit quits.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::chat_shell::{self, Shell};

/// The tool that reads or stops a background process.
pub const PROCESS_TOOL: &str = "shell_process";
/// Background processes one chat may run at once.
pub const MAX_RUNNING: usize = 5;
/// Longest a background process runs before it is stopped.
const MAX_LIFETIME: Duration = Duration::from_secs(12 * 60 * 60);
/// Output kept per process (the end).
const KEEP_BYTES: usize = 256 * 1024;
/// Most output one `shell_process` read returns to the model.
const MODEL_CHARS: usize = 12_000;
/// How long `shell` waits for a background command's first output.
pub const FIRST_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessState {
    Running,
    Exited,
    Stopped,
}

struct Output {
    /// The kept end of the output.
    bytes: Vec<u8>,
    /// All bytes ever written; `bytes` ends at this offset.
    total: u64,
    /// Offset the model has read up to.
    model_read: u64,
}

struct Status {
    state: ProcessState,
    exit_code: Option<i32>,
}

pub struct Process {
    pub id: String,
    pub conversation_id: String,
    pub command: String,
    pub cwd: String,
    pub sandboxed: bool,
    pub started_at: u64,
    stop: CancellationToken,
    output: Mutex<Output>,
    status: Mutex<Status>,
    done: tokio::sync::Notify,
}

/// A process as the Running list shows it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessView {
    pub id: String,
    pub command: String,
    pub cwd: String,
    pub sandboxed: bool,
    pub state: ProcessState,
    pub exit_code: Option<i32>,
    /// Seconds since the Unix epoch.
    pub started_at: u64,
    /// The end of its output.
    pub output: String,
}

impl Process {
    fn append(&self, chunk: &[u8]) {
        let mut out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        out.bytes.extend_from_slice(chunk);
        out.total += chunk.len() as u64;
        if out.bytes.len() > KEEP_BYTES {
            let cut = out.bytes.len() - KEEP_BYTES;
            out.bytes.drain(..cut);
        }
    }

    fn status(&self) -> (ProcessState, Option<i32>) {
        let s = self.status.lock().unwrap_or_else(|e| e.into_inner());
        (s.state, s.exit_code)
    }

    pub fn running(&self) -> bool {
        self.status().0 == ProcessState::Running
    }

    /// The end of the output, at most `chars` characters.
    fn tail(&self, chars: usize) -> String {
        let out = self.output.lock().unwrap_or_else(|e| e.into_inner());
        last_chars(&String::from_utf8_lossy(&out.bytes), chars)
    }

    pub fn view(&self) -> ProcessView {
        let (state, exit_code) = self.status();
        ProcessView {
            id: self.id.clone(),
            command: self.command.clone(),
            cwd: self.cwd.clone(),
            sandboxed: self.sandboxed,
            state,
            exit_code,
            started_at: self.started_at,
            output: self.tail(16_000),
        }
    }

    /// What the model gets: the state and the output since its last read.
    pub fn for_model(&self) -> Value {
        let (state, exit_code) = self.status();
        let (text, dropped) = {
            let mut out = self.output.lock().unwrap_or_else(|e| e.into_inner());
            let start = out.total - out.bytes.len() as u64;
            let from = out.model_read.max(start);
            let dropped = out.model_read < start;
            let text = String::from_utf8_lossy(&out.bytes[(from - start) as usize..]).into_owned();
            out.model_read = out.total;
            (text, dropped)
        };
        let cut = text.chars().count() > MODEL_CHARS;
        let mut note = String::new();
        if dropped || cut {
            note = "Earlier output was left out; this is the end of what's new.".into();
        }
        json!({
            "process": self.id,
            "command": self.command,
            "state": state,
            "exitCode": exit_code,
            "newOutput": last_chars(&text, MODEL_CHARS),
            "note": if note.is_empty() { Value::Null } else { Value::String(note) },
        })
    }

    pub fn stop(&self) {
        self.stop.cancel();
    }

    /// Wait until it ends or `wait` passes.
    pub async fn settle(&self, wait: Duration) {
        let deadline = tokio::time::Instant::now() + wait;
        while self.running() && tokio::time::Instant::now() < deadline {
            // The done signal wakes it at once; the poll covers a signal
            // sent between the check and the wait.
            let _ = tokio::time::timeout(Duration::from_millis(100), self.done.notified()).await;
        }
    }
}

fn last_chars(text: &str, chars: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(chars)).collect()
}

#[derive(Default)]
struct Registry {
    all: Mutex<HashMap<String, Arc<Process>>>,
    next: AtomicU32,
}

fn registry() -> &'static Registry {
    static REG: OnceLock<Registry> = OnceLock::new();
    REG.get_or_init(Registry::default)
}

/// What a background command needs to start.
pub struct Start<'a> {
    pub conversation_id: &'a str,
    pub shell: &'a Shell,
    pub command: &'a str,
    pub folder: PathBuf,
    pub cwd: PathBuf,
    pub sandboxed: bool,
}

/// Start a background command. Refused when the chat already runs
/// [`MAX_RUNNING`].
pub fn start(start: Start<'_>) -> Result<Arc<Process>, String> {
    let reg = registry();
    let running = list(start.conversation_id)
        .iter()
        .filter(|p| p.running())
        .count();
    if running >= MAX_RUNNING {
        return Err(format!(
            "This chat already runs {MAX_RUNNING} background processes. Stop one with {PROCESS_TOOL} first."
        ));
    }
    let id = format!("p{}", reg.next.fetch_add(1, Ordering::Relaxed) + 1);
    let process = Arc::new(Process {
        id: id.clone(),
        conversation_id: start.conversation_id.to_string(),
        command: start.command.to_string(),
        cwd: start
            .cwd
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string(),
        sandboxed: start.sandboxed,
        started_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0),
        stop: CancellationToken::new(),
        output: Mutex::new(Output {
            bytes: Vec::new(),
            total: 0,
            model_read: 0,
        }),
        status: Mutex::new(Status {
            state: ProcessState::Running,
            exit_code: None,
        }),
        done: tokio::sync::Notify::new(),
    });
    reg.all
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(id, process.clone());

    let shell = start.shell.clone();
    let command = start.command.to_string();
    let (folder, cwd, sandboxed) = (start.folder, start.cwd, start.sandboxed);
    let task_process = process.clone();
    tauri::async_runtime::spawn(async move {
        let p = task_process.clone();
        let sink: chat_shell::OnOutput = Arc::new(move |chunk: &[u8]| p.append(chunk));
        let outcome = chat_shell::run(
            &shell,
            &command,
            &folder,
            &cwd,
            sandboxed,
            MAX_LIFETIME,
            &task_process.stop,
            Some(sink),
        )
        .await;
        {
            let mut status = task_process
                .status
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            match outcome {
                Ok(o) if o.stopped || o.timed_out => status.state = ProcessState::Stopped,
                Ok(o) => {
                    status.state = ProcessState::Exited;
                    status.exit_code = o.exit_code;
                }
                Err(e) => {
                    status.state = ProcessState::Exited;
                    drop(status);
                    task_process.append(format!("\n{e}\n").as_bytes());
                    task_process.done.notify_waiters();
                    return;
                }
            }
        }
        task_process.done.notify_waiters();
    });
    Ok(process)
}

pub fn get(id: &str) -> Option<Arc<Process>> {
    registry()
        .all
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .cloned()
}

/// A chat's processes, oldest first.
pub fn list(conversation_id: &str) -> Vec<Arc<Process>> {
    let mut found: Vec<_> = registry()
        .all
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .filter(|p| p.conversation_id == conversation_id)
        .cloned()
        .collect();
    found.sort_by_key(|p| (p.started_at, p.id[1..].parse::<u32>().unwrap_or(0)));
    found
}

/// Take a finished process off the Running list.
pub fn dismiss(id: &str) {
    let mut all = registry().all.lock().unwrap_or_else(|e| e.into_inner());
    if all.get(id).is_some_and(|p| !p.running()) {
        all.remove(id);
    }
}

/// Stop every process of a chat and forget them (the chat was deleted).
pub fn forget_conversation(conversation_id: &str) {
    let mut all = registry().all.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|_, p| {
        if p.conversation_id == conversation_id {
            p.stop();
            false
        } else {
            true
        }
    });
}

/// Stop every process (Conduit is quitting).
pub fn stop_all() {
    for p in registry()
        .all
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
    {
        p.stop();
    }
}

/// The `shell_process` tool.
pub fn tool_definition() -> provider_core::schema::ToolDefinition {
    provider_core::schema::ToolDefinition {
        tool_id: PROCESS_TOOL.to_string(),
        kind: None,
        host_config: None,
        permission_level: Some(provider_core::schema::PermissionLevel::SideEffectful),
        display_group: Some("Commands".to_string()),
        tenant_scope: None,
        name: PROCESS_TOOL.to_string(),
        description: "Read the new output of a background process started with `shell` \
             (`background: true`), or stop it. Returns its state (running, exited, stopped), \
             its exit code once it ended, and the output since you last read it."
            .to_string(),
        input_schema: json!({
            "type": "object",
            "properties": {
                "id": { "type": "string", "description": "The process id `shell` returned, such as \"p1\"." },
                "action": { "type": "string", "enum": ["output", "stop"], "description": "Read new output, or stop it." }
            },
            "required": ["id", "action"]
        }),
    }
}

/// Run `shell_process` for a chat: only its own processes.
pub async fn execute(conversation_id: &str, arguments: &Value) -> Result<Value, String> {
    let id = arguments
        .get("id")
        .and_then(Value::as_str)
        .ok_or("Give the process id, such as \"p1\".")?;
    let process = get(id)
        .filter(|p| p.conversation_id == conversation_id)
        .ok_or_else(|| format!("No background process {id} in this chat."))?;
    if arguments.get("action").and_then(Value::as_str) == Some("stop") {
        process.stop();
        process.settle(Duration::from_secs(5)).await;
    }
    Ok(process.for_model())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell() -> Shell {
        chat_shell::find_shell().expect("a shell")
    }

    #[tokio::test]
    async fn a_background_command_runs_reports_and_stops() {
        let dir = tempfile::tempdir().unwrap();
        let command = if cfg!(windows) {
            "Write-Output started; Start-Sleep -Seconds 60"
        } else {
            "echo started; sleep 60"
        };
        let sh = shell();
        let p = start(Start {
            conversation_id: "conv-bg",
            shell: &sh,
            command,
            folder: dir.path().to_path_buf(),
            cwd: dir.path().to_path_buf(),
            sandboxed: false,
        })
        .unwrap();
        p.settle(Duration::from_secs(4)).await;
        assert!(p.running());
        let first = p.for_model();
        assert!(first["newOutput"].as_str().unwrap().contains("started"));
        // Read again: nothing new.
        assert_eq!(p.for_model()["newOutput"], "");
        let t0 = std::time::Instant::now();
        let stopped = execute("conv-bg", &json!({ "id": p.id, "action": "stop" }))
            .await
            .unwrap();
        assert_eq!(stopped["state"], "stopped");
        assert!(
            t0.elapsed() < Duration::from_secs(3),
            "stopping took {:?}",
            t0.elapsed()
        );
        // Another chat can't see it.
        assert!(execute("other", &json!({ "id": p.id, "action": "output" }))
            .await
            .is_err());
        dismiss(&p.id);
        assert!(get(&p.id).is_none());
    }

    #[tokio::test]
    async fn a_finished_command_has_its_exit_code() {
        let dir = tempfile::tempdir().unwrap();
        let sh = shell();
        let p = start(Start {
            conversation_id: "conv-bg2",
            shell: &sh,
            command: "exit 3",
            folder: dir.path().to_path_buf(),
            cwd: dir.path().to_path_buf(),
            sandboxed: false,
        })
        .unwrap();
        p.settle(Duration::from_secs(20)).await;
        let view = p.view();
        assert_eq!(view.state, ProcessState::Exited);
        assert_eq!(view.exit_code, Some(3));
        forget_conversation("conv-bg2");
        assert!(list("conv-bg2").is_empty());
    }

    #[test]
    fn output_keeps_the_end_and_says_when_some_was_dropped() {
        let p = Process {
            id: "p0".into(),
            conversation_id: "c".into(),
            command: "x".into(),
            cwd: ".".into(),
            sandboxed: false,
            started_at: 0,
            stop: CancellationToken::new(),
            output: Mutex::new(Output {
                bytes: Vec::new(),
                total: 0,
                model_read: 0,
            }),
            status: Mutex::new(Status {
                state: ProcessState::Running,
                exit_code: None,
            }),
            done: tokio::sync::Notify::new(),
        };
        p.append(&vec![b'a'; KEEP_BYTES]);
        p.append(b"END");
        let read = p.for_model();
        assert!(read["newOutput"].as_str().unwrap().ends_with("aEND"));
        assert!(read["note"].is_string());
    }
}
