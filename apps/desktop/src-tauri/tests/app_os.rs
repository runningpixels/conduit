//! Saved apps' OS permissions (installable apps phase 3): Allow covers one
//! version, Don't allow sticks, and nothing needs a migration.

#[path = "common/mod.rs"]
mod common;

use conduit_desktop::db::repository::{
    app_os::{self, OsDecision, OsPermission},
    apps::{self, AppMeta, DeclaredCapabilities},
    artifacts::{self, ArtifactContent},
    conversations,
};
use provider_core::schema::{AppCategory, OsCapability};

const PAGE_V1: &str = "<!doctype html><title>Timer</title><p>v1</p>";
const PAGE_V2: &str = "<!doctype html><title>Timer</title><p>v2</p>";

fn meta() -> AppMeta {
    AppMeta {
        name: "Timer".to_string(),
        description: None,
        icon: None,
        category: AppCategory::Other,
    }
}

fn caps(names: &[&str]) -> DeclaredCapabilities {
    apps::validate_capabilities(&names.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        .expect("known capabilities")
}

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

#[test]
fn the_four_os_abilities_are_known_and_others_are_not() {
    let declared = caps(&["notify", "shortcut", "float", "tray", "storage"]);
    assert!(declared.storage);
    assert_eq!(declared.os.to_vec(), OsCapability::ALL.to_vec());
    assert!(apps::validate_capabilities(&["camera".to_string()]).is_err());
}

#[tokio::test]
async fn allow_covers_one_version_and_dont_allow_sticks() {
    let pool = common::setup_pool().await;
    let dir = tempfile::tempdir().unwrap();
    let enc = common::setup_encryption();
    let conv = conversations::create(&pool, None).await.unwrap();
    let art = artifacts::create(&pool, &conv.id, "html", Some("Timer"), None)
        .await
        .unwrap()
        .id;
    set_page(&pool, dir.path(), &art, PAGE_V1).await;
    let app = apps::save_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &art,
        meta(),
        vec![],
        caps(&["notify", "tray"]),
        vec![],
        &[],
    )
    .await
    .unwrap();

    let (v1, declared) = apps::os_context(&pool, &enc, &app.id)
        .await
        .unwrap()
        .expect("the app exists");
    assert!(declared.contains(OsCapability::Notify));
    assert!(declared.contains(OsCapability::Tray));
    assert!(!declared.contains(OsCapability::Shortcut));

    let notify = |hash: String| {
        let pool = pool.clone();
        let id = app.id.clone();
        async move {
            app_os::permission(&pool, &id, OsCapability::Notify, &hash)
                .await
                .unwrap()
        }
    };
    assert_eq!(notify(v1.clone()).await, OsPermission::Ask);
    app_os::decide(&pool, &app.id, OsCapability::Notify, &v1, OsDecision::Allow)
        .await
        .unwrap();
    assert_eq!(notify(v1.clone()).await, OsPermission::Allowed);

    // An update is a new version: it asks again, and keeps its declaration.
    set_page(&pool, dir.path(), &art, PAGE_V2).await;
    apps::update_from_artifact(
        &pool,
        dir.path(),
        &enc,
        &app.id,
        vec![],
        caps(&["notify", "tray"]),
        vec![],
    )
    .await
    .unwrap();
    let (v2, declared) = apps::os_context(&pool, &enc, &app.id)
        .await
        .unwrap()
        .unwrap();
    assert_ne!(v1, v2);
    assert!(declared.contains(OsCapability::Notify));
    assert_eq!(notify(v2.clone()).await, OsPermission::Ask);

    // Reverting to the allowed version needs no new answer.
    apps::revert(&pool, &enc, &app.id).await.unwrap();
    let (back, _) = apps::os_context(&pool, &enc, &app.id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(back, v1);
    assert_eq!(notify(back.clone()).await, OsPermission::Allowed);

    // Don't allow holds for every version until it is changed.
    app_os::decide(&pool, &app.id, OsCapability::Notify, &v1, OsDecision::Deny)
        .await
        .unwrap();
    assert_eq!(notify(v1.clone()).await, OsPermission::Denied);
    assert_eq!(notify(v2.clone()).await, OsPermission::Denied);

    // Reset forgets both answers; other abilities are untouched.
    app_os::decide(&pool, &app.id, OsCapability::Tray, &v1, OsDecision::Allow)
        .await
        .unwrap();
    app_os::decide(&pool, &app.id, OsCapability::Notify, &v1, OsDecision::Reset)
        .await
        .unwrap();
    assert_eq!(notify(v1.clone()).await, OsPermission::Ask);
    assert_eq!(
        app_os::permission(&pool, &app.id, OsCapability::Tray, &v1)
            .await
            .unwrap(),
        OsPermission::Allowed
    );

    // Deleting the app forgets everything.
    apps::delete(&pool, &app.id).await.unwrap();
    assert_eq!(
        app_os::permission(&pool, &app.id, OsCapability::Tray, &v1)
            .await
            .unwrap(),
        OsPermission::Ask
    );
    assert!(apps::os_context(&pool, &enc, &app.id)
        .await
        .unwrap()
        .is_none());
}
