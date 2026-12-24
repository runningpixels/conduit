//! Sharing an app as a `.conduitapp` file, and installing one
//! (`crate::app_package`).

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use provider_core::schema::{
    AppOrigin, AppPackageAbility, AppPackagePreview, AppPackageSite, AppShareCheck, AppSummary,
};
use sqlx::SqlitePool;
use tauri::{AppHandle, State};
use uuid::Uuid;

use crate::{
    app_package::{self, Package, EXTENSION, MAX_PACKAGE_BYTES},
    artifact_network::reaches_any_site,
    db::repository::{
        apps::{self, AppMeta},
        artifact_network::{self as grants, Principal},
    },
    encryption::Encryption,
    open_requests::{self, OpenRequest},
    state::AppState,
};

/// The package on the install screen. Installing takes it from here, so what
/// is installed is what was shown.
static PENDING: Mutex<Option<(String, Package)>> = Mutex::new(None);

/// What `id` would be as a shared file, and whether it was given wider access
/// here than a shared copy can have.
#[doc(hidden)]
pub async fn package_of(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<(Package, bool), String> {
    let summary = apps::get_summary(pool, enc, id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "That app no longer exists.".to_string())?;
    // Everyone has these already, and their license isn't the user's to pick.
    if summary.origin == AppOrigin::Starter && summary.source_artifact_id.is_none() {
        return Err("Starter apps are already on every copy.".to_string());
    }
    let html = apps::page_html(pool, enc, id)
        .await
        .map_err(|e| e.to_string())?;
    let granted: Vec<String> = grants::list(pool, Some(&Principal::app(id)))
        .await
        .map_err(|e| e.to_string())?
        .into_iter()
        .map(|g| g.host)
        .collect();
    let broad = granted.iter().any(|g| reaches_any_site(g));

    // Sites the user allowed after saving are part of how the app works, and
    // so belong on the other person's install screen.
    let declared = app_package::declared_hosts(&html);
    let mut origins: Vec<String> = declared.iter().map(|(o, _)| o.clone()).collect();
    origins.extend(summary.hosts.iter().cloned());
    origins.extend(granted.into_iter().filter(|g| !reaches_any_site(g)));
    let mut sites: Vec<AppPackageSite> = Vec::new();
    for origin in origins {
        if !reaches_any_site(&origin) && !sites.iter().any(|s| s.origin == origin) {
            let reason = declared
                .iter()
                .find(|(o, _)| *o == origin)
                .and_then(|(_, r)| r.clone());
            sites.push(AppPackageSite { origin, reason });
        }
    }
    let abilities = app_package::declared_capabilities(&html)
        .into_iter()
        .map(|(name, reason)| AppPackageAbility { name, reason })
        .collect();
    let (author, license) = summary
        .provenance
        .map(|p| (p.author, p.license))
        .unwrap_or_default();
    Ok((
        Package {
            meta: AppMeta {
                name: summary.name,
                description: summary.description,
                icon: summary.icon,
                category: summary.category,
            },
            version: summary.version,
            author,
            license,
            sites,
            abilities,
            inputs: summary.inputs,
            html,
            hash: String::new(),
        },
        broad,
    ))
}

/// What a file of this app would say and ask for, and anything in the page
/// the user may not want to pass on.
#[tauri::command]
pub async fn check_app_share(
    state: State<'_, AppState>,
    id: String,
) -> Result<AppShareCheck, String> {
    let (package, broad_access) = package_of(&state.db, &state.encryption, &id).await?;
    let home = directories::BaseDirs::new().map(|b| b.home_dir().to_path_buf());
    Ok(AppShareCheck {
        undeclared_sites: package.undeclared_sites(),
        secrets: app_package::secrets_in(&package.html),
        personal: app_package::personal_in(&package.html, home.as_deref()),
        sites: package.sites,
        abilities: package.abilities,
        broad_access,
        author: package.author,
        license: package.license,
    })
}

/// Write the app to a file where the user picks. `false` when they closed the
/// dialog.
#[tauri::command]
pub async fn share_app(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    author: Option<String>,
    license: Option<String>,
    dialog_title: String,
    filter_name: String,
) -> Result<bool, String> {
    use tauri_plugin_dialog::DialogExt;

    let (mut package, _) = package_of(&state.db, &state.encryption, &id).await?;
    package.author = author;
    package.license = license;
    // Before the dialog: a problem shouldn't wait until a place is picked.
    let bytes = app_package::write(&package)?;
    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(filter_name, &[EXTENSION])
        .set_file_name(file_name(&package.meta.name))
        .set_title(dialog_title)
        .save_file(move |path| {
            let _ = tx.send(path);
        });
    let Some(path) = picked(rx).await? else {
        return Ok(false);
    };
    tokio::fs::write(&path, bytes)
        .await
        .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Let the user pick a `.conduitapp` file and read it. `None` when they
/// closed the dialog.
#[tauri::command]
pub async fn choose_app_package(
    app: AppHandle,
    dialog_title: String,
    filter_name: String,
) -> Result<Option<AppPackagePreview>, String> {
    use tauri_plugin_dialog::DialogExt;

    let (tx, rx) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter(filter_name, &[EXTENSION])
        .set_title(dialog_title)
        .pick_file(move |path| {
            let _ = tx.send(path);
        });
    match picked(rx).await? {
        Some(path) => Ok(Some(hold(read_file(&path).await?))),
        None => Ok(None),
    }
}

/// Read a `.conduitapp` file dropped on the window.
#[tauri::command]
pub async fn read_app_package(path: String) -> Result<AppPackagePreview, String> {
    Ok(hold(read_file(Path::new(&path)).await?))
}

/// What a double-clicked file or a link asked to open (`open_requests`).
/// `None` when nothing is waiting.
#[tauri::command]
pub async fn take_open_request() -> Result<Option<AppPackagePreview>, String> {
    match open_requests::take() {
        None => Ok(None),
        Some(OpenRequest::AppFile(path)) => Ok(Some(hold(read_file(&path).await?))),
        // There is no gallery yet.
        Some(OpenRequest::GalleryApp(_) | OpenRequest::UnknownLink) => {
            Err("link: this version can't open it".to_string())
        }
    }
}

/// Install the package on the install screen.
#[tauri::command]
pub async fn install_app_package(
    state: State<'_, AppState>,
    token: String,
) -> Result<AppSummary, String> {
    let package = take(&token)?;
    apps::install_package(&state.db, &state.encryption, &package)
        .await
        .map_err(|e| e.to_string())
}

fn hold(package: Package) -> AppPackagePreview {
    let token = Uuid::new_v4().to_string();
    let preview = AppPackagePreview {
        token: token.clone(),
        name: package.meta.name.clone(),
        description: package.meta.description.clone(),
        icon: package.meta.icon.clone(),
        category: package.meta.category,
        version: package.version.clone(),
        author: package.author.clone(),
        license: package.license.clone(),
        sites: package.sites.clone(),
        abilities: package.abilities.clone(),
        undeclared_sites: package.undeclared_sites(),
        html: package.html.clone(),
    };
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, package));
    preview
}

fn take(token: &str) -> Result<Package, String> {
    let mut pending = PENDING.lock().unwrap_or_else(|e| e.into_inner());
    match pending.take_if(|(held, _)| held == token) {
        Some((_, package)) => Ok(package),
        None => Err("Open the file again to install it.".to_string()),
    }
}

async fn read_file(path: &Path) -> Result<Package, String> {
    // A page can still reach the network through WebRTC in the macOS WebView
    // (ADR-007), which would make the install screen untrue.
    if cfg!(target_os = "macos") {
        return Err("mac: not available on macOS yet".to_string());
    }
    let is_package = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION));
    let meta = tokio::fs::metadata(path).await.map_err(|e| e.to_string())?;
    if !is_package || !meta.is_file() {
        return Err(format!("{}: not a .{EXTENSION} file", app_package::DAMAGED));
    }
    if meta.len() > MAX_PACKAGE_BYTES as u64 {
        return Err(format!("{}: the file", app_package::TOO_LARGE));
    }
    let bytes = tokio::fs::read(path).await.map_err(|e| e.to_string())?;
    app_package::read(&bytes)
}

async fn picked(
    rx: tokio::sync::oneshot::Receiver<Option<tauri_plugin_dialog::FilePath>>,
) -> Result<Option<PathBuf>, String> {
    rx.await
        .map_err(|_| "The file dialog closed without a response.".to_string())?
        .map(|p| {
            p.into_path()
                .map_err(|e| format!("Couldn't use that file location: {e}"))
        })
        .transpose()
}

/// The app's name as a file name, without what an OS refuses.
fn file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_matches('.').trim();
    let clean = if clean.is_empty() { "app" } else { clean };
    format!("{clean}.{EXTENSION}")
}

#[cfg(test)]
mod tests {
    use super::file_name;

    #[test]
    fn a_file_is_named_after_its_app() {
        assert_eq!(file_name("Focus timer"), "Focus timer.conduitapp");
        assert_eq!(file_name("../a: b?"), "-a- b-.conduitapp");
        assert_eq!(file_name("..."), "app.conduitapp");
    }
}
