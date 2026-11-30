//! Commands in chat (shell plan S1): the `shell` tool runs a command line in
//! the chat's working folder.
//!
//! The sandbox is the boundary, not rules about the command text. On Windows
//! a command runs in `workflows::confine`'s sandbox: it writes only inside
//! the folder and has (almost) no network, so in **Work in this folder** it
//! runs without asking. It asks when:
//! - the chat is set to **Ask first**;
//! - the command looks destructive or ends other programs ([`risky_word`]),
//!   a heuristic that only ever adds an ask;
//! - the turn has read outside content (web pages, connector results): that
//!   text may be telling the model what to run, and a sandboxed command can
//!   still read your files;
//! - this computer has no sandbox yet (macOS, Linux), unless the command is
//!   a plain read-only one ([`read_only`]);
//! - a sandboxed run failed in a way that suggests the sandbox broke it, and
//!   running it outside is offered.
//!
//! On Windows the shell is PowerShell (7 when installed, else 5.1); Git Bash
//! can't start inside the sandbox. Elsewhere it is the user's shell, run
//! without its startup files.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::workflows::computer;

/// The tool's name.
pub const SHELL_TOOL: &str = "shell";
/// Default and longest time a chat command may run.
pub const DEFAULT_TIMEOUT_SECS: u64 = 120;
pub const MAX_TIMEOUT_SECS: u64 = 600;
/// Output read from a command before the rest is dropped.
const MAX_OUTPUT_BYTES: usize = 4 * 1024 * 1024;

pub use provider_core::schema::{CommandAskReason, CommandLevel};

/// Whether commands run sandboxed on this computer.
pub const CAN_SANDBOX: bool = cfg!(windows);

/// The shell commands run in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shell {
    pub program: PathBuf,
    pub kind: ShellKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellKind {
    /// PowerShell 7 (`pwsh`).
    Pwsh,
    /// Windows PowerShell 5.1.
    WindowsPowerShell,
    /// A POSIX shell (`$SHELL`, else `/bin/sh`).
    Posix,
}

impl Shell {
    /// The shell's name as the model is told it.
    pub fn label(&self) -> String {
        match self.kind {
            ShellKind::Pwsh => "PowerShell 7".to_string(),
            ShellKind::WindowsPowerShell => "Windows PowerShell 5.1".to_string(),
            ShellKind::Posix => self
                .program
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "sh".to_string()),
        }
    }

    /// The arguments that run `command` without profiles or prompts.
    pub fn args(&self, command: &str) -> Vec<String> {
        match self.kind {
            ShellKind::Pwsh | ShellKind::WindowsPowerShell => {
                use base64::Engine;
                // UTF-8 output, no progress bars, and the exit code of the
                // last program (or 1 when the last cmdlet failed).
                let script = format!(
                    "$ProgressPreference = 'SilentlyContinue'\n\
                     [Console]::OutputEncoding = [System.Text.Encoding]::UTF8\n\
                     $OutputEncoding = [System.Text.Encoding]::UTF8\n\
                     $global:LASTEXITCODE = $null\n\
                     {command}\n\
                     $conduitOk = $?\n\
                     if ($null -ne $global:LASTEXITCODE) {{ exit $global:LASTEXITCODE }} elseif (-not $conduitOk) {{ exit 1 }}"
                );
                let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
                vec![
                    "-NoLogo".to_string(),
                    "-NoProfile".to_string(),
                    "-NonInteractive".to_string(),
                    "-ExecutionPolicy".to_string(),
                    "Bypass".to_string(),
                    "-EncodedCommand".to_string(),
                    base64::engine::general_purpose::STANDARD.encode(utf16),
                ]
            }
            ShellKind::Posix => vec!["-c".to_string(), command.to_string()],
        }
    }
}

/// The shell to use here, if one can be found.
pub fn find_shell() -> Option<Shell> {
    #[cfg(windows)]
    {
        // PowerShell 7 from its installer, not the Store alias (an app
        // execution alias may not start from a sandboxed token).
        let path_var = std::env::var_os("PATH").unwrap_or_default();
        let from_path = std::env::split_paths(&path_var)
            .filter(|dir| !dir.to_string_lossy().to_lowercase().contains("windowsapps"))
            .map(|dir| dir.join("pwsh.exe"))
            .find(|p| p.is_file());
        let program_files = std::env::var_os("ProgramFiles")
            .map(|p| {
                PathBuf::from(p)
                    .join("PowerShell")
                    .join("7")
                    .join("pwsh.exe")
            })
            .filter(|p| p.is_file());
        if let Some(program) = from_path.or(program_files) {
            return Some(Shell {
                program,
                kind: ShellKind::Pwsh,
            });
        }
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        let program = PathBuf::from(root)
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        program.is_file().then_some(Shell {
            program,
            kind: ShellKind::WindowsPowerShell,
        })
    }
    #[cfg(not(windows))]
    {
        let program = std::env::var_os("SHELL")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute() && p.is_file())
            .unwrap_or_else(|| PathBuf::from("/bin/sh"));
        Some(Shell {
            program,
            kind: ShellKind::Posix,
        })
    }
}

/// The tool definition the model sees, naming the shell and where it runs.
pub fn tool_definition(shell: &Shell) -> provider_core::schema::ToolDefinition {
    let sandbox = if CAN_SANDBOX {
        " Commands run in a sandbox: they can read files anywhere but change files only inside \
         the working folder (and a temporary folder), and they have no internet access, so \
         installing packages or fetching from the network fails; if a command needs that, say so \
         instead of retrying."
    } else {
        ""
    };
    let quirks = match shell.kind {
        ShellKind::WindowsPowerShell => {
            " This is Windows PowerShell 5.1: `&&` and `||` don't exist (use `;` and check \
             `$LASTEXITCODE`)."
        }
        ShellKind::Pwsh => " Use PowerShell syntax (`;` or `&&` between commands).",
        ShellKind::Posix => "",
    };
    provider_core::schema::ToolDefinition {
        tool_id: SHELL_TOOL.to_string(),
        kind: None,
        host_config: None,
        permission_level: Some(provider_core::schema::PermissionLevel::SideEffectful),
        display_group: Some("Commands".to_string()),
        tenant_scope: None,
        name: SHELL_TOOL.to_string(),
        description: format!(
            "Run a command line in {} in the working folder, and get its output and exit code. \
             Use it to run tests, builds, linters, git, and scripts, and to look around the \
             project. It has no input: commands that wait for a prompt or open an editor will \
             time out, so pass flags that skip prompts. Keep output short (for example pipe \
             through `Select-Object -First 50` or `head`).{sandbox}{quirks} The user may be \
             asked to approve a command first.",
            shell.label()
        ),
        input_schema: json!({
            "type": "object",
            "properties": {
                "command": {
                    "type": "string",
                    "description": "The command line to run."
                },
                "why": {
                    "type": "string",
                    "description": "One short sentence for the user: what this command is for."
                },
                "cwd": {
                    "type": "string",
                    "description": "A subfolder of the working folder to run in (optional)."
                },
                "timeoutSeconds": {
                    "type": "integer",
                    "description": format!(
                        "How long it may run, in seconds (default {DEFAULT_TIMEOUT_SECS}, at most {MAX_TIMEOUT_SECS})."
                    )
                }
            },
            "required": ["command", "why"]
        }),
    }
}

/// The `shell` tool's arguments.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShellInput {
    pub command: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub cwd: Option<String>,
    #[serde(default)]
    pub timeout_seconds: Option<u64>,
}

impl ShellInput {
    pub fn timeout(&self) -> Duration {
        Duration::from_secs(
            self.timeout_seconds
                .unwrap_or(DEFAULT_TIMEOUT_SECS)
                .clamp(1, MAX_TIMEOUT_SECS),
        )
    }
}

/// Outside content the turn has read: what may be steering the model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OutsideReads {
    /// Web searches, pages and browser reads.
    pub web: u32,
    /// Connector tool results.
    pub connector: u32,
}

impl OutsideReads {
    pub fn any(&self) -> bool {
        self.web > 0 || self.connector > 0
    }

    /// Count a tool the turn called, if it brings outside content in.
    pub fn saw(&mut self, kind: OutsideKind) {
        match kind {
            OutsideKind::Web => self.web += 1,
            OutsideKind::Connector => self.connector += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutsideKind {
    Web,
    Connector,
}

/// Whether a command runs straight away or asks first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    Run,
    Ask(CommandAskReason),
}

/// Decide whether `command` asks first, in a chat at `level`, after the turn
/// read `outside` content.
pub fn decide(level: CommandLevel, command: &str, outside: OutsideReads) -> Decision {
    if level != CommandLevel::Folder {
        return Decision::Ask(CommandAskReason::EveryCommand);
    }
    if let Some(word) = risky_word(command) {
        return Decision::Ask(CommandAskReason::Risky { word });
    }
    if outside.any() {
        return Decision::Ask(CommandAskReason::ReadOutside {
            web: outside.web,
            connector: outside.connector,
        });
    }
    if !CAN_SANDBOX && !read_only(command) {
        return Decision::Ask(CommandAskReason::NotSandboxed);
    }
    Decision::Run
}

/// Programs that delete, reset or end programs, with the flags that make
/// them so (empty: always). Only ever adds an ask: the sandbox is the
/// boundary; this catches damage inside the folder (which nothing undoes
/// yet) and ending your other programs (which the sandbox allows).
const RISKY: &[(&str, &[&str])] = &[
    ("remove-item", &["-recurse", "-r"]),
    ("ri", &["-recurse", "-r"]),
    ("rm", &["-rf", "-fr", "-r", "-recurse", "-rfv", "-rv"]),
    ("del", &["/s", "-recurse", "-r"]),
    ("erase", &["/s"]),
    ("rmdir", &[]),
    ("rd", &[]),
    ("stop-process", &[]),
    ("spps", &[]),
    ("kill", &[]),
    ("taskkill", &[]),
    ("killall", &[]),
    ("pkill", &[]),
    ("format-volume", &[]),
    ("clear-disk", &[]),
    ("shutdown", &[]),
    ("restart-computer", &[]),
    ("stop-computer", &[]),
    ("diskpart", &[]),
    ("set-executionpolicy", &[]),
    ("remove-itemproperty", &[]),
    ("reg", &["delete"]),
];

/// git subcommands that throw work away, with the words that make them so.
const RISKY_GIT: &[(&str, &[&str])] = &[
    ("reset", &["--hard"]),
    ("clean", &[]),
    ("push", &["--force", "-f", "--force-with-lease"]),
    ("checkout", &["."]),
    ("restore", &["."]),
    ("stash", &["drop", "clear"]),
    ("branch", &["-d", "-D"]),
];

/// What makes `command` risky ("rm -rf", "Stop-Process", "git reset --hard"),
/// if anything.
pub fn risky_word(command: &str) -> Option<String> {
    let lowered = command.to_lowercase();
    let segments = lowered.split([';', '|', '&', '\n', '\r', '(', ')', '{', '}']);
    for segment in segments {
        let words: Vec<&str> = segment.split_whitespace().collect();
        let Some(first) = words.first() else { continue };
        // `C:\x\taskkill.exe`, `/bin/rm`.
        let program = first
            .rsplit(['\\', '/'])
            .next()
            .unwrap_or(first)
            .trim_end_matches(".exe");
        if program == "git" {
            let Some(sub) = words.get(1) else { continue };
            for (name, flags) in RISKY_GIT {
                if sub == name && (flags.is_empty() || words[2..].iter().any(|w| flags.contains(w)))
                {
                    let flag = words[2..].iter().find(|w| flags.contains(w));
                    return Some(match flag {
                        Some(flag) => format!("git {name} {flag}"),
                        None => format!("git {name}"),
                    });
                }
            }
            continue;
        }
        for (name, flags) in RISKY {
            if program != *name {
                continue;
            }
            if flags.is_empty() {
                return Some((*name).to_string());
            }
            if let Some(flag) = words[1..].iter().find(|w| flags.contains(w)) {
                return Some(format!("{name} {flag}"));
            }
        }
    }
    None
}

/// A plain read-only command: one program from a short list, no shell
/// operators. Only used where there's no sandbox.
pub fn read_only(command: &str) -> bool {
    if command.contains([';', '&', '|', '>', '<', '`', '$', '\n', '\r', '(', ')']) {
        return false;
    }
    let mut words = command.split_whitespace();
    let Some(first) = words.next() else {
        return false;
    };
    match first {
        "ls" | "pwd" | "cat" | "head" | "tail" | "wc" | "rg" | "grep" | "which" | "echo"
        | "file" | "stat" | "tree" | "du" | "env" => true,
        "git" => matches!(
            words.next(),
            Some("status" | "diff" | "log" | "show" | "branch" | "remote")
        ),
        _ => false,
    }
}

/// What a command produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    pub exit_code: Option<i32>,
    /// The start and end of the output (stdout and stderr together).
    pub output: String,
    pub timed_out: bool,
    pub stopped: bool,
    pub sandboxed: bool,
    pub duration: Duration,
}

impl Outcome {
    /// What the model gets back.
    pub fn for_model(&self) -> Value {
        json!({
            "exitCode": self.exit_code,
            "output": self.output,
            "timedOut": self.timed_out,
            "sandboxed": self.sandboxed,
            "seconds": (self.duration.as_secs_f64() * 10.0).round() / 10.0,
        })
    }

    /// Whether the sandbox probably caused the failure, so running it once
    /// outside is worth offering.
    pub fn failed_in_sandbox(&self) -> bool {
        self.sandboxed
            && computer::kept_in_failure(&computer::Ran {
                exit_code: self.exit_code,
                output: self.output.clone(),
                timed_out: self.timed_out,
                duration: self.duration,
            })
            .is_some()
    }
}

/// Called with output as it arrives.
pub type OnOutput = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// Run `command` in `cwd` (inside `folder`), sandboxed when `sandboxed` (on
/// Windows), with no input and the environment minus secrets. The whole
/// process tree ends when it does, runs out of `timeout`, or `stop` fires.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    shell: &Shell,
    command: &str,
    folder: &Path,
    cwd: &Path,
    sandboxed: bool,
    timeout: Duration,
    stop: &tokio_util::sync::CancellationToken,
    on_output: Option<OnOutput>,
) -> Result<Outcome, String> {
    let args = shell.args(command);
    let started = Instant::now();
    #[cfg(windows)]
    if sandboxed {
        let (program, cwd, folder) = (
            shell.program.clone(),
            cwd.to_path_buf(),
            folder.to_path_buf(),
        );
        let env = computer::command_env(&[]);
        let stop = stop.clone();
        let ran = tokio::task::spawn_blocking(move || {
            crate::workflows::confine::run(
                &program,
                &args,
                &cwd,
                &folder,
                env,
                timeout,
                MAX_OUTPUT_BYTES,
                &stop,
                on_output,
            )
        })
        .await
        .map_err(|e| e.to_string())??;
        return Ok(Outcome {
            exit_code: ran.exit_code,
            output: computer::head_and_tail(&String::from_utf8_lossy(&ran.output)),
            timed_out: ran.timed_out,
            stopped: ran.stopped,
            sandboxed: true,
            duration: started.elapsed(),
        });
    }
    let _ = (folder, sandboxed);
    run_open(
        &shell.program,
        &args,
        cwd,
        timeout,
        stop,
        on_output,
        started,
    )
    .await
}

/// [`run`] outside the sandbox, streaming stdout and stderr as they come.
async fn run_open(
    program: &Path,
    args: &[String],
    cwd: &Path,
    timeout: Duration,
    stop: &tokio_util::sync::CancellationToken,
    on_output: Option<OnOutput>,
    started: Instant,
) -> Result<Outcome, String> {
    use tokio::io::AsyncReadExt;

    let mut command = tokio::process::Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true)
        .env_clear()
        .envs(computer::command_env(&[]));
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("The command couldn't start: {e}"))?;
    let pid = child.id();
    let output = Arc::new(std::sync::Mutex::new(Vec::<u8>::new()));
    let pump = |pipe: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
        let output = output.clone();
        let on_output = on_output.clone();
        async move {
            let Some(mut pipe) = pipe else { return };
            let mut chunk = [0u8; 8192];
            loop {
                match pipe.read(&mut chunk).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if let Some(on_output) = &on_output {
                            on_output(&chunk[..n]);
                        }
                        let mut all = output.lock().unwrap_or_else(|e| e.into_inner());
                        let room = MAX_OUTPUT_BYTES.saturating_sub(all.len());
                        all.extend_from_slice(&chunk[..n.min(room)]);
                    }
                }
            }
        }
    };
    let stdout = child
        .stdout
        .take()
        .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>);
    let stderr = child
        .stderr
        .take()
        .map(|p| Box::new(p) as Box<dyn tokio::io::AsyncRead + Unpin + Send>);
    let waited = async {
        tokio::join!(pump(stdout), pump(stderr));
        child.wait().await
    };
    let (status, timed_out, stopped) = tokio::select! {
        status = waited => (status.ok(), false, false),
        _ = tokio::time::sleep(timeout) => {
            computer::kill_tree(pid);
            (None, true, false)
        }
        _ = stop.cancelled() => {
            computer::kill_tree(pid);
            (None, false, true)
        }
    };
    let text =
        String::from_utf8_lossy(&output.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    Ok(Outcome {
        exit_code: status.and_then(|s| s.code()),
        output: computer::head_and_tail(&text),
        timed_out,
        stopped,
        sandboxed: false,
        duration: started.elapsed(),
    })
}

/// The folder a command runs in: `cwd` inside `root`, or `root` itself.
pub fn command_folder(root: &Path, cwd: Option<&str>) -> Result<PathBuf, String> {
    let root = std::fs::canonicalize(root)
        .map_err(|e| format!("The working folder {} isn't available: {e}", root.display()))?;
    let Some(cwd) = cwd.map(str::trim).filter(|c| !c.is_empty() && *c != ".") else {
        return Ok(root);
    };
    let joined = if Path::new(cwd).is_absolute() {
        PathBuf::from(cwd)
    } else {
        root.join(cwd)
    };
    let resolved = std::fs::canonicalize(&joined)
        .map_err(|_| format!("There's no folder {cwd} in the working folder."))?;
    if !resolved.starts_with(&root) {
        return Err(format!("{cwd} is outside the working folder."));
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ask_first_always_asks() {
        assert_eq!(
            decide(CommandLevel::Ask, "git status", OutsideReads::default()),
            Decision::Ask(CommandAskReason::EveryCommand)
        );
    }

    #[test]
    fn risky_words_ask_even_in_the_folder() {
        for command in [
            "Remove-Item -Recurse -Force build",
            "Remove-Item  -Recurse dist",
            "rm -rf node_modules",
            "git reset --hard HEAD~1",
            "git clean -fdx",
            "Get-Process node | Stop-Process",
            "taskkill /F /IM node.exe",
            "spps -Name code",
            "kill 1234",
        ] {
            assert!(
                matches!(
                    decide(CommandLevel::Folder, command, OutsideReads::default()),
                    Decision::Ask(CommandAskReason::Risky { .. })
                ),
                "{command}"
            );
        }
        for command in [
            "pnpm test",
            "cargo build",
            "git status; git diff --stat",
            "Get-ChildItem -Recurse -Filter *.ts | Select-Object -First 20",
            "npm run skill-check",
        ] {
            assert_eq!(risky_word(command), None, "{command}");
        }
    }

    #[test]
    fn outside_content_asks() {
        assert_eq!(
            decide(
                CommandLevel::Folder,
                "pnpm test",
                OutsideReads {
                    web: 2,
                    connector: 0
                }
            ),
            Decision::Ask(CommandAskReason::ReadOutside {
                web: 2,
                connector: 0
            })
        );
    }

    #[test]
    fn the_folder_level_runs_without_asking_where_it_can_sandbox() {
        let expected = if CAN_SANDBOX {
            Decision::Run
        } else {
            Decision::Ask(CommandAskReason::NotSandboxed)
        };
        assert_eq!(
            decide(CommandLevel::Folder, "pnpm test", OutsideReads::default()),
            expected
        );
        assert_eq!(
            decide(CommandLevel::Folder, "git status", OutsideReads::default()),
            Decision::Run
        );
    }

    #[test]
    fn read_only_is_one_plain_program() {
        assert!(read_only("git status"));
        assert!(read_only("ls -la src"));
        assert!(!read_only("git push"));
        assert!(!read_only("cat a > b"));
        assert!(!read_only("ls; rm x"));
        assert!(!read_only("echo $(whoami)"));
    }

    #[test]
    fn cwd_stays_inside_the_folder() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("web")).unwrap();
        let canon = std::fs::canonicalize(root.path()).unwrap();
        assert_eq!(command_folder(root.path(), None).unwrap(), canon);
        assert_eq!(
            command_folder(root.path(), Some("web")).unwrap(),
            canon.join("web")
        );
        assert!(command_folder(root.path(), Some("..")).is_err());
        assert!(command_folder(root.path(), Some("missing")).is_err());
    }

    #[tokio::test]
    async fn a_command_runs_and_reports_its_exit_code() {
        let Some(shell) = find_shell() else { return };
        let folder = tempfile::tempdir().unwrap();
        let stop = tokio_util::sync::CancellationToken::new();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        let command = match shell.kind {
            ShellKind::Posix => "echo hello; exit 3",
            _ => "Write-Output hello; cmd /c exit 3",
        };
        let outcome = run(
            &shell,
            command,
            folder.path(),
            folder.path(),
            CAN_SANDBOX,
            Duration::from_secs(60),
            &stop,
            Some(Arc::new(move |b: &[u8]| {
                sink.lock().unwrap().extend_from_slice(b)
            })),
        )
        .await
        .unwrap();
        #[cfg(windows)]
        let _ = crate::workflows::confine::release(folder.path());
        assert_eq!(outcome.exit_code, Some(3), "{}", outcome.output);
        assert!(outcome.output.contains("hello"), "{}", outcome.output);
        assert!(String::from_utf8_lossy(&seen.lock().unwrap()).contains("hello"));
        assert_eq!(outcome.sandboxed, CAN_SANDBOX);
    }
}
