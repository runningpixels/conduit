//! Motion export: a motion page (`<meta name="conduit-motion">`, see
//! `src/artifacts/motion/`) saved as an MP4 video or an animated GIF.
//!
//! The renderer sends the same document its player shows (`assembleArtifactDoc`
//! with the motion runtime) and never a path (ADR-008). On Windows a small
//! pool of hidden webviews loads it from the artifact origin; each one seeks
//! its share of the frames through the runtime's virtual clock
//! (`__conduitMotion.seek(t)`) and captures them over the DevTools protocol at
//! the exact stage size (a GIF at a smaller one). The PNGs are put back in
//! order and encoded, to H.264 by Media Foundation or to a GIF
//! (`gif_encode`), into a temporary file that is renamed over the picked path
//! only when it is complete. Other platforms report that export is not
//! available yet.
//!
//! Measured (2026-12, real model pages at 1080p): 4–6 frames a second per
//! webview, about 13 with three, so a 20 s clip takes about 45 s.

use std::collections::BTreeMap;
use std::io::Cursor;

use serde::{Deserialize, Serialize};

/// Longest animation exported, in seconds (the runtime's own cap).
pub const MAX_DURATION_S: f64 = 120.0;
/// Largest stage: 4K by area, and no side past 3840.
pub const MAX_SIDE: u32 = 3840;
pub const MAX_PIXELS: u64 = 3840 * 2160;
/// Hidden webviews rendering at once. Measured near-linear up to three; each
/// costs 100–150 MB while the export runs.
pub const MAX_RENDERERS: usize = 3;
/// A GIF's long side, at most: full-size GIF frames are large and slow to
/// quantise, and GIFs are shared where they are shown small.
pub const GIF_MAX_SIDE: u32 = 960;
/// A GIF's frame rate, at most: GIF delays are whole hundredths of a second
/// and every frame costs a palette.
pub const GIF_MAX_FPS: u32 = 15;

/// What the export writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Mp4,
    Gif,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Gif => "gif",
        }
    }
}

#[cfg(not(windows))]
pub const UNAVAILABLE: &str = "Saving an animation as a video is available on Windows for now.";

/// What the page's runtime reports (`__conduitMotion.info()`); the fields the
/// export needs.
#[derive(Debug, Clone, Deserialize)]
pub struct MotionInfo {
    pub duration: f64,
    pub fps: f64,
    pub width: f64,
    pub height: f64,
}

/// The file to make: checked sizes and the frame count. `width` and `height`
/// are the stage the page lays out on; `out_width` and `out_height` the
/// frames written (smaller for a GIF).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportSpec {
    pub format: ExportFormat,
    pub width: u32,
    pub height: u32,
    pub out_width: u32,
    pub out_height: u32,
    pub fps: u32,
    pub frames: u32,
}

impl ExportSpec {
    /// An MP4 at the stage size.
    pub fn mp4(width: u32, height: u32, fps: u32, frames: u32) -> Self {
        Self {
            format: ExportFormat::Mp4,
            width,
            height,
            out_width: width,
            out_height: height,
            fps,
            frames,
        }
    }

    /// How much a capture is scaled from the stage: 1 for an MP4.
    pub fn capture_scale(&self) -> f64 {
        self.out_width as f64 / self.width as f64
    }

    /// The time of frame `i`, in seconds: exactly `i / fps`.
    pub fn time_of(&self, i: u32) -> f64 {
        i as f64 / self.fps as f64
    }

    /// Target H.264 bitrate: about 12 Mbit/s at 1080p30, scaled by pixels per
    /// second, within 2–40 Mbit/s.
    pub fn bitrate(&self) -> u32 {
        let rate = self.width as u64 * self.height as u64 * self.fps as u64 * 12_000_000
            / (1920 * 1080 * 30);
        rate.clamp(2_000_000, 40_000_000) as u32
    }
}

/// Check what the page reports and turn it into a spec. The model wrote the
/// page, so nothing it says is trusted past these bounds.
pub fn plan(info: &MotionInfo, format: ExportFormat) -> Result<ExportSpec, String> {
    let ok = |v: f64| v.is_finite() && v > 0.0;
    if !ok(info.duration) || !ok(info.fps) || !ok(info.width) || !ok(info.height) {
        return Err("This animation has no length to export.".to_string());
    }
    if info.duration > MAX_DURATION_S + 1e-6 {
        return Err(format!(
            "This animation is longer than {} seconds, the most that can be saved as a video.",
            MAX_DURATION_S as u32
        ));
    }
    let width = info.width.round() as u32;
    let height = info.height.round() as u32;
    if width > MAX_SIDE || height > MAX_SIDE || width as u64 * height as u64 > MAX_PIXELS {
        return Err(
            "This animation is larger than 4K, the largest video that can be saved.".to_string(),
        );
    }
    if width < 16 || height < 16 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return Err("This animation's size can't be saved as a video.".to_string());
    }
    let mut fps = info.fps.round().clamp(1.0, 60.0) as u32;
    let (mut out_width, mut out_height) = (width, height);
    if format == ExportFormat::Gif {
        fps = fps.min(GIF_MAX_FPS);
        let scale = (GIF_MAX_SIDE as f64 / width.max(height) as f64).min(1.0);
        out_width = ((width as f64 * scale).round() as u32).max(1);
        out_height = ((height as f64 * scale).round() as u32).max(1);
    }
    // The last frame starts before the end: a 10 s clip at 30 fps is frames
    // 0..300, the last at 9.967 s.
    let frames = ((info.duration * fps as f64) - 1e-6).ceil().max(1.0) as u32;
    Ok(ExportSpec {
        format,
        width,
        height,
        out_width,
        out_height,
        fps,
        frames,
    })
}

/// How many webviews render: up to three, half the cores, never more than
/// there are frames.
pub fn pool_size(frames: u32, cores: usize) -> usize {
    (cores / 2)
        .clamp(1, MAX_RENDERERS)
        .min(frames.max(1) as usize)
}

/// The frames renderer `k` of `n` draws: every n-th, starting at k. Each
/// renderer only ever seeks forward, which a page with timers needs (the
/// runtime reloads to go back).
pub fn frames_for(k: usize, n: usize, total: u32) -> impl Iterator<Item = u32> {
    (k as u32..total).step_by(n.max(1))
}

/// Frames arrive from several renderers out of order; they leave in order.
#[derive(Default)]
pub struct Reorder {
    next: u32,
    pending: BTreeMap<u32, Vec<u8>>,
}

impl Reorder {
    /// Add frame `i`; returns every frame that can now be written, in order.
    pub fn push(&mut self, i: u32, bytes: Vec<u8>) -> Vec<(u32, Vec<u8>)> {
        if i >= self.next {
            self.pending.insert(i, bytes);
        }
        let mut ready = Vec::new();
        while let Some(bytes) = self.pending.remove(&self.next) {
            ready.push((self.next, bytes));
            self.next += 1;
        }
        ready
    }

    /// Frames waiting for an earlier one.
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }
}

/// PNG bytes → (width, height, top-down opaque RGBA).
pub fn decode_png(bytes: &[u8]) -> Result<(u32, u32, Vec<u8>), String> {
    let (w, h, bgra) = decode_png_with(bytes, |src| [src[0], src[1], src[2], 255])?;
    Ok((w, h, bgra))
}

/// PNG bytes → top-down BGRA of exactly `w * h * 4`, opaque.
pub fn png_to_bgra(bytes: &[u8], w: u32, h: u32) -> Result<Vec<u8>, String> {
    let (fw, fh, bgra) = decode_png_with(bytes, |src| [src[2], src[1], src[0], 255])?;
    if fw != w || fh != h {
        return Err(format!("a frame came out {fw}x{fh}, not {w}x{h}"));
    }
    Ok(bgra)
}

fn decode_png_with(
    bytes: &[u8],
    pixel: impl Fn(&[u8]) -> [u8; 4],
) -> Result<(u32, u32, Vec<u8>), String> {
    let mut dec = png::Decoder::new(Cursor::new(bytes));
    dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = dec
        .read_info()
        .map_err(|e| format!("a frame couldn't be read: {e}"))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or("a frame is too large")?];
    let info = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("a frame couldn't be read: {e}"))?;
    let (w, h) = (info.width, info.height);
    let px = (w * h) as usize;
    let step = match info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        other => return Err(format!("a frame has an unexpected colour type ({other:?})")),
    };
    let mut out = vec![0u8; px * 4];
    for (dst, src) in out
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(buf.chunks_exact(step))
    {
        *dst = pixel(src);
    }
    Ok((w, h, out))
}

/// Sent over the export's progress channel.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum ExportPhase {
    /// Loading the page in the renderers.
    Preparing,
    /// Drawing and encoding frames.
    Rendering,
    /// Closing the file.
    Finishing,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportProgress {
    pub phase: ExportPhase,
    pub frames_done: u32,
    pub frames_total: u32,
}

/// Where the video is written until it is complete: next to the picked file,
/// so the final rename stays on one volume.
pub fn partial_path(path: &std::path::Path) -> std::path::PathBuf {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "animation.mp4".to_string());
    path.with_file_name(format!(".{name}.partial"))
}

/// Cancel flags of running exports, by the job id the renderer chose.
pub mod jobs {
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, OnceLock};

    fn map() -> &'static Mutex<HashMap<String, Arc<AtomicBool>>> {
        static JOBS: OnceLock<Mutex<HashMap<String, Arc<AtomicBool>>>> = OnceLock::new();
        JOBS.get_or_init(Default::default)
    }

    /// Register a job; the flag turns true when it is cancelled.
    pub fn start(id: &str) -> Arc<AtomicBool> {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut jobs) = map().lock() {
            jobs.insert(id.to_string(), flag.clone());
        }
        flag
    }

    /// Ask a job to stop. Unknown ids are ignored.
    pub fn cancel(id: &str) {
        if let Some(flag) = map().lock().ok().and_then(|jobs| jobs.get(id).cloned()) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn finish(id: &str) {
        if let Ok(mut jobs) = map().lock() {
            jobs.remove(id);
        }
    }
}

/// The message for a cancelled export; the renderer treats it as no error.
pub const CANCELLED: &str = "cancelled";

/// Of the renderers' errors, the first that isn't "cancelled", else
/// "cancelled" if there was one.
pub fn first_error(errors: impl Iterator<Item = String>) -> Option<String> {
    let mut first = None;
    for error in errors {
        if error != CANCELLED {
            return Some(error);
        }
        first.get_or_insert(error);
    }
    first
}

/// The export's result from the renderers' failure (if any) and the
/// encoder's. A real failure wins over the "cancelled" it caused elsewhere:
/// an encoder that fails closes the channel, so the renderers stop too, and
/// a renderer that fails stops the encoder.
pub fn outcome(rendered: Option<String>, encoded: Result<(), String>) -> Result<(), String> {
    match (rendered, encoded) {
        (None, encoded) => encoded,
        (Some(error), Err(encoder_error)) if error == CANCELLED => Err(encoder_error),
        (Some(error), _) => Err(error),
    }
}

#[cfg(windows)]
pub use windows_export::export;

#[cfg(windows)]
pub mod encode;

pub mod gif_encode;

#[cfg(windows)]
mod windows_export {
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use base64::Engine;
    use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::HSTRING;

    use super::{
        decode_png, encode::Mp4Writer, first_error, frames_for, gif_encode::GifWriter, outcome,
        partial_path, plan, png_to_bgra, pool_size, ExportFormat, ExportPhase, ExportProgress,
        ExportSpec, MotionInfo, Reorder, CANCELLED,
    };
    use crate::artifact_frames::{ArtifactFrames, SCHEME};

    /// A page load, including fonts and images, waits at most this long.
    const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
    /// One seek or one capture waits at most this long.
    const CALL_TIMEOUT: Duration = Duration::from_secs(15);
    /// Progress is reported every this many frames.
    const PROGRESS_EVERY: u32 = 5;

    /// One DevTools protocol call on the webview's UI thread; the reply's JSON.
    async fn cdp(
        window: &WebviewWindow,
        method: &'static str,
        params: String,
    ) -> Result<String, String> {
        type Slot = Arc<Mutex<Option<tokio::sync::oneshot::Sender<Result<String, String>>>>>;
        fn send(slot: &Slot, result: Result<String, String>) {
            if let Some(tx) = slot.lock().ok().and_then(|mut s| s.take()) {
                let _ = tx.send(result);
            }
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        let slot: Slot = Arc::new(Mutex::new(Some(tx)));
        let ui_slot = slot.clone();
        window
            .with_webview(move |webview| {
                let reply = ui_slot.clone();
                let started = unsafe {
                    webview.controller().CoreWebView2().and_then(|core| {
                        let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                            move |status, json| {
                                send(&reply, status.map(|_| json).map_err(|e| e.to_string()));
                                Ok(())
                            },
                        ));
                        core.CallDevToolsProtocolMethod(
                            &HSTRING::from(method),
                            &HSTRING::from(params.as_str()),
                            &handler,
                        )
                    })
                };
                if let Err(error) = started {
                    send(&ui_slot, Err(error.to_string()));
                }
            })
            .map_err(|e| format!("{method}: {e}"))?;
        match tokio::time::timeout(CALL_TIMEOUT, rx).await {
            Ok(Ok(result)) => result.map_err(|e| format!("{method}: {e}")),
            Ok(Err(_)) => Err(format!("{method}: the page went away")),
            Err(_) => Err("The animation stopped responding while it was being saved.".to_string()),
        }
    }

    /// Evaluate `expression` in the page and await it; the value as JSON.
    async fn evaluate(
        window: &WebviewWindow,
        expression: &str,
    ) -> Result<serde_json::Value, String> {
        let params = serde_json::json!({
            "expression": expression,
            "awaitPromise": true,
            "returnByValue": true,
        })
        .to_string();
        let reply: serde_json::Value =
            serde_json::from_str(&cdp(window, "Runtime.evaluate", params).await?)
                .map_err(|e| format!("Runtime.evaluate: {e}"))?;
        if let Some(details) = reply.get("exceptionDetails") {
            let text = details
                .pointer("/exception/description")
                .or_else(|| details.get("text"))
                .and_then(|v| v.as_str())
                .unwrap_or("an error");
            return Err(format!("The animation's script failed: {text}"));
        }
        Ok(reply
            .pointer("/result/value")
            .cloned()
            .unwrap_or(serde_json::Value::Null))
    }

    /// A hidden webview showing the export document at the stage size.
    struct Renderer {
        window: WebviewWindow,
    }

    impl Renderer {
        async fn open(
            app: &tauri::AppHandle,
            browser_args: &str,
            url: &tauri::Url,
        ) -> Result<Self, String> {
            let (loaded_tx, loaded_rx) = tokio::sync::oneshot::channel::<()>();
            let loaded_tx = Arc::new(Mutex::new(Some(loaded_tx)));
            let label = format!("motion-{}", uuid::Uuid::new_v4().simple());
            // The main webview's browser arguments: WebView2 refuses a webview
            // whose environment differs (0x8007139F).
            let window = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url.clone()))
                .visible(false)
                .focused(false)
                .skip_taskbar(true)
                .inner_size(1280.0, 720.0)
                .additional_browser_args(browser_args)
                .on_page_load(move |_window, payload| {
                    if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                        if let Some(tx) = loaded_tx.lock().ok().and_then(|mut slot| slot.take()) {
                            let _ = tx.send(());
                        }
                    }
                })
                .build()
                .map_err(|e| format!("Couldn't start saving the video: {e}"))?;
            let renderer = Self { window };
            match tokio::time::timeout(LOAD_TIMEOUT, loaded_rx).await {
                Ok(Ok(())) => Ok(renderer),
                _ => {
                    renderer.close();
                    Err("The animation didn't load for saving.".to_string())
                }
            }
        }

        /// Draw at exactly the stage size, whatever the window or display scale.
        async fn fit(&self, spec: &ExportSpec) -> Result<(), String> {
            let params = serde_json::json!({
                "width": spec.width,
                "height": spec.height,
                "deviceScaleFactor": 1,
                "mobile": false,
            })
            .to_string();
            cdp(&self.window, "Emulation.setDeviceMetricsOverride", params).await?;
            Ok(())
        }

        async fn seek(&self, t: f64) -> Result<(), String> {
            evaluate(&self.window, &format!("window.__conduitMotion.seek({t})")).await?;
            Ok(())
        }

        async fn info(&self) -> Result<MotionInfo, String> {
            let value = evaluate(
                &self.window,
                "window.__conduitMotion ? window.__conduitMotion.seek(0).then(function(){return window.__conduitMotion.info();}) : null",
            )
            .await?;
            if value.is_null() {
                return Err(
                    "This page isn't an animation, so it can't be saved as a video.".to_string(),
                );
            }
            serde_json::from_value(value)
                .map_err(|e| format!("The animation reported no size: {e}"))
        }

        /// The current frame as PNG bytes.
        async fn capture(&self, spec: &ExportSpec) -> Result<Vec<u8>, String> {
            let params = serde_json::json!({
                "format": "png",
                "fromSurface": true,
                "optimizeForSpeed": true,
                "clip": {
                    "x": 0, "y": 0, "width": spec.width, "height": spec.height,
                    "scale": spec.capture_scale(),
                },
            })
            .to_string();
            let reply: serde_json::Value =
                serde_json::from_str(&cdp(&self.window, "Page.captureScreenshot", params).await?)
                    .map_err(|e| format!("Page.captureScreenshot: {e}"))?;
            let data = reply
                .get("data")
                .and_then(|v| v.as_str())
                .ok_or("A frame came back empty.")?;
            base64::engine::general_purpose::STANDARD
                .decode(data)
                .map_err(|e| format!("A frame came back damaged: {e}"))
        }

        fn close(&self) {
            let _ = self.window.destroy();
        }
    }

    /// Save the motion page `html` at `path` as `format`.
    pub async fn export(
        app: &tauri::AppHandle,
        browser_args: &str,
        html: String,
        path: &Path,
        format: ExportFormat,
        cancel: Arc<AtomicBool>,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
    ) -> Result<(), String> {
        let frames = app.state::<ArtifactFrames>();
        let token = frames.put(html)?;
        let partial = partial_path(path);
        let mut renderers: Vec<Renderer> = Vec::new();
        let result = run(
            app,
            browser_args,
            &token,
            &partial,
            format,
            &cancel,
            progress,
            &mut renderers,
        )
        .await;
        // Every path ends here: done, failed or cancelled.
        for renderer in &renderers {
            renderer.close();
        }
        frames.drop_token(&token);
        match result {
            Ok(()) => std::fs::rename(&partial, path).map_err(|e| {
                let _ = std::fs::remove_file(&partial);
                format!("Couldn't save the file: {e}")
            }),
            Err(error) => {
                let _ = std::fs::remove_file(&partial);
                Err(error)
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run(
        app: &tauri::AppHandle,
        browser_args: &str,
        token: &str,
        partial: &Path,
        format: ExportFormat,
        cancel: &Arc<AtomicBool>,
        progress: impl Fn(ExportProgress) + Send + Sync + 'static,
        renderers: &mut Vec<Renderer>,
    ) -> Result<(), String> {
        // The Windows form of the artifact scheme (`artifact_frames`): the page
        // runs on the artifact origin with its own CSP, never the app's.
        let url: tauri::Url = format!("http://{SCHEME}.localhost/{token}")
            .parse()
            .map_err(|_| "couldn't address the animation".to_string())?;
        let cancelled = || cancel.load(Ordering::SeqCst);

        progress(ExportProgress {
            phase: ExportPhase::Preparing,
            frames_done: 0,
            frames_total: 0,
        });
        renderers.push(Renderer::open(app, browser_args, &url).await?);
        let spec = plan(&renderers[0].info().await?, format)?;
        let cores = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(2);
        let n = pool_size(spec.frames, cores);
        // The rest load together.
        let more =
            futures::future::join_all((1..n).map(|_| Renderer::open(app, browser_args, &url)))
                .await;
        for renderer in more {
            renderers.push(renderer?);
        }
        for renderer in renderers.iter() {
            renderer.fit(&spec).await?;
        }
        if cancelled() {
            return Err(CANCELLED.to_string());
        }
        progress(ExportProgress {
            phase: ExportPhase::Rendering,
            frames_done: 0,
            frames_total: spec.frames,
        });

        // The encoder runs on its own thread: frames in any order, written in order.
        let (tx, rx) = std::sync::mpsc::sync_channel::<(u32, Vec<u8>)>(n * 4);
        let progress = Arc::new(progress);
        let encoder_progress = progress.clone();
        let encoder_cancel = cancel.clone();
        let target = partial.to_path_buf();
        let encoder = tauri::async_runtime::spawn_blocking(move || -> Result<(), String> {
            let mut mp4 = match spec.format {
                ExportFormat::Mp4 => Some(Mp4Writer::create(&target, &spec)?),
                ExportFormat::Gif => None,
            };
            // Opened on the first frame, at its own size: a scaled capture
            // may round a pixel differently from the plan.
            let mut gif: Option<GifWriter> = None;
            let mut order = Reorder::default();
            let mut written = 0u32;
            while written < spec.frames {
                let Ok((i, png)) = rx.recv() else {
                    // Every renderer stopped early: failed or cancelled.
                    return Err(CANCELLED.to_string());
                };
                for (index, png) in order.push(i, png) {
                    if encoder_cancel.load(Ordering::SeqCst) {
                        return Err(CANCELLED.to_string());
                    }
                    if let Some(writer) = mp4.as_mut() {
                        let bgra = png_to_bgra(&png, spec.out_width, spec.out_height)?;
                        writer.write(index, &bgra)?;
                    } else {
                        let (w, h, rgba) = decode_png(&png)?;
                        if gif.is_none() {
                            gif = Some(GifWriter::create(&target, w, h, spec.fps)?);
                        }
                        if let Some(writer) = gif.as_mut() {
                            writer.write(index, rgba)?;
                        }
                    }
                    written += 1;
                    if written.is_multiple_of(PROGRESS_EVERY) || written == spec.frames {
                        encoder_progress(ExportProgress {
                            phase: ExportPhase::Rendering,
                            frames_done: written,
                            frames_total: spec.frames,
                        });
                    }
                }
            }
            encoder_progress(ExportProgress {
                phase: ExportPhase::Finishing,
                frames_done: written,
                frames_total: spec.frames,
            });
            if let Some(writer) = mp4 {
                writer.finish()?;
            }
            if let Some(writer) = gif {
                writer.finish()?;
            }
            Ok(())
        });

        let rendered = {
            let tx = tx;
            let work = renderers.iter().enumerate().map(|(k, renderer)| {
                let tx = tx.clone();
                async move {
                    for i in frames_for(k, n, spec.frames) {
                        if cancelled() {
                            return Err(CANCELLED.to_string());
                        }
                        renderer.seek(spec.time_of(i)).await?;
                        let png = renderer.capture(&spec).await?;
                        // The channel holds a few frames per renderer; a full
                        // one waits for the encoder without holding the UI thread.
                        let mut item = Some((i, png));
                        loop {
                            match tx.try_send(item.take().expect("frame")) {
                                Ok(()) => break,
                                Err(std::sync::mpsc::TrySendError::Full(back)) => {
                                    item = Some(back);
                                    tokio::time::sleep(Duration::from_millis(5)).await;
                                }
                                Err(std::sync::mpsc::TrySendError::Disconnected(_)) => {
                                    return Err(CANCELLED.to_string());
                                }
                            }
                        }
                    }
                    Ok::<(), String>(())
                }
            });
            futures::future::join_all(work).await
        };
        let failed = first_error(rendered.into_iter().filter_map(Result::err));
        if failed.is_some() {
            // Stop the encoder too: it won't get the frames it waits for.
            cancel.store(true, Ordering::SeqCst);
        }
        let encoded = encoder
            .await
            .map_err(|e| format!("Saving the video stopped: {e}"))
            .and_then(|r| r);
        outcome(failed, encoded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan_mp4(info: &MotionInfo) -> Result<ExportSpec, String> {
        plan(info, ExportFormat::Mp4)
    }

    #[test]
    fn a_gif_is_smaller_and_slower_than_the_stage() {
        let gif = plan(&info(10.0, 30.0, 1920.0, 1080.0), ExportFormat::Gif).unwrap();
        assert_eq!(
            (gif.out_width, gif.out_height, gif.fps, gif.frames),
            (960, 540, 15, 150)
        );
        assert_eq!(gif.capture_scale(), 0.5);
        let tall = plan(&info(4.0, 24.0, 1080.0, 1920.0), ExportFormat::Gif).unwrap();
        assert_eq!(
            (tall.out_width, tall.out_height, tall.fps, tall.frames),
            (540, 960, 15, 60)
        );
        // A small stage is not scaled up, and a slow page keeps its rate.
        let small = plan(&info(2.0, 10.0, 640.0, 360.0), ExportFormat::Gif).unwrap();
        assert_eq!(
            (small.out_width, small.out_height, small.fps),
            (640, 360, 10)
        );
        assert_eq!(ExportFormat::Gif.extension(), "gif");
    }

    #[test]
    fn png_frames_decode_to_rgba_at_their_own_size() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 1, 2);
            enc.set_color(png::ColorType::Rgb);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[10, 20, 30, 40, 50, 60]).unwrap();
        }
        assert_eq!(
            decode_png(&bytes).unwrap(),
            (1, 2, vec![10, 20, 30, 255, 40, 50, 60, 255])
        );
    }

    fn info(duration: f64, fps: f64, width: f64, height: f64) -> MotionInfo {
        MotionInfo {
            duration,
            fps,
            width,
            height,
        }
    }

    #[test]
    fn a_clip_has_one_frame_per_tick_ending_before_its_end() {
        let spec = plan_mp4(&info(10.0, 30.0, 1920.0, 1080.0)).unwrap();
        assert_eq!(spec, ExportSpec::mp4(1920, 1080, 30, 300));
        assert_eq!(spec.capture_scale(), 1.0);
        assert!((spec.time_of(299) - 9.966_666).abs() < 1e-5);
        // 15.2 s at 30 fps: 456 frames, the last at 15.167 s.
        assert_eq!(
            plan_mp4(&info(15.2, 30.0, 1080.0, 1920.0)).unwrap().frames,
            456
        );
        // A fraction of a frame still gets a frame.
        assert_eq!(
            plan_mp4(&info(0.01, 30.0, 1080.0, 1080.0)).unwrap().frames,
            1
        );
    }

    #[test]
    fn what_the_page_reports_is_bounded() {
        assert!(plan_mp4(&info(121.0, 30.0, 1920.0, 1080.0))
            .unwrap_err()
            .contains("120 seconds"));
        assert!(plan_mp4(&info(120.0, 30.0, 1920.0, 1080.0)).is_ok());
        assert!(plan_mp4(&info(10.0, 30.0, 3840.0, 3840.0))
            .unwrap_err()
            .contains("4K"));
        assert!(plan_mp4(&info(10.0, 30.0, 3840.0, 2160.0)).is_ok());
        assert!(plan_mp4(&info(10.0, 30.0, 1921.0, 1080.0)).is_err());
        assert!(plan_mp4(&info(0.0, 30.0, 1920.0, 1080.0)).is_err());
        assert!(plan_mp4(&info(f64::NAN, 30.0, 1920.0, 1080.0)).is_err());
        assert_eq!(plan_mp4(&info(1.0, 240.0, 1920.0, 1080.0)).unwrap().fps, 60);
    }

    #[test]
    fn bitrate_scales_with_pixels_per_second() {
        let at = |w, h, fps| plan_mp4(&info(1.0, fps, w, h)).unwrap().bitrate();
        assert_eq!(at(1920.0, 1080.0, 30.0), 12_000_000);
        assert_eq!(at(1080.0, 1080.0, 30.0), 6_750_000);
        assert_eq!(at(3840.0, 2160.0, 60.0), 40_000_000);
        assert_eq!(at(320.0, 240.0, 24.0), 2_000_000);
    }

    #[test]
    fn renderers_share_the_frames_and_each_only_goes_forward() {
        let n = 3;
        let mut all: Vec<u32> = (0..n).flat_map(|k| frames_for(k, n, 10)).collect();
        assert_eq!(frames_for(1, n, 10).collect::<Vec<_>>(), vec![1, 4, 7]);
        all.sort();
        assert_eq!(all, (0..10).collect::<Vec<_>>());
        assert_eq!(pool_size(600, 16), 3);
        assert_eq!(pool_size(600, 2), 1);
        assert_eq!(pool_size(2, 16), 2);
    }

    #[test]
    fn frames_leave_in_order_whatever_order_they_arrive() {
        let mut order = Reorder::default();
        assert!(order.push(2, vec![2]).is_empty());
        assert!(order.push(1, vec![1]).is_empty());
        assert_eq!(order.waiting(), 2);
        let out: Vec<u32> = order.push(0, vec![0]).into_iter().map(|(i, _)| i).collect();
        assert_eq!(out, vec![0, 1, 2]);
        // A frame already written is ignored.
        assert!(order.push(1, vec![1]).is_empty());
        assert_eq!(order.push(3, vec![3]).len(), 1);
    }

    #[test]
    fn png_frames_become_opaque_bgra() {
        let mut bytes = Vec::new();
        {
            let mut enc = png::Encoder::new(&mut bytes, 2, 1);
            enc.set_color(png::ColorType::Rgba);
            let mut w = enc.write_header().unwrap();
            w.write_image_data(&[255, 0, 0, 10, 0, 0, 255, 255])
                .unwrap();
        }
        assert_eq!(
            png_to_bgra(&bytes, 2, 1).unwrap(),
            vec![0, 0, 255, 255, 255, 0, 0, 255]
        );
        assert!(png_to_bgra(&bytes, 4, 4).unwrap_err().contains("2x1"));
        assert!(png_to_bgra(b"not a png", 2, 1).is_err());
    }

    #[test]
    fn the_partial_file_sits_next_to_the_picked_one() {
        let p = std::path::Path::new("C:/videos/water cycle.mp4");
        assert_eq!(
            partial_path(p),
            std::path::Path::new("C:/videos/.water cycle.mp4.partial")
        );
    }

    #[test]
    fn the_failure_that_stopped_the_export_is_the_one_reported() {
        let c = || CANCELLED.to_string();
        let errs = |v: Vec<&str>| {
            v.into_iter()
                .map(String::from)
                .collect::<Vec<_>>()
                .into_iter()
        };
        assert_eq!(first_error(errs(vec![])), None);
        assert_eq!(
            first_error(errs(vec!["cancelled", "timed out", "cancelled"])).as_deref(),
            Some("timed out")
        );
        assert_eq!(
            first_error(errs(vec!["cancelled"])).as_deref(),
            Some(CANCELLED)
        );
        // The encoder failed: the renderers saw the channel close.
        assert_eq!(
            outcome(Some(c()), Err("encoder broke".into())),
            Err("encoder broke".into())
        );
        // The user cancelled: both sides say so.
        assert_eq!(outcome(Some(c()), Err(c())), Err(c()));
        // A renderer failed: the encoder was stopped because of it.
        assert_eq!(
            outcome(Some("page threw".into()), Err(c())),
            Err("page threw".into())
        );
        assert_eq!(outcome(None, Ok(())), Ok(()));
        assert_eq!(
            outcome(None, Err("disk full".into())),
            Err("disk full".into())
        );
    }

    #[test]
    fn a_cancelled_job_sees_its_flag() {
        let flag = jobs::start("job-a");
        jobs::cancel("job-b");
        assert!(!flag.load(std::sync::atomic::Ordering::SeqCst));
        jobs::cancel("job-a");
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
        jobs::finish("job-a");
        jobs::cancel("job-a");
    }
}
