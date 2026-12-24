//! Opening Conduit from outside: a double-clicked `.conduitapp` file, or a
//! `conduit://` link in a web page.
//!
//! Windows and Linux start Conduit with the file or link as an argument (the
//! single-instance plugin hands it over when Conduit is running); macOS sends
//! an event. Either way the request is only held here. The main page takes it
//! once it can show it, so it waits for first-run setup, and all it can lead
//! to is the Add screen.
//!
//! Any web page can fire a link, and a browser puts it on a command line. So a
//! link is the only thing read from the arguments it came with: it can't
//! smuggle in a file or `--open-app`. It names a gallery app and nothing else.

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

use tauri::{AppHandle, Emitter, Runtime};
use url::Url;

use crate::{app_package::EXTENSION, tray};

/// Something is waiting for [`take`]. No payload.
pub const OPEN_REQUEST_EVENT: &str = "open-request";

const MAX_SLUG_CHARS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenRequest {
    /// A `.conduitapp` file on this computer.
    AppFile(PathBuf),
    /// `<scheme>://gallery/<slug>`.
    GalleryApp(String),
    /// A link with our scheme that this version doesn't understand.
    UnknownLink,
}

/// The newest request nobody has taken yet.
static PENDING: Mutex<Option<OpenRequest>> = Mutex::new(None);

/// The link schemes this build registers, from the same place the installers
/// read them (`plugins.deep-link` in tauri.conf.json).
pub fn schemes(config: &tauri::Config) -> Vec<String> {
    config
        .plugins
        .0
        .get("deep-link")
        .and_then(|c| c.pointer("/desktop/schemes"))
        .and_then(|s| s.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|s| s.as_str())
                .map(str::to_ascii_lowercase)
                .collect()
        })
        .unwrap_or_default()
}

/// This process's arguments. Not `std::env::args`, which panics on a file
/// name that isn't valid Unicode.
pub fn process_args() -> Vec<String> {
    std::env::args_os()
        .map(|a| a.to_string_lossy().into_owned())
        .collect()
}

/// What a launch asks to open. `args` starts with the program itself.
pub fn from_args(args: &[String], cwd: &Path, schemes: &[String]) -> Option<OpenRequest> {
    let args = args.get(1..).unwrap_or_default();
    if let Some(link) = args.iter().find(|a| is_link(a, schemes)) {
        return Some(from_link(link));
    }
    args.iter()
        .filter(|a| !a.starts_with('-'))
        .find_map(|a| app_file(a, cwd))
}

/// What a URL handed over by the system asks to open (macOS).
pub fn from_url(url: &str, schemes: &[String]) -> Option<OpenRequest> {
    if is_link(url, schemes) {
        return Some(from_link(url));
    }
    app_file(url, Path::new(""))
}

fn is_link(text: &str, schemes: &[String]) -> bool {
    text.split_once(':')
        .is_some_and(|(scheme, _)| schemes.iter().any(|s| s.eq_ignore_ascii_case(scheme)))
}

/// Exactly `<scheme>://gallery/<slug>`, give or take a final slash, which
/// browsers may add.
fn from_link(link: &str) -> OpenRequest {
    let slug = link
        .split_once("://")
        .and_then(|(_, rest)| rest.strip_prefix("gallery/"))
        .map(|slug| slug.strip_suffix('/').unwrap_or(slug));
    match slug {
        Some(slug) if is_slug(slug) => OpenRequest::GalleryApp(slug.to_string()),
        _ => OpenRequest::UnknownLink,
    }
}

pub fn is_slug(slug: &str) -> bool {
    (1..=MAX_SLUG_CHARS).contains(&slug.len())
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A path, or the `file://` URL Linux and macOS send instead.
fn app_file(arg: &str, cwd: &Path) -> Option<OpenRequest> {
    let path = if arg.starts_with("file:") {
        Url::parse(arg).ok()?.to_file_path().ok()?
    } else {
        cwd.join(arg)
    };
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(EXTENSION))
        .then_some(OpenRequest::AppFile(path))
}

/// Hold a request for the main page.
pub fn hold(request: OpenRequest) {
    *PENDING.lock().unwrap_or_else(|e| e.into_inner()) = Some(request);
}

/// The waiting request, once.
pub fn take() -> Option<OpenRequest> {
    PENDING.lock().unwrap_or_else(|e| e.into_inner()).take()
}

/// Hold a request, bring the main window forward and tell its page.
pub fn open<R: Runtime>(app: &AppHandle<R>, request: OpenRequest) {
    hold(request);
    tray::show_main_window(app);
    let _ = app.emit_to("main", OPEN_REQUEST_EVENT, ());
}

/// A second launch while running. Returns false if it asks to open nothing.
pub fn handle_second_launch<R: Runtime>(app: &AppHandle<R>, args: &[String], cwd: &str) -> bool {
    let Some(request) = from_args(args, Path::new(cwd), &schemes(app.config())) else {
        return false;
    };
    open(app, request);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Option<OpenRequest> {
        let args: Vec<String> = std::iter::once("conduit-desktop")
            .chain(args.iter().copied())
            .map(str::to_string)
            .collect();
        from_args(&args, &cwd(), &["conduit".to_string()])
    }

    fn cwd() -> PathBuf {
        std::env::temp_dir()
    }

    #[test]
    fn a_link_names_a_gallery_app_and_nothing_else() {
        let gallery = |s: &str| Some(OpenRequest::GalleryApp(s.to_string()));
        assert_eq!(
            parse(&["conduit://gallery/focus-timer"]),
            gallery("focus-timer")
        );
        assert_eq!(
            parse(&["conduit://gallery/focus-timer/"]),
            gallery("focus-timer")
        );
        assert_eq!(parse(&["CONDUIT://gallery/a1"]), gallery("a1"));
        let long = format!("conduit://gallery/{}", "a".repeat(65));
        for link in [
            "conduit:",
            "conduit://",
            "conduit://gallery/",
            "conduit://gallery//",
            "conduit://gallery/Focus",
            "conduit://gallery/a/b",
            "conduit://gallery/../a",
            "conduit://gallery/a?url=https://example.com/x.conduitapp",
            "conduit://gallery/a#b",
            "conduit://gallery/a%2Fb",
            "conduit://install/a",
            "conduit:gallery/a",
            "conduit://user@gallery/a",
            "conduit:///tmp/x.conduitapp",
            long.as_str(),
        ] {
            assert_eq!(parse(&[link]), Some(OpenRequest::UnknownLink), "{link}");
        }
    }

    #[test]
    fn a_link_is_the_only_argument_that_counts() {
        // A quote in a link could end it early on a Windows command line.
        assert_eq!(
            parse(&["--open-app", "abc", r"\\host\x.conduitapp", "conduit://x"]),
            Some(OpenRequest::UnknownLink)
        );
        assert_eq!(
            parse(&["conduit://gallery/a", "evil.conduitapp"]),
            Some(OpenRequest::GalleryApp("a".into()))
        );
    }

    #[test]
    fn a_file_is_found_as_a_path_or_a_url() {
        let file = cwd().join("My app.conduitapp");
        let want = Some(OpenRequest::AppFile(file.clone()));
        assert_eq!(parse(&[file.to_str().unwrap()]), want);
        assert_eq!(parse(&["My app.conduitapp"]), want);
        let url = Url::from_file_path(&file).unwrap();
        assert_eq!(parse(&[url.as_str()]), want);
        assert_eq!(from_url(url.as_str(), &[]), want);
        assert_eq!(
            parse(&["X.CONDUITAPP"]),
            Some(OpenRequest::AppFile(cwd().join("X.CONDUITAPP")))
        );
    }

    #[test]
    fn other_launches_open_nothing() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&["--background"]), None);
        assert_eq!(parse(&["--open-app", "abc"]), None);
        assert_eq!(parse(&["notes.txt"]), None);
        assert_eq!(parse(&["--x.conduitapp"]), None);
        assert_eq!(parse(&["https://example.com/x.conduitapp.html"]), None);
        assert_eq!(from_args(&[], &cwd(), &["conduit".into()]), None);
        // The program's own path is not a file to open.
        assert_eq!(from_args(&["x.conduitapp".into()], &cwd(), &[]), None);
    }

    #[test]
    fn the_schemes_come_from_the_config_the_installers_use() {
        let config: tauri::Config =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        assert_eq!(schemes(&config), ["conduit"]);
        let files = config.bundle.file_associations.unwrap();
        assert_eq!(files[0].ext[0].0, EXTENSION);
    }

    #[test]
    fn a_request_is_taken_once_and_the_newest_wins() {
        hold(OpenRequest::UnknownLink);
        hold(OpenRequest::GalleryApp("a".into()));
        assert_eq!(take(), Some(OpenRequest::GalleryApp("a".into())));
        assert_eq!(take(), None);
    }
}
