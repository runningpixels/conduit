/// What is selected on the whiteboard open in the panel, for "ask about a
/// selection": the canvas publishes it, the composer shows it as a chip, and
/// the next turn tells the model which items the user means.

import { useSyncExternalStore } from 'react';
import type { Board, ItemType } from './types';

export interface BoardSelection {
  artifactId: string;
  title: string;
  items: { id: string; type: ItemType; text: string; frame?: string }[];
}

let current: BoardSelection | null = null;
const listeners = new Set<() => void>();

function emit(): void {
  for (const listener of listeners) listener();
}

/** The selection's items on `board`, in board order; null when none. */
export function selectionOf(board: Board, artifactId: string, ids: readonly string[]): BoardSelection | null {
  const want = new Set(ids);
  const frames = new Map(board.items.filter((i) => i.type === 'frame').map((i) => [i.id, i.text]));
  const items = board.items
    .filter((i) => want.has(i.id))
    .map((i) => ({
      id: i.id,
      type: i.type,
      text: i.text,
      ...(i.parent && frames.has(i.parent) ? { frame: frames.get(i.parent) } : {}),
    }));
  return items.length > 0 ? { artifactId, title: board.title, items } : null;
}

function same(a: BoardSelection | null, b: BoardSelection | null): boolean {
  if (a === b) return true;
  if (!a || !b || a.artifactId !== b.artifactId || a.title !== b.title || a.items.length !== b.items.length) return false;
  return a.items.every((item, i) => item.id === b.items[i].id && item.text === b.items[i].text);
}

/** Items already asked about (or dismissed with the chip's ×). The canvas
 *  keeps them selected and republishes whenever the board changes — the
 *  model's own edit, say — and they must not come back as a chip until the
 *  user selects something else. */
let used: { artifactId: string; ids: Set<string> } | null = null;

export function setBoardSelection(next: BoardSelection | null): void {
  if (next && used && next.artifactId === used.artifactId && next.items.every((i) => used!.ids.has(i.id))) next = null;
  if (same(current, next)) return;
  current = next;
  emit();
}

/** Nothing is selected (on `artifactId`'s board, when given): the next
 *  selection there is new, even of the same items. */
export function clearBoardSelection(artifactId?: string): void {
  if (artifactId === undefined || used?.artifactId === artifactId) used = null;
  if (!current || (artifactId !== undefined && current.artifactId !== artifactId)) return;
  current = null;
  emit();
}

/** The selection was sent with a message or dismissed: drop the chip, and
 *  keep it dropped while the same items stay selected. */
export function dismissBoardSelection(): void {
  if (!current) return;
  used = { artifactId: current.artifactId, ids: new Set(current.items.map((i) => i.id)) };
  current = null;
  emit();
}

export function getBoardSelection(): BoardSelection | null {
  return current;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useBoardSelection(): BoardSelection | null {
  return useSyncExternalStore(subscribe, getBoardSelection, getBoardSelection);
}

const MAX_LISTED = 40;
const MAX_TEXT = 160;

/** The per-turn system note that says which items the user means. */
export function boardSelectionPrompt(selection: BoardSelection): string {
  const clip = (s: string) => {
    const one = s.replace(/\s+/g, ' ').trim();
    return one.length > MAX_TEXT ? `${one.slice(0, MAX_TEXT - 1)}…` : one;
  };
  const lines = selection.items.slice(0, MAX_LISTED).map((item) => {
    const where = item.frame ? `, in "${clip(item.frame)}"` : '';
    return `- ${item.id} (${item.type}${where}): "${clip(item.text)}"`;
  });
  const more = selection.items.length - MAX_LISTED;
  if (more > 0) lines.push(`- and ${more} more`);
  return [
    `The user selected ${selection.items.length === 1 ? 'this item' : `these ${selection.items.length} items`} on the whiteboard "${clip(selection.title)}" (artifact_id ${selection.artifactId}) and their message is about ${selection.items.length === 1 ? 'it' : 'them'}. Answer about the selection. If they ask for a change, change only these items (and links between them) unless they say otherwise.`,
    ...lines,
  ].join('\n');
}
