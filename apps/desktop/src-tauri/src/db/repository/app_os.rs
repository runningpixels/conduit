//! Operating-system permissions for saved apps (installable apps phase 3):
//! notifications, global shortcuts, always-on-top and a tray icon.
//!
//! Stored in `principal_grants` without a migration (an older build would
//! wipe the profile otherwise):
//! - **Allow** is `capability = "os.<name>"`, `target = <content_hash>` of the
//!   app's page when it was allowed. It covers that version only: an update
//!   changes the hash, so the app has to ask again. Earlier versions' rows are
//!   kept, so reverting to an allowed version needs no new answer.
//! - **Don't allow** is `capability = "os.<name>.deny"`, `target = ''`. It
//!   holds across versions until the user changes it.

use provider_core::schema::OsCapability;
pub use provider_core::schema::OsPermission;
use sqlx::SqlitePool;

use super::artifact_network::Principal;
use crate::{db::DbError, time::now_iso8601};

/// What the user chose in the prompt or in ⋯ → Permissions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsDecision {
    Allow,
    Deny,
    /// Forget both answers: the next use asks again.
    Reset,
}

fn allow_key(cap: OsCapability) -> String {
    format!("os.{}", cap.as_str())
}

fn deny_key(cap: OsCapability) -> String {
    format!("os.{}.deny", cap.as_str())
}

pub async fn permission(
    pool: &SqlitePool,
    app_id: &str,
    cap: OsCapability,
    content_hash: &str,
) -> Result<OsPermission, DbError> {
    let principal = Principal::app(app_id).key();
    let denied: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM principal_grants WHERE principal = ? AND capability = ? AND target = ''",
    )
    .bind(&principal)
    .bind(deny_key(cap))
    .fetch_optional(pool)
    .await?;
    if denied.is_some() {
        return Ok(OsPermission::Denied);
    }
    let allowed: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM principal_grants WHERE principal = ? AND capability = ? AND target = ?",
    )
    .bind(&principal)
    .bind(allow_key(cap))
    .bind(content_hash)
    .fetch_optional(pool)
    .await?;
    Ok(if allowed.is_some() {
        OsPermission::Allowed
    } else {
        OsPermission::Ask
    })
}

pub async fn decide(
    pool: &SqlitePool,
    app_id: &str,
    cap: OsCapability,
    content_hash: &str,
    decision: OsDecision,
) -> Result<(), DbError> {
    let principal = Principal::app(app_id).key();
    let mut tx = pool.begin().await?;
    match decision {
        OsDecision::Allow => {
            sqlx::query("DELETE FROM principal_grants WHERE principal = ? AND capability = ?")
                .bind(&principal)
                .bind(deny_key(cap))
                .execute(&mut *tx)
                .await?;
            sqlx::query(
                "INSERT INTO principal_grants (principal, capability, target, granted_at) \
                 VALUES (?, ?, ?, ?) ON CONFLICT(principal, capability, target) DO NOTHING",
            )
            .bind(&principal)
            .bind(allow_key(cap))
            .bind(content_hash)
            .bind(now_iso8601())
            .execute(&mut *tx)
            .await?;
        }
        OsDecision::Deny => {
            sqlx::query(
                "DELETE FROM principal_grants WHERE principal = ? AND capability IN (?, ?)",
            )
            .bind(&principal)
            .bind(allow_key(cap))
            .bind(deny_key(cap))
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO principal_grants (principal, capability, target, granted_at) \
                 VALUES (?, ?, '', ?)",
            )
            .bind(&principal)
            .bind(deny_key(cap))
            .bind(now_iso8601())
            .execute(&mut *tx)
            .await?;
        }
        OsDecision::Reset => {
            sqlx::query(
                "DELETE FROM principal_grants WHERE principal = ? AND capability IN (?, ?)",
            )
            .bind(&principal)
            .bind(allow_key(cap))
            .bind(deny_key(cap))
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}
