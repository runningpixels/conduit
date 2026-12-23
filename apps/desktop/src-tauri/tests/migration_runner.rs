//! M1: the full schema lands and `schema_migrations` is populated.
use conduit_desktop::db;
use sqlx::sqlite::SqlitePoolOptions;

const EXPECTED_TABLES: &[&str] = &[
    "schema_migrations",
    "conversations",
    "messages",
    "message_parts",
    "provider_event_log",
    "tool_calls",
    "tool_results",
    "artifacts",
    "attachments",
    "connector_definitions",
    "connector_versions",
    "connector_grants",
    "connector_runtime_state",
    "connector_capabilities",
    "provider_accounts",
    "settings",
    "tenant_config_cache",
    "licenses",
    "license_key_sets",
    "sync_state",
    "conversation_folders",
    "tool_approval_memory",
    "conversation_compactions",
    "conversation_skills",
    "memory_items",
    "knowledge_collections",
    "knowledge_documents",
    "knowledge_chunks",
    "conversation_collections",
    "knowledge_chunk_fts",
    "workflows",
    "workflow_runs",
    "workflow_run_steps",
    "workflow_schedules",
    "workflow_permissions",
    "principal_grants",
    "apps",
    "page_storage",
    "app_inputs",
    "app_settings",
    "app_activity",
    "research_runs",
    "research_sources",
    "research_claims",
];

#[tokio::test]
async fn all_tables_created_by_initial_migration() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .expect("connect in-memory");

    db::run_migrations(&pool)
        .await
        .expect("migrations apply cleanly");

    let rows: Vec<(String,)> =
        sqlx::query_as("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .fetch_all(&pool)
            .await
            .expect("read tables");
    let names: Vec<String> = rows.into_iter().map(|r| r.0).collect();

    for expected in EXPECTED_TABLES {
        assert!(
            names.contains(&(*expected).to_string()),
            "missing table: {expected} (had: {:?})",
            names
        );
    }

    // The public audit table mirrors the runner's internal table. The count is
    // the number of shipped migrations (0001 + 0004 + 0005 + 0006 FTS search
    // + 0007 prompts library + 0008 usage analytics + 0009 retry/fork
    // + 0010 workspace root + 0011 conversation chat settings
    // + 0012 conversation organization + 0013 tool approval memory
    // + 0014 conversation compactions + 0015 conversation skills
    // + 0016 memory items + 0017 knowledge base + 0018 artifact network
    // grants + 0019 conversation excluded documents + 0020 workflows
    // + 0021 workflow schedules + 0022 workflow permissions
    // + 0023 workflow run inputs + 0024 principal grants + 0025 apps
    // + 0026 app starter id + 0027 page storage + 0028 app inputs
    // + 0029 app settings + 0030 slides + 0031 slide themes + 0032 deck chats
    // + 0033 research + 0034 drafts + 0035 draft sources
    // + 0036 workflow run results + 0037 example items
    // + 0038 workflow action rules + 0039 workflow run waits
    // + 0040 workflow agent calls + 0041 workflow command rules
    // + 0042 agents + 0043 agent calls + 0044 agent call usage
    // + 0045 workflow routines + 0046 memory scope
    // + 0047 connector tool read-only marks + 0048 projects
    // + 0049 reply versions + 0050 app previous version
    // + 0051 app provenance).
    let (public,): (i64,) = sqlx::query_as("SELECT COUNT(*) FROM schema_migrations")
        .fetch_one(&pool)
        .await
        .unwrap();
    let (internal,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM _sqlx_migrations WHERE success = 1")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(public, internal, "schema_migrations out of sync");
    assert_eq!(public, 49, "expected all shipped migrations applied");
}

#[tokio::test]
async fn reconcile_on_startup_passes_on_fresh_db() {
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect("sqlite::memory:")
        .await
        .unwrap();
    db::run_migrations(&pool).await.unwrap();
    db::migrations::reconcile_on_startup(&pool)
        .await
        .expect("fresh DB passes integrity check");
}
