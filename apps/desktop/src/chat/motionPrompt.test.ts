import { describe, expect, it } from 'vitest';
import type { AppSettings, Artifact } from '../ipc/contracts';
import { parseMotionMeta } from '../artifacts/motion/motionMeta';
import { looksLikeArtifactCreationRequest } from './artifactPrompt';
import { resolveTurnDocumentScope } from './artifactFollowUpContext';
import { selectBuiltinTurnTools } from './agentTools';
import { buildProviderRequest } from './ChatView';
import {
  isMotionDocument,
  isMotionTurn,
  looksLikeMotionRequest,
  MOTION_SAVE_UNAVAILABLE,
  MOTION_SAVE_WINDOWS,
  motionSystemAppendix,
} from './motionPrompt';

const settings = {
  activeProvider: 'openai',
  activeModel: 'gpt-test',
  localOnly: true,
  diagnosticsEnabled: true,
  theme: 'system',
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
  updatePolicy: 'manual',
  onboardingCompleted: true,
  examplesSeeded: false,
  webSearchEnabled: false,
  webSearch: {
    mode: 'auto',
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
} as unknown as AppSettings;

const MOTION_PAGE = '<!doctype html><html><head><meta name="conduit-motion" content="size=9:16"></head><body></body></html>';

describe('motionSystemAppendix', () => {
  const text = motionSystemAppendix();

  it('teaches the header, scenes and helpers the runtime has', () => {
    expect(text).toContain('<meta name="conduit-motion" content="size=16:9; fps=30">');
    expect(text).toContain('data-scene');
    expect(text).toContain('data-transition');
    for (const helper of ['countUp', 'draw', 'typewriter', 'motion.on', 'interpolate', 'motion.progress', 'motion.random', 'stagger']) {
      expect(text).toContain(helper);
    }
    for (const easing of ['linear', 'inOut', 'back', 'spring']) expect(text).toContain(`\`${easing}\``);
  });

  it('its example is a valid motion page', () => {
    const example = /```html\n([\s\S]*?)```/.exec(text)?.[1] ?? '';
    const meta = parseMotionMeta(example);
    expect(meta).toMatchObject({ width: 1920, height: 1080, fps: 30, poster: 5 });
    expect(example).toContain("motion.countUp('#orders', 0, 12840, 'stat')");
  });

  it('offers saving as a video only where the app can do it', () => {
    expect(text).toMatch(/You do not make video files yourself/);
    expect(motionSystemAppendix(true)).toContain(MOTION_SAVE_WINDOWS);
    expect(motionSystemAppendix(true)).not.toContain(MOTION_SAVE_UNAVAILABLE);
    expect(motionSystemAppendix(false)).toContain(MOTION_SAVE_UNAVAILABLE);
    expect(motionSystemAppendix(false)).not.toContain('Save as video');
  });

  it('stays a modest addition to the system prompt', () => {
    expect(text.length).toBeLessThan(7000);
  });
});

describe('looksLikeMotionRequest', () => {
  it.each([
    'Make an animated explainer about how vaccines work',
    'create a 30 second animation of our sales growth',
    'animate how a bill becomes law',
    'I need motion graphics for our product launch',
    'make me a short video about photosynthesis',
    'turn these numbers into a 20-second clip',
    'Erstelle ein Erklärvideo über Photosynthese',
    'Animiere den Wasserkreislauf in 30 Sekunden',
    'Crée une vidéo animée sur le cycle de l’eau',
    'Fais une animation qui montre nos ventes', // the English word, shared
    'Haz una animación sobre el ciclo del agua',
    'Faça uma animação sobre o ciclo da água',
    '光合成を説明するアニメーションを作って',
    '30秒の動画を作ってください',
    '광합성을 설명하는 애니메이션을 만들어 줘',
    '做一个解释光合作用的动画',
  ])('spots %s', (prompt) => {
    expect(looksLikeMotionRequest(prompt)).toBe(true);
  });

  it.each([
    'how do CSS animations work?',
    'what is motion graphics?',
    'write a script for my YouTube video',
    'can you summarize this video for me',
    'make a CSS loading spinner',
    'make a weather dashboard for Paris',
    'Erstelle eine Tabelle mit Summen',
    'Résume ce document',
    'hello',
  ])('leaves %s alone', (prompt) => {
    expect(looksLikeMotionRequest(prompt)).toBe(false);
  });
});

describe('looksLikeArtifactCreationRequest (videos)', () => {
  it('a video made from scratch is a document to create', () => {
    expect(looksLikeArtifactCreationRequest('make a 30-second explainer video about tides')).toBe(true);
    expect(looksLikeArtifactCreationRequest('turn this into a short animated clip')).toBe(true);
    expect(looksLikeArtifactCreationRequest('create an animated GIF of a bouncing ball')).toBe(true);
    expect(looksLikeArtifactCreationRequest('make motion graphics for our launch')).toBe(true);
  });

  it('a request about a video is not', () => {
    expect(looksLikeArtifactCreationRequest('write a script for my video')).toBe(false);
    expect(looksLikeArtifactCreationRequest('make a summary of this video')).toBe(false);
    expect(looksLikeArtifactCreationRequest('make the video slower')).toBe(false);
  });
});

describe('isMotionDocument / isMotionTurn', () => {
  it('reads the header', () => {
    expect(isMotionDocument(MOTION_PAGE)).toBe(true);
    expect(isMotionDocument("<meta content='size=1:1' name='conduit-motion'>")).toBe(true);
    expect(isMotionDocument('<meta name="conduit-network" content="api.example.com">')).toBe(false);
    expect(isMotionDocument(null)).toBe(false);
  });

  it('an edit of a motion page, or an app-authored prompt, is a motion turn in any wording', () => {
    expect(isMotionTurn('make the second scene longer', MOTION_PAGE)).toBe(true);
    expect(isMotionTurn('make the second scene longer', '<p>hi</p>')).toBe(false);
    expect(isMotionTurn('Ideas: the water cycle', null, true)).toBe(true);
  });
});

describe('routing a motion request', () => {
  const page: Artifact = {
    id: '11111111-2222-4333-8444-555555555555',
    conversationId: 'c1',
    kind: 'html',
    title: 'Water cycle',
    contentText: MOTION_PAGE,
    sourceMessageId: 'a1',
    createdAt: '2026-12-07T10:00:00Z',
  };
  const tools = (prompt: string, intent?: Parameters<typeof selectBuiltinTurnTools>[3]) =>
    selectBuiltinTurnTools(prompt, { ...settings }, null, intent).tools.map((tool) => tool.name);

  it('in another language, with nothing open, gets the tools to write the page', () => {
    for (const prompt of ['Animiere den Wasserkreislauf', '水の循環のアニメーションを作って', 'animate how a bill becomes law']) {
      const scope = resolveTurnDocumentScope(prompt, [], [], null);
      expect(scope.toolIntent).toBe('create');
      expect(tools(prompt, scope.toolIntent)).toContain('write_html_document');
    }
  });

  it('with a page open, "animate the title" edits it', () => {
    const history = [
      { role: 'user' as const, content: 'make an animation of the water cycle' },
      { role: 'assistant' as const, content: 'Here it is.' },
    ];
    const scope = resolveTurnDocumentScope('Animiere den Titel', history, [page], page);
    expect(scope.toolIntent).toBe('edit');
  });

  it('puts the contract in the system prompt only on a motion turn', () => {
    const appendix = motionSystemAppendix();
    const plain = buildProviderRequest(settings, 'make a weather dashboard', [], 'c1', []);
    expect(plain.systemPrompt).not.toContain(appendix);

    const asked = buildProviderRequest(settings, 'make an animated explainer about tides', [], 'c1', []);
    expect(asked.systemPrompt).toContain(appendix);

    const editing = buildProviderRequest(settings, 'slow it down a bit', [], 'c1', [], {
      artifactId: page.id,
      kind: 'html',
      title: page.title,
      content: MOTION_PAGE,
    });
    expect(editing.systemPrompt).toContain(appendix);

    const app = buildProviderRequest(settings, 'The water cycle', [], 'c1', [], undefined, null, { motion: true });
    expect(app.systemPrompt).toContain(appendix);
  });
});
