import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import {
  builtinToolDefinitions,
  documentToolArtifactKind,
  hasWhiteboardInScope,
  isDocumentContentTool,
  isDocumentCreateTool,
  looksLikeWhiteboardRequest,
  selectBuiltinTurnTools,
  summarizeDocumentToolCall,
  toolActivityHistoryNote,
  whiteboardScopePrompt,
} from './agentTools';
import { CONDUIT_ARTIFACT_SYSTEM_APPENDIX } from './artifactPrompt';
import { activeDocumentWrite, documentWriteLabel } from './documentWriteScan';
import type { AssistantStreamState, ToolCallState } from './streamState';
import { compactBoard } from '../artifacts/whiteboard/compactBoard';
import { parseBoard } from '../artifacts/whiteboard/parseBoard';
import type { Board } from '../artifacts/whiteboard/types';

const here = dirname(fileURLToPath(import.meta.url));
const fixture = JSON.parse(readFileSync(join(here, '__fixtures__', 'whiteboardToolSchemas.json'), 'utf8')) as Record<
  string,
  { description: string; input_schema: Record<string, unknown> }
>;

const BOARD_TOOLS = ['create_whiteboard', 'read_whiteboard', 'edit_whiteboard'];

const settings = { memoryEnabled: false } as Parameters<typeof selectBuiltinTurnTools>[1];
const offered = (prompt: string) => selectBuiltinTurnTools(prompt, settings).tools.map((tool) => tool.name);
const boardNames = (
  prompt: string,
  inScope?: boolean,
  intent?: 'create' | 'edit' | 'info' | 'general',
  override?: boolean,
) =>
  selectBuiltinTurnTools(prompt, settings, null, intent, undefined, undefined, undefined, undefined, false, inScope, override)
    .tools.map((tool) => tool.name)
    .filter((name) => BOARD_TOOLS.includes(name));

describe('whiteboard tool definitions', () => {
  const defs = builtinToolDefinitions().filter((tool) => tool.displayGroup === 'Whiteboards');

  it('are exactly the fixture tools, word for word', () => {
    expect(defs.map((t) => t.name)).toEqual(BOARD_TOOLS);
    expect(Object.keys(fixture).sort()).toEqual([...BOARD_TOOLS].sort());
    for (const def of defs) {
      expect(def.description, def.name).toBe(fixture[def.name].description);
      expect(def.inputSchema, def.name).toEqual(fixture[def.name].input_schema);
      expect(def.permissionLevel, def.name).toBe(def.name === 'read_whiteboard' ? 'readOnly' : 'sideEffectful');
    }
  });

  it('call an item’s group frame, never parent (the W0 spike)', () => {
    const text = JSON.stringify(fixture);
    expect(text).toContain('"frame"');
    expect(text).not.toContain('"parent"');
  });

  it('count as document tools that produce a whiteboard', () => {
    expect(isDocumentContentTool('create_whiteboard')).toBe(true);
    expect(isDocumentContentTool('edit_whiteboard')).toBe(true);
    expect(isDocumentContentTool('read_whiteboard')).toBe(false);
    expect(isDocumentCreateTool('create_whiteboard')).toBe(true);
    expect(isDocumentCreateTool('edit_whiteboard')).toBe(false);
    for (const name of BOARD_TOOLS) expect(documentToolArtifactKind(name), name).toBe('whiteboard');
  });
});

describe('looksLikeWhiteboardRequest', () => {
  it.each([
    'Make a whiteboard of our onboarding steps',
    'sketch it on a white board',
    'Make a flowchart of our refund process',
    'draw a flow chart for the login',
    'a mind map for planning a product launch',
    'put these ideas on sticky notes',
    'Set up a retro board for our sprint',
    'a brainstorm board for names',
    'Draw an architecture diagram for a small SaaS',
    'Erstelle ein Whiteboard mit dem Ablauf unseres Bewerbungsprozesses',
    'Erstelle ein Flussdiagramm für die Rückerstattung',
    'fais une carte mentale du lancement',
    'un diagrama de flujo del proceso de compras',
    'crie um fluxograma do atendimento',
    '返品プロセスのフローチャートを作って',
    '제품 출시 마인드맵을 만들어 줘',
    '画一个退款流程的流程图',
  ])('matches %s', (prompt) => {
    expect(looksLikeWhiteboardRequest(prompt)).toBe(true);
  });

  it.each([
    'Draw a diagram of the TCP handshake',
    'Make a sequence diagram',
    'Notes from the board meeting',
    'Build me a dashboard for sales',
    'what keyboard shortcuts are there?',
    'write a retrospective of the project for the blog',
    'a retro-style landing page',
    '',
  ])('leaves %s alone', (prompt) => {
    expect(looksLikeWhiteboardRequest(prompt)).toBe(false);
  });
});

describe('offering the whiteboard tools', () => {
  it('offers all three on a board request, in place of the document write and edit tools', () => {
    const names = offered('Make a flowchart of our refund process');
    expect(names).toEqual(expect.arrayContaining(BOARD_TOOLS));
    expect(names.filter((n) => /^(write|edit)_\w+_document$/.test(n))).toEqual([]);
    expect(names).not.toContain('patch_document');
  });

  it('leaves an ordinary document or diagram request alone', () => {
    expect(boardNames('Create an HTML page about otters')).toEqual([]);
    expect(boardNames('Draw a diagram of the TCP handshake')).toEqual([]);
    expect(offered('Create an HTML page about otters')).toContain('write_html_document');
  });

  it('offers read and edit in a chat that has a board, and read alone for a new document', () => {
    expect(boardNames('add a cache between the API and the database', true)).toEqual(['read_whiteboard', 'edit_whiteboard']);
    expect(boardNames('fasse die Notizen zusammen', true, 'general')).toEqual(['read_whiteboard', 'edit_whiteboard']);
    expect(boardNames('Write a report from this board as an HTML page', true, 'create')).toEqual(['read_whiteboard']);
    expect(boardNames('add a cache', false)).toEqual([]);
  });

  it('offers all three when the app says the turn is a board, whatever its words', () => {
    expect(boardNames('Ein Board für unsere Ideen', false, 'create', true)).toEqual(BOARD_TOOLS);
  });

  it('teaches the board rules instead of a fence or a document', () => {
    const appendix = CONDUIT_ARTIFACT_SYSTEM_APPENDIX(offered('Make a mind map of the launch'));
    expect(appendix).toContain('create_whiteboard');
    expect(appendix).toContain('never positions');
    expect(appendix).toContain('Mind maps: direction LR');
    expect(appendix).not.toContain('No document tools are available');
    expect(appendix).not.toContain('write_*_document');
    expect(CONDUIT_ARTIFACT_SYSTEM_APPENDIX(offered('Create an HTML page about otters'))).not.toContain('Whiteboards:');
  });
});

const BOARD: Board = {
  v: 1,
  title: 'Sprint "14"',
  direction: 'TB',
  rev: 1,
  lastModelRev: 1,
  items: [
    { id: 'went-well', type: 'frame', text: 'Went well' },
    { id: 'todo', type: 'frame', text: 'Actions' },
    { id: 's1', type: 'sticky', text: 'Shipped', color: 'yellow', parent: 'went-well' },
    { id: 'start', type: 'pill', text: 'Start' },
    { id: 'end', type: 'pill', text: 'End' },
  ],
  links: [
    { id: 'l1', from: 'start', to: 'end', label: 'Yes', style: 'dashed', arrow: 'both' },
    { id: 'l2', from: 'end', to: 's1' },
  ],
};

describe('whiteboard scope', () => {
  const board = { id: 'b1', kind: 'whiteboard' as const, title: 'Retro' };
  const page = { id: 'h1', kind: 'html' as const, title: 'Page' };

  it('writes the board exactly as Rust’s read_whiteboard does', () => {
    // The same board and text as `whiteboard::compact` tests in Rust.
    expect(compactBoard(BOARD, 'art-1')).toBe(
      [
        'Board "Sprint \\"14\\"" (artifact_id art-1, rev 1, TB, 5 items, 2 links)',
        'frame went-well "Went well" contains:',
        '  sticky s1 "Shipped" [yellow]',
        'frame todo "Actions" contains: (empty)',
        'pill start "Start"',
        'pill end "End"',
        'start -> end "Yes" (dashed) (arrow both)',
        'end -> s1',
      ].join('\n'),
    );
  });

  it('lists the user’s changes right after the header, as Rust does', () => {
    const parsed = parseBoard({ ...BOARD, userChanges: ['edited s1: now "Shipped!"', 7, 'removed box b "B"'] })!;
    expect(parsed.userChanges).toEqual(['edited s1: now "Shipped!"', 'removed box b "B"']);
    expect(compactBoard(parsed, 'art-1').split('\n').slice(1, 4)).toEqual([
      'The user changed since your last edit:',
      '  - edited s1: now "Shipped!"',
      '  - removed box b "B"',
    ]);
  });

  it('detects a board listed for the chat or open in the panel', () => {
    expect(hasWhiteboardInScope([page, board])).toBe(true);
    expect(hasWhiteboardInScope([page], board)).toBe(true);
    expect(hasWhiteboardInScope([page], page)).toBe(false);
  });

  it('names the boards, the open one first, with its content when small', () => {
    const other = { id: 'b2', kind: 'whiteboard' as const, title: 'Flow' };
    const text = whiteboardScopePrompt([page, board, other], { ...other, contentJson: BOARD })!;
    expect(text.indexOf('b2')).toBeLessThan(text.indexOf('(artifact_id b1)'));
    expect(text).toContain('"Retro" (artifact_id b1)');
    expect(text).not.toContain('h1');
    expect(text).toContain('Board "Sprint \\"14\\"" (artifact_id b2, rev 1');
    // Not loaded, or too big: ids only, and the model reads it.
    expect(whiteboardScopePrompt([board], board)).not.toContain('Board "');
    const big = { ...BOARD, items: Array.from({ length: 81 }, (_, n) => ({ id: `n${n}`, type: 'sticky' as const, text: 'x' })) };
    expect(whiteboardScopePrompt([board], { ...board, contentJson: big })).not.toContain('Board "');
    expect(whiteboardScopePrompt([page])).toBeUndefined();
  });
});

describe('whiteboard calls in the turn history, cards and progress', () => {
  function call(name: string, args: Record<string, unknown>, id = name): ToolCallState {
    return { toolCallId: id, name, arguments: args, complete: true, status: 'completed' } as unknown as ToolCallState;
  }
  const stateOf = (...calls: ToolCallState[]) => ({ toolCalls: calls }) as unknown as AssistantStreamState;
  const artifacts = [
    { id: 'b1', kind: 'whiteboard' as const, title: 'Retro', sourceMessageId: 'm1', createdAt: '2026-12-08T00:00:00Z' },
  ];

  it('records a created board, and edits and reads against it', () => {
    expect(toolActivityHistoryNote(stateOf(call('create_whiteboard', { title: 'Retro', items: [] })), { turnId: 'm1', artifacts })).toBe(
      'create_whiteboard: created whiteboard "Retro" (artifact_id b1)',
    );
    expect(
      toolActivityHistoryNote(stateOf(call('read_whiteboard', { artifact_id: 'b1' }), call('edit_whiteboard', { artifact_id: 'b1', ops: [] })), {
        turnId: 'm2',
        artifacts,
      }),
    ).toBe('read_whiteboard: read whiteboard "Retro" (artifact_id b1); edit_whiteboard: changed whiteboard "Retro" (artifact_id b1)');
  });

  it('summarises a board call for the tool card', () => {
    expect(summarizeDocumentToolCall(call('create_whiteboard', { title: 'Retro', items: [] }))).toMatchObject({
      action: 'create',
      kind: 'whiteboard',
      title: 'Retro',
    });
    expect(summarizeDocumentToolCall(call('edit_whiteboard', { artifact_id: 'b1', ops: [] }))).toMatchObject({
      action: 'edit',
      kind: 'whiteboard',
    });
  });

  it('says it is drawing while the arguments stream', () => {
    const streaming = {
      streaming: true,
      toolCalls: [
        {
          toolCallId: 'c1',
          name: 'create_whiteboard',
          complete: false,
          documentWrite: { title: 'Retro', contentChars: 0, contentLines: 0 },
        },
      ],
    } as unknown as AssistantStreamState;
    const write = activeDocumentWrite(streaming)!;
    expect(write).toMatchObject({ kind: 'whiteboard', mode: 'create' });
    const t = ((key: string) => key) as unknown as Parameters<typeof documentWriteLabel>[1];
    expect(documentWriteLabel(write, t)).toBe('artifacts.whiteboard.writing');
  });
});
