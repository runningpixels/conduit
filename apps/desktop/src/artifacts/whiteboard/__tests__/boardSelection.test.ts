import { afterEach, describe, expect, it } from 'vitest';
import {
  boardSelectionPrompt,
  clearBoardSelection,
  dismissBoardSelection,
  getBoardSelection,
  selectionOf,
  setBoardSelection,
} from '../boardSelection';
import type { Board } from '../types';

const board: Board = {
  v: 1,
  title: 'Refund process',
  direction: 'TB',
  rev: 4,
  lastModelRev: 4,
  items: [
    { id: 'todo', type: 'frame', text: 'To improve' },
    { id: 's1', type: 'sticky', text: 'Slow   approvals\nfor refunds', parent: 'todo' },
    { id: 'check', type: 'diamond', text: 'Over $100?' },
    { id: 'pay', type: 'box', text: 'Pay out' },
  ],
  links: [],
};

afterEach(() => clearBoardSelection());

describe('boardSelection', () => {
  it('lists the selected items in board order, with their frame', () => {
    const sel = selectionOf(board, 'art-1', ['pay', 's1', 'nope'])!;
    expect(sel.title).toBe('Refund process');
    expect(sel.items.map((i) => i.id)).toEqual(['s1', 'pay']);
    expect(sel.items[0].frame).toBe('To improve');
    expect(selectionOf(board, 'art-1', [])).toBeNull();
  });

  it('tells the model which items the message is about', () => {
    const prompt = boardSelectionPrompt(selectionOf(board, 'art-1', ['s1', 'check'])!);
    expect(prompt).toContain('these 2 items on the whiteboard "Refund process" (artifact_id art-1)');
    expect(prompt).toContain('- s1 (sticky, in "To improve"): "Slow approvals for refunds"');
    expect(prompt).toContain('- check (diamond): "Over $100?"');
    expect(boardSelectionPrompt(selectionOf(board, 'art-1', ['pay'])!)).toContain('selected this item');
  });

  it('stays dismissed after a send while the same items stay selected, until the user selects again', () => {
    setBoardSelection(selectionOf(board, 'a', ['s1', 'check']));
    dismissBoardSelection();
    expect(getBoardSelection()).toBeNull();
    // The model's edit deletes "check"; the canvas republishes what is still selected.
    setBoardSelection(selectionOf(board, 'a', ['s1']));
    expect(getBoardSelection()).toBeNull();
    // Selecting something new brings the chip back.
    setBoardSelection(selectionOf(board, 'a', ['s1', 'pay']));
    expect(getBoardSelection()?.items.map((i) => i.id)).toEqual(['s1', 'pay']);
    // So does deselecting and selecting the same items again.
    dismissBoardSelection();
    clearBoardSelection('a');
    setBoardSelection(selectionOf(board, 'a', ['s1']));
    expect(getBoardSelection()?.items.map((i) => i.id)).toEqual(['s1']);
  });

  it('keeps the same selection object for the same items, and one board does not clear another', () => {
    setBoardSelection(selectionOf(board, 'a', ['s1']));
    const first = getBoardSelection();
    setBoardSelection(selectionOf(board, 'a', ['s1']));
    expect(getBoardSelection()).toBe(first);
    clearBoardSelection('other-board');
    expect(getBoardSelection()).toBe(first);
    clearBoardSelection('a');
    expect(getBoardSelection()).toBeNull();
  });
});
