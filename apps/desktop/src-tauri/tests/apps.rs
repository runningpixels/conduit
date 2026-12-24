//! Saved mini-apps (Apps phase 1): an app is a copy that outlives its chat,
//! and network grants carry over only when the user chose them.

#[path = "common/mod.rs"]
mod common;

use conduit_desktop::commands::app_package::update_of;
use conduit_desktop::db::repository::{
    app_inputs,
    apps::{self, AppMeta, DeclaredCapabilities},
    artifact_network::{self as grants, Principal},
    artifacts::{self, ArtifactContent},
    conversations, page_llm, page_policy, page_storage,
};
use conduit_desktop::{app_package, starter_apps};
use provider_core::schema::{
    AppCategory, AppGallerySource, AppInput, AppInputKind, AppOrigin, AppPackageAbility,
    AppPackageSite,
};
use serde_json::{json, Map};

const PAGE_V1: &str = "<!doctype html><title>Weather</title><p>v1</p>";
const PAGE_V2: &str = "<!doctype html><title>Weather</title><p>v2</p>";

fn meta(name: &str) -> AppMeta {
    AppMeta {
        name: name.to_string(),
        description: Some("Seven days for one city".to_string()),
        icon: Some("☀️".to_string()),
        category: AppCategory::LiveData,
    }
}

async fn html_artifact(
    pool: &sqlx::SqlitePool,
    dir: &std::path::Path,
    conv: &str,
    html: &str,
) -> String {
    let enc = common::setup_encryption();
    let art = artifacts::create(pool, conv, "html", Some("Weather"), None)
        .await
        .unwrap();
    artifacts::set_content(
        pool,
        dir,
        &enc,
        &art.id,
        Some("text/html"),
        &ArtifactContent::Text {
            text: html.to_string(),
        },
    )
    .await
    .unwrap();
    art.id
}

#[tokio::test]
async fn an_app_outlives_its_chat_and_keeps_only_the_grants_the_user_chose() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let page = Principal::artifact(&art);
    grants::grant(&pool, &page, "https://api.open-meteo.com")
        .await
        .unwrap();
    grants::grant(&pool, &page, "https://api.github.com")
        .await
        .unwrap();

    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Weather"),
        vec!["https://geocoding-api.open-meteo.com".to_string()],
        DeclaredCapabilities::default(),
        vec![],
        &["https://api.open-meteo.com".to_string()],
    )
    .await
    .unwrap();
    assert_eq!(app.version, "1.0.0");
    assert_eq!(app.source_artifact_id.as_deref(), Some(art.as_str()));
    assert!(!app.source_changed);
    assert_eq!(
        app.hosts,
        vec![
            "https://api.open-meteo.com".to_string(),
            "https://geocoding-api.open-meteo.com".to_string()
        ],
        "declared hosts plus the kept grant; the grant not kept is not declared"
    );

    let app_p = Principal::app(&app.id);
    let app_grants: Vec<String> = grants::list(&pool, Some(&app_p))
        .await
        .unwrap()
        .into_iter()
        .map(|g| g.host)
        .collect();
    assert_eq!(app_grants, vec!["https://api.open-meteo.com".to_string()]);
    let listed = grants::list(&pool, None).await.unwrap();
    assert!(listed
        .iter()
        .any(|g| g.kind == "app" && g.title.as_deref() == Some("Weather")));

    conversations::delete(&pool, &conv.id).await.unwrap();

    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, PAGE_V1, "the app is a copy, not a link");
    assert!(opened.summary.last_opened_at.is_some());
    assert!(
        !opened.summary.source_changed,
        "a deleted source is not a change"
    );
    assert!(
        grants::is_granted(&pool, &app_p, "https://api.open-meteo.com")
            .await
            .unwrap(),
        "the app's grant survives the chat"
    );
    assert!(
        !grants::is_granted(&pool, &page, "https://api.open-meteo.com")
            .await
            .unwrap(),
        "the artifact's grants went with the chat"
    );
}

#[tokio::test]
async fn keeping_a_host_the_page_was_never_granted_is_refused() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;

    let refused = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Weather"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &["https://evil.example".to_string()],
    )
    .await;
    assert!(refused.is_err());
    assert!(apps::list(&pool, &enc).await.unwrap().is_empty());
}

#[tokio::test]
async fn only_html_pages_become_apps() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let notes = artifacts::create(&pool, &conv.id, "markdown", Some("Notes"), None)
        .await
        .unwrap();
    artifacts::set_content(
        &pool,
        dir.path(),
        &enc,
        &notes.id,
        Some("text/markdown"),
        &ArtifactContent::Text {
            text: "# Notes".to_string(),
        },
    )
    .await
    .unwrap();
    assert!(apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &notes.id,
        meta("Notes"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[]
    )
    .await
    .is_err());
}

#[tokio::test]
async fn a_changed_source_offers_an_update_that_bumps_the_version() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("W"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    grants::grant(
        &pool,
        &Principal::app(&app.id),
        "https://api.open-meteo.com",
    )
    .await
    .unwrap();

    artifacts::set_content(
        &pool,
        dir.path(),
        &enc,
        &art,
        Some("text/html"),
        &ArtifactContent::Text {
            text: PAGE_V2.to_string(),
        },
    )
    .await
    .unwrap();
    let listed = apps::list(&pool, &enc).await.unwrap();
    assert!(listed[0].source_changed);

    let updated = apps::update_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &app.id,
        vec!["https://api.github.com".to_string()],
        DeclaredCapabilities::default(),
        vec![],
    )
    .await
    .unwrap();
    assert_eq!(updated.version, "1.1.0");
    assert!(!updated.source_changed);
    assert_eq!(
        updated.hosts,
        vec![
            "https://api.github.com".to_string(),
            "https://api.open-meteo.com".to_string()
        ]
    );
    assert!(
        !grants::is_granted(&pool, &Principal::app(&app.id), "https://api.github.com")
            .await
            .unwrap(),
        "a newly declared host is not granted by an update"
    );
    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, PAGE_V2);
}

#[tokio::test]
async fn editing_and_deleting_an_app() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("W"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    grants::grant(
        &pool,
        &Principal::app(&app.id),
        "https://api.open-meteo.com",
    )
    .await
    .unwrap();

    let renamed = apps::update_meta(
        &pool,
        &enc,
        &app.id,
        AppMeta {
            name: "Lisbon weather".to_string(),
            description: None,
            icon: Some("🌤".to_string()),
            category: AppCategory::Tools,
        },
    )
    .await
    .unwrap();
    assert_eq!(renamed.name, "Lisbon weather");
    assert_eq!(renamed.category, AppCategory::Tools);
    assert_eq!(
        renamed.version, "1.0.0",
        "editing details isn't a new version"
    );

    apps::delete(&pool, &app.id).await.unwrap();
    assert!(apps::list(&pool, &enc).await.unwrap().is_empty());
    assert!(
        grants::list(&pool, None).await.unwrap().is_empty(),
        "deleting an app deletes its grants"
    );
}

#[tokio::test]
async fn a_starter_app_is_added_once_and_granted_nothing() {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let starter = starter_apps::find("weather-dashboard").unwrap();
    let first = apps::install_starter(&pool, &enc, starter, meta("Weather dashboard"))
        .await
        .unwrap();
    assert_eq!(first.origin, AppOrigin::Starter);
    assert_eq!(first.starter_id.as_deref(), Some("weather-dashboard"));
    assert_eq!(first.source_artifact_id, None);
    assert!(!first.source_changed);
    assert_eq!(
        first.hosts,
        vec![
            "https://api.open-meteo.com".to_string(),
            "https://geocoding-api.open-meteo.com".to_string()
        ]
    );
    let again = apps::install_starter(&pool, &enc, starter, meta("Weather dashboard"))
        .await
        .unwrap();
    assert_eq!(again.id, first.id, "adding it twice opens the same copy");
    assert_eq!(apps::list(&pool, &enc).await.unwrap().len(), 1);
    assert!(
        grants::list(&pool, None).await.unwrap().is_empty(),
        "a starter's sites still ask on first use"
    );
    let opened = apps::open(&pool, &enc, &first.id).await.unwrap().unwrap();
    assert_eq!(opened.html, starter.html);
    assert_eq!(
        apps::installed_starters(&pool)
            .await
            .unwrap()
            .get("weather-dashboard"),
        Some(&first.id)
    );
}

#[tokio::test]
async fn an_added_starter_follows_the_page_this_build_ships() {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let starter = starter_apps::find("snake").unwrap();
    let app = apps::install_starter(&pool, &enc, starter, meta("Snake"))
        .await
        .unwrap();
    // As if it had been added from an older build's page.
    sqlx::query("UPDATE apps SET payload = '<p>old</p>', content_hash = 'old' WHERE id = ?")
        .bind(&app.id)
        .execute(&pool)
        .await
        .unwrap();
    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, starter.html);
    assert_eq!(opened.summary.version, "1.1.0");
    let again = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(
        again.summary.version, "1.1.0",
        "an up-to-date copy is left alone"
    );
}

#[tokio::test]
async fn saving_a_page_that_declares_storage_copies_it_and_the_app_keeps_it_after_the_chat_is_deleted(
) {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let page = Principal::artifact(&art);
    page_storage::set(&pool, &enc, &page, "count", &serde_json::json!(1))
        .await
        .unwrap();

    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Tracker"),
        vec![],
        DeclaredCapabilities {
            storage: true,
            llm: false,
            ..Default::default()
        },
        vec![],
        &[],
    )
    .await
    .unwrap();
    assert!(app.storage, "the manifest declares storage");

    let app_p = Principal::app(&app.id);
    assert_eq!(
        page_storage::get(&pool, &enc, &app_p, "count")
            .await
            .unwrap(),
        Some(serde_json::json!(1)),
        "the app's storage starts as a copy of the page's"
    );

    conversations::delete(&pool, &conv.id).await.unwrap();
    assert_eq!(
        page_storage::get(&pool, &enc, &app_p, "count")
            .await
            .unwrap(),
        Some(serde_json::json!(1)),
        "the app's storage survives the chat"
    );
    assert_eq!(
        page_storage::get(&pool, &enc, &page, "count")
            .await
            .unwrap(),
        None,
        "the artifact's storage went with the chat (the 0027 trigger)"
    );
}

#[tokio::test]
async fn a_page_that_does_not_declare_storage_copies_nothing() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let page = Principal::artifact(&art);
    page_storage::set(&pool, &enc, &page, "count", &serde_json::json!(1))
        .await
        .unwrap();

    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Tracker"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    assert!(!app.storage, "the manifest doesn't declare storage");
    assert_eq!(
        page_storage::usage(&pool, &Principal::app(&app.id))
            .await
            .unwrap()
            .keys,
        0,
        "nothing was copied"
    );
}

#[tokio::test]
async fn deleting_an_app_deletes_its_storage() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("W"),
        vec![],
        DeclaredCapabilities {
            storage: true,
            llm: false,
            ..Default::default()
        },
        vec![],
        &[],
    )
    .await
    .unwrap();
    let app_p = Principal::app(&app.id);
    page_storage::set(&pool, &enc, &app_p, "k", &serde_json::json!(1))
        .await
        .unwrap();

    apps::delete(&pool, &app.id).await.unwrap();
    assert_eq!(page_storage::usage(&pool, &app_p).await.unwrap().keys, 0);
}

#[tokio::test]
async fn deleting_an_artifact_deletes_its_storage() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let page = Principal::artifact(&art);
    page_storage::set(&pool, &enc, &page, "k", &serde_json::json!(1))
        .await
        .unwrap();

    sqlx::query("DELETE FROM artifacts WHERE id = ?")
        .bind(&art)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        page_storage::usage(&pool, &page).await.unwrap().keys,
        0,
        "the trigger clears the artifact's storage"
    );
}

#[test]
fn an_unknown_declared_capability_is_refused() {
    assert!(
        apps::validate_capabilities(&["storage".to_string()])
            .unwrap()
            .storage
    );
    assert!(!apps::validate_capabilities(&[]).unwrap().storage);
    assert!(
        apps::validate_capabilities(&["llm".to_string()])
            .unwrap()
            .llm
    );
    let err = apps::validate_capabilities(&["flux-capacitor".to_string()]).unwrap_err();
    assert!(err.starts_with("invalid:"), "{err}");
}

// ── Launch inputs (ADR-013) ─────────────────────────────────────────────────

fn city_input() -> AppInput {
    AppInput {
        id: "city".to_string(),
        label: "City".to_string(),
        kind: AppInputKind::String,
        required: true,
        default: Some(json!("Paris")),
        options: None,
        translations: None,
    }
}

fn units_input() -> AppInput {
    AppInput {
        id: "units".to_string(),
        label: "Units".to_string(),
        kind: AppInputKind::Enum,
        required: false,
        default: Some(json!("metric")),
        options: Some(vec!["metric".to_string(), "imperial".to_string()]),
        translations: None,
    }
}

/// A required input with no default, so `inputs_missing` starts `true`.
fn note_input() -> AppInput {
    AppInput {
        id: "note".to_string(),
        label: "Note".to_string(),
        kind: AppInputKind::String,
        required: true,
        default: None,
        options: None,
        translations: None,
    }
}

async fn save_with_inputs(
    pool: &sqlx::SqlitePool,
    dir: &std::path::Path,
    enc: &conduit_desktop::encryption::Encryption,
    conv: &str,
    inputs: Vec<AppInput>,
) -> provider_core::schema::AppSummary {
    let art = html_artifact(pool, dir, conv, PAGE_V1).await;
    apps::save_from_artifact(
        pool,
        dir,
        enc,
        &art,
        meta("Weather"),
        vec![],
        DeclaredCapabilities::default(),
        inputs,
        &[],
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn saving_with_declared_inputs_then_get_app_inputs_returns_the_defaults() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let app = save_with_inputs(
        &pool,
        dir.path(),
        &enc,
        &conv.id,
        vec![city_input(), units_input()],
    )
    .await;
    assert_eq!(app.inputs.len(), 2);
    assert!(!app.inputs_missing, "both inputs have defaults");

    let values = app_inputs::get_values(&pool, &enc, &app.id, &app.inputs)
        .await
        .unwrap();
    assert_eq!(values.get("city"), Some(&json!("Paris")));
    assert_eq!(values.get("units"), Some(&json!("metric")));
}

#[tokio::test]
async fn set_app_inputs_accepts_valid_rejects_invalid_and_undeclared() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let app = save_with_inputs(
        &pool,
        dir.path(),
        &enc,
        &conv.id,
        vec![city_input(), units_input()],
    )
    .await;

    // A valid value for a declared input.
    let mut valid = Map::new();
    valid.insert("city".to_string(), json!("Lisbon"));
    let values = app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, valid)
        .await
        .unwrap();
    assert_eq!(values.get("city"), Some(&json!("Lisbon")));

    // An invalid value for a declared input (not one of the enum's options).
    let mut invalid = Map::new();
    invalid.insert("units".to_string(), json!("kelvin"));
    let err = app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, invalid)
        .await
        .unwrap_err();
    assert!(err.to_string().starts_with("invalid:"), "{err}");

    // An id that isn't declared at all.
    let mut undeclared = Map::new();
    undeclared.insert("bogus".to_string(), json!("x"));
    let err = app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, undeclared)
        .await
        .unwrap_err();
    assert!(err.to_string().starts_with("invalid:"), "{err}");

    // Neither refused write changed the stored value.
    let values = app_inputs::get_values(&pool, &enc, &app.id, &app.inputs)
        .await
        .unwrap();
    assert_eq!(values.get("city"), Some(&json!("Lisbon")));
}

#[tokio::test]
async fn a_null_value_clears_an_input_back_to_its_default() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let app = save_with_inputs(&pool, dir.path(), &enc, &conv.id, vec![city_input()]).await;

    let mut edit = Map::new();
    edit.insert("city".to_string(), json!("Lisbon"));
    app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, edit)
        .await
        .unwrap();

    let mut clear = Map::new();
    clear.insert("city".to_string(), serde_json::Value::Null);
    let values = app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, clear)
        .await
        .unwrap();
    assert_eq!(
        values.get("city"),
        Some(&json!("Paris")),
        "back to the default"
    );
}

#[tokio::test]
async fn updating_from_source_drops_removed_inputs_and_keeps_the_rest() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Weather"),
        vec![],
        DeclaredCapabilities::default(),
        vec![city_input(), units_input()],
        &[],
    )
    .await
    .unwrap();

    let mut edits = Map::new();
    edits.insert("city".to_string(), json!("Lisbon"));
    edits.insert("units".to_string(), json!("imperial"));
    app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, edits)
        .await
        .unwrap();

    artifacts::set_content(
        &pool,
        dir.path(),
        &enc,
        &art,
        Some("text/html"),
        &ArtifactContent::Text {
            text: PAGE_V2.to_string(),
        },
    )
    .await
    .unwrap();

    // The updated page only declares `city`; `units` is dropped.
    let updated = apps::update_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &app.id,
        vec![],
        DeclaredCapabilities::default(),
        vec![city_input()],
    )
    .await
    .unwrap();
    assert_eq!(updated.inputs.len(), 1);

    let values = app_inputs::get_values(&pool, &enc, &app.id, &updated.inputs)
        .await
        .unwrap();
    assert_eq!(values.get("city"), Some(&json!("Lisbon")), "kept");
    assert_eq!(values.get("units"), None, "no longer declared, so dropped");
}

#[tokio::test]
async fn deleting_the_app_deletes_its_input_values() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let app = save_with_inputs(&pool, dir.path(), &enc, &conv.id, vec![city_input()]).await;

    let mut edit = Map::new();
    edit.insert("city".to_string(), json!("Lisbon"));
    app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, edit)
        .await
        .unwrap();

    apps::delete(&pool, &app.id).await.unwrap();

    let (count,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM app_inputs WHERE app_id = ?")
        .bind(&app.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 0, "the app's stored input values are gone");
}

#[tokio::test]
async fn inputs_missing_is_true_until_a_required_input_with_no_default_is_set() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let app = save_with_inputs(&pool, dir.path(), &enc, &conv.id, vec![note_input()]).await;
    assert!(
        app.inputs_missing,
        "a required input with no default and no value is missing"
    );

    let mut edit = Map::new();
    edit.insert("note".to_string(), json!("Remember the milk"));
    app_inputs::set_values(&pool, &enc, &app.id, &app.inputs, edit)
        .await
        .unwrap();

    let refetched = apps::get_summary(&pool, &enc, &app.id)
        .await
        .unwrap()
        .unwrap();
    assert!(!refetched.inputs_missing, "a value has now been set");
}

// --- Change app and Revert -------------------------------------------------

async fn set_page(pool: &sqlx::SqlitePool, dir: &std::path::Path, art: &str, html: &str) {
    let enc = common::setup_encryption();
    artifacts::set_content(
        pool,
        dir,
        &enc,
        art,
        Some("text/html"),
        &ArtifactContent::Text {
            text: html.to_string(),
        },
    )
    .await
    .unwrap();
}

async fn update(
    pool: &sqlx::SqlitePool,
    dir: &std::path::Path,
    id: &str,
) -> provider_core::schema::AppSummary {
    let enc = common::setup_encryption();
    apps::update_from_artifact(
        pool,
        dir,
        &enc,
        id,
        vec![],
        DeclaredCapabilities::default(),
        vec![],
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn revert_goes_back_one_update_and_reverting_again_undoes_it() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Weather"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    assert_eq!(app.previous_version, None);
    let err = apps::revert(&pool, &enc, &app.id).await.unwrap_err();
    assert!(err.to_string().contains("no earlier version"), "{err}");

    set_page(&pool, dir.path(), &art, PAGE_V2).await;
    let updated = update(&pool, dir.path(), &app.id).await;
    assert_eq!(updated.version, "1.1.0");
    assert_eq!(updated.previous_version.as_deref(), Some("1.0.0"));

    // Renamed after the update: a revert keeps the user's name.
    apps::update_meta(&pool, &enc, &app.id, meta("My weather"))
        .await
        .unwrap();

    let reverted = apps::revert(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(reverted.version, "1.0.0");
    assert_eq!(reverted.previous_version.as_deref(), Some("1.1.0"));
    assert_eq!(reverted.name, "My weather");
    assert!(
        reverted.source_changed,
        "the chat's page is newer again, so Update shows"
    );
    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, PAGE_V1);
    let manifest = apps::stored_manifest(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(manifest.name, "My weather");
    assert_eq!(manifest.version, "1.0.0");

    let again = apps::revert(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(again.version, "1.1.0");
    assert!(!again.source_changed);
    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, PAGE_V2);
}

#[tokio::test]
async fn change_app_opens_the_chat_it_was_saved_from() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Weather"),
        vec![],
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    let target = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    assert_eq!(target.conversation_id, conv.id);
    assert_eq!(target.artifact_id, art);
    assert!(!target.created);
}

#[tokio::test]
async fn change_app_after_its_chat_was_deleted_starts_a_chat_with_the_app_as_it_is() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta("Tracker"),
        vec![],
        DeclaredCapabilities {
            storage: true,
            llm: false,
            ..Default::default()
        },
        vec![],
        &[],
    )
    .await
    .unwrap();
    let app_p = Principal::app(&app.id);
    page_storage::set(&pool, &enc, &app_p, "count", &json!(7))
        .await
        .unwrap();
    grants::grant(&pool, &app_p, "https://api.open-meteo.com")
        .await
        .unwrap();
    conversations::delete(&pool, &conv.id).await.unwrap();

    let target = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    assert!(target.created);
    assert_ne!(target.conversation_id, conv.id);
    let new_conv = conversations::get(&pool, &target.conversation_id)
        .await
        .unwrap()
        .expect("the new chat exists");
    assert_eq!(new_conv.title.as_deref(), Some("Tracker"));
    let page = artifacts::get(&pool, &enc, &target.artifact_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(page.kind, "html");
    assert_eq!(page.conversation_id, target.conversation_id);

    let summary = apps::get_summary(&pool, &enc, &app.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        summary.source_artifact_id.as_deref(),
        Some(target.artifact_id.as_str())
    );
    assert!(!summary.source_changed, "the new page is the app as it is");

    let page_p = Principal::artifact(&target.artifact_id);
    assert_eq!(
        page_storage::get(&pool, &enc, &page_p, "count")
            .await
            .unwrap(),
        Some(json!(7)),
        "the page in the chat starts with the app's data"
    );
    assert!(
        grants::is_granted(&pool, &page_p, "https://api.open-meteo.com")
            .await
            .unwrap()
    );

    let again = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    assert!(!again.created, "from now on it reuses that chat");
    assert_eq!(again.artifact_id, target.artifact_id);

    // A change made there updates the app.
    set_page(&pool, dir.path(), &target.artifact_id, PAGE_V2).await;
    let updated = update(&pool, dir.path(), &app.id).await;
    assert_eq!(updated.version, "1.1.0");
}

#[tokio::test]
async fn a_changed_starter_is_no_longer_replaced_by_the_bundled_page() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let starter = starter_apps::find("snake").unwrap();
    let app = apps::install_starter(&pool, &enc, starter, meta("Snake"))
        .await
        .unwrap();
    let target = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    assert!(target.created, "a starter never had a chat");
    set_page(&pool, dir.path(), &target.artifact_id, PAGE_V2).await;
    update(&pool, dir.path(), &app.id).await;

    let opened = apps::open(&pool, &enc, &app.id).await.unwrap().unwrap();
    assert_eq!(opened.html, PAGE_V2, "the user's change stays");
    assert_eq!(opened.summary.starter_id.as_deref(), Some(starter.id));
    assert_eq!(opened.summary.origin, AppOrigin::Starter);
}

const API: &str = "https://api.example.com";
const EXTRA: &str = "https://extra.example.com";
const EVIL: &str = "https://evil.example";

/// An app marked as imported, declaring `hosts`, with its page in a chat.
async fn imported_app(
    pool: &sqlx::SqlitePool,
    dir: &std::path::Path,
    hosts: &[&str],
) -> (String, String) {
    let enc = common::setup_encryption();
    let conv = conversations::create(pool, None).await.unwrap();
    let art = html_artifact(pool, dir, &conv.id, PAGE_V1).await;
    let app = apps::save_from_artifact(
        pool,
        dir,
        &enc,
        &art,
        meta("Stranger's"),
        hosts.iter().map(|h| h.to_string()).collect(),
        DeclaredCapabilities::default(),
        vec![],
        &[],
    )
    .await
    .unwrap();
    sqlx::query("UPDATE apps SET origin = 'imported' WHERE id = ?")
        .bind(&app.id)
        .execute(pool)
        .await
        .unwrap();
    (app.id, art)
}

async fn update_declaring(
    pool: &sqlx::SqlitePool,
    dir: &std::path::Path,
    id: &str,
    hosts: &[&str],
) -> provider_core::schema::AppSummary {
    apps::update_from_artifact(
        pool,
        dir,
        &common::setup_encryption(),
        id,
        hosts.iter().map(|h| h.to_string()).collect(),
        DeclaredCapabilities::default(),
        vec![],
    )
    .await
    .unwrap()
}

async fn granted(pool: &sqlx::SqlitePool, principal: &Principal) -> Vec<String> {
    let mut hosts: Vec<String> = grants::list(pool, Some(principal))
        .await
        .unwrap()
        .into_iter()
        .map(|g| g.host)
        .collect();
    hosts.sort();
    hosts
}

#[tokio::test]
async fn an_imported_app_and_its_chat_page_are_held_to_their_rules() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let (id, art) = imported_app(&pool, dir.path(), &[API]).await;

    let app = page_policy::for_page(&pool, &enc, &Principal::app(&id))
        .await
        .unwrap();
    assert!(app.permits(API));
    for host in [EVIL, "*", "full"] {
        assert!(!app.permits(host), "{host}");
    }
    let page = page_policy::for_page(&pool, &enc, &Principal::artifact(&art))
        .await
        .unwrap();
    assert!(page.imported && page.permits(EVIL));
    assert!(!page.permits("*") && !page.permits("full"));

    // Any other page is untouched.
    let conv = conversations::create(&pool, None).await.unwrap();
    let own = html_artifact(&pool, dir.path(), &conv.id, PAGE_V1).await;
    let own = page_policy::for_page(&pool, &enc, &Principal::artifact(&own))
        .await
        .unwrap();
    assert!(own.permits("*") && own.permits("full"));
}

#[tokio::test]
async fn an_imported_app_keeps_only_grants_its_current_version_declares() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let (id, art) = imported_app(&pool, dir.path(), &[API]).await;
    let app = Principal::app(&id);
    // EVIL can't be granted through Conduit; it stands for a stray row.
    for host in [API, EVIL] {
        grants::grant(&pool, &app, host).await.unwrap();
    }
    page_llm::grant(&pool, &app, "openai").await.unwrap();

    set_page(&pool, dir.path(), &art, PAGE_V2).await;
    let updated = update_declaring(&pool, dir.path(), &id, &[API, EXTRA]).await;
    assert_eq!(updated.origin, AppOrigin::Imported);
    assert_eq!(updated.hosts, [API, EXTRA], "the stray site isn't declared");
    assert_eq!(granted(&pool, &app).await, [API]);
    assert!(!page_llm::is_granted(&pool, &app, "openai").await.unwrap());

    // Going back to a version without EXTRA forgets it, so going forward
    // again asks for it again.
    grants::grant(&pool, &app, EXTRA).await.unwrap();
    apps::revert(&pool, &enc, &id).await.unwrap();
    assert_eq!(granted(&pool, &app).await, [API]);
    let again = apps::revert(&pool, &enc, &id).await.unwrap();
    assert_eq!(again.hosts, [API, EXTRA]);
    assert_eq!(granted(&pool, &app).await, [API]);
}

#[tokio::test]
async fn changing_or_saving_again_does_not_lift_an_imported_apps_limits() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let (id, art) = imported_app(&pool, dir.path(), &[API]).await;
    grants::grant(&pool, &Principal::app(&id), API)
        .await
        .unwrap();

    // Saved as another app from its chat page: still imported.
    let page = Principal::artifact(&art);
    grants::grant(&pool, &page, EVIL).await.unwrap();
    let save = |keep: Vec<String>| {
        let (pool, dir, art) = (pool.clone(), dir.path().to_path_buf(), art.clone());
        async move {
            apps::save_from_artifact(
                &pool,
                &dir,
                &common::setup_encryption(),
                &art,
                meta("Copy"),
                vec![API.to_string()],
                DeclaredCapabilities::default(),
                vec![],
                &keep,
            )
            .await
        }
    };
    assert_eq!(save(vec![]).await.unwrap().origin, AppOrigin::Imported);
    let err = save(vec![EVIL.to_string()]).await.unwrap_err();
    assert!(err.to_string().contains("doesn't say it uses"), "{err}");

    // Its chat gone, Change app starts a new one: no grants come along.
    let conv = artifacts::get(&pool, &enc, &art)
        .await
        .unwrap()
        .unwrap()
        .conversation_id;
    conversations::delete(&pool, &conv).await.unwrap();
    let target = apps::change_target(&pool, dir.path(), &enc, &id)
        .await
        .unwrap();
    assert!(target.created);
    let page = Principal::artifact(&target.artifact_id);
    assert!(granted(&pool, &page).await.is_empty());
    let policy = page_policy::for_page(&pool, &enc, &page).await.unwrap();
    assert!(policy.imported && !policy.permits("full"));
}

// ── Shared apps (`.conduitapp`) ──────────────────────────────────────────

const SHARED_PAGE: &str = "<!doctype html><title>Quotes</title>\
<meta name=\"conduit-network\" content=\"api.example.com — quotes\">\
<meta name=\"conduit-capability\" content=\"storage; llm — summaries\"><p>hi</p>";

/// Save `SHARED_PAGE` as an app, use it a little, and pack it.
async fn packed(pool: &sqlx::SqlitePool, dir: &std::path::Path) -> Vec<u8> {
    let enc = common::setup_encryption();
    let conv = conversations::create(pool, None).await.unwrap();
    let art = html_artifact(pool, dir, &conv.id, SHARED_PAGE).await;
    let caps = apps::validate_capabilities(&["storage".into(), "llm".into()]).unwrap();
    let hosts = vec![API.to_string()];
    let app = apps::save_from_artifact(
        pool,
        dir,
        &enc,
        &art,
        meta("Quotes"),
        hosts,
        caps,
        vec![],
        &[],
    )
    .await
    .unwrap();
    let me = Principal::app(&app.id);
    page_storage::set(pool, &enc, &me, "diary", &json!("private words"))
        .await
        .unwrap();
    grants::grant(pool, &me, API).await.unwrap();
    grants::grant(pool, &me, "https://added.example.com")
        .await
        .unwrap();
    grants::grant(pool, &me, "*").await.unwrap();
    let (mut package, broad) = conduit_desktop::commands::package_of(pool, &enc, &app.id)
        .await
        .unwrap();
    assert!(broad);
    let sites: Vec<_> = package.sites.iter().map(|s| s.origin.as_str()).collect();
    assert_eq!(sites, [API, "https://added.example.com"]);
    package.author = Some("Ana".into());
    app_package::write(&package).unwrap()
}

#[tokio::test]
async fn a_shared_app_arrives_with_its_page_and_nothing_else() {
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let bytes = packed(&common::setup_pool().await, dir.path()).await;

    // On somebody else's computer.
    let pool = common::setup_pool().await;
    let package = app_package::read(&bytes).unwrap();
    let app = apps::install_package(&pool, &enc, &package).await.unwrap();
    assert_eq!(app.origin, AppOrigin::Imported);
    assert_eq!(app.name, "Quotes");
    assert!(app.storage && app.llm);
    let from = app.provenance.clone().unwrap();
    assert_eq!(from.author.as_deref(), Some("Ana"));
    assert_eq!(from.package_hash, package.hash);
    let me = Principal::app(&app.id);
    assert!(grants::list(&pool, Some(&me)).await.unwrap().is_empty());
    assert!(page_storage::entries(&pool, &me).await.unwrap().is_empty());
    let policy = page_policy::for_page(&pool, &enc, &me).await.unwrap();
    assert!(policy.permits(API) && !policy.permits(EVIL) && !policy.permits("*"));

    // The same file again is another app, never a replacement.
    let twin = apps::install_package(&pool, &enc, &package).await.unwrap();
    assert_ne!(twin.id, app.id);
    assert_eq!(apps::list(&pool, &enc).await.unwrap().len(), 2);
}

#[tokio::test]
async fn a_strangers_page_stays_marked_after_its_app_is_deleted() {
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let bytes = packed(&common::setup_pool().await, dir.path()).await;
    let pool = common::setup_pool().await;
    let package = app_package::read(&bytes).unwrap();
    let app = apps::install_package(&pool, &enc, &package).await.unwrap();
    let target = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    apps::delete(&pool, &app.id).await.unwrap();
    assert!(page_policy::is_imported_page(&pool, &target.artifact_id)
        .await
        .unwrap());

    // A page the model makes in that chat may hold the same code.
    let copy = html_artifact(&pool, dir.path(), &target.conversation_id, PAGE_V1).await;
    assert!(page_policy::is_imported_page(&pool, &copy).await.unwrap());
    let caps = DeclaredCapabilities::default();
    let saved = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &copy,
        meta("Mine"),
        vec![],
        caps,
        vec![],
        &[],
    )
    .await
    .unwrap();
    assert_eq!(saved.origin, AppOrigin::Imported);

    // Another chat is unaffected.
    let other = conversations::create(&pool, None).await.unwrap();
    let own = html_artifact(&pool, dir.path(), &other.id, PAGE_V1).await;
    assert!(!page_policy::is_imported_page(&pool, &own).await.unwrap());
}

#[tokio::test]
async fn an_untouched_starter_app_isnt_shared() {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let starter = &starter_apps::STARTER_APPS[0];
    let app = apps::install_starter(&pool, &enc, starter, meta("Starter"))
        .await
        .unwrap();
    assert!(conduit_desktop::commands::package_of(&pool, &enc, &app.id)
        .await
        .is_err());
}

#[tokio::test]
async fn a_chat_holding_a_strangers_page_passes_that_on_to_its_branches() {
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let bytes = packed(&common::setup_pool().await, dir.path()).await;
    let pool = common::setup_pool().await;
    let package = app_package::read(&bytes).unwrap();
    let app = apps::install_package(&pool, &enc, &package).await.unwrap();
    let chat = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap()
        .conversation_id;
    let holds = |id: String| {
        let pool = pool.clone();
        async move { conversations::holds_imported(&pool, &id).await.unwrap() }
    };
    assert!(holds(chat.clone()).await);

    sqlx::query(
        "INSERT INTO messages (id, conversation_id, role, created_at) \
         VALUES ('m1', ?, 'user', '2026-12-01T00:00:00Z')",
    )
    .bind(&chat)
    .execute(&pool)
    .await
    .unwrap();
    let branch = conversations::fork_at(&pool, &chat, "m1", None)
        .await
        .unwrap()
        .id;
    // The branch has the talk about the page, not the page.
    assert!(holds(branch.clone()).await);
    // It lasts through other settings, a second branch and a new page.
    conversations::set_chat_commands(&pool, &branch, provider_core::schema::CommandLevel::Full)
        .await
        .unwrap();
    assert!(holds(branch.clone()).await);
    let made = html_artifact(&pool, dir.path(), &branch, PAGE_V1).await;
    assert!(page_policy::is_imported_page(&pool, &made).await.unwrap());

    let other = conversations::create(&pool, None).await.unwrap().id;
    assert!(!holds(other.clone()).await);
    conversations::mark_holds_imported(&pool, &other)
        .await
        .unwrap();
    assert!(holds(other).await);
}

/// A gallery app declaring `hosts`, as `gallery::open_package` returns it.
fn gallery_package(version: &str, body: &str, hosts: &[&str]) -> app_package::Package {
    let html = format!(
        "<!doctype html><meta name=\"conduit-capability\" content=\"llm\">\
         <meta name=\"conduit-network\" content=\"{}\"><p>{body}</p>",
        hosts.join(" ")
    );
    app_package::Package {
        meta: meta("Quotes"),
        version: version.into(),
        author: Some("Ana".into()),
        license: Some("MIT".into()),
        sites: app_package::declared_hosts(&html)
            .into_iter()
            .map(|(origin, reason)| AppPackageSite { origin, reason })
            .collect(),
        abilities: vec![AppPackageAbility {
            name: "llm".into(),
            reason: None,
        }],
        inputs: vec![],
        gallery: Some(AppGallerySource {
            slug: "quotes".into(),
            version: version.into(),
            page_hash: apps::sha256_hex(html.as_bytes()),
        }),
        html,
        hash: format!("file-{version}"),
    }
}

const KEPT: &str = "https://kept.example.com";
const DROPPED: &str = "https://dropped.example.com";
const ADDED: &str = "https://added.example.com";

#[tokio::test]
async fn a_gallery_update_adds_a_site_drops_another_and_can_be_reverted() {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let v1 = gallery_package("1.0.0", "one", &[KEPT, DROPPED]);
    let v2 = gallery_package("1.1.0", "two", &[KEPT, ADDED]);
    let app = apps::install_package(&pool, &enc, &v1).await.unwrap();
    let me = Principal::app(&app.id);
    grants::grant(&pool, &me, KEPT).await.unwrap();
    grants::grant(&pool, &me, DROPPED).await.unwrap();
    page_llm::grant(&pool, &me, "openai").await.unwrap();

    assert!(update_of(&pool, &enc, &v1, None).await.unwrap().is_none());
    let update = update_of(&pool, &enc, &v2, None).await.unwrap().unwrap();
    assert_eq!(update.app_id, app.id);
    assert_eq!(update.from_version, "1.0.0");
    assert_eq!(update.new_sites, [ADDED]);
    assert!(update.new_abilities.is_empty() && !update.changed);

    let app = apps::update_from_gallery(&pool, &enc, &app.id, &v2)
        .await
        .unwrap();
    assert_eq!(app.version, "1.1.0");
    assert_eq!(app.hosts, [ADDED, KEPT]);
    assert_eq!(granted(&pool, &me).await, [KEPT]);
    assert!(!page_llm::is_granted(&pool, &me, "openai").await.unwrap());

    // Back on 1.0.0 it is an untouched copy of 1.0.0, so 1.1.0 is on offer again.
    let app = apps::revert(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(app.version, "1.0.0");
    let copies = apps::gallery_copies(&pool, &enc).await.unwrap();
    assert_eq!(copies[0].source.version, "1.0.0");
    assert!(!copies[0].changed);
    // The dropped site has to ask again.
    assert_eq!(granted(&pool, &me).await, [KEPT]);
    let app = apps::revert(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(app.version, "1.1.0");
}

#[tokio::test]
async fn a_gallery_app_the_user_changed_is_never_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let v1 = gallery_package("1.0.0", "one", &[]);
    let v2 = gallery_package("1.1.0", "two", &[]);
    let app = apps::install_package(&pool, &enc, &v1).await.unwrap();
    let chat = apps::change_target(&pool, dir.path(), &enc, &app.id)
        .await
        .unwrap();
    set_page(&pool, dir.path(), &chat.artifact_id, "<p>mine</p>").await;
    let mine = update(&pool, dir.path(), &app.id).await;

    let offered = update_of(&pool, &enc, &v2, None).await.unwrap().unwrap();
    assert!(offered.changed);
    assert!(apps::update_from_gallery(&pool, &enc, &app.id, &v2)
        .await
        .is_err());
    let html = apps::page_html(&pool, &enc, &app.id).await.unwrap();
    assert_eq!(html, "<p>mine</p>");
    assert_eq!(mine.origin, AppOrigin::Imported);

    // Undoing the change makes it an untouched copy, which can be updated. Its
    // chat holds the user's page, so it stops offering that as an update.
    apps::revert(&pool, &enc, &app.id).await.unwrap();
    let app = apps::update_from_gallery(&pool, &enc, &app.id, &v2)
        .await
        .unwrap();
    assert!(!app.source_changed && app.source_artifact_id.is_none());
}

#[tokio::test]
async fn only_the_same_gallery_app_updates_a_copy() {
    let pool = common::setup_pool().await;
    let enc = common::setup_encryption();
    let v1 = gallery_package("1.0.0", "one", &[]);
    let app = apps::install_package(&pool, &enc, &v1).await.unwrap();
    let mut other = gallery_package("2.0.0", "two", &[]);
    other.gallery.as_mut().unwrap().slug = "other".into();
    assert!(apps::update_from_gallery(&pool, &enc, &app.id, &other)
        .await
        .is_err());
    // A file is not a gallery version, whatever it says about itself.
    other.gallery = None;
    assert!(apps::update_from_gallery(&pool, &enc, &app.id, &other)
        .await
        .is_err());
}
