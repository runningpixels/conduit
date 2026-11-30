import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { TurnChanges } from './TurnChanges';
import { getTurnChanges, getTurnFileDiff, undoTurnChanges } from '../ipc/client';

vi.mock('../ipc/client', () => ({
  getTurnChanges: vi.fn(),
  getTurnFileDiff: vi.fn(),
  undoTurnChanges: vi.fn(),
}));

const files = [
  { path: 'src/price.js', change: 'modified' as const },
  { path: 'notes.md', change: 'added' as const },
];

describe('TurnChanges', () => {
  beforeEach(() => {
    vi.mocked(getTurnChanges).mockReset().mockResolvedValue({ undone: false, folder: 'C:/work' });
    vi.mocked(getTurnFileDiff).mockReset();
    vi.mocked(undoTurnChanges).mockReset();
  });

  it('lists the files and shows a diff on click', async () => {
    vi.mocked(getTurnFileDiff).mockResolvedValue({ before: 'a\nb\n', after: 'a\nc\n', binary: false });
    render(<TurnChanges conversationId="c1" requestId="r1" files={files} total={2} />);
    fireEvent.click(screen.getByRole('button', { name: /Changed 2 files/ }));
    fireEvent.click(screen.getByRole('button', { name: /src\/price\.js/ }));
    await waitFor(() => expect(screen.getByText('c')).toBeTruthy());
    expect(getTurnFileDiff).toHaveBeenCalledWith('c1', 'r1', 'src/price.js');
  });

  it('undoes, then offers redo, and names files left alone', async () => {
    vi.mocked(undoTurnChanges).mockResolvedValue({ applied: 1, kept: ['notes.md'], failed: [], undone: true });
    render(<TurnChanges conversationId="c1" requestId="r1" files={files} total={2} />);
    fireEvent.click(await screen.findByRole('button', { name: 'Undo these changes' }));
    await screen.findByRole('button', { name: 'Redo' });
    expect(undoTurnChanges).toHaveBeenCalledWith('c1', 'r1', true);
    expect(screen.getByText(/changed after this turn: notes\.md/)).toBeTruthy();
    expect(screen.getByText('Undone')).toBeTruthy();
  });

  it('has no undo when the changes are no longer saved', async () => {
    vi.mocked(getTurnChanges).mockResolvedValue(null);
    render(<TurnChanges conversationId="c1" requestId="r1" files={files} total={2} />);
    await waitFor(() => expect(getTurnChanges).toHaveBeenCalled());
    expect(screen.queryByRole('button', { name: 'Undo these changes' })).toBeNull();
  });

  it('says why a turn cannot be undone', () => {
    render(<TurnChanges conversationId="c1" requestId="r1" files={[]} total={0} unavailable="tooManyFiles" />);
    expect(screen.getByText(/more than 20,000 files/)).toBeTruthy();
    expect(getTurnChanges).not.toHaveBeenCalled();
  });
});
