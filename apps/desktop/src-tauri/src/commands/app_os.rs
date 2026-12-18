//! Commands for saved apps' OS abilities (`crate::app_os`).
//!
//! The ones that act (notify, float, shortcuts, tray) answer only to the
//! app's own window. Reading and changing permissions is Conduit's own UI,
//! so it works from any window (the main window's ⋯ → Permissions too).

use provider_core::schema::{AppOsState, OsCapability};
use tauri::{AppHandle, State, WebviewWindow};

use crate::app_os::{self, AppTrayLabels};
use crate::db::repository::app_os::OsDecision;
use crate::state::AppState;

fn valid_id(app_id: &str) -> Result<(), String> {
    if crate::app_windows::is_valid_app_id(app_id) {
        Ok(())
    } else {
        Err("invalid: app id".into())
    }
}

#[tauri::command]
pub async fn app_os_state(
    app: AppHandle,
    state: State<'_, AppState>,
    app_id: String,
) -> Result<AppOsState, String> {
    valid_id(&app_id)?;
    app_os::os_state(&app, &state, &app_id).await
}

/// `decision`: `allow`, `deny` or `reset` (ask again next time).
#[tauri::command]
pub async fn app_os_decide(
    app: AppHandle,
    state: State<'_, AppState>,
    app_id: String,
    capability: OsCapability,
    decision: String,
) -> Result<AppOsState, String> {
    valid_id(&app_id)?;
    let decision = match decision.as_str() {
        "allow" => OsDecision::Allow,
        "deny" => OsDecision::Deny,
        "reset" => OsDecision::Reset,
        _ => return Err("invalid: decision".into()),
    };
    app_os::decide(&app, &state, &app_id, capability, decision).await
}

#[tauri::command]
pub async fn app_os_notify(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app_id: String,
    title: String,
    body: String,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::notify(&app, &state, &app_id, &title, &body).await
}

#[tauri::command]
pub async fn app_os_set_always_on_top(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app_id: String,
    on: bool,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::set_always_on_top(&app, &state, &app_id, on).await
}

#[tauri::command]
pub async fn app_os_register_shortcut(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app_id: String,
    accelerator: String,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::register_shortcut(&app, &state, &app_id, &accelerator).await
}

#[tauri::command]
pub async fn app_os_unregister_shortcut(
    app: AppHandle,
    window: WebviewWindow,
    app_id: String,
    accelerator: String,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::unregister_shortcut(&app, &app_id, &accelerator)
}

#[tauri::command]
pub async fn app_os_set_tray(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, AppState>,
    app_id: String,
    tooltip: String,
    labels: AppTrayLabels,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::set_tray(&app, &state, &app_id, &tooltip, &labels).await
}

#[tauri::command]
pub async fn app_os_remove_tray(
    app: AppHandle,
    window: WebviewWindow,
    app_id: String,
) -> Result<(), String> {
    app_os::ensure_own_window(window.label(), &app_id)?;
    app_os::remove_tray(&app, &app_id);
    Ok(())
}
