//! Model price resolution through `AppState`: user overrides (validated and
//! persisted through `update_settings`), prices a provider reported in its model
//! listing, and the bundled snapshot underneath both.

use conduit_desktop::{paths::AppPaths, state::AppState};
use provider_core::schema::{
    ModelInfo, ModelPrice, ModelPriceOverride, PriceSource, SettingsPatch,
};
use std::{fs, path::Path};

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

async fn state_at(root: &Path) -> AppState {
    let paths = test_paths(root);
    for sub in [
        &paths.attachments,
        &paths.artifacts,
        &paths.logs,
        &paths.diagnostics,
        &paths.updates,
        &paths.streams,
        &paths.connectors,
        &paths.exports,
        &paths.branding,
    ] {
        fs::create_dir_all(sub).unwrap();
    }
    AppState::load_with_paths(paths, "Conduit-test")
        .await
        .expect("load state")
}

fn price(input: f64, output: f64) -> ModelPrice {
    ModelPrice {
        input_per_mtok: input,
        output_per_mtok: output,
        cache_read_per_mtok: None,
        cache_write_per_mtok: None,
    }
}

fn overrides(entries: Vec<ModelPriceOverride>) -> SettingsPatch {
    let mut patch: SettingsPatch = serde_json::from_str("{}").expect("an empty patch deserializes");
    patch.model_price_overrides = Some(entries);
    patch
}

fn entry(provider: &str, model: &str, p: ModelPrice) -> ModelPriceOverride {
    ModelPriceOverride {
        provider_id: provider.into(),
        model_id: model.into(),
        price: p,
    }
}

#[tokio::test]
async fn an_override_prices_a_custom_endpoint_and_survives_a_restart() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    assert!(state
        .resolve_model_price("openai_compat", "my-model")
        .is_none());

    state
        .update_settings(overrides(vec![entry(
            "openai_compat",
            " my-model ",
            price(0.5, 1.5),
        )]))
        .expect("valid override saves");

    let resolved = state
        .resolve_model_price("openai_compat", "my-model")
        .expect("override applies");
    assert_eq!(resolved.source, PriceSource::Override);
    assert_eq!(resolved.price, price(0.5, 1.5));

    state.db.close().await;
    drop(state);
    let reloaded = state_at(root.path()).await;
    let resolved = reloaded
        .resolve_model_price("openai_compat", "my-model")
        .expect("override persisted");
    assert_eq!(resolved.source, PriceSource::Override);
    reloaded.db.close().await;
}

#[tokio::test]
async fn invalid_overrides_are_rejected_whole() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;

    for bad in [
        entry("openai", "gpt-4o", price(-1.0, 1.0)),
        entry("openai", "gpt-4o", price(f64::INFINITY, 1.0)),
        entry("openai", "", price(1.0, 1.0)),
        entry("", "gpt-4o", price(1.0, 1.0)),
    ] {
        let good = entry("openai", "gpt-4o-mini", price(1.0, 1.0));
        assert!(
            state.update_settings(overrides(vec![good, bad])).is_err(),
            "a bad entry must reject the whole update"
        );
    }
    assert!(state.settings().unwrap().model_price_overrides.is_empty());
    state.db.close().await;
}

#[tokio::test]
async fn a_later_override_for_the_same_model_replaces_the_earlier() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    state
        .update_settings(overrides(vec![
            entry("openai", "gpt-4o", price(1.0, 1.0)),
            entry("openai", "gpt-4o", price(2.0, 2.0)),
        ]))
        .unwrap();
    let saved = state.settings().unwrap().model_price_overrides;
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].price, price(2.0, 2.0));
    state.db.close().await;
}

#[tokio::test]
async fn a_listed_price_beats_the_snapshot_but_not_an_override() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let model = "brand-new/model-released-today";
    assert!(state.resolve_model_price("openrouter", model).is_none());

    state.record_listed_prices(
        "openrouter",
        &[ModelInfo {
            id: model.into(),
            display_name: None,
            price: Some(price(0.2, 0.8)),
            accepts_file_input: None,
            accepts_image_input: None,
        }],
    );
    let resolved = state.resolve_model_price("openrouter", model).unwrap();
    assert_eq!(resolved.source, PriceSource::Provider);
    // Another provider's model of the same id is unaffected.
    assert!(state.resolve_model_price("together", model).is_none());

    state
        .update_settings(overrides(vec![entry("openrouter", model, price(9.0, 9.0))]))
        .unwrap();
    let resolved = state.resolve_model_price("openrouter", model).unwrap();
    assert_eq!(resolved.source, PriceSource::Override);
    state.db.close().await;
}

#[tokio::test]
async fn openrouter_image_support_comes_from_its_listing() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let model = |id: &str, images: Option<bool>| ModelInfo {
        id: id.into(),
        display_name: None,
        price: None,
        accepts_file_input: None,
        accepts_image_input: images,
    };
    // Before a listing, the provider-level guess.
    assert!(state.model_sees_images("openrouter", "deepseek/deepseek-v4-pro"));
    assert!(!state.has_listed_images("openrouter"));
    state.record_listed_file_input(
        "openrouter",
        &[
            model("deepseek/deepseek-v4-pro", Some(false)),
            model("z-ai/glm-5.3-flash", Some(true)),
        ],
    );
    assert!(!state.model_sees_images("openrouter", "deepseek/deepseek-v4-pro"));
    assert!(state.model_sees_images("openrouter", "z-ai/glm-5.3-flash"));
    // Once listed, the turn-time check uses the listing without listing again.
    assert!(state.has_listed_images("openrouter"));
    assert!(
        !conduit_desktop::stream_manager::StreamManager::model_sees_images(
            &state,
            "openrouter",
            "deepseek/deepseek-v4-pro"
        )
        .await
    );
    // Other providers keep the static rule.
    assert!(state.model_sees_images("openai", "gpt-4o"));
    state.db.close().await;
}

/// An Ollama that answers `/api/show` for every model with `capabilities`,
/// counting the calls.
fn fake_ollama_show(
    capabilities: &'static str,
) -> (u16, std::sync::Arc<std::sync::atomic::AtomicUsize>) {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = calls.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut sock) = stream else { break };
            let mut buf = [0u8; 4096];
            let _ = sock.read(&mut buf);
            counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let reply = format!(r#"{{"capabilities":{capabilities}}}"#);
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
                reply.len()
            );
            let _ = sock.write_all(response.as_bytes());
        }
    });
    (port, calls)
}

fn ollama_at(port: u16) -> SettingsPatch {
    serde_json::from_value(serde_json::json!({
        "providerEndpoints": { "ollama": { "baseUrl": format!("http://127.0.0.1:{port}") } }
    }))
    .expect("an endpoint patch deserializes")
}

#[tokio::test]
async fn ollama_image_support_comes_from_api_show() {
    use conduit_desktop::stream_manager::StreamManager;
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let (port, calls) = fake_ollama_show(r#"["completion","vision","tools","thinking"]"#);
    state.update_settings(ollama_at(port)).unwrap();

    // #424: the name rule says text-only, Ollama says vision.
    assert!(!provider_core::model_accepts_images("ollama", "qwen3.5:9b"));
    assert!(StreamManager::model_sees_images(&state, "ollama", "qwen3.5:9b").await);
    // The answer is kept: asking again does not call Ollama again.
    assert!(StreamManager::model_sees_images(&state, "ollama", "qwen3.5:9b").await);
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(state.model_sees_images("ollama", "qwen3.5:9b"));
    state.db.close().await;
}

#[tokio::test]
async fn ollama_capabilities_without_vision_beat_the_name_rule() {
    use conduit_desktop::stream_manager::StreamManager;
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let (port, _) = fake_ollama_show(r#"["completion","tools"]"#);
    state.update_settings(ollama_at(port)).unwrap();

    // The name says vision; Ollama says no, and Ollama knows.
    assert!(provider_core::model_accepts_images(
        "ollama",
        "llama3.2-vision-text-only"
    ));
    assert!(!StreamManager::model_sees_images(&state, "ollama", "llama3.2-vision-text-only").await);
    state.db.close().await;
}

#[tokio::test]
async fn ollama_listing_records_each_models_vision() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let model = |id: &str, images: Option<bool>| ModelInfo {
        id: id.into(),
        display_name: None,
        price: None,
        accepts_file_input: None,
        accepts_image_input: images,
    };
    state.record_listed_file_input(
        "ollama",
        &[
            model("qwen3.5:9b", Some(true)),
            model("llama3.1:8b", Some(false)),
            model("llava:7b", None),
        ],
    );
    assert!(state.model_sees_images("ollama", "qwen3.5:9b"));
    assert!(!state.model_sees_images("ollama", "llama3.1:8b"));
    // No answer from Ollama: the name rule still decides.
    assert!(state.model_sees_images("ollama", "llava:7b"));
    state.db.close().await;
}

fn image_overrides(entries: serde_json::Value) -> SettingsPatch {
    serde_json::from_value(serde_json::json!({ "modelImageInputOverrides": entries }))
        .expect("an image-settings patch deserializes")
}

#[tokio::test]
async fn the_users_image_setting_beats_the_provider_and_the_name() {
    use conduit_desktop::stream_manager::StreamManager;
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    // Ollama says the model sees images; the user says it doesn't.
    let (port, calls) = fake_ollama_show(r#"["completion","vision"]"#);
    state.update_settings(ollama_at(port)).unwrap();
    state
        .update_settings(image_overrides(serde_json::json!([
            { "providerId": "ollama", "modelId": "qwen3.5:9b", "acceptsImages": false },
            // LM Studio reports nothing, so the name rule would say yes.
            { "providerId": "lmstudio", "modelId": "some-text-model", "acceptsImages": false },
            // A name the rule doesn't know, on a provider that reports nothing.
            { "providerId": "openai-compatible", "modelId": "my-vl", "acceptsImages": true },
        ])))
        .unwrap();

    assert!(!StreamManager::model_sees_images(&state, "ollama", "qwen3.5:9b").await);
    assert_eq!(
        calls.load(std::sync::atomic::Ordering::SeqCst),
        0,
        "a model the user decided for is never asked about"
    );
    assert!(!StreamManager::model_sees_images(&state, "lmstudio", "some-text-model").await);
    assert!(state.model_sees_images("openai-compatible", "my-vl"));

    // Clearing the setting goes back to automatic.
    state
        .update_settings(image_overrides(serde_json::json!([])))
        .unwrap();
    assert!(StreamManager::model_sees_images(&state, "ollama", "qwen3.5:9b").await);
    state.db.close().await;
}

#[tokio::test]
async fn image_settings_are_trimmed_deduplicated_and_need_a_model() {
    let root = tempfile::tempdir().unwrap();
    let state = state_at(root.path()).await;
    let saved = state
        .update_settings(image_overrides(serde_json::json!([
            { "providerId": " ollama ", "modelId": "gemma3:4b", "acceptsImages": false },
            { "providerId": "ollama", "modelId": "gemma3:4b ", "acceptsImages": true },
        ])))
        .unwrap();
    let overrides = saved.model_image_input_overrides.expect("saved");
    assert_eq!(overrides.len(), 1);
    assert_eq!(overrides[0].provider_id, "ollama");
    assert_eq!(overrides[0].model_id, "gemma3:4b");
    assert!(overrides[0].accepts_images, "the later entry wins");

    let rejected = state.update_settings(image_overrides(serde_json::json!([
        { "providerId": "ollama", "modelId": "  ", "acceptsImages": true },
    ])));
    assert!(rejected.is_err());
    state.db.close().await;
}
