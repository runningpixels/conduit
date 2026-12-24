//! C1: TypeScript schema generator.
//!
//! Rust is the canonical source of truth for every type that crosses the Tauri
//! IPC boundary. This binary regenerates the TypeScript bindings in
//! `packages/config-schema/src/generated/` from `provider_core::schema`.
//!
//! Run: `cargo run --example export_ts -p provider-core`
//!
//! `packages/config-schema`'s `check` script runs this and then `git diff
//! --exit-code src/generated` — the build fails if the committed bindings have
//! drifted from the Rust source.

use provider_core::schema::{
    AccentOverride, AgentGuardrails, AgentGuardrailsPatch, AppActivityEntry, AppActivityKind,
    AppCapabilities, AppCategory, AppChangeTarget, AppCreatedWith, AppDetail, AppError,
    AppGallerySource, AppInput, AppInputKind, AppInputTranslation, AppLlm, AppLlmSlot, AppManifest,
    AppModelChoice, AppModelSlots, AppNetwork, AppOrigin, AppOsPermissionState, AppOsState,
    AppPackageAbility, AppPackagePreview, AppPackageSite, AppPackageUpdate, AppProvenance,
    AppSettings, AppSettingsView, AppShareCheck, AppStorage, AppSummary, AppUsageDay, Artifact,
    ArtifactKind, AskUserField, Attachment, BlockOwner, BrandBundle, BrandConfig, BrandFonts,
    BrandIdentity, BrandLogo, BrandPalette, BrandRuntime, BrandThemes, BrandUpdater,
    BrowserAskReason, BrowserRequest, ChangedFile, CommandAskReason, CommandLevel, CommandRequest,
    ConnectorDefinition, ConnectorGrant, ConnectorPromptArgument, ConnectorPromptInfo,
    ConnectorResourceInfo, ConnectorRuntimeEvent, ConnectorVersion, ConsentDecision, ConsentPrompt,
    ContentAnnotation, Conversation, ConversationSummary, CredentialRequest, CredentialSummary,
    DeckDetail, DeckReplaceResult, DeckSlide, DeckSnapshotCause, DeckSnapshotSummary, DeckStage,
    DeckSummary, DraftBlock, DraftDetail, DraftExportFormat, DraftSnapshotCause,
    DraftSnapshotSummary, DraftSources, DraftStage, DraftSummary, FileChangeKind, GalleryApp,
    GenerationControls, GrantScope, GrantStatus, HandoffTokens, KeychainMode, LanguageSetting,
    LicenseClaims, LocalSearchBackend, Message, MessagePart, MessagePartKind, MessageRole,
    ModelImageInputOverride, ModelInfo, ModelPolicy, ModelPrice, ModelPriceOverride, OsCapability,
    OsPermission, OutlineSection, PageLlmGrant, PageLlmProviderGrant, PageLlmReply, PageLlmRequest,
    PageLlmState, PageStorageEntry, PageStorageUsage, PermissionLevel, PriceSource,
    PromptArguments, ProviderEndpointConfig, ProviderError, ProviderEvent, ProviderRequest,
    ProviderUsage, ReasoningEffort, ResearchBrief, ResearchBudget, ResearchDepth, ResearchMaterial,
    ResearchMaterialClaim, ResearchProgress, ResearchReportSummary, ResearchRun,
    ResearchRunUpdated, ResearchSource, ResearchSourceStatus, ResearchStatus, ResolvedModelPrice,
    ResourceBlock, ResourceRef, ResponseFormatHint, RetentionState, ReturnTokenBudget,
    RolloutChannel, SavedFile, SearchContextSize, SettingsPatch, SkippedResource,
    SlideReplaceCount, SlideSlot, SlideTheme, SlotEdit, StarterAppInfo, StorylineItem,
    SupportState, TenantConfig, TenantIdentity, Theme, ToolCallRecord, ToolCallStatus, ToolChoice,
    ToolDefinition, ToolKind, Transport, UndoUnavailable, UpdatePolicy, UserLocation,
    WebSearchDefaults, WebSearchFilters, WebSearchMode, WebSearchRequest, WorkflowComputerSettings,
};
use ts_rs::TS;

fn main() {
    // Message & content
    MessageRole::export().expect("export MessageRole");
    MessagePartKind::export().expect("export MessagePartKind");
    MessagePart::export().expect("export MessagePart");
    Message::export().expect("export Message");
    Conversation::export().expect("export Conversation");
    ConversationSummary::export().expect("export ConversationSummary");

    // Provider request/response
    ToolChoice::export().expect("export ToolChoice");
    GenerationControls::export().expect("export GenerationControls");
    ReasoningEffort::export().expect("export ReasoningEffort");
    ResponseFormatHint::export().expect("export ResponseFormatHint");
    ProviderRequest::export().expect("export ProviderRequest");
    ProviderUsage::export().expect("export ProviderUsage");
    HandoffTokens::export().expect("export HandoffTokens");
    ProviderError::export().expect("export ProviderError");
    AskUserField::export().expect("export AskUserField");
    BrowserAskReason::export().expect("export BrowserAskReason");
    BrowserRequest::export().expect("export BrowserRequest");
    CommandAskReason::export().expect("export CommandAskReason");
    CommandLevel::export().expect("export CommandLevel");
    CommandRequest::export().expect("export CommandRequest");
    provider_core::schema::ToolApprovalRequest::export().expect("export ToolApprovalRequest");
    FileChangeKind::export().expect("export FileChangeKind");
    ChangedFile::export().expect("export ChangedFile");
    UndoUnavailable::export().expect("export UndoUnavailable");
    SavedFile::export().expect("export SavedFile");
    ProviderEvent::export().expect("export ProviderEvent");

    // Image generation (t0-8).

    // Agent web search (M-WebSearch).
    WebSearchMode::export().expect("export WebSearchMode");
    LocalSearchBackend::export().expect("export LocalSearchBackend");
    SearchContextSize::export().expect("export SearchContextSize");
    ReturnTokenBudget::export().expect("export ReturnTokenBudget");
    WebSearchFilters::export().expect("export WebSearchFilters");
    UserLocation::export().expect("export UserLocation");
    WebSearchRequest::export().expect("export WebSearchRequest");
    WebSearchDefaults::export().expect("export WebSearchDefaults");
    ContentAnnotation::export().expect("export ContentAnnotation");

    // Tools
    PermissionLevel::export().expect("export PermissionLevel");
    ToolKind::export().expect("export ToolKind");
    ToolDefinition::export().expect("export ToolDefinition");
    ToolCallStatus::export().expect("export ToolCallStatus");
    ToolCallRecord::export().expect("export ToolCallRecord");

    // Artifacts
    ArtifactKind::export().expect("export ArtifactKind");
    Artifact::export().expect("export Artifact");

    // Apps
    AppCategory::export().expect("export AppCategory");
    AppOrigin::export().expect("export AppOrigin");
    AppNetwork::export().expect("export AppNetwork");
    AppStorage::export().expect("export AppStorage");
    AppLlm::export().expect("export AppLlm");
    AppCapabilities::export().expect("export AppCapabilities");
    OsCapability::export().expect("export OsCapability");
    OsPermission::export().expect("export OsPermission");
    AppOsState::export().expect("export AppOsState");
    AppOsPermissionState::export().expect("export AppOsPermissionState");
    AppCreatedWith::export().expect("export AppCreatedWith");
    AppInputKind::export().expect("export AppInputKind");
    AppInput::export().expect("export AppInput");
    AppInputTranslation::export().expect("export AppInputTranslation");
    AppManifest::export().expect("export AppManifest");
    AppSummary::export().expect("export AppSummary");
    AppDetail::export().expect("export AppDetail");
    AppChangeTarget::export().expect("export AppChangeTarget");
    AppProvenance::export().expect("export AppProvenance");
    AppGallerySource::export().expect("export AppGallerySource");
    AppPackageSite::export().expect("export AppPackageSite");
    AppPackageAbility::export().expect("export AppPackageAbility");
    AppPackagePreview::export().expect("export AppPackagePreview");
    AppPackageUpdate::export().expect("export AppPackageUpdate");
    GalleryApp::export().expect("export GalleryApp");
    AppShareCheck::export().expect("export AppShareCheck");
    PageStorageUsage::export().expect("export PageStorageUsage");
    StarterAppInfo::export().expect("export StarterAppInfo");

    // Slides
    DeckStage::export().expect("export DeckStage");
    DeckSnapshotCause::export().expect("export DeckSnapshotCause");
    StorylineItem::export().expect("export StorylineItem");
    SlideTheme::export().expect("export SlideTheme");
    SlideSlot::export().expect("export SlideSlot");
    SlotEdit::export().expect("export SlotEdit");
    SlideReplaceCount::export().expect("export SlideReplaceCount");
    DeckReplaceResult::export().expect("export DeckReplaceResult");
    DeckSlide::export().expect("export DeckSlide");
    DeckSummary::export().expect("export DeckSummary");
    DeckDetail::export().expect("export DeckDetail");
    DeckSnapshotSummary::export().expect("export DeckSnapshotSummary");

    // Writing
    DraftStage::export().expect("export DraftStage");
    BlockOwner::export().expect("export BlockOwner");
    OutlineSection::export().expect("export OutlineSection");
    DraftBlock::export().expect("export DraftBlock");
    DraftSummary::export().expect("export DraftSummary");
    DraftDetail::export().expect("export DraftDetail");
    DraftSources::export().expect("export DraftSources");
    ResearchReportSummary::export().expect("export ResearchReportSummary");
    ResearchMaterial::export().expect("export ResearchMaterial");
    ResearchMaterialClaim::export().expect("export ResearchMaterialClaim");
    DraftSnapshotCause::export().expect("export DraftSnapshotCause");
    DraftSnapshotSummary::export().expect("export DraftSnapshotSummary");
    DraftExportFormat::export().expect("export DraftExportFormat");

    // Research
    ResearchDepth::export().expect("export ResearchDepth");
    ResearchStatus::export().expect("export ResearchStatus");
    ResearchBudget::export().expect("export ResearchBudget");
    ResearchBrief::export().expect("export ResearchBrief");
    ResearchProgress::export().expect("export ResearchProgress");
    ResearchSourceStatus::export().expect("export ResearchSourceStatus");
    ResearchSource::export().expect("export ResearchSource");
    ResearchRun::export().expect("export ResearchRun");
    ResearchRunUpdated::export().expect("export ResearchRunUpdated");

    // Page model access (ADR-014).
    PageLlmGrant::export().expect("export PageLlmGrant");
    PageLlmState::export().expect("export PageLlmState");
    PageLlmRequest::export().expect("export PageLlmRequest");
    PageLlmReply::export().expect("export PageLlmReply");
    AppLlmSlot::export().expect("export AppLlmSlot");
    AppModelChoice::export().expect("export AppModelChoice");
    AppModelSlots::export().expect("export AppModelSlots");
    AppUsageDay::export().expect("export AppUsageDay");
    AppSettingsView::export().expect("export AppSettingsView");
    AppActivityKind::export().expect("export AppActivityKind");
    AppActivityEntry::export().expect("export AppActivityEntry");
    PageStorageEntry::export().expect("export PageStorageEntry");
    PageLlmProviderGrant::export().expect("export PageLlmProviderGrant");

    // Attachments
    RetentionState::export().expect("export RetentionState");
    Attachment::export().expect("export Attachment");

    // Tenant & connector
    TenantIdentity::export().expect("export TenantIdentity");
    ModelPolicy::export().expect("export ModelPolicy");
    TenantConfig::export().expect("export TenantConfig");

    // White-label brand config (local counterpart of TenantConfig).
    BrandPalette::export().expect("export BrandPalette");
    BrandThemes::export().expect("export BrandThemes");
    BrandLogo::export().expect("export BrandLogo");
    BrandIdentity::export().expect("export BrandIdentity");
    BrandFonts::export().expect("export BrandFonts");
    BrandBundle::export().expect("export BrandBundle");
    BrandUpdater::export().expect("export BrandUpdater");
    BrandRuntime::export().expect("export BrandRuntime");
    BrandConfig::export().expect("export BrandConfig");

    // User theme files (theming Phase 5)

    // Connectors
    Transport::export().expect("export Transport");
    ConnectorDefinition::export().expect("export ConnectorDefinition");
    RolloutChannel::export().expect("export RolloutChannel");
    SupportState::export().expect("export SupportState");
    ConnectorVersion::export().expect("export ConnectorVersion");
    GrantScope::export().expect("export GrantScope");
    GrantStatus::export().expect("export GrantStatus");
    ConnectorGrant::export().expect("export ConnectorGrant");

    // Phase 4 — MCP runtime / consent IPC
    ConsentDecision::export().expect("export ConsentDecision");
    ConsentPrompt::export().expect("export ConsentPrompt");

    // MCP resources & prompts in the composer (t0-9).
    ConnectorPromptArgument::export().expect("export ConnectorPromptArgument");
    ConnectorPromptInfo::export().expect("export ConnectorPromptInfo");
    ConnectorResourceInfo::export().expect("export ConnectorResourceInfo");
    ResourceRef::export().expect("export ResourceRef");
    SkippedResource::export().expect("export SkippedResource");
    ResourceBlock::export().expect("export ResourceBlock");
    PromptArguments::export().expect("export PromptArguments");
    ConnectorRuntimeEvent::export().expect("export ConnectorRuntimeEvent");

    // License
    LicenseClaims::export().expect("export LicenseClaims");

    // App shell config
    Theme::export().expect("export Theme");
    LanguageSetting::export().expect("export LanguageSetting");
    KeychainMode::export().expect("export KeychainMode");
    UpdatePolicy::export().expect("export UpdatePolicy");
    ProviderEndpointConfig::export().expect("export ProviderEndpointConfig");
    AgentGuardrails::export().expect("export AgentGuardrails");
    AgentGuardrailsPatch::export().expect("export AgentGuardrailsPatch");
    WorkflowComputerSettings::export().expect("export WorkflowComputerSettings");
    AccentOverride::export().expect("export AccentOverride");
    AppError::export()
        .and_then(|_| AppSettings::export())
        .expect("export AppSettings");
    SettingsPatch::export().expect("export SettingsPatch");
    ModelInfo::export().expect("export ModelInfo");
    ModelPrice::export().expect("export ModelPrice");
    PriceSource::export().expect("export PriceSource");
    ResolvedModelPrice::export().expect("export ResolvedModelPrice");
    ModelPriceOverride::export().expect("export ModelPriceOverride");
    ModelImageInputOverride::export().expect("export ModelImageInputOverride");
    CredentialRequest::export().expect("export CredentialRequest");
    CredentialSummary::export().expect("export CredentialSummary");

    println!("TypeScript bindings exported to packages/config-schema/src/generated/");
}
