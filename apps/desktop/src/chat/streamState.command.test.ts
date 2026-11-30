import { describe, expect, it } from 'vitest';
import type { CommandRequest } from '@conduit/config-schema';
import {
  applyProviderEvent,
  createAssistantStreamState,
  createReattachedStreamState,
  markInterrupted,
  toolCallAwaitsReader,
  type AssistantStreamState,
} from './streamState';

const request: CommandRequest = {
  command: 'pnpm test',
  why: 'Run the tests',
  cwd: 'C:/work/app',
  shell: 'pwsh',
  reason: { code: 'everyCommand' },
  sandboxed: true,
};
const shellCall = (state: AssistantStreamState) => state.toolCalls.find((tc) => tc.toolCallId === 'call-1')!;

function withShell(): AssistantStreamState {
  let state = createAssistantStreamState('req-c');
  state = applyProviderEvent(state, { kind: 'messageStart', requestId: 'req-c', index: 0 });
  return applyProviderEvent(state, {
    kind: 'toolCallStart',
    requestId: 'req-c',
    toolCallId: 'call-1',
    index: 0,
    toolId: 'shell',
    name: 'shell',
  });
}

describe('streamState command events', () => {
  it('shows the card on the call and takes it off when resolved', () => {
    let state = applyProviderEvent(withShell(), {
      kind: 'commandApprovalRequested',
      requestId: 'req-c',
      toolCallId: 'call-1',
      request,
    });
    expect(shellCall(state).commandApproval).toEqual(request);
    expect(toolCallAwaitsReader(shellCall(state))).toBe(true);
    state = applyProviderEvent(state, { kind: 'browserPromptResolved', requestId: 'req-c', toolCallId: 'call-1' });
    expect(shellCall(state).commandApproval).toBeUndefined();
    expect(toolCallAwaitsReader(shellCall(state))).toBe(false);
  });

  it('records how the command ended, and a reloaded row gets the saved tail', () => {
    const finished = {
      kind: 'commandFinished' as const,
      requestId: 'req-c',
      toolCallId: 'call-1',
      exitCode: 1,
      timedOut: false,
      sandboxed: true,
      seconds: 2.5,
      outputTail: 'saved tail',
    };
    // Live: the streamed output stays, the result and sandbox flag are added.
    let live = applyProviderEvent(withShell(), {
      kind: 'commandOutput',
      requestId: 'req-c',
      toolCallId: 'call-1',
      text: 'live output',
    });
    live = applyProviderEvent(live, finished);
    expect(shellCall(live).commandOutput).toBe('live output');
    expect(shellCall(live).commandResult).toEqual({ exitCode: 1, timedOut: false, seconds: 2.5 });
    expect(shellCall(live).commandSandboxed).toBe(true);
    // Replayed from the log: no live output, so the saved tail shows.
    const replayed = applyProviderEvent(withShell(), finished);
    expect(shellCall(replayed).commandOutput).toBe('saved tail');
  });

  it('appends output pieces and keeps only the last 64 KB', () => {
    let state = withShell();
    for (const text of ['one\n', 'two\n']) {
      state = applyProviderEvent(state, { kind: 'commandOutput', requestId: 'req-c', toolCallId: 'call-1', text });
    }
    expect(shellCall(state).commandOutput).toBe('one\ntwo\n');
    state = applyProviderEvent(state, {
      kind: 'commandOutput',
      requestId: 'req-c',
      toolCallId: 'call-1',
      text: 'x'.repeat(70 * 1024) + 'END',
    });
    const out = shellCall(state).commandOutput!;
    expect(out.length).toBe(64 * 1024);
    expect(out.endsWith('xEND')).toBe(true);
  });

  it('ignores output for a call it does not know', () => {
    const state = applyProviderEvent(withShell(), {
      kind: 'commandOutput',
      requestId: 'req-c',
      toolCallId: 'other',
      text: 'x',
    });
    expect(shellCall(state).commandOutput).toBeUndefined();
  });

  it('clears the card when the call finishes or the turn is interrupted', () => {
    const waiting = applyProviderEvent(withShell(), {
      kind: 'commandApprovalRequested',
      requestId: 'req-c',
      toolCallId: 'call-1',
      request,
    });
    expect(shellCall(markInterrupted(waiting)).commandApproval).toBeUndefined();
    const done = applyProviderEvent(waiting, {
      kind: 'toolExecutionFinished',
      requestId: 'req-c',
      toolCallId: 'call-1',
      toolName: 'shell',
      isError: false,
    });
    expect(shellCall(done).commandApproval).toBeUndefined();
  });

  it('draws the call and its card again after a reload', () => {
    const state = createReattachedStreamState('req-c', null, {
      toolCallId: 'call-1',
      toolName: 'shell',
      arguments: { command: 'pnpm test', why: 'Run the tests' },
      event: { kind: 'commandApprovalRequested', requestId: 'req-c', toolCallId: 'call-1', request },
    });
    expect(shellCall(state).commandApproval).toEqual(request);
    expect(shellCall(state).arguments).toEqual({ command: 'pnpm test', why: 'Run the tests' });
    expect(toolCallAwaitsReader(shellCall(state))).toBe(true);
  });
});

describe('streamState file changes', () => {
  it('records what the turn changed', () => {
    const state = applyProviderEvent(withShell(), {
      kind: 'filesChanged',
      requestId: 'req-c',
      files: [{ path: 'a.txt', change: 'modified' }],
      total: 1,
    });
    expect(state.filesChanged).toEqual({ files: [{ path: 'a.txt', change: 'modified' }], total: 1, unavailable: undefined });
  });
});
