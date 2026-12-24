// SPDX-License-Identifier: AGPL-3.0-only
// Copyright (C) 2026 Emilio Olivares

//! Conduit desktop library crate.
//!
//! The app is split into a library (this crate, `conduit_desktop`) and a thin
//! binary (`main.rs`) so Phase 3's `tests/` integration tests can reach the
//! migration runner and repositories directly. All modules that were previously
//! declared in `main.rs` live here; `crate::` references inside them resolve to
//! this library root.

pub mod agent_tools;
pub mod agents;
pub mod app_install;
pub mod app_os;
pub mod app_package;
pub mod app_windows;
pub mod artifact_frames;
pub mod artifact_network;
pub mod attachment_documents;
pub mod boot_check;
pub mod brand;
pub mod branding;
pub mod browser;
pub mod chat_processes;
pub mod chat_shell;
pub mod checkpoints;
pub mod commands;
pub mod connector_runtime;
pub mod context_compact;
pub mod continue_reply;
pub mod conversation_export;
pub mod credentials;
pub mod db;
pub mod deck_pptx;
pub mod deck_pptx_parts;
pub mod deck_pptx_scene;
pub mod diagnostics;
pub mod dictation;
pub mod document_prompts;
pub mod draft_blocks;
pub mod draft_docx;
pub mod draft_export;
pub mod drop_grant;
pub mod encryption;
pub mod event_sink;
pub mod first_run_examples;
pub mod gallery;
pub mod guard_proxy;
pub mod imported_chat;
pub mod knowledge;
pub mod local_data;
pub mod logo;
pub mod mcp_oauth;
pub mod mcp_registry;
pub mod message_preview;
pub mod motion_export;
pub mod open_requests;
pub mod page_llm;
pub mod page_server;
pub mod paths;
pub mod quick_ask;
pub mod research;
pub mod search;
pub mod sheets;
pub mod skill_draft;
pub mod skills;
pub mod slide_charts;
pub mod slide_html;
pub mod slide_layouts;
pub mod slides_export;
pub mod starter_apps;
pub mod state;
pub mod stream_manager;
pub mod stream_persistence;
pub mod time;
pub mod tray;
pub mod updater;
pub mod validation;
pub mod vision;
pub mod web_page;
pub mod webview_args;
pub mod whiteboard;
pub mod workflows;
pub mod workspace_tools;
