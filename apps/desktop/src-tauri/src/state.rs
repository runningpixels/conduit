use crate::{
    credentials,
    db::{self, backfill, migrations::MigrationRecovery, reconcile, recover, DbPool},
    drop_grant::DropGrants,
    encryption::{self, Encryption, EncryptionTier},
    paths::{resolve, AppPaths},
};
use provider_core::transport::HttpClient;
use std::{
    fs,
    sync::{Arc, Mutex},
};

// C1: `AppSettings`, `SettingsPatch`, `ProviderEndpointConfig`, and `Theme` are
// defined in `provider_core::schema` and codegen'd into `@conduit/config-schema`.
// This module owns their *behavior* (validation, persistence), not their shape.
use provider_core::schema::{AppError, ModelInfo, ModelPrice, ResolvedModelPrice};
pub use provider_core::schema::{AppSettings, SettingsPatch};
use std::collections::HashMap;

#[derive(Clone)]
pub struct AppState {
    pub paths: AppPaths,
    settings: Arc<Mutex<AppSettings>>,
    /// Shared HTTP client (connection pool + timeouts). H3/H5: one client for
    /// the whole process, reused across provider requests.
    pub http: HttpClient,
    /// Phase 3 local SQLite pool. Shared across repositories; SQLite serializes
    /// writers so the pool is a single connection.
    pub db: DbPool,
    /// Phase 3 M6: encryption-at-rest capability. Tier-gated — defaults to `Off`
    /// for the consumer edition (ADR-003 tier policy unresolved). The
    /// encrypted-column repos take `&Encryption` and encrypt on write / decrypt
    /// on read; `Off` is identity so the default path is byte-identical to
    /// plaintext storage.
    pub encryption: Arc<Encryption>,
    /// Set when a migration failed at startup and the live DB was rolled back to
    /// a fresh store (with a `.corrupt-<unix>.bak` backup). The renderer reads
    /// this to show the user-safe failure dialog. `None` on the happy path.
    ///
    /// Interior-mutable so the renderer can *dismiss* it. Reloading the webview
    /// does not rebuild `AppState`, so a plain `Option` fixed at startup left
    /// the user in a loop: the dialog's only button reloaded the page, the
    /// reload re-read the same `Some(..)`, and the dialog came straight back
    /// with no way through to the app.
    migration_recovery: Arc<Mutex<Option<MigrationRecovery>>>,
    /// t1-8 P2 M1 (D13): paths seen in a native window drop recently enough
    /// (and not yet claimed) for `save_dropped_attachment` to read them. See
    /// `drop_grant` for why this exists instead of trusting any path the
    /// renderer names.
    drop_grants: Arc<Mutex<DropGrants>>,
    /// Prices providers reported in their model listings this session, keyed by
    /// (provider id, model id). Only OpenRouter reports any. Kept in memory: the
    /// bundled snapshot covers the same models after a restart, and this only
    /// adds what is newer than the snapshot.
    live_prices: Arc<Mutex<HashMap<(String, String), ModelPrice>>>,
    /// Whether a model takes file (PDF) input, as the provider's own listing
    /// said this session, keyed like `live_prices`. Only OpenRouter reports
    /// it. Kept in memory like the prices: until the model picker lists
    /// OpenRouter's models again after a restart, its PDFs go as extracted
    /// text, which every model reads.
    listed_file_input: Arc<Mutex<HashMap<(String, String), bool>>>,
    /// Whether a model takes images, as the provider's own listing said this
    /// session (OpenRouter only), keyed like `live_prices`.
    listed_image_input: Arc<Mutex<HashMap<(String, String), bool>>>,
    /// Where agent calls announce that they started or ended.
    pub agent_calls: Arc<crate::agents::calls::AgentCalls>,
    /// The page-load waits workflow runs are in now, for the run page.
    pub browser_pauses: Arc<crate::browser::pace::ShownPauses>,
}

impl AppState {
    /// Remember which models a provider's listing says take file input.
    pub fn record_listed_file_input(&self, provider_id: &str, models: &[ModelInfo]) {
        let Ok(mut listed) = self.listed_file_input.lock() else {
            return;
        };
        for model in models {
            if let Some(accepts) = model.accepts_file_input {
                listed.insert((provider_id.to_string(), model.id.clone()), accepts);
            }
        }
        drop(listed);
        if let Ok(mut listed) = self.listed_image_input.lock() {
            for model in models {
                if let Some(accepts) = model.accepts_image_input {
                    listed.insert((provider_id.to_string(), model.id.clone()), accepts);
                }
            }
        }
    }

    /// Whether this session has a listing of `provider_id`'s image support
    /// (only OpenRouter's listing says, model by model).
    pub fn has_listed_images(&self, provider_id: &str) -> bool {
        let provider_id = provider_id.trim();
        self.listed_image_input
            .lock()
            .map(|listed| listed.keys().any(|(p, _)| p == provider_id))
            .unwrap_or(false)
    }

    /// What the provider said this session about whether this one model
    /// takes images, if it said anything (OpenRouter's listing, Ollama's
    /// `/api/show`).
    pub fn listed_image_input_for(&self, provider_id: &str, model_id: &str) -> Option<bool> {
        self.listed_image_input.lock().ok().and_then(|listed| {
            listed
                .get(&(provider_id.trim().to_string(), model_id.trim().to_string()))
                .copied()
        })
    }

    /// Remember what the provider said about one model's image input.
    pub fn record_listed_image_input(&self, provider_id: &str, model_id: &str, accepts: bool) {
        if let Ok(mut listed) = self.listed_image_input.lock() {
            listed.insert(
                (provider_id.trim().to_string(), model_id.trim().to_string()),
                accepts,
            );
        }
    }

    /// The user's own answer for this model, from Settings, if they gave one.
    pub fn image_input_override_for(&self, provider_id: &str, model_id: &str) -> Option<bool> {
        let (provider, model) = (provider_id.trim(), model_id.trim());
        let settings = self.settings.lock().ok()?;
        settings
            .model_image_input_overrides
            .as_ref()?
            .iter()
            .find(|o| o.provider_id == provider && o.model_id == model)
            .map(|o| o.accepts_images)
    }

    /// Whether this model sees images: the user's setting for it if there is
    /// one; else what the provider said this session when it said anything
    /// (OpenRouter fronts text-only models too; Ollama reports each model's
    /// capabilities); else `provider_core::model_accepts_images`. Every check
    /// that decides whether an image is sent (the composer's chip, the send
    /// path, `look_at_page`) goes through this, so they cannot disagree.
    pub fn model_sees_images(&self, provider_id: &str, model_id: &str) -> bool {
        self.image_input_override_for(provider_id, model_id)
            .or_else(|| self.listed_image_input_for(provider_id, model_id))
            .unwrap_or_else(|| provider_core::model_accepts_images(provider_id, model_id))
    }

    /// Whether a PDF attachment goes to this model as the PDF itself, by the
    /// rule both the send path and the composer's chip use: OpenRouter by its
    /// own listing, everything else by `provider_core::model_accepts_pdf`.
    pub fn model_accepts_pdf(&self, provider_id: &str, model_id: &str) -> bool {
        if provider_id.trim().eq_ignore_ascii_case("openrouter") {
            return self
                .listed_file_input
                .lock()
                .ok()
                .and_then(|listed| {
                    listed
                        .get(&("openrouter".to_string(), model_id.trim().to_string()))
                        .copied()
                })
                .unwrap_or(false);
        }
        provider_core::model_accepts_pdf(provider_id, model_id)
    }

    /// Remember the prices a provider reported in its model listing.
    pub fn record_listed_prices(&self, provider_id: &str, models: &[ModelInfo]) {
        let Ok(mut live) = self.live_prices.lock() else {
            return;
        };
        for model in models {
            if let Some(price) = model.price {
                live.insert((provider_id.to_string(), model.id.clone()), price);
            }
        }
    }

    /// The price for a model, from the user's override, the provider's own
    /// listing, the bundled snapshot or the retired table, in that order.
    /// `None` means unpriced, which the UI shows differently from free.
    pub fn resolve_model_price(
        &self,
        provider_id: &str,
        model_id: &str,
    ) -> Option<ResolvedModelPrice> {
        let overrides = self
            .settings
            .lock()
            .map(|s| s.model_price_overrides.clone())
            .unwrap_or_default();
        let live = self.live_prices.lock().ok().and_then(|live| {
            live.get(&(provider_id.to_string(), model_id.to_string()))
                .copied()
        });
        provider_core::pricing::resolve_price(provider_id, model_id, &overrides, live)
    }
    /// Convenience accessor for the database pool, so callers can get a
    /// handle without a partial move of the struct field.
    pub fn db(&self) -> DbPool {
        self.db.clone()
    }

    /// The pending migration-recovery notice, if the user has not dismissed it.
    pub fn migration_recovery(&self) -> Option<MigrationRecovery> {
        self.migration_recovery
            .lock()
            .ok()
            .and_then(|guard| guard.clone())
    }

    /// Dismiss the migration-recovery notice for the rest of this session. The
    /// backup on disk is untouched — only the dialog goes away.
    pub fn clear_migration_recovery(&self) {
        if let Ok(mut guard) = self.migration_recovery.lock() {
            *guard = None;
        }
    }

    /// Record the paths of one native window `Drop` event (D13). Called from
    /// `main.rs`'s `on_window_event`.
    pub fn record_dropped_paths(&self, paths: Vec<std::path::PathBuf>, now: std::time::Instant) {
        if let Ok(mut guard) = self.drop_grants.lock() {
            guard.record(paths, now);
        }
    }

    /// Claim `path` if a native drop recorded it recently enough and it has
    /// not already been claimed (D13). Used by `save_dropped_attachment`
    /// before it reads anything from disk.
    pub fn claim_dropped_path(&self, path: &std::path::Path, now: std::time::Instant) -> bool {
        self.drop_grants
            .lock()
            .map(|mut guard| guard.claim(path, now))
            .unwrap_or(false)
    }

    /// Initialize paths, settings, HTTP client, and the SQLite pool (running
    /// migrations + the startup integrity check). Async because pool init and
    /// migrations are async; `main.rs` drives it via `tauri::async_runtime`.
    pub async fn load(app_name: &str) -> Result<Self, AppError> {
        let paths = resolve(app_name)?;
        Self::load_with_paths(paths, app_name).await
    }

    /// Phase 6 M6.6: same as `load` but with paths injected. Production
    /// (`load`) resolves paths from the OS data dir; tests (local-data
    /// survival) point this at a tempdir so an in-place upgrade can be
    /// simulated hermetically. `#[doc(hidden)]` because it exists for tests.
    #[doc(hidden)]
    pub async fn load_with_paths(paths: AppPaths, app_name: &str) -> Result<Self, AppError> {
        // Deferred deletes run here, before anything opens the database or
        // reads settings: this is the only point in the process where the files
        // are guaranteed closed. No-op unless the user asked for a wipe and the
        // app restarted.
        if let Some(report) = crate::local_data::apply_pending_wipe(&paths) {
            eprintln!(
                "conduit: local data reset removed {} item(s)",
                report.removed_paths.len()
            );
        }

        let settings = read_settings(&paths).unwrap_or_default();

        let (db, migration_recovery) = db::migrations::open_with_migrations(&paths.database)
            .await
            .map_err(|e| {
                // A newer store's message already says what happened and what to do.
                if matches!(e, db::DbError::NewerThanApp { .. }) {
                    e.to_string()
                } else {
                    format!("failed to initialize local database: {e}")
                }
            })?;

        // White-label Mode A: apply the on-disk brand (if any) before anything
        // else in this function that formats a user-visible product name —
        // most notably the encryption keychain-unavailable message just below.
        // Deliberately placed *after* migrations rather than before:
        // `db::migrations` formats its own failure text via
        // `crate::brand::app_name()` (see that module's doc comment), so a
        // branding lookup that were slow, blocked, or panicked must not be
        // able to delay or break that path. Running only once migrations have
        // already returned means a stuck or broken brand.md can only ever
        // affect branding, never startup itself.
        if settings.branding_enabled {
            match crate::branding::load(&paths.branding) {
                Ok(Some(loaded)) => {
                    for warning in &loaded.warnings {
                        eprintln!(
                            "conduit: brand.md warning ({}): {}",
                            warning.field, warning.message
                        );
                    }
                    // `set` is a single-shot `OnceLock`: the first call wins
                    // and later calls report `Err` with the rejected value
                    // rather than replacing an already-rendered brand. In
                    // production this is always the first and only call, but
                    // it is not fatal either way, so the error is dropped.
                    let _ = crate::brand::set(crate::brand::Brand {
                        app_name: loaded.config.identity.app_name,
                        display_name: loaded.config.identity.display_name,
                    });
                }
                Ok(None) => {} // unbranded is the normal state
                Err(err) => {
                    // The user wrote this file; swallowing the failure would
                    // leave them wondering why their brand never took. It is
                    // not fatal to startup — `crate::brand::active()` already
                    // falls back to the built-in identity when `set` never
                    // runs, so the app continues unbranded.
                    eprintln!(
                        "conduit: brand.md is present but invalid, continuing unbranded: {err}"
                    );
                }
            }
        }

        // M3 startup sweep: import legacy file journals, verify the persistence
        // invariant across every turn, and recover any interrupted streams. All
        // three are idempotent and best-effort — a failure degrades gracefully
        // (the app still starts) and the next start retries. On the happy path
        // (no legacy data, clean shutdown) each is a cheap no-op.
        let _ = backfill::backfill_legacy_streams(&db, &paths.streams).await;
        let _ = reconcile::reconcile_all(&db).await;
        let _ = recover::recover_interrupted_streams(&db).await;
        // Chats opened and left without a word: the app drops one when the
        // user leaves it, and this catches those left open at the last quit.
        // Before any window or scheduled run exists, so none is in use.
        let _ = crate::db::repository::conversations::delete_empty_chats(&db, None).await;

        // M6: initialize encryption-at-rest. The tier is read from the raw
        // settings JSON (`encryptionAtRest: bool`, camelCase) so the knob lives
        // in the desktop settings layer without a provider-core codegen ripple;
        // it defaults to Off (ADR-003 tier policy unresolved). On tier=On the
        // master key is loaded from — or generated into — the OS keychain. If
        // the keychain is unavailable, apply the non-silent-downgrade policy:
        // fall back to Off only when no encrypted data exists, else refuse.
        let tier = read_encryption_tier(&paths);
        let encryption = match Encryption::init(app_name, tier) {
            Ok(enc) => enc,
            Err(err) => {
                let exists =
                    encryption::encrypted_data_exists(&db, &paths.attachments, &paths.artifacts)
                        .await
                        .unwrap_or(false);
                encryption::resolve_key_unavailable(err, exists)
                    .map(|(enc, diagnostic)| {
                        eprintln!("conduit: encryption-at-rest fallback — {diagnostic}");
                        enc
                    })
                    .map_err(|e| {
                        let brand_name = crate::brand::app_name();
                        AppError::new(
                            "error.keychain.unavailable",
                            format!(
                                "{brand_name} cannot unlock your local data: the OS keychain is \
                                 unavailable ({e:?}). Re-enroll your key or restore from backup."
                            ),
                        )
                        .with("detail", format!("{e:?}"))
                    })?
            }
        };
        // If tier is On and plaintext rows exist (e.g. upgraded from Off),
        // bring them up to the current key version. Idempotent + resumable.
        if encryption.is_on() {
            let _ = encryption::encrypt_existing_plaintext(&db, &encryption).await;
        }

        // FTS5 full-text search: populate the index from existing message parts
        // on first startup. Idempotent (count-check, skips if already indexed);
        // new messages are indexed automatically by the FTS5 triggers.
        let _ = crate::db::repository::search::reindex_all(&db).await;

        Ok(Self {
            paths,
            settings: Arc::new(Mutex::new(settings)),
            http: HttpClient::new(),
            db,
            encryption: Arc::new(encryption),
            migration_recovery: Arc::new(Mutex::new(migration_recovery)),
            drop_grants: Arc::new(Mutex::new(DropGrants::new())),
            live_prices: Arc::new(Mutex::new(HashMap::new())),
            listed_file_input: Arc::new(Mutex::new(HashMap::new())),
            listed_image_input: Arc::new(Mutex::new(HashMap::new())),
            browser_pauses: Arc::default(),
            agent_calls: Arc::default(),
        })
    }

    /// Build an `AppState` from already-initialized parts, bypassing the
    /// settings file / keychain. Intended for integration tests that only need
    /// the db pool + paths (e.g. the connector runtime supervisor tests).
    #[doc(hidden)]
    pub fn test_instance(db: DbPool, paths: AppPaths) -> Self {
        Self::test_instance_with_settings(db, paths, AppSettings::default())
    }

    /// [`Self::test_instance`] with explicit settings. Skips `update_settings`
    /// validation on purpose, so a test can use values the Settings UI would
    /// refuse (a one-second turn time limit, say).
    #[doc(hidden)]
    pub fn test_instance_with_settings(db: DbPool, paths: AppPaths, settings: AppSettings) -> Self {
        Self {
            paths,
            settings: Arc::new(Mutex::new(settings)),
            http: HttpClient::new(),
            db,
            encryption: Arc::new(Encryption::off()),
            migration_recovery: Arc::new(Mutex::new(None)),
            drop_grants: Arc::new(Mutex::new(DropGrants::new())),
            live_prices: Arc::new(Mutex::new(HashMap::new())),
            listed_file_input: Arc::new(Mutex::new(HashMap::new())),
            listed_image_input: Arc::new(Mutex::new(HashMap::new())),
            browser_pauses: Arc::default(),
            agent_calls: Arc::default(),
        }
    }

    pub fn settings(&self) -> Result<AppSettings, String> {
        self.settings
            .lock()
            .map(|guard| guard.clone())
            .map_err(|_| "Settings lock poisoned".to_string())
    }

    /// Phase 6 M6.4: the BYOK onboarding gate. Returns `true` when the user has
    /// a usable provider configured — either the active provider is `ollama`
    /// (satisfied by config, no secret needed) or at least one BYOK provider
    /// (`anthropic`/`openai`/`openai_compat`) has a secret in the OS keychain.
    /// The keychain is the source of truth (matching the M2 credential design):
    /// a stored-but-not-active secret still satisfies the gate, because the user
    /// can switch to it without re-entering it.
    /// The credential store the user's settings select.
    ///
    /// Every caller goes through here rather than `default_service()`: a store
    /// built without the mode silently reads the OS keychain, which for a user
    /// who chose the file backend means looking in the wrong place and
    /// reporting "no key" for a key they configured.
    pub fn credential_store(&self) -> credentials::CredentialStore {
        let mode = self.settings().map(|s| s.keychain_mode).unwrap_or_default();
        credentials::CredentialStore::default_service()
            .with_mode(mode)
            .with_data_dir(self.paths.root.clone())
    }

    pub fn has_any_provider_credential(&self) -> bool {
        let settings = self.settings().unwrap_or_default();
        let store = self.credential_store();
        provider_core::has_usable_provider_credential(&settings.active_provider, |id| {
            store.has_provider_secret(id)
        })
    }

    pub fn update_settings(&self, patch: SettingsPatch) -> Result<AppSettings, AppError> {
        let mut settings = self
            .settings
            .lock()
            .map_err(|_| "Settings lock poisoned".to_string())?;

        // Validate and update active_provider
        if let Some(value) = patch.active_provider {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("Provider ID cannot be empty".into());
            }
            settings.active_provider = trimmed.to_string();
        }

        // Validate and update active_model
        if let Some(value) = patch.active_model {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                return Err("Model ID cannot be empty".into());
            }
            settings.active_model = trimmed.to_string();
        }

        if let Some(value) = patch.local_only {
            settings.local_only = value;
        }
        if let Some(value) = patch.diagnostics_enabled {
            settings.diagnostics_enabled = value;
        }

        // `Theme` is an enum, so serde rejects invalid values at deserialization;
        // here we only need to apply it.
        if let Some(value) = patch.theme {
            settings.theme = value;
        }

        // `LanguageSetting` is an enum, so serde rejects invalid values at
        // deserialization; here we only need to apply it.
        if let Some(value) = patch.language {
            settings.language = value;
        }

        if let Some(value) = patch.provider_endpoints {
            for (provider_id, config) in value {
                if let Some(base_url) = &config.base_url {
                    let trimmed = base_url.trim();
                    if !trimmed.is_empty()
                        && !trimmed.starts_with("http://")
                        && !trimmed.starts_with("https://")
                    {
                        return Err(format!(
              "Invalid base URL for {provider_id}: must start with http:// or https://"
            )
                        .into());
                    }
                }
                settings.provider_endpoints.insert(provider_id, config);
            }
        }

        // Phase 5: artifact remote allowlist. Each entry must be an absolute
        // http(s) URL; the stored value is the origin (`scheme://host[:port]`),
        // with path/query/fragment stripped to match the frontend's
        // `validateAllowedOrigin`. A single bad entry rejects the whole update
        // so the renderer never silently drops or accepts a malformed origin.
        if let Some(overrides) = patch.model_price_overrides {
            let mut validated: Vec<provider_core::schema::ModelPriceOverride> =
                Vec::with_capacity(overrides.len());
            for entry in overrides {
                let provider_id = entry.provider_id.trim();
                let model_id = entry.model_id.trim();
                if provider_id.is_empty() || model_id.is_empty() {
                    return Err("A price override needs a provider and a model"
                        .to_string()
                        .into());
                }
                if !provider_core::pricing::price_is_valid(&entry.price) {
                    return Err(format!("Invalid price for {provider_id}/{model_id}").into());
                }
                // One price per model: a later entry replaces an earlier one.
                validated.retain(|o| !(o.provider_id == provider_id && o.model_id == model_id));
                validated.push(provider_core::schema::ModelPriceOverride {
                    provider_id: provider_id.to_string(),
                    model_id: model_id.to_string(),
                    price: entry.price,
                });
            }
            settings.model_price_overrides = validated;
        }

        if let Some(allowlist) = patch.artifact_remote_allowlist {
            let mut validated: Vec<String> = Vec::with_capacity(allowlist.len());
            for raw in allowlist {
                let trimmed = raw.trim();
                let origin = crate::validation::validate_artifact_origin(trimmed)
                    .ok_or_else(|| format!("Invalid artifact allowlist entry: {trimmed}"))?;
                if !validated.contains(&origin) {
                    validated.push(origin);
                }
            }
            settings.artifact_remote_allowlist = validated;
        }

        if let Some(value) = patch.artifact_network_enabled {
            settings.artifact_network_enabled = value;
        }
        if let Some(value) = patch.artifact_full_web_access {
            settings.artifact_full_web_access = Some(value);
        }
        if let Some(mut value) = patch.workflow_computer {
            value.deny = value
                .deny
                .iter()
                .map(|rule| rule.trim().to_string())
                .filter(|rule| !rule.is_empty())
                .collect();
            for rule in &value.deny {
                crate::workflows::computer::parse_rule(rule)
                    .map_err(|e| format!("\u{201c}{rule}\u{201d}: {e}"))?;
            }
            value.browser = match value.browser.take().map(|b| b.trim().to_ascii_lowercase()) {
                None => None,
                Some(id) if id.is_empty() => None,
                Some(id) => Some(
                    crate::browser::detect::Browser::from_id(&id)
                        .ok_or_else(|| {
                            format!(
                                "browser must be one of edge, chrome, brave or chromium (got {id})"
                            )
                        })?
                        .id()
                        .to_string(),
                ),
            };
            settings.workflow_computer = Some(value);
        }
        if let Some(value) = patch.close_to_tray {
            settings.close_to_tray = value;
        }
        if let Some(value) = patch.close_to_tray_offered {
            settings.close_to_tray_offered = value;
        }
        if let Some(value) = patch.artifact_styled_preview {
            settings.artifact_styled_preview = value;
        }

        // Phase 6: update channel + update-check toggle + onboarding flag.
        // `RolloutChannel` is an enum, so serde rejects invalid values at the IPC
        // deserialization boundary; here we only apply it. The consumer UI offers
        // only Stable/Beta, but the runtime accepts Pinned/TenantSpecific so
        // Phase 7/8/9 can drive them without a schema change.
        if let Some(value) = patch.update_channel {
            settings.update_channel = value;
        }
        if let Some(value) = patch.update_check_enabled {
            settings.update_check_enabled = value;
        }
        // `update_policy` is applied independently of `update_check_enabled`:
        // the two are orthogonal, and clobbering a remembered policy when the
        // master toggle goes off would silently reset the user's choice the
        // moment they toggled checks back on.
        if let Some(value) = patch.update_policy {
            settings.update_policy = value;
        }
        if let Some(value) = patch.onboarding_completed {
            settings.onboarding_completed = value;
        }
        if let Some(value) = patch.examples_seeded {
            settings.examples_seeded = value;
        }
        if let Some(value) = patch.last_seen_version {
            // Only ever a version string; anything longer is not one.
            if value.len() <= 64 {
                settings.last_seen_version = Some(value);
            }
        }

        // Phase 7 / M-WebSearch: master toggle and persistent defaults. Domain
        // lists are validated for shape (bare host, no http(s) prefix, ≤253
        // chars) and length (≤100 entries per list, matching OpenAI's
        // provider-side cap). A single bad entry rejects the whole update so
        // the renderer never silently drops or accepts a malformed filter.
        if let Some(value) = patch.web_search_enabled {
            settings.web_search_enabled = value;
        }
        if let Some(defaults) = patch.web_search {
            crate::validation::validate_web_search_defaults(&defaults)?;
            settings.web_search = defaults;
        }
        if let Some(value) = patch.web_search_consent_acknowledged {
            settings.web_search_consent_acknowledged = value;
        }
        if let Some(value) = patch.image_generation_consent_acknowledged {
            settings.image_generation_consent_acknowledged = value;
        }
        if let Some(providers) = patch.embedding_consent_providers {
            // Full replace, deduplicated. The renderer sends the whole list, so
            // a shorter one withdraws consent for the providers it omits.
            let mut providers = providers;
            providers.sort();
            providers.dedup();
            settings.embedding_consent_providers = providers;
        }
        if let Some(value) = patch.pdf_import_notice_acknowledged {
            settings.pdf_import_notice_acknowledged = value;
        }
        if let Some(agent_patch) = patch.agent {
            // Field by field, so saving one guardrail leaves the rest as they were.
            let mut guardrails = agent_patch.apply_to(&settings.agent);
            crate::validation::clean_handoff_agents(&mut guardrails.handoff_agents);
            crate::validation::validate_agent_guardrails(&guardrails)?;
            settings.agent = guardrails;
        }

        // White-label Mode A: no validation needed here — the brand.md file
        // itself is validated on write/import (`commands::branding`), so this
        // toggle only ever gates whether an already-valid config is applied.
        if let Some(value) = patch.branding_enabled {
            settings.branding_enabled = value;
        }
        if let Some(value) = patch.workspace_tools_enabled {
            settings.workspace_tools_enabled = value;
        }
        if let Some(value) = patch.workspace_root {
            settings.workspace_root = match value {
                Some(path) if !path.trim().is_empty() => {
                    let trimmed = path.trim().to_string();
                    let p = std::path::Path::new(&trimmed);
                    if !p.is_absolute() {
                        return Err("workspace_root must be an absolute path".into());
                    }
                    if !p.is_dir() {
                        return Err("workspace_root must be an existing directory".into());
                    }
                    Some(trimmed)
                }
                _ => None,
            };
        }
        if let Some(value) = patch.workspace_tools_consent_acknowledged {
            settings.workspace_tools_consent_acknowledged = value;
        }
        if let Some(value) = patch.generation_controls {
            match value {
                Some(controls) => {
                    crate::validation::validate_generation_controls_coded(&controls)?;
                    settings.generation_controls =
                        if crate::validation::generation_controls_is_empty(&controls) {
                            None
                        } else {
                            Some(controls)
                        };
                }
                None => settings.generation_controls = None,
            }
        }
        if let Some(value) = patch.user_instructions {
            match value {
                Some(text) => {
                    let trimmed = text.trim().to_string();
                    if trimmed.is_empty() {
                        settings.user_instructions = None;
                    } else {
                        crate::validation::validate_user_instructions_coded(&trimmed)?;
                        settings.user_instructions = Some(trimmed);
                    }
                }
                None => settings.user_instructions = None,
            }
        }
        if let Some(value) = patch.context_compact_enabled {
            settings.context_compact_enabled = value;
        }
        if let Some(value) = patch.context_compact_threshold_percent {
            if !(85..=95).contains(&value) {
                return Err("context_compact_threshold_percent must be between 85 and 95".into());
            }
            settings.context_compact_threshold_percent = value;
        }
        if let Some(value) = patch.memory_enabled {
            settings.memory_enabled = value;
        }
        if let Some(accent) = patch.accent {
            let normalize = |mode: &str, value: Option<String>| -> Result<Option<String>, String> {
                match value {
                    None => Ok(None),
                    Some(raw) => crate::validation::normalize_accent_hex(&raw)
                        .map(Some)
                        .ok_or_else(|| format!("accent.{mode} must be a #rrggbb colour")),
                }
            };
            settings.accent = provider_core::schema::AccentOverride {
                dark: normalize("dark", accent.dark)?,
                light: normalize("light", accent.light)?,
            };
        }
        if let Some(value) = patch.daily_spend_alert_usd {
            settings.daily_spend_alert_usd = normalize_daily_spend_alert(value)?;
        }
        if let Some(overrides) = patch.model_image_input_overrides {
            let mut validated: Vec<provider_core::schema::ModelImageInputOverride> =
                Vec::with_capacity(overrides.len());
            for entry in overrides {
                let provider_id = entry.provider_id.trim();
                let model_id = entry.model_id.trim();
                if provider_id.is_empty() || model_id.is_empty() {
                    return Err("An image setting needs a provider and a model"
                        .to_string()
                        .into());
                }
                // One answer per model: a later entry replaces an earlier one.
                validated.retain(|o| !(o.provider_id == provider_id && o.model_id == model_id));
                validated.push(provider_core::schema::ModelImageInputOverride {
                    provider_id: provider_id.to_string(),
                    model_id: model_id.to_string(),
                    accepts_images: entry.accepts_images,
                });
            }
            settings.model_image_input_overrides = Some(validated);
        }
        if let Some(value) = patch.quick_ask_shortcut {
            settings.quick_ask_shortcut = value
                .map(|raw| crate::quick_ask::validate_shortcut(&raw))
                .transpose()?;
        }
        if let Some(value) = patch.dictation_provider {
            settings.dictation_provider = value
                .map(|raw| normalize_dictation_provider(&raw))
                .transpose()?;
        }
        if let Some(value) = patch.dictation_button {
            settings.dictation_button = Some(value);
        }

        write_settings(&self.paths, &settings)?;
        Ok(settings.clone())
    }

    /// Phase 6 M6.5: one-time diagnostics-export disclosure. The flag
    /// `diagnosticsDisclosureAcknowledged` lives in the raw settings JSON (same
    /// pattern as `encryptionAtRest`) — **not** in the codegen'd `AppSettings`
    /// struct, to avoid a schema ripple for a UI-only acknowledgement. Returns
    /// `false` when the flag is absent or unparseable (first run, or a settings
    /// file written before M6.5). `write_settings`'s typed-merge preserves this
    /// raw key across subsequent `update_settings` calls.
    pub fn diagnostics_disclosure_acknowledged(&self) -> bool {
        read_raw_settings_json(&self.paths)
            .ok()
            .and_then(|m| {
                m.get("diagnosticsDisclosureAcknowledged")
                    .and_then(|v| v.as_bool())
            })
            .unwrap_or(false)
    }

    /// Persist the one-time diagnostics-export acknowledgement. Writes the raw
    /// JSON flag directly (merge-style) so the rest of the settings file —
    /// including other raw-only knobs like `encryptionAtRest` — is preserved.
    /// Idempotent: re-acknowledging just rewrites `true`.
    pub fn acknowledge_diagnostics_disclosure(&self) -> Result<(), String> {
        write_raw_settings_flag(&self.paths, "diagnosticsDisclosureAcknowledged", true)
    }
}

/// Validate a daily spend alert from a settings patch. `None` turns it off; a
/// value must pass `daily_spend_alert_is_valid` and is stored in whole cents,
/// since the alert is compared with, and shown next to, a cost in cents.
/// A dictation provider is one of the providers that can transcribe, stored
/// lowercase.
fn normalize_dictation_provider(raw: &str) -> Result<String, String> {
    let id = raw.trim().to_ascii_lowercase();
    if provider_core::transcription::TRANSCRIPTION_PROVIDERS.contains(&id.as_str()) {
        Ok(id)
    } else {
        Err(format!(
            "dictation_provider must be one of {}",
            provider_core::transcription::TRANSCRIPTION_PROVIDERS.join(", ")
        ))
    }
}

fn normalize_daily_spend_alert(value: Option<f64>) -> Result<Option<f64>, String> {
    match value {
        None => Ok(None),
        Some(usd) if provider_core::schema::daily_spend_alert_is_valid(usd) => {
            let cents = (usd * 100.0).round() / 100.0;
            // Rounding can only reach zero from below a half cent.
            if cents > 0.0 {
                Ok(Some(cents))
            } else {
                Err("daily_spend_alert_usd must be at least $0.01".to_string())
            }
        }
        Some(_) => Err(format!(
            "daily_spend_alert_usd must be above 0 and at most {}",
            provider_core::schema::MAX_DAILY_SPEND_ALERT_USD
        )),
    }
}

fn read_settings(paths: &AppPaths) -> Result<AppSettings, String> {
    if !paths.settings_file.exists() {
        return Ok(AppSettings::default());
    }

    let raw = fs::read_to_string(&paths.settings_file).map_err(|error| error.to_string())?;
    serde_json::from_str(&raw).map_err(|error| error.to_string())
}

fn write_settings(paths: &AppPaths, settings: &AppSettings) -> Result<(), String> {
    let mut merged = read_raw_settings_json(paths).unwrap_or_default();
    let typed = serde_json::to_value(settings).map_err(|error| error.to_string())?;
    let typed = typed
        .as_object()
        .ok_or_else(|| "settings did not serialize to an object".to_string())?;
    for (key, value) in typed {
        merged.insert(key.clone(), value.clone());
    }
    let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(merged))
        .map_err(|error| error.to_string())?;
    fs::write(&paths.settings_file, serialized).map_err(|error| error.to_string())
}

fn read_raw_settings_json(
    paths: &AppPaths,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    if !paths.settings_file.exists() {
        return Ok(serde_json::Map::new());
    }
    let raw = fs::read_to_string(&paths.settings_file).map_err(|error| error.to_string())?;
    let value =
        serde_json::from_str::<serde_json::Value>(&raw).map_err(|error| error.to_string())?;
    value
        .as_object()
        .cloned()
        .ok_or_else(|| "settings file must contain a JSON object".to_string())
}

/// Phase 6 M6.5: write a single boolean flag into the raw settings JSON
/// (merge-style), preserving every other key — including raw-only knobs like
/// `encryptionAtRest` and `diagnosticsDisclosureAcknowledged` that the codegen'd
/// `AppSettings` struct does not model. Used for the one-time diagnostics-export
/// disclosure acknowledgement. The typed `write_settings` merge likewise
/// preserves these keys, so the two writers do not clobber each other.
fn write_raw_settings_flag(paths: &AppPaths, key: &str, value: bool) -> Result<(), String> {
    let mut map = read_raw_settings_json(paths)?;
    map.insert(key.to_string(), serde_json::Value::Bool(value));
    let serialized = serde_json::to_string_pretty(&serde_json::Value::Object(map))
        .map_err(|error| error.to_string())?;
    fs::write(&paths.settings_file, serialized).map_err(|error| error.to_string())
}

/// Read the encryption-at-rest tier from the raw settings JSON. The knob is
/// `encryptionAtRest: bool` (camelCase, matching the rest of the settings
/// file); it is **not** part of the codegen'd `AppSettings` struct yet, so it
/// is read directly from the JSON Value to avoid a provider-core schema ripple.
/// Missing or unparseable → `Off` (the consumer-edition default; ADR-003 tier
/// policy is unresolved). Promoting this to a typed `AppSettings` field is the
/// ADR-003 follow-up.
fn read_encryption_tier(paths: &AppPaths) -> EncryptionTier {
    let Ok(value) = read_raw_settings_json(paths) else {
        return EncryptionTier::Off;
    };
    match value.get("encryptionAtRest").and_then(|v| v.as_bool()) {
        Some(true) => EncryptionTier::On,
        _ => EncryptionTier::Off,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn test_paths(root: &Path) -> AppPaths {
        AppPaths {
            root: root.to_path_buf(),
            settings_file: root.join("settings.json"),
            database: root.join("conduit.sqlite"),
            attachments: root.join("attachments"),
            artifacts: root.join("artifacts"),
            logs: root.join("logs"),
            diagnostics: root.join("diagnostics"),
            updates: root.join("updates"),
            streams: root.join("streams"),
            connectors: root.join("connectors"),
            exports: root.join("exports"),
            branding: root.join("branding"),
        }
    }

    #[test]
    fn write_settings_preserves_encryption_at_rest_flag() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::write(
            &paths.settings_file,
            r#"{
  "activeProvider": "anthropic",
  "activeModel": "claude-sonnet-4",
  "localOnly": true,
  "diagnosticsEnabled": true,
  "theme": "system",
  "providerEndpoints": {},
  "encryptionAtRest": true
}"#,
        )
        .unwrap();

        let settings = AppSettings {
            active_model: "claude-opus-4".into(),
            ..AppSettings::default()
        };
        write_settings(&paths, &settings).unwrap();

        let written = fs::read_to_string(&paths.settings_file).unwrap();
        let value: serde_json::Value = serde_json::from_str(&written).unwrap();
        assert_eq!(
            value.get("encryptionAtRest").and_then(|v| v.as_bool()),
            Some(true),
            "unknown settings keys survive typed settings writes"
        );
        assert_eq!(
            value.get("activeModel").and_then(|v| v.as_str()),
            Some("claude-opus-4")
        );
        assert_eq!(read_encryption_tier(&paths), EncryptionTier::On);
    }

    #[test]
    fn read_settings_defaults_missing_allowlist_to_empty() {
        // An older settings file (no `artifactRemoteAllowlist`) deserializes
        // with the serde default — empty Vec — so the renderer stays offline.
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        fs::write(
            &paths.settings_file,
            r#"{
  "activeProvider": "anthropic",
  "activeModel": "claude-sonnet-4",
  "localOnly": true,
  "diagnosticsEnabled": true,
  "theme": "system",
  "providerEndpoints": {}
}"#,
        )
        .unwrap();
        let settings = read_settings(&paths).unwrap();
        assert!(settings.artifact_remote_allowlist.is_empty());
        // The same older file has no spend alert either: off, not $0.
        assert_eq!(settings.daily_spend_alert_usd, None);
        // Nor full web access for every page: off.
        assert_eq!(settings.artifact_full_web_access, None);
    }

    #[test]
    fn full_web_access_for_every_page_round_trips_and_a_patch_without_it_keeps_it() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        let on: SettingsPatch = serde_json::from_str(r#"{"artifactFullWebAccess":true}"#).unwrap();
        assert_eq!(on.artifact_full_web_access, Some(true));
        let absent: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.artifact_full_web_access, None);

        let settings = AppSettings {
            artifact_full_web_access: Some(true),
            ..AppSettings::default()
        };
        write_settings(&paths, &settings).unwrap();
        assert_eq!(
            read_settings(&paths).unwrap().artifact_full_web_access,
            Some(true)
        );
        let off = AppSettings {
            artifact_full_web_access: Some(false),
            ..settings
        };
        write_settings(&paths, &off).unwrap();
        assert_eq!(
            read_settings(&paths).unwrap().artifact_full_web_access,
            Some(false)
        );
    }

    #[test]
    fn daily_spend_alert_defaults_off() {
        assert_eq!(AppSettings::default().daily_spend_alert_usd, None);
        let value = serde_json::to_value(AppSettings::default()).unwrap();
        assert_eq!(
            value.get("dailySpendAlertUsd"),
            Some(&serde_json::Value::Null),
            "serialized as null, so clearing it overwrites an older value on disk"
        );
    }

    #[test]
    fn daily_spend_alert_round_trips_through_the_settings_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths = test_paths(dir.path());
        let settings = AppSettings {
            daily_spend_alert_usd: Some(12.5),
            ..AppSettings::default()
        };
        write_settings(&paths, &settings).unwrap();
        assert_eq!(
            read_settings(&paths).unwrap().daily_spend_alert_usd,
            Some(12.5)
        );

        // Turning it off must replace the stored value, not leave it behind:
        // `write_settings` merges into the raw file, so a skipped key would.
        let cleared = AppSettings {
            daily_spend_alert_usd: None,
            ..settings
        };
        write_settings(&paths, &cleared).unwrap();
        assert_eq!(read_settings(&paths).unwrap().daily_spend_alert_usd, None);
    }

    #[test]
    fn daily_spend_alert_patch_distinguishes_absent_from_null() {
        let absent: SettingsPatch = serde_json::from_str("{}").unwrap();
        assert_eq!(absent.daily_spend_alert_usd, None);
        let cleared: SettingsPatch =
            serde_json::from_str(r#"{"dailySpendAlertUsd":null}"#).unwrap();
        assert_eq!(cleared.daily_spend_alert_usd, Some(None));
        let set: SettingsPatch = serde_json::from_str(r#"{"dailySpendAlertUsd":5}"#).unwrap();
        assert_eq!(set.daily_spend_alert_usd, Some(Some(5.0)));
    }

    #[test]
    fn daily_spend_alert_validation() {
        assert_eq!(normalize_daily_spend_alert(None), Ok(None));
        assert_eq!(normalize_daily_spend_alert(Some(10.0)), Ok(Some(10.0)));
        assert_eq!(normalize_daily_spend_alert(Some(0.01)), Ok(Some(0.01)));
        assert_eq!(normalize_daily_spend_alert(Some(2.345)), Ok(Some(2.35)));
        assert_eq!(
            normalize_daily_spend_alert(Some(100_000.0)),
            Ok(Some(100_000.0))
        );
        for bad in [
            0.0,
            -1.0,
            0.001,
            100_000.01,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert!(
                normalize_daily_spend_alert(Some(bad)).is_err(),
                "{bad} must be rejected"
            );
        }
    }
}
