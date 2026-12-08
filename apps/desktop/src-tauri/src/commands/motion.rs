//! Motion pages saved as a video (`motion_export`). The renderer sends the
//! document its player shows; the save dialog is opened here (ADR-008).

use tauri::ipc::Channel;
use tauri::State;

use crate::motion_export::{self, ExportFormat, ExportProgress};
#[cfg(windows)]
use crate::slides_export::{self, MAX_EXPORT_BYTES};

/// Save a motion page as an MP4 or a GIF through the native save dialog.
///
/// `Ok(None)` when the dialog is dismissed or the export is cancelled
/// (`cancel_motion_export` with the same `job_id`); nothing is left on disk
/// then. Progress arrives on `on_progress`. Windows only for now.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn export_motion_video(
    app: tauri::AppHandle,
    args: State<'_, crate::webview_args::MainWebviewArgs>,
    job_id: String,
    html: String,
    format: ExportFormat,
    title: String,
    dialog_title: String,
    filter_name: String,
    on_progress: Channel<ExportProgress>,
) -> Result<Option<String>, String> {
    #[cfg(not(windows))]
    {
        let _ = (
            &app,
            &args,
            &job_id,
            &html,
            &format,
            &title,
            &dialog_title,
            &filter_name,
            &on_progress,
        );
        Err(motion_export::UNAVAILABLE.to_string())
    }
    #[cfg(windows)]
    {
        if html.len() > MAX_EXPORT_BYTES {
            return Err("This animation is too large to save as a video.".to_string());
        }
        let name = if title.trim().is_empty() {
            "animation"
        } else {
            title.as_str()
        };
        // Debug builds only: a live check names the file instead of answering
        // the OS dialog (nothing may type into it). Not in a release build.
        #[cfg(debug_assertions)]
        let preset = std::env::var_os("CONDUIT_DEV_MOTION_EXPORT_DIR").map(|dir| {
            std::path::PathBuf::from(dir)
                .join(slides_export::suggested_file_name(name, format.extension()))
        });
        #[cfg(not(debug_assertions))]
        let preset: Option<std::path::PathBuf> = None;
        let picked = match preset {
            Some(path) => Some(path),
            None => {
                super::slides::pick_deck_save_path(
                    &app,
                    format.extension(),
                    &dialog_title,
                    &filter_name,
                    &slides_export::suggested_file_name(name, format.extension()),
                )
                .await?
            }
        };
        let Some(path) = picked else {
            return Ok(None);
        };
        let cancel = motion_export::jobs::start(&job_id);
        let result = motion_export::export(&app, &args.0, html, &path, format, cancel, move |p| {
            let _ = on_progress.send(p);
        })
        .await;
        motion_export::jobs::finish(&job_id);
        match result {
            Ok(()) => Ok(Some(path.to_string_lossy().into_owned())),
            Err(error) if error == motion_export::CANCELLED => Ok(None),
            Err(error) => Err(error),
        }
    }
}

/// Stop a running video export; its partial file is removed.
#[tauri::command]
pub fn cancel_motion_export(job_id: String) {
    motion_export::jobs::cancel(&job_id);
}
