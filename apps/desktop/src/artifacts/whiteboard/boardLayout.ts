/// Auto-layout for a whiteboard `Board`: pure TS, no DOM, deterministic (the
/// same board gives the same boxes). The model never gives positions; this does.
///
/// Two passes of dagre. Pass 1 lays out the children inside each frame (dagre
/// when they link to each other; a column grid when they are stickies with no
/// links; a row otherwise). Pass 2 lays out the top level, with each frame as
/// one sized node and cross-frame links as frame-to-frame edges. Unlinked
/// frames (retro columns, theme clusters) sit side by side with aligned tops;
/// unlinked loose items go in a grid beside or below the graph.
///
/// Then one refinement: children of a frame are reordered by the barycentre of
/// their linked neighbours outside the frame (so a link leaving a frame to the
/// left starts from its left side), and the whole layout is redone once. The
/// reordered layout is kept only if its cross-frame links come out shorter.
///
/// Text size is an estimate from character counts (CJK counted wide), never
/// measured in the DOM, so a later SVG export draws the same boxes the canvas
/// does.
///
/// An item with both `x` and `y` is pinned by the user and is not laid out: a
/// top-level item's x/y are board coordinates, a frame child's are relative to
/// its frame's top-left corner (what React Flow reports for a child node).

import dagre from '@dagrejs/dagre';
import type { Board, BoardItem, BoardLink } from './types';

export type Side = 'top' | 'bottom' | 'left' | 'right';

export interface LaidOutItem {
  id: string;
  item: BoardItem;
  /** Board coordinates of the top-left corner. */
  x: number;
  y: number;
  w: number;
  h: number;
  /** The frame this item sits in, when that frame exists. */
  parent: string | null;
  /** Position relative to the parent frame (equal to x/y with no parent). */
  relX: number;
  relY: number;
  /** The text wrapped by the sizing estimate. Sizing only: the canvas wraps by itself. */
  lines: string[];
}

export interface LaidOutLink {
  id: string;
  link: BoardLink;
  /** Which side of each box the edge leaves and enters. */
  sourceSide: Side;
  targetSide: Side;
  /** Where the edge bends between its two ends, 0..1. Edges that share a gap get different values so their labels do not sit on one another. */
  stepPosition: number;
}

export interface LaidOutBoard {
  /** Frames first, then everything else, each in board order. */
  items: LaidOutItem[];
  byId: Record<string, LaidOutItem>;
  /** Links whose two ends both exist. */
  links: LaidOutLink[];
  bounds: { x: number; y: number; w: number; h: number };
}

// ---- Text size estimate -------------------------------------------------

const FONT = 14;
const LINE = 19;
const WIDE = /[ᄀ-ᇿ⺀-鿿가-힯豈-﫿＀-￯]/;

function charW(ch: string): number {
  if (WIDE.test(ch)) return FONT;
  return /[A-Z MW]/.test(ch) ? 8.6 : 7.4;
}

function textWidth(text: string): number {
  let w = 0;
  for (const c of text) w += charW(c);
  return w;
}

/** Greedy word wrap to `maxW` px; long words and CJK runs break per character. */
export function wrapText(text: string, maxW: number): string[] {
  const lines: string[] = [];
  let cur = '';
  let w = 0;
  for (const word of String(text).split(/(\s+)/)) {
    if (word === '') continue;
    const ww = textWidth(word);
    if (w + ww > maxW && cur.trim()) {
      lines.push(cur.trim());
      cur = '';
      w = 0;
      if (/^\s+$/.test(word)) continue;
    }
    if (ww > maxW) {
      for (const c of word) {
        if (w + charW(c) > maxW && cur !== '') {
          lines.push(cur);
          cur = '';
          w = 0;
        }
        cur += c;
        w += charW(c);
      }
    } else {
      cur += word;
      w += ww;
    }
  }
  if (cur.trim()) lines.push(cur.trim());
  return lines.length ? lines : [''];
}

const PAD: Partial<Record<BoardItem['type'], number>> = { sticky: 16, text: 4, diamond: 10, ellipse: 12 };
const MAX_TEXT: Partial<Record<BoardItem['type'], number>> = { sticky: 136, text: 220, diamond: 120, ellipse: 140, pill: 180 };

/** Box size and wrapped lines for one non-frame item, from its type and text. */
export function itemSize(it: Pick<BoardItem, 'type' | 'text'>): { w: number; h: number; lines: string[] } {
  const pad = PAD[it.type] ?? 14;
  const lines = wrapText(it.text, MAX_TEXT[it.type] ?? 176);
  // A tenth more than the estimate: a browser font runs wider than the count on some words.
  const tw = Math.max(...lines.map(textWidth)) * 1.1;
  let w = Math.max(tw + pad * 2, it.type === 'text' ? 40 : 120);
  let h = lines.length * LINE + pad * 2;
  if (it.type === 'sticky') {
    w = 168;
    h = Math.max(h, 96);
  }
  if (it.type === 'diamond') {
    w = Math.max(w * 1.45, 150);
    h = Math.max(h * 1.7, 84);
  }
  if (it.type === 'ellipse') {
    w *= 1.25;
    h = Math.max(h * 1.3, 56);
  }
  if (it.type === 'cylinder') {
    h += 18;
    w = Math.max(w, 120);
  }
  if (it.type === 'pill') h = Math.max(h, 44);
  if (!['sticky', 'text', 'diamond', 'ellipse'].includes(it.type)) h = Math.max(h, 52);
  return { w: Math.round(w), h: Math.round(h), lines };
}

// ---- Layout -------------------------------------------------------------

interface Node {
  id: string;
  w: number;
  h: number;
  item: BoardItem;
  lines: string[];
}

interface Pos {
  x: number;
  y: number;
}

interface Edge {
  from: string;
  to: string;
  weight?: number;
  label?: string;
}

const FRAME_PAD = 20;
/** Room above a frame's first row for its title, and below it for a wire's arrowhead. */
const FRAME_TITLE = 52;
const EMPTY_FRAME = { w: 220, h: 120 };

const pinned = (it: BoardItem) => typeof it.x === 'number' && typeof it.y === 'number' && Number.isFinite(it.x) && Number.isFinite(it.y);

function runDagre(nodes: Node[], edges: Edge[], dir: 'TB' | 'LR', sep: { nodesep?: number; ranksep?: number } = {}): Record<string, Pos> {
  const g = new dagre.graphlib.Graph({ multigraph: false });
  g.setGraph({ rankdir: dir, nodesep: sep.nodesep ?? 36, ranksep: sep.ranksep ?? 56, marginx: 0, marginy: 0 });
  g.setDefaultEdgeLabel(() => ({}));
  // dagre lays siblings out in the reverse of the order it meets their edges, so
  // the edges go in sorted by node list order, last first: items side by side
  // then read in list order, which is how the barycentre pass steers them.
  const at = new Map(nodes.map((n, i) => [n.id, i]));
  const byList = [...edges].sort((p, q) => (at.get(p.to) ?? 0) - (at.get(q.to) ?? 0) || (at.get(p.from) ?? 0) - (at.get(q.from) ?? 0));
  for (const n of nodes) g.setNode(n.id, { width: n.w, height: n.h });
  for (const e of byList.reverse()) {
    if (e.from === e.to || !g.hasNode(e.from) || !g.hasNode(e.to)) continue;
    g.setEdge(e.from, e.to, { minlen: 1, weight: e.weight ?? 1, width: e.label ? e.label.length * 7 : 0, height: e.label ? 18 : 0 });
  }
  dagre.layout(g);
  const pos: Record<string, Pos> = {};
  for (const n of nodes) {
    const d = g.node(n.id);
    pos[n.id] = { x: d.x - n.w / 2, y: d.y - n.h / 2 };
  }
  return pos;
}

/**
 * A mind map with its branches on both sides of the centre: the root's
 * children go right or left, whichever side has fewer items so far, and each
 * side is a left-to-right tree (the left one mirrored). Null when the graph is
 * not one tree with at least three branches; the caller lays it out as usual.
 */
function twoSided(nodes: Node[], edges: Edge[], sep: { nodesep?: number; ranksep?: number }): Record<string, Pos> | null {
  if (nodes.some((n) => n.item.type === 'frame')) return null;
  const indeg = new Map<string, number>();
  const kids = new Map<string, string[]>();
  for (const e of edges) {
    indeg.set(e.to, (indeg.get(e.to) ?? 0) + 1);
    kids.set(e.from, [...(kids.get(e.from) ?? []), e.to]);
  }
  const roots = nodes.filter((n) => !indeg.get(n.id));
  if (roots.length !== 1 || [...indeg.values()].some((d) => d > 1)) return null;
  const root = roots[0];
  const branches = kids.get(root.id) ?? [];
  if (branches.length < 3) return null;
  const subtree = (id: string, acc = new Set<string>()): Set<string> => {
    if (acc.has(id)) return acc;
    acc.add(id);
    for (const k of kids.get(id) ?? []) subtree(k, acc);
    return acc;
  };
  const sideOf = new Map<string, 'right' | 'left'>();
  let right = 0;
  let left = 0;
  for (const b of branches) {
    const ids = subtree(b);
    const side = right <= left ? 'right' : 'left';
    for (const id of ids) sideOf.set(id, side);
    if (side === 'right') right += ids.size;
    else left += ids.size;
  }
  if (nodes.some((n) => n.id !== root.id && !sideOf.has(n.id))) return null;
  const half = (side: 'right' | 'left') => {
    const part = nodes.filter((n) => n.id === root.id || sideOf.get(n.id) === side);
    const ids = new Set(part.map((n) => n.id));
    return runDagre(part, edges.filter((e) => ids.has(e.from) && ids.has(e.to)), 'LR', sep);
  };
  const pos = half('right');
  const mirror = half('left');
  const rc = pos[root.id].x + root.w / 2;
  const lc = mirror[root.id].x + root.w / 2;
  const dy = pos[root.id].y - mirror[root.id].y;
  for (const n of nodes) {
    if (sideOf.get(n.id) !== 'left') continue;
    const m = mirror[n.id];
    pos[n.id] = { x: rc - (m.x + n.w / 2 - lc) - n.w / 2, y: m.y + dy };
  }
  return pos;
}

/** Stickies into `cols` columns, each placed under the last of its column. */
function pack(nodes: Node[], cols: number, gap = 16): Record<string, Pos> {
  const pos: Record<string, Pos> = {};
  const colH: number[] = Array(cols).fill(0);
  const colW = Math.max(...nodes.map((n) => n.w));
  nodes.forEach((n, i) => {
    const c = i % cols;
    pos[n.id] = { x: c * (colW + gap), y: colH[c] };
    colH[c] += n.h + gap;
  });
  return pos;
}

function row(nodes: Node[], dir: 'TB' | 'LR', gap = 24): Record<string, Pos> {
  const pos: Record<string, Pos> = {};
  let at = 0;
  for (const n of nodes) {
    pos[n.id] = dir === 'TB' ? { x: at, y: 0 } : { x: 0, y: at };
    at += (dir === 'TB' ? n.w : n.h) + gap;
  }
  return pos;
}

function bbox(nodes: Node[], pos: Record<string, Pos>) {
  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const n of nodes) {
    const p = pos[n.id];
    x0 = Math.min(x0, p.x);
    y0 = Math.min(y0, p.y);
    x1 = Math.max(x1, p.x + n.w);
    y1 = Math.max(y1, p.y + n.h);
  }
  return { x0, y0, x1, y1 };
}

interface Raw {
  box: Record<string, { x: number; y: number; w: number; h: number }>;
  rel: Record<string, Pos>;
}

/** One full layout, with each frame's children in `kidOrder` (board order when absent). */
function layoutOnce(
  items: BoardItem[],
  links: BoardLink[],
  dir: 'TB' | 'LR',
  sizes: Record<string, Node>,
  parentOf: Record<string, string>,
  kidOrder: Record<string, string[]>,
  mindmap = false,
): Raw {
  const top = (id: string) => parentOf[id] ?? id;
  const kidsOf = (frameId: string): Node[] => {
    const ids = kidOrder[frameId] ?? items.filter((i) => parentOf[i.id] === frameId).map((i) => i.id);
    return ids.map((id) => sizes[id]);
  };

  // Pass 1: inside each frame.
  const frameSize: Record<string, { w: number; h: number }> = {};
  const rel: Record<string, Pos> = {};
  for (const f of items.filter((i) => i.type === 'frame')) {
    const kids = kidsOf(f.id);
    const titleW = textWidth(f.text) * 1.1 + 40;
    if (!kids.length) {
      frameSize[f.id] = { w: Math.max(EMPTY_FRAME.w, titleW, f.w ?? 0), h: Math.max(EMPTY_FRAME.h, f.h ?? 0) };
      continue;
    }
    const free = kids.filter((k) => !pinned(k.item));
    const fixed = kids.filter((k) => pinned(k.item));
    let right = 0;
    let bottom = 0;
    // Children the user placed stay put; new ones go in a block below them.
    const below = fixed.length ? Math.max(0, ...fixed.map((k) => (k.item.y as number) + k.h + 16 - FRAME_TITLE)) : 0;
    if (free.length) {
      const ids = new Set(free.map((k) => k.id));
      const inner = links.filter((l) => ids.has(l.from) && ids.has(l.to));
      let pos: Record<string, Pos>;
      if (inner.length) pos = runDagre(free, inner, dir);
      else if (free.every((k) => k.item.type === 'sticky')) pos = pack(free, free.length > 12 ? 3 : free.length > 6 ? 2 : 1);
      else pos = row(free, dir);
      const bb = bbox(free, pos);
      for (const k of free) rel[k.id] = { x: pos[k.id].x - bb.x0 + FRAME_PAD, y: pos[k.id].y - bb.y0 + FRAME_TITLE + below };
      right = bb.x1 - bb.x0 + FRAME_PAD;
      bottom = bb.y1 - bb.y0 + FRAME_TITLE + below;
    }
    for (const k of fixed) {
      rel[k.id] = { x: k.item.x as number, y: k.item.y as number };
      right = Math.max(right, rel[k.id].x + k.w);
      bottom = Math.max(bottom, rel[k.id].y + k.h);
    }
    frameSize[f.id] = {
      w: Math.max(right + FRAME_PAD, titleW, f.w ?? 0),
      h: Math.max(bottom + FRAME_PAD, f.h ?? 0),
    };
  }

  // Pass 2: the top level, frames as sized nodes.
  const nodeFor = (i: BoardItem): Node => (i.type === 'frame' ? { ...sizes[i.id], ...frameSize[i.id] } : sizes[i.id]);
  const topNodes = items.filter((i) => !parentOf[i.id]).map(nodeFor);
  const free = topNodes.filter((n) => !pinned(n.item));
  const weights = new Map<string, number>();
  for (const l of links) {
    const a = top(l.from);
    const z = top(l.to);
    if (a === z || !sizes[l.from] || !sizes[l.to]) continue;
    const k = `${a}\u0000${z}`;
    weights.set(k, (weights.get(k) ?? 0) + 1);
  }
  const freeIds = new Set(free.map((n) => n.id));
  const edges: Edge[] = [...weights]
    .map(([k, weight]) => {
      const [from, to] = k.split('\u0000');
      return { from, to, weight };
    })
    .filter((e) => freeIds.has(e.from) && freeIds.has(e.to));
  const linked = new Set(edges.flatMap((e) => [e.from, e.to]));
  const loose = free.filter((n) => !linked.has(n.id) && n.item.type !== 'frame');
  const looseFrames = free.filter((n) => !linked.has(n.id) && n.item.type === 'frame');
  const graphNodes = free.filter((n) => linked.has(n.id));
  // Labelled wires between two top-level nodes share one gap, whichever way
  // they run: give the gap room for their labels to sit one above the other
  // (see routeLinks).
  const labelled = new Map<string, number>();
  for (const l of links) {
    if (!l.label) continue;
    const k = [top(l.from), top(l.to)].sort().join('\u0000');
    labelled.set(k, (labelled.get(k) ?? 0) + 1);
  }
  let busiest = 0;
  for (const [k, n] of labelled) {
    const [a, z] = k.split('\u0000');
    if (a !== z) busiest = Math.max(busiest, n);
  }
  const ranksep = Math.max(70, 34 + LABEL_ROW * busiest);
  const sep = { ranksep, nodesep: 44 };
  const pos: Record<string, Pos> = graphNodes.length
    ? ((mindmap && dir === 'LR' ? twoSided(graphNodes, edges, sep) : null) ?? runDagre(graphNodes, edges, dir, sep))
    : {};

  if (looseFrames.length) {
    // Retro columns, theme clusters: side by side, tops aligned, wrapping after 4.
    const bb = graphNodes.length ? bbox(graphNodes, pos) : { x0: 0, y0: 0, x1: 0, y1: -60 };
    let x = 0;
    let y = 0;
    let rowH = 0;
    looseFrames.forEach((n, i) => {
      if (i && i % 4 === 0) {
        x = 0;
        y += rowH + 40;
        rowH = 0;
      }
      pos[n.id] = graphNodes.length ? { x: bb.x0 + x, y: bb.y1 + 60 + y } : { x, y };
      x += n.w + 32;
      rowH = Math.max(rowH, n.h);
    });
    graphNodes.push(...looseFrames);
  }
  if (loose.length) {
    // Brainstorm stickies and the like: a grid below (TB) or beside (LR) the graph.
    const cols = Math.min(6, Math.ceil(Math.sqrt(loose.length * 1.6)));
    const lp = pack(loose, cols, 18);
    const bb = graphNodes.length ? bbox(graphNodes, pos) : { x0: 0, y0: 0, x1: 0, y1: -60 };
    for (const n of loose) {
      pos[n.id] = dir === 'TB' ? { x: bb.x0 + lp[n.id].x, y: bb.y1 + 60 + lp[n.id].y } : { x: bb.x1 + 60 + lp[n.id].x, y: bb.y0 + lp[n.id].y };
    }
  }
  for (const n of topNodes) {
    if (pinned(n.item)) pos[n.id] = { x: n.item.x as number, y: n.item.y as number };
  }
  if (free.length && free.length < topNodes.length) placeAmongPinned(free, topNodes, links, top, pos, dir);

  const box: Raw['box'] = {};
  for (const n of topNodes) {
    box[n.id] = { x: pos[n.id].x, y: pos[n.id].y, w: n.w, h: n.h };
    if (n.item.type !== 'frame') continue;
    for (const k of kidsOf(n.id)) {
      const r = rel[k.id];
      if (r) box[k.id] = { x: pos[n.id].x + r.x, y: pos[n.id].y + r.y, w: k.w, h: k.h };
    }
  }
  return { box, rel };
}

/**
 * A board the user arranged, with new top-level items the model added since:
 * each goes beyond the first item it links to (below it in TB, right of it in
 * LR), or under everything when it links to nothing placed, then steps
 * sideways until it overlaps nothing.
 */
function placeAmongPinned(
  free: Node[],
  topNodes: Node[],
  links: BoardLink[],
  top: (id: string) => string,
  pos: Record<string, Pos>,
  dir: 'TB' | 'LR',
): void {
  const GAP = 60;
  const STEP = 24;
  const placed = new Map<string, { x: number; y: number; w: number; h: number }>();
  for (const n of topNodes) if (pinned(n.item)) placed.set(n.id, { ...pos[n.id], w: n.w, h: n.h });
  const overlaps = (r: { x: number; y: number; w: number; h: number }) =>
    [...placed.values()].some((b) => r.x < b.x + b.w + STEP && b.x < r.x + r.w + STEP && r.y < b.y + b.h + STEP && b.y < r.y + r.h + STEP);
  for (const n of free) {
    let anchor: { x: number; y: number; w: number; h: number } | undefined;
    for (const l of links) {
      const other = top(l.from) === n.id ? top(l.to) : top(l.to) === n.id ? top(l.from) : null;
      if (other && other !== n.id && placed.has(other)) {
        anchor = placed.get(other);
        break;
      }
    }
    let at: Pos;
    const frames = topNodes.filter((t) => t.item.type === 'frame' && placed.has(t.id)).map((t) => placed.get(t.id)!);
    if (anchor) at = dir === 'TB' ? { x: anchor.x, y: anchor.y + anchor.h + GAP } : { x: anchor.x + anchor.w + GAP, y: anchor.y };
    else if (n.item.type === 'frame' && frames.length) {
      // Frames side by side are columns (a retro, a kanban): a new one is the next column.
      const last = frames.reduce((a, b) => (b.x + b.w > a.x + a.w ? b : a));
      at = { x: last.x + last.w + GAP / 2, y: Math.min(...frames.map((f) => f.y)) };
    } else {
      const all = [...placed.values()];
      at = { x: Math.min(...all.map((b) => b.x)), y: Math.max(...all.map((b) => b.y + b.h)) + GAP };
    }
    const r = { ...at, w: n.w, h: n.h };
    for (let tries = 0; tries < 400 && overlaps(r); tries++) {
      if (dir === 'TB' || !anchor) r.x += n.w / 2 + STEP;
      else r.y += n.h / 2 + STEP;
    }
    pos[n.id] = { x: r.x, y: r.y };
    placed.set(n.id, r);
  }
}

const centre = (b: { x: number; y: number; w: number; h: number }, dir: 'TB' | 'LR') => (dir === 'TB' ? b.x + b.w / 2 : b.y + b.h / 2);

/** Total cross-axis distance between the two ends of every link that leaves a frame. */
function crossCost(links: BoardLink[], parentOf: Record<string, string>, raw: Raw, dir: 'TB' | 'LR'): number {
  let sum = 0;
  for (const l of links) {
    const a = raw.box[l.from];
    const z = raw.box[l.to];
    if (!a || !z || (parentOf[l.from] ?? l.from) === (parentOf[l.to] ?? l.to)) continue;
    sum += Math.abs(centre(a, dir) - centre(z, dir));
  }
  return sum;
}

/** Children of each frame sorted by the barycentre of their neighbours outside it; the rest keep their place. */
function barycentreOrder(items: BoardItem[], links: BoardLink[], parentOf: Record<string, string>, raw: Raw, dir: 'TB' | 'LR'): Record<string, string[]> {
  const order: Record<string, string[]> = {};
  for (const f of items.filter((i) => i.type === 'frame')) {
    const kids = items.filter((i) => parentOf[i.id] === f.id && !pinned(i)).map((i) => i.id);
    if (kids.length < 2) continue;
    const key = new Map<string, number>();
    for (const id of kids) {
      const outside: number[] = [];
      for (const l of links) {
        const other = l.from === id ? l.to : l.to === id ? l.from : null;
        if (other === null || other === id || parentOf[other] === f.id || !raw.box[other]) continue;
        outside.push(centre(raw.box[other], dir));
      }
      key.set(id, outside.length ? outside.reduce((a, b) => a + b, 0) / outside.length : centre(raw.box[id], dir));
    }
    const index = new Map(kids.map((id, i) => [id, i]));
    const sorted = [...kids].sort((a, b) => (key.get(a)! - key.get(b)!) || (index.get(a)! - index.get(b)!));
    // Pinned children keep their own slots in the list; they are not laid out anyway.
    order[f.id] = [...sorted, ...items.filter((i) => parentOf[i.id] === f.id && pinned(i)).map((i) => i.id)];
  }
  return order;
}

// ---- Link routing -------------------------------------------------------

interface B {
  x: number;
  y: number;
  w: number;
  h: number;
}

function sidesFor(a: B, z: B, dir: 'TB' | 'LR'): [Side, Side] {
  const below = a.y + a.h <= z.y;
  const above = z.y + z.h <= a.y;
  const right = a.x + a.w <= z.x;
  const left = z.x + z.w <= a.x;
  const vertical: [Side, Side] | null = below ? ['bottom', 'top'] : above ? ['top', 'bottom'] : null;
  const horizontal: [Side, Side] | null = right ? ['right', 'left'] : left ? ['left', 'right'] : null;
  if (dir === 'TB') return vertical ?? horizontal ?? ['bottom', 'top'];
  return horizontal ?? vertical ?? ['right', 'left'];
}

const edgeCoord = (b: B, s: Side) => (s === 'bottom' ? b.y + b.h : s === 'top' ? b.y : s === 'right' ? b.x + b.w : b.x);
const alongCentre = (b: B, s: Side) => (s === 'top' || s === 'bottom' ? b.x + b.w / 2 : b.y + b.h / 2);

/** Room one edge label needs across the gap it sits in, in canvas units. */
const LABEL_ROW = 26;

/**
 * Where a wire may bend: between the two ends, but outside any frame it leaves
 * or enters (a bend inside a frame runs across its title and its other items).
 * Returned as the [from, to] coordinates along the wire's main axis.
 */
function clearBand(l: LaidOutLink, box: Record<string, B>, parentOf: Record<string, string>): [number, number] {
  const from = parentOf[l.link.from];
  const to = parentOf[l.link.to];
  const outer = from !== to;
  const a = outer && from && box[from] ? box[from] : box[l.link.from];
  const z = outer && to && box[to] ? box[to] : box[l.link.to];
  return [edgeCoord(a, l.sourceSide), edgeCoord(z, l.targetSide)];
}

function routeLinks(links: BoardLink[], box: Record<string, B>, dir: 'TB' | 'LR', parentOf: Record<string, string>): LaidOutLink[] {
  const out = links
    .filter((l) => box[l.from] && box[l.to])
    .map((link) => {
      const [sourceSide, targetSide] = sidesFor(box[link.from], box[link.to], dir);
      return { id: link.id, link, sourceSide, targetSide, stepPosition: 0.5 };
    });
  // Edges that cross the same gap of the board share it, whichever way they
  // run: each gets its own row for its bend, evenly spaced across the gap, so
  // neither the wires nor their labels pile up. Within a gap, edges that go
  // the same way bend in the order that keeps them from crossing; edges
  // running back the other way take the rows after them. A bend is kept in
  // the clear band between the frames the wire leaves and enters.
  const groups = new Map<string, { l: LaidOutLink; band: [number, number] }[]>();
  for (const l of out) {
    const band = clearBand(l, box, parentOf);
    const axis = l.sourceSide === 'top' || l.sourceSide === 'bottom' ? 'y' : 'x';
    const [lo, hi] = band[0] <= band[1] ? band : [band[1], band[0]];
    const key = [axis, Math.round(lo / 16), Math.round(hi / 16)].join('|');
    groups.set(key, [...(groups.get(key) ?? []), { l, band }]);
  }
  for (const group of groups.values()) {
    const info = group.map(({ l, band }) => {
      const s = alongCentre(box[l.link.from], l.sourceSide);
      const t = alongCentre(box[l.link.to], l.targetSide);
      return { l, band, s, d: Math.sign(Math.round(t - s)), back: band[1] < band[0] ? 1 : 0 };
    });
    // Leftward first (earliest bend: the leftmost source), then straight, then rightward (the rightmost source first).
    const rank = (d: number) => (d < 0 ? 0 : d === 0 ? 1 : 2);
    info.sort(
      (p, q) =>
        p.back - q.back || rank(p.d) - rank(q.d) || (p.d > 0 ? q.s - p.s : p.s - q.s) || (p.l.id < q.l.id ? -1 : 1),
    );
    info.forEach((p, i) => {
      const share = (i + 1) / (info.length + 1);
      const start = edgeCoord(box[p.l.link.from], p.l.sourceSide);
      const end = edgeCoord(box[p.l.link.to], p.l.targetSide);
      const lo = Math.min(p.band[0], p.band[1]);
      const hi = Math.max(p.band[0], p.band[1]);
      const at = lo + share * (hi - lo);
      const step = end === start ? 0.5 : (at - start) / (end - start);
      p.l.stepPosition = Math.round(Math.min(1, Math.max(0, step)) * 1000) / 1000;
    });
  }
  return out;
}

// ---- Entry point --------------------------------------------------------

export function layoutBoard(board: Board): LaidOutBoard {
  const dir: 'TB' | 'LR' = board.direction === 'LR' ? 'LR' : 'TB';
  const items = (board.items ?? []).filter((i, n, all) => all.findIndex((o) => o.id === i.id) === n);
  const links = board.links ?? [];
  const byItem = new Map(items.map((i) => [i.id, i]));
  const parentOf: Record<string, string> = {};
  for (const i of items) {
    if (i.type !== 'frame' && i.parent && byItem.get(i.parent)?.type === 'frame') parentOf[i.id] = i.parent;
  }
  const sizes: Record<string, Node> = {};
  for (const i of items) {
    if (i.type === 'frame') sizes[i.id] = { id: i.id, w: 0, h: 0, item: i, lines: wrapText(i.text, 400) };
    else {
      const s = itemSize(i);
      sizes[i.id] = { id: i.id, item: i, lines: s.lines, w: i.w && i.w > 0 ? i.w : s.w, h: i.h && i.h > 0 ? i.h : s.h };
    }
  }

  let raw = layoutOnce(items, links, dir, sizes, parentOf, {}, board.template === 'mindmap');
  if (items.some((i) => i.type === 'frame')) {
    const order = barycentreOrder(items, links, parentOf, raw, dir);
    if (Object.keys(order).length) {
      const second = layoutOnce(items, links, dir, sizes, parentOf, order);
      if (crossCost(links, parentOf, second, dir) < crossCost(links, parentOf, raw, dir)) raw = second;
    }
  }

  const laid: LaidOutItem[] = items.map((i) => {
    const b = raw.box[i.id];
    const p = parentOf[i.id] ?? null;
    const r = raw.rel[i.id];
    return {
      id: i.id,
      item: i,
      x: b.x,
      y: b.y,
      w: b.w,
      h: b.h,
      parent: p,
      relX: p && r ? r.x : b.x,
      relY: p && r ? r.y : b.y,
      lines: sizes[i.id].lines,
    };
  });
  laid.sort((a, b) => (a.item.type === 'frame' ? 0 : 1) - (b.item.type === 'frame' ? 0 : 1));
  const byId: Record<string, LaidOutItem> = {};
  for (const l of laid) byId[l.id] = l;

  let x0 = Infinity;
  let y0 = Infinity;
  let x1 = -Infinity;
  let y1 = -Infinity;
  for (const l of laid) {
    x0 = Math.min(x0, l.x);
    y0 = Math.min(y0, l.y);
    x1 = Math.max(x1, l.x + l.w);
    y1 = Math.max(y1, l.y + l.h);
  }
  const bounds = laid.length ? { x: x0, y: y0, w: x1 - x0, h: y1 - y0 } : { x: 0, y: 0, w: 0, h: 0 };
  return { items: laid, byId, links: routeLinks(links, raw.box, dir, parentOf), bounds };
}
