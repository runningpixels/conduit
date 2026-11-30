import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { RunningProcesses } from './RunningProcesses';
import { listChatProcesses, stopChatProcess } from '../ipc/client';

vi.mock('../ipc/client', () => ({ listChatProcesses: vi.fn(), stopChatProcess: vi.fn() }));

const server = {
  id: 'p1',
  command: 'npm run dev',
  cwd: 'C:/work',
  sandboxed: true,
  state: 'running' as const,
  exitCode: null,
  startedAt: 0,
  output: 'ready on http://localhost:5173',
};

describe('RunningProcesses', () => {
  beforeEach(() => {
    vi.mocked(listChatProcesses).mockReset();
    vi.mocked(stopChatProcess).mockReset().mockResolvedValue(undefined);
  });

  it('shows nothing without processes', async () => {
    vi.mocked(listChatProcesses).mockResolvedValue([]);
    const { container } = render(<RunningProcesses conversationId="c1" />);
    await waitFor(() => expect(listChatProcesses).toHaveBeenCalled());
    expect(container.firstChild).toBeNull();
  });

  it('lists a running process, shows its output and stops it', async () => {
    vi.mocked(listChatProcesses).mockResolvedValue([server]);
    render(<RunningProcesses conversationId="c1" />);
    expect(await screen.findByText('npm run dev')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Output' }));
    expect(screen.getByText(/ready on/)).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Stop' }));
    await waitFor(() => expect(stopChatProcess).toHaveBeenCalledWith('p1', false));
  });

  it('offers Dismiss once it ended', async () => {
    vi.mocked(listChatProcesses).mockResolvedValue([{ ...server, state: 'exited', exitCode: 1 }]);
    render(<RunningProcesses conversationId="c1" />);
    expect(await screen.findByText('Exited with code 1')).toBeTruthy();
    fireEvent.click(screen.getByRole('button', { name: 'Dismiss' }));
    await waitFor(() => expect(stopChatProcess).toHaveBeenCalledWith('p1', true));
  });
});
