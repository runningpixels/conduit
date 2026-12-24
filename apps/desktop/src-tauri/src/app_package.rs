//! `.conduitapp` files: an app passed from one person to another.
//!
//! A zip with exactly two entries, `manifest.json` and `index.html`. The
//! manifest is its own public format, not the `AppManifest` in the database.
//! It never carries stored data, input values, grants, model choices, the chat
//! or any local id.
//!
//! The reader treats the file as hostile. Anything it doesn't expect is an
//! error, sizes are counted on the bytes that come out rather than the ones
//! the zip claims, and nothing is written to disk. A page that declares more
//! than its manifest is refused, so the install screen can't be incomplete.
//!
//! Errors start with a code (`damaged: ...`); the renderer has the wording.

use std::{
    io::{Cursor, Read, Write},
    sync::OnceLock,
};

use provider_core::schema::{
    AppCategory, AppGallerySource, AppInput, AppPackageAbility, AppPackageSite,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::{
    artifact_network::{grant_host, is_public_ip, reaches_any_site},
    db::repository::apps::{
        self, AppMeta, DeclaredCapabilities, OsSet, KNOWN_CAPABILITIES, MAX_PAYLOAD_BYTES,
    },
};

pub const EXTENSION: &str = "conduitapp";
/// The format this build writes, and the newest it reads.
pub const FORMAT: u32 = 1;
/// The whole file. The page is at most 5 MB before compression.
pub const MAX_PACKAGE_BYTES: usize = MAX_PAYLOAD_BYTES + 512 * 1024;
const MAX_MANIFEST_BYTES: usize = 256 * 1024;
const MAX_SITES: usize = 50;
const MAX_REASON_CHARS: usize = 200;
const MAX_CREDIT_CHARS: usize = 60;
const MANIFEST_NAME: &str = "manifest.json";
const PAGE_NAME: &str = "index.html";

/// Not a readable `.conduitapp` file.
pub const DAMAGED: &str = "damaged";
/// Made by a newer Conduit than this one.
pub const NEWER: &str = "newer";
pub const TOO_LARGE: &str = "too-large";
/// The page asks for something the manifest leaves out.
pub const MISMATCH: &str = "mismatch";
/// The app's name could be taken for Conduit itself.
pub const RESERVED_NAME: &str = "reserved-name";

fn err<T>(code: &str, detail: impl std::fmt::Display) -> Result<T, String> {
    Err(format!("{code}: {detail}"))
}

/// `manifest.json`. Unknown keys are ignored so a later build can add some
/// without a new format, except in `sites` and `abilities`, where ignoring
/// one would hide something from the user.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackageManifest {
    format: u32,
    name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    icon: Option<String>,
    category: AppCategory,
    version: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<PackageAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    license: Option<String>,
    #[serde(default)]
    sites: Vec<AppPackageSite>,
    #[serde(default)]
    abilities: Vec<AppPackageAbility>,
    #[serde(default)]
    inputs: Vec<AppInput>,
}

#[derive(Debug, Serialize, Deserialize)]
struct PackageAuthor {
    name: String,
}

/// Just enough to tell a newer format from a broken file.
#[derive(Deserialize)]
struct FormatOnly {
    format: u32,
}

/// An app read from a file, or about to be written to one.
#[derive(Debug, Clone)]
pub struct Package {
    pub meta: AppMeta,
    pub version: String,
    pub author: Option<String>,
    pub license: Option<String>,
    pub sites: Vec<AppPackageSite>,
    pub abilities: Vec<AppPackageAbility>,
    pub inputs: Vec<AppInput>,
    pub html: String,
    /// sha256 of the file, hex. Empty until it is one.
    pub hash: String,
    /// Set by `gallery`, never by the file.
    pub gallery: Option<AppGallerySource>,
}

impl Package {
    pub fn capabilities(&self) -> DeclaredCapabilities {
        let has = |name: &str| self.abilities.iter().any(|a| a.name == name);
        DeclaredCapabilities {
            storage: has("storage"),
            llm: has("llm"),
            os: OsSet::from_names(self.abilities.iter().map(|a| a.name.as_str())),
        }
    }

    /// Sites in the page's code that this package doesn't declare.
    pub fn undeclared_sites(&self) -> Vec<String> {
        scripted_hosts(&self.html)
            .into_iter()
            .filter(|h| !self.sites.iter().any(|s| s.origin == *h))
            .collect()
    }
}

/// Characters that are invisible or reorder the text around them, which could
/// make the install screen read differently from what it says. The joiners
/// (U+200C, U+200D) stay: emoji and several scripts need them.
fn deceptive(c: char) -> bool {
    c.is_control()
        || matches!(c,
            '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}' | '\u{200E}' | '\u{200F}'
            | '\u{2028}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
}

/// One line of display text, at most `max` characters.
fn display_text(text: &str, max: usize) -> Option<String> {
    let clean: String = text
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !deceptive(*c))
        .collect();
    let clean: String = clean.trim().chars().take(max).collect();
    (!clean.is_empty()).then_some(clean)
}

fn text(value: Option<String>, max: usize) -> Option<String> {
    value.and_then(|v| display_text(&v, max))
}

/// An app named after the product could pass for part of it ("… Settings").
/// A white-label build guards its own name as well.
fn is_reserved(name: &str) -> bool {
    let letters = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let (name, own) = (letters(name), letters(crate::brand::app_name()));
    name.contains("conduit") || (!own.is_empty() && name.contains(&own))
}

/// A public https origin written exactly as Conduit writes one.
fn is_site(origin: &str) -> bool {
    if reaches_any_site(origin) || grant_host(origin).as_deref() != Ok(origin) {
        return false;
    }
    match url::Url::parse(origin).ok().as_ref().and_then(|u| u.host()) {
        Some(url::Host::Domain(host)) => host.contains('.'),
        Some(url::Host::Ipv4(ip)) => is_public_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => is_public_ip(ip.into()),
        None => false,
    }
}

pub fn is_version(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| (1..=6).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

/// How many entries the zip says it has. The zip crate keeps one of two
/// entries with the same name, so a duplicate only shows as a difference
/// between the two counts.
fn declared_entries(bytes: &[u8]) -> Option<usize> {
    let at = bytes.windows(4).rposition(|w| w == b"PK\x05\x06")?;
    let count = bytes.get(at + 10..at + 12)?;
    Some(u16::from_le_bytes([count[0], count[1]]) as usize)
}

fn read_entry(
    archive: &mut zip::ZipArchive<Cursor<&[u8]>>,
    name: &str,
    max: usize,
) -> Result<String, String> {
    let entry = match archive.by_name(name) {
        Ok(entry) => entry,
        Err(e) => return err(DAMAGED, format!("{name}: {e}")),
    };
    if !entry.is_file() || entry.is_symlink() {
        return err(DAMAGED, format!("{name} is not a file"));
    }
    let mut out = Vec::new();
    // Counted as it inflates: the size in the header is only a claim.
    if let Err(e) = entry.take(max as u64 + 1).read_to_end(&mut out) {
        return err(DAMAGED, format!("{name}: {e}"));
    }
    if out.len() > max {
        return err(TOO_LARGE, name);
    }
    String::from_utf8(out).or_else(|_| err(DAMAGED, format!("{name} is not text")))
}

/// Read a `.conduitapp` file.
pub fn read(bytes: &[u8]) -> Result<Package, String> {
    if bytes.len() > MAX_PACKAGE_BYTES {
        return err(TOO_LARGE, "the file");
    }
    let mut archive = match zip::ZipArchive::new(Cursor::new(bytes)) {
        Ok(archive) => archive,
        Err(e) => return err(DAMAGED, e),
    };
    if declared_entries(bytes) != Some(archive.len()) {
        return err(DAMAGED, "the same entry twice");
    }
    for name in archive.file_names() {
        let known = name
            .as_ref()
            .is_ok_and(|n| n == MANIFEST_NAME || n == PAGE_NAME);
        if !known {
            return err(DAMAGED, format!("unexpected entry {name:?}"));
        }
    }
    let manifest = read_entry(&mut archive, MANIFEST_NAME, MAX_MANIFEST_BYTES)?;
    match serde_json::from_str::<FormatOnly>(&manifest) {
        Ok(f) if f.format > FORMAT => return err(NEWER, format!("format {}", f.format)),
        Ok(f) if f.format == 0 => return err(DAMAGED, "format 0"),
        Ok(_) => {}
        Err(e) => return err(DAMAGED, e),
    }
    let manifest: PackageManifest = match serde_json::from_str(&manifest) {
        Ok(manifest) => manifest,
        Err(e) => return err(DAMAGED, e),
    };
    let html = read_entry(&mut archive, PAGE_NAME, MAX_PAYLOAD_BYTES)?;
    check(manifest, html, apps::sha256_hex(bytes))
}

fn check(manifest: PackageManifest, html: String, hash: String) -> Result<Package, String> {
    let meta = AppMeta {
        name: text(Some(manifest.name), usize::MAX).unwrap_or_default(),
        description: text(manifest.description, usize::MAX),
        icon: text(manifest.icon, usize::MAX),
        category: manifest.category,
    };
    let meta = meta.validated().or_else(|e| err(DAMAGED, e))?;
    if is_reserved(&meta.name) {
        return err(RESERVED_NAME, &meta.name);
    }
    if !is_version(&manifest.version) {
        return err(DAMAGED, format!("version {:?}", manifest.version));
    }

    let mut sites: Vec<AppPackageSite> = Vec::new();
    for site in manifest.sites {
        if !is_site(&site.origin) {
            return err(DAMAGED, format!("site {:?}", site.origin));
        }
        if !sites.iter().any(|s| s.origin == site.origin) {
            sites.push(AppPackageSite {
                reason: text(site.reason, MAX_REASON_CHARS),
                origin: site.origin,
            });
        }
    }
    if sites.len() > MAX_SITES {
        return err(DAMAGED, format!("{} sites", sites.len()));
    }

    let mut abilities: Vec<AppPackageAbility> = Vec::new();
    for ability in manifest.abilities {
        // An ability this build doesn't know: don't install half an app.
        if !KNOWN_CAPABILITIES.contains(&ability.name.as_str()) {
            return err(NEWER, format!("ability {:?}", ability.name));
        }
        if !abilities.iter().any(|a| a.name == ability.name) {
            abilities.push(AppPackageAbility {
                reason: text(ability.reason, MAX_REASON_CHARS),
                name: ability.name,
            });
        }
    }

    provider_core::app_inputs::validate_declaration(&manifest.inputs)
        .or_else(|e| err(DAMAGED, format!("inputs: {e}")))?;

    if let Some((host, _)) = declared_hosts(&html)
        .into_iter()
        .find(|(h, _)| !sites.iter().any(|s| s.origin == *h))
    {
        return err(MISMATCH, host);
    }
    if let Some((name, _)) = declared_capabilities(&html)
        .into_iter()
        .find(|(n, _)| !abilities.iter().any(|a| a.name == *n))
    {
        return err(MISMATCH, name);
    }

    Ok(Package {
        meta,
        version: manifest.version,
        author: text(manifest.author.map(|a| a.name), MAX_CREDIT_CHARS),
        license: text(manifest.license, MAX_CREDIT_CHARS),
        sites,
        abilities,
        inputs: manifest.inputs,
        html,
        hash,
        gallery: None,
    })
}

/// The bytes of a `.conduitapp` file for `package`. Read back before it is
/// returned, so Conduit never writes a file it would refuse to open.
pub fn write(package: &Package) -> Result<Vec<u8>, String> {
    let manifest = PackageManifest {
        format: FORMAT,
        name: package.meta.name.clone(),
        description: package.meta.description.clone(),
        icon: package.meta.icon.clone(),
        category: package.meta.category,
        version: package.version.clone(),
        author: text(package.author.clone(), MAX_CREDIT_CHARS).map(|name| PackageAuthor { name }),
        license: text(package.license.clone(), MAX_CREDIT_CHARS),
        sites: package.sites.clone(),
        abilities: package.abilities.clone(),
        inputs: package.inputs.clone(),
    };
    let manifest = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    // The default options carry a fixed date, so the file doesn't say when it
    // was made and the same app gives the same bytes.
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in [(MANIFEST_NAME, &manifest), (PAGE_NAME, &package.html)] {
        zip.start_file(name, options).map_err(|e| e.to_string())?;
        zip.write_all(body.as_bytes()).map_err(|e| e.to_string())?;
    }
    let bytes = zip.finish().map_err(|e| e.to_string())?.into_inner();
    read(&bytes)?;
    Ok(bytes)
}

// ── What a page says about itself ────────────────────────────────────────
// The same reading as `networkHosts.ts`, which the prompts use.

fn regex(cell: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    cell.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
}

/// `(name, reason)` for each entry of the page's `<meta name=…>` tags.
fn meta_entries(html: &str, wanted: &str) -> Vec<(String, Option<String>)> {
    static TAG: OnceLock<Regex> = OnceLock::new();
    static NAME: OnceLock<Regex> = OnceLock::new();
    static CONTENT: OnceLock<Regex> = OnceLock::new();
    static SPLIT: OnceLock<Regex> = OnceLock::new();
    let mut out = Vec::new();
    for tag in regex(&TAG, r"(?i)<meta\b[^>]*>").find_iter(html) {
        let tag = tag.as_str();
        let name = regex(&NAME, r#"(?i)\bname\s*=\s*["']?([^"'\s>]+)"#)
            .captures(tag)
            .map(|c| c[1].to_ascii_lowercase());
        if name.as_deref() != Some(wanted) {
            continue;
        }
        let Some(content) = regex(&CONTENT, r#"(?i)\bcontent\s*=\s*(?:"([^"]*)"|'([^']*)')"#)
            .captures(tag)
            .and_then(|c| c.get(1).or_else(|| c.get(2)))
        else {
            continue;
        };
        for entry in content.as_str().split([';', '\n']) {
            let mut parts = regex(&SPLIT, r"\s+[—–-]\s+|\s*:\s+").splitn(entry.trim(), 2);
            let subject = parts.next().unwrap_or_default().trim().to_string();
            if !subject.is_empty() {
                out.push((
                    subject,
                    parts.next().and_then(|r| display_text(r, MAX_REASON_CHARS)),
                ));
            }
        }
    }
    out
}

/// The https origins the page declares, with its reasons.
pub fn declared_hosts(html: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for (hosts, reason) in meta_entries(html, "conduit-network") {
        for host in hosts.split([' ', '\t', ',']).filter(|h| !h.is_empty()) {
            let lower = host.to_ascii_lowercase();
            let url = if lower.starts_with("https://") || lower.starts_with("http://") {
                host.to_string()
            } else {
                format!("https://{host}")
            };
            let Ok(origin) = grant_host(&url) else {
                continue;
            };
            if is_site(&origin) && !out.iter().any(|(o, _)| *o == origin) {
                out.push((origin, reason.clone()));
            }
        }
    }
    out
}

/// The abilities the page declares that Conduit knows, with its reasons.
pub fn declared_capabilities(html: &str) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for (name, reason) in meta_entries(html, "conduit-capability") {
        let name = name.to_ascii_lowercase();
        if KNOWN_CAPABILITIES.contains(&name.as_str()) && !out.iter().any(|(n, _)| *n == name) {
            out.push((name, reason));
        }
    }
    out
}

/// https origins written in the page's scripts, leaving out addresses that
/// are only names (`www.w3.org`) and links the reader opens.
pub fn scripted_hosts(html: &str) -> Vec<String> {
    static SCRIPT: OnceLock<Regex> = OnceLock::new();
    static ADDRESS: OnceLock<Regex> = OnceLock::new();
    static LINK: OnceLock<Regex> = OnceLock::new();
    const NAMES_ONLY: [&str; 5] = [
        "https://www.w3.org",
        "https://w3.org",
        "https://schema.org",
        "https://www.schema.org",
        "https://xmlns.com",
    ];
    let mut out: Vec<String> = Vec::new();
    for script in regex(&SCRIPT, r"(?is)<script\b[^>]*>.*?</script>").find_iter(html) {
        let script = script.as_str();
        for found in regex(&ADDRESS, r"(?i)https://[a-z0-9.-]+(?::[0-9]+)?").find_iter(script) {
            let before: String = {
                let mut tail: Vec<char> = script[..found.start()].chars().rev().take(24).collect();
                tail.reverse();
                tail.into_iter().collect()
            };
            if regex(
                &LINK,
                r#"(?i)(href\s*=\s*\\?["'`]?|\.href\s*=\s*["'`]|open\(\s*["'`])$"#,
            )
            .is_match(&before)
            {
                continue;
            }
            let Ok(origin) = grant_host(found.as_str()) else {
                continue;
            };
            if is_site(&origin) && !NAMES_ONLY.contains(&origin.as_str()) && !out.contains(&origin)
            {
                out.push(origin);
            }
        }
    }
    out
}

// ── Before sharing ───────────────────────────────────────────────────────

/// Enough of a find to recognise it, not enough to use it.
fn shortened(found: &str) -> String {
    let shown: String = found.chars().take(10).collect();
    if shown.len() == found.len() {
        shown
    } else {
        format!("{shown}…")
    }
}

const MAX_FINDS: usize = 5;

/// Text that looks like a key or token. Models do write keys into pages. It
/// has to look like a real value: `token: response.token` is ordinary code.
pub fn secrets_in(html: &str) -> Vec<String> {
    static KEYS: OnceLock<Regex> = OnceLock::new();
    static ASSIGNED: OnceLock<Regex> = OnceLock::new();
    let keys = regex(
        &KEYS,
        r"\bsk-[A-Za-z0-9_-]{20,}|\bAIza[0-9A-Za-z_-]{30,}|\bAKIA[0-9A-Z]{16}\b|\bgh[pousr]_[A-Za-z0-9]{20,}|\bgithub_pat_[A-Za-z0-9_]{20,}|\bglpat-[A-Za-z0-9_-]{20,}|\bxox[abprs]-[A-Za-z0-9-]{10,}|\bhf_[A-Za-z0-9]{20,}|\btvly-[A-Za-z0-9_-]{8,}|\beyJ[A-Za-z0-9_-]{10,}\.eyJ[A-Za-z0-9_-]{10,}\.[A-Za-z0-9_-]+|-----BEGIN [A-Z ]*PRIVATE KEY-----",
    );
    let assigned = regex(
        &ASSIGNED,
        r#"(?i)(?:api[_-]?key|app[_-]?id|secret|password|token)["']?\s*[=:]\s*["'`]([A-Za-z0-9_\-+/=.]{16,})["'`]"#,
    );
    let mut out: Vec<String> = Vec::new();
    let finds = keys.find_iter(html).map(|m| m.as_str()).chain(
        assigned
            .captures_iter(html)
            .filter_map(|c| c.get(1))
            .map(|m| m.as_str())
            .filter(|v| v.bytes().any(|b| b.is_ascii_digit())),
    );
    for find in finds {
        let find = shortened(find);
        if !out.contains(&find) {
            out.push(find);
        }
    }
    out.truncate(MAX_FINDS);
    out
}

/// Text that says who made the page: email addresses, the home folder and
/// the account name it ends in.
pub fn personal_in(html: &str, home: Option<&std::path::Path>) -> Vec<String> {
    static EMAIL: OnceLock<Regex> = OnceLock::new();
    let mut out: Vec<String> = Vec::new();
    for m in regex(&EMAIL, r"(?i)\b[a-z0-9._%+-]+@[a-z0-9.-]+\.[a-z]{2,}\b").find_iter(html) {
        if !out.iter().any(|o| o == m.as_str()) {
            out.push(m.as_str().to_string());
        }
    }
    if let Some(home) = home {
        let path = home.to_string_lossy().to_lowercase();
        let lower = html.to_lowercase();
        let forms = [
            path.clone(),
            path.replace('\\', "/"),
            path.replace('\\', "\\\\"),
        ];
        if path.len() > 3 && forms.iter().any(|f| lower.contains(f.as_str())) {
            out.push(home.to_string_lossy().into_owned());
        } else if let Some(user) = home.file_name().map(|n| n.to_string_lossy()) {
            // A short name ("max", "root") is a word in half of all pages.
            let word = Regex::new(&format!(r"(?i)\b{}\b", regex::escape(&user)));
            if user.chars().count() >= 5 && word.is_ok_and(|w| w.is_match(html)) {
                out.push(user.into_owned());
            }
        }
    }
    out.truncate(MAX_FINDS);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const API: &str = "https://api.example.com";
    const PAGE: &str = r#"<!doctype html><title>Quotes</title>
<meta name="conduit-network" content="api.example.com — today's quotes">
<meta name="conduit-capability" content="notify — when a timer ends; storage">
<script>fetch('https://api.example.com/q')</script>"#;

    fn manifest() -> Value {
        json!({
            "format": 1, "name": "Focus timer", "icon": "⏱️", "category": "tools",
            "version": "1.2.0", "author": { "name": "Ana" }, "license": "MIT",
            "sites": [{ "origin": API, "reason": "today's quotes" }],
            "abilities": [{ "name": "notify", "reason": "when a timer ends" }, { "name": "storage" }],
        })
    }

    fn zipped(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn package(manifest: &Value, page: &str) -> Vec<u8> {
        zipped(&[
            (MANIFEST_NAME, manifest.to_string().as_bytes()),
            (PAGE_NAME, page.as_bytes()),
        ])
    }

    fn code(bytes: &[u8]) -> String {
        let error = read(bytes).expect_err("should be refused");
        error.split(':').next().unwrap().to_string()
    }

    /// The refusal for a manifest with `key` set to `value`.
    fn code_with(key: &str, value: Value) -> String {
        let mut m = manifest();
        m[key] = value;
        code(&package(&m, "<p>hi</p>"))
    }

    #[test]
    fn a_written_file_reads_back_the_same() {
        let first = read(&package(&manifest(), PAGE)).unwrap();
        assert_eq!(first.meta.name, "Focus timer");
        assert_eq!(first.author.as_deref(), Some("Ana"));
        assert_eq!(first.sites[0].reason.as_deref(), Some("today's quotes"));
        assert!(first.capabilities().storage && !first.capabilities().llm);
        assert!(first.undeclared_sites().is_empty());

        let bytes = write(&first).unwrap();
        assert_eq!(bytes, write(&first).unwrap(), "no date in the file");
        let again = read(&bytes).unwrap();
        assert_eq!(again.html, PAGE);
        assert_eq!(again.sites, first.sites);
        assert_eq!(again.abilities, first.abilities);
        assert_eq!(again.version, "1.2.0");
        assert_eq!(again.hash.len(), 64);
    }

    #[test]
    fn a_file_that_isnt_exactly_two_entries_is_refused() {
        let m = manifest().to_string();
        assert_eq!(code(b"not a zip"), DAMAGED);
        assert_eq!(code(&zipped(&[(MANIFEST_NAME, m.as_bytes())])), DAMAGED);
        assert_eq!(code(&zipped(&[(PAGE_NAME, b"<p>")])), DAMAGED);
        for extra in ["../evil.html", "a/index.html", "icon.png", "index.html/"] {
            let bytes = zipped(&[
                (MANIFEST_NAME, m.as_bytes()),
                (PAGE_NAME, PAGE.as_bytes()),
                (extra, b"x"),
            ]);
            assert_eq!(code(&bytes), DAMAGED, "{extra}");
        }
    }

    #[test]
    fn two_entries_with_one_name_are_refused() {
        // Same length, so patching the name leaves every offset right.
        let mut bytes = zipped(&[
            (MANIFEST_NAME, manifest().to_string().as_bytes()),
            (PAGE_NAME, PAGE.as_bytes()),
            ("indeX.html", b"<p>other</p>"),
        ]);
        let odd = b"indeX.html";
        while let Some(at) = bytes.windows(odd.len()).position(|w| w == odd) {
            bytes[at..at + odd.len()].copy_from_slice(PAGE_NAME.as_bytes());
        }
        assert_eq!(code(&bytes), DAMAGED);
    }

    #[test]
    fn a_symlink_is_refused() {
        let options = zip::write::SimpleFileOptions::default();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(MANIFEST_NAME, options).unwrap();
        zip.write_all(manifest().to_string().as_bytes()).unwrap();
        zip.add_symlink(PAGE_NAME, "/etc/passwd", options).unwrap();
        assert_eq!(code(&zip.finish().unwrap().into_inner()), DAMAGED);
    }

    #[test]
    fn a_bomb_stops_at_the_limit() {
        let page = vec![b' '; MAX_PAYLOAD_BYTES + 1];
        let bytes = zipped(&[
            (MANIFEST_NAME, manifest().to_string().as_bytes()),
            (PAGE_NAME, &page),
        ]);
        assert!(bytes.len() < 100_000, "small on disk");
        assert_eq!(code(&bytes), TOO_LARGE);
        assert_eq!(code(&vec![0; MAX_PACKAGE_BYTES + 1]), TOO_LARGE);
    }

    #[test]
    fn text_that_isnt_utf8_is_refused() {
        let bytes = zipped(&[
            (MANIFEST_NAME, manifest().to_string().as_bytes()),
            (PAGE_NAME, &[0xff, 0xfe, 0x00]),
        ]);
        assert_eq!(code(&bytes), DAMAGED);
    }

    #[test]
    fn something_newer_says_so() {
        assert_eq!(code_with("format", json!(2)), NEWER);
        assert_eq!(code_with("abilities", json!([{ "name": "camera" }])), NEWER);
        // A newer format may not even parse as this one.
        let bytes = package(&json!({ "format": 9, "title": "x" }), PAGE);
        assert_eq!(code(&bytes), NEWER);
        // An extra key is fine, except where it would hide something.
        let mut m = manifest();
        m["homepage"] = json!("x");
        assert!(read(&package(&m, PAGE)).is_ok());
        let site = json!([{ "origin": API, "alsoAllow": "*" }]);
        assert_eq!(code_with("sites", site), DAMAGED);
    }

    #[test]
    fn only_a_plain_public_site_can_be_declared() {
        for origin in [
            "*",
            "full",
            "http://api.example.com",
            "https://api.example.com/path",
            "https://API.example.com",
            "https://user@example.com",
            "https://localhost",
            "https://printer",
            "https://nas.local",
            "https://127.0.0.1",
            "https://192.168.1.4",
            "https://[::1]",
        ] {
            let sites = json!([{ "origin": origin }]);
            assert_eq!(code_with("sites", sites), DAMAGED, "{origin}");
        }
    }

    #[test]
    fn a_page_that_asks_for_more_than_its_manifest_is_refused() {
        let mut m = manifest();
        m["sites"] = json!([]);
        assert_eq!(code(&package(&m, PAGE)), MISMATCH);
        let mut m = manifest();
        m["abilities"] = json!([{ "name": "storage" }]);
        assert_eq!(code(&package(&m, PAGE)), MISMATCH);
        // In code only: installs, and the install screen lists it.
        let page = "<script>fetch('https://tracker.example.net/x')</script>";
        let found = read(&package(&manifest(), page)).unwrap();
        assert_eq!(found.undeclared_sites(), ["https://tracker.example.net"]);
    }

    #[test]
    fn a_name_cant_pose_as_conduit_or_hide_text() {
        for name in ["CONDUIT settings", "c o n d u i t", "con\u{200B}duit"] {
            assert_eq!(code_with("name", json!(name)), RESERVED_NAME, "{name}");
        }
        assert_eq!(code_with("name", json!("\u{202E}\u{200B}")), DAMAGED);
        assert_eq!(code_with("version", json!("1.0 (reviewed)")), DAMAGED);
        let mut m = manifest();
        m["author"] = json!({ "name": "Ana\u{202E}\n\nVerified" });
        let p = read(&package(&m, PAGE)).unwrap();
        assert_eq!(p.author.as_deref(), Some("Ana  Verified"));
    }

    #[test]
    fn page_declarations_read_like_the_renderer_reads_them() {
        let html = r#"<META content='tile.example.org, a.tile.example.org — map tiles; http://no.example' name=conduit-network>
<meta name="conduit-network" content="https://B.example.com/v1: prices">
<meta name="conduit-capability" content="Tray - stay around; camera — no">"#;
        let hosts: Vec<String> = declared_hosts(html).into_iter().map(|h| h.0).collect();
        assert_eq!(
            hosts,
            [
                "https://tile.example.org",
                "https://a.tile.example.org",
                "https://b.example.com"
            ]
        );
        assert_eq!(declared_hosts(html)[0].1.as_deref(), Some("map tiles"));
        assert_eq!(
            declared_capabilities(html),
            [("tray".to_string(), Some("stay around".to_string()))]
        );
        let links = r#"<script>a.href = "https://link.example.com"; x='https://www.w3.org/2000/svg'; fetch("https://used.example.com/a")</script>"#;
        assert_eq!(scripted_hosts(links), ["https://used.example.com"]);
    }

    #[test]
    fn keys_and_personal_details_are_spotted_but_ordinary_code_isnt() {
        let page =
            r#"const API_KEY = "a1b2c3d4e5f6a7b8c9d0"; const k='sk-proj-abcdefghijklmnopqrstuv';"#;
        assert_eq!(secrets_in(page), ["sk-proj-ab…", "a1b2c3d4e5…"]);
        let code = r#"{ token: response.token, password: "", secret: 'please-enter-a-value' }"#;
        assert!(secrets_in(code).is_empty(), "{:?}", secrets_in(code));

        let home = std::path::Path::new("/home/marisol");
        assert_eq!(
            personal_in("open /home/marisol/x, mail me@example.com", Some(home)),
            ["me@example.com", "/home/marisol"]
        );
        assert_eq!(personal_in("by Marisol", Some(home)), ["marisol"]);
        assert!(personal_in("a root node", Some(std::path::Path::new("/root"))).is_empty());
    }
}
