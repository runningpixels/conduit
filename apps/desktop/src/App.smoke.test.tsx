/**
 * App-level smoke test — does the shell actually render?
 *
 * The suite had no test that mounted `App`. Every component below it was
 * covered, so a fault *in the shell itself* — a bad import, a throw during
 * render, a hook used above every error boundary — produced a blank window with
 * 595 green tests and a clean `tsc -b`. That is precisely the failure this
 * repo already builds mockups to catch, except a blank page has no visual
 * difference to diff: there is nothing on it.
 *
 * So this asserts the least interesting thing possible, which is the point: the
 * three columns mount and the composer exists. It is a canary, not a feature
 * test — if it fails, nothing else in the suite is worth reading yet.
 */

import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import type { AppSettings } from '@conduit/config-schema';
import { I18nProvider } from './i18n';
import deMessages from './i18n/messages/de.json';

const settings: AppSettings = {
  activeProvider: 'anthropic',
  activeModel: 'claude-sonnet-4',
  localOnly: true,
  diagnosticsEnabled: true,
  theme: 'dark',
  language: 'system',
  providerEndpoints: {},
  modelPriceOverrides: [],
  artifactRemoteAllowlist: [],
  artifactStyledPreview: true,
  artifactNetworkEnabled: true,
  closeToTray: false,
  closeToTrayOffered: false,
  updateChannel: 'stable',
  updateCheckEnabled: true,
  updatePolicy: 'manual' as const,
  onboardingCompleted: true,
  examplesSeeded: false,
  webSearchEnabled: false,
  webSearch: {
    mode: 'auto' as const,
    localBackend: 'duckduckgo',
    searchContextSize: 'medium',
    allowedDomains: [],
    blockedDomains: [],
    externalWebAccess: true,
    returnTokenBudget: 'default',
    includeSources: false,
  },
  webSearchConsentAcknowledged: false,
  imageGenerationConsentAcknowledged: false,
  embeddingConsentProviders: [],
  pdfImportNoticeAcknowledged: false,
  agent: { maxSteps: 25, wallClockBudgetSecs: 300 },
  keychainMode: 'os',
  brandingEnabled: false,
  workspaceToolsEnabled: false,
  workspaceRoot: null,
  workspaceToolsConsentAcknowledged: false,
  generationControls: null,
  userInstructions: null,
  contextCompactEnabled: true,
  contextCompactThresholdPercent: 90,
  memoryEnabled: true,
  accent: {},
};

/**
 * Every IPC call resolves to something harmless. Named entries are the ones
 * whose *shape* the boot path reads; the Proxy default covers the rest, so this
 * file does not have to be revisited every time a command is added.
 */
const SHAPES: Record<string, unknown> = {
  getSettings: settings,
  updateSettings: settings,
  getOnboardingState: {
    onboardingCompleted: true,
    examplesSeeded: false,
    hasProviderCredential: true,
    migrationRecovery: null,
  },
  getAppPaths: { artifacts: 'C:/ws/artifacts', data: 'C:/ws', logs: 'C:/ws/logs' },
  listConversations: [],
  listConversationFolders: [],
  listProviderDescriptors: [],
  listProviderModels: [],
  listConnectorGrants: [],
  listConnectorCapabilities: [],
  getConnectorRuntimeStates: [],
  getConversationMessages: [],
  getConversationCompaction: null,
  compactConversation: null,
  searchMessages: [],
  createConversation: { id: 'c1', title: 'New chat', updatedAt: new Date().toISOString() },
  listSkills: [],
  listConversationSkills: [],
  getSkillPromptBlock: '',
  getMemoryPromptBlock: '',
  listMemoryItems: [],
  loadProviderCredentialReference: { providerId: 'anthropic', credentialRef: '', storedInKeychain: false },
  checkArtifactFileState: {},
  // Ideas: collections decide whether "Ask your documents" is ready.
  listKnowledgeCollections: [],
  // Home reads these when it opens; an empty answer is the empty state.
  listDecks: [],
  listDrafts: [],
  listWorkflows: [],
  listAgents: [],
  listLibraryAgents: [],
  listWorkflowReviews: [],
  listWorkflowQuestions: [],
  listWorkflowActions: [],
  listPrompts: [],
  listApps: [],
  listStarterApps: [],
  galleryAvailable: false,
};

/**
 * Every export of the IPC client, stubbed. Enumerated rather than proxied
 * because vitest needs a real module object to wrap — a Proxy target fails with
 * "Cannot create proxy with a non-object as target or handler".
 */
const IPC_EXPORTS = [
  'getAppPaths', 'getSettings', 'updateSettings', 'saveProviderCredential',
  'setTrayLabels', 'getStartAtLogin', 'setStartAtLogin', 'getRunningWorkflowCount', 'stopWorkflowRun',
  'getWorkflowPermissions', 'approveWorkflowPermissions', 'listWorkflowReviews', 'answerWorkflowReview',
  'listWorkflowQuestions', 'answerWorkflowQuestion', 'listWorkflowActions', 'answerWorkflowAction', 'rerunWorkflowFrom',
  'loadProviderCredentialReference', 'validateProviderCredentials',
  'listProviderDescriptors', 'listProviderModels', 'startChatStream',
  'cancelChatStream', 'steerChatStream', 'submitAskUser', 'getConversationMessages', 'getConversationCompaction', 'compactConversation', 'getRequestEventLog',
  'startResearch', 'approveResearchBrief', 'stopResearch', 'cancelResearch', 'getResearchRun',
  'createConversation', 'listConversations', 'getConversation',
  'deleteConversation', 'discardEmptyConversation', 'setConversationTitle', 'setConversationPinned',
  'setConversationArchived', 'setConversationFolder', 'listConversationFolders',
  'createConversationFolder', 'renameConversationFolder', 'deleteConversationFolder',
  'deleteAllConversations',
  'exportDiagnostics', 'getDiagnosticsDisclosureAcknowledged',
  'acknowledgeDiagnosticsDisclosure', 'revealPath', 'revealArtifactsDir',
  'revealArtifact', 'openExternalUrl', 'checkForUpdate', 'downloadAndInstallUpdate',
  'getOnboardingState', 'startMockStream', 'cancelMockStream',
  'listConnectorDefinitions', 'listConnectorVersions', 'listConnectorGrants',
  'listConnectorCapabilities', 'getConnectorRuntimeStates', 'startConnector',
  'stopConnector', 'discoverConnector', 'invokeConnectorTool',
  'approveConnectorToolCall', 'denyConnectorToolCall', 'listToolApprovalMemory', 'revokeToolApprovalMemory', 'revokeConnectorGrant',
  'addLocalConnector', 'addRemoteConnector', 'searchMcpRegistry', 'signinRemoteConnector', 'createArtifact', 'listArtifacts', 'getMessageIdByRequest',
  'searchMessages', 'getUsageSummary', 'removeLastTurn', 'forkConversation',
  'prepareMessageEdit',
  'createPrompt', 'listPrompts', 'getPrompt', 'updatePrompt', 'deletePrompt',
  'listPromptFolders', 'getArtifact', 'setArtifactContent', 'setArtifactTitle',
  'getArtifactContentBytes', 'readArtifactFileBytes', 'checkArtifactFileState',
  'exportArtifact', 'saveAttachment', 'listAttachments', 'deleteAttachment',
  'getAttachmentBytes', 'resetLocalDatabase',
  'listSkills', 'getSkillPromptBlock', 'listConversationSkills', 'setConversationSkills',
  'importSkillFolder', 'importSkillZip', 'exportSkillFolder', 'exportSkillZip',
  'deleteManagedSkill', 'revealSkillsDir',
  'importSkillGit', 'draftSkillFromChat', 'cancelSkillDraft', 'saveSkillDraft',
  'listMemoryItems', 'createMemoryItem', 'updateMemoryItem', 'deleteMemoryItem',
  'acceptMemoryItem', 'getMemoryPromptBlock',
  'previewConversationExport', 'exportConversationDialog', 'exportDeckHtml', 'exportDeckPdf',
  // White-label Phase 3 (Settings → Branding): App.tsx's boot effect already
  // calls getBrandConfig/getBrandLogo unconditionally, same as every other
  // Promise.all entry there — missing from this enumeration, either of them
  // is `undefined`, and calling it throws before `setPaths`/`setSettings`
  // ever run, which hangs the whole boot effect in its catch-less gap and
  // times out this smoke test with no other symptom.
  'getBrandConfig', 'getBrandLogo', 'saveBrandLogo', 'clearBrandLogo',
  'getBrandWarnings', 'clearBrandConfig', 'importBrandFile', 'applyBrandEdits',
  'exportBrandConfig',
  // Ideas (App.tsx reads the collection count for "Ask your documents").
  'listKnowledgeCollections',
  // Home: its lists and the apps App.tsx keeps for it.
  'listWorkflows', 'listAgents', 'listLibraryAgents', 'listApps', 'listStarterApps', 'openApp', 'galleryAvailable',
  'appInstallStatus', 'appInstallPlace', 'listAppInstalls', 'installApp', 'uninstallApp', 'openAppWindow', 'showAppInMain',
  // Slides: App.tsx asks whether the open chat is bound to a deck.
  'getDeckForConversation', 'listDecks', 'openDeck', 'undoStartDeck', 'listDeckSnapshots', 'listSlideThemes',
  'editSlideWords', 'setSlotPinned', 'replaceInDeck', 'insertBullet', 'removeBullet',
  // Writing: App.tsx asks whether the open chat is bound to a draft; Home lists drafts.
  'listDrafts', 'createDraft', 'getDraft', 'renameDraft', 'deleteDraft', 'saveDraftMarkdown',
  'setDraftOutline', 'setDraftStage', 'setBlockPinned', 'listDraftSnapshots', 'snapshotDraft',
  'restoreDraftSnapshot', 'exportDraft', 'draftForConversation',
  'setDraftSources', 'listResearchReports', 'getDraftResearchMaterial',
  // Writing's Sources tab reads and sets the draft chat's collections.
  'listConversationCollections', 'setConversationCollections',
] as const;

afterEach(() => {
  // Shared across tests by reference: the IPC mock reads it at call time.
  settings.language = 'system';
  delete settings.lastSeenVersion;
});

// Outside the app (every other test here) there is no version to read.
vi.mock('@tauri-apps/api/app', () => ({ getVersion: vi.fn(async () => Promise.reject(new Error('no app'))) }));

vi.mock('./ipc/client', () => {
  const mod: Record<string, unknown> = {};
  for (const name of IPC_EXPORTS) {
    mod[name] = vi.fn(async () => SHAPES[name] ?? null);
  }
  return mod;
});

// Each test boots the whole app; under a loaded full-suite run that can take
// longer than the 5s default, which failed these as timeouts, not as bugs.
describe('App shell', { timeout: 20_000 }, () => {
  it('mounts the three columns and the composer', async () => {
    const { default: App } = await import('./App');
    render(<App />);

    // The composer is the deepest thing on the boot path, so its presence means
    // the whole chain — App → body → center → ChatView → Composer — survived.
    await waitFor(() =>
      expect(screen.getByPlaceholderText('Message… or type / for tools')).toBeInTheDocument(),
    );

    expect(document.querySelector('.app'), 'the app frame').not.toBeNull();
    expect(document.querySelector('.titlebar'), 'the caption row').not.toBeNull();
    expect(document.querySelector('.sidebar'), 'the sidebar column').not.toBeNull();
    expect(document.querySelector('.main-head'), 'the title strip').not.toBeNull();
  });

  it('opens on Home, with the chat kept mounted underneath', async () => {
    const { default: App } = await import('./App');
    render(<App />);
    await waitFor(() =>
      expect(document.querySelector('.dest-page[data-destination="home"] .home-title')).not.toBeNull(),
    );
    expect(screen.getByRole('button', { name: 'Home' })).toHaveAttribute('aria-current', 'page');
    expect(screen.getByLabelText('Describe what you want to do')).toBeInTheDocument();
    // "Continue" is instant because boot still selected a conversation.
    expect(screen.getByPlaceholderText('Message… or type / for tools')).toBeInTheDocument();
    expect(document.querySelector('.dest-page[data-destination="home"]')).not.toBeNull();
  });

  it('walks the grouped rail: Apps (and Manage from it), the placeholders, and Context with its tabs', async () => {
    const { default: App } = await import('./App');
    render(<App />);
    await waitFor(() => expect(document.querySelector('.dest-page[data-destination="home"]')).not.toBeNull());

    // Apps is the home screen; Manage, the Apps page as it was, opens from it
    // and keeps Apps lit on the rail.
    fireEvent.click(screen.getByRole('button', { name: 'Apps' }));
    expect(await screen.findByText('No apps yet')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Manage apps' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Manage' }));
    expect(await screen.findByText('No personal apps yet')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Apps' })).toHaveAttribute('aria-current', 'page');

    // Agents holds Needs you, Agents and Workflows as tabs. With nothing
    // waiting it opens on Agents; Needs you shows that nothing waits.
    fireEvent.click(screen.getByRole('button', { name: 'Agents' }));
    expect(await screen.findByText(/You haven’t made an agent yet/)).toBeInTheDocument();
    const agentTabs = await screen.findByRole('navigation', { name: 'Agents pages' });
    expect(within(agentTabs).getByRole('button', { name: 'Agents' })).toHaveAttribute('aria-current', 'page');
    fireEvent.click(within(agentTabs).getByRole('button', { name: 'Needs you' }));
    expect(await screen.findByText('Nothing is waiting for you')).toBeInTheDocument();
    expect(document.querySelector('.rail-btn[data-destination="work"]')).toHaveAttribute('aria-current', 'page');

    // Context opens on Documents, with its tabs; the rail marks Context.
    fireEvent.click(screen.getByRole('button', { name: 'Context' }));
    const tabs = await screen.findByRole('navigation', { name: 'Context sections' });
    expect(within(tabs).getByRole('button', { name: 'Documents' })).toHaveAttribute('aria-current', 'page');
    expect(document.querySelector('.dest-page[data-destination="documents"][data-context]')).not.toBeNull();
    expect(screen.getByRole('button', { name: 'Context' })).toHaveAttribute('aria-current', 'page');

    // A tab is a destination of its own, and Context reopens on the last one.
    fireEvent.click(within(tabs).getByRole('button', { name: 'Memory' }));
    await waitFor(() => expect(document.querySelector('.dest-page[data-destination="memory"]')).not.toBeNull());
    fireEvent.click(screen.getByRole('button', { name: 'Home' }));
    fireEvent.keyDown(window, { key: '9', ctrlKey: true });
    await waitFor(() => expect(document.querySelector('.dest-page[data-destination="memory"]')).not.toBeNull());
    expect(screen.queryByText(/something went wrong/i)).toBeNull();
  });

  // Bug #1: opening an app stamps when it was opened, but the Apps page kept
  // the list it had before and still said "Not opened yet" after you went back.
  it('says an app was opened once you go back from it', async () => {
    const client = await import('./ipc/client');
    let opened = false;
    const pomodoro = { id: 'a1', name: 'Pomodoro', description: null, icon: null, category: 'tools', hosts: [] };
    vi.mocked(client.listApps).mockImplementation(async () => [
      { ...pomodoro, ...(opened ? { lastOpenedAt: new Date().toISOString() } : {}) } as never,
    ]);
    vi.mocked(client.openApp).mockImplementation(async () => {
      opened = true;
      return null as never;
    });
    try {
      const { default: App } = await import('./App');
      render(<App />);
      await waitFor(() => expect(document.querySelector('.dest-page[data-destination="home"]')).not.toBeNull());
      fireEvent.click(screen.getByRole('button', { name: 'Apps' }));
      const card = await screen.findByRole('button', { name: 'Pomodoro' });
      expect(card.querySelector('.apps-home-meta')?.textContent).toMatch(/Not opened yet/);

      fireEvent.click(card);
      await waitFor(() => expect(client.openApp).toHaveBeenCalledWith('a1'));
      await waitFor(() => expect(document.querySelector('.app-view-back')).not.toBeNull());
      fireEvent.click(document.querySelector('.app-view-back')!);

      await waitFor(() =>
        expect(screen.getByRole('button', { name: 'Pomodoro' }).querySelector('.apps-home-meta')?.textContent).toMatch(
          /Opened/,
        ),
      );
    } finally {
      vi.mocked(client.listApps).mockImplementation(async () => [] as never);
      vi.mocked(client.openApp).mockImplementation(async () => null as never);
    }
  });

  // New chat used to leave an "Untitled chat" row behind every time it was
  // clicked and nothing was said: it now reopens the empty chat on screen, and
  // a chat left with nothing in it is handed to the backend to drop.
  it('reuses the empty chat for New chat and drops it when left', async () => {
    const client = await import('./ipc/client');
    const now = new Date().toISOString();
    vi.mocked(client.listConversations).mockImplementation(async () => [
      { id: 'c-empty', updatedAt: now, messageCount: 0 },
      { id: 'c-real', updatedAt: now, messageCount: 2, displayTitle: 'Trip plans' },
    ]);
    vi.mocked(client.createConversation).mockClear();
    vi.mocked(client.discardEmptyConversation).mockClear();
    vi.mocked(client.discardEmptyConversation).mockImplementation(async () => true);
    try {
      const { default: App } = await import('./App');
      render(<App />);
      await waitFor(() => expect(document.querySelector('.dest-page[data-destination="home"]')).not.toBeNull());
      fireEvent.click(screen.getByRole('button', { name: 'Chats' }));
      const row = await screen.findByText('Trip plans');

      fireEvent.click(document.querySelector('.sb-item.newchat')!);
      await new Promise((resolve) => setTimeout(resolve, 50));
      expect(client.createConversation).not.toHaveBeenCalled();
      expect(client.discardEmptyConversation).not.toHaveBeenCalled();

      fireEvent.click(row);
      await waitFor(() => expect(client.discardEmptyConversation).toHaveBeenCalledWith('c-empty'));
      expect(client.discardEmptyConversation).toHaveBeenCalledTimes(1);
    } finally {
      vi.mocked(client.listConversations).mockImplementation(async () => [] as never);
      vi.mocked(client.discardEmptyConversation).mockImplementation(async () => null as never);
    }
  });

  it('renders no React error boundary fallback on a clean boot', async () => {
    const { default: App } = await import('./App');
    render(<App />);
    await waitFor(() =>
      expect(screen.getByPlaceholderText('Message… or type / for tools')).toBeInTheDocument(),
    );
    expect(screen.queryByText(/something went wrong/i)).toBeNull();
  });

  /* The boot loop, which shipped as a blank-looking bug: every piece of content
   * in the window re-mounting several times a second, for as long as the app
   * was open.
   *
   * App lives inside `I18nProvider`, which carries `key={locale}` so that a
   * language change re-mounts the subtree rather than leaving formatted text
   * frozen in somebody's `useState`. App also mirrors `AppSettings.language`
   * back into the provider. Both are correct; together they were not, because
   * App's `settings` starts as `defaultSettings`, whose language is `'system'`
   * — a placeholder, not a value the user chose. So every mount announced
   * `'system'`, which resolves somewhere other than an explicit choice, which
   * changed the key, which re-mounted App, which reset `settings` to the
   * placeholder and announced `'system'` again. Round and round at the speed of
   * the boot IPC.
   *
   * It needed a stored language that is not `'system'`, so it stayed invisible
   * for as long as the picker had nothing worth choosing, and appeared the day
   * the catalogs landed.
   *
   * Counted through `getSettings` rather than by watching the DOM: the boot
   * effect calls it exactly once per mount, so the call count *is* the mount
   * count, and it cannot be satisfied by a test that merely restates the fix.
   */
  it('boots once when a language is stored, instead of re-mounting forever', async () => {
    settings.language = 'de';
    const { getSettings } = await import('./ipc/client');
    vi.mocked(getSettings).mockClear();

    const { default: App } = await import('./App');
    render(
      <I18nProvider initialPreference="de" initialMessages={deMessages as Record<string, string>}>
        <App />
      </I18nProvider>,
    );

    await waitFor(() =>
      expect(screen.getByPlaceholderText('Nachricht… oder / für Werkzeuge eingeben')).toBeInTheDocument(),
    );
    // Long enough for many round trips if the key were flapping.
    await new Promise((resolve) => setTimeout(resolve, 300));

    /* One boot is the settled case. Two is the legitimate ceiling: a stale
     * localStorage mirror resolves to a different locale than Rust reports,
     * which re-mounts once, on purpose, and then agrees with itself. */
    expect(
      vi.mocked(getSettings).mock.calls.length,
      'App re-mounted — the locale key is flapping',
    ).toBeLessThanOrEqual(2);
  });

  it('says once that the app was updated, with a link to what is new', async () => {
    settings.lastSeenVersion = '1.0.0-rc.34';
    const { getVersion } = await import('@tauri-apps/api/app');
    vi.mocked(getVersion).mockResolvedValueOnce('1.0.0-rc.35');
    const client = await import('./ipc/client');
    vi.mocked(client.updateSettings).mockClear();

    const { default: App } = await import('./App');
    render(<App />);

    const toast = await screen.findByText('Conduit was updated to 1.0.0-rc.35.');
    expect(client.updateSettings).toHaveBeenCalledWith({ lastSeenVersion: '1.0.0-rc.35' });
    const item = toast.closest('[role="status"], [role="alert"], .toast') ?? document.body;
    fireEvent.click(within(item as HTMLElement).getByRole('button', { name: 'What’s new' }));
    expect(client.openExternalUrl).toHaveBeenCalledWith('https://conduitllm.com/changelog#v1-rc-35');
  });
});
