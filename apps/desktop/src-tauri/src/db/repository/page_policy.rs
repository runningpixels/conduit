//! What a page may ask for, by where its code came from.
//!
//! A page the user's own model wrote, in a chat or saved as an app, may ask
//! for any site, for every site, and for full web access. An **imported** app
//! is a stranger's code, so it is held to what its install screen said:
//! - only the sites in its manifest can be asked for or reached;
//! - never every site, never full web access (it loads remote code nobody
//!   reviewed), whatever the Settings switch for every page says.
//!
//! The chat page an imported app is changed in holds the same code, so it gets
//! no every-site or full-access grant either. Its sites aren't limited to the
//! manifest: the user is there to change what the app does, and each new site
//! still asks.
//!
//! The renderer hides what a page can't ask for; the checks are here.

use std::collections::HashSet;

use sqlx::SqlitePool;

use super::{apps, artifact_network::Principal};
use crate::{artifact_network::reaches_any_site, db::DbError, encryption::Encryption};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PagePolicy {
    /// The page holds an imported app's code.
    pub imported: bool,
    /// The only sites it may be granted; `None` means any single site.
    pub sites: Option<Vec<String>>,
}

/// What a page can reach right now.
#[derive(Debug, Default)]
pub struct Reach {
    pub any_site: bool,
    pub sites: HashSet<String>,
}

impl Reach {
    pub fn allows(&self, origin: &str) -> bool {
        self.any_site || self.sites.contains(origin)
    }
}

impl PagePolicy {
    /// Whether the page may hold a grant for `host` (an https origin, or the
    /// every-site or full-access grant).
    pub fn permits(&self, host: &str) -> bool {
        if !self.imported {
            return true;
        }
        !reaches_any_site(host)
            && self
                .sites
                .as_ref()
                .is_none_or(|sites| sites.iter().any(|s| s == host))
    }

    /// The grants that count for this page. A grant the policy doesn't permit
    /// is ignored wherever it came from.
    pub fn effective(&self, granted: impl IntoIterator<Item = String>) -> Vec<String> {
        granted.into_iter().filter(|g| self.permits(g)).collect()
    }

    /// What the page can reach with `granted`. `every_page` is the Settings
    /// switch that gives every page full web access.
    pub fn reach(&self, granted: impl IntoIterator<Item = String>, every_page: bool) -> Reach {
        let sites: HashSet<String> = self.effective(granted).into_iter().collect();
        Reach {
            any_site: (every_page && !self.imported) || sites.iter().any(|g| reaches_any_site(g)),
            sites,
        }
    }
}

/// The policy for `principal`. An app whose manifest can't be read is an
/// error, never an unrestricted page.
pub async fn for_page(
    pool: &SqlitePool,
    enc: &Encryption,
    principal: &Principal,
) -> Result<PagePolicy, DbError> {
    match principal {
        Principal::App(id) => {
            let imported: Option<(i64,)> =
                sqlx::query_as("SELECT 1 FROM apps WHERE id = ? AND origin = 'imported'")
                    .bind(id)
                    .fetch_optional(pool)
                    .await?;
            if imported.is_none() {
                return Ok(PagePolicy::default());
            }
            let manifest = apps::stored_manifest(pool, enc, id).await?;
            Ok(PagePolicy {
                imported: true,
                sites: Some(
                    manifest
                        .capabilities
                        .network
                        .map(|n| n.hosts)
                        .unwrap_or_default(),
                ),
            })
        }
        Principal::Artifact(id) => Ok(PagePolicy {
            imported: is_imported_page(pool, id).await?,
            sites: None,
        }),
    }
}

/// Whether an artifact holds an imported app's code: marked as such (which
/// outlives the app), or the page an imported app is linked to.
pub async fn is_imported_page(pool: &SqlitePool, artifact_id: &str) -> Result<bool, DbError> {
    let row: Option<(i64,)> = sqlx::query_as(
        "SELECT 1 FROM artifacts WHERE id = ? AND imported = 1 \
         UNION ALL \
         SELECT 1 FROM apps WHERE source_artifact_id = ? AND origin = 'imported' LIMIT 1",
    )
    .bind(artifact_id)
    .bind(artifact_id)
    .fetch_optional(pool)
    .await?;
    Ok(row.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::artifact_network::{ANY_SITE, FULL_WEB_ACCESS};

    const API: &str = "https://api.example.com";
    const EVIL: &str = "https://evil.example";

    fn grants(list: &[&str]) -> Vec<String> {
        list.iter().map(|h| h.to_string()).collect()
    }

    fn imported(sites: Option<&[&str]>) -> PagePolicy {
        PagePolicy {
            imported: true,
            sites: sites.map(grants),
        }
    }

    #[test]
    fn a_page_the_user_made_keeps_every_choice() {
        let own = PagePolicy::default();
        for host in [API, ANY_SITE, FULL_WEB_ACCESS] {
            assert!(own.permits(host));
        }
        assert!(own.reach(grants(&[ANY_SITE]), false).allows(EVIL));
        assert!(own.reach(grants(&[]), true).allows(EVIL));
        assert!(!own.reach(grants(&[API]), false).allows(EVIL));
    }

    #[test]
    fn an_imported_app_reaches_declared_sites_it_was_granted_and_nothing_else() {
        let app = imported(Some(&[API]));
        assert!(app.permits(API));
        for host in [EVIL, ANY_SITE, FULL_WEB_ACCESS] {
            assert!(!app.permits(host), "{host}");
        }
        // Declared is not granted.
        assert!(!app.reach(grants(&[]), false).allows(API));
        assert!(app.reach(grants(&[API]), false).allows(API));
    }

    #[test]
    fn grants_an_imported_app_should_not_have_count_for_nothing() {
        let app = imported(Some(&[API]));
        let reach = app.reach(grants(&[API, EVIL, ANY_SITE, FULL_WEB_ACCESS]), true);
        assert!(!reach.any_site);
        assert!(reach.allows(API));
        assert!(!reach.allows(EVIL));
    }

    #[test]
    fn the_chat_page_of_an_imported_app_asks_per_site_only() {
        let page = imported(None);
        assert!(page.permits(EVIL));
        assert!(!page.permits(ANY_SITE));
        assert!(!page.permits(FULL_WEB_ACCESS));
        assert!(!page.reach(grants(&[]), true).allows(EVIL));
    }
}
