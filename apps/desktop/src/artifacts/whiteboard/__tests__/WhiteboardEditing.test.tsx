import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import type { Artifact } from '../../../ipc/contracts';
import { installReactFlowStubs } from '../../../test/reactFlowStubs';
import type { Board } from '../types';
import { FIXTURES } from './fixtures';

const saveWhiteboard = vi.fn();
vi.mock('../../../ipc/client', () => ({ saveWhiteboard: (...args: unknown[]) => saveWhiteboard(...args) }));

const { WhiteboardRenderer } = await import('../WhiteboardRenderer');
const { LazyWhiteboardRenderer } = await import('../LazyWhiteboardRenderer');

beforeAll(installReactFlowStubs);

const artifact = (contentJson: unknown): Artifact => ({
  id: 'a1',
  conversationId: 'c1',
  kind: 'whiteboard' as Artifact['kind'],
  title: 'Board',
  createdAt: '2026-12-08T00:00:00Z',
  contentJson,
});

/** What Rust would store: the board sent, one revision on. */
function savedAs(board: Board, rev: number) {
  return { status: 'saved', artifact: artifact({ ...board, rev }) };
}

beforeEach(() => {
  saveWhiteboard.mockReset();
  saveWhiteboard.mockImplementation(async (_id: string, board: Board, baseRev: number) => savedAs(board, baseRev + 1));
});

const sentBoard = (call = -1): Board => saveWhiteboard.mock.calls.at(call)![1] as Board;

describe('editing a whiteboard', () => {
  it('offers the toolbar, dragging and linking only when the board can be saved', () => {
    const ro = render(<WhiteboardRenderer artifact={artifact(FIXTURES.flowchart)} />);
    expect(screen.queryByRole('toolbar')).toBeNull();
    ro.unmount();
    const { container } = render(<WhiteboardRenderer artifact={artifact(FIXTURES.flowchart)} onArtifactUpdated={() => {}} />);
    expect(screen.getByRole('toolbar')).toBeTruthy();
    expect(container.querySelector('.react-flow__node.draggable')).not.toBeNull();
    expect(container.querySelector('.react-flow__handle.connectable')).not.toBeNull();
  });

  it('is editable through the lazy wrapper the app registers', async () => {
    render(<LazyWhiteboardRenderer artifact={artifact(FIXTURES.flowchart)} onArtifactUpdated={() => {}} />);
    expect(await screen.findByRole('toolbar')).toBeTruthy();
  });

  it('publishes what is selected for the composer, and clears it when it goes', async () => {
    const { getBoardSelection } = await import('../boardSelection');
    const b = FIXTURES.flowchart;
    const first = b.items.find((i) => i.type !== 'frame')!;
    const view = render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={() => {}} />);
    fireEvent.click(view.container.querySelector(`.react-flow__node[data-id="${first.id}"]`)!);
    await waitFor(() => expect(getBoardSelection()?.items.map((i) => i.id)).toEqual([first.id]));
    expect(getBoardSelection()).toMatchObject({ artifactId: 'a1', title: b.title });
    view.unmount();
    expect(getBoardSelection()).toBeNull();
  });

  it('is look-only while a turn is writing the board', () => {
    const { container } = render(<WhiteboardRenderer artifact={artifact(FIXTURES.flowchart)} onArtifactUpdated={() => {}} readOnly />);
    expect(screen.queryByRole('toolbar')).toBeNull();
    expect(container.querySelector('.react-flow__node.draggable')).toBeNull();
  });

  it('adds a sticky, takes its text and saves it, then hands the saved artifact up', async () => {
    const updated = vi.fn();
    const b = FIXTURES.retro;
    render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={updated} />);
    fireEvent.click(screen.getByRole('button', { name: 'Add a sticky note' }));
    const box = (await screen.findByRole('textbox', { name: 'Text' })) as HTMLTextAreaElement;
    fireEvent.change(box, { target: { value: 'Ship the beta' } });
    fireEvent.keyDown(box, { key: 'Enter' });
    await waitFor(() => expect(updated).toHaveBeenCalled());
    const sent = sentBoard();
    expect(saveWhiteboard.mock.calls.at(-1)![0]).toBe('a1');
    expect(saveWhiteboard.mock.calls.at(-1)![2]).toBe(b.rev);
    const added = sent.items.find((i) => i.id === 'sticky-1')!;
    expect(added).toMatchObject({ type: 'sticky', text: 'Ship the beta', pinned: true });
    // Adding pinned the board: nothing else moves.
    expect(sent.items.every((i) => i.pinned)).toBe(true);
    expect(updated.mock.calls.at(-1)![0].contentJson.rev).toBe(b.rev + 1);
  });

  it('bases the next save on the revision the last one made', async () => {
    const b = FIXTURES.retro;
    render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={() => {}} />);
    fireEvent.click(screen.getByRole('button', { name: 'Add a box' }));
    fireEvent.keyDown(await screen.findByRole('textbox', { name: 'Text' }), { key: 'Enter' });
    await waitFor(() => expect(saveWhiteboard).toHaveBeenCalledTimes(1));
    fireEvent.click(screen.getByRole('button', { name: 'Add text' }));
    fireEvent.keyDown(await screen.findByRole('textbox', { name: 'Text' }), { key: 'Enter' });
    await waitFor(() => expect(saveWhiteboard).toHaveBeenCalledTimes(2));
    expect(saveWhiteboard.mock.calls[1][2]).toBe(b.rev + 1);
  });

  it('undoes and redoes', async () => {
    const b = FIXTURES.retro;
    render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={() => {}} />);
    const undo = screen.getByRole('button', { name: 'Undo (Ctrl+Z)' }) as HTMLButtonElement;
    expect(undo.disabled).toBe(true);
    fireEvent.click(screen.getByRole('button', { name: 'Add a frame' }));
    fireEvent.keyDown(await screen.findByRole('textbox', { name: 'Text' }), { key: 'Escape' });
    await waitFor(() => expect(saveWhiteboard).toHaveBeenCalledTimes(1));
    expect(sentBoard().items.some((i) => i.type === 'frame' && i.id === 'frame-1')).toBe(true);
    fireEvent.click(undo);
    await waitFor(() => expect(saveWhiteboard).toHaveBeenCalledTimes(2));
    expect(sentBoard().items.map((i) => i.id)).toEqual(b.items.map((i) => i.id));
    fireEvent.click(screen.getByRole('button', { name: 'Redo (Ctrl+Y)' }));
    await waitFor(() => expect(saveWhiteboard).toHaveBeenCalledTimes(3));
    expect(sentBoard().items.some((i) => i.id === 'frame-1')).toBe(true);
  });

  it('takes the stored board and says so when a save comes back as a conflict', async () => {
    const b = FIXTURES.retro;
    const theirs = { ...b, rev: b.rev + 5, items: b.items.slice(0, 2) };
    saveWhiteboard.mockResolvedValueOnce({ status: 'conflict', artifact: artifact(theirs) });
    const updated = vi.fn();
    const { container } = render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={updated} />);
    fireEvent.click(screen.getByRole('button', { name: 'Add a sticky note' }));
    fireEvent.keyDown(await screen.findByRole('textbox', { name: 'Text' }), { key: 'Enter' });
    expect(await screen.findByText(/changed somewhere else/)).toBeTruthy();
    expect(updated).toHaveBeenCalledWith(expect.objectContaining({ contentJson: theirs }));
    await waitFor(() => expect(container.querySelectorAll('.react-flow__node:not([data-id$="::title"])')).toHaveLength(2));
  });

  it('takes a newer board from outside (the model wrote it) and drops nothing of its own unsaved', () => {
    const b = FIXTURES.flowchart;
    const { rerender, container } = render(<WhiteboardRenderer artifact={artifact(b)} onArtifactUpdated={() => {}} />);
    const more = { ...b, rev: b.rev + 1, items: [...b.items, { id: 'extra', type: 'box' as const, text: 'Extra' }] };
    rerender(<WhiteboardRenderer artifact={artifact(more)} onArtifactUpdated={() => {}} />);
    expect(container.querySelector('.react-flow__node[data-id="extra"]')).not.toBeNull();
    expect(screen.queryByRole('status')).toBeNull();
    expect(saveWhiteboard).not.toHaveBeenCalled();
  });

  it('shows the canvas and its toolbar for an empty board it can edit', () => {
    render(<WhiteboardRenderer artifact={artifact({ v: 1, title: 'T', rev: 1, lastModelRev: 1, items: [], links: [] })} onArtifactUpdated={() => {}} />);
    expect(screen.getByRole('toolbar')).toBeTruthy();
    expect(screen.getByText(/from the toolbar/)).toBeTruthy();
  });
});
