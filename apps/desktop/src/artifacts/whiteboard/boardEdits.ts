/// What the user does on the canvas, as pure changes to a `Board`: each takes
/// a board and returns a new one (or the same one when nothing changes). The
/// renderer keeps them for undo and saves the result (`save_whiteboard`).
///
/// Positions: once the user moves, resizes or adds anything, every item is
/// pinned where the layout put it (`pinAll`), so nothing else jumps. A
/// top-level item's x/y are board coordinates, a frame child's are relative to
/// its frame (as `boardLayout.ts` reads them). "Tidy up" (`unpinAll`) hands
/// the board back to the auto layout.

import type { LaidOutBoard } from './boardLayout';
import { ITEM_TYPES, type Board, type BoardItem, type BoardLink, type ItemColor, type ItemType } from './types';

/** Longest item text, as Rust's `MAX_TEXT`. */
export const MAX_TEXT = 280;
/** Longest link label, as Rust's `MAX_LABEL`. */
export const MAX_LABEL = 80;
/** Most items and links, as Rust's caps. */
export const MAX_ITEMS = 300;
export const MAX_LINKS = 400;
/** Where a frame's children may start: below its title band, inside its edge. */
export const FRAME_INSET = { x: 8, y: 48 };
/** How far a pasted copy sits from what was copied. */
export const PASTE_OFFSET = 24;

const isPinned = (it: BoardItem) => typeof it.x === 'number' && typeof it.y === 'number';

function taken(board: Board): Set<string> {
  return new Set([...board.items.map((i) => i.id), ...board.links.map((l) => l.id)]);
}

/** A new id from `base` (`sticky`, `l-a-b`), free on the board and among `also`. */
export function freeId(board: Board, base: string, also: Set<string> = new Set()): string {
  const used = taken(board);
  const clean =
    base
      .toLowerCase()
      .replace(/[^a-z0-9_-]+/g, '-')
      .replace(/^-+|-+$/g, '')
      .slice(0, 34) || 'item';
  const free = (id: string) => !used.has(id) && !also.has(id);
  // A bare type name ("sticky") always gets a number; anything else is kept when free.
  if (free(clean) && !(ITEM_TYPES as readonly string[]).includes(clean)) return clean;
  for (let n = 1; ; n++) {
    const id = `${clean}-${n}`;
    if (free(id)) return id;
  }
}

const withItems = (board: Board, items: BoardItem[]): Board => ({ ...board, items });

/** Every item where `laid` drew it, pinned. A board that is already all pinned comes back as it is. */
export function pinAll(board: Board, laid: LaidOutBoard): Board {
  if (board.items.every(isPinned)) return board;
  return withItems(
    board,
    board.items.map((it) => {
      if (isPinned(it)) return it;
      const l = laid.byId[it.id];
      if (!l) return it;
      return { ...it, x: Math.round(l.relX), y: Math.round(l.relY), pinned: true };
    }),
  );
}

/** Every item handed back to the auto layout. Sizes the user set stay. */
export function unpinAll(board: Board): Board {
  if (!board.items.some((it) => isPinned(it) || it.pinned)) return board;
  return withItems(
    board,
    board.items.map((it) => {
      const { x: _x, y: _y, pinned: _p, ...rest } = it;
      return rest;
    }),
  );
}

export interface Move {
  id: string;
  /** Where the item's top-left corner now is, in board coordinates. */
  x: number;
  y: number;
}

interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/**
 * Items dragged to new places. An item (not a frame) whose centre lands in a
 * frame goes into that frame, and one dragged out of every frame goes to the
 * top level: how a retro's notes are sorted. A child keeps clear of its
 * frame's title band.
 */
export function moveItems(board: Board, laid: LaidOutBoard, moves: readonly Move[]): Board {
  if (!moves.length) return board;
  const pinned = pinAll(board, laid);
  const moved = new Map(moves.map((m) => [m.id, m]));
  // Frames where they are after this drag, to drop items into.
  const frames: (Rect & { id: string })[] = pinned.items
    .filter((it) => it.type === 'frame' && laid.byId[it.id])
    .map((it) => {
      const l = laid.byId[it.id];
      const m = moved.get(it.id);
      return { id: it.id, x: m ? m.x : l.x, y: m ? m.y : l.y, w: l.w, h: l.h };
    });
  const items = pinned.items.map((it) => {
    const m = moved.get(it.id);
    const l = laid.byId[it.id];
    if (!m || !l) return it;
    // Moved along with its frame: its place in the frame is unchanged.
    if (it.parent && moved.has(it.parent)) return it;
    if (it.type === 'frame') return { ...it, x: Math.round(m.x), y: Math.round(m.y), pinned: true };
    const cx = m.x + l.w / 2;
    const cy = m.y + l.h / 2;
    const into = frames.find((f) => cx >= f.x && cx <= f.x + f.w && cy >= f.y && cy <= f.y + f.h);
    const { parent: _old, ...rest } = it;
    if (!into) return { ...rest, x: Math.round(m.x), y: Math.round(m.y), pinned: true };
    return {
      ...rest,
      parent: into.id,
      x: Math.round(Math.max(FRAME_INSET.x, m.x - into.x)),
      y: Math.round(Math.max(FRAME_INSET.y, m.y - into.y)),
      pinned: true,
    };
  });
  return withItems(pinned, items);
}

/** An item resized: `x`/`y` as React Flow reports them (relative to a frame for its children). */
export function resizeItem(board: Board, laid: LaidOutBoard, id: string, r: Rect): Board {
  const pinned = pinAll(board, laid);
  return withItems(
    pinned,
    pinned.items.map((it) =>
      it.id === id ? { ...it, x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.w), h: Math.round(r.h), pinned: true } : it,
    ),
  );
}

export function setText(board: Board, id: string, text: string): Board {
  const next = text.slice(0, MAX_TEXT);
  const it = board.items.find((i) => i.id === id);
  if (!it || it.text === next) return board;
  return withItems(
    board,
    board.items.map((i) => (i.id === id ? { ...i, text: next } : i)),
  );
}

export function setColor(board: Board, ids: readonly string[], color: ItemColor): Board {
  const set = new Set(ids);
  if (!board.items.some((i) => set.has(i.id) && i.color !== color)) return board;
  return withItems(
    board,
    board.items.map((i) => (set.has(i.id) ? { ...i, color } : i)),
  );
}

export function setType(board: Board, ids: readonly string[], type: ItemType): Board {
  if (type === 'frame' || !ITEM_TYPES.includes(type)) return board;
  const set = new Set(ids);
  if (!board.items.some((i) => set.has(i.id) && i.type !== 'frame' && i.type !== type)) return board;
  return withItems(
    board,
    board.items.map((i) => (set.has(i.id) && i.type !== 'frame' ? { ...i, type } : i)),
  );
}

/** A new item at a board position (its top-left corner), the rest pinned. Returns the board and the new id. */
export function addItem(
  board: Board,
  laid: LaidOutBoard | null,
  type: ItemType,
  text: string,
  at: { x: number; y: number },
  size: { w: number; h: number } = { w: 160, h: 90 },
): { board: Board; id: string } {
  if (board.items.length >= MAX_ITEMS) return { board, id: '' };
  const pinned = laid ? pinAll(board, laid) : board;
  const id = freeId(pinned, type);
  const spot = laid ? clearSpot(laid, at, size) : at;
  const item: BoardItem = { id, type, text: text.slice(0, MAX_TEXT), x: Math.round(spot.x), y: Math.round(spot.y), pinned: true };
  return { board: withItems(pinned, [...pinned.items, item]), id };
}

const SPOT_GAP = 16;
const SPOT_STEP = 40;

/**
 * The nearest place to `at` where an item of `size` covers no other item
 * (frames aside), so a new note never lands on top of one already there.
 * Searches outward ring by ring; a crowded view keeps `at`.
 */
function clearSpot(laid: LaidOutBoard, at: { x: number; y: number }, size: { w: number; h: number }) {
  const solid = laid.items.filter((l) => l.item.type !== 'frame');
  const free = (x: number, y: number) =>
    solid.every(
      (l) =>
        x + size.w + SPOT_GAP <= l.x ||
        l.x + l.w + SPOT_GAP <= x ||
        y + size.h + SPOT_GAP <= l.y ||
        l.y + l.h + SPOT_GAP <= y,
    );
  for (let ring = 0; ring <= 12; ring++) {
    let best: { x: number; y: number; d: number } | null = null;
    for (let i = -ring; i <= ring; i++) {
      for (let j = -ring; j <= ring; j++) {
        if (Math.max(Math.abs(i), Math.abs(j)) !== ring) continue;
        const x = at.x + i * SPOT_STEP;
        const y = at.y + j * SPOT_STEP;
        const d = i * i + j * j;
        if ((!best || d < best.d) && free(x, y)) best = { x, y, d };
      }
    }
    if (best) return { x: best.x, y: best.y };
  }
  return at;
}

/**
 * Items and links taken off the board, with every link that touches a
 * removed item. A removed frame's items stay, at the top level, where they
 * were drawn.
 */
export function removeIds(board: Board, laid: LaidOutBoard | null, ids: readonly string[]): Board {
  const gone = new Set(ids);
  if (!board.items.some((i) => gone.has(i.id)) && !board.links.some((l) => gone.has(l.id))) return board;
  const items = board.items
    .filter((i) => !gone.has(i.id))
    .map((i) => {
      if (!i.parent || !gone.has(i.parent)) return i;
      const { parent: _p, ...rest } = i;
      const l = laid?.byId[i.id];
      return l && isPinned(i) ? { ...rest, x: Math.round(l.x), y: Math.round(l.y) } : rest;
    });
  const links = board.links.filter((l) => !gone.has(l.id) && !gone.has(l.from) && !gone.has(l.to));
  return { ...board, items, links };
}

/** A link from one item to another; none when it would join an item to itself or repeat one. */
export function addLink(board: Board, from: string, to: string): Board {
  if (from === to || board.links.length >= MAX_LINKS) return board;
  const ids = new Set(board.items.map((i) => i.id));
  if (!ids.has(from) || !ids.has(to)) return board;
  if (board.links.some((l) => l.from === from && l.to === to)) return board;
  const id = freeId(board, `l-${from}-${to}`.slice(0, 34));
  return { ...board, links: [...board.links, { id, from, to }] };
}

export function setLinkLabel(board: Board, id: string, label: string): Board {
  const next = label.trim().slice(0, MAX_LABEL);
  const link = board.links.find((l) => l.id === id);
  if (!link || (link.label ?? '') === next) return board;
  return {
    ...board,
    links: board.links.map((l) => {
      if (l.id !== id) return l;
      const { label: _old, ...rest } = l;
      return next ? { ...rest, label: next } : rest;
    }),
  };
}

/** What Copy keeps: the items (with a frame, its children too) and the links among them. */
export interface Clip {
  items: BoardItem[];
  links: BoardLink[];
}

export function copyItems(board: Board, laid: LaidOutBoard | null, ids: readonly string[]): Clip | null {
  const pick = new Set(ids.filter((id) => board.items.some((i) => i.id === id)));
  for (const i of board.items) if (i.parent && pick.has(i.parent)) pick.add(i.id);
  if (!pick.size) return null;
  const items = board.items
    .filter((i) => pick.has(i.id))
    .map((i) => {
      // Positions as drawn, so the copy lands beside the original.
      const l = laid?.byId[i.id];
      const pos = l ? { x: Math.round(l.relX), y: Math.round(l.relY) } : {};
      return { ...i, ...pos };
    });
  const links = board.links.filter((l) => pick.has(l.from) && pick.has(l.to));
  return { items, links };
}

/** A clip added as new items with new ids, offset from where it was copied. Returns the new ids. */
export function pasteClip(board: Board, laid: LaidOutBoard | null, clip: Clip): { board: Board; ids: string[] } {
  if (!clip.items.length || board.items.length + clip.items.length > MAX_ITEMS) return { board, ids: [] };
  const pinned = laid ? pinAll(board, laid) : board;
  const fresh = new Set<string>();
  const rename = new Map<string, string>();
  for (const i of clip.items) {
    const id = freeId(pinned, i.id.replace(/-\d+$/, ''), fresh);
    fresh.add(id);
    rename.set(i.id, id);
  }
  const frames = new Set(pinned.items.filter((i) => i.type === 'frame').map((i) => i.id));
  const items: BoardItem[] = clip.items.map((i) => {
    const { by: _by, editedRev: _rev, ...rest } = i;
    const parent = i.parent ? (rename.get(i.parent) ?? (frames.has(i.parent) ? i.parent : undefined)) : undefined;
    const copiedWithFrame = Boolean(i.parent && rename.has(i.parent));
    const out: BoardItem = { ...rest, id: rename.get(i.id)!, pinned: true };
    delete out.parent;
    if (parent) out.parent = parent;
    // A child copied with its frame keeps its place in the (moved) frame.
    const shift = copiedWithFrame ? 0 : PASTE_OFFSET;
    out.x = (i.x ?? 0) + shift;
    out.y = (i.y ?? 0) + shift;
    return out;
  });
  const linkIds = new Set<string>();
  const links: BoardLink[] = [];
  let all: Board = { ...pinned, items: [...pinned.items, ...items] };
  for (const l of clip.links) {
    const from = rename.get(l.from)!;
    const to = rename.get(l.to)!;
    const id = freeId(all, `l-${from}-${to}`.slice(0, 34), linkIds);
    linkIds.add(id);
    links.push({ ...l, id, from, to });
  }
  all = { ...all, links: [...all.links, ...links].slice(0, MAX_LINKS) };
  return { board: all, ids: items.map((i) => i.id) };
}
