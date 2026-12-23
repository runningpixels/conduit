import { forwardRef, useCallback, useEffect, useImperativeHandle, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { AppSettings, GenerationControls, MessageRole, ProviderRequest } from '@conduit/config-schema';
import { boardSelectionPrompt, dismissBoardSelection, getBoardSelection } from '../artifacts/whiteboard/boardSelection';
import {
  buildPromptArguments,
  needsArgumentDialog,
  sameResource,
  toResourceRef,
} from './connectorCapabilities';
import { McpPromptArgumentsDialog } from './McpPromptArgumentsDialog';
import { McpResourceConsentDialog } from './McpResourceConsentDialog';
import type {
  ConnectorPromptInfo,
  ConnectorResourceInfo,
  ResourceBlock,
  ResourceRef,
  SkippedResource,
} from '../ipc/contracts';
import type { ProviderUsage } from '@conduit/config-schema';
import type { ActiveTurn } from '../ipc/client';
import {
  cancelChatStream,
  getActiveTurn,
  compactConversation,
  steerChatStream,
  notifyUser,
  listLibraryAgents,
  redirectAgentCall,
  discoverConnector,
  getArtifact,
  getConnectorRuntimeStates,
  getConversation,
  getConversationCompaction,
  getConversationMessages,
  listReplyVersions,
  prepareRetry,
  type ReplyVersionInfo,
  selectReplyVersion,
  getMessageIdByRequest,
  invokeConnectorTool,
  listConnectorCapabilities,
  pickWorkspaceFolder,
  prepareMessageEdit,
  removeLastTurn,
  setConversationWorkspace,
  setConversationChatSettings,
  browserToolDefinitions,
  chatShellTools,
  getChatCommands,
  setChatCommands,
  changeChatCommandRule,
  getConversationBrowser,
  setConversationBrowser,
  setConversationBrowserPace,
  setConversationBrowserSites,
  startConnector,
  startChatStream,
  updateSettings,
  listSkills,
  listConversationSkills,
  setConversationSkills,
  getSkillPromptBlock,
  getConversationProject,
  getMemoryPromptBlock,
  listKnowledgeCollections,
  listConversationCollections,
  setConversationCollections,
  listConversationExcludedDocuments,
  setConversationDocumentExcluded,
  retrieveKnowledgeContext,
  acknowledgeConnectorResources,
  getConnectorPrompt,
  isConnectorResourceAcknowledged,
  listConnectorPrompts,
  listConnectorResources,
  readConnectorResources,
  startResearch,
  getDraftResearchMaterial,
  modelAcceptsImageInput,
  type ConversationCompaction,
} from '../ipc/client';
import type {
  WorkflowModel,
  Conversation,
  ConversationProject,
  SkillSummary,
  KnowledgeCollection,
  KnowledgeCitation,
  KnowledgeContext,
} from '../ipc/contracts';
import { ConfirmDialog } from '@conduit/ui';
import { AssistantMessage } from './AssistantMessage';
import { ReplyVersionSwitcher } from './ReplyVersionSwitcher';
import { AssistantArtifactStrip } from './ArtifactResultCard';
import { BotGlyph, CopyIcon, ForkIcon, PencilIcon, RetryIcon } from '../icons';
import { TurnModelLine, shouldShowModelLine } from './TurnModelLine';
import { isWorkflowBusyRefusal } from './turnRefusal';
import { InterruptedBanner } from './InterruptedBanner';
import { providerHueId } from '../lib/providerIdentity';
import { ChatMessageContent } from './ChatMessageContent';
import { detectArtifactCandidates, type ArtifactCandidate } from './artifactCandidates';
import { inlineArtifactIds } from './inlineArtifact';
import {
  artifactNetworkAvailable,
  CONDUIT_ARTIFACT_SYSTEM_APPENDIX,
  looksLikeArtifactCreationRequest,
} from './artifactPrompt';
import { isMotionTurn, motionSystemAppendix } from './motionPrompt';
import {
  composeSystemPrompt,
  joinExtraSystemSections,
  mergeGenerationControls,
  resolveUserInstructions,
  type ProjectInstructions,
} from './systemPrompt';
import type { KnowledgeRef, TurnAttachment } from './composerTypes';
import { UserTurnAttachments } from './UserTurnAttachments';
import { UserTurnKnowledgeRefs } from './UserTurnKnowledgeRefs';
import { UserTurnAgent } from './UserTurnAgent';
import { RoutineDialog } from '../agents/RoutineDialog';
import { ScheduleThisButton } from './ScheduleThisButton';
import { KnowledgeCitations } from './KnowledgeCitations';
import { modelAcceptsImages } from './modelAcceptsImages';
import {
  webSearchCreateDeveloperPromptFor,
  webFetchDeveloperPromptFor,
  webSearchDeveloperPromptFor,
  localWebSearchDeveloperPromptFor,
} from './webSearchDeveloperPrompt';
import {
  buildArtifactEditDeveloperPrompt,
  resolveFollowUpArtifactContext,
  type FollowUpArtifactContext,
} from './artifactFollowUpContext';
import { isImportedPage, savedAppContextFor } from '../apps/savedAppContext';
import type { Artifact, FileState } from '../ipc/contracts';
import {
  applyConnectorRuntimeEvent,
  applyProviderEvent,
  createAssistantStreamState,
  createContinuedStreamState,
  createReattachedStreamState,
  markInterrupted,
  toolCallAwaitsRuntimeFinish,
  type AssistantStreamState,
  type HandoffState,
} from './streamState';
import { AgentView, type MainChatState } from './AgentView';
import {
  findHandoffPath,
  OVERLAY_SELECTOR,
  pendingHelperApprovals,
  resolveAgentPath,
  runningHandoffs,
  type AgentViewTarget,
} from './agentViewModel';
import { localizeAgentPhase } from './agentPhaseLabel';
import { isWebSearchToolCall } from './SearchCallBlock';
import {
  excludeLiveAssistantTurns,
  hydrateAssistantTurn,
  upsertAssistantTurn,
  type ChatTurn,
} from './conversationHydration';
import { mergeProviderUsage, estimatePromptTokens, DEFAULT_COMPACT_THRESHOLD_PERCENT } from '../lib/contextWindows';
import { useContextWindow } from '../lib/useContextWindow';
import {
  formatCompactionDeveloperPrompt,
  historyForProviderRequest,
  splitTurnsAtCompaction,
} from './contextCompact';
import { dayRuleLabel, sameCalendarDay } from '../lib/dayGroup';
import { useFormatters, type Formatters } from '../i18n/formatters';
import type { StatusState } from './statusTypes';
import { makeStatus } from './statusTypes';
import { ChatErrorBoundary } from './ChatErrorBoundary';
import { Composer, type ComposerHandle } from './Composer';
import { ComposerModelPicker, type ComposerModelPickerHandle } from './ComposerModelPicker';
import { ResearchRunCard } from './research/ResearchRunCard';
import { researchUnavailableReasonId } from './researchAvailability';
import { useComposerAutosize } from './useComposerAutosize';
import { readSendWith } from '../shell/uiPrefs';
import { WebSearchConsentDialog } from '../workspace/settings/WebSearchConsentDialog';
import { WorkspaceToolsConsentDialog } from '../workspace/settings/WorkspaceToolsConsentDialog';
import { ImageGenerationConsentDialog } from '../workspace/settings/ImageGenerationConsentDialog';
import { looksLikeImageGenerationRequest } from './imageGenerationPrompt';
import { defaultImageModel } from './modelGeneratesImages';
import { resolveSearchBackend, resolveWebSearchForTurn, type SearchBackend } from './webSearchIntent';
import type { ConnectorCapability, ConnectorRuntimeEvent } from '../ipc/contracts';
import type { ToolDefinition } from '@conduit/config-schema';
import {
  applyToolSearch,
  buildConnectorToolCatalog,
  isConnectorCallable,
  makeInvokeConnectorToolRequest,
  type ConnectorToolBinding,
} from './connectorTools';
import {
  failedDocumentToolCalls,
  hadSuccessfulDocumentToolCalls,
  stripLeakedToolRecord,
  toolHistoryDeveloperPrompt,
  conversationWorkspaceDisabled,
  resolveActiveWorkspaceRoot,
  type HistoryNoteArtifact,
  isDeckTool,
  START_DECK_TOOL_NAME,
  isDocumentContentTool,
  hasSpreadsheetInScope,
  spreadsheetScopePrompt,
  hasWhiteboardInScope,
  whiteboardScopePrompt,
  selectBuiltinTurnTools,
  selectBuiltinWebTools,
  selectTurnWebTools,
  chatBrowserAllowed,
  dedupeToolsByName,
  type DocumentToolActivity,
} from './agentTools';
import type { CommandLevel } from '@conduit/config-schema';
import type { BrowserPace, ChatCommands, ConversationBrowser, DeckDetail, DraftDetail, ResearchMaterial } from '../ipc/contracts';
import { appPromptBody, appPromptLabel } from './appPrompt';
import { AppNote } from './AppNote';
import { deckDeveloperPrompt, deckSystemAppendix } from '../slides/deckPrompt';
import { draftDeveloperPrompt, draftSystemAppendix, type DraftPromptSources } from './draftPrompt';
import { isDraftTool, isDraftWriteTool, selectDraftTurnTools } from './draftTools';
import { draftSourcesOf, draftWebSearchActive } from '../writing/draftSources';
import { sectionPreviewsFromStream, type SectionPreview } from '../writing/sectionPreview';
import {
  activeDocumentWrite,
  documentWriteDetail,
  documentWriteLabel,
} from './documentWriteScan';
import { markDocumentWritesHeld, readDocumentWriteStreaming, recordDocumentWrite } from './streamingBehavior';
import { placeholderSections } from './documentBuild';
import {
  classifyDocumentTurnIntent,
  documentWriteDeveloperPromptFor,
  informationalDeveloperPromptFor,
  type DocumentTurnIntent,
} from './documentTurnIntent';
import { replyMadeNoDocument, turnAsksForDocument } from './noDocumentReply';
import { CONDUIT_BRAND_SYSTEM_APPENDIX, looksLikeBrandThemeRequest } from './brandPrompt';
import {
  createQueuedMessage,
  enqueue,
  listFor,
  remove,
  shift,
  type ConversationQueues,
} from './messageQueue';
import { allowUserBranding } from '../brand/buildFlags';
import { appName } from '../brand';
import type { Idea } from '../ideas/catalog';
import { getIdeaState, noteFirstMessage } from '../ideas/ideaState';
import { ideaById } from '../ideas/catalog';
import { resolveTurnDocumentScope } from './artifactFollowUpContext';
import { summarizeStreamState } from '../inspector/turnActivity';
import { IdeaGallery } from '../ideas/IdeaGallery';
import { YourAppsRow } from '../apps/YourAppsRow';
import type { AppSummary } from '../ipc/contracts';
import type { Capabilities } from '../ideas/capabilities';
import type { IdeaState } from '../ideas/ideaState';
import { useT, type Translate } from '../i18n';
import { ScheduledChatLine, scheduledFrom } from '../scheduled/ScheduledChatLine';
import { rejectionText } from '../workflows/CommandRuleList';
import { RunningProcesses } from './RunningProcesses';

export type { ChatTurn } from './conversationHydration';
export type { DocumentToolActivity } from './agentTools';

export interface ChatViewHandle {
  stopStreaming: () => void;
  copyLastAssistantMessage: () => Promise<boolean>;
  isStreaming: () => boolean;
  /// Scroll a message into view (used by FTS5 search navigation).
  scrollToMessage: (messageId: string) => void;
  /// Insert text at the composer cursor position (used by prompts library).
  insertPrompt: (text: string) => void;
  /// V7 — toggle conversation web-search (⌘⇧W / command palette).
  /// No-op when the composer's web toggle would not be visible.
  /// Stays on until the user turns it off.
  toggleWebSearch: () => void;
  /// V7 — fork the conversation at the current (last) turn (⌘⇧F / palette).
  /// Resolves true when a turn existed and the fork was requested.
  forkConversationHere: () => Promise<boolean>;
  /// Put version `position` of the last reply in use (Compare's "Use this one").
  selectReplyVersion: (userMessageId: string, position: number) => Promise<void>;
  /// Open Retry ▾ on the last reply (palette). False when there is none to retry.
  openRetryWithModel: () => boolean;
  /// t0-3 — begin editing the last user message (palette).
  editLastUserMessage: () => boolean;
  /// t0-6 — open the per-conversation chat settings popover (palette).
  openChatSettings: () => boolean;
  /// The document tool call whose arguments are streaming right now, raw.
  /// Read on demand by the document panel's live preview, so partial document
  /// text never has to travel through app state on every fragment.
  readActiveDocumentWrite: () => { toolName: string; argumentsText: string } | null;
  /// Replace the composer's text (an idea's prompt) and focus it.
  replacePrompt: (text: string) => void;
  /// The thread has no messages yet.
  isEmpty: () => boolean;
  /// M1 (t1-8, D13): a native window drop landed on the composer; forwarded
  /// so it attaches the paths the same way an HTML5 drop's files would.
  handleComposerDrop: (paths: string[]) => void;
  /** Read the skills and this chat's enabled ones again (a skill was just
   *  made from the chat and turned on outside the composer). */
  reloadSkills: () => void;
}

export interface RunStatus {
  conversationId: string;
  needsYou: boolean;
}

export interface ChatTranscript {
  turns: ChatTurn[];
  citations: Record<string, KnowledgeCitation[]>;
}

interface ChatViewProps {
  settings: AppSettings;
  /** Write provider + model in one settings update. The chat surface only
   *  ever changes these two fields, so it takes the specific capability
   *  rather than a general settings setter. */
  onSelectModel: (providerId: string, modelId: string, defaultBaseUrl?: string | null) => void;
  /** Record whether a model accepts images (`null` = automatic). */
  onSetModelImageInput?: (providerId: string, modelId: string, acceptsImages: boolean | null) => void;
  onStatus: (message: string | StatusState) => void;
  /// Active conversation id (owned by App; the history rail drives selection).
  /// `null` only briefly during boot before App ensures a conversation exists.
  conversationId: string | null;
  /** A file from the OS is hovering over a spot that will attach it to this
   *  chat's message (the native drag-drop never fires the composer's own
   *  drag-over on Windows, so the shell tells the composer to light up). */
  attachDropActive?: boolean;
  /// M2: the conversation's artifacts, for in-chat reference chips + promote
  /// affordances at the end of each assistant turn.
  artifacts: Artifact[];
  /// Document currently open in the panel — preferred when resolving edit
  /// follow-up context ("add urls to the document").
  activeArtifact?: Artifact | null;
  /// M2: per-artifact file-state, for the chip state dots.
  fileStateMap: Record<string, FileState>;
  /// M2: promote a detected fenced-block candidate to an artifact (App owns the
  /// create + setContent + open flow).
  onPromoteArtifact: (messageId: string, candidate: ArtifactCandidate) => void;
  /// M2: open an existing artifact in the DocumentPanel (chip click).
  onOpenArtifact: (artifactId: string) => void;
  /// After a completed assistant turn — refresh/open artifacts created via agent tools.
  onChatTurnComplete?: (streamState: AssistantStreamState) => void;
  /// Fired when a document create/edit tool starts or finishes argument streaming.
  onDocumentToolActivity?: (activity: DocumentToolActivity) => void;
  /// The Slides deck this chat is bound to. Its turns get the deck tools and
  /// prompt instead of the document ones.
  deck?: DeckDetail | null;
  /// A deck tool saved a change: the deck view re-reads the deck.
  onDeckChanged?: () => void;
  /// The deck tool the model is calling now, or null when it has finished.
  onDeckToolActivity?: (toolName: string | null) => void;
  /// Layout problems the deck frame measured (slide id → sentences), told to the model.
  deckLayoutNotes?: Record<string, string>;
  /// A note shown at the end of the thread, not sent (the layout check's leftovers).
  threadNote?: string | null;
  /// A button beside the thread note (a workflow's update: "Reload").
  threadAction?: { label: string; onClick: () => void } | null;
  /// Bump to read the thread again (a workflow added messages to this chat).
  threadRefresh?: number;
  /// The model turned this ordinary chat into a deck (start_deck succeeded).
  onDeckStarted?: () => void;
  /// The Writing draft this chat is bound to. Its turns get the draft tools
  /// and prompt instead of the document ones.
  draft?: DraftDetail | null;
  /// A draft tool saved a change: the studio re-reads the draft.
  onDraftChanged?: () => void;
  /// The draft tool the model is calling now, or null when it has finished.
  onDraftToolActivity?: (toolName: string | null) => void;
  /// The write_section calls still being written in this turn (empty when
  /// none): the studio previews them in the editor.
  onDraftPreview?: (previews: SectionPreview[]) => void;
  /// Bumps when the draft's sources changed elsewhere (its Sources tab):
  /// the chat re-reads its attached collections.
  draftSourcesRevision?: number;
  /// Open the draft's Sources tab (a source chip was clicked).
  onOpenDraftSources?: () => void;
  /// A finished Research card's "Write from this report".
  onWriteFromReport?: (runId: string, question: string) => void;
  /// Fired when the user requests to fork the conversation at a message.
  onForkConversation?: (conversationId: string, forkMessageId: string) => void;
  /// t0-3 — mid-thread edit forked a new conversation; switch + pending send.
  onEditForked?: (fork: Conversation, pendingText: string) => void;
  /// One-shot text to send after the conversation hydrates (edit-fork path).
  pendingSendText?: string | null;
  /// Clear `pendingSendText` after it has been consumed (or abandoned).
  onPendingSendConsumed?: () => void;
  /// The pending text starts a Research run (Home's Research chip).
  pendingSendResearch?: boolean;
  /// What the pending text asks to make (Home's maker tiles): `create` gives
  /// the turn the document tools, `image` the image tools, `motion` the
  /// document tools and the motion contract, `whiteboard` the whiteboard
  /// tools, in any language.
  pendingSendMake?: 'create' | 'image' | 'motion' | 'whiteboard' | null;
  /// An agent to pick in the composer (an agent card's "Ask"), once.
  pendingAgent?: { id: string; name: string } | null;
  /// Clear `pendingAgent` after it has been picked.
  onPendingAgentConsumed?: () => void;
  /// A turn changed the conversation's stored summary (a Research run sets the
  /// title from its question); the shell re-reads the chat list.
  onConversationChanged?: () => void;
  /// Whether this pane is the active workspace tab (`data-active` for CSS). Defaults true for tests.
  paneActive?: boolean;
  /// Open a settings section ('providers' | 'privacy' …) from the status line.
  onOpenSettings?: (tab?: string) => void;
  /// What the new-chat idea gallery draws from (ADR-011); absent hides it.
  ideaGallery?: { caps: Capabilities; state: IdeaState } | null;
  /// Saved apps for the new-chat "Your apps" row, most recently opened first.
  yourApps?: readonly AppSummary[];
  /// Ideas that have a ready-made starter app, and opening one.
  readyMadeIdeas?: ReadonlySet<string>;
  onOpenReadyMade?: (idea: Idea) => void;
  onOpenApp?: (id: string) => void;
  onAllApps?: () => void;
  /// UI revamp: a turn's step line was clicked — open Activity on it.
  onOpenActivity?: (turnId: string) => void;
  /// Compare the versions of the reply to this user message (the inspector).
  onOpenCompare?: (userMessageId: string) => void;
  /// The transcript for the inspector's Activity and Sources tabs: persisted
  /// turns plus the live one, and document citations per turn. Sent when the
  /// turns or their steps change, not on every streamed token.
  onTranscriptChange?: (transcript: ChatTranscript) => void;
  /// The one live request's chat and whether it is running or waiting on the
  /// user (an approval or a question) — for the chat list's status. `null`
  /// when nothing runs. Reported on change, also while another chat is open.
  onRunStatusChange?: (status: RunStatus | null) => void;
  onPickIdea?: (idea: Idea) => void;
  onMoreIdeas?: () => void;
  onHideIdeas?: () => void;
  /// Whether the settings sheet is open. Connectors are added there, so this
  /// toggling is the signal that the MCP prompt/resource lists may be stale.
  settingsOpen?: boolean;
  /** t1-8: the Documents sheet. Collections change there, so its closing is a
   *  refresh trigger for the composer's collection list, like Settings is. */
  documentsOpen?: boolean;
  /** Changes when the chat's project may have (moved, or its settings saved):
   *  the composer reads the project again. */
  projectKey?: string;
  /** Open the settings of the project (folder) the chat is in. */
  onOpenProjectSettings?: (folderId: string) => void;
  /// Renderer-only conversation → last-used provider map (sidebar row dots).
  /// Falls back to `settings.activeProvider` for per-turn hue + model line.
  convoProviders?: Record<string, string>;
  /// Slides studio dock: each assistant turn shows its reply, then one
  /// collapsed summary line for the thinking and tool calls. Hides the idea
  /// gallery and the new-chat greeting.
  compact?: boolean;
  /// Open a helper's agent view once this chat has loaded (a toast's Open, the
  /// Agents page): the hand-off recorded as agent call `callId`, at any depth.
  pendingAgentView?: { conversationId: string; callId: string; nonce: number } | null;
  onPendingAgentViewConsumed?: () => void;
  /// The helper whose agent view is open (its agent call id), or null on the
  /// main thread: the shell does not toast about the agent being watched.
  onAgentViewChange?: (view: { conversationId: string; callId: string } | null) => void;
  /** "Open task" on the line a scheduled run's chat starts with: the task's page. */
  onOpenScheduledTask?: (workflowId: string) => void;
  /** This chat was saved by a scheduled run (read from its metadata when it loads). */
  onScheduledChat?: (conversationId: string) => void;
}

/// Extracts a human-readable message from a Tauri `invoke` rejection.
/// Tauri commands returning `Result<T, String>` reject with the serialized
/// error (a plain string, or an object), not an `Error` instance — so
/// `error instanceof Error` is false and the generic "Stream failed" would
/// otherwise swallow the real reason. Fall back through the common shapes.
export function describeInvokeError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'string') return error;
  if (error && typeof error === 'object') {
    const value = error as { message?: unknown; error?: unknown };
    if (typeof value.message === 'string') return value.message;
    if (typeof value.error === 'string') return value.error;
    try {
      return JSON.stringify(error);
    } catch {
      return 'Stream failed';
    }
  }
  return 'Stream failed';
}

export function baseSystemPrompt(): string {
  return `You are a helpful assistant in the ${appName()} desktop shell.`;
}

export interface ChatRequestOverrides {
  generationControls?: GenerationControls | null;
  userInstructions?: string | null;
  /** The project the chat is in: its instructions stack between the app's and the chat's. */
  project?: ProjectInstructions | null;
  /** Journaled compaction summary injected as a developer prompt. */
  compactionSummary?: string | null;
  /** Enabled skills + workspace AGENTS.md (t1-4). */
  extraSystemSections?: string | null;
  /** The chat's Slides deck: deck prompts replace the document ones. */
  deck?: DeckDetail | null;
  /** Per slide id, the layout problems measured on it, as sentences for the model. */
  deckLayoutNotes?: Record<string, string>;
  /** The chat's Writing draft: draft prompts replace the document ones. */
  draft?: DraftDetail | null;
  /** The sources this draft turn uses (the prompt rules for them). */
  draftSources?: DraftPromptSources;
  /** Verified claims of the Research reports attached to the draft. */
  draftResearch?: ResearchMaterial[] | null;
  /** This chat's artifacts: the tool history names the documents earlier
   *  turns wrote by their artifact ids. */
  artifacts?: readonly HistoryNoteArtifact[];
  /** The turn is a motion page whatever its wording (an app-authored prompt). */
  motion?: boolean;
}

/**
 * The text a past turn contributes to the next request's history.
 *
 * History carries display text only — tool calls never reach it — and turns
 * with no text are dropped. The tools a turn called reach the model through
 * the developer prompt instead (`toolHistoryDeveloperPrompt`), never inside
 * the assistant's own text, where models copied them into new replies. A
 * record an earlier build left in a reply is stripped here.
 */
export function historyContentForTurn(turn: ChatTurn): string {
  return turn.role === 'assistant' ? stripLeakedToolRecord(turn.content) : turn.content;
}

export function buildProviderRequest(
  settings: AppSettings,
  prompt: string,
  history: ChatTurn[],
  conversationId: string,
  toolDefinitions: ToolDefinition[],
  followUpArtifact?: FollowUpArtifactContext,
  /// Hosted XOR local. Absent / null = no search on this turn.
  searchBackend?: SearchBackend | null,
  chatOverrides?: ChatRequestOverrides,
): ProviderRequest {
  const now = new Date().toISOString();
  const messages = history
    .map((turn) => ({ ...turn, content: historyContentForTurn(turn) }))
    .filter((turn) => {
      if (turn.role !== 'user' && turn.role !== 'assistant') return false;
      if (turn.content.trim() !== '') return true;
      // Image-only user turns still go to the provider.
      return turn.role === 'user' && (turn.attachments?.length ?? 0) > 0;
    })
    .map((turn) => {
      const parts: Array<{
        id: string;
        messageId: string;
        index: number;
        // D8: `knowledgeReference` rides in this same local part shape
        // (Rust's `MessagePartKind` gains the literal in parallel — see
        // docs/plans/documents-control.md D8). Never sent to a provider: the
        // Rust normaliser drops it before building the actual request.
        kind: 'text' | 'attachmentReference' | 'knowledgeReference';
        content?: string;
        mimeType?: string;
        attachmentId?: string;
        metadata?: Record<string, unknown>;
        createdAt: string;
      }> = [];
      if (turn.content.trim() !== '') {
        parts.push({
          id: `${turn.id}-part-0`,
          messageId: turn.id,
          index: 0,
          kind: 'text',
          content: turn.content,
          createdAt: now,
        });
      }
      for (const att of turn.attachments ?? []) {
        parts.push({
          id: `${turn.id}-att-${att.id}`,
          messageId: turn.id,
          index: parts.length,
          kind: 'attachmentReference',
          attachmentId: att.id,
          mimeType: att.mimeType,
          createdAt: now,
        });
      }
      for (const ref of turn.knowledgeRefs ?? []) {
        parts.push({
          id: `${turn.id}-kref-${ref.documentId}`,
          messageId: turn.id,
          index: parts.length,
          kind: 'knowledgeReference',
          metadata: {
            documentId: ref.documentId,
            title: ref.title,
            collectionId: ref.collectionId,
            collectionName: ref.collectionName,
          },
          createdAt: now,
        });
      }
      return {
        // Use each turn's own globally-unique id (UUID for new user turns, DB
        // primary key for reloaded turns) so re-sent history dedupes WITHIN a
        // conversation via `INSERT OR IGNORE`, but never collides ACROSS
        // conversations. The previous `msg-${index}` scheme reset to `msg-0`
        // for every conversation, so the second conversation's first user turn
        // silently failed the PK insert and its content was lost on reload.
        id: turn.id,
        conversationId,
        role: turn.role as MessageRole,
        parts,
        ...(turn.agent ? { metadata: { agent: turn.agent } } : {}),
        createdAt: now,
      };
    });
  // Creation intent is used only to gate tool visibility, the post-hoc warning,
  // and to suppress edit/informational developer prompts. We deliberately do NOT
  // inject a positive "you must create an artifact" developer prompt here: the
  // system appendix already states the contract, and a false-positive intent
  // match would otherwise pressure the model into creating an artifact on a
  // question turn (the original cause of the spurious "no artifact content"
  // warning).
  const deck = chatOverrides?.deck ?? null;
  const draft = deck ? null : (chatOverrides?.draft ?? null);
  // A chat bound to a deck or a draft: its own tools and prompts replace the
  // document ones, and no intent regex picks anything else.
  const bound = deck != null || draft != null;
  const isCreationIntent = !bound && looksLikeArtifactCreationRequest(prompt);
  // Gated separately from the artifact appendix (see brandPrompt.ts's module
  // comment for why): this appendix is only worth its tokens on a turn that
  // plausibly wants `write_brand_theme`, not on every turn. Also gated on
  // `allowUserBranding` (`brand/buildFlags.ts`) -- same reasoning as
  // `agentTools.ts`'s `selectBuiltinBrandTools`: a locked build can never
  // apply a `write_brand_theme` result, so this appendix's tokens (and the
  // tool itself, selected below from this same flag) would be spent
  // teaching the model about a capability the app cannot let the user use.
  const isBrandIntent = !bound && looksLikeBrandThemeRequest(prompt) && allowUserBranding;
  // The motion contract (motionPrompt.ts): a turn asking for an animation or
  // a video, or revising a motion page, so an edit keeps its header and scenes.
  const isMotionIntent = !bound && isMotionTurn(prompt, followUpArtifact?.content, chatOverrides?.motion);
  const searchActive = searchBackend === 'hosted' || searchBackend === 'local';
  // Hosted only: inject ProviderRequest.web_search. Local turns declare
  // web_search/web_fetch as function tools instead — never both.
  const webSearch =
    searchBackend === 'hosted'
      ? {
          enabled: true,
          searchContextSize: settings.webSearch.searchContextSize,
          ...(settings.webSearch.allowedDomains.length > 0 ||
          settings.webSearch.blockedDomains.length > 0
            ? {
                filters: {
                  ...(settings.webSearch.allowedDomains.length > 0
                    ? { allowedDomains: settings.webSearch.allowedDomains }
                    : {}),
                  ...(settings.webSearch.blockedDomains.length > 0
                    ? { blockedDomains: settings.webSearch.blockedDomains }
                    : {}),
                },
              }
            : {}),
          externalWebAccess: settings.webSearch.externalWebAccess,
          returnTokenBudget: settings.webSearch.returnTokenBudget,
          userLocation: settings.webSearch.userLocation,
          includeSources: settings.webSearch.includeSources,
        }
      : undefined;
  // A document in scope for this turn (`followUpArtifact`) takes the place of
  // the "answer in text only" prompt: a question about the open document is
  // still answered in text (the edit prompt says so), but a request worded as
  // a question — "can you make a nice chart in it?" — or in another language
  // must be able to change it.
  const infoDevPrompt =
    !bound && !isCreationIntent && !searchActive && !followUpArtifact
      ? informationalDeveloperPromptFor(prompt)
      : undefined;
  const editDevPrompt =
    !bound && !isCreationIntent && followUpArtifact
      ? buildArtifactEditDeveloperPrompt(followUpArtifact, prompt)
      : undefined;
  // A draft teaches its own search rule (draftSystemAppendix): the chat's
  // "answer in one or two sentences" search prompt would fight the draft.
  const webSearchDevPrompt = !searchActive || draft
    ? undefined
    : isCreationIntent
      ? webSearchCreateDeveloperPromptFor()
      : searchBackend === 'local'
        ? localWebSearchDeveloperPromptFor(settings.webSearch.localBackend)
        : webSearchDeveloperPromptFor();
  // Pages without search: a normal chat declares web_fetch whenever web
  // access is on, and the model must be told it may open a site the user names.
  const webFetchDevPrompt =
    !searchActive && !bound && toolDefinitions.some((tool) => tool.name === 'web_fetch')
      ? webFetchDeveloperPromptFor({ creating: isCreationIntent })
      : undefined;
  const compactionDevPrompt = chatOverrides?.compactionSummary?.trim()
    ? formatCompactionDeveloperPrompt(chatOverrides.compactionSummary)
    : undefined;
  const documentWriteDevPrompt = documentWriteDeveloperPromptFor(
    toolDefinitions.map((tool) => tool.name),
    {
      heldDocuments:
        readDocumentWriteStreaming(settings.activeProvider, settings.activeModel) === 'holds',
    },
  );
  const deckDevPrompt = deck ? deckDeveloperPrompt(deck, chatOverrides?.deckLayoutNotes) : undefined;
  const draftDevPrompt = draft ? draftDeveloperPrompt(draft, chatOverrides?.draftResearch) : undefined;
  const toolHistoryDevPrompt = toolHistoryDeveloperPrompt(history, chatOverrides?.artifacts);
  const developerPrompt =
    [
      compactionDevPrompt,
      toolHistoryDevPrompt,
      infoDevPrompt,
      editDevPrompt,
      bound ? undefined : documentWriteDevPrompt,
      deckDevPrompt,
      draftDevPrompt,
      webSearchDevPrompt,
      webFetchDevPrompt,
    ]
      .filter(Boolean)
      .join('\n\n') || undefined;
  const systemPrompt = composeSystemPrompt(
    [
      baseSystemPrompt(),
      ...(deck
        ? [deckSystemAppendix()]
        : draft
        ? [draftSystemAppendix(chatOverrides?.draftSources)]
        : searchActive && !isCreationIntent && !followUpArtifact
        ? []
        : [CONDUIT_ARTIFACT_SYSTEM_APPENDIX(toolDefinitions.map((tool) => tool.name), { network: artifactNetworkAvailable(settings) })]),
      ...(isBrandIntent ? [CONDUIT_BRAND_SYSTEM_APPENDIX()] : []),
      ...(isMotionIntent ? [motionSystemAppendix()] : []),
    ],
    resolveUserInstructions(settings, chatOverrides?.userInstructions, chatOverrides?.project),
    chatOverrides?.extraSystemSections,
  );

  const attachmentIds = [
    ...new Set(
      history.flatMap((turn) => (turn.attachments ?? []).map((att) => att.id)).filter(Boolean),
    ),
  ];

  return {
    requestId: crypto.randomUUID(),
    conversationId,
    modelId: settings.activeModel,
    messages,
    systemPrompt,
    developerPrompt,
    toolDefinitions,
    webSearch,
    ...(attachmentIds.length > 0 ? { attachments: attachmentIds } : {}),
    generationControls: draftStageControls(
      mergeGenerationControls(settings.generationControls, chatOverrides?.generationControls),
      draft,
    ),
  };
}

/**
 * A draft-stage turn writes one section per response: no parallel tool
 * calls, so each section runs (and shows in the editor) before the next is
 * written. Other turns keep their controls as they are.
 */
export function draftStageControls(
  controls: GenerationControls | undefined,
  draft: DraftDetail | null,
): GenerationControls | undefined {
  if (draft?.stage !== 'draft') return controls;
  return { ...(controls ?? {}), parallelToolCalls: false };
}

const HTML_ESCAPES: Record<string, string> = {
  '&': '&amp;',
  '<': '&lt;',
  '>': '&gt;',
  '"': '&quot;',
  "'": '&#39;',
};
const EMPTY_RESOURCE_BLOCK: ResourceBlock = { text: '', included: [], skipped: [] };

/**
 * Read this turn's attached MCP resources. Rust does the sanitizing — redaction,
 * the reinjection gate, and the size caps — so this only has to survive the call
 * failing outright, which must not cost the user their turn.
 */
async function readAttachedResources(refs: ResourceRef[]): Promise<ResourceBlock> {
  if (refs.length === 0) return EMPTY_RESOURCE_BLOCK;
  try {
    return await readConnectorResources(refs);
  } catch (err) {
    return {
      text: '',
      included: [],
      skipped: refs.map((r) => ({
        uri: r.uri,
        reason: err instanceof Error ? err.message : String(err),
      })),
    };
  }
}

const EMPTY_KNOWLEDGE_CONTEXT: KnowledgeContext = {
  text: '',
  citations: [],
  refusedTitles: [],
  unavailableCollections: [],
};

/**
 * Retrieve this turn's knowledge base context, fresh per turn against the
 * user's outgoing message -- never cached in state the way the skill/memory
 * prompt blocks are, since retrieved chunks are per-question and caching them
 * would inject the wrong ones into a later, unrelated turn.
 *
 * Skips the IPC call entirely when the conversation has no collections
 * attached AND no `#` references were picked for this turn: a user who never
 * opens the knowledge base must see zero calls and zero behavior change
 * (acceptance criterion 13). With references, D6 says the call goes ahead
 * even for a chat with no attached collections at all -- a reference can name
 * a document from a collection this chat never attached. Survives the call
 * failing outright the same way `readAttachedResources` does -- an empty
 * context, never a lost turn.
 */
/** The chat's own ids, then those its project adds. */
function withProjectIds(own: string[], fromProject: string[] | undefined): string[] {
  return [...own, ...(fromProject ?? []).filter((id) => !own.includes(id))];
}

/** The project the chat is in, or null (also when it can't be read). */
async function readConversationProject(conversationId: string): Promise<ConversationProject | null> {
  try {
    return await getConversationProject(conversationId);
  } catch {
    return null;
  }
}

async function readKnowledgeContext(
  conversationId: string | null,
  collectionIds: string[],
  query: string,
  documentIds: string[],
): Promise<KnowledgeContext> {
  if (!conversationId) return EMPTY_KNOWLEDGE_CONTEXT;
  if (collectionIds.length === 0 && documentIds.length === 0) return EMPTY_KNOWLEDGE_CONTEXT;
  try {
    return await retrieveKnowledgeContext(
      conversationId,
      query,
      documentIds.length > 0 ? documentIds : undefined,
    );
  } catch {
    return EMPTY_KNOWLEDGE_CONTEXT;
  }
}

/** Which browser card or question a reattached reply shows, as `<call>:<event kind>`. */
function browserPromptShown(state: AssistantStreamState | null): string | null {
  const call = state?.toolCalls.find((tc) => tc.browserApproval || tc.browserQuestion || tc.commandApproval || tc.importedApproval);
  if (!call) return null;
  const kind = call.commandApproval
    ? 'commandApprovalRequested'
    : call.importedApproval
      ? 'toolApprovalRequested'
    : call.browserApproval
      ? 'browserApprovalRequested'
      : 'browserQuestionRequested';
  return `${call.toolCallId}:${kind}`;
}

/** The reply the backend is running in a conversation, or null (also when it can't be asked). */
async function findRunningTurn(conversationId: string): Promise<ActiveTurn | null> {
  try {
    return await getActiveTurn(conversationId);
  } catch {
    return null;
  }
}

function escapeHtml(s: string): string {
  return s.replace(/[&<>"']/g, (c) => HTML_ESCAPES[c]);
}

/** Minimum gap between document-write progress updates sent to the panel. */
const DOCUMENT_PROGRESS_INTERVAL_MS = 250;
/** How often a streaming section's preview is handed to the studio. */
const DRAFT_PREVIEW_INTERVAL_MS = 80;

/** Derive agent loop phase from stream state and pending calls.
 *  Prefers backend-sent agent phase info when available (from ProviderEvent::AgentPhase
 *  events emitted by run_agent_turn in Rust). Falls back to frontend derivation when
 *  the backend hasn't sent phase info yet (e.g. during the initial provider round). */
function deriveAgentPhase(
  state: AssistantStreamState | null,
  pendingCalls: Set<string>,
  t: Translate,
  fmt: Formatters,
): AssistantStreamState['agentPhase'] | undefined {
  if (!state) return undefined;

  // A document whose arguments are still streaming outranks every other
  // phase, the backend's included: the backend only knows the round is
  // "thinking", and for the tens of seconds a large document takes that label
  // (or no label at all, once text has been produced) is what made the turn
  // look stuck.
  const write = activeDocumentWrite(state);
  if (write) {
    return {
      label: documentWriteLabel(write, t),
      round: state.agentPhase?.round ?? 1,
      totalRounds: state.agentPhase?.totalRounds,
      subPhase: 'writing_document',
      detail: documentWriteDetail(write, t, fmt),
    };
  }

  // Prefer backend-sent phase info when available.
  if (state.agentPhase) {
    // If the backend says we're in executing_tools but no pending calls remain,
    // the backend is still updating — trust the backend timestamp.
    return localizeAgentPhase(state.agentPhase, t);
  }

  if (!state.streaming && state.finishReason && pendingCalls.size === 0) {
    return undefined; // not in agent loop
  }
  if (pendingCalls.size > 0) {
    return {
      label: t('chat.view.agentPhase.runningTools', { count: pendingCalls.size }),
      round: 1,
      subPhase: 'executing_tools',
    };
  }
  if (state.streaming && state.blocks.length === 0 && state.toolCalls.length === 0) {
    return {
      label: t('chat.view.agentPhase.thinking'),
      round: 1,
      subPhase: 'thinking',
    };
  }
  if (state.streaming && state.toolCalls.length > 0) {
    // Still streaming with tool calls visible — in the "reviewing" sub-phase
    // between tool execution results and next content blocks.
    const anyComplete = state.toolCalls.some((tc) => tc.complete);
    if (anyComplete) {
      return {
        label: t('chat.view.agentPhase.reviewing'),
        round: 1,
        subPhase: 'reviewing',
      };
    }
  }
  return undefined;
}

function formatMsgTime(iso: string, fmt: Formatters): string {
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) return '';
  return fmt.wallClock(ms);
}

/** Session-scoped map of turn id → { provider, model }.
 *
 *  The backend does not persist provider/model per message (out of scope for
 *  V7 — §12 lists the renderer as the only changed surface), so mid-session
 *  provider/model switches are tracked here. Hydrated turns from previous
 *  sessions fall back to the conversation's last-used provider (§6.4
 *  degradation: the model line then shows on the first turn of such a
 *  conversation and at every switch within the current session). */
const sessionTurnProviders = new Map<string, { provider: string; model: string }>();

function recordSessionTurnProvider(turnId: string, provider: string, model: string): void {
  sessionTurnProviders.set(turnId, { provider, model });
}

/** `handleSend`'s optional first argument -- an app-authored/programmatic
 *  send, as opposed to the composer's own `prompt` state. Named so the t0-8
 *  M4 image-generation consent gate can stash and replay one without
 *  duplicating the shape (see `PendingChatSend`, `pendingImageGenerationSendRef`). */
interface HandleSendOverride {
  text: string;
  history: ChatTurn[];
  attachments?: TurnAttachment[];
  /** M3 (t1-8, D9): retry / edit-and-resend keep the original turn's `#`
   *  references rather than dropping them. */
  knowledgeRefs?: KnowledgeRef[];
  /** The library agent this turn is sent to (retry / edit keep the original's). */
  agent?: { id: string; name: string };
  /** Document intent for an app-authored prompt, whatever language it is in. */
  intent?: DocumentTurnIntent;
  /** One-off generation controls for this send, over the conversation's own
   *  (a key set to `undefined` clears that control). */
  generationControls?: GenerationControls;
  /** Start a Research run with this text instead of a normal reply. Only an
   *  explicit choice (the composer's Research toggle, Home's chip) sets this. */
  research?: boolean;
  /** The turn asks for an image whatever its wording (Home's Image tile). */
  image?: boolean;
  /** The turn asks for a motion page whatever its wording or language. */
  motion?: boolean;
  /** The turn asks for a whiteboard whatever its wording (Home's tile). */
  whiteboard?: boolean;
  /** Write this reply further instead of answering a new message: the last
   *  reply, cut off at the output limit. `text` is then the question it
   *  answers (it picks the turn's tools), and no user turn is added. */
  continueReply?: { turn: ChatTurn; messageId: string; requestId: string };
  /** Retry: send the stored question again under its own id, so the new
   *  reply answers the same message and no second copy is stored. */
  userTurnId?: string;
  /** Retry with another model: run this one turn on that provider and model.
   *  The chat's own model and Settings stay as they are. */
  turnModel?: { provider: string; model: string };
}

/** The exact arguments a deferred `handleSend(...)` call needs to resume
 *  after the t0-8 M4 pre-send image-generation consent dialog resolves. */
interface PendingChatSend {
  override?: HandleSendOverride;
  composerAttachments?: TurnAttachment[];
}

export const ChatView = forwardRef<ChatViewHandle, ChatViewProps>(function ChatView(
  {
    settings,
    onSelectModel,
    onSetModelImageInput,
    onStatus,
    conversationId,
    attachDropActive = false,
    artifacts,
    activeArtifact = null,
    fileStateMap,
    onPromoteArtifact,
    onOpenArtifact,
    onChatTurnComplete,
    onDocumentToolActivity,
    deck = null,
    onDeckChanged,
    onDeckToolActivity,
    deckLayoutNotes,
    threadNote = null,
    threadAction = null,
    threadRefresh = 0,
    onDeckStarted,
    draft = null,
    onDraftChanged,
    onDraftToolActivity,
    onDraftPreview,
    draftSourcesRevision = 0,
    onOpenDraftSources,
    onWriteFromReport,
    onForkConversation,
    onEditForked,
    pendingSendText = null,
    onPendingSendConsumed,
    pendingSendResearch = false,
    pendingSendMake = null,
    pendingAgent = null,
    onPendingAgentConsumed,
    onConversationChanged,
    paneActive = true,
    onOpenSettings,
    ideaGallery,
    yourApps = [],
    readyMadeIdeas,
    onOpenReadyMade,
    onOpenApp,
    onAllApps,
    onOpenActivity,
    onOpenCompare,
    onTranscriptChange,
    onRunStatusChange,
    onPickIdea,
    onMoreIdeas,
    onHideIdeas,
  settingsOpen = false,
  documentsOpen = false,
  projectKey = '',
  onOpenProjectSettings,
    convoProviders = {},
    compact = false,
    pendingAgentView = null,
    onPendingAgentViewConsumed,
    onAgentViewChange,
    onOpenScheduledTask,
    onScheduledChat,
  },
  ref,
) {
  const t = useT();
  const fmt = useFormatters();
  const activeContextWindow = useContextWindow(settings.activeProvider, settings.activeModel);
  // A draft's web search: its Sources tab, when chat web search may run.
  const draftWebOn = draft != null && !deck && draftWebSearchActive(draft, settings);
  /** The rules for the sources a draft turn uses. */
  const draftPromptSources = (): DraftPromptSources => ({
    webSearch: draftWebOn,
    documents:
      withProjectIds(enabledCollectionIdsRef.current, conversationProjectRef.current?.collectionIds)
        .length > 0,
  });
  /** The tool-teaching system appendix the token estimates count. */
  const turnSystemAppendix = (tools: ToolDefinition[]) =>
    deck
      ? deckSystemAppendix()
      : draft
      ? draftSystemAppendix(draftPromptSources())
      : CONDUIT_ARTIFACT_SYSTEM_APPENDIX(tools.map((tool) => tool.name), { network: artifactNetworkAvailable(settings) });
  /** The built-in tools for a turn. A deck or draft chat gets its own set;
   *  every other chat goes through the intent-based selection. */
  const selectTurnTools = (
    text: string,
    toolSettings: Parameters<typeof selectBuiltinTurnTools>[1],
    intent?: DocumentTurnIntent,
    imageOverride?: boolean,
    whiteboardOverride?: boolean,
  ): ToolDefinition[] => {
    // Folder access off for this chat: no workspace tool, even with a Settings default.
    const turnSettings = { ...toolSettings, chatWorkspaceDisabled: workspaceOffForChat };
    return draft && !deck
      ? selectDraftTurnTools(turnSettings, conversationWorkspaceRoot, draft.stage, draftWebOn)
      : selectBuiltinTurnTools(
          text,
          turnSettings,
          conversationWorkspaceRoot,
          intent,
          imageOverride,
          deck?.stage,
          undefined,
          undefined,
          hasSpreadsheetInScope(artifacts, activeArtifact),
          hasWhiteboardInScope(artifacts, activeArtifact),
          whiteboardOverride,
        ).tools;
  };
  const [turns, setTurns] = useState<ChatTurn[]>([]);
  const [prompt, setPrompt] = useState('');
  const [activeRequestId, setActiveRequestId] = useState<string | null>(null);
  /** The model the running turn uses (Retry can pick another than the chat's). */
  const [liveTurnModel, setLiveTurnModel] = useState<{ provider: string; model: string } | null>(null);
  /** Retry ▾ on the last reply, for the command palette to open. */
  const retryPickerRef = useRef<ComposerModelPickerHandle>(null);
  /** A reply found already running after a reload, which this window polls. */
  const [reattachedRequestId, setReattachedRequestId] = useState<string | null>(null);
  const [activeStream, setActiveStream] = useState<AssistantStreamState | null>(null);
  const [messageQueues, setMessageQueues] = useState<ConversationQueues>({});
  const [threadLoading, setThreadLoading] = useState(false);
  const [stuckToBottom, setStuckToBottom] = useState(true);
  const [showJumpPill, setShowJumpPill] = useState(false);
  const [editingTurnId, setEditingTurnId] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState('');
  const [editBusy, setEditBusy] = useState(false);
  /** Replies with more than one version (Retry keeps the earlier ones). */
  const [replyVersions, setReplyVersions] = useState<ReplyVersionInfo[]>([]);
  const [replyVersionsTick, setReplyVersionsTick] = useState(0);
  useEffect(() => {
    if (!conversationId || activeRequestId) return;
    let cancelled = false;
    void (async () => {
      let found: ReplyVersionInfo[] = [];
      try {
        found = await listReplyVersions(conversationId);
      } catch {
        /* no versions to show */
      }
      if (!cancelled) setReplyVersions(found ?? []);
    })();
    return () => {
      cancelled = true;
    };
  }, [conversationId, activeRequestId, turns.length, replyVersionsTick]);
  /// "Schedule this…" on a message one of the user's agents answered: that agent and the message.
  const [scheduling, setScheduling] = useState<{ agent: { id: string; name: string }; task: string } | null>(null);
  const [editConfirm, setEditConfirm] = useState<{
    messageId: string;
    text: string;
    kind: 'tip' | 'fork';
  } | null>(null);
  const [autoSend, setAutoSend] = useState<{
    text: string;
    history: ChatTurn[];
    research?: boolean;
    intent?: DocumentTurnIntent;
    image?: boolean;
    motion?: boolean;
    whiteboard?: boolean;
  } | null>(null);
  /** Set when the load consumed `pendingSendText` for this conversation. */
  const pendingConsumedForRef = useRef<string | null>(null);
  const editTextareaRef = useRef<HTMLTextAreaElement>(null);
  useComposerAutosize(editTextareaRef, editDraft);
  // Phase 7 / M-WebSearch: conversation-scoped search toggle. Visible only when
  // `settings.webSearchEnabled` is on; defaults to off on mount. Stays on until
  // the user clicks it off (no longer reset after each send).
  const [webSearchOn, setWebSearchOn] = useState(false);
  // Research mode: the next send starts a Research run. Explicit only (never
  // inferred from the prompt), and it turns itself off once a run has started.
  const [researchOn, setResearchOn] = useState(false);
  const pendingSendResearchRef = useRef(pendingSendResearch);
  pendingSendResearchRef.current = pendingSendResearch;
  const pendingSendMakeRef = useRef(pendingSendMake);
  pendingSendMakeRef.current = pendingSendMake;
  // Phase 7 / M-WebSearch: consent dialog for first-time chat-bar toggle.
  // If the user has already acknowledged via Settings, this never shows.
  // Session-only dismissal (same UX as diagnostics disclosure M6.5).
  const [showChatConsent, setShowChatConsent] = useState(false);
  const [chatConsentDismissed, setChatConsentDismissed] = useState(false);
  // t0-8 M4: pre-send consent gate for image generation, raised from
  // `handleSend` rather than a toggle handler (there is no toggle to
  // intercept -- image generation has no button). `showImageGenerationConsent`
  // is ordinary state (it only drives whether the dialog renders), but the two
  // flags the gate itself reads are refs, not state, and deliberately so:
  // `onAllow`/`onDeny` below resume the pending send by calling `handleSend`
  // again *synchronously*, from a closure created on an earlier render. A
  // `useState` setter's new value is not visible to that already-created
  // closure until a subsequent render -- which would either re-show the
  // dialog (denied) or omit the tool it was just granted for (allowed) on the
  // very send meant to resume. A ref's `.current` is one shared, mutable
  // object read live at the moment each function body executes, regardless of
  // which render created that function -- so the mutation below is visible to
  // the resumed call immediately.
  const [showImageGenerationConsent, setShowImageGenerationConsent] = useState(false);
  const imageGenerationConsentDismissedRef = useRef(false);
  const imageGenerationConsentGrantedThisSessionRef = useRef(false);
  const pendingImageGenerationSendRef = useRef<PendingChatSend | null>(null);
  /** Effective consent: the persisted setting OR'd with this session's local
   *  grant. A function, not a hoisted `const`, for the same reason the two
   *  refs above exist -- called fresh at each use site (inside `handleSend`,
   *  `loadToolDefinitions`, and the `contextTokens` estimate) rather than
   *  snapshotted once per render. */
  function imageGenerationConsented(): boolean {
    return settings.imageGenerationConsentAcknowledged || imageGenerationConsentGrantedThisSessionRef.current;
  }
  const [conversationWorkspaceRoot, setConversationWorkspaceRoot] = useState<string | null>(null);
  /** Folder access turned off for this chat (the folder chip's ×): not even
   *  the Settings default applies. Persisted in the conversation's metadata. */
  const [workspaceOffForChat, setWorkspaceOffForChat] = useState(false);
  /** This chat's browser ticks and site list (`metadata.browser`); null until loaded. */
  const [chatBrowser, setChatBrowser] = useState<ConversationBrowser | null>(null);
  const chatBrowserRef = useRef<ConversationBrowser | null>(null);
  chatBrowserRef.current = chatBrowser;
  /** The browser tools, fetched once per "Let it click and type" value. */
  const browserToolsCacheRef = useRef(new Map<string, Promise<ToolDefinition[]>>());
  useEffect(() => {
    setChatBrowser(null);
    if (!conversationId) return;
    let cancelled = false;
    // Through a resolved promise, so a command that throws (or a backend
    // without it) leaves the chat with the browser off instead of breaking it.
    Promise.resolve()
      .then(() => getConversationBrowser(conversationId))
      .then((browser) => {
        if (!cancelled) setChatBrowser(browser ?? null);
      })
      .catch(() => {
        if (!cancelled) setChatBrowser(null);
      });
    return () => {
      cancelled = true;
    };
  }, [conversationId]);
  /** This chat's command level and whether it can run commands here; null until loaded. */
  const [chatCommands, setChatCommandsState] = useState<ChatCommands | null>(null);
  const turnIdle = activeStream === null;
  useEffect(() => {
    setChatCommandsState(null);
    if (!conversationId || deck || draft) return;
    let cancelled = false;
    Promise.resolve()
      .then(() => getChatCommands(conversationId))
      .then((commands) => {
        if (!cancelled) setChatCommandsState(commands ?? null);
      })
      .catch(() => {
        if (!cancelled) setChatCommandsState(null);
      });
    return () => {
      cancelled = true;
    };
    // The folder and Settings switch can change under a chat: read again with
    // them, and after each turn (a card's "Always allow" adds a rule).
  }, [conversationId, deck, draft, conversationWorkspaceRoot, workspaceOffForChat, settings.workflowComputer?.chatCommands, turnIdle]);
  const [commandRuleError, setCommandRuleError] = useState<string | null>(null);
  /** Add or remove one of the chat folder's "always allow" rules. */
  async function handleCommandRuleChange(rule: string, add: boolean): Promise<boolean> {
    if (!conversationId) return false;
    setCommandRuleError(null);
    try {
      setChatCommandsState(await changeChatCommandRule(conversationId, rule, add));
      return true;
    } catch (error) {
      setCommandRuleError(rejectionText(error));
      return false;
    }
  }
  /** Save this chat's command level. */
  async function handleCommandsChange(level: CommandLevel) {
    if (!conversationId || !chatCommands) return;
    const previous = chatCommands;
    setChatCommandsState({ ...previous, level });
    try {
      setChatCommandsState(await setChatCommands(conversationId, level));
    } catch (error) {
      setChatCommandsState(previous);
      onStatus(error instanceof Error ? error.message : t('chat.commands.saveFailed'));
    }
  }
  /** The folder this chat's workspace tools use: its own, else the Settings default. */
  const activeWorkspaceRoot = resolveActiveWorkspaceRoot(conversationWorkspaceRoot, {
    ...settings,
    chatWorkspaceDisabled: workspaceOffForChat,
  });
  /** The active folder is the Settings default rather than one picked for this chat. */
  const workspaceFromSettings =
    activeWorkspaceRoot != null &&
    (!conversationWorkspaceRoot ||
      (settings.workspaceToolsEnabled === true &&
        settings.workspaceToolsConsentAcknowledged === true &&
        settings.workspaceRoot?.trim() === conversationWorkspaceRoot));
  const [conversationGenerationControls, setConversationGenerationControls] =
    useState<GenerationControls | null>(null);
  const [conversationUserInstructions, setConversationUserInstructions] = useState<string | null>(
    null,
  );
  const [discoveredSkills, setDiscoveredSkills] = useState<SkillSummary[]>([]);
  const [enabledSkillIds, setEnabledSkillIds] = useState<string[]>([]);
  /** Bumped to read the skills again (see `reloadSkills`). */
  const [skillsReloadToken, setSkillsReloadToken] = useState(0);
  const enabledSkillIdsRef = useRef<string[]>([]);
  enabledSkillIdsRef.current = enabledSkillIds;
  const [discoveredCollections, setDiscoveredCollections] = useState<KnowledgeCollection[]>([]);
  const [enabledCollectionIds, setEnabledCollectionIds] = useState<string[]>([]);
  const enabledCollectionIdsRef = useRef<string[]>([]);
  enabledCollectionIdsRef.current = enabledCollectionIds;
  /** The project (folder settings) the chat is in; read again before every send. */
  const [conversationProject, setConversationProject] = useState<ConversationProject | null>(null);
  const conversationProjectRef = useRef<ConversationProject | null>(null);
  conversationProjectRef.current = conversationProject;
  /** M2 (t1-8, D1/D2): documents this chat leaves out of retrieval. */
  const [excludedDocumentIds, setExcludedDocumentIds] = useState<string[]>([]);
  const excludedDocumentIdsRef = useRef<string[]>([]);
  excludedDocumentIdsRef.current = excludedDocumentIds;
  /** M3 (t1-8, D6/D7): `#`-picked document references for the next message,
   *  cleared on send like `attachedResources`. */
  const [composerKnowledgeRefs, setComposerKnowledgeRefs] = useState<KnowledgeRef[]>([]);
  const composerKnowledgeRefsRef = useRef<KnowledgeRef[]>([]);
  composerKnowledgeRefsRef.current = composerKnowledgeRefs;
  /** `@`-picked agent for the next message, cleared on send like the `#` references. */
  const [composerAgent, setComposerAgent] = useState<{ id: string; name: string } | null>(null);
  const composerAgentRef = useRef<{ id: string; name: string } | null>(null);
  composerAgentRef.current = composerAgent;
  useEffect(() => setComposerAgent(null), [conversationId]);
  /** The scheduled run that saved this chat, from its metadata. */
  const [scheduledRun, setScheduledRun] = useState<{ conversationId: string; workflowId: string } | null>(null);
  const onScheduledChatRef = useRef(onScheduledChat);
  onScheduledChatRef.current = onScheduledChat;
  // The model an agent turn runs on, for the status line: the agent's own,
  // read from the library once per agent. The chat's model is only what a
  // plain message uses.
  const [agentModels, setAgentModels] = useState<Record<string, WorkflowModel | null>>({});
  const lastUserAgent = (() => {
    for (let i = turns.length - 1; i >= 0; i--) if (turns[i].role === 'user') return turns[i].agent ?? null;
    return null;
  })();
  const statusAgent = composerAgent ?? lastUserAgent;
  const statusAgentId = statusAgent?.id ?? null;
  useEffect(() => {
    if (!statusAgentId || statusAgentId in agentModels) return;
    let cancelled = false;
    Promise.resolve()
      .then(() => listLibraryAgents())
      .then((list) => {
        if (cancelled || !Array.isArray(list)) return;
        setAgentModels((known) => ({
          ...known,
          ...Object.fromEntries(list.map((a) => [a.agent.id, a.agent.model ?? null])),
          [statusAgentId]: list.find((a) => a.agent.id === statusAgentId)?.agent.model ?? null,
        }));
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [statusAgentId, agentModels]);
  const statusAgentModel = statusAgent && agentModels[statusAgent.id] ? { name: statusAgent.name, ...agentModels[statusAgent.id]! } : null;
  // After the reset above, so a new chat's switch doesn't clear it.
  useEffect(() => {
    if (!pendingAgent) return;
    setComposerAgent(pendingAgent);
    onPendingAgentConsumed?.();
    requestAnimationFrame(() => composerRef.current?.focusPrompt());
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingAgent]);
  const [knowledgeReloadToken, setKnowledgeReloadToken] = useState(0);
  // Named documents/collections a just-sent turn's retrieval could not use --
  // refused by the reinjection gate, or a whole collection unsearchable this
  // turn. Cleared on the next send, same lifetime as `skippedResources`.
  const [knowledgeRefusedTitles, setKnowledgeRefusedTitles] = useState<string[]>([]);
  const [knowledgeUnavailableCollections, setKnowledgeUnavailableCollections] = useState<string[]>(
    [],
  );
  // Citations retrieved for a turn, keyed by that user turn's id -- arrives
  // after the turn is already in `turns`, mirroring `turnModelInfo`'s
  // side-channel-by-id shape rather than baking onto `ChatTurn` itself.
  const [turnCitations, setTurnCitations] = useState<Record<string, KnowledgeCitation[]>>({});
  // Attached MCP resources are per turn, not per conversation: they contribute
  // to the turn they were attached for and are cleared on send, so a large or
  // fast-changing resource never rides along silently on later turns.
  const [attachedResources, setAttachedResources] = useState<ResourceRef[]>([]);
  const attachedResourcesRef = useRef<ResourceRef[]>([]);
  attachedResourcesRef.current = attachedResources;
  const [skippedResources, setSkippedResources] = useState<SkippedResource[]>([]);
  const [mcpPrompts, setMcpPrompts] = useState<ConnectorPromptInfo[]>([]);
  const [mcpResources, setMcpResources] = useState<ConnectorResourceInfo[]>([]);
  const [mcpPromptNeedingArgs, setMcpPromptNeedingArgs] = useState<ConnectorPromptInfo | null>(null);
  const [mcpResourceNeedingConsent, setMcpResourceNeedingConsent] =
    useState<ConnectorResourceInfo | null>(null);
  const [mcpReloadToken, setMcpReloadToken] = useState(0);
  const [skillPromptBlock, setSkillPromptBlock] = useState('');
  const [memoryPromptBlock, setMemoryPromptBlock] = useState('');
  const [showWorkspaceConsent, setShowWorkspaceConsent] = useState(false);
  const [workspacePicking, setWorkspacePicking] = useState(false);
  const [compaction, setCompaction] = useState<ConversationCompaction | null>(null);
  const [showCompactedOriginals, setShowCompactedOriginals] = useState(false);
  const compactionRef = useRef<ConversationCompaction | null>(null);
  compactionRef.current = compaction;
  const threadRef = useRef<HTMLDivElement>(null);
  const sectionRef = useRef<HTMLElement>(null);
  /** The conversation whose messages `turns` holds (set when a load lands). */
  const loadedConversationRef = useRef<string | null>(null);
  const composerRef = useRef<ComposerHandle>(null);
  const stuckRef = useRef(true);
  const stickPrefRef = useRef<Record<string, boolean>>({});
  const currentConversationIdRef = useRef<string | null>(conversationId);
  const activeRequestRef = useRef<{ requestId: string; conversationId: string; isAgent: boolean } | null>(null);
  // Synchronous source of truth for the active stream's state. The `activeStream`
  // state mirrors it for render, but is updated by React async (and the ref that
  // synced to it via `useEffect` only caught up after paint — so the finally
  // block could read a state missing the last delta). Computing each event from
  // `streamStateRef` keeps the ref and state in lockstep, synchronously.
  const streamStateRef = useRef<AssistantStreamState | null>(null);
  // Deltas are rendered at most once per frame. Each one used to re-render the
  // whole live turn — re-parsing and re-highlighting a growing fence — so a
  // provider sending faster than that render could keep up with queued work the
  // UI fell further behind. The ref still advances on every event; only the
  // render is coalesced, and it reads the ref when the frame fires.
  const streamFrameRef = useRef<number | null>(null);
  const cancelStreamFrame = () => {
    if (streamFrameRef.current != null) {
      window.cancelAnimationFrame(streamFrameRef.current);
      streamFrameRef.current = null;
    }
  };
  const renderStreamNow = () => {
    cancelStreamFrame();
    setActiveStream(streamStateRef.current);
  };
  const renderStreamNextFrame = () => {
    if (streamFrameRef.current != null) return;
    streamFrameRef.current = window.requestAnimationFrame(() => {
      streamFrameRef.current = null;
      // The user may have switched chats since this was scheduled; that chat
      // must not be handed another conversation's live turn.
      if (activeRequestRef.current?.conversationId !== currentConversationIdRef.current) return;
      setActiveStream(streamStateRef.current);
    });
  };
  useEffect(() => cancelStreamFrame, []);
  const toolBindingsRef = useRef<Record<string, ConnectorToolBinding>>({});
  const providerToolByCallIdRef = useRef<Record<string, string>>({});
  /** Last document-write progress handed to the panel, for throttling. */
  const documentProgressSentRef = useRef<{ toolCallId: string; at: number; title?: string } | null>(
    null,
  );
  const pendingRuntimeCallsRef = useRef<Set<string>>(new Set());
  /** The section previews last handed to the studio, and the pending send. */
  const draftPreviewRef = useRef<{ timer: ReturnType<typeof setTimeout> | null; key: string }>({
    timer: null,
    key: '[]',
  });
  const onDraftPreviewRef = useRef(onDraftPreview);
  onDraftPreviewRef.current = onDraftPreview;
  /**
   * Hand the studio the write_section calls still being written, read from
   * the live stream. Argument fragments are batched (`throttle`); structural
   * events and the end of the turn send at once. Unchanged lists are not
   * sent again.
   */
  function emitDraftPreview(throttle: boolean) {
    const ref = draftPreviewRef.current;
    const send = () => {
      ref.timer = null;
      const previews = sectionPreviewsFromStream(streamStateRef.current);
      const key = JSON.stringify(previews);
      if (key === ref.key) return;
      ref.key = key;
      onDraftPreviewRef.current?.(previews);
    };
    if (throttle) {
      if (ref.timer == null) ref.timer = setTimeout(send, DRAFT_PREVIEW_INTERVAL_MS);
      return;
    }
    if (ref.timer != null) clearTimeout(ref.timer);
    send();
  }
  useEffect(
    () => () => {
      const ref = draftPreviewRef.current;
      if (ref.timer != null) clearTimeout(ref.timer);
      ref.timer = null;
    },
    [],
  );
  const onPendingSendConsumedRef = useRef(onPendingSendConsumed);
  onPendingSendConsumedRef.current = onPendingSendConsumed;
  const onStatusRef = useRef(onStatus);
  onStatusRef.current = onStatus;
  const messageQueuesRef = useRef(messageQueues);
  messageQueuesRef.current = messageQueues;
  const turnsRef = useRef(turns);
  /** Request ids of this session's turns that asked for a document
   *  (`turnAsksForDocument`): a reply to one that made none says so. */
  const documentAskedRequestsRef = useRef(new Set<string>());
  turnsRef.current = turns;
  /** When true, the in-flight handleSend finally must not auto-drain (Send now). */
  const skipNextDrainRef = useRef(false);
  const [agentPhase, setAgentPhase] = useState<AssistantStreamState['agentPhase']>(undefined);
  /** The live turn offers document tools to a model known to send documents
   *  all at once (`streamingBehavior.ts`). */
  const [activeTurnDocumentWriteHeld, setActiveTurnDocumentWriteHeld] = useState(false);
  /** Max tokens the active turn was sent with — not the setting, which a
   *  one-off retry can override. */
  const [activeTurnOutputLimit, setActiveTurnOutputLimit] = useState<number | undefined>(undefined);

  const queuedForConversation = listFor(messageQueues, conversationId);

  function enqueueFollowUp(text: string, attachments?: TurnAttachment[]) {
    if (!conversationId) return;
    const item = createQueuedMessage(text, attachments);
    setMessageQueues((current) => {
      const next = enqueue(current, conversationId, item);
      messageQueuesRef.current = next;
      return next;
    });
    setPrompt('');
    const count = listFor(messageQueuesRef.current, conversationId).length;
    onStatus(makeStatus(t('chat.view.status.queuedFollowUp', { count }), 'success', 'chat'));
  }

  function removeQueued(id: string) {
    if (!conversationId) return;
    setMessageQueues((current) => {
      const next = remove(current, conversationId, id);
      messageQueuesRef.current = next;
      return next;
    });
  }

  /** After a turn settles, send the next queued follow-up (FIFO, one at a time). */
  function maybeDrainNext(forConversationId: string) {
    if (currentConversationIdRef.current !== forConversationId) return;
    if (activeRequestRef.current) return;
    const { queues: nextQueues, item } = shift(messageQueuesRef.current, forConversationId);
    if (!item) return;
    messageQueuesRef.current = nextQueues;
    setMessageQueues(nextQueues);
    void handleSend({
      text: item.text,
      history: turnsRef.current,
      attachments: item.attachments,
    });
  }
  const maybeDrainNextRef = useRef(maybeDrainNext);
  maybeDrainNextRef.current = maybeDrainNext;

  // Chat-list status (UI revamp): report the live request's chat and whether
  // it waits on the user, only when that changes.
  const onRunStatusChangeRef = useRef(onRunStatusChange);
  onRunStatusChangeRef.current = onRunStatusChange;
  const lastRunStatusRef = useRef('');
  function reportRunStatus() {
    const active = activeRequestRef.current;
    const status: RunStatus | null = active?.conversationId
      ? { conversationId: active.conversationId, needsYou: summarizeStreamState(streamStateRef.current ?? undefined).needsYou }
      : null;
    const key = status ? `${status.conversationId}:${status.needsYou}` : '';
    if (key === lastRunStatusRef.current) return;
    lastRunStatusRef.current = key;
    onRunStatusChangeRef.current?.(status);
  }

  useEffect(() => {
    currentConversationIdRef.current = conversationId;
    if (activeRequestRef.current?.conversationId === conversationId) {
      setActiveRequestId(activeRequestRef.current.requestId);
      // Back to the chat whose turn is still running: put that turn on screen
      // now. Waiting for its next event left a turn that waits on the user
      // (an ask_user form) invisible, since nothing more arrives until they
      // answer it.
      renderStreamNow();
      return;
    }
    if (activeRequestRef.current?.conversationId !== conversationId) {
      setActiveRequestId(null);
      cancelStreamFrame();
      setActiveStream(null);
    }
  }, [conversationId]);

  // Load the active conversation's messages whenever the selection changes. A
  // null id (brief, during boot) leaves the thread empty.
  useEffect(() => {
    // The pending text was just consumed by the load below (the parent clears
    // it): that is not a new selection, so don't reload. Reloading here raced
    // the send it had just started: the fresh list came back before the new
    // user message was saved and wiped it from the thread.
    if (!pendingSendText && pendingConsumedForRef.current === conversationId) {
      pendingConsumedForRef.current = null;
      return;
    }
    pendingConsumedForRef.current = null;
    if (!conversationId) {
      setTurns([]);
      setConversationWorkspaceRoot(null);
      setWorkspaceOffForChat(false);
      setConversationGenerationControls(null);
      setConversationUserInstructions(null);
      setDiscoveredSkills([]);
      setEnabledSkillIds([]);
      setSkillPromptBlock('');
      setCompaction(null);
      setShowCompactedOriginals(false);
      setThreadLoading(false);
      return;
    }
    const pref = stickPrefRef.current[conversationId];
    stuckRef.current = pref !== false;
    setStuckToBottom(stuckRef.current);
    setShowJumpPill(false);
    setEditingTurnId(null);
    setEditConfirm(null);
    setShowCompactedOriginals(false);

    let cancelled = false;
    setThreadLoading(true);
    void (async () => {
      try {
        const [messages, conversation, latestCompaction, running] = await Promise.all([
          getConversationMessages(conversationId),
          getConversation(conversationId),
          getConversationCompaction(conversationId),
          findRunningTurn(conversationId),
        ]);
        if (!cancelled) {
          const nextTurns = (
            await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))
          ).filter((t): t is ChatTurn => t !== null);
          // A reply the backend still runs that this window doesn't know of (a
          // reload lost its request id) is live too: don't show its partial
          // saved turn as a finished one.
          const reattach = activeRequestRef.current ? null : running;
          const liveRequestId =
            activeRequestRef.current?.requestId ??
            streamStateRef.current?.requestId ??
            reattach?.requestId ??
            null;
          const visible = excludeLiveAssistantTurns(nextTurns, liveRequestId);
          setTurns(visible);
          loadedConversationRef.current = conversationId;
          if (reattach) {
            activeRequestRef.current = {
              requestId: reattach.requestId,
              conversationId,
              isAgent: true,
            };
            streamStateRef.current = createReattachedStreamState(
              reattach.requestId,
              reattach.pendingAskUser,
              reattach.pendingBrowser,
            );
            reportRunStatus();
            setActiveRequestId(reattach.requestId);
            renderStreamNow();
            setReattachedRequestId(reattach.requestId);
          }
          setCompaction(latestCompaction);
          setConversationWorkspaceRoot(conversation?.workspaceRoot?.trim() || null);
          setWorkspaceOffForChat(conversationWorkspaceDisabled(conversation?.metadata));
          const fromTask = scheduledFrom(conversation?.metadata);
          setScheduledRun(fromTask ? { conversationId, workflowId: fromTask.workflowId } : null);
          if (fromTask) onScheduledChatRef.current?.(conversationId);
          setConversationGenerationControls(conversation?.generationControls ?? null);
          setConversationUserInstructions(conversation?.userInstructions ?? null);
          const pending = pendingSendText?.trim();
          if (pending) {
            pendingConsumedForRef.current = conversationId;
            onPendingSendConsumedRef.current?.();
            setAutoSend({
              text: pending,
              history: visible,
              ...(pendingSendResearchRef.current ? { research: true } : {}),
              ...(pendingSendMakeRef.current === 'create' ? { intent: 'create' as const } : {}),
              ...(pendingSendMakeRef.current === 'motion' ? { intent: 'create' as const, motion: true } : {}),
              ...(pendingSendMakeRef.current === 'whiteboard' ? { whiteboard: true } : {}),
              ...(pendingSendMakeRef.current === 'image' ? { image: true } : {}),
            });
          }
        }
      } catch (error) {
        if (!cancelled) {
          onStatusRef.current(
            error instanceof Error ? error.message : t('chat.view.status.failedToLoadConversation'),
          );
        }
      } finally {
        if (!cancelled) setThreadLoading(false);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [conversationId, pendingSendText]);

  // A reply this window found already running (see the load above) streams
  // nothing into it, so ask the backend until it ends or its question changes.
  useEffect(() => {
    if (!reattachedRequestId) return;
    let stopped = false;
    const timer = window.setInterval(() => {
      void (async () => {
        const held = activeRequestRef.current;
        if (held?.requestId !== reattachedRequestId) {
          // Stopped from here, or replaced by a new send.
          setReattachedRequestId(null);
          return;
        }
        // The turn's own chat, which may not be the one on screen.
        const conversationId = held.conversationId;
        const live = await findRunningTurn(conversationId);
        if (stopped || activeRequestRef.current?.requestId !== reattachedRequestId) return;
        if (live?.requestId === reattachedRequestId) {
          const held = streamStateRef.current;
          const shown = [
            held?.askUser?.toolCallId ?? null,
            browserPromptShown(held),
          ].join('|');
          const now = [
            live.pendingAskUser?.toolCallId ?? null,
            live.pendingBrowser ? `${live.pendingBrowser.toolCallId}:${live.pendingBrowser.event.kind}` : null,
          ].join('|');
          if (now !== shown) {
            streamStateRef.current = createReattachedStreamState(
              reattachedRequestId,
              live.pendingAskUser,
              live.pendingBrowser,
            );
            if (currentConversationIdRef.current === conversationId) renderStreamNow();
          }
          return;
        }
        // The turn ended: show what it saved.
        setReattachedRequestId(null);
        activeRequestRef.current = null;
        streamStateRef.current = null;
        reportRunStatus();
        if (currentConversationIdRef.current !== conversationId) return;
        cancelStreamFrame();
        setActiveStream(null);
        setActiveRequestId(null);
        try {
          const messages = await getConversationMessages(conversationId);
          const hydrated = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
            (turn): turn is ChatTurn => turn !== null,
          );
          if (currentConversationIdRef.current === conversationId) setTurns(hydrated);
        } catch {
          /* the next open of this chat shows it */
        }
      })();
    }, 1500);
    return () => {
      stopped = true;
      window.clearInterval(timer);
    };
  }, [reattachedRequestId]);

  // A workflow added messages to this chat while it is open: read them. Not
  // while a reply is streaming (the stream owns the thread then).
  const lastThreadRefreshRef = useRef(threadRefresh);
  useEffect(() => {
    if (threadRefresh === lastThreadRefreshRef.current) return;
    lastThreadRefreshRef.current = threadRefresh;
    if (!conversationId || activeRequestRef.current) return;
    let cancelled = false;
    void getConversationMessages(conversationId)
      .then((messages) => Promise.all(messages.map((m) => hydrateAssistantTurn(m))))
      .then((hydrated) => {
        if (!cancelled && !activeRequestRef.current) {
          setTurns(hydrated.filter((turn): turn is ChatTurn => turn !== null));
        }
      })
      .catch(() => {
        // The next open of this chat shows them.
      });
    return () => {
      cancelled = true;
    };
  }, [threadRefresh, conversationId]);

  useEffect(() => {
    let cancelled = false;
    void (async () => {
      try {
        const [prompts, resources] = await Promise.all([
          listConnectorPrompts(),
          listConnectorResources(),
        ]);
        if (!cancelled) {
          setMcpPrompts(prompts);
          setMcpResources(resources);
        }
      } catch {
        // A connector that is not running yet is the normal case, not an
        // error worth a status line: the pickers simply stay empty.
        if (!cancelled) {
          setMcpPrompts([]);
          setMcpResources([]);
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [mcpReloadToken, settingsOpen]);

  useEffect(() => {
    if (!conversationId) return;
    let cancelled = false;
    void (async () => {
      try {
        const [listed, enabled] = await Promise.all([
          listSkills(conversationWorkspaceRoot),
          listConversationSkills(conversationId),
        ]);
        if (!cancelled) {
          setDiscoveredSkills(listed);
          setEnabledSkillIds(enabled);
        }
      } catch (error) {
        if (!cancelled) {
          onStatusRef.current(
            error instanceof Error ? error.message : t('chat.view.status.failedToLoadSkills'),
          );
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [conversationId, conversationWorkspaceRoot, skillsReloadToken]);

  // Knowledge base collections + this conversation's attachments. Unlike the
  // skills discovery effect above (keyed only on conversationId/workspaceRoot,
  // a known staleness bug this deliberately does not repeat), this is keyed on
  // `settingsOpen` too -- exactly like the MCP prompts/resources effect just
  // above -- plus `knowledgeReloadToken` for an explicit manual refresh. A
  // user who imports a document, closes Settings, and returns to the composer
  // must see the collection immediately, not after a reload.
  useEffect(() => {
    if (!conversationId) return;
    let cancelled = false;
    void (async () => {
      try {
        const [listed, enabled, excludedDocs] = await Promise.all([
          listKnowledgeCollections(),
          listConversationCollections(conversationId),
          listConversationExcludedDocuments(conversationId),
        ]);
        if (!cancelled) {
          setDiscoveredCollections(listed);
          setEnabledCollectionIds(enabled);
          setExcludedDocumentIds(excludedDocs);
        }
      } catch (error) {
        if (!cancelled) {
          onStatusRef.current(
            error instanceof Error ? error.message : t('chat.view.status.failedToLoadCollections'),
          );
        }
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [conversationId, settingsOpen, documentsOpen, knowledgeReloadToken, draftSourcesRevision]);

  useEffect(() => {
    setConversationProject(null);
    if (!conversationId) return;
    let cancelled = false;
    void readConversationProject(conversationId).then((project) => {
      if (!cancelled) setConversationProject(project);
    });
    return () => {
      cancelled = true;
    };
  }, [conversationId, settingsOpen, projectKey]);

  const projectSkillIds = conversationProject?.skillIds;
  useEffect(() => {
    if (!conversationId) {
      setSkillPromptBlock('');
      return;
    }
    let cancelled = false;
    void getSkillPromptBlock(withProjectIds(enabledSkillIds, projectSkillIds), conversationWorkspaceRoot)
      .then((block) => {
        if (!cancelled) setSkillPromptBlock(block);
      })
      .catch(() => {
        if (!cancelled) setSkillPromptBlock('');
      });
    return () => {
      cancelled = true;
    };
  }, [conversationId, enabledSkillIds, projectSkillIds, conversationWorkspaceRoot]);

  useEffect(() => {
    let cancelled = false;
    void getMemoryPromptBlock()
      .then((block) => {
        if (!cancelled) setMemoryPromptBlock(block);
      })
      .catch(() => {
        if (!cancelled) setMemoryPromptBlock('');
      });
    return () => {
      cancelled = true;
    };
  }, [settings.memoryEnabled, conversationId]);

  const STICK_THRESHOLD_PX = 48;

  function measureStuck(el: HTMLDivElement): boolean {
    return el.scrollHeight - el.scrollTop - el.clientHeight <= STICK_THRESHOLD_PX;
  }

  // Only the reader can unstick the thread from the bottom. A scroll event that
  // follows the thread's own jump, measured after the content has grown again,
  // reads as "scrolled up" and would stop it following; so a scroll counts as
  // the reader's only after they wheel, touch, click or press a key in it.
  const readerScrollingRef = useRef(false);
  function scrollThreadToBottom(el: HTMLDivElement) {
    readerScrollingRef.current = false;
    el.scrollTop = el.scrollHeight;
  }

  function jumpToBottom() {
    const el = threadRef.current;
    if (!el) return;
    scrollThreadToBottom(el);
    stuckRef.current = true;
    setStuckToBottom(true);
    setShowJumpPill(false);
    if (conversationId) stickPrefRef.current[conversationId] = true;
  }

  useEffect(() => {
    const el = threadRef.current;
    if (!el) return;
    function onReaderInput() {
      readerScrollingRef.current = true;
    }
    function onScroll() {
      if (!el) return;
      const stuck = measureStuck(el);
      if (!stuck && !readerScrollingRef.current) return;
      stuckRef.current = stuck;
      setStuckToBottom(stuck);
      if (conversationId) stickPrefRef.current[conversationId] = stuck;
      if (stuck) setShowJumpPill(false);
    }
    const readerEvents = ['wheel', 'touchstart', 'pointerdown', 'keydown'] as const;
    for (const type of readerEvents) el.addEventListener(type, onReaderInput, { passive: true });
    el.addEventListener('scroll', onScroll, { passive: true });
    return () => {
      for (const type of readerEvents) el.removeEventListener(type, onReaderInput);
      el.removeEventListener('scroll', onScroll);
    };
  }, [conversationId]);

  // A chat opened from another page (Home's "Continue") lays out after the
  // jump to the bottom ran, so keep a stuck thread at the bottom whenever it
  // or its content changes size.
  useEffect(() => {
    const el = threadRef.current;
    if (!el || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      if (stuckRef.current) scrollThreadToBottom(el);
    });
    observer.observe(el);
    if (el.firstElementChild) observer.observe(el.firstElementChild);
    return () => observer.disconnect();
  }, [conversationId]);

  // Auto-scroll only while the user is stuck to the bottom.
  useEffect(() => {
    const el = threadRef.current;
    if (!el) return;
    if (stuckRef.current) {
      scrollThreadToBottom(el);
      setShowJumpPill(false);
    } else if (activeStream || activeRequestId != null) {
      setShowJumpPill(true);
    }
  }, [turns, activeStream, activeRequestId]);

  // ── The agent view ─────────────────────────────────────────────────────
  // One helper's own transcript in place of the thread, found again in the
  // turn's state on every render so it stays live. The turn is the live one
  // or a saved one; while a finished live turn is being saved it is briefly
  // in neither, so the last state found stands in.
  const [agentView, setAgentView] = useState<AgentViewTarget | null>(null);
  const agentViewRef = useRef(agentView);
  agentViewRef.current = agentView;
  const [redirectError, setRedirectError] = useState<string | null>(null);
  /** The main thread's scroll position when the view opened, restored on the way back. */
  const mainScrollRef = useRef<{ top: number; stuck: boolean } | null>(null);
  const lastAgentTurnRef = useRef<AssistantStreamState | null>(null);
  const agentViewTurn = (() => {
    if (!agentView) return null;
    if (activeStream?.requestId === agentView.requestId) return activeStream;
    const saved =
      turns.find((turn) => turn.id === agentView.turnKey && turn.streamState)?.streamState ??
      turns.find((turn) => turn.streamState?.requestId === agentView.requestId)?.streamState;
    if (saved) return saved;
    const last = lastAgentTurnRef.current;
    return last?.requestId === agentView.requestId ? last : null;
  })();
  lastAgentTurnRef.current = agentViewTurn;
  const agentLevels = agentView && agentViewTurn ? resolveAgentPath(agentViewTurn, agentView.path) : null;
  const viewedHelper: HandoffState | null = agentLevels ? agentLevels[agentLevels.length - 1].handoff : null;
  const agentViewKey = agentView && agentLevels ? `${agentView.requestId}:${agentView.path.join('/')}` : '';

  useEffect(() => {
    setAgentView(null);
    mainScrollRef.current = null;
    setRedirectError(null);
  }, [conversationId]);

  /** Open a helper's view (or another level of it). The main thread's scroll is kept. */
  const openAgentView = useCallback((target: AgentViewTarget) => {
    const el = threadRef.current;
    if (!agentViewRef.current && el) mainScrollRef.current = { top: el.scrollTop, stuck: stuckRef.current };
    setRedirectError(null);
    setAgentView(target);
  }, []);

  /** Show the path's first `depth` levels; 0 is the main thread. */
  const navigateAgentView = useCallback((depth: number) => {
    setRedirectError(null);
    setAgentView((view) => (view && depth > 0 ? { ...view, path: view.path.slice(0, depth) } : null));
  }, []);
  const agentViewBack = useCallback(() => {
    navigateAgentView(Math.max(0, (agentViewRef.current?.path.length ?? 0) - 1));
  }, [navigateAgentView]);

  // A view that opens starts at the live end of a running helper, at the top
  // of a finished one; going back puts the thread where it was.
  useLayoutEffect(() => {
    const el = threadRef.current;
    if (!el) return;
    if (agentViewKey) {
      const live = viewedHelper?.status === 'running';
      stuckRef.current = live;
      setStuckToBottom(live);
      setShowJumpPill(false);
      if (live) scrollThreadToBottom(el);
      else el.scrollTop = 0;
      return;
    }
    const saved = mainScrollRef.current;
    if (!saved) return;
    mainScrollRef.current = null;
    stuckRef.current = saved.stuck;
    setStuckToBottom(saved.stuck);
    if (conversationId) stickPrefRef.current[conversationId] = saved.stuck;
    if (saved.stuck) scrollThreadToBottom(el);
    else el.scrollTop = saved.top;
    // Only a change of view moves the thread; the helper is read as it is then.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [agentViewKey]);

  // Esc goes back a level, unless it belongs to something else: a field with
  // text in it, or an open dialog or menu. Taken in the capture phase so the
  // shell's own Escape (stop the reply, close a panel) never sees it.
  useEffect(() => {
    if (!agentViewKey || !paneActive) return;
    function onKeyDown(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented || event.isComposing) return;
      const target = event.target instanceof Node ? event.target : null;
      const pane = sectionRef.current;
      if (target && target !== document.body && pane && !pane.contains(target)) return;
      const focused = document.activeElement;
      if (
        (focused instanceof HTMLInputElement || focused instanceof HTMLTextAreaElement) &&
        focused.value.trim() !== ''
      ) {
        return;
      }
      if (document.querySelector(OVERLAY_SELECTOR)) {
        return;
      }
      event.preventDefault();
      event.stopPropagation();
      event.stopImmediatePropagation();
      agentViewBack();
    }
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [agentViewKey, paneActive, agentViewBack]);

  // The shell asked for a helper's view (a toast's Open, the Agents page):
  // once this chat's turns have loaded, find the hand-off by its call id.
  useEffect(() => {
    if (!pendingAgentView || pendingAgentView.conversationId !== conversationId) return;
    if (threadLoading || loadedConversationRef.current !== conversationId) return;
    onPendingAgentViewConsumed?.();
    const { callId } = pendingAgentView;
    const livePath = activeStream ? findHandoffPath(activeStream, callId) : null;
    if (activeStream && livePath) {
      openAgentView({ turnKey: 'live', requestId: activeStream.requestId, path: livePath });
      return;
    }
    for (let i = turns.length - 1; i >= 0; i -= 1) {
      const state = turns[i].streamState;
      const path = state ? findHandoffPath(state, callId) : null;
      if (state && path) {
        openAgentView({ turnKey: turns[i].id, requestId: state.requestId, path });
        return;
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pendingAgentView, conversationId, threadLoading, turns, activeStream]);

  // Tell the shell which helper is being watched.
  const viewedCallId = viewedHelper?.callId ?? '';
  const onAgentViewChangeRef = useRef(onAgentViewChange);
  onAgentViewChangeRef.current = onAgentViewChange;
  useEffect(() => {
    onAgentViewChangeRef.current?.(conversationId && viewedCallId ? { conversationId, callId: viewedCallId } : null);
  }, [conversationId, viewedCallId]);

  // A helper of the live turn wants an approval: say so once per tool call,
  // with a way to its view (and on the desktop when the window is elsewhere).
  const approvalsToldRef = useRef(new Set<string>());
  useEffect(() => {
    if (!activeStream) return;
    for (const approval of pendingHelperApprovals(activeStream)) {
      if (approvalsToldRef.current.has(approval.toolCallId)) continue;
      approvalsToldRef.current.add(approval.toolCallId);
      const view = agentViewRef.current;
      const watching =
        view?.requestId === activeStream.requestId && view.path.join('/') === approval.path.join('/');
      if (watching) continue;
      const brief = t('chat.agentView.toastApproval', { name: approval.name });
      const requestId = activeStream.requestId;
      const forConversation = conversationId;
      onStatusRef.current({
        ...makeStatus(brief, 'warning', 'chat', approval.task),
        action: {
          label: t('chat.agentView.review'),
          run: () => {
            if (currentConversationIdRef.current !== forConversation) return;
            openAgentView({ turnKey: 'live', requestId, path: approval.path });
          },
        },
      });
      if (!document.hasFocus()) void Promise.resolve().then(() => notifyUser(brief, approval.task)).catch(() => {});
    }
  }, [activeStream, conversationId, openAgentView, t]);

  /** The composer's text goes to the helper being watched, which carries on with it. */
  async function sendToHelper(helper: HandoffState) {
    const text = prompt.trim();
    if (!text) return;
    try {
      // The backend keeps the redirect with the helper's events; the view shows it from there.
      await redirectAgentCall(helper.callId, text);
      setPrompt('');
      setRedirectError(null);
    } catch {
      setRedirectError(t('chat.handoff.controlFailed', { name: helper.name }));
    }
  }
  const redirectTarget = viewedHelper?.status === 'running' && viewedHelper.callId ? viewedHelper : null;
  // The helper the box's text was being written for. If it finishes before the
  // user presses Enter, the text must not slip into the main chat as a queued
  // follow-up: keep it and say so (once; a second Send is a deliberate one).
  const helperDraftRef = useRef<string | null>(null);
  const redirectCallId = redirectTarget?.callId ?? null;
  useEffect(() => {
    if (!prompt.trim()) helperDraftRef.current = null;
    else if (redirectCallId) helperDraftRef.current = redirectCallId;
  }, [prompt, redirectCallId]);
  const liveMain = activeStream?.streaming ? activeStream : null;
  const liveHelpers = liveMain ? runningHandoffs(liveMain) : 0;
  const mainChatState: MainChatState = liveMain
    ? liveHelpers > 0
      ? { kind: 'waiting', count: liveHelpers }
      : { kind: 'working' }
    : { kind: 'replied' };

  // Derive agent loop phase from stream state + pending calls.
  useEffect(() => {
    const phase = deriveAgentPhase(activeStream, pendingRuntimeCallsRef.current, t, fmt);
    setAgentPhase(phase);
  }, [activeStream, t, fmt]);

  async function loadConnectorToolDefinitions(): Promise<ToolDefinition[]> {
    try {
      const snapshots = await getConnectorRuntimeStates();
      const callable = snapshots.filter(isConnectorCallable);
      const capabilityEntries = await Promise.all(
        callable.map(async (snapshot) => {
          let caps: ConnectorCapability[] = [];
          try {
            caps = await listConnectorCapabilities(snapshot.connectorVersionId);
            if (caps.length === 0 && snapshot.running) {
              caps = await discoverConnector(snapshot.connectorVersionId);
            }
          } catch {
            caps = [];
          }
          return [snapshot.connectorVersionId, caps] as const;
        }),
      );
      const catalog = buildConnectorToolCatalog(
        snapshots,
        Object.fromEntries(capabilityEntries),
      );
      toolBindingsRef.current = catalog.bindings;
      return catalog.toolDefinitions;
    } catch {
      toolBindingsRef.current = {};
      return [];
    }
  }

  async function loadToolDefinitions(
    prompt: string,
    searchBackend: SearchBackend | null,
    intent?: DocumentTurnIntent,
    imageOverride?: boolean,
    /** An agent turn: the backend keeps only what the agent lists, so offer
     *  every document / image tool rather than guess from the wording. */
    everyIntent = false,
    /** The turn's settings: the chat's, or with the model Retry picked. */
    turnSettings: AppSettings = settings,
    /** Home's Whiteboard tile: the board tools whatever the wording. */
    whiteboardOverride?: boolean,
  ): Promise<ToolDefinition[]> {
    const connectorTools = await loadConnectorToolDefinitions();
    // t0-8 M4: override the raw persisted flag with the effective (session
    // OR persisted) consent -- `activeProvider` already comes through from
    // `settings` unchanged.
    const toolSettings = { ...turnSettings, imageGenerationConsentAcknowledged: imageGenerationConsented() };
    const builtinTools = everyIntent
      ? dedupeToolsByName(
          (['create', 'edit', 'general'] as const).flatMap((each) =>
            selectTurnTools(prompt, toolSettings, each, true),
          ),
        )
      : selectTurnTools(prompt, toolSettings, intent, imageOverride, whiteboardOverride);
    // Local web_search only when this turn resolved to local — never alongside
    // ProviderRequest.web_search (same name). Hosted turns still get web_fetch,
    // and so does a normal chat's turn that does not search, whenever web
    // access is on: reading a page the user names needs no search. A draft's
    // turn already has its web tools from its own selection; a deck chat gets
    // them only on a search turn.
    const webTools =
      draft && !deck
        ? []
        : deck
          ? searchBackend
            ? selectBuiltinWebTools(searchBackend)
            : []
          : selectTurnWebTools(searchBackend, turnSettings);
    const browserTools = await loadBrowserTools(turnSettings);
    const shellTools = await loadShellTools();
    // Many connector tools: offer `search_tools` instead of all of them, but
    // the tools of a connector the prompt names directly. The bindings above
    // keep the full catalog, so a found tool still runs.
    return applyToolSearch(
      dedupeToolsByName([...builtinTools, ...webTools, ...browserTools, ...shellTools]),
      connectorTools,
      prompt,
    ).offered;
  }

  /** The `shell` tool when this chat may run commands (the backend decides:
   *  Settings switch, the chat's level and a working folder); asked each turn. */
  async function loadShellTools(): Promise<ToolDefinition[]> {
    if (!conversationId || deck || draft) return [];
    try {
      return await chatShellTools(conversationId);
    } catch {
      return [];
    }
  }

  /** The browser tools when this chat's "Use the browser" is on (and Computer is
   *  on, and not local-only); clicking and typing only with "Let it click and type". */
  async function loadBrowserTools(turnSettings: AppSettings): Promise<ToolDefinition[]> {
    const browser = chatBrowserRef.current;
    // A deck or draft chat has no browser tick.
    if (deck || draft || !browser || !chatBrowserAllowed(browser, turnSettings)) return [];
    const cache = browserToolsCacheRef.current;
    // By model too: a model that sees images also gets look_at_page.
    const key = `${browser.act}|${turnSettings.activeProvider}|${turnSettings.activeModel}`;
    let tools = cache.get(key);
    if (!tools) {
      tools = browserToolDefinitions(browser.act, turnSettings.activeProvider, turnSettings.activeModel);
      cache.set(key, tools);
    }
    try {
      return await tools;
    } catch {
      cache.delete(key);
      return [];
    }
  }

  function applyRuntimeEventToActiveStream(
    requestId: string,
    targetConversationId: string,
    event: ConnectorRuntimeEvent,
  ) {
    const active = activeRequestRef.current;
    if (
      !active ||
      active.requestId !== requestId ||
      currentConversationIdRef.current !== targetConversationId
    ) {
      return;
    }
    if (event.kind === 'toolCallFinished') {
      pendingRuntimeCallsRef.current.delete(event.tool_call_id);
    }
    const base = streamStateRef.current ?? createAssistantStreamState(requestId);
    const next = applyConnectorRuntimeEvent(base, event);
    streamStateRef.current = next;
    renderStreamNow();
    reportRunStatus();

    // A document write that failed at runtime ends the panel's generating state
    // now rather than at end of turn — otherwise the skeleton keeps shimmering
    // over a write that already died.
    if (event.kind === 'toolCallFinished' && event.status === 'failed') {
      const toolName =
        providerToolByCallIdRef.current[event.tool_call_id] ??
        next.toolCalls.find((tc) => tc.toolCallId === event.tool_call_id)?.name;
      if (toolName && isDocumentContentTool(toolName)) {
        onDocumentToolActivity?.({ phase: 'error', toolName, error: event.error ?? undefined });
      }
    }
  }

  function recordRuntimeFailure(
    requestId: string,
    targetConversationId: string,
    toolCallId: string,
    message: string,
  ) {
    pendingRuntimeCallsRef.current.delete(toolCallId);
    applyRuntimeEventToActiveStream(requestId, targetConversationId, {
      kind: 'toolCallFinished',
      tool_call_id: toolCallId,
      status: 'failed',
      size_bytes: 0n,
      mime_hints: [],
      error: message,
    });
  }

  async function handoffConnectorTool(
    requestId: string,
    targetConversationId: string,
    toolCallId: string,
    args: Record<string, unknown>,
  ) {
    const providerToolName = providerToolByCallIdRef.current[toolCallId];
    const binding = providerToolName ? toolBindingsRef.current[providerToolName] : undefined;
    if (!binding) {
      recordRuntimeFailure(
        requestId,
        targetConversationId,
        toolCallId,
        'No connector binding matched this provider tool call.',
      );
      return;
    }

    pendingRuntimeCallsRef.current.add(toolCallId);
    const runtimeRequest = makeInvokeConnectorToolRequest(binding, requestId, toolCallId, args);
    try {
      try {
        await invokeConnectorTool(runtimeRequest, (event) =>
          applyRuntimeEventToActiveStream(requestId, targetConversationId, event),
        );
      } catch (error) {
        const message = error instanceof Error ? error.message : String(error);
        if (!message.includes('not running')) {
          throw error;
        }
        await startConnector(binding.connectorVersionId);
        await invokeConnectorTool(runtimeRequest, (event) =>
          applyRuntimeEventToActiveStream(requestId, targetConversationId, event),
        );
      }
    } catch (error) {
      recordRuntimeFailure(
        requestId,
        targetConversationId,
        toolCallId,
        error instanceof Error ? error.message : String(error),
      );
    }
  }

  async function waitForPendingRuntimeCalls(requestId: string) {
    const deadline = Date.now() + 30000;
    while (activeRequestRef.current?.requestId === requestId && Date.now() < deadline) {
      const hasPending = pendingRuntimeCallsRef.current.size > 0;
      const hasUnresolvedComplete = (() => {
        const state = streamStateRef.current;
        if (!state) return false;
        // Hosted web_search completes on the provider with no runtime finish —
        // `toolCallAwaitsRuntimeFinish` excludes it so we do not burn the 30s
        // deadline after the model already said "Done". Local DuckDuckGo waits.
        return state.toolCalls.some((tc) =>
          toolCallAwaitsRuntimeFinish(tc, state.searchBackend),
        );
      })();
      if (!hasPending && !hasUnresolvedComplete) break;
      await new Promise((resolve) => window.setTimeout(resolve, 50));
    }
  }

  /** Start a Research run for `text` in this conversation and show the new
   *  turns by reloading the thread through the normal hydration path. */
  async function startResearchTurn(text: string, fromComposer: boolean) {
    if (!conversationId) return;
    try {
      await startResearch(conversationId, text);
    } catch (error) {
      // Nothing was started: hand the text back so it is not lost.
      if (fromComposer || !prompt.trim()) setPrompt(text);
      onStatus(
        makeStatus(
          error instanceof Error ? error.message : String(error),
          'error',
          'chat',
        ),
      );
      return;
    }
    setPrompt('');
    setResearchOn(false);
    try {
      const messages = await getConversationMessages(conversationId);
      const nextTurns = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
        (t): t is ChatTurn => t !== null,
      );
      setTurns(nextTurns);
    } catch {
      /* the run exists; the next load shows it */
    }
    onConversationChanged?.();
  }

  async function handleSend(
    override?: HandleSendOverride,
    composerAttachments?: TurnAttachment[],
  ) {
    const trimmed = (override?.text ?? prompt).trim();
    const attachments = override?.attachments ?? composerAttachments ?? [];
    // Continuing a cut-off reply adds no message: the reply is written further.
    const continuing = override?.continueReply;
    if ((!trimmed && attachments.length === 0 && !continuing) || !conversationId) return;
    // A chat started from an idea says what it needs, in any language: the
    // intent checks below read English only.
    const pickedIdea =
      !override && turns.length === 0 && getIdeaState().pending ? ideaById(getIdeaState().pending!) : undefined;
    const turnIntent = override?.intent ?? (pickedIdea?.page ? 'create' : undefined);
    // The model this turn runs on: the chat's, or the one Retry picked.
    const turnSettings: AppSettings = override?.turnModel
      ? { ...settings, activeProvider: override.turnModel.provider, activeModel: override.turnModel.model }
      : settings;

    // t1-2 M1: while a turn is in flight, enqueue instead of starting another stream.
    // Use the ref (synchronous) so a just-finished turn's stale React state does
    // not block the FIFO drain that runs from `finally`.
    if (activeRequestRef.current) {
      if (override) {
        // Programmatic send (queue drain / autoSend) must not re-enqueue.
        return;
      }
      enqueueFollowUp(trimmed, attachments.length > 0 ? attachments : undefined);
      return;
    }

    // Research is its own flow: Rust saves the question and an assistant turn
    // that carries the run, and the thread reloads to show them. No stream.
    if (override ? override.research === true : researchOn && researchUnavailableReasonId(settings) === null) {
      await startResearchTurn(trimmed, !override);
      return;
    }

    // t0-8 M4: pre-send consent + capability gate for image generation. Fires
    // before any provider request is built, and before the turn is added to
    // the visible thread -- structurally like `handleWorkspacePick`'s gate
    // (show a dialog, stash the args, resume from onAllow/onDeny), not like
    // `handleWebSearchToggle` (there is no toggle here to intercept; the
    // composer's Send button is the only trigger).
    if (
      !continuing &&
      looksLikeImageGenerationRequest(trimmed) &&
      defaultImageModel(turnSettings.activeProvider) != null &&
      !imageGenerationConsented() &&
      !imageGenerationConsentDismissedRef.current
    ) {
      pendingImageGenerationSendRef.current = { override, composerAttachments };
      setShowImageGenerationConsent(true);
      return;
    }

    // t1-3: auto-compact older turns before the pending user message is sent.
    // Compaction reads DB messages only — never the in-flight composer turn.
    let activeCompaction = compactionRef.current;
    if (settings.contextCompactEnabled && !continuing) {
      const windowTokens = activeContextWindow;
      const threshold =
        settings.contextCompactThresholdPercent ?? DEFAULT_COMPACT_THRESHOLD_PERCENT;
      if (windowTokens != null && windowTokens > 0) {
        const priorForEstimate = override?.history ?? turns;
        const keptForEstimate = historyForProviderRequest(priorForEstimate, activeCompaction);
        // Count the connector tools the turn will actually offer (or
        // `search_tools` in their place): with many connectors they are
        // a large part of the prompt.
        const estimateTools = applyToolSearch(
          selectTurnTools(trimmed, {
            ...turnSettings,
            imageGenerationConsentAcknowledged: imageGenerationConsented(),
          }),
          await loadConnectorToolDefinitions(),
          trimmed,
        ).offered;
        const systemPrompt = composeSystemPrompt(
          [baseSystemPrompt(), turnSystemAppendix(estimateTools)],
          resolveUserInstructions(settings, conversationUserInstructions, conversationProject),
          joinExtraSystemSections(skillPromptBlock, memoryPromptBlock),
        );
        const est = estimatePromptTokens({
          historyTexts: keptForEstimate.map((t) => t.content).filter(Boolean),
          systemTexts: [
            systemPrompt,
            ...(activeCompaction?.summaryText
              ? [formatCompactionDeveloperPrompt(activeCompaction.summaryText)]
              : []),
          ],
          toolDefinitions: estimateTools,
          composerText: trimmed,
          compactionSummary: activeCompaction?.summaryText,
        });
        if ((est / windowTokens) * 100 >= threshold) {
          onStatus(makeStatus(t('chat.view.status.compactingContext'), 'active', 'chat'));
          try {
            const row = await compactConversation(conversationId);
            if (row) {
              activeCompaction = row;
              compactionRef.current = row;
              setCompaction(row);
              setShowCompactedOriginals(false);
              onStatus(makeStatus(t('chat.view.status.earlierSummarized'), 'success', 'chat'));
            }
          } catch (error) {
            onStatus(
              makeStatus(
                error instanceof Error ? error.message : t('chat.view.status.contextCompactionFailed'),
                'warning',
                'chat',
              ),
            );
          }
        }
      }
    }

    // D9: an override (retry / edit-and-resend) carries the original turn's
    // references; a fresh send reads whatever the `#` picker has queued.
    const knowledgeRefs = override?.knowledgeRefs ?? composerKnowledgeRefsRef.current;
    // Only an ordinary chat sends to an agent (a deck or draft chat has its own tools).
    const agent = deck || draft || compact ? undefined : override ? override.agent : composerAgentRef.current ?? undefined;
    const userTurn: ChatTurn = {
      id: override?.userTurnId ?? crypto.randomUUID(),
      role: 'user',
      content: trimmed,
      ...(attachments.length > 0 ? { attachments } : {}),
      ...(knowledgeRefs.length > 0 ? { knowledgeRefs } : {}),
      ...(agent ? { agent } : {}),
    };
    // A continuation's history ends with the reply it writes further.
    const history = continuing
      ? (override?.history ?? turns)
      : [...(override?.history ?? turns), userTurn];
    // The first message of a new chat: was it an idea? (on this device only)
    if (!override && turns.length === 0) noteFirstMessage();
    if (!continuing) setTurns(history);
    if (!override) setPrompt('');
    // Ask the backend, whose rule decides what is sent (DeepSeek's answer is
    // per model, from the bundled models.dev snapshot); the TS mirror only
    // answers when the backend cannot.
    const imagesDropped =
      attachments.length > 0 &&
      !(await modelAcceptsImageInput(turnSettings.activeProvider, turnSettings.activeModel).catch(() =>
        modelAcceptsImages(turnSettings.activeProvider, turnSettings.activeModel),
      ));
    onStatus(
      makeStatus(
        imagesDropped
          ? t('chat.view.status.imagesNotSent')
          : t('chat.view.status.loadingConnectorTools'),
        imagesDropped ? 'warning' : 'active',
        'chat',
      ),
    );

    // A draft's chat searches only through its Sources tab, and only with
    // the local tools: hosted search citations cannot go into the draft.
    const draftChat = draft != null && !deck;
    const searchOn = draftChat
      ? draftWebOn
      : resolveWebSearchForTurn(settings, webSearchOn, trimmed) ||
        (pickedIdea?.needs.includes('webSearch') === true && resolveWebSearchForTurn(settings, true, trimmed));
    const searchBackend: SearchBackend | null = !searchOn
      ? null
      : draftChat
        ? 'local'
        : resolveSearchBackend(
            settings.webSearch.mode,
            turnSettings.activeProvider,
            settings.providerEndpoints,
          );
    // The turns before this turn's question: the new one's, or, continuing,
    // the one the reply answers.
    const lastUserIndex = history.map((turn) => turn.role).lastIndexOf('user');
    const priorHistory = !continuing
      ? history.slice(0, -1)
      : lastUserIndex >= 0
        ? history.slice(0, lastUserIndex)
        : history;
    // A document open or written in this chat is in scope for every turn that
    // does not ask for a new one, in any language (`resolveTurnDocumentScope`).
    // Deck and draft chats route their own tools.
    const documentScope =
      deck || draftChat
        ? { toolIntent: turnIntent, forceEdit: turnIntent === 'edit', fromScope: false }
        : resolveTurnDocumentScope(trimmed, priorHistory, artifacts, activeArtifact, turnIntent);
    const toolDefinitions = await loadToolDefinitions(
      trimmed,
      searchBackend,
      documentScope.toolIntent,
      override?.image || pickedIdea?.needs.includes('imageGen'),
      Boolean(agent),
      turnSettings,
      override?.whiteboard,
    );
    const followUpArtifact = await resolveFollowUpArtifactContext(
      priorHistory,
      trimmed,
      artifacts,
      getArtifact,
      activeArtifact,
      { forceEdit: documentScope.forceEdit, fromScope: documentScope.fromScope },
    );
    // A saved app's page: the model is told so, with the keys its data uses.
    if (followUpArtifact?.artifactId && followUpArtifact.kind === 'html' && !followUpArtifact.inlineOnly) {
      followUpArtifact.savedApp = await savedAppContextFor(followUpArtifact.artifactId);
      followUpArtifact.imported = await isImportedPage(followUpArtifact.artifactId);
    }
    const providerHistory = continuing
      ? historyForProviderRequest(history, activeCompaction)
      : [...historyForProviderRequest(priorHistory, activeCompaction), userTurn];
    const draftRunIds = draftChat ? draftSourcesOf(draft).researchRunIds : [];
    // Read the project now, not when the chat opened: it may have been
    // edited, or the chat moved in or out of it, since.
    const project = conversationId ? await readConversationProject(conversationId) : null;
    setConversationProject(project);
    const [skillBlock, memoryBlock, resourceBlock, knowledgeContext, draftResearch] = await Promise.all([
      getSkillPromptBlock(
        withProjectIds(enabledSkillIdsRef.current, project?.skillIds),
        conversationWorkspaceRoot,
      ).catch(() => skillPromptBlock),
      getMemoryPromptBlock().catch(() => memoryPromptBlock),
      // Resources picked in the composer belong to the next message, not to
      // a reply being continued.
      readAttachedResources(continuing ? [] : attachedResourcesRef.current),
      readKnowledgeContext(
        conversationId,
        withProjectIds(enabledCollectionIdsRef.current, project?.collectionIds),
        trimmed,
        knowledgeRefs.map((ref) => ref.documentId),
      ),
      // The attached Research reports' verified claims, for the draft prompt.
      // Best effort: a turn without them still writes, with [TODO]s.
      draftChat && draft && draftRunIds.length > 0
        ? getDraftResearchMaterial(draft.id).catch(() => [] as ResearchMaterial[])
        : Promise.resolve([] as ResearchMaterial[]),
    ]);
    // What the user selected on the board in the panel, if it is this chat's:
    // the message is about those items. Like the chips below, it belongs to
    // this turn only.
    const selection = continuing ? null : getBoardSelection();
    const selectionPrompt =
      selection && artifacts.some((a) => a.id === selection.artifactId) ? boardSelectionPrompt(selection) : undefined;
    if (selection) dismissBoardSelection();
    // Surface anything the gate refused or truncated, then clear the chips:
    // the content belongs to this turn only.
    if (!continuing) {
      setSkippedResources(resourceBlock.skipped);
      if (attachedResourcesRef.current.length > 0) setAttachedResources([]);
      if (composerKnowledgeRefsRef.current.length > 0) setComposerKnowledgeRefs([]);
      if (composerAgentRef.current) setComposerAgent(null);
    }
    // Same "belongs to this turn only" rule for knowledge retrieval: named
    // documents the reinjection gate refused, and whole collections that
    // could not be searched, are two different problems (one document's text
    // vs. a whole collection unreachable) and stay in separate notices.
    setKnowledgeRefusedTitles(knowledgeContext.refusedTitles);
    setKnowledgeUnavailableCollections(knowledgeContext.unavailableCollections);
    if (knowledgeContext.citations.length > 0 && !continuing) {
      setTurnCitations((prev) => ({ ...prev, [userTurn.id]: knowledgeContext.citations }));
    }
    const extraSystemSections = joinExtraSystemSections(
      skillBlock,
      memoryBlock,
      resourceBlock.text,
      knowledgeContext.text,
      toolDefinitions.some((tool) => tool.name === 'read_spreadsheet')
        ? spreadsheetScopePrompt(artifacts, activeArtifact)
        : undefined,
      toolDefinitions.some((tool) => tool.name === 'read_whiteboard')
        ? whiteboardScopePrompt(artifacts, activeArtifact)
        : undefined,
      selectionPrompt,
    );
    const built = buildProviderRequest(
      turnSettings,
      trimmed,
      providerHistory,
      conversationId,
      toolDefinitions,
      followUpArtifact,
      searchBackend,
      {
        generationControls: override?.generationControls
          ? { ...conversationGenerationControls, ...override.generationControls }
          : conversationGenerationControls,
        userInstructions: conversationUserInstructions,
        project,
        compactionSummary: activeCompaction?.summaryText ?? null,
        extraSystemSections,
        deck,
        deckLayoutNotes,
        draft,
        draftSources: draftChat ? draftPromptSources() : undefined,
        draftResearch,
        artifacts,
        motion: override?.motion,
      },
    );
    // A continuation runs under the reply's own request id: its events extend
    // that turn, and the live bubble takes the reply's place in the thread.
    const request: ProviderRequest = continuing
      ? { ...built, requestId: continuing.requestId, continueMessageId: continuing.messageId }
      : built;
    // Keep the chat-bar search toggle armed until the user turns it off.
    const initialStream =
      continuing && continuing.turn.streamState
        ? createContinuedStreamState(continuing.turn.streamState)
        : createAssistantStreamState(request.requestId, searchBackend);
    setActiveTurnOutputLimit(request.generationControls?.maxTokens ?? undefined);
    if (
      !continuing &&
      turnAsksForDocument(
        toolDefinitions.map((tool) => tool.name),
        documentScope,
        classifyDocumentTurnIntent(trimmed),
      )
    ) {
      documentAskedRequestsRef.current.add(request.requestId);
    }
    setActiveTurnDocumentWriteHeld(
      toolDefinitions.some((tool) => isDocumentContentTool(tool.name)) &&
        readDocumentWriteStreaming(turnSettings.activeProvider, turnSettings.activeModel) === 'holds',
    );
    providerToolByCallIdRef.current = {};
    pendingRuntimeCallsRef.current = new Set();
    activeRequestRef.current = {
      requestId: request.requestId,
      conversationId,
      isAgent: toolDefinitions.length > 0,
    };
    streamStateRef.current = initialStream;
    reportRunStatus();
    setActiveRequestId(request.requestId);
    setLiveTurnModel({ provider: turnSettings.activeProvider, model: turnSettings.activeModel });
    renderStreamNow();
    // Track the provider/model that produced this turn so the conditional
    // model line (§6.4) can show switches within the session.
    recordSessionTurnProvider(`assistant-${request.requestId}`, turnSettings.activeProvider, turnSettings.activeModel);

    // `start_chat_stream` spawns the provider stream and returns a handle
    // immediately — the invoke promise resolves *before* any provider events
    // arrive (network RTT + time-to-first-token). Awaiting it as if it marked
    // completion used to run the finally block at once: it nulled
    // `activeRequestRef.current` and cleared the live bubble before the first
    // `contentDelta` landed, so every event was dropped by the guard and the
    // turn rendered as a blank "stream complete". Await a promise that only
    // resolves on the terminal `messageComplete`/`error` event instead.
    let terminalError: string | null = null;
    // Whether the backend took the turn: a continuation it refused leaves the
    // reply as it was.
    let streamStarted = false;
    const streamDone = new Promise<void>((resolve) => {
      let settled = false;
      const finish = () => {
        if (!settled) {
          settled = true;
          resolve();
        }
      };
      startChatStream(
        request,
        (event) => {
        const active = activeRequestRef.current;
        if (!active || active.requestId !== request.requestId) {
          return;
        }
        streamStarted = true;
        if (currentConversationIdRef.current !== conversationId) {
          // The user moved to another chat mid-turn. Render nothing, but keep
          // the turn's state and let it end: dropping the terminal event here
          // left `streamDone` pending forever, so this turn never released the
          // single active-request slot and every later send — in any chat —
          // was queued and never sent.
          streamStateRef.current = applyProviderEvent(
            streamStateRef.current ?? createAssistantStreamState(request.requestId, searchBackend),
            event,
          );
          reportRunStatus();
          if (event.kind === 'messageComplete' || event.kind === 'error') {
            if (event.kind === 'error') terminalError = event.error.message;
            finish();
          }
          return;
        }
        // `streamStateRef` is the synchronous source of truth; `activeStream`
        // mirrors it for render. Computing from the ref (not the state) avoids
        // the render-lag where the finally block would read a state missing the
        // last delta — the useEffect-synced ref only caught up after paint.
        const base =
          streamStateRef.current ??
          createAssistantStreamState(request.requestId, searchBackend);
        const next = applyProviderEvent(base, event);
        streamStateRef.current = next;
        reportRunStatus();
        if (event.kind === 'contentDelta' || event.kind === 'reasoningDelta' || event.kind === 'toolCallDelta') {
          renderStreamNextFrame();
        } else {
          // Structural and terminal events render at once, carrying any
          // deltas still waiting on the frame with them.
          renderStreamNow();
        }

        // The agent loop retries a document round in parts when the provider
        // gave up on its silent stream, and reports a second timeout with
        // `idle_timeout`. Either way this model holds documents back.
        if (
          (event.kind === 'agentPhase' && event.label === 'Retrying in parts') ||
          (event.kind === 'error' && event.error.providerCode === 'idle_timeout')
        ) {
          markDocumentWritesHeld(turnSettings.activeProvider, turnSettings.activeModel);
        }
        if (event.kind === 'toolCallStart') {
          providerToolByCallIdRef.current[event.toolCallId] = event.toolId || event.name;
          if (isDocumentContentTool(event.name)) {
            onDocumentToolActivity?.({ phase: 'start', toolName: event.name });
          }
          if (isDeckTool(event.name)) onDeckToolActivity?.(event.name);
          if (isDraftTool(event.name)) onDraftToolActivity?.(event.name);
          if (draft && !deck) emitDraftPreview(false);
        } else if (event.kind === 'toolCallDelta') {
          if (draft && !deck) emitDraftPreview(true);
          // Every fragment re-renders the chat already; the panel lives in App
          // and does not need to. Forward a new title at once, counts at most
          // a few times a second.
          const write = activeDocumentWrite(next);
          if (write && write.toolCallId === event.toolCallId) {
            const sent = documentProgressSentRef.current;
            const title = write.title ?? write.filename;
            const now = Date.now();
            const due =
              !sent ||
              sent.toolCallId !== write.toolCallId ||
              sent.title !== title ||
              now - sent.at >= DOCUMENT_PROGRESS_INTERVAL_MS;
            if (due) {
              documentProgressSentRef.current = { toolCallId: write.toolCallId, at: now, title };
              onDocumentToolActivity?.({
                phase: 'progress',
                toolName: write.toolName,
                titleHint: write.mode === 'create' ? title : undefined,
                progress: {
                  contentChars: write.contentChars,
                  contentLines: write.contentLines,
                  lastActivityAt: write.lastActivityAt,
                },
              });
            }
          }
        } else if (event.kind === 'toolExecutionFinished') {
          if (isDeckTool(event.toolName)) {
            if (event.isError) onDeckToolActivity?.(null);
            else onDeckChanged?.();
          }
          if (event.toolName === START_DECK_TOOL_NAME && !event.isError) onDeckStarted?.();
          // A draft tool finished: the editor fills in live, section by section.
          if (isDraftTool(event.toolName)) {
            if (!event.isError && isDraftWriteTool(event.toolName)) onDraftChanged?.();
            else onDraftToolActivity?.(null);
            // After the refetch was asked for: the studio keeps the preview
            // up until the written section has arrived.
            emitDraftPreview(false);
          }
          // The document exists now. The model may keep talking for a while
          // before the turn ends; the panel should not keep a skeleton up over
          // a document that is already saved.
          if (!event.isError && isDocumentContentTool(event.toolName)) {
            const call = next.toolCalls.find((tc) => tc.toolCallId === event.toolCallId);
            const artifactId = call?.arguments?.artifact_id;
            onDocumentToolActivity?.({
              phase: 'written',
              toolName: event.toolName,
              artifactId:
                typeof artifactId === 'string' && artifactId.trim() !== '' ? artifactId : undefined,
              requestId: next.requestId,
            });
          }
        } else if (event.kind === 'toolCallComplete') {
          if (draft && !deck) emitDraftPreview(false);
          // Phase A: tool execution is now owned by the Rust `AgentLoop` inside
          // `start_chat_stream`. The UI no longer hands off tool calls via IPC.
          // The `toolCallComplete` event is still rendered for the tool card.
          // Track client tools so `waitForPendingRuntimeCalls` blocks until the
          // matching `toolCallFinished` arrives. Hosted web_search never gets
          // one — the provider already ran it — so skip those ids. Local
          // DuckDuckGo web_search is a normal builtin and must wait.
          const completedCall = next.toolCalls.find((tc) => tc.toolCallId === event.toolCallId);
          const hostedWebSearch =
            completedCall &&
            isWebSearchToolCall(completedCall) &&
            next.searchBackend !== 'local';
          if (!hostedWebSearch) {
            pendingRuntimeCallsRef.current.add(event.toolCallId);
          }
          const toolName =
            providerToolByCallIdRef.current[event.toolCallId] ??
            next.toolCalls.find((tc) => tc.toolCallId === event.toolCallId)?.name;
          if (toolName && isDocumentContentTool(toolName)) {
            const finishedCall = next.toolCalls.find((tc) => tc.toolCallId === event.toolCallId);
            if (finishedCall) {
              recordDocumentWrite(turnSettings.activeProvider, turnSettings.activeModel, finishedCall);
            }
            const title =
              typeof event.arguments?.title === 'string' ? event.arguments.title : undefined;
            const artifactId =
              typeof event.arguments?.artifact_id === 'string'
                ? event.arguments.artifact_id
                : undefined;
            onDocumentToolActivity?.({
              phase: 'complete',
              toolName,
              titleHint: title,
              artifactId,
            });
          }
        } else if (event.kind === 'messageComplete' || event.kind === 'error') {
          if (event.kind === 'error') terminalError = event.error.message;
          finish();
        }
      },
      (event) => applyRuntimeEventToActiveStream(request.requestId, conversationId, event),
      agent || override?.turnModel
        ? {
            ...(agent ? { agent: agent.id } : {}),
            ...(override?.turnModel ? { provider: override.turnModel.provider } : {}),
          }
        : undefined,
      ).catch((error) => {
        // Pre-stream rejection (bad model/key/connection) — the invoke rejects
        // before any event. Surface it and resolve so the finally block
        // finalizes the turn with the error rather than hanging on `streamDone`.
        terminalError = describeInvokeError(error);
        if (!continuing && !override?.userTurnId && isWorkflowBusyRefusal(terminalError)) {
          // A workflow holds this conversation: nothing was stored, so the
          // message goes back to the composer instead of staying in the thread.
          // (A retried question was stored already, so it stays.)
          setTurns((current) => current.filter((turn) => turn.id !== userTurn.id));
          if (currentConversationIdRef.current === conversationId) {
            setPrompt((current) => (current.trim() === '' ? trimmed : current));
          }
        }
        finish();
      });
    });

    try {
      await streamDone;
      // Only wait on the runtime when the turn ended cleanly. After a terminal
      // error the agent loop has already exited, so the `toolCallFinished`
      // events this polls for will never arrive and it would burn its full 30s
      // deadline with the UI still reading as busy.
      // Off screen, runtime events are not applied and nothing is committed, so
      // waiting for tool results would only hold the active slot for up to 30s.
      if (!terminalError && currentConversationIdRef.current === conversationId) {
        onStatus(makeStatus(t('chat.view.status.waitingForToolResults'), 'active', 'chat'));
        await waitForPendingRuntimeCalls(request.requestId);
      }
      // A turn that saved a document already gets "Document updated" from the
      // workspace; a second success toast for the same moment is noise.
      const documentWritten =
        !terminalError &&
        streamStateRef.current !== null &&
        hadSuccessfulDocumentToolCalls(streamStateRef.current);
      if (!documentWritten) {
        onStatus(
          makeStatus(
            terminalError ?? t('chat.view.status.streamComplete'),
            terminalError ? 'error' : 'success',
            'chat',
          ),
        );
      }
    } catch (error) {
      console.error('[startChatStream] rejected:', error);
      onStatus(makeStatus(describeInvokeError(error), 'error', 'chat'));
    } finally {
      const finalState = streamStateRef.current;
      // A continuation the backend refused (the status line says why) leaves
      // the reply as it was, still offering Continue.
      const continuationRefused = Boolean(continuing) && !streamStarted;
      if (currentConversationIdRef.current === conversationId && finalState && !continuationRefused) {
        const content = finalState.blocks.map((block) => block.content).join('');
        const errorText = finalState.error ?? (terminalError ?? undefined);
        const hasToolCalls = finalState.toolCalls.length > 0;
        // Don't commit an empty turn with no error. A pre-stream rejection or
        // an empty provider response would otherwise append a blank assistant
        // bubble whose `content: ""` then poisons the next request — normalize
        // rejects empty text parts with "text and reasoning parts require
        // content". Error turns are kept so the failure shows in the rail;
        // `buildProviderRequest` skips empty-content turns when sending.
        // Tool-only turns (no assistant text) are kept so tool cards persist.
        if (content.trim() !== '' || errorText || hasToolCalls) {
          void (async () => {
            let turnId = `assistant-${request.requestId}`;
            try {
              const realId = await getMessageIdByRequest(request.requestId);
              if (realId) turnId = realId;
            } catch {
              /* keep client turn id */
            }

            setTurns((current) =>
              upsertAssistantTurn(
                current,
                {
                  id: turnId,
                  role: 'assistant',
                  content,
                  streamState: { ...finalState, streaming: false, error: errorText },
                  interrupted: finalState.interrupted,
                  modelId: turnSettings.activeModel,
                },
                request.requestId,
              ),
            );
            recordSessionTurnProvider(turnId, turnSettings.activeProvider, turnSettings.activeModel);

          })();
          // Notify on every ended turn, errors included. This is the only path
          // that resolves the workspace's pending-artifact state; gating it on
          // success left the document panel shimmering "Generating…" forever
          // after a failure. The handler branches on the state it is given.
          onChatTurnComplete?.({ ...finalState, streaming: false, error: errorText });
          // Warn when the user asked for an artifact but none was produced.
          const docToolsSucceeded = hadSuccessfulDocumentToolCalls(finalState);
          // Skip when the turn ended with an error: the turn already says why,
          // and a guess here ("No artifact content detected") contradicts it.
          // Not in a deck or draft chat: there the turn writes the deck or draft, not a document.
          // Nor when this turn made the chat a deck ("a 7-slide deck" reads as an artifact request).
          const startedDeck = finalState.toolCalls.some(
            (tc) => tc.name === START_DECK_TOOL_NAME && tc.status === 'completed',
          );
          if (!deck && !draft && !continuing && !startedDeck && looksLikeArtifactCreationRequest(trimmed) && !docToolsSucceeded && !errorText) {
            const failedDocTools = failedDocumentToolCalls(finalState);
            const hasFences = detectArtifactCandidates(content).length > 0;
            if (failedDocTools.length > 0) {
              const detail = failedDocTools
                .map((tc) => tc.error)
                .filter((e): e is string => typeof e === 'string' && e.trim() !== '')
                .join(' ');
              onStatus(
                makeStatus(
                  detail
                    ? t('chat.view.status.documentToolFailed', { detail })
                    : t('chat.view.status.documentToolFailedGeneric'),
                  'warning',
                  'chat',
                ),
              );
            } else if (!hasFences) {
              onStatus(
                makeStatus(
                  t('chat.view.status.noArtifactContent'),
                  'warning',
                  'chat',
                ),
              );
            }
          }
        }
      }
      if (activeRequestRef.current?.requestId === request.requestId) {
        activeRequestRef.current = null;
      }
      streamStateRef.current = null;
      emitDraftPreview(false);
      reportRunStatus();
      cancelStreamFrame();
      if (currentConversationIdRef.current === conversationId) {
        setActiveStream(null);
        setActiveRequestId(null);
      }
      providerToolByCallIdRef.current = {};
      pendingRuntimeCallsRef.current = new Set();
      // t1-2 M1: drain the next queued follow-up after the turn settles — for
      // the conversation on screen, not necessarily this turn's. A message sent
      // from a new chat while this turn was still wrapping up is queued under
      // the new chat; draining only this turn's conversation left it queued
      // forever, since nothing else would end a turn there.
      if (skipNextDrainRef.current) {
        skipNextDrainRef.current = false;
      } else {
        window.setTimeout(() => {
          const onScreen = currentConversationIdRef.current;
          // Through the ref: this closure belongs to the render that started the
          // turn, and its `handleSend` would send into that turn's conversation.
          if (onScreen) maybeDrainNextRef.current(onScreen);
        }, 0);
      }
    }
  }

  async function handleCancel() {
    const active = activeRequestRef.current;
    if (!active || active.conversationId !== conversationId) return;
    try {
      await cancelChatStream({
        requestId: active.requestId,
        conversationId,
      });
    } catch (error) {
      // The backend lets a stream go a moment before this side clears its
      // request, and Escape in that moment surfaced as an unhandled
      // "No active stream found". The turn has ended; its own completion
      // tidies up.
      if (/no active stream/i.test(error instanceof Error ? error.message : String(error))) return;
      throw error;
    }
    // Tear down the live stream state. The interrupted banner for the
    // persisted turn comes from the reloaded messages (the backend's cancel
    // path marks the assistant turn `interrupted`), so there's nothing to
    // render live here — clear and reload. The in-flight `handleSend` await
    // (`streamDone`) is left pending; its finally is a no-op once the request
    // id no longer matches, and a new send overwrites `streamStateRef`.
    // Notify first, though: that finally being a no-op is exactly why nothing
    // used to clear the workspace's pending-artifact state on a cancel.
    const cancelledState = streamStateRef.current;
    if (cancelledState) onChatTurnComplete?.(markInterrupted(cancelledState));
    activeRequestRef.current = null;
    streamStateRef.current = null;
    emitDraftPreview(false);
    reportRunStatus();
    cancelStreamFrame();
    setActiveStream(null);
    setActiveRequestId(null);
    try {
      const messages = await getConversationMessages(conversationId);
      const turns = (
        await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))
      ).filter((t): t is ChatTurn => t !== null);
      setTurns(turns);
    } catch {
      /* ignore */
    }
    onStatus(makeStatus(t('chat.view.status.streamCancelled'), 'success', 'chat'));
    // Cancelled turns do not auto-drain: the user stopped on purpose. Queued
    // follow-ups stay until they send again or hit Send now / remove.
  }

  useImperativeHandle(ref, () => ({
    stopStreaming: () => {
      void handleCancel();
    },
    readActiveDocumentWrite: () => {
      const state = streamStateRef.current;
      const write = activeDocumentWrite(state);
      const call = write && state?.toolCalls.find((tc) => tc.toolCallId === write.toolCallId);
      return call ? { toolName: call.name, argumentsText: call.argumentsText } : null;
    },
    isStreaming: () => activeRequestRef.current != null,
    copyLastAssistantMessage: async () => {
      const last = [...turns].reverse().find((t) => t.role === 'assistant');
      const text =
        last?.content?.trim() ||
        last?.streamState?.blocks.map((b) => b.content).join('').trim() ||
        activeStream?.blocks.map((b) => b.content).join('').trim() ||
        '';
      if (!text) return false;
      try {
        await navigator.clipboard.writeText(text);
        return true;
      } catch {
        return false;
      }
    },
    scrollToMessage: (messageId: string) => {
      // Small delay to let the DOM settle after conversation switch
      setTimeout(() => {
        const el = document.querySelector(`[data-message-id="${messageId}"]`);
        if (el) {
          // Asked for this message: stop following the bottom.
          stuckRef.current = false;
          readerScrollingRef.current = true;
          el.scrollIntoView({ behavior: 'smooth', block: 'center' });
          el.classList.add('message-highlight');
          setTimeout(() => el.classList.remove('message-highlight'), 2000);
        }
      }, 100);
    },
    insertPrompt: insertPromptText,
    replacePrompt: (text: string) => {
      setPrompt(text);
      requestAnimationFrame(() => {
        const ta = document.querySelector('.composer-textarea') as HTMLTextAreaElement | null;
        ta?.focus();
        ta?.setSelectionRange(ta.value.length, ta.value.length);
      });
    },
    isEmpty: () => turns.length === 0,
    handleComposerDrop: (paths: string[]) => {
      composerRef.current?.addDroppedPaths(paths);
    },
    toggleWebSearch: () => {
      // Only acts when the composer's Web toggle would be enabled.
      if (settings.webSearchEnabled && !settings.localOnly) {
        handleWebSearchToggle();
      }
    },
    forkConversationHere: async () => {
      if (!conversationId) return false;
      const last = turns[turns.length - 1];
      if (!last) return false;
      onForkConversation?.(conversationId, last.id);
      return true;
    },
    editLastUserMessage: () => {
      if (activeRequestId || editBusy) return false;
      for (let i = turns.length - 1; i >= 0; i -= 1) {
        if (turns[i].role === 'user') {
          handleEditUserTurn(turns[i]);
          return true;
        }
      }
      return false;
    },
    selectReplyVersion: (userMessageId: string, position: number) => selectReplyVersionOf(userMessageId, position),
    openRetryWithModel: () => {
      if (activeRequestId || editBusy || !retryPickerRef.current) return false;
      retryPickerRef.current.open();
      return true;
    },
    openChatSettings: () => {
      if (activeRequestId || !conversationId) return false;
      composerRef.current?.openChatSettings();
      return true;
    },
    reloadSkills: () => setSkillsReloadToken((n) => n + 1),
  }));

  function handleWebSearchToggle() {
    if (!webSearchOn && !settings.webSearchConsentAcknowledged && !chatConsentDismissed) {
      setShowChatConsent(true);
      return;
    }
    setWebSearchOn((on) => !on);
  }

  function handleResearchToggle() {
    setResearchOn((on) => !on);
  }

  async function bindWorkspaceFolder(path: string) {
    if (!conversationId) return;
    try {
      const updated = await setConversationWorkspace(conversationId, path);
      setConversationWorkspaceRoot(updated.workspaceRoot?.trim() || path);
      // Picking a folder turns folder access back on for this chat.
      setWorkspaceOffForChat(conversationWorkspaceDisabled(updated.metadata));
      // The folder is this chat's only. The default for other chats is set in
      // Settings → Workspace; a pick here used to overwrite it silently, so a
      // folder chosen once gave every later chat access to it.
      if (!settings.workspaceToolsConsentAcknowledged) {
        await updateSettings({ workspaceToolsConsentAcknowledged: true });
      }
      onStatus(t('chat.view.status.workingInFolder', { path }));
    } catch (error) {
      onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotSetWorkspaceFolder'));
    }
  }

  async function handleWorkspacePick() {
    if (!conversationId || workspacePicking) return;
    if (!settings.workspaceToolsConsentAcknowledged) {
      setShowWorkspaceConsent(true);
      return;
    }
    setWorkspacePicking(true);
    try {
      const path = await pickWorkspaceFolder();
      if (path == null) return;
      await bindWorkspaceFolder(path);
    } catch (error) {
      onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotPickFolder'));
    } finally {
      setWorkspacePicking(false);
    }
  }

  async function handleWorkspaceClear() {
    if (!conversationId) return;
    try {
      // Off for this chat, the Settings default included (Rust records it in
      // the conversation's metadata and enforces it when tools run).
      await setConversationWorkspace(conversationId, null);
      setConversationWorkspaceRoot(null);
      setWorkspaceOffForChat(true);
      onStatus(t('chat.view.status.workspaceFolderCleared'));
    } catch (error) {
      onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotClearWorkspaceFolder'));
    }
  }

  /** Save this chat's browser ticks; "Let it click and type" needs "Use the browser". */
  async function handleBrowserChange(use: boolean, act: boolean) {
    if (!conversationId) return;
    const nextAct = use && act;
    const previous = chatBrowser;
    setChatBrowser({ ...(previous ?? { sites: [] }), use, act: nextAct });
    try {
      await setConversationBrowser(conversationId, use, nextAct);
    } catch (error) {
      setChatBrowser(previous);
      onStatus(error instanceof Error ? error.message : t('chat.browser.saveFailed'));
    }
  }

  /** Save this chat's own browser pace; null follows Settings. */
  async function handleBrowserPaceChange(pace: BrowserPace | null) {
    if (!conversationId || !chatBrowser) return;
    const previous = chatBrowser;
    setChatBrowser({ ...previous, pace });
    try {
      await setConversationBrowserPace(conversationId, pace);
    } catch (error) {
      setChatBrowser(previous);
      onStatus(error instanceof Error ? error.message : t('chat.browser.saveFailed'));
    }
  }

  /** Forget the sites this chat may act on without asking. */
  async function handleBrowserClearSites() {
    if (!conversationId || !chatBrowser) return;
    const previous = chatBrowser;
    setChatBrowser({ ...previous, sites: [] });
    try {
      await setConversationBrowserSites(conversationId, []);
    } catch (error) {
      setChatBrowser(previous);
      onStatus(error instanceof Error ? error.message : t('chat.browser.saveFailed'));
    }
  }

  async function handleSaveChatSettings(
    generationControls: GenerationControls | null,
    userInstructions: string | null,
  ) {
    if (!conversationId) return;
    try {
      const updated = await setConversationChatSettings(
        conversationId,
        generationControls,
        userInstructions,
      );
      setConversationGenerationControls(updated.generationControls ?? null);
      setConversationUserInstructions(updated.userInstructions ?? null);
      onStatus(
        generationControls || userInstructions
          ? t('chat.view.status.chatSettingsSaved')
          : t('chat.view.status.chatSettingsReset'),
      );
    } catch (error) {
      onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotSaveChatSettings'));
    }
  }

  /// Insert text at the composer's cursor, or append it when the composer is
  /// not focused. Shared by the prompts library (via the imperative handle)
  /// and the MCP prompt picker.
  function insertPromptText(text: string) {
    setPrompt((prev) => {
      const ta = document.querySelector('.composer-textarea') as HTMLTextAreaElement | null;
      if (ta && document.activeElement === ta) {
        const start = ta.selectionStart;
        const end = ta.selectionEnd;
        return prev.slice(0, start) + text + prev.slice(end);
      }
      return prev + (prev ? '\n' : '') + text;
    });
    requestAnimationFrame(() => {
      const ta = document.querySelector('.composer-textarea') as HTMLTextAreaElement | null;
      ta?.focus();
    });
  }

  /**
   * Picking a prompt either resolves straight into the composer, or opens the
   * argument form first. Either way the result is editable draft text, so the
   * user sees exactly what will be sent.
   */
  function handlePickMcpPrompt(prompt: ConnectorPromptInfo) {
    if (needsArgumentDialog(prompt)) {
      setMcpPromptNeedingArgs(prompt);
      return;
    }
    void resolveMcpPrompt(prompt, {});
  }

  async function resolveMcpPrompt(prompt: ConnectorPromptInfo, values: Record<string, string>) {
    setMcpPromptNeedingArgs(null);
    try {
      const text = await getConnectorPrompt({
        connectorVersionId: prompt.connectorVersionId,
        name: prompt.name,
        arguments: buildPromptArguments(prompt, values),
      });
      composerRef.current?.focusPrompt();
      insertPromptText(text);
    } catch (error) {
      onStatusRef.current(error instanceof Error ? error.message : String(error));
    }
  }

  function attachMcpResource(resource: ConnectorResourceInfo) {
    const ref = toResourceRef(resource);
    setAttachedResources((prev) =>
      prev.some((r) => sameResource(r, ref)) ? prev : [...prev, ref],
    );
  }

  /**
   * Detaching is unconditional. Attaching asks once per connector first,
   * because it is what sends that server's content to the model provider.
   * Rust enforces the same check, so declining here is not the only thing
   * standing between an unacknowledged server and a read.
   */
  function handleToggleMcpResource(resource: ConnectorResourceInfo, attach: boolean) {
    if (!attach) {
      const ref = toResourceRef(resource);
      setAttachedResources((prev) => prev.filter((r) => !sameResource(r, ref)));
      return;
    }
    void (async () => {
      let acknowledged = false;
      try {
        acknowledged = await isConnectorResourceAcknowledged(resource.connectorVersionId);
      } catch {
        // Treat an unreadable answer as "not yet asked": the prompt is
        // cheap, and silently attaching would be the wrong way to fail.
        acknowledged = false;
      }
      if (acknowledged) {
        attachMcpResource(resource);
      } else {
        setMcpResourceNeedingConsent(resource);
      }
    })();
  }

  async function confirmMcpResourceConsent(resource: ConnectorResourceInfo) {
    setMcpResourceNeedingConsent(null);
    try {
      await acknowledgeConnectorResources(resource.connectorVersionId);
      attachMcpResource(resource);
    } catch (error) {
      onStatusRef.current(error instanceof Error ? error.message : String(error));
    }
  }

  async function handleToggleSkill(skillId: string, enabled: boolean) {
    if (!conversationId) return;
    const next = enabled
      ? [...enabledSkillIdsRef.current, skillId]
      : enabledSkillIdsRef.current.filter((id) => id !== skillId);
    const unique = [...new Set(next)];
    setEnabledSkillIds(unique);
    try {
      await setConversationSkills(conversationId, unique);
    } catch (error) {
      onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotUpdateSkills'));
    }
  }

  async function handleToggleCollection(collectionId: string, enabled: boolean) {
    if (!conversationId) return;
    const previous = enabledCollectionIdsRef.current;
    const next = enabled
      ? [...previous, collectionId]
      : previous.filter((id) => id !== collectionId);
    const unique = [...new Set(next)];
    setEnabledCollectionIds(unique);
    try {
      // The canonical set actually stored -- deduplicated, blank ids dropped
      // -- not the locally-computed guess, so the UI never claims a
      // collection is attached that the backend didn't record.
      const stored = await setConversationCollections(conversationId, unique);
      setEnabledCollectionIds(stored);
    } catch (error) {
      // Unlike `handleToggleSkill`, roll back: leaving the optimistic state
      // in place here would show a collection as attached when the write
      // never landed, silently dropping it from every turn's retrieval.
      setEnabledCollectionIds(previous);
      onStatus(
        error instanceof Error ? error.message : t('chat.view.status.couldNotUpdateCollections'),
      );
    }
  }

  /** M2 (t1-8, D2): flip one document's exclusion for this chat. Optimistic,
   *  with rollback on failure -- mirrors `handleToggleCollection`, because
   *  leaving the optimistic state in place would silently drop (or keep) a
   *  document from every turn's retrieval when the write never landed. */
  async function handleToggleDocumentExcluded(documentId: string, excluded: boolean) {
    if (!conversationId) return;
    const previous = excludedDocumentIdsRef.current;
    const next = excluded
      ? [...new Set([...previous, documentId])]
      : previous.filter((id) => id !== documentId);
    setExcludedDocumentIds(next);
    try {
      // The canonical excluded set actually stored, like
      // `setConversationCollections` returns for attachments.
      const stored = await setConversationDocumentExcluded(conversationId, documentId, excluded);
      setExcludedDocumentIds(stored);
    } catch (error) {
      setExcludedDocumentIds(previous);
      onStatus(
        error instanceof Error ? error.message : t('chat.view.status.couldNotUpdateDocuments'),
      );
    }
  }

  /** M3 (t1-8, D6/D7): add a `#`-picked document reference for the next
   *  message, ignoring a document already referenced. */
  function handleAddKnowledgeRef(ref: KnowledgeRef) {
    setComposerKnowledgeRefs((current) =>
      current.some((r) => r.documentId === ref.documentId) ? current : [...current, ref],
    );
  }

  function handleRemoveKnowledgeRef(documentId: string) {
    setComposerKnowledgeRefs((current) => current.filter((r) => r.documentId !== documentId));
  }

  // The inspector's view of this chat. Keyed on step shape so a streaming
  // reply reports each new tool call and status change, not every token.
  const liveStepKey = activeStream
    ? `${activeStream.requestId}:${activeStream.streaming}:${activeStream.toolCalls
        .map((tc) => `${tc.toolCallId}.${tc.complete}.${tc.status ?? ''}.${tc.consent ?? ''}`)
        .join(',')}:${activeStream.searchSources.length}`
    : '';
  const activeStreamRef = useRef(activeStream);
  activeStreamRef.current = activeStream;
  useEffect(() => {
    if (!onTranscriptChange) return;
    const live = activeStreamRef.current;
    const liveTurn: ChatTurn[] =
      live && !turns.some((x) => x.streamState?.requestId === live.requestId)
        ? [{ id: live.requestId, role: 'assistant', content: '', streamState: live }]
        : [];
    onTranscriptChange({ turns: [...turns, ...liveTurn], citations: turnCitations });
    // liveStepKey stands in for activeStream (see above).
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [turns, turnCitations, liveStepKey, onTranscriptChange]);

  // Accumulated usage across the whole conversation: every committed assistant
  // turn's usage plus the live streaming turn. Spend (not context fill) uses this.
  const accumulatedUsage = useMemo(() => {
    let merged: ProviderUsage | null = null;
    for (const turn of turns) {
      const usage = turn.streamState?.usage;
      if (usage) merged = mergeProviderUsage(merged, usage);
    }
    if (activeStream?.usage) merged = mergeProviderUsage(merged, activeStream.usage);
    return merged;
  }, [turns, activeStream]);

  // Next-request prompt size (chars÷4). Live as history/composer change — do not
  // sum per-turn API usage (that double-counts re-sent history).
  const contextTokens = useMemo(() => {
    const kept = historyForProviderRequest(turns, compaction);
    const historyTexts: string[] = [];
    for (const turn of kept) {
      if (turn.role !== 'user' && turn.role !== 'assistant') continue;
      if (turn.content) historyTexts.push(turn.content);
    }
    if (activeStream) {
      const live = activeStream.blocks.map((b) => b.content).join('');
      if (live) historyTexts.push(live);
    }
    const toolDefinitions = selectTurnTools(prompt, {
      ...settings,
      imageGenerationConsentAcknowledged: imageGenerationConsented(),
    });
    const systemPrompt = composeSystemPrompt(
      [baseSystemPrompt(), turnSystemAppendix(toolDefinitions)],
      resolveUserInstructions(settings, conversationUserInstructions, conversationProject),
      joinExtraSystemSections(skillPromptBlock, memoryPromptBlock),
    );
    const compactionDev = compaction?.summaryText
      ? formatCompactionDeveloperPrompt(compaction.summaryText)
      : undefined;
    return estimatePromptTokens({
      historyTexts,
      systemTexts: [systemPrompt, ...(compactionDev ? [compactionDev] : [])],
      toolDefinitions,
      composerText: prompt,
      compactionSummary: compaction?.summaryText,
    });
  }, [
    turns,
    compaction,
    activeStream,
    prompt,
    settings,
    imageGenerationConsented,
    conversationUserInstructions,
    conversationProject,
    conversationWorkspaceRoot,
    skillPromptBlock,
    memoryPromptBlock,
    deck,
    draft,
  ]);

  const compactThresholdPercent =
    settings.contextCompactThresholdPercent ?? DEFAULT_COMPACT_THRESHOLD_PERCENT;

  // Drives both the greeting and the `data-empty` hook that centres the
  // greeting and composer as one group (§10). One condition, one source.
  const threadEmpty = !threadLoading && turns.length === 0 && !activeStream;
  const deckSlideIds = useMemo(() => deck?.slides.map((slide) => slide.id), [deck?.slides]);
  const visibleTurns = excludeLiveAssistantTurns(
    turns,
    activeStream?.requestId ?? activeRequestId,
  );
  const { kept: keptTurns, compacted: compactedTurns } = splitTurnsAtCompaction(
    visibleTurns,
    compaction,
  );
  const displayTurns = showCompactedOriginals ? visibleTurns : keptTurns;
  /** Reply turn id → its versions: the last assistant turn after the user
   *  message the versions answer. Only the last reply can switch. */
  const versionsByReply = new Map<string, { info: ReplyVersionInfo; last: boolean }>();
  for (const info of replyVersions) {
    const at = visibleTurns.findIndex((turn) => turn.id === info.userMessageId);
    if (at < 0) continue;
    let reply: ChatTurn | undefined;
    let i = at + 1;
    for (; i < visibleTurns.length && visibleTurns[i].role !== 'user'; i++) {
      if (visibleTurns[i].role === 'assistant') reply = visibleTurns[i];
    }
    if (reply) versionsByReply.set(reply.id, { info, last: i === visibleTurns.length });
  }
  function replyVersionSwitcher(turnId: string) {
    const found = versionsByReply.get(turnId);
    if (!found) return undefined;
    const { info, last } = found;
    return (
      <ReplyVersionSwitcher
        count={info.count}
        current={info.current}
        onSelect={
          last && !activeRequestId
            ? (position) => void selectReplyVersionOf(info.userMessageId, position)
            : undefined
        }
        onCompare={onOpenCompare ? () => onOpenCompare(info.userMessageId) : undefined}
      />
    );
  }
  /** Retry ▾ on the last reply: retry it with another model, for this reply
   *  only. The menu marks the model that wrote the reply. */
  function retryModelPicker(turnId: string) {
    const ran = turnModelInfo[turnId];
    return (
      <ComposerModelPicker
        ref={retryPickerRef}
        variant="reply"
        settings={settings}
        current={ran ? { provider: ran.provider, model: ran.model } : undefined}
        disabled={Boolean(activeRequestId) || editBusy}
        onSelectModel={(provider, model) => void retryLastPrompt(undefined, { provider, model })}
      />
    );
  }
  /// A reply to a message sent to one of the user's agents (`@Researcher …`): that agent and the
  /// message, for "Schedule this…" in the reply's actions.
  const scheduleOf = new Map<string, { agent: { id: string; name: string }; task: string }>();
  {
    let asked: { agent: { id: string; name: string }; task: string } | null = null;
    for (const turn of visibleTurns) {
      if (turn.role === 'user') asked = turn.agent ? { agent: turn.agent, task: turn.content } : null;
      else if (asked) scheduleOf.set(turn.id, asked);
    }
  }

  // Per-turn provider/model for the conditional model line (§6.4).
  // Session-tracked turns win; hydrated turns fall back to the conversation's
  // last-used provider (or the active provider) and the active model.
  const turnModelInfo = useMemo(() => {
    const info: Record<
      string,
      { provider: string; model: string; switchedFrom?: string; showModelLine: boolean; time?: string }
    > = {};
    let lastProvider: string | undefined;
    let lastModel: string | undefined;
    // A workflow records the model it resolved on the message it sent; the
    // assistant turn that answers it ran with that one.
    let workflowAsked: { provider: string; model: string } | undefined;
    for (const turn of turns) {
      if (turn.role !== 'assistant') {
        workflowAsked = turn.workflowModel;
        continue;
      }
      const ran = turn.ranWith ?? turn.workflowModel ?? workflowAsked;
      workflowAsked = undefined;
      const session = sessionTurnProviders.get(turn.id);
      const provider =
        session?.provider ?? ran?.provider ?? convoProviders[conversationId ?? ''] ?? settings.activeProvider;
      const model = session?.model ?? ran?.model ?? turn.modelId ?? settings.activeModel;
      const prev =
        lastProvider !== undefined && lastModel !== undefined
          ? { provider: lastProvider, model: lastModel }
          : undefined;
      info[turn.id] = {
        provider,
        model,
        switchedFrom: prev && prev.provider !== provider ? prev.provider : undefined,
        showModelLine: shouldShowModelLine(prev, { provider, model }),
        time: turn.createdAt ? formatMsgTime(turn.createdAt, fmt) : undefined,
      };
      lastProvider = provider;
      lastModel = model;
    }
    return info;
  }, [turns, convoProviders, conversationId, settings.activeProvider, settings.activeModel, fmt]);

  // Provider/model of the last committed assistant turn (for the live turn's
  // model line + "switched from …" note).
  const lastAssistantTurn = useMemo(() => {
    for (let i = turns.length - 1; i >= 0; i--) {
      const turn = turns[i];
      if (turn.role !== 'assistant') continue;
      const info = turnModelInfo[turn.id];
      if (info) return { provider: info.provider, model: info.model };
    }
    return undefined;
  }, [turns, turnModelInfo]);

  const liveTurnInfo = useMemo(() => {
    const provider = (activeRequestId && liveTurnModel?.provider) || settings.activeProvider;
    const model = (activeRequestId && liveTurnModel?.model) || settings.activeModel;
    return {
      provider,
      model,
      switchedFrom:
        lastAssistantTurn && lastAssistantTurn.provider !== provider
          ? lastAssistantTurn.provider
          : undefined,
      showModelLine: shouldShowModelLine(lastAssistantTurn, { provider, model }),
    };
  }, [lastAssistantTurn, settings.activeProvider, settings.activeModel, activeRequestId, liveTurnModel]);

  useEffect(() => {
    if (!autoSend) return;
    const payload = autoSend;
    setAutoSend(null);
    void handleSend(payload);
    // handleSend closes over latest settings/tools; run once per staged payload.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoSend]);

  function handleEditUserTurn(turn: ChatTurn) {
    if (activeRequestId || editBusy) return;
    setEditingTurnId(turn.id);
    setEditDraft(turn.content);
    requestAnimationFrame(() => editTextareaRef.current?.focus());
  }

  function cancelInlineEdit() {
    setEditingTurnId(null);
    setEditDraft('');
    setEditConfirm(null);
  }

  function requestSubmitInlineEdit() {
    if (!editingTurnId || editBusy || activeRequestId) return;
    const text = editDraft.trim();
    if (!text) return;
    const idx = turns.findIndex((t) => t.id === editingTurnId);
    if (idx < 0) return;
    const later = turns.slice(idx + 1);
    const hasLaterUser = later.some((t) => t.role === 'user');
    const hasLaterAssistant = later.some((t) => t.role === 'assistant');
    if (hasLaterUser) {
      setEditConfirm({ messageId: editingTurnId, text, kind: 'fork' });
      return;
    }
    if (hasLaterAssistant) {
      setEditConfirm({ messageId: editingTurnId, text, kind: 'tip' });
      return;
    }
    void commitMessageEdit(editingTurnId, text);
  }

  /** The Max tokens limit in effect: the conversation's own, else the app default. */
  const effectiveMaxTokens = mergeGenerationControls(
    settings.generationControls,
    conversationGenerationControls,
  )?.maxTokens;

  /** Retry the last response: send the last question again as it was sent —
   *  same text, attachments, `#` references and agent. The earlier reply is
   *  kept as a version the reply's switcher can go back to. */
  async function retryLastPrompt(
    generationControls?: GenerationControls,
    turnModel?: { provider: string; model: string },
  ) {
    if (!conversationId || activeRequestId) return;
    setEditBusy(true);
    try {
      const userMessageId = await prepareRetry(conversationId);
      const messages = await getConversationMessages(conversationId);
      const nextTurns = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
        (t): t is ChatTurn => t !== null,
      );
      const at = nextTurns.findIndex((t) => t.id === userMessageId);
      if (at < 0) {
        setTurns(nextTurns);
        return;
      }
      const question = nextTurns[at];
      setTurns(nextTurns.slice(0, at + 1));
      await handleSend({
        text: question.content,
        history: nextTurns.slice(0, at),
        attachments: question.attachments,
        knowledgeRefs: question.knowledgeRefs,
        agent: question.agent,
        generationControls,
        userTurnId: question.id,
        turnModel,
      });
      await restoreReplyIfRetryWroteNothing(question.id);
    } catch (error) {
      onStatus(
        makeStatus(
          error instanceof Error ? error.message : t('chat.view.status.failedToPrepareMessageEdit'),
          'error',
          'chat',
        ),
      );
    } finally {
      setEditBusy(false);
      setReplyVersionsTick((n) => n + 1);
    }
  }

  /** A retry that failed before the model wrote anything leaves the question
   *  with no reply: put the latest earlier version back. */
  async function restoreReplyIfRetryWroteNothing(userMessageId: string) {
    if (!conversationId) return;
    const found = (await listReplyVersions(conversationId)).find(
      (v) => v.userMessageId === userMessageId && v.current === 0,
    );
    if (!found) return;
    await selectReplyVersion(conversationId, userMessageId, found.count);
    const messages = await getConversationMessages(conversationId);
    const nextTurns = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
      (t): t is ChatTurn => t !== null,
    );
    setTurns(nextTurns);
    onStatus(makeStatus(t('chat.replyVersions.restored'), 'warning', 'chat'));
  }

  /** Show version `position` of the last reply: the chat continues from it. */
  async function selectReplyVersionOf(userMessageId: string, position: number) {
    if (!conversationId || activeRequestRef.current) return;
    try {
      await selectReplyVersion(conversationId, userMessageId, position);
      const messages = await getConversationMessages(conversationId);
      const nextTurns = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
        (t): t is ChatTurn => t !== null,
      );
      setTurns(nextTurns);
    } catch (error) {
      onStatus(
        makeStatus(
          error instanceof Error ? error.message : t('chat.replyVersions.switchFailed'),
          'error',
          'chat',
        ),
      );
    } finally {
      setReplyVersionsTick((n) => n + 1);
    }
  }

  /** Continue the last reply, which the output limit cut off: the same reply
   *  is written further, from where it stopped. No message is added. */
  async function continueLastReply() {
    if (!conversationId || activeRequestRef.current) return;
    const current = turnsRef.current;
    const reply = current[current.length - 1];
    const requestId = reply?.streamState?.requestId;
    if (!reply || reply.role !== 'assistant' || !requestId) return;
    if (reply.streamState?.finishReason !== 'length') return;
    let messageId = reply.id;
    try {
      messageId = (await getMessageIdByRequest(requestId)) ?? reply.id;
    } catch {
      /* the turn's own id is the stored one once the thread has loaded */
    }
    const question = [...current].reverse().find((turn) => turn.role === 'user');
    await handleSend({
      text: question?.content ?? '',
      history: current,
      knowledgeRefs: question?.knowledgeRefs ?? [],
      agent: question?.agent,
      continueReply: { turn: reply, messageId, requestId },
    });
  }

  async function retryLastPromptWithoutLimit() {
    await retryLastPrompt({ maxTokens: undefined });
  }

  async function commitMessageEdit(
    messageId: string,
    text: string,
    generationControls?: GenerationControls,
  ) {
    if (!conversationId || activeRequestId) return;
    const editedTurn = turns.find((t) => t.id === messageId);
    const preservedAttachments = editedTurn?.attachments;
    // D9: retry / edit-and-resend reuse the stored references.
    const preservedKnowledgeRefs = editedTurn?.knowledgeRefs;
    const preservedAgent = editedTurn?.agent;
    setEditBusy(true);
    setEditConfirm(null);
    try {
      const result = await prepareMessageEdit(conversationId, messageId);
      setEditingTurnId(null);
      setEditDraft('');
      if (result.mode === 'forked') {
        onEditForked?.(result.conversation, text);
        onStatus(makeStatus(t('chat.view.status.editingOnNewBranch'), 'success', 'chat'));
        return;
      }
      const messages = await getConversationMessages(conversationId);
      const nextTurns = (
        await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))
      ).filter((t): t is ChatTurn => t !== null);
      setTurns(nextTurns);
      await handleSend({
        text,
        history: nextTurns,
        attachments: preservedAttachments,
        knowledgeRefs: preservedKnowledgeRefs,
        agent: preservedAgent,
        generationControls,
      });
    } catch (error) {
      onStatus(
        makeStatus(
          error instanceof Error ? error.message : t('chat.view.status.failedToPrepareMessageEdit'),
          'error',
          'chat',
        ),
      );
    } finally {
      setEditBusy(false);
    }
  }

  function handleEditKeyDown(event: React.KeyboardEvent<HTMLTextAreaElement>) {
    if (event.key === 'Escape') {
      event.preventDefault();
      cancelInlineEdit();
      return;
    }
    const sendWith = readSendWith();
    const isEnter = event.key === 'Enter' && !event.shiftKey;
    const isCmdEnter = event.key === 'Enter' && (event.metaKey || event.ctrlKey);
    if ((sendWith === 'enter' && isEnter) || (sendWith === 'cmd-enter' && isCmdEnter)) {
      event.preventDefault();
      requestSubmitInlineEdit();
    }
  }

  /** P3.1/P3.2 — retry/delete the last assistant turn: remove it locally + in
   *  the DB (`removeLastTurn` deletes the last assistant turn + its event log
   *  + tool rows), then reload the thread. The user keeps their prompt so they
   *  can re-send or edit. */
  async function handleRemoveLastAssistantTurn() {
    if (!conversationId || activeRequestId) return;
    try {
      const count = await removeLastTurn(conversationId);
      const messages = await getConversationMessages(conversationId);
      const nextTurns = (await Promise.all(messages.map((m) => hydrateAssistantTurn(m)))).filter(
        (t): t is ChatTurn => t !== null,
      );
      setTurns(nextTurns);
      onStatus(
        makeStatus(
          count > 0 ? t('chat.view.status.removedLastResponse') : t('chat.view.status.nothingToRemove'),
          'success',
          'chat',
        ),
      );
    } catch (error) {
      onStatus(
        makeStatus(
          error instanceof Error ? error.message : t('chat.view.status.failedToRemoveResponse'),
          'error',
          'chat',
        ),
      );
    }
  }

  async function handleCopyText(content: string) {
    if (!content.trim()) return;
    try {
      await navigator.clipboard.writeText(content);
    } catch {
      /* clipboard may be unavailable */
    }
  }

  return (
    <>
    <section
      ref={sectionRef}
      className="tab-pane"
      data-pane="chat"
      data-active={paneActive ? 'true' : 'false'}
      data-empty={threadEmpty ? 'true' : 'false'}
      aria-label={t('chat.view.aria.chatSession')}
    >
      <a
        className="skip-link"
        href="#composer-anchor"
        aria-label={t('chat.view.skipToComposer')}
        onClick={(e) => {
          e.preventDefault();
          composerRef.current?.focusPrompt();
        }}
      >
        {t('chat.view.skipToComposer')}
      </a>
      <ChatErrorBoundary>
      <div className="thread scroll" ref={threadRef}>
        <div className="thread-inner">
          {agentLevels ? (
            <AgentView
              key={agentViewKey}
              levels={agentLevels}
              main={mainChatState}
              conversationId={conversationId}
              sendError={redirectError}
              onNavigate={navigateAgentView}
              onBack={agentViewBack}
              onOpenHandoff={(toolCallId) =>
                setAgentView((view) => (view ? { ...view, path: [...view.path, toolCallId] } : view))
              }
              artifacts={artifacts}
              fileStateMap={fileStateMap}
              onPromoteArtifact={onPromoteArtifact}
              onOpenArtifact={onOpenArtifact}
              onStatus={onStatus}
            />
          ) : (
            <>
            {scheduledRun && scheduledRun.conversationId === conversationId && !compact ? (
              <ScheduledChatLine workflowId={scheduledRun.workflowId} onOpen={onOpenScheduledTask} />
            ) : null}
            {threadLoading && (
              <div className="thread-skeleton" aria-busy="true" aria-label={t('chat.view.aria.loadingConversation')}>
                <div className="skel-msg">
                  <div className="skel-av" />
                  <div className="skel-lines">
                    <div className="skel-line w-90" />
                    <div className="skel-line w-75" />
                    <div className="skel-line w-40" />
                  </div>
                </div>
              </div>
            )}
            {threadEmpty && compact && (
              <p className="deck-chat-empty">{t('chat.compact.empty')}</p>
            )}
            {threadEmpty && !compact && (
              <div className="welcome">
                <h1>
                  <BotGlyph className="brand-mark" aria-hidden="true" />
                  {t('chat.view.welcomeTitle')}
                </h1>
                {/* "Work in a folder" is the composer's first starter chip. */}
              </div>
            )}
            {!threadLoading && compactedTurns.length > 0 && (
              <div className="compaction-block">
                <button
                  type="button"
                  className="compaction-toggle"
                  aria-expanded={showCompactedOriginals}
                  onClick={() => setShowCompactedOriginals((v) => !v)}
                >
                  {t('chat.view.compaction.toggleLabel')}
                  <span className="compaction-toggle-meta">
                    {showCompactedOriginals
                      ? t('chat.view.compaction.hideOriginals')
                      : t('chat.view.compaction.showCount', { count: compactedTurns.length })}
                  </span>
                </button>
                {showCompactedOriginals && compaction?.summaryText ? (
                  <p className="compaction-summary">{compaction.summaryText}</p>
                ) : null}
              </div>
            )}
            {!threadLoading && displayTurns.flatMap((turn, turnIndex) => {
              // Day separator (V9 §4): rendered only where the calendar day
              // actually changes, so it marks a boundary instead of captioning
              // every turn. Never above the first turn — there is no boundary
              // between a thread and its own beginning.
              const prevTurn = turnIndex > 0 ? displayTurns[turnIndex - 1] : undefined;
              const dayRule =
                turn.createdAt &&
                prevTurn?.createdAt &&
                !sameCalendarDay(prevTurn.createdAt, turn.createdAt) ? (
                  <div className="day-rule" key={`day-${turn.id}`}>
                    <span>{dayRuleLabel(turn.createdAt, { locale: fmt.locale, t })}</span>
                  </div>
                ) : null;
              // Returned as a flat pair so the rule is a sibling of the turn
              // rather than nested inside it — a separator that lived in the turn
              // would inherit its left rule and indent. Both halves carry keys.
              const withDay = (node: ReactNode) => (dayRule ? [dayRule, node] : node);

              // A message the app sent for the user ("Build slides"): a short
              // note in the thread, not a bubble of text they never typed.
              const appLabel = turn.role === 'user' ? appPromptLabel(turn.content) : null;
              if (turn.role === 'user' && turn.workflowName && !appLabel) {
                return withDay(
                  <article key={turn.id} className="turn app-note" data-message-id={turn.id}>
                    <p className="app-note-text">{t('chat.turn.fromWorkflow', { name: turn.workflowName })}</p>
                  </article>,
                );
              }
              if (appLabel) {
                return withDay(
                  <AppNote key={turn.id} messageId={turn.id} label={appLabel} body={appPromptBody(turn.content)} />,
                );
              }

              if (turn.role === 'user') {
                const isEditing = editingTurnId === turn.id;
                return withDay(
                  <article
                    key={turn.id}
                    className="turn user"
                    data-message-id={turn.id}
                    data-role-label={t('chat.turn.roleLabel.user')}
                  >
                    {isEditing ? (
                      <div className="bubble bubble-editing">
                        <textarea
                          ref={editTextareaRef}
                          className="bubble-edit"
                          value={editDraft}
                          onChange={(e) => setEditDraft(e.target.value)}
                          onKeyDown={handleEditKeyDown}
                          disabled={editBusy}
                          aria-label={t('chat.view.aria.editMessage')}
                          rows={2}
                        />
                        <div className="turn-actions" style={{ opacity: 1, pointerEvents: 'auto' }}>
                          <button
                            type="button"
                            className="act"
                            disabled={editBusy || !editDraft.trim()}
                            onClick={() => requestSubmitInlineEdit()}
                          >
                            {t('chat.view.inlineEdit.send')}
                          </button>
                          <button
                            type="button"
                            className="act"
                            disabled={editBusy}
                            onClick={cancelInlineEdit}
                          >
                            {t('common.actions.cancel')}
                          </button>
                        </div>
                      </div>
                    ) : (
                      <>
                        <div className="bubble">
                          {turn.attachments && turn.attachments.length > 0 ? (
                            <UserTurnAttachments attachments={turn.attachments} />
                          ) : null}
                          {turn.agent ? <UserTurnAgent agent={turn.agent} /> : null}
                          {turn.knowledgeRefs && turn.knowledgeRefs.length > 0 ? (
                            <UserTurnKnowledgeRefs refs={turn.knowledgeRefs} />
                          ) : null}
                          {turn.content.trim() ? (
                            <p dangerouslySetInnerHTML={{ __html: escapeHtml(turn.content) }} />
                          ) : null}
                          {turnCitations[turn.id] ? (
                            <KnowledgeCitations citations={turnCitations[turn.id]} />
                          ) : null}
                        </div>
                        {turn.interrupted && <InterruptedBanner visible />}
                        <div className="turn-actions">
                          <button
                            type="button"
                            className="act"
                            disabled={!!activeRequestId || editBusy}
                            title={t('common.actions.edit')}
                            onClick={() => handleEditUserTurn(turn)}
                          >
                            <PencilIcon />
                            <span className="act-label">{t('common.actions.edit')}</span>
                          </button>
                          <button
                            type="button"
                            className="act"
                            onClick={() => onForkConversation?.(conversationId ?? '', turn.id)}
                            title={t('chat.view.aria.forkAtMessage')}
                          >
                            <ForkIcon />
                            <span className="act-label">{t('common.actions.fork')}</span>
                          </button>
                          <button
                            type="button"
                            className="act"
                            title={t('common.actions.copy')}
                            onClick={() => void handleCopyText(turn.content)}
                          >
                            <CopyIcon />
                            <span className="act-label">{t('common.actions.copy')}</span>
                          </button>
                        </div>
                      </>
                    )}
                  </article>
                );
              }
              const info = turnModelInfo[turn.id];
              const provider = info?.provider ?? settings.activeProvider;
              const model = info?.model ?? settings.activeModel;
              if (turn.researchRunId) {
                return withDay(
                  <article
                    key={turn.id}
                    className="turn assistant"
                    data-provider={providerHueId(provider)}
                    data-message-id={turn.id}
                    data-role-label={t('chat.turn.roleLabel.assistant')}
                  >
                    <ResearchRunCard
                      runId={turn.researchRunId}
                      onOpenArtifact={onOpenArtifact}
                      onStatus={(message) => onStatus(makeStatus(message, 'error', 'chat'))}
                      onWriteFromReport={draft || deck ? undefined : onWriteFromReport}
                    />
                  </article>,
                );
              }
              if (turn.streamState) {
                return withDay(
                  <AssistantMessage
                    key={turn.id}
                    compact={compact}
                    deckSlideIds={deckSlideIds}
                    turnId={turn.id}
                    onOpenActivity={onOpenActivity}
                    onOpenHandoff={(toolCallId) =>
                      openAgentView({
                        turnKey: turn.id,
                        requestId: turn.streamState?.requestId ?? '',
                        path: [toolCallId],
                      })
                    }
                    state={turn.streamState}
                    provider={provider}
                    modelId={model}
                    time={info?.time}
                    switchedFrom={info?.switchedFrom}
                    showModelLine={info?.showModelLine ?? false}
                    messageId={turn.id}
                    artifacts={artifacts}
                    fileStateMap={fileStateMap}
                    onPromoteArtifact={onPromoteArtifact}
                    onOpenArtifact={onOpenArtifact}
                    onStatus={onStatus}
                    isLast={turn.id === visibleTurns[visibleTurns.length - 1]?.id}
                    onRetry={() => void retryLastPrompt()}
                    madeNoDocument={
                      documentAskedRequestsRef.current.has(turn.streamState.requestId) &&
                      replyMadeNoDocument(turn.streamState)
                    }
                    onRetryWithoutLimit={effectiveMaxTokens ? () => void retryLastPromptWithoutLimit() : undefined}
                    onContinue={activeRequestId ? undefined : () => void continueLastReply()}
                    onContinueBuilding={() =>
                      void handleSend({
                        text: t('chat.documentBuild.continuePrompt'),
                        history: turnsRef.current,
                        intent: 'edit',
                      })
                    }
                    onDelete={() => void handleRemoveLastAssistantTurn()}
                    onCopy={() => void handleCopyText(turn.content)}
                    onFork={() => onForkConversation?.(conversationId ?? '', turn.id)}
                    versions={replyVersionSwitcher(turn.id)}
                    retryWithModel={retryModelPicker(turn.id)}
                    onSchedule={(() => {
                      const asked = scheduleOf.get(turn.id);
                      return asked ? { name: asked.agent.name, run: () => setScheduling(asked) } : undefined;
                    })()}
                    conversationId={conversationId}
                  />
                );
              }
              return withDay(
                <article
                  key={turn.id}
                  className="turn assistant"
                  data-provider={providerHueId(provider)}
                  data-message-id={turn.id}
                  data-role-label={t('chat.turn.roleLabel.assistant')}
                >
                  {info?.showModelLine && (
                    <TurnModelLine
                      provider={provider}
                      model={model}
                      time={info?.time}
                      switchedFrom={info?.switchedFrom}
                    />
                  )}
                  <ChatMessageContent
                    content={turn.content}
                    messageId={turn.id}
                    artifacts={artifacts}
                    fileStateMap={fileStateMap}
                    onPromoteArtifact={onPromoteArtifact}
                    onOpenArtifact={onOpenArtifact}
                    onStatus={onStatus}
                  />
                  <InterruptedBanner
                    visible={Boolean(turn.interrupted)}
                    onRetry={() => void retryLastPrompt()}
                  />
                  <AssistantArtifactStrip
                    messageId={turn.id}
                    artifacts={artifacts}
                    fileStateMap={fileStateMap}
                    excludeArtifactIds={inlineArtifactIds(
                      detectArtifactCandidates(turn.content),
                      artifacts,
                      turn.id,
                    )}
                    onOpenArtifact={onOpenArtifact}
                    onStatus={onStatus}
                  />
                  <div className="turn-actions">
                    {replyVersionSwitcher(turn.id)}
                    <button
                      type="button"
                      className="act"
                      title={t('common.actions.copy')}
                      onClick={() => void handleCopyText(turn.content)}
                    >
                      <CopyIcon />
                      <span className="act-label">{t('common.actions.copy')}</span>
                    </button>
                    {/* Retry re-runs the *last* question, so it is offered on
                        the last reply only (it used to show on every reply
                        and delete the last one whichever was clicked). */}
                    {turn.id === visibleTurns[visibleTurns.length - 1]?.id && !activeRequestId && (
                      <button
                        type="button"
                        className="act"
                        title={t('chat.assistant.actions.retryTitle')}
                        onClick={() => void retryLastPrompt()}
                      >
                        <RetryIcon />
                        <span className="act-label">{t('common.actions.retry')}</span>
                      </button>
                    )}
                    {turn.id === visibleTurns[visibleTurns.length - 1]?.id && !activeRequestId && retryModelPicker(turn.id)}
                    <button
                      type="button"
                      className="act"
                      title={t('chat.view.aria.forkAtMessage')}
                      onClick={() => onForkConversation?.(conversationId ?? '', turn.id)}
                    >
                      <ForkIcon />
                      <span className="act-label">{t('common.actions.fork')}</span>
                    </button>
                    {(() => {
                      const asked = scheduleOf.get(turn.id);
                      return asked ? <ScheduleThisButton name={asked.agent.name} onClick={() => setScheduling(asked)} /> : null;
                    })()}
                  </div>
                </article>
              );
            })}
            {activeStream && (
              <AssistantMessage
                compact={compact}
                deckSlideIds={deckSlideIds}
                turnId={activeStream.requestId}
                onOpenActivity={onOpenActivity}
                onOpenHandoff={(toolCallId) =>
                  openAgentView({ turnKey: 'live', requestId: activeStream.requestId, path: [toolCallId] })
                }
                state={{
                  ...activeStream,
                  agentPhase: (() => {
                    const phase =
                      agentPhase ?? (activeStream.agentPhase && localizeAgentPhase(activeStream.agentPhase, t));
                    // While the model builds a document in parts, say how much is
                    // left — the open document refreshes after every patch, and
                    // its placeholders are the sections still to write.
                    const building = activeStream.toolCalls.some(
                      (tc) => isDocumentContentTool(tc.name) && tc.arguments?.more_to_write === true,
                    );
                    const sectionsLeft = building
                      ? placeholderSections(activeArtifact?.contentText).length
                      : 0;
                    const base =
                      phase && sectionsLeft > 0
                        ? {
                            ...phase,
                            detail: [
                              phase.detail,
                              t('chat.documentBuild.sectionsLeft', { count: sectionsLeft }),
                            ]
                              .filter(Boolean)
                              .join(' · '),
                          }
                        : phase;
                    if (queuedForConversation.length === 0 || !base) {
                      return queuedForConversation.length > 0
                        ? {
                            label: t('chat.view.agentPhase.queuedOnly', {
                              count: queuedForConversation.length,
                            }),
                            round: 0,
                            totalRounds: 0,
                            subPhase: 'thinking',
                          }
                        : base;
                    }
                    return {
                      ...base,
                      label: t('chat.view.agentPhase.queuedWithBase', {
                        base: base.label,
                        count: queuedForConversation.length,
                      }),
                    };
                  })(),
                }}
                documentTitles={artifacts}
                outputLimit={activeTurnOutputLimit}
                provider={liveTurnInfo.provider}
                modelId={liveTurnInfo.model}
                switchedFrom={liveTurnInfo.switchedFrom}
                showModelLine={liveTurnInfo.showModelLine}
                conversationId={conversationId}
                documentWriteHeld={activeTurnDocumentWriteHeld}
              />
            )}
            {!threadLoading && threadNote && (
              <article className="turn app-note" role="status">
                <p className="app-note-text">{threadNote}</p>
                {threadAction ? (
                  <button type="button" className="act" onClick={threadAction.onClick}>
                    {threadAction.label}
                  </button>
                ) : null}
              </article>
            )}
            </>
          )}
        </div>
      </div>
      </ChatErrorBoundary>

      {showJumpPill && !stuckToBottom && (
        <button
          className="jump-to-bottom"
          type="button"
          onClick={jumpToBottom}
        >
          {t('chat.view.jumpToBottom')}
        </button>
      )}

      {mcpPromptNeedingArgs && (
        <McpPromptArgumentsDialog
          prompt={mcpPromptNeedingArgs}
          onConfirm={(values) => void resolveMcpPrompt(mcpPromptNeedingArgs, values)}
          onCancel={() => setMcpPromptNeedingArgs(null)}
        />
      )}

      {mcpResourceNeedingConsent && (
        <McpResourceConsentDialog
          resource={mcpResourceNeedingConsent}
          onConfirm={() => void confirmMcpResourceConsent(mcpResourceNeedingConsent)}
          onCancel={() => setMcpResourceNeedingConsent(null)}
        />
      )}

      {skippedResources.length > 0 && (
        <div className="mcp-resource-skipped" role="status">
          <p>{t('chat.mcpResources.skippedIntro')}</p>
          <ul>
            {skippedResources.map((s) => (
              <li key={s.uri}>
                <code>{s.uri}</code> — {s.reason}
              </li>
            ))}
          </ul>
          <button type="button" className="btn ghost" onClick={() => setSkippedResources([])}>
            {t('chat.mcpResources.dismissSkipped')}
          </button>
        </div>
      )}

      {knowledgeRefusedTitles.length > 0 && (
        <div className="mcp-resource-skipped" role="status">
          <p>{t('chat.knowledge.refusedIntro')}</p>
          <ul>
            {knowledgeRefusedTitles.map((title) => (
              <li key={title}>{title}</li>
            ))}
          </ul>
          <button
            type="button"
            className="btn ghost"
            onClick={() => setKnowledgeRefusedTitles([])}
          >
            {t('chat.knowledge.dismissRefused')}
          </button>
        </div>
      )}

      {knowledgeUnavailableCollections.length > 0 && (
        <div className="mcp-resource-skipped" role="status">
          <p>{t('chat.knowledge.unavailableIntro')}</p>
          <ul>
            {knowledgeUnavailableCollections.map((name) => (
              <li key={name}>{name}</li>
            ))}
          </ul>
          <button
            type="button"
            className="btn ghost"
            onClick={() => setKnowledgeUnavailableCollections([])}
          >
            {t('chat.knowledge.dismissUnavailable')}
          </button>
        </div>
      )}

      {conversationId && chatCommands?.allowed ? <RunningProcesses conversationId={conversationId} /> : null}
      {chatCommands?.allowed && chatCommands.folder && chatCommands.level === 'full' ? (
        <p className="composer-full-access" role="note">
          {t('chat.commands.fullStrip')}
        </p>
      ) : null}

      <Composer
        ref={composerRef}
        settings={settings}
        onSelectModel={onSelectModel}
        onSetModelImageInput={onSetModelImageInput}
        conversationId={conversationId}
        attachDropActive={attachDropActive}
        prompt={prompt}
        onPromptChange={setPrompt}
        onSend={(attachments) => {
          if (viewedHelper && !redirectTarget && helperDraftRef.current === viewedHelper.callId) {
            helperDraftRef.current = null;
            setRedirectError(t('chat.agentView.finishedKept', { name: viewedHelper.name }));
            return;
          }
          // From a finished helper's view the message is for the chat: back to it.
          if (agentView) navigateAgentView(0);
          void handleSend(undefined, attachments);
        }}
        placeholder={redirectTarget ? t('chat.agentView.tellPlaceholder', { name: redirectTarget.name }) : undefined}
        sendOverride={redirectTarget ? () => void sendToHelper(redirectTarget) : undefined}
        onStop={() => void handleCancel()}
        streaming={activeRequestId != null}
        queuedMessages={queuedForConversation}
        onRemoveQueued={removeQueued}
        onSendQueuedNow={(id) => {
          // Steer wins: interrupt the in-flight agent iteration and inject this
          // text; remaining queue stays. Non-agent streams cancel + resend.
          if (!conversationId) return;
          const item = listFor(messageQueuesRef.current, conversationId).find((q) => q.id === id);
          if (!item) return;
          setMessageQueues((current) => {
            const next = remove(current, conversationId, id);
            messageQueuesRef.current = next;
            return next;
          });
          void (async () => {
            const active = activeRequestRef.current;
            if (active?.isAgent) {
              try {
                await steerChatStream({
                  requestId: active.requestId,
                  conversationId,
                  text: item.text,
                });
                onStatus(makeStatus(t('chat.view.status.steering'), 'active', 'chat'));
                return;
              } catch (error) {
                onStatus(
                  makeStatus(
                    error instanceof Error ? error.message : t('chat.view.status.steerFailed'),
                    'error',
                    'chat',
                  ),
                );
              }
            }
            if (activeRequestRef.current) {
              skipNextDrainRef.current = true;
              await handleCancel();
            }
            await handleSend({
              text: item.text,
              history: turnsRef.current,
              attachments: item.attachments,
            });
          })();
        }}
        webSearchOn={webSearchOn}
        onWebSearchToggle={handleWebSearchToggle}
        researchOn={researchOn}
        onResearchToggle={handleResearchToggle}
        workspaceRoot={activeWorkspaceRoot}
        workspaceFromSettings={workspaceFromSettings}
        onWorkspacePick={() => void handleWorkspacePick()}
        onWorkspaceClear={() => void handleWorkspaceClear()}
        generationControls={conversationGenerationControls}
        userInstructions={conversationUserInstructions}
        project={conversationProject}
        onOpenProjectSettings={onOpenProjectSettings}
        onSaveChatSettings={(controls, instructions) =>
          void handleSaveChatSettings(controls, instructions)
        }
        skills={discoveredSkills}
        enabledSkillIds={enabledSkillIds}
        onToggleSkill={(id, on) => void handleToggleSkill(id, on)}
        collections={discoveredCollections}
        enabledCollectionIds={enabledCollectionIds}
        onToggleCollection={(id, on) => void handleToggleCollection(id, on)}
        excludedDocumentIds={excludedDocumentIds}
        onToggleDocumentExcluded={(id, excluded) => void handleToggleDocumentExcluded(id, excluded)}
        knowledgeRefs={composerKnowledgeRefs}
        onAddKnowledgeRef={handleAddKnowledgeRef}
        onRemoveKnowledgeRef={handleRemoveKnowledgeRef}
        onRefreshKnowledgeCapabilities={() => setKnowledgeReloadToken((n) => n + 1)}
        selectedAgent={composerAgent}
        statusAgentModel={statusAgentModel}
        onSelectAgent={deck || draft || compact ? undefined : setComposerAgent}
        mcpPrompts={mcpPrompts}
        mcpResources={mcpResources}
        attachedResources={attachedResources}
        onPickMcpPrompt={handlePickMcpPrompt}
        onToggleMcpResource={handleToggleMcpResource}
        onRefreshMcpCapabilities={() => setMcpReloadToken((n) => n + 1)}
        onOpenSettings={onOpenSettings}
        browser={deck || draft ? undefined : chatBrowser ?? { use: false, act: false, sites: [] }}
        onBrowserChange={deck || draft ? undefined : (use, act) => void handleBrowserChange(use, act)}
        onBrowserPaceChange={deck || draft ? undefined : (pace) => void handleBrowserPaceChange(pace)}
        onBrowserClearSites={deck || draft ? undefined : () => void handleBrowserClearSites()}
        commands={deck || draft ? null : chatCommands}
        onCommandsChange={deck || draft ? undefined : (level) => void handleCommandsChange(level)}
        onCommandRuleChange={deck || draft ? undefined : handleCommandRuleChange}
        commandRuleError={commandRuleError}
        usage={accumulatedUsage}
        contextTokens={contextTokens}
        compactThresholdPercent={compactThresholdPercent}
        draftSources={
          draft && !deck
            ? {
                webSearch: draftWebOn,
                documents: enabledCollectionIds.length,
                reports: draftSourcesOf(draft).researchRunIds.length,
                onOpen: onOpenDraftSources,
              }
            : undefined
        }
        showStarters={threadEmpty && !compact}
      />
      {threadEmpty && !compact && onOpenApp && onAllApps && (
        <YourAppsRow apps={yourApps} onOpen={onOpenApp} onAll={onAllApps} />
      )}
      {threadEmpty && !compact && ideaGallery && onPickIdea && (
        <IdeaGallery
          caps={ideaGallery.caps}
          state={ideaGallery.state}
          onPick={onPickIdea}
          onMore={onMoreIdeas}
          onHide={onHideIdeas}
          readyMade={readyMadeIdeas}
          onOpenReadyMade={onOpenReadyMade}
        />
      )}
      <div id="composer-anchor" tabIndex={-1} />
    </section>
      {/* Phase 7 / M-WebSearch: first-use consent dialog for the chat-bar toggle. */}
      <WebSearchConsentDialog
        visible={showChatConsent}
        onAllow={() => {
          setShowChatConsent(false);
          setWebSearchOn(true);
          // Persist the acknowledgement so the dialog never reappears.
          void updateSettings({ webSearchConsentAcknowledged: true });
        }}
        onDeny={() => {
          setShowChatConsent(false);
          // Remember the dismissal for this session only.
          setChatConsentDismissed(true);
        }}
      />
      {/* t0-8 M4: pre-send consent dialog for image generation, raised from
          handleSend's gate above rather than a toggle. */}
      <ImageGenerationConsentDialog
        visible={showImageGenerationConsent}
        onAllow={() => {
          setShowImageGenerationConsent(false);
          // Ref, not state -- visible immediately to the resumed send below,
          // which calls this same render's `handleSend` closure synchronously
          // (see the ref declarations' comment).
          imageGenerationConsentGrantedThisSessionRef.current = true;
          // Persist the acknowledgement so the dialog never reappears.
          void updateSettings({ imageGenerationConsentAcknowledged: true });
          const pending = pendingImageGenerationSendRef.current;
          pendingImageGenerationSendRef.current = null;
          void handleSend(pending?.override, pending?.composerAttachments);
        }}
        onDeny={() => {
          setShowImageGenerationConsent(false);
          // Remember the dismissal for this session only. Consent stays
          // unacknowledged, so the resumed send below goes out without
          // generate_image offered -- never a swallowed message.
          imageGenerationConsentDismissedRef.current = true;
          const pending = pendingImageGenerationSendRef.current;
          pendingImageGenerationSendRef.current = null;
          void handleSend(pending?.override, pending?.composerAttachments);
        }}
      />
      <WorkspaceToolsConsentDialog
        visible={showWorkspaceConsent}
        onAllow={() => {
          setShowWorkspaceConsent(false);
          void (async () => {
            try {
              await updateSettings({ workspaceToolsConsentAcknowledged: true });
              setWorkspacePicking(true);
              const path = await pickWorkspaceFolder();
              if (path == null) return;
              await bindWorkspaceFolder(path);
            } catch (error) {
              onStatus(error instanceof Error ? error.message : t('chat.view.status.couldNotSetWorkspaceFolder'));
            } finally {
              setWorkspacePicking(false);
            }
          })();
        }}
        onDeny={() => {
          setShowWorkspaceConsent(false);
        }}
      />
      <ConfirmDialog
        cancelLabel={t('common.actions.cancel')}
        open={editConfirm != null}
        title={
          editConfirm?.kind === 'fork'
            ? t('chat.view.editConfirm.forkTitle')
            : t('chat.view.editConfirm.replaceTitle')
        }
        description={
          editConfirm?.kind === 'fork'
            ? t('chat.view.editConfirm.forkDescription')
            : t('chat.view.editConfirm.replaceDescription')
        }
        confirmLabel={
          editConfirm?.kind === 'fork'
            ? t('chat.view.editConfirm.forkConfirmLabel')
            : t('chat.view.editConfirm.replaceConfirmLabel')
        }
        destructive={editConfirm?.kind === 'tip'}
        onCancel={() => setEditConfirm(null)}
        onConfirm={() => {
          if (!editConfirm) return;
          const { messageId, text } = editConfirm;
          void commitMessageEdit(messageId, text);
        }}
      />
      {scheduling ? (
        <RoutineDialog
          agent={scheduling.agent}
          task={scheduling.task}
          onClose={() => setScheduling(null)}
          onCreated={() => {
            onStatus(makeStatus(t('chat.view.status.routineCreated', { name: scheduling.agent.name }), 'success', 'chat'));
            setScheduling(null);
          }}
        />
      ) : null}
    </>
  );
});