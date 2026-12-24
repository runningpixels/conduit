// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Emilio Olivares

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

// All modules live in the `conduit_desktop` library crate so Phase 3
// integration tests (`tests/`) can reach the migration runner and repositories.
use conduit_desktop::{
    agents::calls::AGENT_CALL_CHANGED_EVENT,
    app_windows,
    artifact_frames::{self, ArtifactFrames},
    boot_check, brand,
    commands::*,
    connector_runtime::ConnectorRuntimeManager,
    open_requests,
    quick_ask::{self, QuickAsk},
    research::ResearchRuns,
    state::AppState,
    stream_manager::StreamManager,
    tray::{self, TrayState},
    updater::*,
    webview_args,
    workflows::actions::Actions,
    workflows::ask::Questions,
    workflows::documents::{
        DocumentChange, DocumentChanges, DECK_CHANGED_EVENT, DRAFT_CHANGED_EVENT,
    },
    workflows::permissions::Reviews,
    workflows::scheduler::{
        scheduler_loop, RunningWorkflows, SchedulerWake, RUNS_CHANGED_EVENT, RUN_ACTION_EVENT,
        RUN_PAUSED_EVENT, RUN_QUESTION_EVENT,
    },
};
use tauri::{Emitter, Manager, RunEvent};

fn main() {
    let app_name = brand::app_name();

    // Phase 4: route redacted connector stderr + connector-runtime lifecycle
    // events to the process log. `RUST_LOG` overrides; default to `info` so
    // connector events surface without env config. Per-connector file appender
    // routing (into AppPaths::connectors) is a 04b refinement.
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();

    // The app's async runtime, with deeper thread stacks than tokio's 2 MiB: a
    // workflow agent that hands a task to a helper runs the helper's turn
    // inside its own (up to `MAX_HANDOFF_DEPTH` deep), and a debug build's
    // frames for that overflow the default. Stacks are reserved, not used.
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .thread_stack_size(16 * 1024 * 1024)
        .build()
        .expect("failed to start the async runtime");
    tauri::async_runtime::set(runtime.handle().clone());

    // Pool init + migrations are async; run them on the Tauri async runtime
    // before building the app so `AppState` (with `db: DbPool`) is ready to
    // `.manage()`. A migration failure returns a user-safe `MigrationRecovery`
    // rather than panicking — the renderer surfaces it.
    let state = match tauri::async_runtime::block_on(AppState::load(app_name)) {
        Ok(state) => state,
        Err(error) => {
            // A release build has no console, so a panic here closed the app
            // with no window and no word. Say why instead.
            show_startup_error(app_name, &error.to_string());
            std::process::exit(1);
        }
    };

    // Earlier versions' update prechecks left full copies of the database in
    // the temp folder; remove them off the startup path.
    std::thread::spawn(|| {
        let removed =
            sweep_stale_precheck_copies(&std::env::temp_dir(), std::time::SystemTime::now());
        if removed > 0 {
            tracing::info!(removed, "removed leftover update-check database copies");
        }
    });

    // A research run still planning or running at launch was cut off when the
    // app closed; mark it failed before anything can start a new one.
    match tauri::async_runtime::block_on(conduit_desktop::research::repo::fail_interrupted(
        &state.db,
    )) {
        Ok(0) => {}
        Ok(n) => tracing::info!(runs = n, "marked research runs cut off by a quit as failed"),
        Err(e) => tracing::warn!(error = %e, "could not tidy research runs left running"),
    }

    // The starter agents (Researcher, Writer...) are added once, before the
    // page can ask for the user's agents.
    match tauri::async_runtime::block_on(conduit_desktop::agents::library::seed_starters(
        &state.db,
        &state.encryption,
    )) {
        Ok(0) => {}
        Ok(n) => tracing::info!(agents = n, "added the starter agents"),
        Err(e) => tracing::warn!(error = %e, "could not add the starter agents"),
    }

    let app = tauri::Builder::default()
        // First, so a second launch hands off before anything else starts: it
        // exits, and the running one shows its window (it may be in the tray).
        // An installed app's launcher (`--open-app <id>`) opens only that app.
        // A `.conduitapp` file or a link comes first: see `open_requests`.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if !open_requests::handle_second_launch(app, &args, &cwd)
                && !app_windows::handle_second_launch(app, &args)
            {
                tray::show_main_window(app);
            }
        }))
        // Start at sign-in (opt-in, off by default), straight into the tray.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![tray::BACKGROUND_ARG]),
        ))
        // Phase 6 plugins (registered before `.manage(state)`):
        // - updater: signature-verified auto-update; commands in `updater.rs`.
        // - dialog: first-run onboarding + the one-time diagnostics disclosure.
        // - shell: "Reveal in Finder/Explorer" for diagnostics + artifact exports
        //   (renderer calls `reveal_path` IPC command; no `shell:allow-open`).
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        // Scheduled workflow runs report through OS notifications; only Rust
        // shows them (`notify_workflow_run`), the webview gets no permission.
        .plugin(tauri_plugin_notification::init())
        .manage(state)
        .manage(StreamManager::new())
        .manage(ConnectorRuntimeManager::new())
        // HTML artifacts load from their own origin so they don't inherit the
        // app CSP (which blocks every inline script); see `artifact_frames`.
        // The page server (started in setup) shares the same store.
        .manage(ArtifactFrames::default())
        // Workflows: one run per workflow at a time (scheduler + "Run now"),
        // and a way to wake the scheduler when a schedule changes.
        .manage(std::sync::Arc::new(RunningWorkflows::default()))
        .manage(SchedulerWake::default())
        .manage(TrayState::default())
        // Scheduled runs waiting for the user's answer.
        .manage(Reviews::default())
        // Runs waiting at an "Ask me" step.
        .manage(Questions::default())
        .manage(Actions::default())
        .manage(DocumentChanges::default())
        // Research runs planning or running, each with its stop token.
        .manage(ResearchRuns::default())
        // The question sent from the quick-ask box, waiting for the page.
        .manage(QuickAsk::default())
        .manage(conduit_desktop::app_os::AppOsRuntime::default())
        .register_uri_scheme_protocol(artifact_frames::SCHEME, |ctx, request| {
            ctx.app_handle().state::<ArtifactFrames>().respond(&request)
        })
        .manage(StagedUpdate::new())
        .invoke_handler(tauri::generate_handler![
            get_app_paths,
            get_settings,
            update_settings,
            pick_workspace_folder,
            get_onboarding_state,
            // White-label Mode A: brand.md storage + IPC surface.
            get_brand_config,
            get_brand_warnings,
            set_brand_config,
            clear_brand_config,
            parse_brand_source,
            import_brand_file,
            import_brand_file_dialog,
            apply_brand_edits,
            export_brand_config,
            export_brand_config_dialog,
            save_brand_logo,
            get_brand_logo,
            clear_brand_logo,
            save_provider_credential,
            load_provider_credential_reference,
            list_provider_descriptors,
            validate_provider_credentials,
            list_provider_models,
            start_chat_stream,
            cancel_chat_stream,
            get_active_turn,
            cancel_conversation_turn,
            steer_chat_stream,
            submit_ask_user,
            get_conversation_messages,
            get_conversation_compaction,
            compact_conversation,
            get_request_event_log,
            create_conversation,
            list_conversations,
            get_conversation,
            delete_conversation,
            discard_empty_conversation,
            set_conversation_title,
            set_conversation_pinned,
            set_conversation_archived,
            set_conversation_folder,
            list_conversation_folders,
            create_conversation_folder,
            rename_conversation_folder,
            delete_conversation_folder,
            set_conversation_workspace,
            delete_all_conversations,
            preview_conversation_export,
            export_conversation_dialog,
            save_attachment,
            list_attachments,
            delete_attachment,
            get_attachment_bytes,
            save_attachment_as,
            create_artifact,
            list_artifacts,
            list_all_artifacts,
            get_message_id_by_request,
            get_artifact,
            set_artifact_content,
            set_artifact_title,
            get_artifact_content_bytes,
            read_artifact_file_bytes,
            check_artifact_file_state,
            export_artifact,
            list_connector_definitions,
            list_connector_versions,
            list_connector_grants,
            list_connector_capabilities,
            list_connector_prompts,
            list_connector_resources,
            get_connector_prompt,
            read_connector_resources,
            is_connector_resource_acknowledged,
            acknowledge_connector_resources,
            get_connector_runtime_states,
            start_connector,
            stop_connector,
            discover_connector,
            list_workflow_connector_tools,
            list_connector_tool_access,
            set_connector_tool_read_only,
            invoke_connector_tool,
            approve_connector_tool_call,
            deny_connector_tool_call,
            list_tool_approval_memory,
            revoke_tool_approval_memory,
            revoke_connector_grant,
            add_local_connector,
            search_mcp_registry,
            add_remote_connector,
            signin_remote_connector,
            get_tenant_config,
            get_license_state,
            export_diagnostics,
            start_mock_stream,
            cancel_mock_stream,
            // Phase 6: updater trust-promise gate.
            check_for_update,
            download_and_install_update,
            // Automatic updates: non-networked status read + stage-for-quit.
            get_update_status,
            stage_update,
            restart_to_update,
            // Phase 6 M6.5: diagnostics export disclosure + reveal-in-folder.
            get_diagnostics_disclosure_acknowledged,
            acknowledge_diagnostics_disclosure,
            reveal_path,
            reveal_exported_file,
            reveal_artifacts_dir,
            reveal_artifact,
            open_external_url,
            artifact_fetch,
            grant_artifact_network,
            get_artifact_network_state,
            list_artifact_network_grants,
            save_app,
            list_apps,
            open_app,
            update_app,
            update_app_from_artifact,
            revert_app,
            app_os_state,
            app_os_decide,
            app_os_notify,
            app_os_set_always_on_top,
            app_os_register_shortcut,
            app_os_unregister_shortcut,
            app_os_set_tray,
            app_os_remove_tray,
            app_change_target,
            check_app_share,
            share_app,
            choose_app_package,
            read_app_package,
            take_open_request,
            install_app_package,
            gallery_available,
            list_gallery_apps,
            open_gallery_app,
            update_app_from_gallery,
            delete_app,
            list_decks,
            create_deck,
            undo_start_deck,
            open_presenter_window,
            export_deck_html,
            export_deck_pdf,
            export_deck_pptx,
            export_motion_video,
            cancel_motion_export,
            list_browsers,
            reset_browser_profile,
            open_in_agent_browser,
            browser_remembered_sites,
            list_browser_sign_ins,
            save_browser_sign_in,
            delete_browser_sign_in,
            browser_tool_definitions,
            get_conversation_browser,
            set_conversation_browser,
            set_conversation_browser_sites,
            set_conversation_browser_pace,
            answer_browser_action,
            answer_browser_question,
            get_chat_commands,
            set_chat_commands,
            chat_shell_tool,
            chat_shell_tools,
            list_chat_processes,
            stop_chat_process,
            answer_command,
            change_chat_command_rule,
            get_turn_changes,
            undo_turn_changes,
            get_turn_file_diff,
            dictation_status,
            dictation_start,
            dictation_stop,
            dictation_cancel,
            get_spreadsheet_view,
            export_spreadsheet_xlsx,
            save_whiteboard,
            export_whiteboard,
            import_whiteboard,
            get_deck,
            get_deck_for_conversation,
            open_deck,
            rename_deck,
            delete_deck,
            set_deck_storyline,
            set_deck_stage,
            set_deck_theme,
            edit_slide_words,
            set_slot_pinned,
            insert_bullet,
            remove_bullet,
            replace_in_deck,
            list_deck_snapshots,
            snapshot_deck,
            restore_deck_snapshot,
            list_slide_themes,
            delete_slide_theme,
            list_drafts,
            create_draft,
            get_draft,
            draft_for_conversation,
            rename_draft,
            delete_draft,
            save_draft_markdown,
            set_draft_outline,
            set_draft_stage,
            set_block_pinned,
            list_draft_snapshots,
            snapshot_draft,
            restore_draft_snapshot,
            export_draft,
            set_draft_sources,
            list_research_reports,
            get_draft_research_material,
            list_starter_apps,
            install_starter_app,
            get_app_inputs,
            set_app_inputs,
            page_storage_get,
            page_storage_set,
            page_storage_delete,
            page_storage_keys,
            page_storage_usage,
            page_storage_clear,
            get_app_settings,
            set_app_model_slot,
            list_configured_providers,
            set_app_daily_token_cap,
            list_app_activity,
            page_storage_entries,
            export_app_data_dialog,
            list_page_llm_grants,
            revoke_page_llm_provider,
            page_llm_state,
            grant_page_llm,
            revoke_page_llm,
            page_llm_complete,
            revoke_artifact_network_grant,
            clear_artifact_network_grants,
            search_messages,
            // Competitive Feature: usage analytics
            get_usage_summary,
            resolve_model_prices,
            resolve_context_windows,
            model_accepts_image_input,
            attachment_delivery,
            // Competitive Feature: built-in agent tools
            // (tool definitions built into agent_tools.rs, no new commands needed)
            // Competitive Feature: retry & fork
            remove_last_turn,
            prepare_retry,
            list_reply_versions,
            select_reply_version,
            get_reply_versions,
            fork_reply_version,
            fork_conversation,
            prepare_message_edit,
            set_conversation_chat_settings,
            // Competitive Feature: prompts library
            create_prompt,
            list_prompts,
            get_prompt,
            update_prompt,
            delete_prompt,
            list_prompt_folders,
            // t1-4: SKILL.md-compatible skills
            list_skills,
            get_skill_prompt_block,
            list_conversation_skills,
            set_conversation_skills,
            // Projects: folder settings for every chat in it
            get_conversation_project,
            get_project_settings,
            set_project_settings,
            import_skill_folder,
            import_skill_zip,
            import_skill_git,
            export_skill_folder,
            export_skill_zip,
            delete_managed_skill,
            reveal_skills_dir,
            // t1-5: persistent memory
            list_memory_items,
            create_memory_item,
            update_memory_item,
            delete_memory_item,
            accept_memory_item,
            get_memory_prompt_block,
            // t1-6: local knowledge base (RAG)
            list_knowledge_collections,
            create_knowledge_collection,
            rename_knowledge_collection,
            delete_knowledge_collection,
            list_knowledge_documents,
            pick_knowledge_document,
            import_knowledge_document,
            delete_knowledge_document,
            list_conversation_collections,
            set_conversation_collections,
            retrieve_knowledge_context,
            get_knowledge_passage,
            // t1-8 P2: documents control (M1-M3)
            list_conversation_excluded_documents,
            set_conversation_document_excluded,
            save_dropped_attachment,
            // Phase 7 / M-WebSearch: local database reset (Privacy & Data section).
            reset_local_database,
            // Migration-recovery escape hatches: dismiss the notice, delete the
            // backup, wipe local data, and actually restart the process.
            acknowledge_migration_recovery,
            discard_migration_backup,
            request_local_data_wipe,
            cancel_local_data_wipe,
            restart_app,
            put_artifact_frame,
            drop_artifact_frame,
            // Real origins for pages with full web access (`page_server`).
            mint_page_clear,
            list_page_origins,
            forget_page_origin,
            clear_page_cookies,
            // Workflows v1: saved routines, run by hand.
            validate_workflow,
            draft_workflow,
            draft_workflow_from_chat,
            draft_skill_from_chat,
            cancel_skill_draft,
            save_skill_draft,
            cancel_workflow_draft,
            list_workflows,
            list_agents,
            // The agent library: agents defined once, used in any workflow.
            list_library_agents,
            create_library_agent,
            update_library_agent,
            delete_library_agent,
            validate_library_agent,
            resolve_workflow_agents,
            // Helpers at work: stop or redirect one, and a run's agent tree.
            stop_agent_call,
            redirect_agent_call,
            review_document,
            list_agent_calls,
            list_running_agent_calls,
            preview_command_rule,
            suggest_command_rules,
            get_workflow,
            create_workflow,
            update_workflow,
            delete_workflow,
            run_workflow,
            rerun_workflow_from,
            list_workflow_runs,
            seed_examples,
            list_example_items,
            remove_all_examples,
            list_workflow_results,
            count_unread_workflow_results,
            mark_workflow_runs_seen,
            get_workflow_run,
            get_workflow_schedule,
            set_workflow_schedule,
            // Routines: one of the user's agents on a schedule or trigger.
            create_routine,
            update_routine,
            list_scheduled,
            list_routines,
            convert_routine_to_workflow,
            notify_workflow_run,
            notify_user,
            // Keep running in the tray + start at sign-in.
            set_tray_labels,
            get_running_workflow_count,
            stop_workflow_run,
            // Unattended runs: approve what they may do, answer when they ask.
            get_workflow_permissions,
            approve_workflow_permissions,
            list_workflow_reviews,
            answer_workflow_review,
            list_workflow_questions,
            answer_workflow_question,
            list_workflow_actions,
            answer_workflow_action,
            get_workflow_action_rules,
            set_workflow_action_rules,
            get_start_at_login,
            set_start_at_login,
            // Research: a planned, budgeted web research run with a cited report.
            start_research,
            approve_research_brief,
            stop_research,
            cancel_research,
            get_research_run,
            // Quick ask: the optional shortcut's small ask box.
            submit_quick_ask,
            hide_quick_ask,
            open_quick_ask,
            take_pending_quick_ask,
            get_quick_ask_status,
            // Apps in their own window, and installed on this computer.
            open_app_window,
            show_app_in_main,
            change_app_in_main,
            app_install_place,
            install_app,
            uninstall_app,
            app_install_status,
            list_app_installs,
        ])
        .setup(|app| {
            // The main window is built here, not from tauri.conf.json, so its
            // WebView2 gets browser arguments computed from settings: WebRTC
            // egress closed, remote-allowlist origins exempt (see
            // `webview_args`). The config entry has `create: false`.
            // Folders labelled for sandboxed commands, from earlier runs.
            #[cfg(windows)]
            conduit_desktop::workflows::confine::init(&app.state::<AppState>().paths.root);
            conduit_desktop::checkpoints::init(&app.state::<AppState>().paths.root);
            conduit_desktop::gallery::init(&app.state::<AppState>().paths.root);
            conduit_desktop::chat_shell::rules::init(&app.state::<AppState>().paths.root);
            let settings = app.state::<AppState>().settings().ok();
            let close_to_tray = settings.as_ref().is_some_and(|s| s.close_to_tray);
            let quick_ask_shortcut = settings.as_ref().and_then(|s| s.quick_ask_shortcut.clone());
            let allowlist = settings
                .map(|s| s.artifact_remote_allowlist)
                .unwrap_or_default();
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|w| w.label == "main")
                .cloned()
                .ok_or("tauri.conf.json has no \"main\" window")?;
            // Started at sign-in with the tray on: stay hidden in the tray.
            // Started from an installed app's launcher: only the app shows.
            // Started by a `.conduitapp` file or a link: the main window shows
            // it, and nothing else on that command line counts.
            let args = open_requests::process_args();
            let open_request = open_requests::from_args(
                &args,
                &std::env::current_dir().unwrap_or_default(),
                &open_requests::schemes(app.config()),
            );
            let launch_app = match open_request {
                Some(_) => None,
                None => app_windows::launch_request(args.iter().cloned()),
            };
            let visible = config.visible
                && (open_request.is_some()
                    || (!tray::start_hidden(args, close_to_tray) && launch_app.is_none()));
            if let Some(request) = open_request {
                open_requests::hold(request);
            }
            // Pages with full web access get their own origin from the
            // loopback page server; without it they keep the opaque one.
            // Before the guard proxy, whose ephemeral port must not take the
            // page server's stored one (part of every page's origin).
            start_page_server(app.handle(), config.use_https_scheme);
            // Windows: the guard proxy carries a full-web-access page's loads
            // (ADR-007) and refuses everything while none is open. Without it
            // the dead proxy stays, and such pages load nothing remote.
            #[cfg(windows)]
            let guard_proxy_port = start_guard_proxy(app.handle());
            #[cfg(not(windows))]
            let guard_proxy_port: Option<u16> = None;
            let browser_args =
                webview_args::main_webview_browser_args(&allowlist, guard_proxy_port);
            // The startup check (#310): records page errors from the first
            // script on, and probes the page once it has loaded.
            let (page_loaded_tx, page_loaded_rx) = boot_check::page_load_flag();
            let _window = tauri::WebviewWindowBuilder::from_config(app.handle(), &config)?
                .additional_browser_args(&browser_args)
                .visible(visible)
                .initialization_script(boot_check::INIT_SCRIPT)
                .on_page_load(move |_window, payload| {
                    if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                        page_loaded_tx.send_replace(true);
                    }
                })
                .build()?;
            boot_check::spawn(_window.clone(), page_loaded_rx);
            // Every later webview (the Slides presenter view) must be built
            // with these same arguments: WebView2 refuses a second webview
            // whose environment differs from the first one's.
            app.manage(webview_args::MainWebviewArgs(browser_args));
            #[cfg(target_os = "linux")]
            webview_args::disable_webrtc(&_window)?;
            tray::ensure_tray(app.handle(), close_to_tray)?;
            if let Some(id) = launch_app {
                app_windows::spawn_open(app.handle(), id);
            }
            verify_installs_at_boot(app.handle());
            // The optional quick-ask shortcut. Added here, not on the builder,
            // so a system without global shortcuts (no X server, Wayland) only
            // logs; a key taken by another app shows in Settings. Neither
            // stops the app from starting.
            quick_ask::init_plugin(app.handle());
            quick_ask::register_at_boot(app.handle(), quick_ask_shortcut.as_deref());
            // The tray menu shows the running count; the page hears it too.
            let handle = app.handle().clone();
            app.state::<std::sync::Arc<RunningWorkflows>>()
                .set_listener(move |count| {
                    let _ = handle.emit(RUNS_CHANGED_EVENT, count);
                    let _ = tray::refresh(&handle);
                });
            // A scheduled run paused to ask: the page notifies and shows it.
            let handle = app.handle().clone();
            app.state::<Reviews>().set_listener(move |review| {
                let _ = handle.emit(RUN_PAUSED_EVENT, review);
            });
            let handle = app.handle().clone();
            app.state::<Questions>().set_listener(move |question| {
                let _ = handle.emit(RUN_QUESTION_EVENT, question);
            });
            let handle = app.handle().clone();
            app.state::<Actions>().set_listener(move |action| {
                let _ = handle.emit(RUN_ACTION_EVENT, action);
            });
            // An agent started or ended a task: the page keeps its running list.
            let handle = app.handle().clone();
            app.state::<AppState>()
                .agent_calls
                .set_listener(move |change| {
                    let _ = handle.emit(AGENT_CALL_CHANGED_EVENT, change);
                });
            // A workflow changed a saved deck or draft: an open view reloads it.
            let handle = app.handle().clone();
            app.state::<DocumentChanges>().set_listener(move |change| {
                let _ = match change {
                    DocumentChange::Deck(payload) => handle.emit(DECK_CHANGED_EVENT, payload),
                    DocumentChange::Draft(payload) => handle.emit(DRAFT_CHANGED_EVENT, payload),
                };
            });
            // Scheduled workflows run from here, independent of the window.
            tauri::async_runtime::spawn(scheduler_loop(app.handle().clone()));
            Ok(())
        })
        // t1-8 P2 M1 (D13): record every path a native window drop carries, so
        // `save_dropped_attachment` can later verify a path it's asked to read
        // actually came from a real, recent drop rather than trusting whatever
        // the renderer names. The native drop handler (Tauri's default; see
        // `dragDropEnabled` in tauri.conf.json) is what fires on Windows even
        // for a drop that lands on the composer, where WebView2 delivers no
        // HTML5 `drop` event at all — this is the one place Rust ever sees
        // those paths.
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) => {
                if let Some(state) = window.try_state::<AppState>() {
                    state.record_dropped_paths(paths.clone(), std::time::Instant::now());
                }
            }
            // The quick-ask box hides when it loses focus, and closing it
            // (Alt+F4) only hides it, so the next shortcut press is instant.
            tauri::WindowEvent::Focused(false) if window.label() == quick_ask::ASK_WINDOW => {
                let _ = window.hide();
            }
            tauri::WindowEvent::CloseRequested { api, .. }
                if window.label() == quick_ask::ASK_WINDOW =>
            {
                api.prevent_close();
                let _ = window.hide();
            }
            // Keep running in the tray: closing the main window hides it, so
            // scheduled workflows keep running. Quit is in the tray menu.
            tauri::WindowEvent::CloseRequested { api, .. } if window.label() == "main" => {
                let keep = window
                    .try_state::<AppState>()
                    .and_then(|s| s.settings().ok())
                    .is_some_and(|s| s.close_to_tray);
                if keep && window.app_handle().tray_by_id(tray::TRAY_ID).is_some() {
                    api.prevent_close();
                    let _ = window.hide();
                } else if app_windows::main_should_hide_for_apps(window.app_handle()) {
                    // App windows stay open: hide, so a second launch can
                    // still show it; the last app window closing quits.
                    api.prevent_close();
                    let _ = window.hide();
                } else if window
                    .try_state::<std::sync::Arc<RunningWorkflows>>()
                    .is_some_and(|r| r.count() > 0)
                {
                    // Closing quits: ask first, then stop the runs cleanly.
                    api.prevent_close();
                    tray::request_quit(window.app_handle());
                }
            }
            // An app with a tray icon keeps running: closing its window
            // hides it, and the tray's Close ends it.
            tauri::WindowEvent::CloseRequested { api, .. }
                if conduit_desktop::app_os::app_id_of_window(window.label()).is_some_and(
                    |id| conduit_desktop::app_os::has_tray(window.app_handle(), id),
                ) =>
            {
                api.prevent_close();
                let _ = window.hide();
            }
            tauri::WindowEvent::Destroyed if app_windows::is_app_window(window.label()) => {
                if let Some(id) = conduit_desktop::app_os::app_id_of_window(window.label()) {
                    conduit_desktop::app_os::teardown(window.app_handle(), id);
                }
                app_windows::after_app_window_closed(window.app_handle(), window.label());
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("failed to build Conduit desktop shell");

    // Phase 4: on quit, tear down every active connector so no child process
    // outlives the app (disable / sign-out / revocation paths call
    // `stop_connector` directly; this is the app-exit backstop).
    app.run(|handle, event| {
        // macOS hands over a double-clicked file or a link as an event, also
        // for the launch it causes.
        #[cfg(target_os = "macos")]
        if let RunEvent::Opened { urls } = &event {
            let schemes = open_requests::schemes(handle.config());
            if let Some(request) = urls
                .iter()
                .find_map(|url| open_requests::from_url(url.as_str(), &schemes))
            {
                open_requests::open(handle, request);
            }
        }
        if matches!(event, RunEvent::Exit | RunEvent::ExitRequested { .. }) {
            if let Some(mgr) = handle.try_state::<ConnectorRuntimeManager>() {
                tauri::async_runtime::block_on(mgr.shutdown_all());
            }
            // The agents' browser is a child process too.
            conduit_desktop::browser::launch::shutdown();
            // And chats' background commands (dev servers, watchers).
            conduit_desktop::chat_processes::stop_all();
            // Strictly last: on Windows this spawns the installer and calls
            // `std::process::exit(0)`, so nothing sequenced after it runs. It
            // must not pre-empt the connector shutdown above, or child
            // processes outlive the app.
            install_staged_update(handle);
        }
    });
}

/// Bind and start the loopback guard proxy; its port, or `None` if it can't
/// listen (the dead proxy then stays, which fails safe).
#[cfg(windows)]
fn start_guard_proxy(app: &tauri::AppHandle) -> Option<u16> {
    use conduit_desktop::{artifact_network::AddressPolicy, guard_proxy};
    let listener = match guard_proxy::bind() {
        Ok(listener) => listener,
        Err(error) => {
            tracing::warn!(%error, "guard proxy could not listen; full web access pages load nothing remote");
            return None;
        }
    };
    let port = listener.local_addr().ok()?.port();
    let handle = app.clone();
    let gate: guard_proxy::Gate =
        std::sync::Arc::new(move || handle.state::<ArtifactFrames>().has_full_access_frames());
    tauri::async_runtime::spawn(guard_proxy::serve(listener, gate, AddressPolicy::APP));
    Some(port)
}

/// Bind and start the loopback page server (`page_server`) and manage it. If
/// it can't listen, it isn't managed: full-access pages then load from the
/// scheme with an opaque origin, as every other page does.
fn start_page_server(app: &tauri::AppHandle, https_scheme: bool) {
    use conduit_desktop::page_server::{self, PageServer};
    let dev_url = if tauri::is_dev() {
        app.config().build.dev_url.clone()
    } else {
        None
    };
    let app_origins = page_server::app_origins(cfg!(windows), https_scheme, dev_url.as_ref());
    let dir = app.state::<AppState>().paths.root.clone();
    // Binds the port saved last time, so pages keep their origins.
    let (server, listener) = match PageServer::open(app_origins, Some(&dir)) {
        Ok(opened) => opened,
        Err(error) => {
            tracing::warn!(%error, "page server could not listen; full web access pages keep an opaque origin");
            return;
        }
    };
    let frames = app.state::<ArtifactFrames>().inner().clone();
    tauri::async_runtime::spawn(page_server::serve(listener, frames, server.config.clone()));
    app.manage(server);
}

/// Tell the user why the app cannot start, in a native message box: there is
/// no window yet to show it in.
fn show_startup_error(app_name: &str, message: &str) {
    eprintln!("{app_name}: {message}");
    let _ = rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title(format!("{app_name} can't start"))
        .set_description(message)
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

#[cfg(test)]
mod capability_tests {
    /// `tauri-plugin-notification` injects a script into every webview that
    /// calls `plugin:notification|is_permission_granted` on page load (it is
    /// skipped on Windows only). Without this grant macOS/Linux log an
    /// unhandled rejection at startup. Notifications themselves are shown from
    /// Rust, so nothing broader than this read-only check may be granted.
    #[test]
    fn capability_grants_only_the_notification_probe() {
        let raw = include_str!("../capabilities/default.json");
        let cap: serde_json::Value = serde_json::from_str(raw).expect("valid capability json");
        let perms: Vec<&str> = cap["permissions"]
            .as_array()
            .expect("permissions array")
            .iter()
            .filter_map(|p| p.as_str())
            .filter(|p| p.starts_with("notification:"))
            .collect();
        assert_eq!(perms, ["notification:allow-is-permission-granted"]);
    }
}
