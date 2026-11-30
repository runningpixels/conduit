//! Settings, credentials, diagnostics, and app-path commands.

use crate::{
    credentials::CredentialSummary,
    diagnostics::{self, DiagnosticsExport},
    local_data::{self, WipeScope},
    state::{AppSettings, AppState, SettingsPatch},
};
use provider_core::schema::{AppError, CredentialRequest};
use serde::{Deserialize, Serialize};
use tauri::State;

// ---------------------------------------------------------------------------
// App paths
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppPathsPayload {
    pub root: String,
    pub settings_file: String,
    pub database: String,
    pub attachments: String,
    pub artifacts: String,
    pub logs: String,
    pub diagnostics: String,
    pub updates: String,
    pub streams: String,
}

#[tauri::command]
pub fn get_app_paths(state: State<'_, AppState>) -> Result<AppPathsPayload, AppError> {
    let paths = &state.paths;
    Ok(AppPathsPayload {
        root: paths.root.to_string_lossy().to_string(),
        settings_file: paths.settings_file.to_string_lossy().to_string(),
        database: paths.database.to_string_lossy().to_string(),
        attachments: paths.attachments.to_string_lossy().to_string(),
        artifacts: paths.artifacts.to_string_lossy().to_string(),
        logs: paths.logs.to_string_lossy().to_string(),
        diagnostics: paths.diagnostics.to_string_lossy().to_string(),
        updates: paths.updates.to_string_lossy().to_string(),
        streams: paths.streams.to_string_lossy().to_string(),
    })
}

// ---------------------------------------------------------------------------
// Settings
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, AppError> {
    Ok(state.settings()?)
}

#[tauri::command]
pub fn update_settings(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    patch: SettingsPatch,
) -> Result<AppSettings, AppError> {
    let close_to_tray = patch.close_to_tray;
    // The quick-ask shortcut is registered before it is saved, so a key
    // another app holds is refused here and Settings shows why. A whole-
    // settings save carries the shortcut unchanged: only a change touches the
    // OS (to retry one that failed at startup, clear it and set it again).
    let shortcut_change = match &patch.quick_ask_shortcut {
        Some(next) => {
            let next = next
                .as_deref()
                .map(crate::quick_ask::validate_shortcut)
                .transpose()?;
            let current = state.settings()?.quick_ask_shortcut;
            (next != current).then_some((current, next))
        }
        None => None,
    };
    if let Some((current, next)) = &shortcut_change {
        crate::quick_ask::apply_shortcut(&app, current.as_deref(), next.as_deref())?;
    }
    let settings = match state.update_settings(patch) {
        Ok(settings) => settings,
        Err(error) => {
            // Not saved: put the registered shortcut back as it was.
            if let Some((current, next)) = &shortcut_change {
                let _ = crate::quick_ask::apply_shortcut(&app, next.as_deref(), current.as_deref());
            }
            return Err(error);
        }
    };
    if let Some(enabled) = close_to_tray {
        crate::tray::ensure_tray(&app, enabled)
            .map_err(|e| AppError::from(format!("failed to update the tray icon: {e}")))?;
        // Starting at sign-in only makes sense into the tray; with no tray it
        // would open a window every sign-in, so turning the tray off drops it.
        if !enabled {
            use tauri_plugin_autostart::ManagerExt;
            let _ = app.autolaunch().disable();
        }
    }
    // With commands off for workflows and chats alike, no folder needs its
    // sandbox label any more: take them off (it walks each tree, so not here).
    #[cfg(windows)]
    {
        let computer = settings.workflow_computer.clone().unwrap_or_default();
        if !computer.enabled
            && !computer.chat_commands
            && !crate::workflows::confine::labelled_folders().is_empty()
        {
            std::thread::spawn(|| {
                if let Err(e) = crate::workflows::confine::release_all() {
                    tracing::warn!(error = %e, "could not take every sandbox label off");
                }
            });
        }
    }
    Ok(settings)
}

/// ADR-008: folder picker for workspace tools runs entirely on the Rust side
/// (renderer never gets `dialog:default`). Returns the absolute path, or
/// `null` when the user cancels.
#[tauri::command]
pub async fn pick_workspace_folder(app: tauri::AppHandle) -> Result<Option<String>, AppError> {
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .set_title("Choose workspace folder")
        .pick_folder(move |folder| {
            let _ = tx.send(folder);
        });

    let picked = rx
        .await
        .map_err(|_| "the folder dialog closed without a response".to_string())?;

    picked
        .map(|file_path| {
            file_path
                .into_path()
                .map(|p| p.to_string_lossy().to_string())
                .map_err(|err| {
                    AppError::from(format!("failed to resolve the picked folder path: {err}"))
                })
        })
        .transpose()
}

// ---------------------------------------------------------------------------
// Onboarding state
// ---------------------------------------------------------------------------

/// Phase 6 M6.4: serializable view of the migration-recovery info.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MigrationRecoveryInfo {
    pub backup_path: String,
    pub error: String,
    /// Whether the backup is still on disk. False once the user discards it —
    /// the dialog then stops offering a delete that would do nothing.
    pub backup_exists: bool,
    /// Total size of every recovery backup next to the database, so the UI can
    /// tell the user what discarding actually frees.
    pub backup_bytes: u64,
}

/// Phase 6 M6.4: first-run onboarding state.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OnboardingState {
    pub onboarding_completed: bool,
    pub has_provider_credential: bool,
    pub migration_recovery: Option<MigrationRecoveryInfo>,
}

#[tauri::command]
pub fn get_onboarding_state(state: State<'_, AppState>) -> Result<OnboardingState, AppError> {
    let settings = state.settings()?;
    Ok(OnboardingState {
        onboarding_completed: settings.onboarding_completed,
        has_provider_credential: state.has_any_provider_credential(),
        migration_recovery: state.migration_recovery().map(|r| MigrationRecoveryInfo {
            backup_path: r.backup_path.display().to_string(),
            error: r.error.clone(),
            backup_exists: r.backup_path.exists(),
            backup_bytes: local_data::backup_bytes(&state.paths.database),
        }),
    })
}

// ---------------------------------------------------------------------------
// Migration recovery
// ---------------------------------------------------------------------------

/// Dismiss the migration-recovery dialog and continue with the fresh store.
///
/// The backup file is deliberately left alone: acknowledging that a migration
/// failed is not consent to delete the only copy of the user's data. Use
/// [`discard_migration_backup`] for that.
#[tauri::command]
pub fn acknowledge_migration_recovery(state: State<'_, AppState>) -> Result<(), AppError> {
    state.clear_migration_recovery();
    local_data::clear_failure_marker(&state.paths.database);
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemovalReportPayload {
    pub removed_paths: Vec<String>,
    pub freed_bytes: u64,
}

impl From<local_data::RemovalReport> for RemovalReportPayload {
    fn from(report: local_data::RemovalReport) -> Self {
        Self {
            removed_paths: report.removed_paths,
            freed_bytes: report.freed_bytes,
        }
    }
}

/// Delete the recovery backups and dismiss the dialog.
///
/// Safe to run in-session — the backups are inert copies nothing holds open.
/// The live (fresh) store is untouched, so the user stays in the app.
#[tauri::command]
pub fn discard_migration_backup(
    state: State<'_, AppState>,
) -> Result<RemovalReportPayload, AppError> {
    let report = local_data::discard_backups(&state.paths.database);
    state.clear_migration_recovery();
    Ok(report.into())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingWipeResult {
    /// Always true — the wipe is applied on next launch, never in place. The
    /// field exists so the renderer reads intent rather than assuming it.
    pub requires_restart: bool,
    /// Size the wipe is expected to free, measured now.
    pub estimated_bytes: u64,
}

/// Schedule a local-data wipe for the next launch.
///
/// `scope` is `"conversations"` (chats, attachments, artifacts, stream
/// journals, and every backup — settings and keychain keys survive) or
/// `"everything"` (also settings, logs, diagnostics, exports, connector
/// working dirs — a first-run state). Keychain secrets are never removed.
///
/// Nothing is deleted here. The SQLite pool holds the live database open for
/// the whole session and Windows will not unlink an open file, so the delete is
/// deferred to startup where the handles are closed. Call `restart_app` next.
#[tauri::command]
pub fn request_local_data_wipe(
    state: State<'_, AppState>,
    scope: String,
) -> Result<PendingWipeResult, AppError> {
    let scope = WipeScope::parse(&scope)?;
    let estimated_bytes = local_data::backup_bytes(&state.paths.database)
        + std::fs::metadata(&state.paths.database)
            .map(|m| m.len())
            .unwrap_or(0);
    local_data::request_wipe(&state.paths, scope)?;
    Ok(PendingWipeResult {
        requires_restart: true,
        estimated_bytes,
    })
}

/// Abandon a scheduled wipe (the user backed out of the restart).
#[tauri::command]
pub fn cancel_local_data_wipe(state: State<'_, AppState>) -> Result<(), AppError> {
    local_data::cancel_pending_wipe(&state.paths);
    Ok(())
}

/// Restart the app process.
///
/// The recovery dialog used to call `window.location.reload()`, which reloads
/// the webview but leaves the Rust process — and its startup state — exactly as
/// it was. Only a real process restart re-runs migrations and applies a pending
/// wipe. `request_restart` routes through `RunEvent::ExitRequested` so the
/// connector-shutdown backstop in `main.rs` still runs.
#[tauri::command]
pub fn restart_app(app: tauri::AppHandle) -> Result<(), AppError> {
    app.request_restart();
    Ok(())
}

// ---------------------------------------------------------------------------
// Provider credentials
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn save_provider_credential(
    state: State<'_, AppState>,
    request: CredentialRequest,
) -> Result<CredentialSummary, AppError> {
    let store = state.credential_store();
    let summary = store.save_provider_secret(&request.provider_id, &request.secret)?;
    Ok(summary)
}

#[tauri::command]
pub fn load_provider_credential_reference(
    state: State<'_, AppState>,
    provider_id: String,
) -> Result<CredentialSummary, AppError> {
    let store = state.credential_store();
    Ok(CredentialSummary {
        provider_id: provider_id.clone(),
        credential_ref: store.reference(&provider_id),
        // Reports whether a secret is *available*, not which backend holds it;
        // the reference above is what names the backend.
        stored_in_keychain: store.has_provider_secret(&provider_id),
    })
}

// ---------------------------------------------------------------------------
// Provider descriptors
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderDescriptorPayload {
    pub id: String,
    pub display_name: String,
    pub default_base_url: Option<String>,
    pub credential_mode: String,
    pub is_local: bool,
    pub show_base_url_field: bool,
    pub tier: u8,
    pub description: Option<String>,
}

fn credential_mode_label(mode: provider_core::CredentialMode) -> &'static str {
    match mode {
        provider_core::CredentialMode::None => "none",
        provider_core::CredentialMode::Optional => "optional",
        provider_core::CredentialMode::Required => "required",
    }
}

#[tauri::command]
pub fn list_provider_descriptors() -> Vec<ProviderDescriptorPayload> {
    provider_core::list_descriptors()
        .iter()
        .map(|d| ProviderDescriptorPayload {
            id: d.id.to_string(),
            display_name: d.display_name.to_string(),
            default_base_url: d.default_base_url.map(str::to_string),
            credential_mode: credential_mode_label(d.credential_mode).to_string(),
            is_local: d.is_local,
            show_base_url_field: d.show_base_url_field,
            tier: d.tier,
            description: d.description.map(str::to_string),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Diagnostics
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn export_diagnostics(state: State<'_, AppState>) -> Result<DiagnosticsExport, AppError> {
    let settings = state.settings()?;
    Ok(diagnostics::export(&state.paths, &settings)?)
}

/// Phase 6 M6.5: read the one-time diagnostics-export disclosure flag.
#[tauri::command]
pub fn get_diagnostics_disclosure_acknowledged(
    state: State<'_, AppState>,
) -> Result<bool, AppError> {
    Ok(state.diagnostics_disclosure_acknowledged())
}

/// Phase 6 M6.5: persist the one-time diagnostics-export disclosure acknowledgement.
#[tauri::command]
pub fn acknowledge_diagnostics_disclosure(state: State<'_, AppState>) -> Result<(), AppError> {
    Ok(state.acknowledge_diagnostics_disclosure()?)
}

// ---------------------------------------------------------------------------
// Reveal in file manager
// ---------------------------------------------------------------------------

/// Reveal the app's **exports** directory in the OS file manager.
#[tauri::command]
#[allow(deprecated)]
pub fn reveal_path(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), AppError> {
    use tauri_plugin_shell::ShellExt;
    app.shell()
        .open(state.paths.exports.to_string_lossy(), None)
        .map_err(|e| e.to_string().into())
}

/// Show the folder that holds a file an export wrote. `path` must be inside
/// the exports directory; anything else is refused.
#[tauri::command]
#[allow(deprecated)]
pub fn reveal_exported_file(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    path: String,
) -> Result<(), AppError> {
    use tauri_plugin_shell::ShellExt;
    let target = crate::workflows::exports::reveal_target(&state.paths.exports, &path)?;
    app.shell()
        .open(target.to_string_lossy(), None)
        .map_err(|e| e.to_string().into())
}

/// Reveal the artifacts workspace directory in the OS file manager.
#[tauri::command]
#[allow(deprecated)]
pub fn reveal_artifacts_dir(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> Result<(), AppError> {
    use tauri_plugin_shell::ShellExt;
    let dir = &state.paths.artifacts;
    if !dir.exists() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    app.shell()
        .open(dir.to_string_lossy(), None)
        .map_err(|e| e.to_string().into())
}

/// Open a validated http(s) URL in the system browser.
///
/// ADR-008 exception: this is the only command that accepts a renderer-supplied
/// string for `shell().open`, and only after `validate_external_open_url`. The
/// capability still omits `shell:allow-open` — the renderer cannot call
/// `plugin:shell|open` directly.
#[tauri::command]
#[allow(deprecated)]
pub fn open_external_url(app: tauri::AppHandle, url: String) -> Result<(), AppError> {
    use tauri_plugin_shell::ShellExt;
    let validated = crate::validation::validate_external_open_url(&url)
        .ok_or_else(|| "Invalid or unsupported external URL".to_string())?;
    app.shell()
        .open(validated, None)
        .map_err(|e| e.to_string().into())
}

// ---------------------------------------------------------------------------
// Database reset
// ---------------------------------------------------------------------------

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResetDatabaseResult {
    pub backup_path: String,
}

/// Phase 7 / M-WebSearch: reset the local database.
#[tauri::command]
pub fn reset_local_database(state: State<'_, AppState>) -> Result<ResetDatabaseResult, AppError> {
    let db_path = &state.paths.database;
    if !db_path.exists() {
        return Err("No local database found to reset.".into());
    }
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let backup_path = std::path::PathBuf::from(format!("{}.reset-{unix}.bak", db_path.display()));
    // D9: the OS error travels as a param, not spliced into the sentence, so
    // the sentence itself is translatable.
    std::fs::copy(db_path, &backup_path).map_err(|e| {
        AppError::new(
            "error.settings.backupFailed",
            format!("Could not back up the database: {e}"),
        )
        .with("detail", e.to_string())
    })?;
    // Delete the live DB and WAL/SHM sidecars so the next startup creates a
    // clean store. Silently ignore missing sidecars.
    let _ = std::fs::remove_file(db_path);
    let _ = std::fs::remove_file(format!("{}-wal", db_path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", db_path.display()));
    Ok(ResetDatabaseResult {
        backup_path: backup_path.to_string_lossy().to_string(),
    })
}
