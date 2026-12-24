//! Prepares the app gallery. Run through `scripts/gallery.mjs`, which also
//! signs. Uses the app's own reader, writer and checks, so what is published
//! is what Conduit accepts.
//!
//! ```text
//! gallery review <source> <out> <slug>        what a reviewer needs to see
//! gallery build  <source> <out> <work> <day>  packages, and the unsigned list
//! gallery pack   <out> <work> <key.pub>       join list and signature
//! gallery verify <out> <key.pub>              check what is in <out>
//! ```
//!
//! `<source>/<slug>/` holds `index.html` and `app.json`; `<source>/blocked.json`
//! lists withdrawn versions. `<out>` is the folder the website serves. A
//! version that is already there is never written again.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

use conduit_desktop::{
    app_package::{self, Package, EXTENSION},
    db::repository::apps::{sha256_hex, AppMeta, KNOWN_CAPABILITIES},
    gallery::{self, Block, Entry, EntryText, Envelope, Index, ENVELOPE_NAME, FORMAT},
    open_requests::is_slug,
};
use provider_core::schema::{AppCategory, AppInput, AppPackageAbility, AppPackageSite};
use serde::Deserialize;

type Result<T> = std::result::Result<T, String>;

/// `app.json`. Sites and abilities aren't in it: they come from the page's own
/// meta tags, so the two can't disagree.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Source {
    name: String,
    description: String,
    icon: String,
    category: AppCategory,
    version: String,
    author: String,
    license: String,
    #[serde(default)]
    inputs: Vec<AppInput>,
    #[serde(default)]
    changes: Option<String>,
    #[serde(default)]
    locales: BTreeMap<String, EntryText>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BlockSource {
    slug: String,
    version: String,
    reason: String,
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match args[..] {
        ["review", source, out, slug] => review(Path::new(source), Path::new(out), slug),
        ["build", source, out, work, day] => {
            build(Path::new(source), Path::new(out), Path::new(work), day)
        }
        ["pack", out, work, key] => pack(Path::new(out), Path::new(work), Path::new(key)),
        ["verify", out, key] => verify(Path::new(out), Path::new(key)).map(|_| ()),
        _ => Err("usage: see the top of examples/gallery.rs".to_string()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("gallery: {e}");
            ExitCode::FAILURE
        }
    }
}

fn read_text(path: &Path) -> Result<String> {
    fs::read_to_string(path)
        .map(|t| t.replace("\r\n", "\n"))
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    serde_json::from_str(&read_text(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

fn load(source: &Path, slug: &str) -> Result<(Source, Package)> {
    if !is_slug(slug) {
        return Err(format!("{slug}: use lower-case letters, digits and dashes"));
    }
    let dir = source.join(slug);
    let html = read_text(&dir.join("index.html"))?;
    let app: Source = read_json(&dir.join("app.json"))?;
    let package = Package {
        meta: AppMeta {
            name: app.name.clone(),
            description: Some(app.description.clone()),
            icon: Some(app.icon.clone()),
            category: app.category,
        },
        version: app.version.clone(),
        author: Some(app.author.clone()),
        license: Some(app.license.clone()),
        sites: app_package::declared_hosts(&html)
            .into_iter()
            .map(|(origin, reason)| AppPackageSite { origin, reason })
            .collect(),
        abilities: app_package::declared_capabilities(&html)
            .into_iter()
            .map(|(name, reason)| AppPackageAbility { name, reason })
            .collect(),
        inputs: app.inputs.clone(),
        html,
        hash: String::new(),
        gallery: None,
    };
    Ok((app, package))
}

/// What stops an app from being published, whoever reviewed it.
fn problems(app: &Source, package: &Package) -> Vec<String> {
    let mut out = Vec::new();
    if app.license != "MIT" {
        out.push(format!(
            "license is {:?}, gallery apps are MIT",
            app.license
        ));
    }
    let undeclared = package.undeclared_sites();
    if !undeclared.is_empty() {
        out.push(format!(
            "code mentions undeclared sites: {}",
            undeclared.join(", ")
        ));
    }
    for found in app_package::secrets_in(&package.html) {
        out.push(format!("looks like a key: {found}"));
    }
    for found in app_package::personal_in(&package.html, None) {
        out.push(format!("looks personal: {found}"));
    }
    for site in &package.sites {
        if site.reason.is_none() {
            out.push(format!("{} has no reason", site.origin));
        }
    }
    if let Err(e) = app_package::write(package) {
        out.push(e);
    }
    out
}

fn package_path(out: &Path, slug: &str, version: &str) -> PathBuf {
    out.join(slug).join(format!("{version}.{EXTENSION}"))
}

/// The published list, without checking its signature: it is only read for its
/// serial and to compare. `pack` checks the new one.
fn published(out: &Path) -> Result<Option<Index>> {
    let path = out.join(ENVELOPE_NAME);
    if !path.exists() {
        return Ok(None);
    }
    let envelope: Envelope = read_json(&path)?;
    serde_json::from_str(&envelope.index)
        .map(Some)
        .map_err(|e| format!("{}: {e}", path.display()))
}

fn review(source: &Path, out: &Path, slug: &str) -> Result<()> {
    let (app, package) = load(source, slug)?;
    let longest = package.html.lines().map(str::len).max().unwrap_or(0);
    println!("{} {}  ({slug})", app.name, app.version);
    println!("  {} by {}, {}", app.description, app.author, app.license);
    println!(
        "  {} KB, {} lines, longest line {longest} characters{}",
        package.html.len() / 1024,
        package.html.lines().count(),
        if longest > 2000 { "  <- minified?" } else { "" }
    );
    println!("\nSites:");
    for s in &package.sites {
        println!("  {}  {}", s.origin, s.reason.as_deref().unwrap_or("-"));
    }
    println!(
        "Abilities (Conduit knows {}):",
        KNOWN_CAPABILITIES.join(", ")
    );
    for a in &package.abilities {
        println!("  {}  {}", a.name, a.reason.as_deref().unwrap_or("-"));
    }
    println!("Worth reading first:");
    for (at, line) in package.html.lines().enumerate() {
        let hit = [
            "eval(",
            "new Function",
            "atob(",
            "fromCharCode",
            "innerHTML",
            "document.write",
            "fetch(",
            "conduit.",
            "localStorage",
            "import(",
            "postMessage",
        ]
        .into_iter()
        .find(|w| line.contains(w));
        if let Some(word) = hit {
            let line: String = line.trim().chars().take(110).collect();
            println!("  {:>5}  {word:<14} {line}", at + 1);
        }
    }
    let before = published(out)?.and_then(|i| i.apps.into_iter().find(|a| a.slug == slug));
    if let Some(before) = before {
        let old = package_path(out, slug, &before.version);
        println!("\nPublished now: {}", before.version);
        if let Ok(bytes) = fs::read(&old) {
            let old = app_package::read(&bytes)?;
            let new_sites: Vec<_> = package
                .sites
                .iter()
                .filter(|s| !old.sites.iter().any(|o| o.origin == s.origin))
                .map(|s| s.origin.as_str())
                .collect();
            let new_abilities: Vec<_> = package
                .abilities
                .iter()
                .filter(|a| !old.abilities.iter().any(|o| o.name == a.name))
                .map(|a| a.name.as_str())
                .collect();
            println!("  new sites: {new_sites:?}, new abilities: {new_abilities:?}");
            show_diff(&old.html, &package.html)?;
        }
    }
    let problems = problems(&app, &package);
    println!();
    if problems.is_empty() {
        println!("No automatic objections. That is not a review: read the source and use the app.");
        return Ok(());
    }
    for p in &problems {
        println!("STOP  {p}");
    }
    Err(format!("{} problem(s)", problems.len()))
}

fn show_diff(old: &str, new: &str) -> Result<()> {
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    for (name, text) in [("published", old), ("new", new)] {
        fs::write(dir.path().join(name), text).map_err(|e| e.to_string())?;
    }
    // Exits with 1 when there is a difference.
    std::process::Command::new("git")
        .args(["--no-pager", "diff", "--no-index", "published", "new"])
        .current_dir(dir.path())
        .status()
        .map(|_| ())
        .map_err(|e| format!("git diff: {e}"))
}

/// The same app, whatever wrote the zip around it.
fn same(a: &Package, b: &Package) -> bool {
    let key = |p: &Package| {
        (
            p.html.clone(),
            p.meta.name.clone(),
            p.meta.description.clone(),
            p.meta.icon.clone(),
            p.meta.category.as_str(),
            p.author.clone(),
            p.license.clone(),
            serde_json::to_string(&(&p.sites, &p.abilities, &p.inputs)).unwrap_or_default(),
        )
    };
    key(a) == key(b)
}

fn build(source: &Path, out: &Path, work: &Path, day: &str) -> Result<()> {
    let mut slugs: Vec<String> = fs::read_dir(source)
        .map_err(|e| format!("{}: {e}", source.display()))?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("app.json").exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    slugs.sort();

    let mut apps = Vec::new();
    let mut to_write = Vec::new();
    for slug in &slugs {
        let (app, package) = load(source, slug)?;
        let problems = problems(&app, &package);
        if !problems.is_empty() {
            return Err(format!("{slug}: {}", problems.join("; ")));
        }
        let path = package_path(out, slug, &app.version);
        let bytes = if path.exists() {
            let bytes = fs::read(&path).map_err(|e| e.to_string())?;
            if !same(
                &app_package::read(&bytes)?,
                &app_package::read(&app_package::write(&package)?)?,
            ) {
                return Err(format!(
                    "{slug} {} is already published and differs: raise its version",
                    app.version
                ));
            }
            bytes
        } else {
            let bytes = app_package::write(&package)?;
            to_write.push((path, bytes.clone()));
            bytes
        };
        // As Conduit will read it: trimmed, capped, checked.
        let read = app_package::read(&bytes)?;
        apps.push(Entry {
            slug: slug.clone(),
            name: read.meta.name,
            description: read.meta.description,
            icon: read.meta.icon,
            category: read.meta.category,
            version: read.version,
            author: read.author,
            license: read.license,
            sites: read.sites,
            abilities: read.abilities,
            page_hash: sha256_hex(read.html.as_bytes()),
            hash: read.hash,
            size: bytes.len() as u64,
            changes: app.changes,
            locales: app.locales,
        });
    }

    let blocked_file = source.join("blocked.json");
    let blocked: Vec<BlockSource> = if blocked_file.exists() {
        read_json(&blocked_file)?
    } else {
        Vec::new()
    };
    let blocked = blocked
        .into_iter()
        .map(|b| {
            let path = package_path(out, &b.slug, &b.version);
            let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Block {
                page_hash: sha256_hex(app_package::read(&bytes)?.html.as_bytes()),
                slug: b.slug,
                version: b.version,
                reason: Some(b.reason),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if let Some(app) = apps
        .iter()
        .find(|a| blocked.iter().any(|b| b.page_hash == a.page_hash))
    {
        return Err(format!(
            "{} {} is blocked: raise its version",
            app.slug, app.version
        ));
    }

    let before = published(out)?.unwrap_or_default();
    if before.apps == apps && before.blocked == blocked && before.format == FORMAT {
        println!("Nothing changed since list {}.", before.serial);
        return Ok(());
    }
    // Once blocked, always blocked: people still have the app.
    if let Some(gone) = before
        .blocked
        .iter()
        .find(|b| !blocked.iter().any(|n| n.page_hash == b.page_hash))
    {
        return Err(format!(
            "{} {} was blocked and no longer is",
            gone.slug, gone.version
        ));
    }
    let index = Index {
        format: FORMAT,
        serial: before.serial + 1,
        updated: day.to_string(),
        apps,
        blocked,
    };
    for (path, bytes) in to_write {
        fs::create_dir_all(path.parent().unwrap_or(out)).map_err(|e| e.to_string())?;
        fs::write(&path, bytes).map_err(|e| format!("{}: {e}", path.display()))?;
        println!("wrote {}", path.display());
    }
    fs::create_dir_all(work).map_err(|e| e.to_string())?;
    let _ = fs::remove_file(work.join("index.json.sig"));
    let text = serde_json::to_string_pretty(&index).map_err(|e| e.to_string())?;
    fs::write(work.join("index.json"), text).map_err(|e| e.to_string())?;
    println!(
        "List {} with {} app(s) and {} block(s) is ready to sign.",
        index.serial,
        index.apps.len(),
        index.blocked.len()
    );
    Ok(())
}

fn pack(out: &Path, work: &Path, key: &Path) -> Result<()> {
    let envelope = Envelope {
        // Exactly the bytes that were signed.
        index: fs::read_to_string(work.join("index.json")).map_err(|e| e.to_string())?,
        signature: read_text(&work.join("index.json.sig"))?.trim().to_string(),
    };
    let bytes = serde_json::to_vec_pretty(&envelope).map_err(|e| e.to_string())?;
    let key = gallery::parse_key(&read_text(key)?)?;
    let index = gallery::verify(&bytes, &key)?;
    if let Some(before) = published(out)? {
        if index.serial <= before.serial {
            return Err(format!(
                "list {} is not newer than {}",
                index.serial, before.serial
            ));
        }
    }
    check_packages(out, &index)?;
    fs::create_dir_all(out).map_err(|e| e.to_string())?;
    fs::write(out.join(ENVELOPE_NAME), bytes).map_err(|e| e.to_string())?;
    println!("Signed list {} is in {}.", index.serial, out.display());
    Ok(())
}

fn check_packages(out: &Path, index: &Index) -> Result<()> {
    for app in &index.apps {
        let path = package_path(out, &app.slug, &app.version);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        gallery::open_package(app, &bytes, "en")
            .map_err(|e| format!("{} {}: {e}", app.slug, app.version))?;
    }
    Ok(())
}

fn verify(out: &Path, key: &Path) -> Result<Index> {
    let bytes = fs::read(out.join(ENVELOPE_NAME)).map_err(|e| e.to_string())?;
    let index = gallery::verify(&bytes, &gallery::parse_key(&read_text(key)?)?)?;
    check_packages(out, &index)?;
    println!(
        "List {} from {}: {} app(s), {} block(s), signature and packages are good.",
        index.serial,
        index.updated,
        index.apps.len(),
        index.blocked.len()
    );
    Ok(index)
}
