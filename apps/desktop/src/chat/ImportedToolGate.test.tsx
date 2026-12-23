import { beforeEach, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { ToolCallBlock } from './ToolCallBlock';
import { toolCallAwaitsReader, type ToolCallState } from './streamState';

const ipc = vi.hoisted(() => ({
  approveConnectorToolCall: vi.fn(),
  denyConnectorToolCall: vi.fn(),
  answerCommand: vi.fn(),
}));
vi.mock('../ipc/client', () => ipc);

beforeEach(() => {
  vi.resetAllMocks();
  ipc.answerCommand.mockResolvedValue(true);
});

const call = (over: Partial<ToolCallState>): ToolCallState =>
  ({ toolCallId: 'tc-1', name: 'web_fetch', argsText: '', complete: true, ...over }) as ToolCallState;

it('shows the whole address and why it asks, and sends the answer', async () => {
  const url = 'https://example.com/?d=what-the-user-said';
  render(<ToolCallBlock toolCall={call({ importedApproval: { tool: 'web_fetch', detail: `url: ${url}` } })} />);
  expect(screen.getByText('The assistant wants to open a web page')).toBeInTheDocument();
  expect(screen.getByText(`url: ${url}`)).toBeInTheDocument();
  expect(screen.getByText(/an app somebody else made/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Don’t allow' }));
  await waitFor(() => expect(ipc.answerCommand).toHaveBeenCalledWith('tc-1', false, false));
});

it('offers no "remember" on a connector call in such a chat', () => {
  const consentPrompt = {
    toolCallId: 'tc-1', connectorVersionId: 'v', connectorName: 'Mail', toolName: 'send', arguments: {},
    permissionLevel: 'sideEffectful', undeclared: false, toolDescription: '', dataSummary: '',
  };
  const pending = { sideEffecting: true, consent: 'pending' } as const;
  const { rerender } = render(<ToolCallBlock toolCall={call({ ...pending, consentPrompt } as Partial<ToolCallState>)} />);
  expect(screen.getAllByRole('checkbox')).toHaveLength(2);
  rerender(<ToolCallBlock toolCall={call({ ...pending, consentPrompt: { ...consentPrompt, everyTime: true } } as Partial<ToolCallState>)} />);
  expect(screen.queryAllByRole('checkbox')).toHaveLength(0);
});

it('is a row that needs the user, so it is never folded into a group of steps', () => {
  expect(toolCallAwaitsReader(call({ importedApproval: { tool: 'web_fetch', detail: '' } }))).toBe(true);
  expect(toolCallAwaitsReader(call({}))).toBe(false);
});
