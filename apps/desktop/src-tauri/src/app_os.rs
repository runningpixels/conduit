//! Operating-system abilities for saved apps (installable apps phase 3):
//! notifications, global shortcuts, always-on-top and a tray icon.
//!
//! Only an app's own window (`app-<id>`) can use them, and only for abilities
//! its page declared (`<meta name="conduit-capability" content="notify">`)
//! and the user allowed for the current version
//! ([`crate::db::repository::app_os`]). The prompt lives in the window's
//! Conduit-drawn header; this module enforces, it doesn't ask.
//!
//! Effects end when they lose their footing: the window closing (apart from
//! a tray app, whose window only hides), an update or revert (the page is a
//! new version that must ask again), the app being deleted, or the user
//! taking the permission back ([`teardown`], [`end_effect`]).

use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use provider_core::schema::{AppOsPermissionState, AppOsState, OsCapability, OsPermission};
use serde::{Deserialize, Serialize};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Modifiers, Shortcut};

use crate::app_windows;
use crate::db::repository::{
    app_os::{self, OsDecision},
    apps,
};
use crate::state::AppState;

/// Sent to an app's window: payload [`AppOsEvent`].
pub const APP_OS_EVENT: &str = "app-os-event";
pub const MAX_SHORTCUTS_PER_APP: usize = 5;
pub const NOTIFY_INTERVAL: Duration = Duration::from_secs(10);
const MAX_TITLE_CHARS: usize = 120;
const MAX_BODY_CHARS: usize = 500;
const MAX_TOOLTIP_CHARS: usize = 120;
const MAX_LABEL_CHARS: usize = 80;
const MAX_SHORTCUT_CHARS: usize = 64;

/// Something the OS did for an app, forwarded to its page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AppOsEvent {
    /// One of its global shortcuts was pressed.
    #[serde(rename_all = "camelCase")]
    Shortcut { accelerator: String },
    /// Its tray icon was clicked.
    TrayClick,
}

/// The tray menu's words, as the renderer sends them.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppTrayLabels {
    pub open: String,
    pub close: String,
}

/// What the running app holds right now.
#[derive(Default)]
pub struct AppOsRuntime {
    /// Global shortcut id → (app id, accelerator as the page gave it).
    shortcuts: Mutex<HashMap<u32, (String, String)>>,
    last_notify: Mutex<HashMap<String, Instant>>,
    on_top: Mutex<HashSet<String>>,
}

impl AppOsRuntime {
    /// The app a pressed shortcut belongs to, with its accelerator.
    pub fn shortcut_owner(&self, id: u32) -> Option<(String, String)> {
        self.shortcuts.lock().ok()?.get(&id).cloned()
    }

    fn shortcuts_of(&self, app_id: &str) -> Vec<(u32, String)> {
        self.shortcuts
            .lock()
            .map(|map| {
                map.iter()
                    .filter(|(_, (owner, _))| owner == app_id)
                    .map(|(id, (_, accel))| (*id, accel.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Whether a notification may go out now, recording it when it may.
    pub fn notify_allowed_now(&self, app_id: &str, now: Instant) -> bool {
        let Ok(mut last) = self.last_notify.lock() else {
            return false;
        };
        if last
            .get(app_id)
            .is_some_and(|at| now.duration_since(*at) < NOTIFY_INTERVAL)
        {
            return false;
        }
        last.insert(app_id.to_string(), now);
        true
    }
}

pub fn tray_id(app_id: &str) -> String {
    format!("app-{app_id}")
}

pub fn has_tray<R: Runtime>(app: &AppHandle<R>, app_id: &str) -> bool {
    app.tray_by_id(&tray_id(app_id)).is_some()
}

/// The app id of an app window's label.
pub fn app_id_of_window(label: &str) -> Option<&str> {
    label.strip_prefix(app_windows::APP_WINDOW_PREFIX)
}

/// Requests only count from the app's own window.
pub fn ensure_own_window(window_label: &str, app_id: &str) -> Result<(), String> {
    if window_label == app_windows::window_label(app_id) {
        Ok(())
    } else {
        Err("unavailable: only in the app's own window".into())
    }
}

fn clip(text: &str, max: usize) -> String {
    text.trim().chars().take(max).collect()
}

/// Check an app may use `cap` now: declared, and allowed for this version.
async fn require(state: &AppState, app_id: &str, cap: OsCapability) -> Result<(), String> {
    let context = apps::os_context(&state.db, &state.encryption, app_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some((hash, declared)) = context else {
        return Err("unavailable: that app no longer exists".into());
    };
    if !declared.contains(cap) {
        return Err(format!(
            "invalid: the page didn't declare the {} capability",
            cap.as_str()
        ));
    }
    match app_os::permission(&state.db, app_id, cap, &hash)
        .await
        .map_err(|e| e.to_string())?
    {
        OsPermission::Allowed => Ok(()),
        OsPermission::Denied => Err(format!("not_granted: {} is not allowed", cap.as_str())),
        OsPermission::Ask => Err(format!(
            "not_granted: {} has not been allowed yet",
            cap.as_str()
        )),
    }
}

/// Each declared ability and where it stands.
pub async fn os_state<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
) -> Result<AppOsState, String> {
    let context = apps::os_context(&state.db, &state.encryption, app_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some((hash, declared)) = context else {
        return Ok(AppOsState {
            permissions: Vec::new(),
        });
    };
    let mut permissions = Vec::new();
    for cap in declared.to_vec() {
        let permission = app_os::permission(&state.db, app_id, cap, &hash)
            .await
            .map_err(|e| e.to_string())?;
        permissions.push(AppOsPermissionState {
            capability: cap,
            permission,
            active: is_active(app, app_id, cap),
        });
    }
    Ok(AppOsState { permissions })
}

fn is_active<R: Runtime>(app: &AppHandle<R>, app_id: &str, cap: OsCapability) -> bool {
    let runtime = app.try_state::<AppOsRuntime>();
    match cap {
        OsCapability::Notify => false,
        OsCapability::Shortcut => runtime.is_some_and(|r| !r.shortcuts_of(app_id).is_empty()),
        OsCapability::Float => runtime.is_some_and(|r| {
            r.on_top
                .lock()
                .map(|set| set.contains(app_id))
                .unwrap_or(false)
        }),
        OsCapability::Tray => has_tray(app, app_id),
    }
}

/// Record the user's answer for the current version. Taking a permission
/// back ends what it was doing.
pub async fn decide<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
    cap: OsCapability,
    decision: OsDecision,
) -> Result<AppOsState, String> {
    let context = apps::os_context(&state.db, &state.encryption, app_id)
        .await
        .map_err(|e| e.to_string())?;
    let Some((hash, _)) = context else {
        return Err("That app no longer exists.".into());
    };
    app_os::decide(&state.db, app_id, cap, &hash, decision)
        .await
        .map_err(|e| e.to_string())?;
    if decision != OsDecision::Allow {
        end_effect(app, app_id, cap);
    }
    os_state(app, state, app_id).await
}

pub async fn notify<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
    title: &str,
    body: &str,
) -> Result<(), String> {
    require(state, app_id, OsCapability::Notify).await?;
    let title = clip(title, MAX_TITLE_CHARS);
    if title.is_empty() {
        return Err("invalid: a notification needs a title".into());
    }
    let runtime = app
        .try_state::<AppOsRuntime>()
        .ok_or("unavailable: not ready")?;
    if !runtime.notify_allowed_now(app_id, Instant::now()) {
        return Err("rate_limited: one notification every 10 seconds".into());
    }
    crate::workflows::scheduler::show_notification(app, &title, &clip(body, MAX_BODY_CHARS))
        .map_err(|e| format!("unavailable: {e}"))
}

pub async fn set_always_on_top<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
    on: bool,
) -> Result<(), String> {
    // Turning it off never needs permission.
    if on {
        require(state, app_id, OsCapability::Float).await?;
    }
    let window = app
        .get_webview_window(&app_windows::window_label(app_id))
        .ok_or("unavailable: the app's window isn't open")?;
    window
        .set_always_on_top(on)
        .map_err(|e| format!("unavailable: {e}"))?;
    if let Some(runtime) = app.try_state::<AppOsRuntime>() {
        if let Ok(mut set) = runtime.on_top.lock() {
            if on {
                set.insert(app_id.to_string());
            } else {
                set.remove(app_id);
            }
        }
    }
    Ok(())
}

/// Parse a page's shortcut: a modifier plus one other key.
pub fn parse_shortcut(raw: &str) -> Result<Shortcut, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > MAX_SHORTCUT_CHARS {
        return Err("invalid: a shortcut like Ctrl+Shift+K".into());
    }
    let parsed = Shortcut::from_str(trimmed)
        .map_err(|_| format!("invalid: \u{201c}{trimmed}\u{201d} isn't a shortcut"))?;
    let modifiers = Modifiers::SHIFT | Modifiers::CONTROL | Modifiers::ALT | Modifiers::SUPER;
    if !parsed.mods.intersects(modifiers) {
        return Err(format!(
            "invalid: \u{201c}{trimmed}\u{201d} needs Ctrl, Alt, Shift or Super plus one other key"
        ));
    }
    Ok(parsed)
}

pub async fn register_shortcut<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
    accelerator: &str,
) -> Result<(), String> {
    require(state, app_id, OsCapability::Shortcut).await?;
    let shortcut = parse_shortcut(accelerator)?;
    let runtime = app
        .try_state::<AppOsRuntime>()
        .ok_or("unavailable: not ready")?;
    let quick_ask = state.settings().ok().and_then(|s| s.quick_ask_shortcut);
    if quick_ask
        .as_deref()
        .and_then(|q| Shortcut::from_str(q).ok())
        .is_some_and(|q| q.id() == shortcut.id())
    {
        return Err("unavailable: that shortcut opens quick ask".into());
    }
    {
        let map = runtime.shortcuts.lock().map_err(|e| e.to_string())?;
        match map.get(&shortcut.id()) {
            Some((owner, _)) if owner == app_id => return Ok(()),
            Some(_) => return Err("unavailable: another app uses that shortcut".into()),
            None => {}
        }
        if map.values().filter(|(owner, _)| owner == app_id).count() >= MAX_SHORTCUTS_PER_APP {
            return Err(format!(
                "rate_limited: at most {MAX_SHORTCUTS_PER_APP} shortcuts per app"
            ));
        }
    }
    if !crate::quick_ask::supported() {
        return Err("unavailable: global shortcuts don't work in this session".into());
    }
    app.global_shortcut()
        .register(shortcut)
        .map_err(|e| format!("unavailable: couldn't set it; another program may use it ({e})"))?;
    runtime.shortcuts.lock().map_err(|e| e.to_string())?.insert(
        shortcut.id(),
        (app_id.to_string(), accelerator.trim().to_string()),
    );
    Ok(())
}

pub fn unregister_shortcut<R: Runtime>(
    app: &AppHandle<R>,
    app_id: &str,
    accelerator: &str,
) -> Result<(), String> {
    let shortcut = parse_shortcut(accelerator)?;
    let Some(runtime) = app.try_state::<AppOsRuntime>() else {
        return Ok(());
    };
    let owned = runtime
        .shortcuts
        .lock()
        .map_err(|e| e.to_string())?
        .get(&shortcut.id())
        .is_some_and(|(owner, _)| owner == app_id);
    if owned {
        let _ = app.global_shortcut().unregister(shortcut);
        if let Ok(mut map) = runtime.shortcuts.lock() {
            map.remove(&shortcut.id());
        }
    }
    Ok(())
}

/// A pressed global shortcut that belongs to an app: tell its page. Returns
/// whether it was an app's.
pub fn dispatch_shortcut<R: Runtime>(app: &AppHandle<R>, shortcut_id: u32) -> bool {
    let Some((app_id, accelerator)) = app
        .try_state::<AppOsRuntime>()
        .and_then(|r| r.shortcut_owner(shortcut_id))
    else {
        return false;
    };
    let _ = app.emit_to(
        app_windows::window_label(&app_id),
        APP_OS_EVENT,
        AppOsEvent::Shortcut { accelerator },
    );
    true
}

pub async fn set_tray<R: Runtime>(
    app: &AppHandle<R>,
    state: &AppState,
    app_id: &str,
    tooltip: &str,
    labels: &AppTrayLabels,
) -> Result<(), String> {
    require(state, app_id, OsCapability::Tray).await?;
    let id = tray_id(app_id);
    let tooltip = clip(tooltip, MAX_TOOLTIP_CHARS);
    let menu = tray_menu(app, labels).map_err(|e| format!("unavailable: {e}"))?;
    if let Some(tray) = app.tray_by_id(&id) {
        tray.set_tooltip(Some(&tooltip))
            .map_err(|e| format!("unavailable: {e}"))?;
        tray.set_menu(Some(menu))
            .map_err(|e| format!("unavailable: {e}"))?;
        return Ok(());
    }
    let owner = app_id.to_string();
    let clicked = app_id.to_string();
    let mut builder = TrayIconBuilder::with_id(&id)
        .tooltip(&tooltip)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(move |app, event| match event.id().as_ref() {
            "app-open" => app_windows::spawn_open(app, owner.clone()),
            "app-close" => close_app(app, &owner),
            _ => {}
        })
        .on_tray_icon_event(move |tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let app = tray.app_handle();
                app_windows::spawn_open(app, clicked.clone());
                let _ = app.emit_to(
                    app_windows::window_label(&clicked),
                    APP_OS_EVENT,
                    AppOsEvent::TrayClick,
                );
            }
        });
    let icon = app_windows::installer(app)
        .and_then(|i| i.window_icon_png(app_id))
        .and_then(|png| {
            tauri::image::Image::from_bytes(&png)
                .ok()
                .map(|i| i.to_owned())
        })
        .or_else(|| app.default_window_icon().cloned());
    if let Some(icon) = icon {
        builder = builder.icon(icon);
    }
    builder
        .build(app)
        .map_err(|e| format!("unavailable: {e}"))?;
    Ok(())
}

fn tray_menu<R: Runtime>(app: &AppHandle<R>, labels: &AppTrayLabels) -> tauri::Result<Menu<R>> {
    let open = MenuItem::with_id(
        app,
        "app-open",
        clip(&labels.open, MAX_LABEL_CHARS),
        true,
        None::<&str>,
    )?;
    let close = MenuItem::with_id(
        app,
        "app-close",
        clip(&labels.close, MAX_LABEL_CHARS),
        true,
        None::<&str>,
    )?;
    Menu::with_items(app, &[&open, &close])
}

pub fn remove_tray<R: Runtime>(app: &AppHandle<R>, app_id: &str) {
    app.remove_tray_by_id(&tray_id(app_id));
}

/// "Close" from an app's tray menu: the app stops for real.
fn close_app<R: Runtime>(app: &AppHandle<R>, app_id: &str) {
    remove_tray(app, app_id);
    if let Some(window) = app.get_webview_window(&app_windows::window_label(app_id)) {
        // Destroyed fires `teardown` and the quit-if-nothing-is-left check.
        let _ = window.destroy();
    } else {
        teardown(app, app_id);
    }
}

/// End what one permission was doing (it was taken back).
pub fn end_effect<R: Runtime>(app: &AppHandle<R>, app_id: &str, cap: OsCapability) {
    let runtime = app.try_state::<AppOsRuntime>();
    match cap {
        OsCapability::Notify => {}
        OsCapability::Shortcut => {
            if let Some(runtime) = runtime {
                for (id, _) in runtime.shortcuts_of(app_id) {
                    if let Ok(mut map) = runtime.shortcuts.lock() {
                        if let Some((_, accel)) = map.remove(&id) {
                            if let Ok(shortcut) = Shortcut::from_str(&accel) {
                                let _ = app.global_shortcut().unregister(shortcut);
                            }
                        }
                    }
                }
            }
        }
        OsCapability::Float => {
            if let Some(window) = app.get_webview_window(&app_windows::window_label(app_id)) {
                let _ = window.set_always_on_top(false);
            }
            if let Some(runtime) = runtime {
                if let Ok(mut set) = runtime.on_top.lock() {
                    set.remove(app_id);
                }
            }
        }
        OsCapability::Tray => {
            remove_tray(app, app_id);
            // A window hidden behind the tray would be unreachable now.
            if let Some(window) = app.get_webview_window(&app_windows::window_label(app_id)) {
                if !window.is_visible().unwrap_or(true) {
                    let _ = window.destroy();
                }
            }
        }
    }
}

/// End everything an app holds: its window closed, it was updated, reverted
/// or deleted.
pub fn teardown<R: Runtime>(app: &AppHandle<R>, app_id: &str) {
    for cap in OsCapability::ALL {
        end_effect(app, app_id, cap);
    }
}

/// An update or revert: the page is a new version, so what the old one
/// held ends and the new one has to ask. The window stays.
pub fn version_changed<R: Runtime>(app: &AppHandle<R>, app_id: &str) {
    for cap in [OsCapability::Shortcut, OsCapability::Float] {
        end_effect(app, app_id, cap);
    }
    // The tray goes too, but the window must not vanish with it.
    remove_tray(app, app_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_count_only_from_the_apps_own_window() {
        assert!(ensure_own_window("app-abc", "abc").is_ok());
        assert!(ensure_own_window("main", "abc").is_err());
        assert!(ensure_own_window("app-other", "abc").is_err());
        assert_eq!(app_id_of_window("app-abc"), Some("abc"));
        assert_eq!(app_id_of_window("main"), None);
    }

    #[test]
    fn notifications_wait_ten_seconds_per_app() {
        let runtime = AppOsRuntime::default();
        let start = Instant::now();
        assert!(runtime.notify_allowed_now("a", start));
        assert!(!runtime.notify_allowed_now("a", start + Duration::from_secs(9)));
        assert!(runtime.notify_allowed_now("b", start + Duration::from_secs(9)));
        assert!(runtime.notify_allowed_now("a", start + Duration::from_secs(10)));
    }

    #[test]
    fn shortcuts_need_a_modifier_and_a_key() {
        assert!(parse_shortcut("Ctrl+Shift+K").is_ok());
        assert!(parse_shortcut("K").is_err());
        assert!(parse_shortcut("").is_err());
        assert!(parse_shortcut("Ctrl+Banana").is_err());
        assert!(parse_shortcut(&"Ctrl+".repeat(40)).is_err());
    }

    #[test]
    fn events_serialize_for_the_page() {
        let shortcut = serde_json::to_value(AppOsEvent::Shortcut {
            accelerator: "Ctrl+Shift+K".into(),
        })
        .unwrap();
        assert_eq!(
            shortcut,
            serde_json::json!({ "kind": "shortcut", "accelerator": "Ctrl+Shift+K" })
        );
        assert_eq!(
            serde_json::to_value(AppOsEvent::TrayClick).unwrap(),
            serde_json::json!({ "kind": "trayClick" })
        );
    }
}
