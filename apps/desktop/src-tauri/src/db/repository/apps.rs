//! Saved mini-apps: a snapshot of an HTML artifact that outlives its chat.
//!
//! Saving copies the artifact's page into `apps.payload`; `source_artifact_id`
//! only remembers where it came from, so deleting the chat leaves the app. The
//! manifest and payload are encrypted like artifact content.

use std::path::Path;

use provider_core::app_inputs;
use provider_core::schema::{
    AppCapabilities, AppCategory, AppChangeTarget, AppCreatedWith, AppDetail, AppGallerySource,
    AppInput, AppLlm, AppManifest, AppNetwork, AppOrigin, AppProvenance, AppStorage, AppSummary,
    OsCapability,
};
use sha2::{Digest, Sha256};
use sqlx::SqlitePool;
use uuid::Uuid;

use crate::{
    app_package::Package,
    db::{
        repository::{
            app_inputs as app_inputs_repo,
            artifact_network::{self as grants, Principal},
            artifacts, conversations, page_llm, page_policy, page_storage,
        },
        DbError,
    },
    encryption::Encryption,
    starter_apps::StarterApp,
    time::now_iso8601,
};

/// The fixed quota a `storage` capability declaration gets, per ADR-012.
pub const STORAGE_QUOTA_BYTES: u64 = 5 * 1024 * 1024;

/// The capability names a page may declare today.
pub const KNOWN_CAPABILITIES: &[&str] = &["storage", "llm", "notify", "shortcut", "float", "tray"];

/// A set of [`OsCapability`], small enough to copy.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OsSet(u8);

impl OsSet {
    fn bit(cap: OsCapability) -> u8 {
        1 << (OsCapability::ALL
            .iter()
            .position(|c| *c == cap)
            .unwrap_or(0) as u8)
    }

    pub fn from_names<'a>(names: impl IntoIterator<Item = &'a str>) -> Self {
        Self::from_caps(names.into_iter().filter_map(OsCapability::parse))
    }

    pub fn from_caps(caps: impl IntoIterator<Item = OsCapability>) -> Self {
        Self(caps.into_iter().fold(0, |set, cap| set | Self::bit(cap)))
    }

    pub fn contains(self, cap: OsCapability) -> bool {
        self.0 & Self::bit(cap) != 0
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn to_vec(self) -> Vec<OsCapability> {
        OsCapability::ALL
            .into_iter()
            .filter(|c| self.contains(*c))
            .collect()
    }
}

/// Which optional capabilities a page's declaration turned on, resolved once
/// by [`validate_capabilities`] so every caller reads the same flags
/// instead of re-scanning the raw string list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeclaredCapabilities {
    pub storage: bool,
    pub llm: bool,
    /// Operating-system abilities (`notify`, `shortcut`, `float`, `tray`).
    pub os: OsSet,
}

/// Check every declared capability is known, rejecting the first that isn't.
pub fn validate_capabilities(capabilities: &[String]) -> Result<DeclaredCapabilities, String> {
    for cap in capabilities {
        if !KNOWN_CAPABILITIES.contains(&cap.as_str()) {
            return Err(format!("invalid: unknown capability {cap:?}"));
        }
    }
    Ok(DeclaredCapabilities {
        storage: capabilities.iter().any(|c| c == "storage"),
        llm: capabilities.iter().any(|c| c == "llm"),
        os: OsSet::from_names(capabilities.iter().map(String::as_str)),
    })
}

/// What the app's own window needs to decide an OS request: the current
/// page's content hash (grants are bound to it) and the abilities its
/// manifest declares. `None` when the app doesn't exist.
pub async fn os_context(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<Option<(String, OsSet)>, DbError> {
    let row: Option<(String,)> = sqlx::query_as("SELECT content_hash FROM apps WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let Some((hash,)) = row else {
        return Ok(None);
    };
    let manifest = stored_manifest(pool, enc, id).await?;
    let os = OsSet::from_caps(manifest.capabilities.os.unwrap_or_default());
    Ok(Some((hash, os)))
}

pub const MAX_NAME_CHARS: usize = 80;
pub const MAX_DESCRIPTION_CHARS: usize = 280;
pub const MAX_ICON_BYTES: usize = 16;
pub const MAX_PAYLOAD_BYTES: usize = 5 * 1024 * 1024;

/// What the user filled in on the Save as app form.
#[derive(Debug, Clone)]
pub struct AppMeta {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub category: AppCategory,
}

impl AppMeta {
    /// Trim and check the fields; an empty description or icon becomes `None`.
    pub fn validated(self) -> Result<Self, String> {
        let name = self.name.trim().to_string();
        if name.is_empty() {
            return Err("An app needs a name.".to_string());
        }
        if name.chars().count() > MAX_NAME_CHARS {
            return Err(format!("Keep the name under {MAX_NAME_CHARS} characters."));
        }
        let description = self
            .description
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty());
        if description
            .as_ref()
            .is_some_and(|d| d.chars().count() > MAX_DESCRIPTION_CHARS)
        {
            return Err(format!(
                "Keep the description under {MAX_DESCRIPTION_CHARS} characters."
            ));
        }
        let icon = self
            .icon
            .map(|i| i.trim().to_string())
            .filter(|i| !i.is_empty());
        if icon.as_ref().is_some_and(|i| i.len() > MAX_ICON_BYTES) {
            return Err("Use a single emoji for the icon.".to_string());
        }
        Ok(Self {
            name,
            description,
            icon,
            category: self.category,
        })
    }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn invalid(msg: impl Into<String>) -> DbError {
    DbError::Query(msg.into())
}

/// The page of an HTML artifact, or why it can't be an app.
async fn artifact_html(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    enc: &Encryption,
    artifact_id: &str,
) -> Result<String, DbError> {
    let artifact = artifacts::get(pool, enc, artifact_id)
        .await?
        .ok_or_else(|| invalid("That document no longer exists."))?;
    if artifact.kind != "html" {
        return Err(invalid("Only HTML pages can be saved as apps."));
    }
    let bytes = artifacts::read_content_bytes(pool, artifacts_dir, enc, artifact_id).await?;
    if bytes.len() > MAX_PAYLOAD_BYTES {
        return Err(invalid(
            "This page is too large to save as an app (5 MB at most).",
        ));
    }
    String::from_utf8(bytes).map_err(|_| invalid("This page isn't valid text."))
}

/// Bump the minor part of a `major.minor.patch` version; anything unparsable
/// restarts at 1.1.0.
fn bump_minor(version: &str) -> String {
    let parts: Vec<u64> = version.split('.').filter_map(|p| p.parse().ok()).collect();
    match parts.as_slice() {
        [major, minor, _] => format!("{major}.{}.0", minor + 1),
        _ => "1.1.0".to_string(),
    }
}

fn sorted_hosts(hosts: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut hosts: Vec<String> = hosts.into_iter().collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

fn manifest(
    id: &str,
    meta: &AppMeta,
    version: &str,
    hosts: Vec<String>,
    capabilities: DeclaredCapabilities,
    inputs: Vec<AppInput>,
) -> AppManifest {
    manifest_from(id, meta, version, hosts, capabilities, inputs, true)
}

fn manifest_from(
    id: &str,
    meta: &AppMeta,
    version: &str,
    hosts: Vec<String>,
    capabilities: DeclaredCapabilities,
    inputs: Vec<AppInput>,
    from_artifact: bool,
) -> AppManifest {
    AppManifest {
        manifest_version: 1,
        id: id.to_string(),
        name: meta.name.clone(),
        description: meta.description.clone(),
        icon: meta.icon.clone(),
        category: meta.category,
        version: version.to_string(),
        capabilities: AppCapabilities {
            network: (!hosts.is_empty()).then_some(AppNetwork { hosts }),
            storage: capabilities.storage.then_some(AppStorage {
                quota_bytes: STORAGE_QUOTA_BYTES,
            }),
            llm: capabilities.llm.then_some(AppLlm {}),
            os: (!capabilities.os.is_empty()).then(|| capabilities.os.to_vec()),
        },
        created_with: AppCreatedWith {
            conduit: env!("CARGO_PKG_VERSION").to_string(),
            from_artifact,
        },
        inputs,
    }
}

/// Parse a starter's `inputs_json` into its declared inputs. Starters are
/// bundled compile-time constants, not user input, so a parse failure here is
/// a programming bug caught by `starter_apps`'s own guard tests, not
/// something a running app needs to recover from.
fn starter_inputs(starter: &StarterApp) -> Vec<AppInput> {
    serde_json::from_str(starter.inputs_json)
        .unwrap_or_else(|e| panic!("{}: invalid inputs_json: {e}", starter.id))
}

fn encode_manifest(enc: &Encryption, manifest: &AppManifest) -> Result<String, DbError> {
    let json = serde_json::to_string(manifest)
        .map_err(|e| DbError::Query(format!("encode app manifest: {e}")))?;
    enc.encrypt(&json)
}

fn decode_manifest(enc: &Encryption, stored: &str) -> Result<AppManifest, DbError> {
    serde_json::from_str(&enc.decrypt(stored)?)
        .map_err(|e| DbError::Query(format!("decode app manifest: {e}")))
}

fn encode_provenance(enc: &Encryption, provenance: &AppProvenance) -> Result<String, DbError> {
    let json = serde_json::to_string(provenance)
        .map_err(|e| DbError::Query(format!("encode app provenance: {e}")))?;
    enc.encrypt(&json)
}

fn decode_provenance(enc: &Encryption, stored: &str) -> Result<AppProvenance, DbError> {
    serde_json::from_str(&enc.decrypt(stored)?)
        .map_err(|e| DbError::Query(format!("decode app provenance: {e}")))
}

/// Save an HTML artifact as a new app.
///
/// `declared_hosts` are the origins the page declares (read by the renderer
/// from its `conduit-network` meta tags, already normalised by the caller).
/// `keep_hosts` are the artifact's remembered grants the user chose to carry
/// over; each must really be one of them, so a caller can't mint a grant here.
/// `capabilities` is which optional capabilities the page declared (validated
/// by the caller, `validate_capabilities`); when `storage` is among them, the
/// artifact's `page_storage` rows are copied to the new app so a tracker
/// keeps its entries. `llm` (ADR-014) carries no data to copy — saving a page
/// as an app never carries its model-access grant over; the app asks for
/// itself the first time it calls. `declared_inputs` is the page's
/// launch-input declaration (ADR-013), already validated by the caller
/// (`provider_core::app_inputs::validate_declaration`); a brand-new app has no
/// stored input values yet, so there is nothing to carry over here.
// Each argument is one thing the Save as app form or the page declared;
// bundling them would only hide which is which at the call site.
#[allow(clippy::too_many_arguments)]
pub async fn save_from_artifact(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    enc: &Encryption,
    artifact_id: &str,
    meta: AppMeta,
    declared_hosts: Vec<String>,
    capabilities: DeclaredCapabilities,
    declared_inputs: Vec<AppInput>,
    keep_hosts: &[String],
) -> Result<AppSummary, DbError> {
    let html = artifact_html(pool, artifacts_dir, enc, artifact_id).await?;
    // A page that holds an imported app's code saves as an imported app, or
    // saving it again would lift the limits on it.
    let imported = page_policy::is_imported_page(pool, artifact_id).await?;
    let artifact_grants: Vec<String> = grants::list(pool, Some(&Principal::artifact(artifact_id)))
        .await?
        .into_iter()
        .map(|g| g.host)
        .collect();
    if let Some(stray) = keep_hosts.iter().find(|h| !artifact_grants.contains(h)) {
        return Err(invalid(format!(
            "This page was never allowed to contact {stray}."
        )));
    }

    if imported {
        if let Some(stray) = keep_hosts.iter().find(|h| !declared_hosts.contains(h)) {
            return Err(invalid(format!("This page doesn't say it uses {stray}.")));
        }
    }

    let id = Uuid::new_v4().to_string();
    let version = "1.0.0";
    let hosts = sorted_hosts(declared_hosts.into_iter().chain(keep_hosts.iter().cloned()));
    let manifest = manifest(&id, &meta, version, hosts, capabilities, declared_inputs);
    let now = now_iso8601();
    sqlx::query(
        "INSERT INTO apps (id, name, description, icon, category, version, source_artifact_id, \
                           origin, manifest_json, payload, content_hash, created_at, updated_at) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&meta.name)
    .bind(&meta.description)
    .bind(&meta.icon)
    .bind(meta.category.as_str())
    .bind(version)
    .bind(artifact_id)
    .bind(
        if imported {
            AppOrigin::Imported
        } else {
            AppOrigin::Saved
        }
        .as_str(),
    )
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(&html)?)
    .bind(sha256_hex(html.as_bytes()))
    .bind(&now)
    .bind(&now)
    .execute(pool)
    .await?;

    let app = Principal::app(&id);
    for host in keep_hosts {
        grants::grant(pool, &app, host).await?;
    }
    if capabilities.storage {
        page_storage::copy(pool, &Principal::artifact(artifact_id), &app)
            .await
            .map_err(DbError::from)?;
    }
    get_summary(pool, enc, &id)
        .await?
        .ok_or_else(|| invalid("The app wasn't saved."))
}

/// Columns every read selects, plus whether the source artifact changed since
/// and this app's stored input values (for `inputs_missing`; a LEFT JOIN rather
/// than a second query per row).
const SELECT: &str = "SELECT p.id, p.name, p.description, p.icon, p.category, p.version, \
        p.origin, p.manifest_json, p.source_artifact_id, \
        COALESCE(a.content_hash <> p.content_hash, 0) AS source_changed, \
        p.last_opened_at, p.created_at, p.updated_at, p.starter_id, \
        i.values_json AS input_values_json, p.prev_version AS previous_version, \
        p.provenance_json \
     FROM apps p LEFT JOIN artifacts a ON a.id = p.source_artifact_id \
     LEFT JOIN app_inputs i ON i.app_id = p.id";

#[derive(sqlx::FromRow)]
struct AppRow {
    id: String,
    name: String,
    description: Option<String>,
    icon: Option<String>,
    category: String,
    version: String,
    origin: String,
    manifest_json: String,
    source_artifact_id: Option<String>,
    source_changed: bool,
    last_opened_at: Option<String>,
    created_at: String,
    updated_at: String,
    starter_id: Option<String>,
    input_values_json: Option<String>,
    previous_version: Option<String>,
    provenance_json: Option<String>,
}

fn summary_from_row(enc: &Encryption, row: AppRow) -> Result<AppSummary, DbError> {
    let AppRow {
        id,
        name,
        description,
        icon,
        category,
        version,
        origin,
        manifest_json,
        source_artifact_id,
        source_changed,
        last_opened_at,
        created_at,
        updated_at,
        starter_id,
        input_values_json,
        previous_version,
        provenance_json,
    } = row;
    let provenance = provenance_json
        .map(|stored| decode_provenance(enc, &stored))
        .transpose()?;
    let manifest = decode_manifest(enc, &manifest_json)?;
    let stored_input_values: serde_json::Map<String, serde_json::Value> = match input_values_json {
        Some(stored) => match serde_json::from_str(&enc.decrypt(&stored)?) {
            Ok(serde_json::Value::Object(map)) => map,
            _ => serde_json::Map::new(),
        },
        None => serde_json::Map::new(),
    };
    let inputs_missing = manifest
        .inputs
        .iter()
        .any(|input| app_inputs::is_missing(input, stored_input_values.get(&input.id)));
    Ok(AppSummary {
        id,
        name,
        description,
        icon,
        category: AppCategory::parse(&category).unwrap_or(AppCategory::Other),
        version,
        origin: AppOrigin::parse(&origin).unwrap_or(AppOrigin::Saved),
        hosts: manifest
            .capabilities
            .network
            .map(|n| n.hosts)
            .unwrap_or_default(),
        storage: manifest.capabilities.storage.is_some(),
        llm: manifest.capabilities.llm.is_some(),
        source_changed,
        source_artifact_id,
        previous_version,
        starter_id,
        provenance,
        last_opened_at,
        created_at,
        updated_at,
        inputs: manifest.inputs,
        inputs_missing,
    })
}

/// Every app, most recently opened first (never-opened apps by when they
/// were saved).
pub async fn list(pool: &SqlitePool, enc: &Encryption) -> Result<Vec<AppSummary>, DbError> {
    let rows: Vec<AppRow> = sqlx::query_as(&format!(
        "{SELECT} ORDER BY COALESCE(p.last_opened_at, p.created_at) DESC, p.created_at DESC"
    ))
    .fetch_all(pool)
    .await?;
    rows.into_iter()
        .map(|row| summary_from_row(enc, row))
        .collect()
}

pub async fn get_summary(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<Option<AppSummary>, DbError> {
    let row: Option<AppRow> = sqlx::query_as(&format!("{SELECT} WHERE p.id = ?"))
        .bind(id)
        .fetch_optional(pool)
        .await?;
    row.map(|row| summary_from_row(enc, row)).transpose()
}

/// A starter app's copy follows the page this build ships: starters are
/// never edited by the user and are granted nothing when added, so when the
/// bundled page changes the copy is replaced and its minor version bumped.
/// A newly declared site still asks on first use.
///
/// Once the user changes their copy (Change app links it to a page in a chat,
/// see [`change_target`]) it is theirs: the bundled page no longer replaces it.
async fn refresh_starter(pool: &SqlitePool, enc: &Encryption, id: &str) -> Result<(), DbError> {
    let row: Option<(Option<String>, String, Option<String>)> = sqlx::query_as(
        "SELECT starter_id, content_hash, source_artifact_id FROM apps WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let Some((Some(starter_id), hash, None)) = row else {
        return Ok(());
    };
    let Some(starter) = crate::starter_apps::find(&starter_id) else {
        return Ok(());
    };
    let bundled = sha256_hex(starter.html.as_bytes());
    if bundled == hash {
        return Ok(());
    }
    let old = stored_manifest(pool, enc, id).await?;
    let meta = AppMeta {
        name: old.name.clone(),
        description: old.description.clone(),
        icon: old.icon.clone(),
        category: old.category,
    };
    let version = bump_minor(&old.version);
    let hosts = sorted_hosts(starter.hosts.iter().map(|h| h.to_string()));
    let capabilities = DeclaredCapabilities {
        storage: starter.capabilities.contains(&"storage"),
        llm: starter.capabilities.contains(&"llm"),
        os: OsSet::from_names(starter.capabilities.iter().copied()),
    };
    let inputs = starter_inputs(starter);
    let manifest = manifest_from(
        id,
        &meta,
        &version,
        hosts,
        capabilities,
        inputs.clone(),
        false,
    );
    sqlx::query(
        "UPDATE apps SET version = ?, manifest_json = ?, payload = ?, content_hash = ?,                          updated_at = ? WHERE id = ?",
    )
    .bind(&version)
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(starter.html)?)
    .bind(bundled)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    app_inputs_repo::prune_to_declaration(pool, enc, id, &inputs)
        .await
        .map_err(DbError::from)?;
    Ok(())
}

/// An app with its page, stamping when it was opened. A starter app is
/// first brought up to the page this build ships.
pub async fn open(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<Option<AppDetail>, DbError> {
    refresh_starter(pool, enc, id).await?;
    sqlx::query("UPDATE apps SET last_opened_at = ? WHERE id = ?")
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    let Some(summary) = get_summary(pool, enc, id).await? else {
        return Ok(None);
    };
    let (payload,): (String,) = sqlx::query_as("SELECT payload FROM apps WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    Ok(Some(AppDetail {
        summary,
        html: enc.decrypt(&payload)?,
    }))
}

/// The app's current manifest — including its declared inputs, so
/// `get_app_inputs`/`set_app_inputs` know what they're resolving against.
pub async fn stored_manifest(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<AppManifest, DbError> {
    let row: Option<(String,)> = sqlx::query_as("SELECT manifest_json FROM apps WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let (stored,) = row.ok_or_else(|| invalid("That app no longer exists."))?;
    decode_manifest(enc, &stored)
}

/// Rename or re-describe an app. The page is untouched.
pub async fn update_meta(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
    meta: AppMeta,
) -> Result<AppSummary, DbError> {
    let old = stored_manifest(pool, enc, id).await?;
    let hosts = old
        .capabilities
        .network
        .map(|n| n.hosts)
        .unwrap_or_default();
    let capabilities = DeclaredCapabilities {
        storage: old.capabilities.storage.is_some(),
        llm: old.capabilities.llm.is_some(),
        os: OsSet::from_caps(old.capabilities.os.clone().unwrap_or_default()),
    };
    let manifest = manifest(id, &meta, &old.version, hosts, capabilities, old.inputs);
    sqlx::query(
        "UPDATE apps SET name = ?, description = ?, icon = ?, category = ?, manifest_json = ?, \
                         updated_at = ? WHERE id = ?",
    )
    .bind(&meta.name)
    .bind(&meta.description)
    .bind(&meta.icon)
    .bind(meta.category.as_str())
    .bind(encode_manifest(enc, &manifest)?)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))
}

/// Take a fresh snapshot of the app's source artifact and bump its minor
/// version. Declared hosts are re-read from the new page; the app's own grants
/// stay (the user gave them to this app), and a newly declared host still asks
/// on first use. The app's `page_storage` rows are untouched either way — only
/// the manifest's `storage` and `llm` capabilities are recomputed from
/// `capabilities`, the new page's own declaration (an `llm` grant, like a
/// `net` one, stays with the app rather than being recomputed here — only the
/// declaration itself changes). `declared_inputs` (already validated by the
/// caller) replaces the manifest's inputs; stored values for inputs no longer
/// declared, or that no longer fit, are dropped (ADR-013), the rest kept.
///
/// The version it replaces is kept in the `prev_*` columns for [`revert`].
pub async fn update_from_artifact(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    enc: &Encryption,
    id: &str,
    declared_hosts: Vec<String>,
    capabilities: DeclaredCapabilities,
    declared_inputs: Vec<AppInput>,
) -> Result<AppSummary, DbError> {
    let summary = get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))?;
    let source = summary
        .source_artifact_id
        .clone()
        .ok_or_else(|| invalid("This app wasn't saved from a page in a chat."))?;
    let html = artifact_html(pool, artifacts_dir, enc, &source).await?;
    let old = stored_manifest(pool, enc, id).await?;
    // The user's own app keeps every site they allowed it. An imported one gets
    // only what this version declares.
    let granted = if summary.origin == AppOrigin::Imported {
        Vec::new()
    } else {
        grants::list(pool, Some(&Principal::app(id))).await?
    };
    let hosts = sorted_hosts(
        declared_hosts
            .into_iter()
            .chain(granted.into_iter().map(|g| g.host)),
    );
    let meta = AppMeta {
        name: old.name.clone(),
        description: old.description.clone(),
        icon: old.icon.clone(),
        category: old.category,
    };
    let version = bump_minor(&old.version);
    // The changed page is still made from the same gallery version.
    let provenance = summary
        .provenance
        .map(|mut p| {
            p.previous_gallery = p.gallery.clone();
            encode_provenance(enc, &p)
        })
        .transpose()?;
    let manifest = manifest(
        id,
        &meta,
        &version,
        hosts,
        capabilities,
        declared_inputs.clone(),
    );
    // The right-hand side reads the row as it was, so the prev_* columns get
    // the version being replaced.
    sqlx::query(
        "UPDATE apps SET prev_version = version, prev_manifest_json = manifest_json, \
                         prev_payload = payload, prev_content_hash = content_hash, \
                         version = ?, manifest_json = ?, payload = ?, content_hash = ?, \
                         provenance_json = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&version)
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(&html)?)
    .bind(sha256_hex(html.as_bytes()))
    .bind(provenance)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    app_inputs_repo::prune_to_declaration(pool, enc, id, &declared_inputs)
        .await
        .map_err(DbError::from)?;
    drop_outgrown_grants(pool, enc, id).await?;
    get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))
}

/// After an imported app changed version, forget what its earlier one was
/// allowed: sites this version doesn't declare (or a later version could bring
/// one back without asking), and model access, which asks again. Nothing for
/// an app the user made.
async fn drop_outgrown_grants(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
) -> Result<(), DbError> {
    let app = Principal::app(id);
    let policy = page_policy::for_page(pool, enc, &app).await?;
    if !policy.imported {
        return Ok(());
    }
    for grant in grants::list(pool, Some(&app)).await? {
        if !policy.permits(&grant.host) {
            grants::revoke(pool, &app, &grant.host).await?;
        }
    }
    let key = app.key();
    for host in crate::artifact_network::session_hosts(&key) {
        if !policy.permits(&host) {
            crate::artifact_network::revoke_session_grant(&key, &host);
        }
    }
    page_llm::revoke(pool, &app).await?;
    crate::page_llm::revoke_session(&key);
    Ok(())
}

/// Go back to the version the last update from the chat's page replaced. The
/// two are swapped, so reverting again undoes the revert. The name,
/// description, icon and category stay as they are now: they are the user's,
/// not the page's. Input values the update dropped are gone; the rest are
/// pruned to what the restored page declares. Grants and storage are the
/// app's and stay.
pub async fn revert(pool: &SqlitePool, enc: &Encryption, id: &str) -> Result<AppSummary, DbError> {
    type PrevRow = (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    );
    let row: Option<PrevRow> = sqlx::query_as(
        "SELECT prev_version, prev_manifest_json, prev_payload, prev_content_hash \
         FROM apps WHERE id = ?",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?;
    let row = row.ok_or_else(|| invalid("That app no longer exists."))?;
    let (Some(prev_version), Some(prev_manifest_json), Some(prev_payload), Some(prev_hash)) = row
    else {
        return Err(invalid(
            "There's no earlier version of this app to go back to.",
        ));
    };
    let current = stored_manifest(pool, enc, id).await?;
    let mut previous = decode_manifest(enc, &prev_manifest_json)?;
    previous.name = current.name;
    previous.description = current.description;
    previous.icon = current.icon;
    previous.category = current.category;
    let provenance = get_summary(pool, enc, id)
        .await?
        .and_then(|s| s.provenance)
        .map(|mut p| {
            std::mem::swap(&mut p.gallery, &mut p.previous_gallery);
            encode_provenance(enc, &p)
        })
        .transpose()?;
    sqlx::query(
        "UPDATE apps SET prev_version = version, prev_manifest_json = manifest_json, \
                         prev_payload = payload, prev_content_hash = content_hash, \
                         version = ?, manifest_json = ?, payload = ?, content_hash = ?, \
                         provenance_json = ?, updated_at = ? WHERE id = ?",
    )
    .bind(&prev_version)
    .bind(encode_manifest(enc, &previous)?)
    .bind(&prev_payload)
    .bind(&prev_hash)
    .bind(provenance)
    .bind(now_iso8601())
    .bind(id)
    .execute(pool)
    .await?;
    app_inputs_repo::prune_to_declaration(pool, enc, id, &previous.inputs)
        .await
        .map_err(DbError::from)?;
    drop_outgrown_grants(pool, enc, id).await?;
    get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))
}

/// Where the user changes this app: the chat holding the page it was saved
/// from. When that page is gone (its chat was deleted, or the app is a
/// starter and never had one), a new chat is started holding the app's
/// current page, and the app is linked to it, so "Update from the chat's page"
/// works from then on. The new page gets the app's stored data (when it
/// declares storage) and the sites the user allowed the app, so its preview
/// in the chat behaves like the app without asking again.
pub async fn change_target(
    pool: &SqlitePool,
    artifacts_dir: &Path,
    enc: &Encryption,
    id: &str,
) -> Result<AppChangeTarget, DbError> {
    let summary = get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))?;
    if let Some(source) = &summary.source_artifact_id {
        if let Some(artifact) = artifacts::get(pool, enc, source).await? {
            if artifact.kind == "html" {
                return Ok(AppChangeTarget {
                    conversation_id: artifact.conversation_id,
                    artifact_id: artifact.id,
                    created: false,
                });
            }
        }
    }
    let (payload,): (String,) = sqlx::query_as("SELECT payload FROM apps WHERE id = ?")
        .bind(id)
        .fetch_one(pool)
        .await?;
    let html = enc.decrypt(&payload)?;
    let conversation = conversations::create(pool, Some(&summary.name)).await?;
    let artifact =
        artifacts::create(pool, &conversation.id, "html", Some(&summary.name), None).await?;
    artifacts::set_content(
        pool,
        artifacts_dir,
        enc,
        &artifact.id,
        Some("text/html"),
        &artifacts::ArtifactContent::Text { text: html },
    )
    .await?;
    let app = Principal::app(id);
    let page = Principal::artifact(&artifact.id);
    if summary.storage {
        page_storage::copy(pool, &app, &page)
            .await
            .map_err(DbError::from)?;
    }
    // An imported app's page in the chat asks for itself, and stays marked as a
    // stranger's code even if the app is deleted.
    if summary.origin == AppOrigin::Imported {
        artifacts::mark_imported(pool, &artifact.id).await?;
    } else {
        for grant in grants::list(pool, Some(&app)).await? {
            grants::grant(pool, &page, &grant.host).await?;
        }
    }
    sqlx::query("UPDATE apps SET source_artifact_id = ?, updated_at = ? WHERE id = ?")
        .bind(&artifact.id)
        .bind(now_iso8601())
        .bind(id)
        .execute(pool)
        .await?;
    Ok(AppChangeTarget {
        conversation_id: conversation.id,
        artifact_id: artifact.id,
        created: true,
    })
}

/// The user's copy of a starter app, if they added it.
pub async fn installed_starters(
    pool: &SqlitePool,
) -> Result<std::collections::HashMap<String, String>, DbError> {
    let rows: Vec<(String, String)> =
        sqlx::query_as("SELECT starter_id, id FROM apps WHERE starter_id IS NOT NULL")
            .fetch_all(pool)
            .await?;
    Ok(rows.into_iter().collect())
}

/// Add a starter app to the user's apps, or return the copy they already
/// have. Nothing is granted: its sites still ask on first use.
pub async fn install_starter(
    pool: &SqlitePool,
    enc: &Encryption,
    starter: &StarterApp,
    meta: AppMeta,
) -> Result<AppSummary, DbError> {
    if let Some(existing) = installed_starters(pool).await?.get(starter.id) {
        return get_summary(pool, enc, existing)
            .await?
            .ok_or_else(|| invalid("That app no longer exists."));
    }
    let id = Uuid::new_v4().to_string();
    let version = "1.0.0";
    let hosts = sorted_hosts(starter.hosts.iter().map(|h| h.to_string()));
    let capabilities = DeclaredCapabilities {
        storage: starter.capabilities.contains(&"storage"),
        llm: starter.capabilities.contains(&"llm"),
        os: OsSet::from_names(starter.capabilities.iter().copied()),
    };
    let manifest = manifest_from(
        &id,
        &meta,
        version,
        hosts,
        capabilities,
        starter_inputs(starter),
        false,
    );
    let now = now_iso8601();
    sqlx::query(
        "INSERT INTO apps (id, name, description, icon, category, version, source_artifact_id, \
                           origin, manifest_json, payload, content_hash, created_at, updated_at, \
                           starter_id) \
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&meta.name)
    .bind(&meta.description)
    .bind(&meta.icon)
    .bind(meta.category.as_str())
    .bind(version)
    .bind(AppOrigin::Starter.as_str())
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(starter.html)?)
    .bind(sha256_hex(starter.html.as_bytes()))
    .bind(&now)
    .bind(&now)
    .bind(starter.id)
    .execute(pool)
    .await?;
    get_summary(pool, enc, &id)
        .await?
        .ok_or_else(|| invalid("The app wasn't added."))
}

/// Add an app from a `.conduitapp` file. It always gets a new id, so a file
/// can't replace an app, and nothing is granted: its sites and abilities ask
/// on first use, held to the manifest (`page_policy`).
pub async fn install_package(
    pool: &SqlitePool,
    enc: &Encryption,
    package: &Package,
) -> Result<AppSummary, DbError> {
    let id = Uuid::new_v4().to_string();
    let now = now_iso8601();
    let manifest = manifest_from(
        &id,
        &package.meta,
        &package.version,
        sorted_hosts(package.sites.iter().map(|s| s.origin.clone())),
        package.capabilities(),
        package.inputs.clone(),
        false,
    );
    let provenance = AppProvenance {
        author: package.author.clone(),
        license: package.license.clone(),
        package_hash: package.hash.clone(),
        installed_at: now.clone(),
        gallery: package.gallery.clone(),
        previous_gallery: None,
    };
    sqlx::query(
        "INSERT INTO apps (id, name, description, icon, category, version, source_artifact_id, \
                           origin, manifest_json, payload, content_hash, created_at, updated_at, \
                           provenance_json) \
         VALUES (?, ?, ?, ?, ?, ?, NULL, ?, ?, ?, ?, ?, ?, ?)",
    )
    .bind(&id)
    .bind(&package.meta.name)
    .bind(&package.meta.description)
    .bind(&package.meta.icon)
    .bind(package.meta.category.as_str())
    .bind(&package.version)
    .bind(AppOrigin::Imported.as_str())
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(&package.html)?)
    .bind(sha256_hex(package.html.as_bytes()))
    .bind(&now)
    .bind(&now)
    .bind(encode_provenance(enc, &provenance)?)
    .execute(pool)
    .await?;
    get_summary(pool, enc, &id)
        .await?
        .ok_or_else(|| invalid("The app wasn't added."))
}

/// An app added from the gallery.
#[derive(Debug, Clone)]
pub struct GalleryCopy {
    pub id: String,
    pub source: AppGallerySource,
    /// Its page is no longer the gallery's: the user changed it.
    pub changed: bool,
}

/// The user's copies of gallery apps.
pub async fn gallery_copies(
    pool: &SqlitePool,
    enc: &Encryption,
) -> Result<Vec<GalleryCopy>, DbError> {
    let rows: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT id, content_hash, provenance_json FROM apps \
         WHERE provenance_json IS NOT NULL ORDER BY created_at",
    )
    .fetch_all(pool)
    .await?;
    let mut out = Vec::new();
    for (id, hash, stored) in rows {
        if let Some(source) = decode_provenance(enc, &stored)?.gallery {
            out.push(GalleryCopy {
                id,
                changed: hash != source.page_hash,
                source,
            });
        }
    }
    Ok(out)
}

/// Bring a gallery app to the version in `package`. The version it had is
/// kept for Revert. A site it was allowed stays allowed only if the new version
/// declares it too, and model access asks again (`drop_outgrown_grants`). The
/// name, description, icon and category stay as the user has them.
///
/// Refused for a copy the user changed: it would replace their work.
pub async fn update_from_gallery(
    pool: &SqlitePool,
    enc: &Encryption,
    id: &str,
    package: &Package,
) -> Result<AppSummary, DbError> {
    let copy = gallery_copies(pool, enc)
        .await?
        .into_iter()
        .find(|c| c.id == id)
        .ok_or_else(|| invalid("That app isn't from the gallery."))?;
    let Some(new) = package
        .gallery
        .clone()
        .filter(|new| new.slug == copy.source.slug)
    else {
        return Err(invalid("That isn't a new version of this app."));
    };
    if copy.changed {
        return Err(invalid("You changed this app, so it wasn't replaced."));
    }
    let old = stored_manifest(pool, enc, id).await?;
    let meta = AppMeta {
        name: old.name,
        description: old.description,
        icon: old.icon,
        category: old.category,
    };
    let manifest = manifest_from(
        id,
        &meta,
        &package.version,
        sorted_hosts(package.sites.iter().map(|s| s.origin.clone())),
        package.capabilities(),
        package.inputs.clone(),
        false,
    );
    let now = now_iso8601();
    let provenance = AppProvenance {
        author: package.author.clone(),
        license: package.license.clone(),
        package_hash: package.hash.clone(),
        installed_at: now.clone(),
        gallery: Some(new),
        previous_gallery: Some(copy.source),
    };
    // A chat page linked to it holds the old version, so the link goes: it
    // would be offered as an update. Change app starts from the new page.
    sqlx::query(
        "UPDATE apps SET prev_version = version, prev_manifest_json = manifest_json, \
                         prev_payload = payload, prev_content_hash = content_hash, \
                         version = ?, manifest_json = ?, payload = ?, content_hash = ?, \
                         provenance_json = ?, source_artifact_id = NULL, updated_at = ? \
         WHERE id = ?",
    )
    .bind(&package.version)
    .bind(encode_manifest(enc, &manifest)?)
    .bind(enc.encrypt(&package.html)?)
    .bind(sha256_hex(package.html.as_bytes()))
    .bind(encode_provenance(enc, &provenance)?)
    .bind(now)
    .bind(id)
    .execute(pool)
    .await?;
    app_inputs_repo::prune_to_declaration(pool, enc, id, &package.inputs)
        .await
        .map_err(DbError::from)?;
    drop_outgrown_grants(pool, enc, id).await?;
    get_summary(pool, enc, id)
        .await?
        .ok_or_else(|| invalid("That app no longer exists."))
}

/// Refuse an app whose version the gallery withdrew. Only opening, changing
/// and sharing it stop: what it stored is kept.
pub async fn check_blocked(pool: &SqlitePool, enc: &Encryption, id: &str) -> Result<(), String> {
    let row: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT content_hash, provenance_json FROM apps WHERE id = ?")
            .bind(id)
            .fetch_optional(pool)
            .await
            .map_err(|e| e.to_string())?;
    let Some((page_hash, provenance)) = row else {
        return Ok(());
    };
    let provenance = provenance
        .map(|stored| decode_provenance(enc, &stored))
        .transpose()
        .map_err(|e| e.to_string())?;
    let from = provenance.and_then(|p| p.gallery);
    crate::gallery::check_blocked(&page_hash, from.as_ref())
}

/// An app's page, without stamping it as opened.
pub async fn page_html(pool: &SqlitePool, enc: &Encryption, id: &str) -> Result<String, DbError> {
    let row: Option<(String,)> = sqlx::query_as("SELECT payload FROM apps WHERE id = ?")
        .bind(id)
        .fetch_optional(pool)
        .await?;
    let (payload,) = row.ok_or_else(|| invalid("That app no longer exists."))?;
    enc.decrypt(&payload)
}

/// Delete an app, its grants (every capability — `net`, `llm`, ...), its
/// storage, and its input values.
pub async fn delete(pool: &SqlitePool, id: &str) -> Result<(), DbError> {
    let app = Principal::app(id);
    grants::clear_all(pool, &app).await?;
    page_storage::clear(pool, &app)
        .await
        .map_err(DbError::from)?;
    app_inputs_repo::delete(pool, id).await?;
    sqlx::query("DELETE FROM apps WHERE id = ?")
        .bind(id)
        .execute(pool)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_bumps_reset_patch() {
        assert_eq!(bump_minor("1.0.0"), "1.1.0");
        assert_eq!(bump_minor("2.9.4"), "2.10.0");
        assert_eq!(bump_minor("weird"), "1.1.0");
    }

    #[test]
    fn meta_is_trimmed_and_bounded() {
        let meta = |name: &str, icon: Option<&str>| AppMeta {
            name: name.to_string(),
            description: Some("  ".to_string()),
            icon: icon.map(str::to_string),
            category: AppCategory::Tools,
        };
        let ok = meta("  Timer ", Some("🍅")).validated().unwrap();
        assert_eq!(ok.name, "Timer");
        assert_eq!(ok.description, None);
        assert!(meta("   ", None).validated().is_err());
        assert!(meta(&"x".repeat(81), None).validated().is_err());
        assert!(meta("Timer", Some("this is not an emoji"))
            .validated()
            .is_err());
    }
}
