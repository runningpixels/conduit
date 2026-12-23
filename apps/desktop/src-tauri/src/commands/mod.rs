//! Tauri command surface — split into domain modules.
//!
//! Each module owns a slice of the IPC surface. The `mod.rs` re-exports every
//! `#[tauri::command]` function so `main.rs`'s `use conduit_desktop::commands::*`
//! and `tauri::generate_handler![...]` continue to resolve.

pub mod agents;
pub mod app_inputs;
pub mod app_install;
pub mod app_os;
pub mod app_package;
pub mod app_settings;
pub mod apps;
pub mod artifact_frames;
pub mod artifact_network;
pub mod artifacts;
pub mod branding;
pub mod browser;
pub mod chat;
pub mod chat_shell;
pub mod checkpoints;
pub mod connectors;
pub mod dictation;
pub mod drafts;
pub mod examples;
pub mod knowledge;
pub mod memory;
pub mod motion;
pub mod page_llm;
pub mod page_storage;
pub mod projects;
pub mod prompts;
pub mod quick_ask;
pub mod research;
pub mod settings;
pub mod sheets;
pub mod skills;
pub mod slides;
pub mod tray;
pub mod whiteboards;
pub mod workflows;

pub use agents::*;
pub use app_inputs::*;
pub use app_install::*;
pub use app_os::*;
pub use app_package::*;
pub use app_settings::*;
pub use apps::*;
pub use artifact_frames::*;
pub use artifact_network::*;
pub use artifacts::*;
pub use branding::*;
pub use browser::*;
pub use chat::*;
pub use chat_shell::*;
pub use checkpoints::*;
pub use connectors::*;
pub use dictation::*;
pub use drafts::*;
pub use examples::*;
pub use knowledge::*;
pub use memory::*;
pub use motion::*;
pub use page_llm::*;
pub use page_storage::*;
pub use projects::*;
pub use prompts::*;
pub use quick_ask::*;
pub use research::*;
pub use settings::*;
pub use sheets::*;
pub use skills::*;
pub use slides::*;
pub use tray::*;
pub use whiteboards::*;
pub use workflows::*;
