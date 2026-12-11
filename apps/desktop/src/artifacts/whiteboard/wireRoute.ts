/// Wires that go around cards instead of behind them.
///
/// A wire is first drawn as React Flow's smoothstep. When that path would cross
/// a card, `routeAround` finds an orthogonal path on a sparse grid built from
/// the cards' edges (inflated by a margin) and the gaps between them, with a
/// cost per bend so the route stays simple. Pure: board coordinates in, points
/// out. Frames are not obstacles; wires cross their borders.

import { Position, getSmoothStepPath } from '@xyflow/react';
import type { Side } from './boardLayout';

export interface Pt {
  x: number;
  y: number;
}
export interface Rect {
  x: number;
  y: number;
  w: number;
  h: number;
}

/** Room kept between a routed wire and any card. */
const MARGIN = 14;
/** The margin when cards sit closer together than that. */
const TIGHT = 5;
/** How far a wire runs straight out of its card before it may turn. */
export const STUB = 22;
/** What a bend costs, in canvas units of length. */
const BEND = 60;
/** Only cards near the two ends take part; past this many, keep the plain wire. */
const MAX_OBSTACLES = 80;
const REACH = 240;

const DIRS: Record<Side, Pt> = {
  top: { x: 0, y: -1 },
  bottom: { x: 0, y: 1 },
  left: { x: -1, y: 0 },
  right: { x: 1, y: 0 },
};

const inside = (p: Pt, r: Rect, pad: number) =>
  p.x > r.x - pad &&
  p.x < r.x + r.w + pad &&
  p.y > r.y - pad &&
  p.y < r.y + r.h + pad;

/** Whether an axis-aligned (or any) segment passes through the rectangle's interior grown by `pad`. */
export function segmentHits(a: Pt, b: Pt, r: Rect, pad = 0): boolean {
  const x0 = r.x - pad;
  const x1 = r.x + r.w + pad;
  const y0 = r.y - pad;
  const y1 = r.y + r.h + pad;
  // Liang–Barsky clip against the open rectangle.
  let t0 = 0;
  let t1 = 1;
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const edges: [number, number][] = [
    [-dx, a.x - x0],
    [dx, x1 - a.x],
    [-dy, a.y - y0],
    [dy, y1 - a.y],
  ];
  for (const [p, q] of edges) {
    if (p === 0) {
      if (q <= 0) return false;
      continue;
    }
    const t = q / p;
    if (p < 0) {
      if (t > t1) return false;
      if (t > t0) t0 = t;
    } else {
      if (t < t0) return false;
      if (t < t1) t1 = t;
    }
  }
  return t1 - t0 > 1e-6;
}

/** The corner points of an SVG path made of M/L/Q commands (what smoothstep draws), in order. */
export function polylineOf(d: string): Pt[] {
  const nums = d.match(/-?\d*\.?\d+(?:e-?\d+)?/gi)?.map(Number) ?? [];
  const pts: Pt[] = [];
  for (let i = 0; i + 1 < nums.length; i += 2)
    pts.push({ x: nums[i], y: nums[i + 1] });
  return pts;
}

/** Whether the polyline crosses any obstacle. */
export function pathHits(
  points: readonly Pt[],
  obstacles: readonly Rect[],
  pad = 2,
): boolean {
  for (let i = 1; i < points.length; i++)
    for (const r of obstacles)
      if (segmentHits(points[i - 1], points[i], r, pad)) return true;
  return false;
}

/** Collinear and repeated points dropped. */
function simplify(points: Pt[]): Pt[] {
  const out: Pt[] = [];
  for (const p of points) {
    const last = out[out.length - 1];
    if (last && Math.abs(last.x - p.x) < 0.01 && Math.abs(last.y - p.y) < 0.01)
      continue;
    if (out.length >= 2) {
      const a = out[out.length - 2];
      const b = out[out.length - 1];
      if (
        (Math.abs(a.x - b.x) < 0.01 && Math.abs(b.x - p.x) < 0.01) ||
        (Math.abs(a.y - b.y) < 0.01 && Math.abs(b.y - p.y) < 0.01)
      ) {
        out[out.length - 1] = p;
        continue;
      }
    }
    out.push(p);
  }
  return out;
}

/** A tiny binary heap on cost. */
class Heap {
  private a: { k: number; v: number }[] = [];
  get size() {
    return this.a.length;
  }
  push(k: number, v: number) {
    const a = this.a;
    a.push({ k, v });
    let i = a.length - 1;
    while (i > 0) {
      const p = (i - 1) >> 1;
      if (a[p].k <= a[i].k) break;
      [a[p], a[i]] = [a[i], a[p]];
      i = p;
    }
  }
  pop(): { k: number; v: number } {
    const a = this.a;
    const top = a[0];
    const last = a.pop()!;
    if (a.length) {
      a[0] = last;
      let i = 0;
      for (;;) {
        const l = 2 * i + 1;
        const r = l + 1;
        let m = i;
        if (l < a.length && a[l].k < a[m].k) m = l;
        if (r < a.length && a[r].k < a[m].k) m = r;
        if (m === i) break;
        [a[m], a[i]] = [a[i], a[m]];
        i = m;
      }
    }
    return top;
  }
}

function coords(values: number[], MARGIN: number): number[] {
  const sorted = [
    ...new Set(values.map((v) => Math.round(v * 100) / 100)),
  ].sort((a, b) => a - b);
  const out: number[] = [];
  for (let i = 0; i < sorted.length; i++) {
    out.push(sorted[i]);
    if (i + 1 < sorted.length && sorted[i + 1] - sorted[i] > 2 * MARGIN)
      out.push((sorted[i] + sorted[i + 1]) / 2);
  }
  return out;
}

/**
 * An orthogonal route from `s` (leaving its card by `sSide`) to `t` (entering
 * by `tSide`) that keeps `MARGIN` clear of every obstacle, or null when there
 * is none worth drawing (the caller keeps the plain wire).
 */
export function routeAround(
  s: Pt,
  sSide: Side,
  t: Pt,
  tSide: Side,
  all: readonly Rect[],
): Pt[] | null {
  // Cards packed closer than the usual margin leave no room at the ends: try
  // again hugging them more tightly before giving up.
  return route(s, sSide, t, tSide, all, MARGIN) ?? route(s, sSide, t, tSide, all, TIGHT);
}

function route(
  s: Pt,
  sSide: Side,
  t: Pt,
  tSide: Side,
  all: readonly Rect[],
  MARGIN: number,
): Pt[] | null {
  const lo = { x: Math.min(s.x, t.x) - REACH, y: Math.min(s.y, t.y) - REACH };
  const hi = { x: Math.max(s.x, t.x) + REACH, y: Math.max(s.y, t.y) + REACH };
  const obstacles = all.filter(
    (r) => r.x < hi.x && r.x + r.w > lo.x && r.y < hi.y && r.y + r.h > lo.y,
  );
  if (obstacles.length > MAX_OBSTACLES) return null;
  const sd = DIRS[sSide];
  const td = DIRS[tSide];
  const s1 = { x: s.x + sd.x * STUB, y: s.y + sd.y * STUB };
  const t1 = { x: t.x + td.x * STUB, y: t.y + td.y * STUB };
  if (
    obstacles.some(
      (r) => inside(s1, r, MARGIN - 1) || inside(t1, r, MARGIN - 1),
    )
  )
    return null;

  const xs = coords([
    s1.x,
    t1.x,
    lo.x,
    hi.x,
    ...obstacles.flatMap((r) => [r.x - MARGIN, r.x + r.w + MARGIN]),
  ], MARGIN);
  const ys = coords([
    s1.y,
    t1.y,
    lo.y,
    hi.y,
    ...obstacles.flatMap((r) => [r.y - MARGIN, r.y + r.h + MARGIN]),
  ], MARGIN);
  const W = xs.length;
  const H = ys.length;
  const at = (p: Pt): number => {
    const i = xs.indexOf(Math.round(p.x * 100) / 100);
    const j = ys.indexOf(Math.round(p.y * 100) / 100);
    return i < 0 || j < 0 ? -1 : j * W + i;
  };
  const blocked = (x: number, y: number) =>
    obstacles.some((r) => inside({ x, y }, r, MARGIN - 0.5));
  const free = new Uint8Array(W * H);
  for (let j = 0; j < H; j++)
    for (let i = 0; i < W; i++) free[j * W + i] = blocked(xs[i], ys[j]) ? 0 : 1;

  const start = at(s1);
  const goal = at(t1);
  if (start < 0 || goal < 0) return null;
  // State: cell * 4 + direction (0 right, 1 down, 2 left, 3 up).
  const STEP = [
    [1, 0],
    [0, 1],
    [-1, 0],
    [0, -1],
  ];
  const dirOf = (d: Pt) => (d.x > 0 ? 0 : d.y > 0 ? 1 : d.x < 0 ? 2 : 3);
  const startDir = dirOf(sd);
  const endDir = dirOf({ x: -td.x, y: -td.y });
  const cost = new Float64Array(W * H * 4).fill(Infinity);
  const prev = new Int32Array(W * H * 4).fill(-1);
  const heap = new Heap();
  const h = (cell: number) =>
    Math.abs(xs[cell % W] - t1.x) + Math.abs(ys[Math.floor(cell / W)] - t1.y);
  const s0 = start * 4 + startDir;
  cost[s0] = 0;
  heap.push(h(start), s0);
  let found = -1;
  let expanded = 0;
  while (heap.size) {
    const { v } = heap.pop();
    const cell = v >> 2;
    const dir = v & 3;
    if (cell === goal) {
      found = v;
      break;
    }
    if (++expanded > 40000) return null;
    const ci = cell % W;
    const cj = Math.floor(cell / W);
    for (let nd = 0; nd < 4; nd++) {
      if (nd === (dir + 2) % 4) continue;
      const ni = ci + STEP[nd][0];
      const nj = cj + STEP[nd][1];
      if (ni < 0 || nj < 0 || ni >= W || nj >= H) continue;
      const next = nj * W + ni;
      if (!free[next]) continue;
      const mid = { x: (xs[ci] + xs[ni]) / 2, y: (ys[cj] + ys[nj]) / 2 };
      if (blocked(mid.x, mid.y)) continue;
      const len = Math.abs(xs[ni] - xs[ci]) + Math.abs(ys[nj] - ys[cj]);
      let c = cost[v] + len + (nd === dir ? 0 : BEND);
      if (next === goal && nd !== endDir) c += BEND;
      const key = next * 4 + nd;
      if (c < cost[key]) {
        cost[key] = c;
        prev[key] = v;
        heap.push(c + h(next), key);
      }
    }
  }
  if (found < 0) return null;
  const cells: Pt[] = [];
  for (let v = found; v >= 0; v = prev[v]) {
    const cell = v >> 2;
    cells.push({ x: xs[cell % W], y: ys[Math.floor(cell / W)] });
  }
  cells.reverse();
  return simplify([s, ...cells, t]);
}

/** An SVG path through orthogonal points with rounded bends, and where its label goes: the middle of its longest run. */
export function roundedPath(
  points: readonly Pt[],
  radius: number,
): { d: string; label: Pt } {
  let d = `M ${points[0].x} ${points[0].y}`;
  for (let i = 1; i < points.length - 1; i++) {
    const a = points[i - 1];
    const b = points[i];
    const c = points[i + 1];
    const r = Math.min(
      radius,
      Math.hypot(b.x - a.x, b.y - a.y) / 2,
      Math.hypot(c.x - b.x, c.y - b.y) / 2,
    );
    const inA = {
      x: b.x - Math.sign(b.x - a.x) * r,
      y: b.y - Math.sign(b.y - a.y) * r,
    };
    const outC = {
      x: b.x + Math.sign(c.x - b.x) * r,
      y: b.y + Math.sign(c.y - b.y) * r,
    };
    d += ` L ${inA.x} ${inA.y} Q ${b.x} ${b.y} ${outC.x} ${outC.y}`;
  }
  const end = points[points.length - 1];
  d += ` L ${end.x} ${end.y}`;
  let best = 0;
  let label = points[0];
  for (let i = 1; i < points.length; i++) {
    const len = Math.hypot(
      points[i].x - points[i - 1].x,
      points[i].y - points[i - 1].y,
    );
    if (len > best) {
      best = len;
      label = {
        x: (points[i].x + points[i - 1].x) / 2,
        y: (points[i].y + points[i - 1].y) / 2,
      };
    }
  }
  return { d, label };
}

/** Radius of a wire's bends, in canvas units. */
export const CORNER = 12;

const POSITION: Record<Side, Position> = { top: Position.Top, bottom: Position.Bottom, left: Position.Left, right: Position.Right };

/**
 * A wire from one card's side to another's: the smoothstep the layout planned
 * (`stepPosition` sets where it bends), or the way around when that would run
 * behind one of `cards` (the two ends' own cards left out). The canvas and the
 * SVG export both draw this.
 */
export function wirePath(
  s: Pt,
  sSide: Side,
  t: Pt,
  tSide: Side,
  stepPosition: number,
  cards: readonly Rect[],
): { d: string; label: Pt } {
  const [plain, lx, ly] = getSmoothStepPath({
    sourceX: s.x,
    sourceY: s.y,
    targetX: t.x,
    targetY: t.y,
    sourcePosition: POSITION[sSide],
    targetPosition: POSITION[tSide],
    borderRadius: CORNER,
    offset: STUB,
    stepPosition,
  });
  if (cards.length && pathHits(polylineOf(plain), cards)) {
    const route = routeAround(s, sSide, t, tSide, cards);
    if (route) return roundedPath(route, CORNER);
  }
  return { d: plain, label: { x: lx, y: ly } };
}
