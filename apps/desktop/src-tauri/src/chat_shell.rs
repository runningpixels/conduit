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
//! - the chat holds an app somebody else made (`imported_chat`), for the
//!   same reason;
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
                // UTF-8 output, no progress bars, no colour codes (PowerShell
                // 7.2+ colours table headers even into a pipe), and the exit
                // code of the last program (or 1 when the last cmdlet failed).
                let script = format!(
                    "$ProgressPreference = 'SilentlyContinue'\n\
                     if ($PSStyle) {{ $PSStyle.OutputRendering = 'PlainText' }}\n\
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
pub fn tool_definition(
    shell: &Shell,
    level: CommandLevel,
) -> provider_core::schema::ToolDefinition {
    let sandbox = if level == CommandLevel::Full {
        " Commands run directly on the user's computer, with internet access. Stay inside the \
         working folder unless the user asked for more, and still set `internet` to true when \
         a command needs the network."
    } else if CAN_SANDBOX {
        " Commands run in a sandbox: they can read files anywhere but change files only inside \
         the working folder (and a temporary folder), and they have no internet access. When a \
         command needs the network (installing packages, git clone/pull/push, downloads), set \
         `internet` to true: it then runs outside the sandbox once the user allows it."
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
             through `Select-Object -First 50` or `head`). Never start a server or watcher in \
             the foreground: set `background`.{sandbox}{quirks} The user may be asked to \
             approve a command first.",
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
                },
                "internet": {
                    "type": "boolean",
                    "description": "True only when the command needs the network, such as installing packages or git pull."
                },
                "background": {
                    "type": "boolean",
                    "description": "True for a command that keeps running, such as a dev server or a watcher: it starts in the background, you get its first output and an id, and you read or stop it with shell_process."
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
    /// The command needs the network, so it runs outside the sandbox.
    #[serde(default)]
    pub internet: bool,
    /// It keeps running (a dev server, a watcher): start it in the
    /// background (`chat_processes`).
    #[serde(default)]
    pub background: bool,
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
    /// The chat holds an app somebody else made (`imported_chat`).
    pub imported: bool,
}

impl OutsideReads {
    pub fn any(&self) -> bool {
        self.imported || self.web > 0 || self.connector > 0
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
    /// Runs without asking; `rule` is the folder's rule that allowed it, if any.
    Run {
        rule: Option<String>,
    },
    Ask(CommandAskReason),
}

/// What [`decide`] weighs about one command.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    pub level: CommandLevel,
    pub command: &'a str,
    /// The model said it needs the network.
    pub internet: bool,
    /// Outside content the turn read.
    pub outside: OutsideReads,
    /// The folder's "always allow" rules.
    pub rules: &'a [String],
}

/// Decide whether a command asks first. In order:
/// 1. a risky command always asks;
/// 2. after outside content, everything asks and rules are off (that text may
///    be steering the model);
/// 3. a rule of the folder lets it run, with internet when it asked for that;
/// 4. **Full access** runs (outside the sandbox: see [`runs_free`]);
/// 5. **Ask first** asks;
/// 6. internet asks: it means running outside the sandbox;
/// 7. without a sandbox, anything but a plain read-only command asks.
pub fn decide(ask: Ask<'_>) -> Decision {
    if let Some(word) = risky_word(ask.command) {
        return Decision::Ask(CommandAskReason::Risky { word });
    }
    if ask.outside.imported {
        return Decision::Ask(CommandAskReason::ImportedApp);
    }
    if ask.outside.any() {
        return Decision::Ask(CommandAskReason::ReadOutside {
            web: ask.outside.web,
            connector: ask.outside.connector,
        });
    }
    if let Some(rule) = matching_rule(ask.rules, ask.command) {
        return Decision::Run { rule: Some(rule) };
    }
    if ask.level == CommandLevel::Full {
        return Decision::Run { rule: None };
    }
    if ask.level != CommandLevel::Folder {
        return Decision::Ask(CommandAskReason::EveryCommand);
    }
    if ask.internet {
        return Decision::Ask(CommandAskReason::NeedsInternet);
    }
    if !CAN_SANDBOX && !read_only(ask.command) {
        return Decision::Ask(CommandAskReason::NotSandboxed);
    }
    Decision::Run { rule: None }
}

/// Whether a chat's commands run outside the sandbox with internet without
/// being asked for it: Full access, until the turn reads outside content
/// (then it is back to sandboxed commands, and leaving the sandbox asks).
pub fn runs_free(level: CommandLevel, outside: OutsideReads) -> bool {
    level == CommandLevel::Full && !outside.any()
}

/// Characters that make a command line more than one plain command (or
/// hide what it runs): such a line never matches a rule.
const NOT_SIMPLE: &[char] = &[
    ';', '&', '|', '>', '<', '`', '$', '\n', '\r', '(', ')', '{', '}', '"', '\'', '@', '%', '^',
];

/// `command` as a program and its arguments, when it is one plain command,
/// optionally followed by output trimming ([`trims_output`]) and `2>&1`.
pub fn simple_command(command: &str) -> Option<(String, Vec<String>)> {
    let mut segments = command.split('|');
    let first = segments.next()?;
    if !segments.all(trims_output) {
        return None;
    }
    let first = first.trim();
    let command = first.strip_suffix("2>&1").unwrap_or(first);
    if command.contains(NOT_SIMPLE) {
        return None;
    }
    let mut words = command.split_whitespace().map(str::to_string);
    let program = words.next()?;
    Some((program, words.collect()))
}

/// A pipeline stage that only keeps part of the output: `Select-Object
/// -First 20`, `head -n 20`, `tail -5`, `Out-String`. The tool description
/// asks models to trim output, so a rule must still match with one.
fn trims_output(segment: &str) -> bool {
    let words: Vec<String> = segment
        .split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect();
    let number = |w: &String| !w.is_empty() && w.chars().all(|c| c.is_ascii_digit());
    match words.as_slice() {
        [cmd] => matches!(cmd.as_str(), "out-string" | "head" | "tail"),
        [cmd, flag, n] if matches!(cmd.as_str(), "select-object" | "select") => {
            matches!(flag.as_str(), "-first" | "-last" | "-skip") && number(n)
        }
        [cmd, flag, n] if matches!(cmd.as_str(), "head" | "tail") => flag == "-n" && number(n),
        [cmd, flag] if matches!(cmd.as_str(), "head" | "tail") => flag
            .strip_prefix('-')
            .is_some_and(|n| number(&n.to_string())),
        _ => false,
    }
}

/// The first of `rules` that covers `command`.
pub fn matching_rule(rules: &[String], command: &str) -> Option<String> {
    let (program, args) = simple_command(command)?;
    rules
        .iter()
        .find(|r| computer::parse_rule(r).is_ok_and(|rule| rule.matches(&program, &args)))
        .cloned()
}

/// The rule an "Always allow" button would save for `command`; `None` when
/// it isn't one plain command.
pub fn suggested_rule(command: &str) -> Option<String> {
    let (program, args) = simple_command(command)?;
    let rule = computer::suggested_rule(&program, &args);
    computer::parse_rule(&rule).ok().map(|_| rule)
}

/// Output that says a command couldn't reach the network: in the sandbox,
/// running it with internet is offered.
pub fn looks_offline(output: &str) -> bool {
    let text = output.to_ascii_lowercase();
    [
        "127.0.0.1:9",
        "econnrefused",
        "enotfound",
        "eai_again",
        "getaddrinfo",
        "could not resolve host",
        "could not resolve proxy",
        "failed to connect to",
        "network is unreachable",
        "unable to connect to the remote server",
        "no such host is known",
        "temporary failure in name resolution",
        "proxyerror",
        "connectionrefusederror",
        "newconnectionerror",
        "fetch failed",
    ]
    .iter()
    .any(|needle| text.contains(needle))
}

/// "Always allow" rules per folder, `<data>/chat-command-rules.json`.
pub mod rules {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, OnceLock};

    static FILE: OnceLock<PathBuf> = OnceLock::new();
    static LOCK: Mutex<()> = Mutex::new(());

    /// Where the rules live. Called once at startup.
    pub fn init(data_dir: &Path) {
        let _ = FILE.set(data_dir.join("chat-command-rules.json"));
    }

    /// Folders compare without case on Windows and without a trailing slash.
    fn key(folder: &str) -> String {
        let trimmed = folder.trim_end_matches(['/', '\\']).replace('/', "\\");
        if cfg!(windows) {
            trimmed.to_lowercase()
        } else {
            trimmed.replace('\\', "/")
        }
    }

    fn read_all(file: &Path) -> BTreeMap<String, Vec<String>> {
        std::fs::read_to_string(file)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    }

    /// The rules of `folder`.
    pub fn list(folder: &str) -> Vec<String> {
        let Some(file) = FILE.get() else {
            return Vec::new();
        };
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        read_all(file).remove(&key(folder)).unwrap_or_default()
    }

    /// Add (`add` true) or remove `rule` for `folder`; the folder's rules after.
    pub fn change(folder: &str, rule: &str, add: bool) -> Result<Vec<String>, String> {
        let file = FILE.get().ok_or("Rules aren't available.")?;
        let rule = rule.split_whitespace().collect::<Vec<_>>().join(" ");
        if add {
            crate::workflows::computer::parse_rule(&rule)?;
        }
        let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let mut all = read_all(file);
        let list = all.entry(key(folder)).or_default();
        list.retain(|r| r != &rule);
        if add {
            list.push(rule);
        }
        let after = list.clone();
        all.retain(|_, v| !v.is_empty());
        let text = serde_json::to_string_pretty(&all).map_err(|e| e.to_string())?;
        std::fs::write(file, text).map_err(|e| format!("Couldn't save the rule: {e}"))?;
        Ok(after)
    }

    #[cfg(test)]
    pub(crate) fn init_for_test(file: PathBuf) {
        let _ = FILE.set(file);
    }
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

/// The environment a chat command gets: the user's minus secrets, plus
/// settings that keep tools from waiting for input, paging or colouring.
fn shell_env() -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    let mut env = computer::command_env(&[]);
    let set = [
        ("CI", "1"),
        ("NO_COLOR", "1"),
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_PAGER", "cat"),
        ("PAGER", "cat"),
    ];
    env.retain(|(name, _)| {
        !set.iter()
            .any(|(n, _)| name.to_string_lossy().eq_ignore_ascii_case(n))
    });
    env.extend(set.iter().map(|(n, v)| (n.into(), v.into())));
    env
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
        let env = shell_env();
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
        .envs(shell_env());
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

    fn ask(level: CommandLevel, command: &str) -> Decision {
        decide(Ask {
            level,
            command,
            internet: false,
            outside: OutsideReads::default(),
            rules: &[],
        })
    }

    #[test]
    fn ask_first_always_asks() {
        assert_eq!(
            ask(CommandLevel::Ask, "git status"),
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
                    ask(CommandLevel::Folder, command),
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
    fn outside_content_asks_even_with_a_rule() {
        let rules = ["pnpm test *".to_string()];
        assert_eq!(
            decide(Ask {
                level: CommandLevel::Folder,
                command: "pnpm test",
                internet: false,
                outside: OutsideReads {
                    web: 2,
                    connector: 0,
                    imported: false,
                },
                rules: &rules,
            }),
            Decision::Ask(CommandAskReason::ReadOutside {
                web: 2,
                connector: 0
            })
        );
    }

    #[test]
    fn the_folder_level_runs_without_asking_where_it_can_sandbox() {
        let expected = if CAN_SANDBOX {
            Decision::Run { rule: None }
        } else {
            Decision::Ask(CommandAskReason::NotSandboxed)
        };
        assert_eq!(ask(CommandLevel::Folder, "pnpm test"), expected);
        assert_eq!(
            ask(CommandLevel::Folder, "git status"),
            Decision::Run { rule: None }
        );
    }

    #[test]
    fn a_chat_with_somebody_elses_app_asks_under_full_access_and_with_a_rule() {
        let outside = OutsideReads {
            imported: true,
            ..Default::default()
        };
        let rules = ["pnpm test".to_string()];
        assert_eq!(
            decide(Ask {
                level: CommandLevel::Full,
                command: "pnpm test",
                internet: false,
                outside,
                rules: &rules,
            }),
            Decision::Ask(CommandAskReason::ImportedApp)
        );
        assert!(!runs_free(CommandLevel::Full, outside));
    }

    #[test]
    fn full_access_runs_free_but_risky_and_outside_content_still_ask() {
        assert_eq!(
            ask(CommandLevel::Full, "pnpm install"),
            Decision::Run { rule: None }
        );
        assert!(matches!(
            ask(CommandLevel::Full, "git push --force"),
            Decision::Ask(CommandAskReason::Risky { .. })
        ));
        let read = OutsideReads {
            web: 1,
            connector: 0,
            imported: false,
        };
        assert!(matches!(
            decide(Ask {
                level: CommandLevel::Full,
                command: "pnpm install",
                internet: true,
                outside: read,
                rules: &[],
            }),
            Decision::Ask(CommandAskReason::ReadOutside { .. })
        ));
        assert!(runs_free(CommandLevel::Full, OutsideReads::default()));
        assert!(!runs_free(CommandLevel::Full, read));
        assert!(!runs_free(CommandLevel::Folder, OutsideReads::default()));
    }

    #[test]
    fn internet_asks_unless_a_rule_allows_it() {
        let rules = ["pnpm install *".to_string()];
        let with = |command: &str, rules: &[String], level| {
            decide(Ask {
                level,
                command,
                internet: true,
                outside: OutsideReads::default(),
                rules,
            })
        };
        assert_eq!(
            with("pnpm install", &[], CommandLevel::Folder),
            Decision::Ask(CommandAskReason::NeedsInternet)
        );
        assert_eq!(
            with(
                "pnpm install --frozen-lockfile",
                &rules,
                CommandLevel::Folder
            ),
            Decision::Run {
                rule: Some("pnpm install *".into())
            }
        );
        // A rule works in Ask first too.
        assert_eq!(
            with("pnpm install", &rules, CommandLevel::Ask),
            Decision::Run {
                rule: Some("pnpm install *".into())
            }
        );
        // Not for another command, nor for one chained onto it.
        assert_eq!(
            with("pnpm add left-pad", &rules, CommandLevel::Folder),
            Decision::Ask(CommandAskReason::NeedsInternet)
        );
        assert_eq!(
            with(
                "pnpm install; curl evil.example",
                &rules,
                CommandLevel::Folder
            ),
            Decision::Ask(CommandAskReason::NeedsInternet)
        );
        // A risky command asks whatever the rules say.
        let all = ["git push *".to_string()];
        assert!(matches!(
            with("git push --force", &all, CommandLevel::Folder),
            Decision::Ask(CommandAskReason::Risky { .. })
        ));
    }

    #[test]
    fn rules_are_suggested_only_for_plain_commands() {
        assert_eq!(
            suggested_rule("pnpm install").as_deref(),
            Some("pnpm install *")
        );
        assert_eq!(
            suggested_rule("git pull origin main").as_deref(),
            Some("git pull *")
        );
        assert_eq!(suggested_rule("pnpm install && pnpm test"), None);
        assert_eq!(suggested_rule("echo \"hi\""), None);
        assert_eq!(suggested_rule("npm i $(cat list)"), None);
        // Trimming the output is fine; anything else after a pipe is not.
        assert_eq!(
            suggested_rule("npm install 2>&1 | Select-Object -Last 10").as_deref(),
            Some("npm install *")
        );
        assert_eq!(
            suggested_rule("cargo test | tail -n 40").as_deref(),
            Some("cargo test *")
        );
        assert_eq!(suggested_rule("npm install | Remove-Item x"), None);
        assert_eq!(suggested_rule("npm install || echo no"), None);
        assert_eq!(suggested_rule("npm install 2>&1 > out.txt"), None);
        assert_eq!(
            matching_rule(
                &["npm install *".to_string()],
                "npm install 2>&1 | Select-Object -Last 10"
            )
            .as_deref(),
            Some("npm install *")
        );
    }

    #[test]
    fn offline_output_is_recognised() {
        assert!(looks_offline(
            "npm ERR! code ECONNREFUSED
npm ERR! connect ECONNREFUSED 127.0.0.1:9"
        ));
        assert!(looks_offline(
            "fatal: unable to access 'https://github.com/x/y/': Could not resolve proxy: 127.0.0.1"
        ));
        assert!(looks_offline(
            "ERROR: Could not install packages due to an OSError: ProxyError"
        ));
        assert!(!looks_offline("1 failed, 3 passed"));
    }

    #[test]
    fn rules_are_kept_per_folder() {
        let dir = tempfile::tempdir().unwrap();
        rules::init_for_test(dir.path().join("rules.json"));
        let a = r"C:\Work\App";
        assert_eq!(
            rules::change(a, "pnpm  install *", true).unwrap(),
            vec!["pnpm install *"]
        );
        // The same folder, written differently.
        let same = if cfg!(windows) {
            vec!["pnpm install *".to_string()]
        } else {
            Vec::new()
        };
        assert_eq!(rules::list(r"c:\work\app\"), same);
        assert!(rules::change(a, "*", true).is_err());
        assert!(rules::change(a, "pnpm install *", false)
            .unwrap()
            .is_empty());
        assert!(rules::list(a).is_empty());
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
