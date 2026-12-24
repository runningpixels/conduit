//! The app gallery: a short list of apps the project's owner has reviewed,
//! served as static files.
//!
//! What makes the list trustworthy is its signature, not the website. The
//! owner signs it with a key that is never on a server or in CI; this build
//! holds the public half (`gallery.pub`). The list carries the sha256 of every
//! package, so the one signature covers them all. A build without a key has no
//! gallery.
//!
//! - The list and its signature are one file ([`Envelope`]), so a page cache
//!   or a half-finished deploy can't pair one with the other's older copy.
//! - Each list has a serial. A list older than the newest one seen here is
//!   refused: replaying an old one would undo a block.
//! - It is fetched only when the user opens the gallery, follows a gallery
//!   link or checks for updates. The last good copy is kept, for the blocks in
//!   it, and verified again each time it is read.
//!
//! Errors start with a code (`gallery-offline: ...`); the renderer has the
//! wording.

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine as _};
use minisign_verify::{PublicKey, Signature};
use provider_core::schema::{
    AppCategory, AppGallerySource, AppPackageAbility, AppPackageSite, GalleryApp,
};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    app_package::{self, Package, EXTENSION, MAX_PACKAGE_BYTES},
    db::repository::apps::{sha256_hex, GalleryCopy},
    open_requests::is_slug,
};

/// The index format this build reads.
pub const FORMAT: u32 = 1;
/// The list and its signature, on the site and in the cache.
pub const ENVELOPE_NAME: &str = "index.signed.json";
const MAX_ENVELOPE_BYTES: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(30);

/// This build has no gallery.
pub const UNAVAILABLE: &str = "gallery-unavailable";
/// "Only use models on this computer" is on.
pub const LOCAL_ONLY: &str = "gallery-local-only";
pub const OFFLINE: &str = "gallery-offline";
/// The signature, the serial or a package's hash is wrong.
pub const UNTRUSTED: &str = "gallery-untrusted";
/// No app by that name.
pub const MISSING: &str = "gallery-missing";
/// The owner withdrew this version.
pub const BLOCKED: &str = "blocked";

fn err<T>(code: &str, detail: impl std::fmt::Display) -> Result<T, String> {
    Err(format!("{code}: {detail}"))
}

// ── The files ────────────────────────────────────────────────────────────

/// `index.signed.json`. `index` is the signed text itself, kept as a string
/// so nothing re-writes it between signing and checking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Envelope {
    pub index: String,
    /// What `tauri signer sign` writes: a minisign signature in base64.
    pub signature: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub format: u32,
    /// Goes up by one each time the list changes.
    pub serial: u64,
    /// The day it was built, `YYYY-MM-DD`.
    pub updated: String,
    pub apps: Vec<Entry>,
    #[serde(default)]
    pub blocked: Vec<Block>,
}

/// One app, at its current version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub slug: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub category: AppCategory,
    pub version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    #[serde(default)]
    pub sites: Vec<AppPackageSite>,
    #[serde(default)]
    pub abilities: Vec<AppPackageAbility>,
    /// sha256 of the `.conduitapp` file.
    pub hash: String,
    /// sha256 of the page in it, which is what an app in the database has.
    pub page_hash: String,
    pub size: u64,
    /// What this version changed, in English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<String>,
    /// The words above in other languages, by locale code.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub locales: std::collections::BTreeMap<String, EntryText>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryText {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<String>,
}

impl Entry {
    /// This entry's words in `locale`, English where it has none.
    pub fn in_locale(&self, locale: &str) -> EntryText {
        let local = self.locales.get(locale).cloned().unwrap_or_default();
        EntryText {
            name: local.name.or_else(|| Some(self.name.clone())),
            description: local.description.or_else(|| self.description.clone()),
            changes: local.changes.or_else(|| self.changes.clone()),
        }
    }
}

/// A version nobody should run any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Block {
    pub slug: String,
    pub version: String,
    /// Finds the app also when it was added from a file.
    pub page_hash: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

// ── Checking ─────────────────────────────────────────────────────────────

/// A `gallery.pub` file: a minisign public key in base64.
pub fn parse_key(text: &str) -> Result<PublicKey, String> {
    let decoded = STANDARD
        .decode(text.trim())
        .map_err(|e| format!("the public key: {e}"))?;
    let decoded = String::from_utf8(decoded).map_err(|e| format!("the public key: {e}"))?;
    PublicKey::decode(&decoded).map_err(|e| format!("the public key: {e}"))
}

/// The list in `envelope`, if `key` signed it.
pub fn verify(envelope: &[u8], key: &PublicKey) -> Result<Index, String> {
    let envelope: Envelope =
        serde_json::from_slice(envelope).or_else(|e| err(UNTRUSTED, format!("not a list: {e}")))?;
    let signature = STANDARD
        .decode(envelope.signature.trim())
        .ok()
        .and_then(|s| String::from_utf8(s).ok())
        .and_then(|s| Signature::decode(&s).ok());
    let Some(signature) = signature else {
        return err(UNTRUSTED, "unreadable signature");
    };
    if let Err(e) = key.verify(envelope.index.as_bytes(), &signature, false) {
        return err(UNTRUSTED, e);
    }
    parse_index(&envelope.index)
}

fn parse_index(text: &str) -> Result<Index, String> {
    #[derive(Deserialize)]
    struct FormatOnly {
        format: u32,
    }
    match serde_json::from_str::<FormatOnly>(text) {
        Ok(f) if f.format > FORMAT => return err(app_package::NEWER, "the gallery"),
        Ok(_) => {}
        Err(e) => return err(UNTRUSTED, e),
    }
    let mut index: Index = serde_json::from_str(text).or_else(|e| err(UNTRUSTED, e))?;
    // Signed, but these two become part of an address.
    index
        .apps
        .retain(|a| is_slug(&a.slug) && app_package::is_version(&a.version));
    Ok(index)
}

// ── This build's gallery ─────────────────────────────────────────────────

const DEFAULT_BASE: &str = "https://conduitllm.com/gallery";

/// Forks and white-label builds have their own update server
/// (`CONDUIT_UPDATE_BASE`), and must not offer this project's apps or call its
/// website. They get a gallery only by naming their own.
const BASE: Option<&str> = match (
    option_env!("CONDUIT_GALLERY_BASE"),
    option_env!("CONDUIT_UPDATE_BASE"),
) {
    (Some(base), _) => Some(base),
    (None, Some(_)) => None,
    (None, None) => Some(DEFAULT_BASE),
};
const KEY: &str = match option_env!("CONDUIT_GALLERY_PUBKEY") {
    Some(key) => key,
    None => include_str!("../gallery.pub"),
};

struct Source {
    base: String,
    key: PublicKey,
}

fn source() -> Option<Source> {
    let (mut base, mut key) = (BASE.map(str::to_string), KEY.to_string());
    // A gallery on this computer, to try one before publishing it.
    if cfg!(debug_assertions) {
        if let (Ok(dev_base), Ok(dev_key)) = (
            std::env::var("CONDUIT_DEV_GALLERY_BASE"),
            std::env::var("CONDUIT_DEV_GALLERY_PUBKEY"),
        ) {
            (base, key) = (Some(dev_base), dev_key);
        }
    }
    Some(Source {
        base: base?.trim_end_matches('/').to_string(),
        key: parse_key(&key).ok()?,
    })
}

/// Whether this build has a gallery to show.
pub fn available() -> bool {
    source().is_some()
}

struct Held {
    index: Index,
    file: PathBuf,
}

static HELD: OnceLock<Mutex<Held>> = OnceLock::new();

/// Read the kept list. Called once at startup.
pub fn init(data_dir: &Path) {
    let file = data_dir.join("gallery").join(ENVELOPE_NAME);
    let index = source()
        .and_then(|s| verify(&std::fs::read(&file).ok()?, &s.key).ok())
        .unwrap_or_default();
    let _ = HELD.set(Mutex::new(Held { index, file }));
}

/// The newest list seen, without a request.
pub fn kept() -> Index {
    HELD.get()
        .map(|h| h.lock().unwrap_or_else(|e| e.into_inner()).index.clone())
        .unwrap_or_default()
}

/// Whether `new` may take the place of `old`: never an earlier list, and two
/// lists with one serial must be the same.
fn supersedes(new: &Index, old: &Index) -> Result<(), String> {
    if new.serial < old.serial || (new.serial == old.serial && new != old) {
        return err(
            UNTRUSTED,
            format!("list {} after list {}", new.serial, old.serial),
        );
    }
    Ok(())
}

fn keep(envelope: &[u8], index: Index) -> Result<(), String> {
    let Some(held) = HELD.get() else {
        return Ok(());
    };
    let mut held = held.lock().unwrap_or_else(|e| e.into_inner());
    supersedes(&index, &held.index)?;
    // Not being able to write it costs the memory of it, not this visit.
    if let Err(error) = write_whole(&held.file, envelope) {
        tracing::warn!(%error, "could not keep the gallery list");
    }
    held.index = index;
    Ok(())
}

fn write_whole(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = file.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let part = file.with_extension("part");
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, file)
}

async fn get(url: &str, max: usize) -> Result<Vec<u8>, String> {
    let url = Url::parse(url).or_else(|e| err(OFFLINE, e))?;
    let on_this_computer = cfg!(debug_assertions)
        && url
            .host_str()
            .is_some_and(|h| h == "127.0.0.1" || h == "localhost");
    if url.scheme() != "https" && !on_this_computer {
        return err(OFFLINE, "not https");
    }
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(format!(
            "{}-Gallery/{}",
            crate::brand::app_name().replace(char::is_whitespace, "-"),
            env!("CARGO_PKG_VERSION")
        ))
        .build()
        .or_else(|e| err(OFFLINE, e))?;
    let mut response = client
        .get(url)
        .send()
        .await
        .or_else(|e| err(OFFLINE, e.without_url()))?;
    if !response.status().is_success() {
        return err(OFFLINE, response.status());
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .or_else(|e| err(OFFLINE, e.without_url()))?
    {
        if bytes.len() + chunk.len() > max {
            return err(UNTRUSTED, "larger than it can be");
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// Fetch the list, check it and keep it.
pub async fn refresh(local_only: bool) -> Result<Index, String> {
    let Some(source) = source() else {
        return err(UNAVAILABLE, "no gallery in this build");
    };
    if local_only {
        return err(LOCAL_ONLY, "no requests");
    }
    let bytes = get(
        &format!("{}/{ENVELOPE_NAME}", source.base),
        MAX_ENVELOPE_BYTES,
    )
    .await?;
    let index = verify(&bytes, &source.key)?;
    keep(&bytes, index.clone())?;
    Ok(index)
}

/// Fetch the app `slug` at its current version, with its words in `locale`,
/// and what that version changed.
pub async fn fetch(
    slug: &str,
    locale: &str,
    local_only: bool,
) -> Result<(Package, Option<String>), String> {
    let index = refresh(local_only).await?;
    let Some(entry) = index.apps.iter().find(|a| a.slug == slug) else {
        return err(MISSING, slug);
    };
    if let Some(block) = find_block(&index.blocked, &entry.page_hash, None) {
        return err(BLOCKED, block.reason.as_deref().unwrap_or_default());
    }
    let source = source().ok_or(UNAVAILABLE)?;
    let bytes = get(
        &format!(
            "{}/{}/{}.{EXTENSION}",
            source.base, entry.slug, entry.version
        ),
        MAX_PACKAGE_BYTES,
    )
    .await?;
    let package = open_package(entry, &bytes, locale)?;
    Ok((package, entry.in_locale(locale).changes))
}

/// The list as the gallery page shows it. Withdrawn versions are left out.
pub fn listing(index: &Index, copies: &[GalleryCopy], locale: &str) -> Vec<GalleryApp> {
    index
        .apps
        .iter()
        .filter(|a| find_block(&index.blocked, &a.page_hash, None).is_none())
        .map(|entry| {
            let copy = copy_of(copies, &entry.slug);
            let words = entry.in_locale(locale);
            GalleryApp {
                slug: entry.slug.clone(),
                name: words.name.unwrap_or_default(),
                description: words.description,
                icon: entry.icon.clone(),
                category: entry.category,
                version: entry.version.clone(),
                author: entry.author.clone(),
                hosts: entry.sites.iter().map(|s| s.origin.clone()).collect(),
                app_id: copy.map(|c| c.id.clone()),
                update_available: copy.is_some_and(|c| newer(&entry.version, &c.source.version)),
            }
        })
        .collect()
}

/// The user's copy of `slug`. After "add as a separate app" there are two:
/// the one at the newest version counts.
pub fn copy_of<'a>(copies: &'a [GalleryCopy], slug: &str) -> Option<&'a GalleryCopy> {
    copies
        .iter()
        .filter(|c| c.source.slug == slug)
        .max_by_key(|c| (version_parts(&c.source.version), !c.changed))
}

fn version_parts(version: &str) -> Vec<u32> {
    version.split('.').filter_map(|p| p.parse().ok()).collect()
}

fn newer(a: &str, b: &str) -> bool {
    version_parts(a) > version_parts(b)
}

/// The package in `bytes`, if it is the one `entry` was signed for.
pub fn open_package(entry: &Entry, bytes: &[u8], locale: &str) -> Result<Package, String> {
    if sha256_hex(bytes) != entry.hash {
        return err(UNTRUSTED, "not the file that was reviewed");
    }
    let mut package = app_package::read(bytes)?;
    let page_hash = sha256_hex(package.html.as_bytes());
    if package.version != entry.version || page_hash != entry.page_hash {
        return err(UNTRUSTED, "the list describes another version");
    }
    let words = entry.in_locale(locale);
    if let Some(name) = words.name {
        package.meta.name = name;
    }
    package.meta.description = words.description;
    package.gallery = Some(AppGallerySource {
        slug: entry.slug.clone(),
        version: entry.version.clone(),
        page_hash,
    });
    Ok(package)
}

// ── Withdrawn versions ───────────────────────────────────────────────────

/// A page is blocked by what it is, however it got here. A gallery app the
/// user changed has a page of its own, so for that one the version it was
/// made from counts.
fn find_block<'a>(
    blocked: &'a [Block],
    page_hash: &str,
    from: Option<&AppGallerySource>,
) -> Option<&'a Block> {
    blocked.iter().find(|b| {
        b.page_hash == page_hash || from.is_some_and(|f| f.slug == b.slug && f.version == b.version)
    })
}

/// Refuse a withdrawn version, going by the newest list seen.
pub fn check_blocked(page_hash: &str, from: Option<&AppGallerySource>) -> Result<(), String> {
    let index = kept();
    match find_block(&index.blocked, page_hash, from) {
        Some(block) => err(BLOCKED, block.reason.as_deref().unwrap_or_default()),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Signed with a throwaway key by `tauri signer sign`; see the README there.
    const TEST_KEY: &str = include_str!("../tests/fixtures/gallery/test.pub");
    const SIGNED: &[u8] = include_bytes!("../tests/fixtures/gallery/index.signed.json");

    fn key() -> PublicKey {
        parse_key(TEST_KEY).unwrap()
    }

    fn block(slug: &str, version: &str, page_hash: &str) -> Block {
        Block {
            slug: slug.into(),
            version: version.into(),
            page_hash: page_hash.into(),
            reason: None,
        }
    }

    #[test]
    fn a_signed_list_is_read() {
        let index = verify(SIGNED, &key()).unwrap();
        assert_eq!(index.serial, 7);
        assert_eq!(index.apps[0].slug, "focus-timer");
        assert_eq!(
            index.apps[0].in_locale("de").name.as_deref(),
            Some("Fokus-Timer")
        );
        assert_eq!(
            index.apps[0].in_locale("fr").name.as_deref(),
            Some("Focus timer")
        );
    }

    #[test]
    fn any_change_to_the_list_or_its_signature_is_refused() {
        let good: Envelope = serde_json::from_slice(SIGNED).unwrap();
        let refused = |envelope: &Envelope| {
            let bytes = serde_json::to_vec(envelope).unwrap();
            let error = verify(&bytes, &key()).unwrap_err();
            assert!(error.starts_with(UNTRUSTED), "{error}");
        };
        let mut bad = good.clone();
        bad.index = bad.index.replace("focus-timer", "focus-tinker");
        refused(&bad);
        let mut bad = good.clone();
        bad.index.push(' ');
        refused(&bad);
        let mut bad = good.clone();
        bad.signature = String::new();
        refused(&bad);
        assert!(verify(b"{}", &key()).is_err());
        assert!(verify(&good.index.into_bytes(), &key()).is_err());
    }

    #[test]
    fn a_list_signed_by_another_key_is_refused() {
        // The updater's key: a real one, but not the gallery's.
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let other = config["plugins"]["updater"]["pubkey"].as_str().unwrap();
        let error = verify(SIGNED, &parse_key(other).unwrap()).unwrap_err();
        assert!(error.starts_with(UNTRUSTED), "{error}");
    }

    #[test]
    fn the_gallery_and_the_updater_have_different_keys() {
        assert!(!KEY.trim().is_empty() || parse_key(KEY).is_err());
        let config = include_str!("../tauri.conf.json");
        assert!(KEY.trim().is_empty() || !config.contains(KEY.trim()));
    }

    #[test]
    fn an_older_list_never_replaces_a_newer_one() {
        let list = |serial: u64, blocked: Vec<Block>| Index {
            serial,
            blocked,
            ..Index::default()
        };
        assert!(supersedes(&list(2, vec![]), &list(1, vec![])).is_ok());
        assert!(supersedes(&list(2, vec![]), &list(2, vec![])).is_ok());
        assert!(supersedes(&list(1, vec![]), &list(2, vec![])).is_err());
        let with_block = list(2, vec![block("a", "1.0.0", "x")]);
        assert!(supersedes(&list(2, vec![]), &with_block).is_err());
    }

    #[test]
    fn a_newer_format_says_so_and_a_bad_address_is_dropped() {
        assert!(parse_index(r#"{"format":2}"#)
            .unwrap_err()
            .starts_with(app_package::NEWER));
        let mut index = verify(SIGNED, &key()).unwrap();
        index.apps[0].slug = "../x".into();
        let text = serde_json::to_string(&index).unwrap();
        assert!(parse_index(&text).unwrap().apps.is_empty());
    }

    #[test]
    fn a_package_must_be_the_one_that_was_signed() {
        let entry = verify(SIGNED, &key()).unwrap().apps.remove(0);
        let file = include_bytes!("../tests/fixtures/gallery/focus-timer-1.0.0.conduitapp");
        let package = open_package(&entry, file, "de").unwrap();
        assert_eq!(package.meta.name, "Fokus-Timer");
        assert_eq!(package.gallery.unwrap().slug, "focus-timer");
        let mut flipped = file.to_vec();
        *flipped.last_mut().unwrap() ^= 1;
        assert!(open_package(&entry, &flipped, "en").is_err());
        let error = open_package(&entry, b"something else", "en").unwrap_err();
        assert!(error.starts_with(UNTRUSTED), "{error}");
    }

    #[test]
    fn the_listing_knows_the_users_copy_and_leaves_out_withdrawn_apps() {
        let mut index = verify(SIGNED, &key()).unwrap();
        let copy = |id: &str, version: &str, changed: bool| GalleryCopy {
            id: id.into(),
            source: AppGallerySource {
                slug: "focus-timer".into(),
                version: version.into(),
                page_hash: "x".into(),
            },
            changed,
        };
        assert_eq!(listing(&index, &[], "de")[0].name, "Fokus-Timer");
        index.apps[0].version = "1.10.0".into();
        let old = [copy("mine", "1.9.0", true)];
        assert!(listing(&index, &old, "en")[0].update_available);
        let both = [copy("new", "1.10.0", false), copy("mine", "1.9.0", true)];
        let row = listing(&index, &both, "en").remove(0);
        assert_eq!(row.app_id.as_deref(), Some("new"));
        assert!(!row.update_available);
        let hash = index.apps[0].page_hash.clone();
        index.blocked.push(block("focus-timer", "1.10.0", &hash));
        assert!(listing(&index, &both, "en").is_empty());
    }

    #[test]
    fn a_block_finds_the_page_and_changed_copies_of_that_version() {
        let blocked = [block("timer", "1.0.0", "bad")];
        let from = |version: &str| AppGallerySource {
            slug: "timer".into(),
            version: version.into(),
            page_hash: "bad".into(),
        };
        assert!(find_block(&blocked, "bad", None).is_some());
        assert!(find_block(&blocked, "changed", Some(&from("1.0.0"))).is_some());
        assert!(find_block(&blocked, "good", Some(&from("1.1.0"))).is_none());
        assert!(find_block(&blocked, "good", None).is_none());
    }
}
