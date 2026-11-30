import { beforeEach, describe, expect, it, vi } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { CommandRequest } from '@conduit/config-schema';
import type { ToolCallState } from './streamState';
import { ToolCallBlock } from './ToolCallBlock';
import { CommandApprovalGate } from './CommandPromptBlock';

const ipc = vi.hoisted(() => ({
  approveConnectorToolCall: vi.fn(),
  denyConnectorToolCall: vi.fn(),
  answerCommand: vi.fn(),
}));
vi.mock('../ipc/client', () => ipc);

const base: CommandRequest = {
  command: 'pnpm test',
  why: 'Run the tests',
  cwd: 'C:/work/app',
  shell: 'pwsh',
  reason: { code: 'everyCommand' },
  sandboxed: true,
};

function show(over: Partial<CommandRequest>) {
  return render(<CommandApprovalGate toolCallId="tc-1" request={{ ...base, ...over }} />);
}

beforeEach(() => {
  vi.resetAllMocks();
  ipc.answerCommand.mockResolvedValue(true);
});

describe('CommandApprovalGate', () => {
  it('shows the command, why, folder, shell and the sandbox line', () => {
    show({});
    expect(screen.getByText('pnpm test')).toBeInTheDocument();
    expect(screen.getByText('Run the tests')).toBeInTheDocument();
    expect(screen.getByText(/Folder: C:\/work\/app/)).toBeInTheDocument();
    expect(screen.getByText(/Shell: pwsh/)).toBeInTheDocument();
    expect(screen.getByText('This chat asks before every command.')).toBeInTheDocument();
    expect(screen.getByText(/Runs in the sandbox: it can change files only in this folder/)).toBeInTheDocument();
  });

  it('says the reason for each code', () => {
    show({ reason: { code: 'risky', word: 'rm' } });
    expect(screen.getByText('It uses “rm”, which can delete or change a lot.')).toBeInTheDocument();
    cleanup();
    show({ reason: { code: 'readOutside', web: 1, connector: 0 } });
    expect(screen.getByText(/has read 1 web page, whose text/)).toBeInTheDocument();
    cleanup();
    show({ reason: { code: 'readOutside', web: 3, connector: 2 } });
    expect(screen.getByText(/read 3 web pages and 2 results from connected tools/)).toBeInTheDocument();
    cleanup();
    const { container } = show({ reason: { code: 'notSandboxed' }, sandboxed: false });
    expect(screen.getByText(/no sandbox on this computer, and this command may change files/)).toBeInTheDocument();
    expect(screen.getByText(/Runs without the sandbox: it can change any file you can/)).toBeInTheDocument();
    expect(container.querySelector('.cc-risky')).not.toBeNull();
  });

  it('Run and Don’t run answer the call', async () => {
    show({});
    fireEvent.click(screen.getByRole('button', { name: 'Run' }));
    await waitFor(() => expect(ipc.answerCommand).toHaveBeenCalledWith('tc-1', true, false));
    fireEvent.click(screen.getByRole('button', { name: 'Don’t run' }));
    await waitFor(() => expect(ipc.answerCommand).toHaveBeenLastCalledWith('tc-1', false, false));
  });

  it('offers "Run outside the sandbox" after a failure in the sandbox, marked risky', async () => {
    const { container } = show({ reason: { code: 'outsideSandbox' } });
    expect(container.querySelector('.cc-risky')).not.toBeNull();
    expect(screen.queryByRole('button', { name: 'Run' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Run outside the sandbox' }));
    await waitFor(() => expect(ipc.answerCommand).toHaveBeenCalledWith('tc-1', true, false));
    expect(screen.getByText(/Runs without the sandbox/)).toBeInTheDocument();
  });

  it('reports a failed answer', async () => {
    ipc.answerCommand.mockRejectedValue(new Error('nope'));
    show({});
    fireEvent.click(screen.getByRole('button', { name: 'Run' }));
    expect(await screen.findByRole('alert')).toBeInTheDocument();
  });

  it('asks for internet and offers to always allow the rule', async () => {
    show({ reason: { code: 'needsInternet' }, internet: true, sandboxed: false, rule: 'pnpm install *' });
    expect(screen.getByText('It needs the internet, which the sandbox blocks.')).toBeInTheDocument();
    expect(screen.getByText(/Runs with internet, outside the sandbox/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Run with internet' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Always allow .pnpm install \*. here/ }));
    await waitFor(() => expect(ipc.answerCommand).toHaveBeenCalledWith('tc-1', true, true));
  });

  it('has no always button without a rule', () => {
    show({ reason: { code: 'risky', word: 'rm' } });
    expect(screen.queryByRole('button', { name: /Always allow/ })).toBeNull();
  });
});

describe('ToolCallBlock for a command', () => {
  const call = (over: Partial<ToolCallState>): ToolCallState => ({
    toolCallId: 'tc-1',
    toolId: 'shell',
    name: 'shell',
    argumentsText: '{}',
    arguments: { command: 'pnpm test', why: 'Run the tests' },
    complete: true,
    status: 'running',
    ...over,
  });

  it('puts the card on the row, with the command and why', () => {
    render(<ToolCallBlock toolCall={call({ commandApproval: base })} />);
    expect(screen.getByRole('group')).toBeInTheDocument();
    expect(screen.getAllByText('Run the tests').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: 'Run' })).toBeInTheDocument();
  });

  it('shows live output and the sandbox badge once the card is answered', () => {
    render(<ToolCallBlock toolCall={call({ commandOutput: 'PASS a.test.ts\n', commandSandboxed: true })} />);
    expect(screen.getByLabelText('Command output')).toHaveTextContent('PASS a.test.ts');
    expect(screen.getByText('sandbox')).toBeInTheDocument();
    expect(screen.queryByRole('group')).toBeNull();
  });
});
