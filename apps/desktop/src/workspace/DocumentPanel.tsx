import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import type { BrandConfig } from '@conduit/config-schema';
import type { AppSummary, Artifact, ArtifactContent, FileState } from '../ipc/contracts';
import { SavedAppBar } from '../apps/SavedAppBar';
import {
  exportSpreadsheetXlsx,
  exportWhiteboard,
  getArtifactContentBytes,
  openExternalUrl,
  parseBrandSource,
  readArtifactFileBytes,
  revealPath,
  setBrandConfig,
  artifactPrincipal,
} from '../ipc/client';
import { buildPreviewProps, resolveKind, selectRenderer } from '../artifacts/selectRenderer';
import { declaredHosts, declaredInputs, scriptedHosts } from '../artifacts/networkHosts';
import { useArtifactNetwork } from './useArtifactNetwork';
import { usePageBridge } from './usePageBridge';
import { usePageLlm } from './usePageLlm';
import {
  ArtifactNetworkBanner,
  ArtifactNetworkChip,
  ArtifactNetworkDialog,
  FullAccessBanner,
  FullAccessDialog,
} from './ArtifactNetwork';
import { PageLlmBanner, PageLlmDialog } from './PageLlmConsent';
import type { ArtifactColorScheme } from '../artifacts/HtmlArtifactRenderer';
import { artifactExternalLinkGrantKey, isHttpOrHttpsUrl } from '../artifacts/externalUrl';
import { DocumentPanelErrorBoundary } from '../artifacts/DocumentPanelErrorBoundary';
import { ArtifactEmptyState } from '../artifacts/ArtifactEmptyState';
import { ArtifactChatList, newestFirst } from '../artifacts/ArtifactChatList';
import { ArtifactSwitcher } from './ArtifactSwitcher';
import { inlineArtifactText } from '../artifacts/format';
import { ActivityCheckIcon, AppsIcon, CheckIcon, FilePlainIcon, ChevronRight, MoreIcon, PencilIcon, CopyIcon, DownloadIcon, TrashIcon } from '../icons';

/** The documents the Reviewer reads (agents::review::REVIEWABLE_KINDS). */
const REVIEWABLE_KINDS: readonly string[] = ['html', 'markdown', 'text'];
import { clearPageSiteData } from '../artifacts/pageSiteData';
import { Menu } from './Menu';
import { OpenExternalLinkDialog } from './OpenExternalLinkDialog';
import { readDocumentPeek, readExportMetadata, writeDocumentPeek } from '../shell/uiPrefs';
import { modShiftShortcutHint, modShortcutHint } from '../lib/shortcuts';
import type { PendingArtifact } from '../artifacts/pendingArtifact';
import { applyBrand, applyBrandTheme, clearBrand } from '../brand/applyBrand';
import { allowUserBranding } from '../brand/buildFlags';
import { ConfirmDialog } from '@conduit/ui';
import { useRichT, useT } from '../i18n';
import { useFormatters } from '../i18n/formatters';
import { documentKindLabel } from '../lib/documentKind';
import { useNow } from '../lib/useNow';
import { LiveDocumentPreview, type LiveDocumentSource } from '../artifacts/LiveDocumentPreview';
import { documentWriteDetail, stillWorkingText } from '../chat/documentWriteScan';
import { placeholderSections } from '../chat/documentBuild';

type DocTab = 'preview' | 'source';

/// Whether to show a sync/state dot for this artifact.
function showStateDot(state: FileState, hasFilePayload: boolean): boolean {
  if (!hasFilePayload) return false;
  return state === 'ok' || state === 'modified' || state === 'missing';
}

/// File-state → per-tab state-dot class (matches the CSS `tab-state` modifiers).
function tabStateClass(state: FileState): string {
  if (state === 'modified') return ' warn';
  if (state === 'missing') return ' bad';
  return '';
}


/// Version label for the metadata block + foot (sidecar metadata only; the
/// artifact model has no version history — contracts.ts note).
function versionLabel(artifact: Artifact): string | undefined {
  const v = artifact.metadata?.version;
  if (v == null || v === '') return undefined;
  return `v${String(v)}`;
}

function DocPlaceholder({ children }: { children: ReactNode }) {
  return <p className="doc-placeholder">{children}</p>;
}

interface DocumentPanelProps {
  artifact: Artifact | null;
  pendingArtifact?: PendingArtifact | null;
  /** The chat's running turn has changed this document ("Editing…", until
   *  the turn ends), or its last turn did ("Done"). */
  editState?: 'editing' | 'done';
  openArtifacts: Artifact[];
  fileStateMap: Record<string, FileState>;
  activeFileState: FileState;
  allowlist: string[];
  styledPreview?: boolean;
  effectiveTheme?: ArtifactColorScheme;
  docTab: DocTab;
  onSelectTab: (tab: DocTab) => void;
  onOpenArtifact: (id: string) => void;
  onSaveContent: (artifactId: string, content: ArtifactContent, mimeType?: string) => Promise<void>;
  onExport: (artifactId: string, includeMetadata: boolean) => Promise<void>;
  /** Save an HTML page as a mini-app (⋯ → Save as app). */
  onSaveAsApp?: (artifact: { id: string; title: string | null }, html: string) => void;
  /** The saved app this page is the source of: shows the "Update app" bar. */
  savedApp?: AppSummary | null;
  onUpdateSavedApp?: (app: AppSummary) => Promise<void>;
  onOpenSavedApp?: (app: AppSummary) => void;
  /** Have the Reviewer check this document against its request (⋯ → Have it reviewed). */
  onReview?: (artifact: Artifact) => void;
  /** A review of this document is under way. */
  reviewing?: boolean;
  onCloseTab?: (id: string) => void;
  /**
   * The open chat's artifacts. Chat only: with any, the panel lists them when
   * none is open (instead of the generic empty state), and the open
   * artifact's title becomes a switcher between them.
   */
  chatArtifacts?: readonly Artifact[];
  /** The header switcher picked another artifact: show it in this one's place. */
  onSwitchArtifact?: (id: string) => void;
  /** The header switcher's "All artifacts in this chat". */
  onShowArtifactList?: () => void;
  onCollapsePanel?: () => void;
  /** The panel is expanded (usePanelExpand). */
  expanded?: boolean;
  /** Expand the panel, or restore the layout. Omit to render no control. */
  onToggleExpand?: () => void;
  /// Clear a failed pending artifact (the panel's Dismiss action).
  onDismissPending?: () => void;
  /// The document tool call streaming right now, for the optional live preview.
  readLiveDocument?: () => LiveDocumentSource | null;
  onRenameArtifact?: (id: string, title: string) => void | Promise<void>;
  /** A whiteboard saved what the user changed on its canvas: the artifact as stored now. */
  onArtifactUpdated?: (artifact: Artifact) => void;
  onStatus?: (message: string) => void;
  /** Drafts a fix request in the composer when an HTML preview's script throws. */
  onAskToFix?: (prompt: string) => void;
  /** Validated `data:image/...` brand logo URI, threaded to the empty-state
   *  BrandMark. See `brand/logo.ts`. */
  logoSrc?: string;
  /**
   * The currently-active persisted brand (or `null` if unbranded), threaded
   * down purely so a preview started from this panel has something correct
   * to revert *to* — the stock look if nothing is active, or whatever is
   * already applied if something is. See `handleStopBrandPreview` below.
   */
  activeBrandConfig?: BrandConfig | null;
  /** Fired after "Apply" persists and applies a brand-theme artifact, so the
   *  app shell (sidebar wordmark, `App.tsx`'s own brand state) picks up the
   *  change without waiting for a reload — the same coherence hook
   *  `BrandingSection`'s `onBrandChange` serves for Settings. */
  onBrandApplied?: (config: BrandConfig) => void;
  /**
   * `AppSettings.brandingEnabled` — the user's own "Enable branding" toggle,
   * threaded down so the brand-eligibility check below can consult it
   * directly instead of only sniffing artifact content. Defaults `false`
   * (matching `AppSettings.branding_enabled`'s own opt-in-only default) so a
   * caller that forgets to pass it fails closed rather than silently
   * offering Preview/Apply.
   *
   * This matters beyond mere UX polish: unlike Apply (which round-trips
   * through `setBrandConfig`, itself now gated server-side — see
   * `commands::branding::guard_write`), Preview
   * (`handleBrandPreview`/`applyBrandTheme`) re-skins the running app's CSS
   * custom properties entirely client-side, with no IPC call at all. If
   * eligibility here did not also consult this flag, a user could hit
   * Preview while Settings reported branding disabled and watch the app
   * re-skin anyway — the exact "UI and running state disagree" failure this
   * whole gate exists to prevent.
   */
  brandingEnabled?: boolean;
  /**
   * Changes when local-only mode or the "pages can connect" switch does, so
   * the panel re-reads whether a page's requests are blocked (ADR-010).
   */
  networkPolicyKey?: string;
  /** Open the Ideas page from the empty panel. */
  onOpenIdeas?: () => void;
  /** UI revamp: the inspector's tab strip, shown at the top of the panel. */
  inspectorTabs?: ReactNode;
  /** When set, the inspector shows this (Activity or Sources) instead of the
   *  page. */
  inspectorView?: ReactNode;
}

/**
 * "214 lines · 18 KB · still working · 12s" for a document the model is writing.
 * Renders nothing until there is something to say: no content yet and not
 * stalled means the skeleton alone is still accurate.
 */
function PendingWriteProgress({ pending, className }: { pending: PendingArtifact; className: string }) {
  const t = useT();
  const fmt = useFormatters();
  const watching = pending.status !== 'failed' && !pending.produced;
  const now = useNow(watching);
  const lastActivityAt = pending.progress?.lastActivityAt ?? pending.startedAt;
  const parts = [
    pending.progress ? documentWriteDetail(pending.progress, t, fmt) : undefined,
    watching ? stillWorkingText(lastActivityAt, now, t) : undefined,
  ].filter(Boolean);
  if (parts.length === 0) return null;
  return (
    <span className={className} aria-hidden="true">
      {parts.join(' · ')}
    </span>
  );
}

function ArtifactPendingState({
  pending,
  onCollapsePanel,
  collapseShortcutHint,
  onDismissPending,
  readLiveDocument,
  allowlist,
  styledPreview,
  effectiveTheme,
}: {
  pending: PendingArtifact;
  onCollapsePanel?: () => void;
  collapseShortcutHint?: string;
  onDismissPending?: () => void;
  readLiveDocument?: () => LiveDocumentSource | null;
  allowlist: string[];
  styledPreview: boolean;
  effectiveTheme: ArtifactColorScheme;
}) {
  const t = useT();
  const [peek, setPeek] = useState(() => readDocumentPeek() === 'on');
  const kindLabel = documentKindLabel(pending.kind, t);
  const title = pending.title?.trim() || t('workspace.documentPanel.pending.title', { kind: kindLabel });
  const isEdit = pending.mode === 'edit';
  const actionLabel = isEdit
    ? t('workspace.documentPanel.pending.actionUpdating')
    : t('workspace.documentPanel.pending.actionGenerating');
  // A turn that died mid-write leaves this panel as the only surface still
  // claiming to be working. `failed` stops the shimmer and says what happened
  // instead of vanishing, which would read as the document quietly succeeding
  // somewhere else.
  const failed = pending.status === 'failed';
  const statusText = failed
    ? t('workspace.documentPanel.pending.statusFailed')
    : isEdit
      ? t('workspace.documentPanel.pending.statusUpdating')
      : t('workspace.documentPanel.pending.statusGenerating');
  // Offered only while content is actually streaming in: a provider that sends
  // the whole document at once has nothing to preview until it is done.
  const canPeek =
    readLiveDocument !== undefined && !failed && !isEdit && !pending.produced && (pending.progress?.contentChars ?? 0) > 0;
  const peeking = canPeek && peek;
  function togglePeek() {
    const next = !peek;
    setPeek(next);
    writeDocumentPeek(next ? 'on' : 'off');
  }

  return (
    <section
      className="doc-panel doc-panel-pending"
      aria-label={t('workspace.documentPanel.ariaLabel')}
      {...(failed ? {} : { 'aria-busy': true as const })}
    >
      <div className="doc-toolbar">
        <div className="doc-toolbar-title">
          <div className="ficon"><FilePlainIcon /></div>
          <div className="doc-title">
            <b title={title}>{title}</b>
            <small>{kindLabel} · {statusText}</small>
          </div>
        </div>
        <span className="doc-toolbar-spacer" />
        {(onCollapsePanel || canPeek) && (
          <div className="doc-actions">
            {canPeek && (
              <button
                className="btn ghost live-preview-toggle"
                type="button"
                aria-pressed={peek}
                title={t('workspace.documentPanel.pending.peekHint')}
                onClick={togglePeek}
              >
                {t('workspace.documentPanel.pending.peek')}
              </button>
            )}
            {onCollapsePanel && (
            <button
              className="icon-btn"
              type="button"
              aria-label={t('workspace.documentPanel.hidePanelAriaLabel')}
              aria-pressed={false}
              title={
                collapseShortcutHint
                  ? t('workspace.documentPanel.hidePanelTitleWithShortcut', { shortcut: collapseShortcutHint })
                  : t('workspace.documentPanel.hidePanelAriaLabel')
              }
              onClick={onCollapsePanel}
            >
              <ChevronRight />
            </button>
            )}
          </div>
        )}
      </div>
      <div className="doc-body scroll">
        {failed ? (
          <div className="artifact-pending failed" role="alert">
            <p className="artifact-pending-copy">
              {t('workspace.documentPanel.pending.failed', {
                noun: isEdit
                  ? t('workspace.documentPanel.pending.nounUpdate')
                  : t('workspace.documentPanel.pending.nounGeneration'),
                detail: pending.error?.trim() || t('workspace.documentPanel.pending.failedDefaultDetail'),
              })}
            </p>
            {onDismissPending && (
              <button type="button" className="btn" onClick={onDismissPending}>
                {t('common.actions.dismiss')}
              </button>
            )}
          </div>
        ) : peeking && readLiveDocument ? (
          <div className="artifact-pending peek">
            <PendingWriteProgress pending={pending} className="artifact-pending-progress" />
            <div className="live-preview">
              <LiveDocumentPreview
                kind={pending.kind}
                readSource={readLiveDocument}
                allowlist={allowlist}
                styledPreview={styledPreview}
                colorScheme={effectiveTheme}
              />
            </div>
          </div>
        ) : (
          <div className="artifact-pending">
            <div className="artifact-skeleton" aria-hidden="true" />
            <p className="artifact-pending-copy">
              {pending.kind === 'spreadsheet'
                ? t(isEdit ? 'artifacts.spreadsheet.updating' : 'artifacts.spreadsheet.writing')
                : pending.kind === 'whiteboard'
                  ? t(isEdit ? 'artifacts.whiteboard.updating' : 'artifacts.whiteboard.writing')
                  : t('workspace.documentPanel.pending.body', { action: actionLabel, kind: pending.kind })}
            </p>
            <PendingWriteProgress pending={pending} className="artifact-pending-progress" />
          </div>
        )}
      </div>
    </section>
  );
}

/** Two arrows pointing out to opposite corners. */
function ExpandIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M14 4h6v6M20 4l-7 7M10 20H4v-6M4 20l7-7" />
    </svg>
  );
}

/** Two arrows pointing back in, from opposite corners. */
function RestoreIcon() {
  return (
    <svg viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth={1.8} strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d="M19 11h-6V5M13 11l7-7M5 13h6v6M11 13l-7 7" />
    </svg>
  );
}

export function DocumentPanel({
  artifact,
  pendingArtifact = null,
  editState,
  openArtifacts,
  fileStateMap,
  activeFileState,
  allowlist,
  styledPreview = true,
  effectiveTheme = 'light',
  docTab,
  onSelectTab,
  onOpenArtifact,
  onSaveContent,
  onExport,
  onSaveAsApp,
  savedApp = null,
  onUpdateSavedApp,
  onOpenSavedApp,
  onReview,
  reviewing = false,
  onCloseTab,
  chatArtifacts,
  onSwitchArtifact,
  onShowArtifactList,
  onCollapsePanel,
  expanded = false,
  onToggleExpand,
  onDismissPending,
  readLiveDocument,
  onRenameArtifact,
  onArtifactUpdated,
  onStatus,
  onAskToFix,
  logoSrc,
  activeBrandConfig = null,
  onBrandApplied,
  brandingEnabled = false,
  networkPolicyKey = '',
  onOpenIdeas,
  inspectorTabs,
  inspectorView,
}: DocumentPanelProps) {
  const t = useT();
  const tr = useRichT();
  const fmt = useFormatters();
  const [copied, setCopied] = useState(false);
  const [editingTabId, setEditingTabId] = useState<string | null>(null);
  const [editingTabValue, setEditingTabValue] = useState('');
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement>(null);
  const menuTriggerRef = useRef<HTMLButtonElement>(null);

  const raw = useMemo(() => (artifact ? inlineArtifactText(artifact) : ''), [artifact]);
  const isFilePayload = artifact?.contentPath != null;
  const multiOpen = openArtifacts.length > 1;
  const switchable = useMemo(() => newestFirst(chatArtifacts ?? []), [chatArtifacts]);
  const collapseHint = modShortcutHint('J');
  const expandHint = modShiftShortcutHint('E');

  const [loadedText, setLoadedText] = useState<string | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  useEffect(() => {
    setLoadedText(null);
    setLoadFailed(false);
    if (!artifact || !isFilePayload) return;
    let cancelled = false;
    void (async () => {
      try {
        const bytes = await getArtifactContentBytes(artifact.id);
        if (cancelled) return;
        setLoadedText(new TextDecoder().decode(new Uint8Array(bytes)));
      } catch {
        if (!cancelled) setLoadFailed(true);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [artifact, isFilePayload]);

  const effectiveArtifact: Artifact | null = useMemo(() => {
    if (!artifact) return null;
    if (loadedText != null) {
      return { ...artifact, contentText: artifact.contentText ?? loadedText };
    }
    return artifact;
  }, [artifact, loadedText]);

  const sourceText = useMemo(() => (effectiveArtifact ? inlineArtifactText(effectiveArtifact) : ''), [effectiveArtifact]);
  const pendingSectionCount = useMemo(() => placeholderSections(sourceText).length, [sourceText]);

  // Network access for a saved HTML page (ADR-010): the page's fetch() waits
  // on the reader's decision per site; the chip lists every site and request.
  const networkArtifactId =
    effectiveArtifact && resolveKind(effectiveArtifact.kind, effectiveArtifact.mimeType) === 'html'
      ? effectiveArtifact.id
      : null;
  const network = useArtifactNetwork(
    networkArtifactId ? artifactPrincipal(networkArtifactId) : null,
    sourceText,
    networkPolicyKey,
  );
  // Model access for a saved HTML page (ADR-014), same principal as the
  // network bridge above.
  const llm = usePageLlm(networkArtifactId ? artifactPrincipal(networkArtifactId) : null);
  // window.conduit.storage (ADR-012) + window.conduit.llm (ADR-014) for a
  // saved HTML page, same principal as the network bridge above.
  const bridge = usePageBridge(networkArtifactId ? artifactPrincipal(networkArtifactId) : null, llm.handler);
  // Launch inputs (ADR-013): a chat page gets its declared defaults and no
  // form — the form is an app-only feature (AppView/AppInputsDialog); a page
  // still in a chat is edited by asking for a change. `undefined` (not `{}`)
  // for a page with no declared inputs, so `window.conduit.inputs` is simply
  // absent rather than an always-empty object.
  const declaredPageInputs = useMemo(
    () => (networkArtifactId ? declaredInputs(sourceText) : []),
    [networkArtifactId, sourceText],
  );
  const pageInputValues = useMemo(() => {
    if (declaredPageInputs.length === 0) return undefined;
    const values: Record<string, unknown> = {};
    for (const input of declaredPageInputs) {
      if (input.default !== undefined) values[input.id] = input.default;
    }
    return values;
  }, [declaredPageInputs]);
  const networkDeclared = useMemo(() => (networkArtifactId ? declaredHosts(sourceText) : []), [networkArtifactId, sourceText]);
  const networkScripted = useMemo(() => {
    if (!networkArtifactId) return [];
    const declared = new Set(networkDeclared.map((d) => d.origin));
    return scriptedHosts(sourceText).filter((origin) => !declared.has(origin));
  }, [networkArtifactId, sourceText, networkDeclared]);
  const [networkReviewOpen, setNetworkReviewOpen] = useState(false);
  const networkPendingOrigins = useMemo(() => network.pending.map((p) => p.origin), [network.pending]);
  const { decide: decideNetwork } = network;
  const handleNetworkDecision = useCallback(
    (decision: 'deny' | 'session' | 'page', anySite = false) => {
      setNetworkReviewOpen(false);
      void decideNetwork(networkPendingOrigins, decision, anySite);
    },
    [decideNetwork, networkPendingOrigins],
  );
  useEffect(() => {
    if (network.pending.length === 0) setNetworkReviewOpen(false);
  }, [network.pending.length]);
  // Full web access (ADR-007): offered when the page tried to load something
  // its CSP stopped.
  const [fullAccessReviewOpen, setFullAccessReviewOpen] = useState(false);
  const { allowFullAccess, dismissFullAccess } = network;
  const handleAllowFullAccess = useCallback(() => {
    setFullAccessReviewOpen(false);
    void allowFullAccess();
  }, [allowFullAccess]);
  const handleNotNowFullAccess = useCallback(() => {
    setFullAccessReviewOpen(false);
    dismissFullAccess();
  }, [dismissFullAccess]);
  // "Clear site data": what a page with full web access keeps on its own
  // origin (cookies, storage), like a browser's. Bumped after, to reload.
  const [siteDataConfirmOpen, setSiteDataConfirmOpen] = useState(false);
  const [siteDataRevision, setSiteDataRevision] = useState(0);
  const handleClearSiteData = useCallback(async () => {
    setSiteDataConfirmOpen(false);
    if (!networkArtifactId) return;
    const ok = await clearPageSiteData(artifactPrincipal(networkArtifactId));
    setSiteDataRevision((r) => r + 1);
    onStatus?.(
      ok ? t('workspace.documentPanel.toast.siteDataCleared') : t('workspace.documentPanel.toast.siteDataClearFailed'),
    );
  }, [networkArtifactId, onStatus, t]);
  const [llmReviewOpen, setLlmReviewOpen] = useState(false);
  const { decide: decideLlm } = llm;
  const handleLlmDecision = useCallback(
    (decision: 'deny' | 'session' | 'page') => {
      setLlmReviewOpen(false);
      void decideLlm(decision);
    },
    [decideLlm],
  );
  useEffect(() => {
    if (!llm.pending) setLlmReviewOpen(false);
  }, [llm.pending]);
  const [draft, setDraft] = useState('');
  const [saving, setSaving] = useState(false);
  const [savedSource, setSavedSource] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [exportingXlsx, setExportingXlsx] = useState(false);
  const [exportingBoard, setExportingBoard] = useState(false);
  const [dismissedModified, setDismissedModified] = useState(false);
  // Session-only: first "Open link" for an artifact+content unlocks later
  // http(s) clicks in that same artifact until the content changes or the app restarts.
  const externalLinkGrantsRef = useRef<Set<string>>(new Set());
  const [pendingExternalUrl, setPendingExternalUrl] = useState<string | null>(null);
  // V7 §8.7 — the metadata sidecar is a persistent preference (Settings →
  // Advanced), not a per-export checkbox inside an action menu.
  const includeMetadata = readExportMetadata() === 'on';

  // ── Brand-theme Preview/Apply (white-label plan §4, Phase 4) ───────────
  //
  // Eligibility is "branding is actually permitted, AND the content is
  // Markdown starting with `+++`, AND `parseBrandSource` accepts it" — never
  // just content sniffing on its own. A `+++` prefix only means "might be
  // TOML frontmatter"; plenty of ordinary Markdown could start that way by
  // coincidence or by a user deliberately writing about the format. Showing
  // branding actions on a document that fails validation (or that
  // `parseBrandSource` can't even reach, e.g. because the command isn't
  // registered yet) would be misleading, so an invalid/unreachable source
  // shows nothing at all — never an error banner — exactly mirroring how an
  // ordinary artifact with no `+++` prefix is treated.
  //
  // `brandingPermitted` folds in both authorization flags, mirroring
  // `commands::branding::guard_write` on the Rust side (which every
  // persisting write now runs through):
  //   - `allowUserBranding` (`brand/buildFlags.ts`): the Mode B build-time
  //     lock. A locked build's `set_brand_config`/`apply_brand_edits` always
  //     refuse server-side regardless of this check, so offering
  //     Preview/Apply here would be a pure dead end — the button would do
  //     nothing a user can act on short of a different build.
  //   - `brandingEnabled` (this panel's own prop, from
  //     `AppSettings.branding_enabled`): unlike the build lock, this is
  //     genuinely gating something reachable here that IPC alone cannot
  //     catch. `handleBrandPreview` calls `applyBrandTheme` directly against
  //     `document.documentElement` with no IPC round trip at all — if
  //     eligibility here ignored this flag, clicking Preview while Settings
  //     reports branding disabled would re-skin the running app anyway, the
  //     UI and the persisted setting visibly disagreeing. Folding it in here
  //     means that action is never offered in the first place, not merely
  //     rejected after the fact the way a server round trip could.
  const brandingPermitted = allowUserBranding && brandingEnabled;

  const [brandCandidate, setBrandCandidate] = useState<{ artifactId: string; config: BrandConfig } | null>(null);
  const [brandPreviewing, setBrandPreviewing] = useState(false);
  const [confirmApplyBrand, setConfirmApplyBrand] = useState(false);
  const [applyingBrand, setApplyingBrand] = useState(false);
  const [brandApplyError, setBrandApplyError] = useState<string | null>(null);

  const looksLikeBrandSource =
    brandingPermitted && artifact?.kind === 'markdown' && sourceText.trimStart().startsWith('+++');

  useEffect(() => {
    setBrandCandidate(null);
    setBrandApplyError(null);
    if (!artifact || !looksLikeBrandSource) return;
    let cancelled = false;
    const artifactId = artifact.id;
    void (async () => {
      try {
        const config = await parseBrandSource(sourceText);
        if (!cancelled) setBrandCandidate({ artifactId, config });
      } catch {
        // Not a valid brand, or `parse_brand_source` isn't registered yet —
        // either way, degrade to "show nothing" rather than an error banner.
      }
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [artifact?.id, looksLikeBrandSource, sourceText]);

  // `brandingPermitted` is re-checked here too, not just folded into
  // `looksLikeBrandSource` above: the effect that populates `brandCandidate`
  // only re-runs (and clears it) after `brandingPermitted` flips and a
  // render has committed, so re-checking it directly here closes that
  // one-render gap instead of trusting the effect alone.
  const brandEligible =
    brandingPermitted && brandCandidate != null && brandCandidate.artifactId === artifact?.id;

  // Refs so the "leaving this artifact" cleanup below always reverts using
  // the *latest* preview/active-brand/theme values rather than whatever was
  // current when the effect was set up — same technique, for the same
  // reason, as `BrandingSection.tsx`'s own unmount cleanup.
  const brandPreviewingRef = useRef(brandPreviewing);
  const activeBrandConfigRef = useRef(activeBrandConfig);
  const effectiveThemeRef = useRef(effectiveTheme);
  useEffect(() => {
    brandPreviewingRef.current = brandPreviewing;
  }, [brandPreviewing]);
  useEffect(() => {
    activeBrandConfigRef.current = activeBrandConfig;
  }, [activeBrandConfig]);
  useEffect(() => {
    effectiveThemeRef.current = effectiveTheme;
  }, [effectiveTheme]);

  // Switching to a different artifact (or unmounting) while previewing must
  // not leave the whole app stuck on a never-saved candidate theme with no
  // banner left to back out of it: revert to whatever was actually active
  // (or the stock look), and reset the local "previewing" flag for the newly
  // shown artifact.
  useEffect(() => {
    setBrandPreviewing(false);
    setConfirmApplyBrand(false);
    return () => {
      if (!brandPreviewingRef.current) return;
      if (activeBrandConfigRef.current) {
        applyBrandTheme(activeBrandConfigRef.current, effectiveThemeRef.current);
      } else {
        clearBrand();
      }
    };
  }, [artifact?.id]);

  /**
   * Preview: colours only, applied straight through `applyBrandTheme` — never
   * `applyBrand()`, which also writes the pre-paint `localStorage` cache. An
   * unpreviewed/abandoned theme must never resurrect on next launch, so a
   * preview must leave that cache untouched exactly like `BrandingSection`'s
   * own live-preview effect does.
   */
  function handleBrandPreview() {
    if (!brandCandidate) return;
    applyBrandTheme(brandCandidate.config, effectiveTheme);
    setBrandPreviewing(true);
    onStatus?.(t('workspace.documentPanel.toast.previewingTheme'));
  }

  /** The way back out of a preview: restore whatever was actually active
   *  (or the stock look if nothing was), same logic as the unmount cleanup
   *  above but user-triggered instead of implicit. */
  function handleStopBrandPreview() {
    if (activeBrandConfig) {
      applyBrandTheme(activeBrandConfig, effectiveTheme);
    } else {
      clearBrand();
    }
    setBrandPreviewing(false);
    onStatus?.(t('workspace.documentPanel.toast.stoppedPreviewing'));
  }

  /** Apply: persist through the same `set_brand_config` path Settings' brand
   *  import uses, then fully apply the re-parsed result (identity + palette
   *  + the pre-paint cache) — unlike Preview, Apply is meant to survive a
   *  relaunch. Confirmed first (`confirmApplyBrand`) because this replaces
   *  the user's existing brand outright with no merge. */
  async function handleApplyBrandConfirmed() {
    if (!brandCandidate) return;
    setApplyingBrand(true);
    setBrandApplyError(null);
    try {
      const result = await setBrandConfig(sourceText);
      applyBrand(result, effectiveTheme);
      onBrandApplied?.(result);
      setBrandPreviewing(false);
      setConfirmApplyBrand(false);
      onStatus?.(t('workspace.documentPanel.toast.brandApplied'));
    } catch (e) {
      const message = e instanceof Error ? e.message : typeof e === 'string' ? e : String(e);
      setBrandApplyError(message);
      onStatus?.(t('workspace.documentPanel.toast.applyFailed', { error: message }));
    } finally {
      setApplyingBrand(false);
    }
  }

  const externalLinkGrantKey = useMemo(() => {
    if (!effectiveArtifact) return null;
    const content = effectiveArtifact.contentText ?? sourceText;
    return artifactExternalLinkGrantKey(effectiveArtifact.id, content);
  }, [effectiveArtifact, sourceText]);

  const openValidatedExternalUrl = useCallback(
    async (url: string) => {
      try {
        await openExternalUrl(url);
      } catch (err) {
        onStatus?.(err instanceof Error ? err.message : String(err));
      }
    },
    [onStatus],
  );

  const handleExternalLink = useCallback(
    (url: string) => {
      if (!isHttpOrHttpsUrl(url)) return;
      if (externalLinkGrantKey && externalLinkGrantsRef.current.has(externalLinkGrantKey)) {
        void openValidatedExternalUrl(url);
        return;
      }
      setPendingExternalUrl(url);
    },
    [externalLinkGrantKey, openValidatedExternalUrl],
  );

  const handleConfirmExternalLink = useCallback(() => {
    const url = pendingExternalUrl;
    setPendingExternalUrl(null);
    if (!url) return;
    if (externalLinkGrantKey) {
      externalLinkGrantsRef.current.add(externalLinkGrantKey);
    }
    void openValidatedExternalUrl(url);
  }, [pendingExternalUrl, externalLinkGrantKey, openValidatedExternalUrl]);

  const handleCancelExternalLink = useCallback(() => {
    setPendingExternalUrl(null);
  }, []);

  useEffect(() => {
    setDraft(sourceText);
    setSavedSource(false);
  }, [sourceText]);

  useEffect(() => {
    setDismissedModified(false);
    setMenuOpen(false);
    setPendingExternalUrl(null);
  }, [artifact?.id, activeFileState]);

  useEffect(() => {
    if (!menuOpen) return;
    function handleClick(event: MouseEvent) {
      if (menuRef.current && !menuRef.current.contains(event.target as Node)) {
        setMenuOpen(false);
      }
    }
    document.addEventListener('mousedown', handleClick);
    return () => document.removeEventListener('mousedown', handleClick);
  }, [menuOpen]);

  // Esc closes the active artifact when focus is inside the panel (not in an
  // editable field), returning to the chat's list (or the empty state).
  useEffect(() => {
    if (!artifact || !onCloseTab) return;
    const artifactId = artifact.id;
    function handleKey(event: KeyboardEvent) {
      if (event.key !== 'Escape' || event.defaultPrevented) return;
      const target = event.target as HTMLElement | null;
      if (target?.closest('input, textarea, [contenteditable="true"]')) return;
      const panel = target?.closest('.doc-panel');
      if (!panel || panel.classList.contains('doc-panel-empty')) return;
      event.preventDefault();
      onCloseTab?.(artifactId);
    }
    document.addEventListener('keydown', handleKey);
    return () => document.removeEventListener('keydown', handleKey);
  }, [artifact, onCloseTab]);

  const dirty = draft !== sourceText;

  // Activity or Sources: the panel is the inspector, with the page one tab away.
  if (inspectorView) {
    return (
      <section className="doc-panel inspector-host" aria-label={t('workspace.documentPanel.ariaLabel')}>
        {inspectorTabs}
        {inspectorView}
      </section>
    );
  }

  const showCreatePending =
    pendingArtifact != null &&
    (pendingArtifact.mode === 'create' || !artifact);

  if (showCreatePending && pendingArtifact) {
    return (
      <ArtifactPendingState
        pending={pendingArtifact}
        onCollapsePanel={onCollapsePanel}
        collapseShortcutHint={collapseHint}
        onDismissPending={onDismissPending}
        readLiveDocument={readLiveDocument}
        allowlist={allowlist}
        styledPreview={styledPreview}
        effectiveTheme={effectiveTheme}
      />
    );
  }

  if (!artifact) {
    if (switchable.length > 0) {
      return (
        <ArtifactChatList
          artifacts={switchable}
          onOpen={onOpenArtifact}
          onCollapsePanel={onCollapsePanel}
          collapseShortcutHint={collapseHint}
          inspectorTabs={inspectorTabs}
        />
      );
    }
    return <ArtifactEmptyState logoSrc={logoSrc} onOpenIdeas={onOpenIdeas} />;
  }

  const name = artifact.title ?? t('workspace.documentPanel.untitledArtifact');
  const kindLabel = documentKindLabel(artifact.kind, t);

  async function handleCopy() {
    if (!raw) return;
    try {
      await navigator.clipboard.writeText(raw);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1400);
      setMenuOpen(false);
    } catch {
      /* ignore */
    }
  }

  async function handleSaveSource() {
    if (!artifact || !dirty || saving) return;
    setSaving(true);
    try {
      await onSaveContent(artifact.id, { kind: 'text', text: draft }, artifact.mimeType);
      setSavedSource(true);
      window.setTimeout(() => setSavedSource(false), 1400);
    } catch {
      /* failure surfaces via the App status line */
    } finally {
      setSaving(false);
    }
  }

  async function handleUseDisk() {
    if (!artifact || !artifact.contentPath || saving) return;
    setSaving(true);
    try {
      const bytes = await readArtifactFileBytes(artifact.id);
      const path = artifact.contentPath;
      const filename = path.includes('/') ? path.split('/').slice(1).join('/') : path;
      await onSaveContent(artifact.id, { kind: 'file', bytes, filename }, artifact.mimeType);
      setDismissedModified(true);
    } catch {
      /* failure surfaces via the App status line */
    } finally {
      setSaving(false);
    }
  }

  /// Export, then show the user where the file landed. This absorbs the old
  /// "Reveal in Explorer" item, which was disabled in every real session:
  /// artifact payloads live in the database as text, so `contentPath` is never
  /// set and there is no file to reveal until an export writes one.
  async function handleExport() {
    if (!artifact || exporting) return;
    setExporting(true);
    try {
      await onExport(artifact.id, includeMetadata);
      setMenuOpen(false);
      // The export has already been reported by the App status line; a file
      // manager that refuses to open must not make it look like a failure.
      try {
        await revealPath();
      } catch {
        /* export succeeded; revealing is a convenience */
      }
    } catch {
      /* failure surfaces via the App status line */
    } finally {
      setExporting(false);
    }
  }

  /// Save a spreadsheet as an .xlsx. Rust opens the save dialog, computes the
  /// formulas and writes the file; a cancelled dialog is not an error.
  async function handleExportXlsx() {
    if (!artifact || exportingXlsx) return;
    setExportingXlsx(true);
    try {
      const result = await exportSpreadsheetXlsx(artifact.id);
      setMenuOpen(false);
      if (result.saved) {
        const name = result.path ? (result.path.split(/[\\/]/).pop() ?? result.path) : (artifact.title ?? '');
        onStatus?.(t('workspace.documentPanel.toast.xlsxSaved', { name }));
      }
    } catch (err) {
      onStatus?.(
        t('workspace.documentPanel.toast.xlsxFailed', { error: err instanceof Error ? err.message : String(err) }),
      );
    } finally {
      setExportingXlsx(false);
    }
  }

  /// Save a whiteboard as a picture, Mermaid or JSON. The canvas code draws
  /// the picture in the current theme (loaded only now); Rust opens the save
  /// dialog and writes the file.
  async function handleExportBoard(format: 'png' | 'svg' | 'mmd' | 'json') {
    if (!artifact || exportingBoard) return;
    setExportingBoard(true);
    try {
      const [{ exportContent }, { parseBoard }] = await Promise.all([
        import('../artifacts/whiteboard/boardExport'),
        import('../artifacts/whiteboard/parseBoard'),
      ]);
      const board = parseBoard(artifact.contentJson);
      if (!board) throw new Error(t('workspace.documentPanel.toast.boardUnreadable'));
      const result = await exportWhiteboard(artifact.id, format, await exportContent(board, format));
      setMenuOpen(false);
      if (result.saved) {
        const name = result.path ? (result.path.split(/[\\/]/).pop() ?? result.path) : (artifact.title ?? '');
        onStatus?.(t('workspace.documentPanel.toast.fileSaved', { name }));
      }
    } catch (err) {
      onStatus?.(
        t('workspace.documentPanel.toast.fileFailed', { error: err instanceof Error ? err.message : String(err) }),
      );
    } finally {
      setExportingBoard(false);
    }
  }

  // Only a file-backed artifact has a path to show; one kept in the database has none.
  const artifactPath = artifact.contentPath ?? null;
  const metaModified = fmt.timeAgo(artifact.updatedAt ?? artifact.createdAt);
  const metaSize = fmt.size(artifact.sizeBytes);
  const metaVersion = versionLabel(artifact);
  const footMeta = [
    metaSize,
    ...(metaVersion ? [metaVersion] : []),
    t('workspace.documentPanel.savedAt', { modified: metaModified }),
  ].join(' · ');

  // The title is a switcher once the chat has more than one artifact (and
  // the panel was given the ways to switch); -1 keeps the plain title.
  const switchIndex = switchable.length > 1 ? switchable.findIndex((a) => a.id === artifact.id) : -1;
  const switcher =
    switchIndex >= 0 && onSwitchArtifact && onShowArtifactList
      ? { index: switchIndex, select: onSwitchArtifact, showAll: onShowArtifactList }
      : null;

  const renameButton = onRenameArtifact && (
    <button
      className="icon-btn tab-rename"
      type="button"
      aria-label={t('workspace.documentPanel.renameAriaLabel', { name })}
      title={t('common.actions.rename')}
      onClick={() => beginRename(artifact.id, name)}
    >
      <PencilIcon />
    </button>
  );
  const closeButton = onCloseTab && (
    <button
      className="icon-btn tab-close"
      type="button"
      aria-label={t('workspace.documentPanel.closeAriaLabel', { name })}
      title={t('common.actions.close')}
      onClick={() => onCloseTab(artifact.id)}
    >
      &times;
    </button>
  );

  function beginRename(id: string, currentTitle: string) {
    setEditingTabId(id);
    setEditingTabValue(currentTitle);
  }

  function commitRename() {
    const v = editingTabValue.trim();
    if (v && onRenameArtifact && artifact) void onRenameArtifact(artifact.id, v);
    setEditingTabId(null);
    setEditingTabValue('');
  }

  function cancelRename() {
    setEditingTabId(null);
    setEditingTabValue('');
  }

  return (
    <section
      className="doc-panel"
      aria-label={t('workspace.documentPanel.ariaLabel')}
      data-doc-tab={docTab}
      data-file-state={activeFileState}
      data-multi-open={multiOpen ? 'true' : 'false'}
    >
      {inspectorTabs}
      <div className="doc-toolbar">
        {!multiOpen ? (
          <div className="doc-toolbar-title">
            <div className="ficon"><FilePlainIcon /></div>
            <div className="doc-title">
              {editingTabId === artifact.id ? (
                <input
                  className="inline-title-input"
                  value={editingTabValue}
                  autoFocus
                  onChange={(e) => setEditingTabValue(e.target.value)}
                  onBlur={commitRename}
                  onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                      e.preventDefault();
                      commitRename();
                    } else if (e.key === 'Escape') {
                      e.preventDefault();
                      cancelRename();
                    }
                  }}
                />
              ) : switcher ? (
                <div className="doc-title-row">
                  <ArtifactSwitcher
                    artifacts={switchable}
                    currentId={artifact.id}
                    onSelect={switcher.select}
                    onShowAll={switcher.showAll}
                  >
                    <span className="doc-switcher-label">
                      <b title={name}>{name}</b>
                      <small>
                        {kindLabel} ·{' '}
                        {t('workspace.documentPanel.switcher.position', {
                          index: switcher.index + 1,
                          total: switchable.length,
                        })}
                        {showStateDot(activeFileState, isFilePayload) && (
                          <span className={`tab-state inline${tabStateClass(activeFileState)}`} aria-hidden="true" />
                        )}
                      </small>
                    </span>
                  </ArtifactSwitcher>
                  {renameButton}
                  {closeButton}
                </div>
              ) : (
                <div className="doc-title-row">
                  <b title={name}>{name}</b>
                  {renameButton}
                  {closeButton}
                </div>
              )}
              {!switcher || editingTabId === artifact.id ? (
                <small>
                  {kindLabel}
                  {showStateDot(activeFileState, isFilePayload) && (
                    <span className={`tab-state inline${tabStateClass(activeFileState)}`} aria-hidden="true" />
                  )}
                </small>
              ) : null}
            </div>
          </div>
        ) : (
          <>
          <div className="artifact-tabs" aria-label={t('workspace.documentPanel.openArtifactsAriaLabel')}>
            {openArtifacts.map((a) => {
              const state = fileStateMap[a.id] ?? 'noFileContent';
              const tabTitle = a.title ?? t('workspace.documentPanel.untitledArtifact');
              const isActive = a.id === artifact.id;
              return (
                <div
                  key={a.id}
                  className={`artifact-file-tab${isActive ? ' active' : ''}`}
                  data-state={state}
                >
                  <button
                    className="tab-select"
                    type="button"
                    title={tabTitle}
                    aria-current={isActive ? 'page' : undefined}
                    onClick={() => onOpenArtifact(a.id)}
                  >
                    <FilePlainIcon />
                    {editingTabId === a.id && isActive ? (
                      <input
                        className="inline-title-input tab-name"
                        value={editingTabValue}
                        autoFocus
                        onClick={(e) => e.stopPropagation()}
                        onChange={(e) => setEditingTabValue(e.target.value)}
                        onBlur={commitRename}
                        onKeyDown={(e) => {
                          if (e.key === 'Enter') {
                            e.preventDefault();
                            commitRename();
                          } else if (e.key === 'Escape') {
                            e.preventDefault();
                            cancelRename();
                          }
                        }}
                      />
                    ) : (
                      <span className="tab-name">{tabTitle}</span>
                    )}
                    {showStateDot(state, a.contentPath != null) && (
                      <span className={`tab-state${tabStateClass(state)}`} aria-hidden="true" />
                    )}
                  </button>
                  {isActive && onRenameArtifact && editingTabId !== a.id && (
                    <button
                      className="tab-rename"
                      type="button"
                      aria-label={t('workspace.documentPanel.renameAriaLabel', { name: tabTitle })}
                      title={t('common.actions.rename')}
                      onClick={() => beginRename(a.id, tabTitle)}
                    >
                      <PencilIcon />
                    </button>
                  )}
                  {onCloseTab && (
                    <button
                      className="tab-close"
                      type="button"
                      aria-label={t('workspace.documentPanel.closeAriaLabel', { name: tabTitle })}
                      onClick={() => onCloseTab(a.id)}
                    >
                      &times;
                    </button>
                  )}
                </div>
              );
            })}
          </div>
          {/* Outside the strip, which scrolls and would clip the list. */}
          {switcher && (
            <ArtifactSwitcher
              artifacts={switchable}
              currentId={artifact.id}
              triggerLabel={t('workspace.documentPanel.chatList.ariaLabel')}
              onSelect={onOpenArtifact}
              onShowAll={switcher.showAll}
            />
          )}
          </>
        )}

        <span className="doc-toolbar-spacer" />

        {editState && (
          <span
            className="doc-edit-state"
            data-state={editState}
            role="status"
            title={
              editState === 'editing'
                ? t('workspace.documentPanel.editState.editingTitle')
                : t('workspace.documentPanel.editState.doneTitle')
            }
          >
            {editState === 'editing' ? <i className="doc-edit-dot" aria-hidden="true" /> : <CheckIcon />}
            {editState === 'editing'
              ? t('workspace.documentPanel.editState.editing')
              : t('workspace.documentPanel.editState.done')}
          </span>
        )}

        {networkArtifactId && (
          <ArtifactNetworkChip
            declared={networkDeclared}
            scripted={networkScripted}
            state={network.state}
            denied={network.denied}
            log={network.log}
            onRevoke={(origin) => void network.revoke(origin)}
          />
        )}

        <div className="doc-view-toggle" role="tablist" aria-label={t('workspace.documentPanel.viewModeAriaLabel')}>
          <button
            className={`doc-view-btn${docTab === 'preview' ? ' active' : ''}`}
            type="button"
            role="tab"
            aria-selected={docTab === 'preview'}
            onClick={() => onSelectTab('preview')}
          >
            {t('workspace.documentPanel.tab.preview')}
          </button>
          <button
            className={`doc-view-btn${docTab === 'source' ? ' active' : ''}`}
            type="button"
            role="tab"
            aria-selected={docTab === 'source'}
            onClick={() => onSelectTab('source')}
          >
            {t('workspace.documentPanel.tab.source')}
          </button>
        </div>

        <div className="doc-actions">
          <div className="doc-overflow" ref={menuRef}>
            <button
              ref={menuTriggerRef}
              className="icon-btn"
              type="button"
              aria-label={t('workspace.documentPanel.moreActionsAriaLabel')}
              aria-expanded={menuOpen}
              aria-haspopup="menu"
              onClick={() => setMenuOpen((open) => !open)}
            >
              <MoreIcon />
            </button>
            <Menu
              open={menuOpen}
              onClose={() => setMenuOpen(false)}
              triggerRef={menuTriggerRef}
              className="menu doc-more-menu"
              label={t('workspace.documentPanel.actionsMenuLabel')}
            >
              <button className="menu-item" type="button" role="menuitem" disabled={!raw} onClick={() => void handleCopy()}>
                <CopyIcon />
                {copied ? t('workspace.documentPanel.menu.copied') : t('workspace.documentPanel.menu.copyContents')}
              </button>
              <button
                className="menu-item"
                type="button"
                role="menuitem"
                disabled={exporting || saving}
                onClick={() => void handleExport()}
              >
                <DownloadIcon />
                {exporting ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.saveCopy')}
              </button>
              {artifact.kind === 'spreadsheet' && (
                <button
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  disabled={exportingXlsx || saving}
                  onClick={() => void handleExportXlsx()}
                >
                  <DownloadIcon />
                  {exportingXlsx ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.saveXlsx')}
                </button>
              )}
              {resolveKind(artifact.kind, artifact.mimeType) === 'whiteboard' && (
                <>
                  <button
                    className="menu-item"
                    type="button"
                    role="menuitem"
                    disabled={exportingBoard || saving}
                    onClick={() => void handleExportBoard('png')}
                  >
                    <DownloadIcon />
                    {exportingBoard ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.savePng')}
                  </button>
                  <button
                    className="menu-item"
                    type="button"
                    role="menuitem"
                    disabled={exportingBoard || saving}
                    onClick={() => void handleExportBoard('svg')}
                  >
                    <DownloadIcon />
                    {exportingBoard ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.saveSvg')}
                  </button>
                  <button
                    className="menu-item"
                    type="button"
                    role="menuitem"
                    disabled={exportingBoard || saving}
                    onClick={() => void handleExportBoard('mmd')}
                  >
                    <DownloadIcon />
                    {exportingBoard ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.saveMermaid')}
                  </button>
                  <button
                    className="menu-item"
                    type="button"
                    role="menuitem"
                    disabled={exportingBoard || saving}
                    onClick={() => void handleExportBoard('json')}
                  >
                    <DownloadIcon />
                    {exportingBoard ? t('workspace.documentPanel.menu.exporting') : t('workspace.documentPanel.menu.saveJson')}
                  </button>
                </>
              )}
              {onReview && REVIEWABLE_KINDS.includes(artifact.kind) && (
                <button
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  disabled={reviewing || !raw.trim()}
                  onClick={() => {
                    setMenuOpen(false);
                    onReview(artifact);
                  }}
                >
                  <ActivityCheckIcon />
                  {reviewing ? t('workspace.documentPanel.menu.reviewing') : t('workspace.documentPanel.menu.review')}
                </button>
              )}
              {onSaveAsApp && networkArtifactId && (
                <button
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    onSaveAsApp({ id: artifact.id, title: artifact.title ?? null }, raw || sourceText);
                  }}
                >
                  <AppsIcon />
                  {t('workspace.documentPanel.menu.saveAsApp')}
                </button>
              )}
              {networkArtifactId && network.fullAccess === true && (
                <button
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    setSiteDataConfirmOpen(true);
                  }}
                >
                  <TrashIcon />
                  {t('workspace.documentPanel.menu.clearSiteData')}
                </button>
              )}
              {onCloseTab && (
                <button
                  className="menu-item"
                  type="button"
                  role="menuitem"
                  onClick={() => {
                    setMenuOpen(false);
                    onCloseTab(artifact.id);
                  }}
                >
                  <ChevronRight />
                  {t('common.actions.close')}
                </button>
              )}
              <div className="menu-sep" role="separator" />
              {artifactPath ? (
                <div className="menu-label" title={artifactPath}>{artifactPath}</div>
              ) : null}
              <div className="doc-meta-row">
                {t('workspace.documentPanel.menu.metaLine', { size: metaSize, modified: metaModified })}
                {metaVersion ? <span className="tail">{metaVersion}</span> : null}
              </div>
            </Menu>
          </div>
          {onToggleExpand && (
            <button
              className="icon-btn doc-expand"
              type="button"
              aria-label={
                expanded ? t('workspace.documentPanel.restoreAriaLabel') : t('workspace.documentPanel.expandAriaLabel')
              }
              aria-pressed={expanded}
              title={
                expanded
                  ? t('workspace.documentPanel.restoreTitleWithShortcut', { shortcut: expandHint })
                  : t('workspace.documentPanel.expandTitleWithShortcut', { shortcut: expandHint })
              }
              onClick={onToggleExpand}
            >
              {expanded ? <RestoreIcon /> : <ExpandIcon />}
            </button>
          )}
          {onCollapsePanel && (
            <button
              className="icon-btn"
              type="button"
              aria-label={t('workspace.documentPanel.hidePanelAriaLabel')}
              aria-pressed={false}
              title={t('workspace.documentPanel.hidePanelTitleWithShortcut', { shortcut: collapseHint })}
              onClick={onCollapsePanel}
            >
              <ChevronRight />
            </button>
          )}
        </div>
      </div>

      <div className="doc-body scroll">
        <DocumentPanelErrorBoundary>
        {pendingArtifact?.mode === 'edit' && (
          <div className="doc-banner hold" role="status">
            {tr('workspace.documentPanel.banner.updating')}{' '}
            <PendingWriteProgress pending={pendingArtifact} className="doc-banner-progress" />
          </div>
        )}
        {savedApp && savedApp.sourceArtifactId === artifact?.id && onUpdateSavedApp && onOpenSavedApp && (
          <SavedAppBar
            app={savedApp}
            writing={pendingArtifact != null}
            onUpdate={onUpdateSavedApp}
            onOpenApp={onOpenSavedApp}
          />
        )}
        {pendingSectionCount > 0 && (
          // Placeholder comments render as nothing, so a document built in
          // parts that is not finished yet would look complete but short.
          <div className="doc-banner hold" role="status">
            {t('workspace.documentPanel.banner.sectionsNotWritten', { count: pendingSectionCount })}
          </div>
        )}
        {activeFileState === 'modified' && !dismissedModified && (
          <div className="doc-banner warn">
            {tr('workspace.documentPanel.banner.modifiedOnDisk')}
            <div className="row">
              <button className="btn ghost" type="button" disabled={saving} onClick={() => void handleUseDisk()}>
                {t('workspace.documentPanel.banner.useDisk')}
              </button>
              <button className="btn ghost" type="button" onClick={() => setDismissedModified(true)}>
                {t('workspace.documentPanel.banner.keepCurrent')}
              </button>
            </div>
          </div>
        )}
        {activeFileState === 'missing' && (
          <div className="doc-banner bad">
            {tr('workspace.documentPanel.banner.fileMissing')}
          </div>
        )}
        {networkArtifactId && (
          <ArtifactNetworkBanner
            pending={network.pending}
            onReview={() => setNetworkReviewOpen(true)}
            onNotNow={() => handleNetworkDecision('deny')}
          />
        )}
        {networkArtifactId && (
          <FullAccessBanner
            blocked={network.fullAccessRequest}
            onReview={() => setFullAccessReviewOpen(true)}
            onNotNow={handleNotNowFullAccess}
          />
        )}
        {networkArtifactId && (
          <PageLlmBanner
            pending={llm.pending}
            onReview={() => setLlmReviewOpen(true)}
            onNotNow={() => handleLlmDecision('deny')}
          />
        )}
        {brandEligible && (
          <div className="doc-banner hold" role="status" aria-label={t('workspace.documentPanel.brandBanner.ariaLabel')}>
            {brandPreviewing
              ? tr('workspace.documentPanel.brandBanner.previewing')
              : tr('workspace.documentPanel.brandBanner.detected')}
            {brandApplyError && (
              <p className="brand-error" role="alert">
                {brandApplyError}
              </p>
            )}
            <div className="row">
              {brandPreviewing ? (
                <button className="btn ghost" type="button" onClick={handleStopBrandPreview}>
                  {t('workspace.documentPanel.brandBanner.stopPreviewing')}
                </button>
              ) : (
                <button className="btn ghost" type="button" onClick={handleBrandPreview}>
                  {t('workspace.documentPanel.brandBanner.previewButton')}
                </button>
              )}
              <button
                className="btn primary"
                type="button"
                disabled={applyingBrand}
                onClick={() => setConfirmApplyBrand(true)}
              >
                {applyingBrand
                  ? t('workspace.documentPanel.brandBanner.applying')
                  : t('workspace.documentPanel.brandBanner.applyButton')}
              </button>
            </div>
          </div>
        )}

        <div className="doc-content">
          <div className="doc-pane" data-doc-pane="preview">
            {(() => {
              if (!effectiveArtifact) return null;
              if (isFilePayload && loadedText == null && !loadFailed) {
                return <div className="artifact-skeleton" />;
              }
              if (isFilePayload && loadFailed) {
                return (
                  <DocPlaceholder>
                    {t('workspace.documentPanel.preview.payloadTooLarge')}
                  </DocPlaceholder>
                );
              }
              const { Preview } = selectRenderer(effectiveArtifact);
              const props = buildPreviewProps(
                effectiveArtifact,
                // An imported app's code gets none of the user's own hosts
                // (see AppView); nor does a page whose rules couldn't be read.
                networkArtifactId && (!network.state || network.state.imported) ? [] : allowlist,
                styledPreview,
              );
              if (!Preview || !props) {
                return <DocPlaceholder>{t('workspace.documentPanel.preview.noContent')}</DocPlaceholder>;
              }
              // Wait for the page's access to be known, so it loads once with
              // the right policy rather than reloading a moment later.
              if (networkArtifactId && network.fullAccess === undefined) {
                return <div className="artifact-skeleton" />;
              }
              return (
                <Preview
                  // A new key starts the page over: the reader allowed a site
                  // the page had already given up waiting for, or cleared its
                  // site data.
                  key={`${network.reloadToken}:${siteDataRevision}`}
                  {...props}
                  title={effectiveArtifact.title}
                  onExternalLink={handleExternalLink}
                  onAskToFix={onAskToFix}
                  network={networkArtifactId ? network.handler : undefined}
                  bridge={networkArtifactId ? bridge : undefined}
                  inputValues={networkArtifactId ? pageInputValues : undefined}
                  fullWebAccess={networkArtifactId ? network.fullAccess === true : undefined}
                  onBlockedLoad={networkArtifactId ? network.reportBlocked : undefined}
                  principal={networkArtifactId ? artifactPrincipal(networkArtifactId) : undefined}
                  // A whiteboard is edited in place; while a turn changes it, it is look-only.
                  {...(resolveKind(effectiveArtifact.kind, effectiveArtifact.mimeType) === 'whiteboard'
                    ? { readOnly: editState === 'editing', onArtifactUpdated }
                    : {})}
                  // A motion page's scene names and lengths are edited from its
                  // player, saved like the source view saves; not mid-turn.
                  {...(networkArtifactId && editState !== 'editing'
                    ? {
                        onSaveHtml: (text: string) =>
                          onSaveContent(effectiveArtifact.id, { kind: 'text', text }, effectiveArtifact.mimeType),
                      }
                    : {})}
                />
              );
            })()}
          </div>

          <div className="doc-pane" data-doc-pane="source">
            {isFilePayload && loadedText == null && !loadFailed ? (
              <DocPlaceholder>{t('common.status.loading')}</DocPlaceholder>
            ) : isFilePayload && loadFailed ? (
              <DocPlaceholder>
                {t('workspace.documentPanel.source.payloadTooLarge')}
              </DocPlaceholder>
            ) : !sourceText && !dirty ? (
              <DocPlaceholder>{t('workspace.documentPanel.source.noSource')}</DocPlaceholder>
            ) : (
              <div className="source-edit">
                <div className="source-edit-bar">
                  <span className="source-edit-hint">
                    {dirty
                      ? t('workspace.documentPanel.source.unsavedChanges')
                      : savedSource
                        ? t('workspace.documentPanel.source.saved')
                        : ''}
                  </span>
                  <button
                    className="btn primary"
                    type="button"
                    disabled={!dirty || saving}
                    onClick={() => void handleSaveSource()}
                  >
                    {saving
                      ? t('workspace.documentPanel.source.saving')
                      : savedSource
                        ? t('workspace.documentPanel.source.saved')
                        : t('common.actions.save')}
                  </button>
                </div>
                <textarea
                  className="source-textarea scroll"
                  value={draft}
                  spellCheck={false}
                  onChange={(e) => setDraft(e.target.value)}
                  aria-label={t('workspace.documentPanel.source.editAriaLabel', { kind: kindLabel })}
                />
              </div>
            )}
          </div>

        </div>
        </DocumentPanelErrorBoundary>
      </div>

      <div className="panel-foot" aria-label={t('workspace.documentPanel.metadataAriaLabel')}>
        {artifactPath ? (
          <span className="foot-path" title={artifactPath}>{artifactPath}</span>
        ) : null}
        <span className="spacer" aria-hidden="true" />
        <span className="foot-meta mono">{footMeta}</span>
      </div>

      <OpenExternalLinkDialog
        url={pendingExternalUrl}
        onConfirm={handleConfirmExternalLink}
        onCancel={handleCancelExternalLink}
      />

      <ArtifactNetworkDialog
        open={networkReviewOpen}
        title={artifact.title ?? null}
        sites={network.pending}
        declared={networkDeclared}
        offerAnySite={!network.state?.imported}
        onDecide={handleNetworkDecision}
      />

      <FullAccessDialog
        open={fullAccessReviewOpen && network.fullAccessRequest.length > 0}
        title={artifact.title ?? null}
        blocked={network.fullAccessRequest}
        onAllow={handleAllowFullAccess}
        onNotNow={handleNotNowFullAccess}
      />

      <PageLlmDialog
        open={llmReviewOpen}
        title={artifact.title ?? null}
        state={llm.state}
        onDecide={handleLlmDecision}
      />

      <ConfirmDialog
        cancelLabel={t('common.actions.cancel')}
        open={confirmApplyBrand}
        title={t('workspace.documentPanel.confirmApply.title')}
        description={t('workspace.documentPanel.confirmApply.description')}
        confirmLabel={t('workspace.documentPanel.confirmApply.confirmLabel')}
        onCancel={() => setConfirmApplyBrand(false)}
        onConfirm={() => void handleApplyBrandConfirmed()}
      />
      <ConfirmDialog
        cancelLabel={t('common.actions.cancel')}
        open={siteDataConfirmOpen}
        title={t('workspace.documentPanel.clearSiteData.title')}
        description={t('workspace.documentPanel.clearSiteData.description')}
        confirmLabel={t('workspace.documentPanel.clearSiteData.confirm')}
        onCancel={() => setSiteDataConfirmOpen(false)}
        onConfirm={() => void handleClearSiteData()}
      />
    </section>
  );
}
