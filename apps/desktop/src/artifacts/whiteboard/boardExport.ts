/// A board as a file: an SVG drawn from the laid-out board (the same shapes,
/// wires and colours as the canvas, colours resolved from the theme so the
/// file stands alone), a PNG rasterised from that SVG, and Mermaid flowchart
/// text. JSON is written by Rust from the stored board.

import { layoutBoard, wrapText, type LaidOutBoard, type LaidOutItem, type Side } from './boardLayout';
import { polylineOf, wirePath, type Pt, type Rect } from './wireRoute';
import { ITEM_COLORS, type Board, type BoardItem, type ItemColor } from './types';

export interface Swatch {
  fill: string;
  line: string;
  ink: string;
}

/** Concrete colours and the font of the theme a board is exported in. */
export interface Palette {
  bg: string;
  ink: string;
  ink2: string;
  ink3: string;
  font: string;
  colors: Record<ItemColor, Swatch>;
}

/** Room around the board in an export. */
const PAD = 32;
const FONT = 14;
const LEADING = 1.35;
const LABEL_FONT = 12;
const RADIUS = { xs: 5, lg: 16 };

const DARK_FALLBACK: Palette = {
  bg: '#16171a',
  ink: '#ececec',
  ink2: '#b4b4b4',
  ink3: '#8a8a8a',
  font: 'system-ui, sans-serif',
  colors: Object.fromEntries(ITEM_COLORS.map((c) => [c, { fill: '#2a2c31', line: '#4a4d55', ink: '#ececec' }])) as Record<ItemColor, Swatch>,
};

// ---- Colours --------------------------------------------------------------

/** A CSS colour (hex, rgb(), color-mix(), …) as the canvas normalises it: #rrggbb or rgba(). */
function normalise(value: string, ctx: CanvasRenderingContext2D | null, fallback: string): string {
  const v = value.trim();
  if (!v || !ctx) return v || fallback;
  ctx.fillStyle = '#010203';
  ctx.fillStyle = v;
  const out = String(ctx.fillStyle);
  // An unparsable value leaves the sentinel in place.
  return out === '#010203' && v.toLowerCase() !== '#010203' ? fallback : out;
}

function rgba(c: string): [number, number, number, number] {
  const hex = /^#([0-9a-f]{6})$/i.exec(c);
  if (hex) {
    const n = parseInt(hex[1], 16);
    return [(n >> 16) & 255, (n >> 8) & 255, n & 255, 1];
  }
  const m = /^rgba?\(([^)]+)\)$/i.exec(c);
  if (m) {
    const [r, g, b, a = '1'] = m[1].split(',').map((s) => s.trim());
    return [Number(r), Number(g), Number(b), Number(a)];
  }
  return [128, 128, 128, 1];
}

/** `a` at `share` over `b`, both opaque-ised: what color-mix(in srgb, a share, b) draws. */
export function mix(a: string, share: number, b: string): string {
  const [ar, ag, ab, aa] = rgba(a);
  const [br, bg, bb] = rgba(b);
  const s = share * aa;
  const ch = (x: number, y: number) => Math.round(x * s + y * (1 - s));
  return `#${[ch(ar, br), ch(ag, bg), ch(ab, bb)].map((n) => n.toString(16).padStart(2, '0')).join('')}`;
}

/** The current theme's colours and UI font, read from the page. */
export function readPalette(root: Element = document.documentElement): Palette {
  const css = getComputedStyle(root);
  const ctx = typeof document !== 'undefined' ? document.createElement('canvas').getContext('2d') : null;
  const get = (name: string, fallback: string) => normalise(css.getPropertyValue(name), ctx, fallback);
  const bg = get('--bg', DARK_FALLBACK.bg);
  const colors = {} as Record<ItemColor, Swatch>;
  for (const c of ITEM_COLORS) {
    colors[c] = {
      fill: get(`--wb-${c}-fill`, DARK_FALLBACK.colors[c].fill),
      line: get(`--wb-${c}-line`, DARK_FALLBACK.colors[c].line),
      ink: get(`--wb-${c}-ink`, DARK_FALLBACK.colors[c].ink),
    };
  }
  return {
    bg,
    ink: get('--ink', DARK_FALLBACK.ink),
    ink2: get('--ink-2', DARK_FALLBACK.ink2),
    ink3: get('--ink-3', DARK_FALLBACK.ink3),
    font: css.getPropertyValue('--font-ui').trim() || DARK_FALLBACK.font,
    colors,
  };
}

// ---- SVG ------------------------------------------------------------------

const esc = (s: string) => s.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
const n = (v: number) => String(Math.round(v * 100) / 100);

const swatchOf = (item: BoardItem, p: Palette) => p.colors[item.color ?? (item.type === 'sticky' ? 'yellow' : 'gray')];

/** Where a wire meets a card: the middle of that side, as the canvas's handles sit. */
export function sidePoint(r: Rect, side: Side): Pt {
  switch (side) {
    case 'top':
      return { x: r.x + r.w / 2, y: r.y };
    case 'bottom':
      return { x: r.x + r.w / 2, y: r.y + r.h };
    case 'left':
      return { x: r.x, y: r.y + r.h / 2 };
    default:
      return { x: r.x + r.w, y: r.y + r.h / 2 };
  }
}

/** The words of a card, wrapped to the box and cut to the lines that fit. */
function textBlock(l: LaidOutItem, color: string): string {
  const { item, x, y, w, h } = l;
  const line = FONT * LEADING;
  let inset = { x: 14, y: 12 };
  let anchor: 'middle' | 'start' = 'middle';
  let top = false;
  if (item.type === 'diamond') inset = { x: w * 0.22, y: h * 0.12 };
  else if (item.type === 'ellipse') inset = { x: 18, y: 8 };
  else if (item.type === 'cylinder') inset = { x: 14, y: 26 };
  else if (item.type === 'sticky') {
    inset = { x: 16, y: 16 };
    anchor = 'start';
    top = true;
  } else if (item.type === 'text') inset = { x: 4, y: 4 };
  const inner = { w: Math.max(20, w - 2 * inset.x), h: Math.max(line, h - 2 * inset.y) };
  let lines = wrapText(item.text, inner.w);
  const fit = Math.max(1, Math.floor(inner.h / line));
  if (lines.length > fit) lines = [...lines.slice(0, fit - 1), `${lines[fit - 1].replace(/.$/, '')}…`];
  const blockH = lines.length * line;
  const firstBaseline = (top ? y + inset.y : y + inset.y + (inner.h - blockH) / 2) + (line - FONT) / 2 + FONT * 0.8;
  const tx = anchor === 'middle' ? x + w / 2 : x + inset.x;
  const spans = lines.map((t, i) => `<tspan x="${n(tx)}" y="${n(firstBaseline + i * line)}">${esc(t)}</tspan>`).join('');
  return `<text font-size="${FONT}" fill="${color}" text-anchor="${anchor}">${spans}</text>`;
}

function shape(l: LaidOutItem, p: Palette): string {
  const { item, x, y, w, h } = l;
  const s = swatchOf(item, p);
  const stroke = `fill="${s.fill}" stroke="${s.line}" stroke-width="1.5"`;
  switch (item.type) {
    case 'text':
      return textBlock(l, p.ink);
    case 'sticky':
      return `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" rx="${RADIUS.xs}" fill="${s.fill}"/>${textBlock(l, s.ink)}`;
    case 'diamond':
      return `<polygon points="${n(x + w / 2)},${n(y + 1)} ${n(x + w - 1)},${n(y + h / 2)} ${n(x + w / 2)},${n(y + h - 1)} ${n(x + 1)},${n(y + h / 2)}" ${stroke}/>${textBlock(l, s.ink)}`;
    case 'ellipse':
      return `<ellipse cx="${n(x + w / 2)}" cy="${n(y + h / 2)}" rx="${n(w / 2)}" ry="${n(h / 2)}" ${stroke}/>${textBlock(l, s.ink)}`;
    case 'cylinder': {
      const cap = 9;
      const rx = w / 2 - 1;
      const body = `<path d="M${n(x + 1)},${n(y + cap + 1)} v${n(h - 2 * cap - 2)} a${n(rx)},${cap} 0 0 0 ${n(w - 2)},0 v${n(-(h - 2 * cap - 2))}" ${stroke}/>`;
      return `${body}<ellipse cx="${n(x + w / 2)}" cy="${n(y + cap + 1)}" rx="${n(rx)}" ry="${cap}" ${stroke}/>${textBlock(l, s.ink)}`;
    }
    default: {
      const r = item.type === 'pill' ? h / 2 : item.type === 'rounded' ? RADIUS.lg : RADIUS.xs;
      return `<rect x="${n(x)}" y="${n(y)}" width="${n(w)}" height="${n(h)}" rx="${n(r)}" ${stroke}/>${textBlock(l, s.ink)}`;
    }
  }
}

/** A label's text cut to about what the canvas shows (180px), and its rough width. */
function labelText(label: string): { text: string; w: number } {
  const per = LABEL_FONT * 0.56;
  const max = Math.floor((180 - 16) / per);
  const text = label.length > max ? `${label.slice(0, max - 1)}…` : label;
  return { text, w: text.length * per + 16 };
}

/**
 * The board as a standalone SVG document in `palette`'s colours, sized to the
 * board plus a margin. Draw order follows the canvas: frames, wires, cards,
 * frame titles, wire labels.
 */
export function boardSvg(laid: LaidOutBoard, palette: Palette, title = ''): { svg: string; width: number; height: number } {
  // Wires routed around cards, and their labels, can reach past the cards:
  // the picture grows to hold them.
  const b = laid.bounds;
  let minX = b.x;
  let minY = b.y;
  let maxX = b.x + b.w;
  let maxY = b.y + b.h;
  const reach = (x: number, y: number) => {
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
  };
  const frames = laid.items.filter((l) => l.item.type === 'frame');
  const cards = laid.items.filter((l) => l.item.type !== 'frame');
  const rect = (l: LaidOutItem): Rect => ({ x: l.x, y: l.y, w: l.w, h: l.h });

  const parts: string[] = [];
  for (const f of frames) {
    const s = swatchOf(f.item, palette);
    parts.push(`<rect x="${n(f.x)}" y="${n(f.y)}" width="${n(f.w)}" height="${n(f.h)}" rx="${RADIUS.lg}" fill="${mix(s.fill, 0.4, palette.bg)}" stroke="${s.line}" stroke-width="1.5"/>`);
  }
  const labels: string[] = [];
  for (const link of laid.links) {
    const from = laid.byId[link.link.from];
    const to = laid.byId[link.link.to];
    if (!from || !to) continue;
    const others = cards.filter((c) => c.id !== from.id && c.id !== to.id).map(rect);
    const { d, label } = wirePath(sidePoint(rect(from), link.sourceSide), link.sourceSide, sidePoint(rect(to), link.targetSide), link.targetSide, link.stepPosition, others);
    const arrow = link.link.arrow ?? 'end';
    const dash = link.link.style === 'dashed' ? ' stroke-dasharray="6 5"' : '';
    const end = arrow === 'end' || arrow === 'both' ? ' marker-end="url(#wb-arrow)"' : '';
    const start = arrow === 'both' ? ' marker-start="url(#wb-arrow)"' : '';
    for (const p of polylineOf(d)) reach(p.x, p.y);
    parts.push(`<path d="${d}" fill="none" stroke="${palette.ink3}" stroke-width="1.5"${dash}${end}${start}/>`);
    if (link.link.label) {
      const { text, w } = labelText(link.link.label);
      const h = LABEL_FONT * 1.3 + 4;
      reach(label.x - w / 2, label.y - h / 2);
      reach(label.x + w / 2, label.y + h / 2);
      labels.push(
        `<rect x="${n(label.x - w / 2)}" y="${n(label.y - h / 2)}" width="${n(w)}" height="${n(h)}" rx="${RADIUS.xs}" fill="${palette.bg}"/>` +
          `<text x="${n(label.x)}" y="${n(label.y + LABEL_FONT * 0.35)}" font-size="${LABEL_FONT}" fill="${palette.ink2}" text-anchor="middle">${esc(text)}</text>`,
      );
    }
  }
  for (const c of cards) parts.push(shape(c, palette));
  for (const f of frames) {
    const s = swatchOf(f.item, palette);
    const title = f.item.text.length > 60 ? `${f.item.text.slice(0, 59)}…` : f.item.text;
    const tw = Math.min(f.w - 24, title.length * FONT * 0.58 + 8);
    parts.push(
      `<rect x="${n(f.x + 12)}" y="${n(f.y + 8)}" width="${n(tw)}" height="${n(FONT * LEADING + 8)}" rx="${RADIUS.xs}" fill="${mix(s.fill, 0.4, palette.bg)}"/>` +
        `<text x="${n(f.x + 16)}" y="${n(f.y + 12 + FONT * 1.05)}" font-size="${FONT}" font-weight="600" fill="${palette.ink}">${esc(title)}</text>`,
    );
  }
  parts.push(...labels);
  const ox = Math.floor(minX - PAD);
  const oy = Math.floor(minY - PAD);
  const width = Math.ceil(maxX + PAD - ox);
  const height = Math.ceil(maxY + PAD - oy);
  parts.unshift(`<rect x="${n(ox)}" y="${n(oy)}" width="${width}" height="${height}" fill="${palette.bg}"/>`);

  const svg =
    `<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="${n(ox)} ${n(oy)} ${width} ${height}" font-family="${esc(palette.font)}">` +
    (title ? `<title>${esc(title)}</title>` : '') +
    `<defs><marker id="wb-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse"><path d="M0,0 L10,5 L0,10 z" fill="${palette.ink3}"/></marker></defs>` +
    parts.join('') +
    `</svg>`;
  return { svg, width, height };
}

/** The SVG drawn into a PNG at `scale` (2x by default, capped so the picture stays under ~16k px a side). */
export async function svgToPng(svg: string, width: number, height: number, scale = 2): Promise<Blob> {
  const s = Math.max(0.25, Math.min(scale, 16000 / width, 16000 / height));
  const url = URL.createObjectURL(new Blob([svg], { type: 'image/svg+xml;charset=utf-8' }));
  try {
    const img = new Image();
    img.decoding = 'async';
    img.src = url;
    await img.decode();
    const canvas = document.createElement('canvas');
    canvas.width = Math.round(width * s);
    canvas.height = Math.round(height * s);
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error('no canvas');
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    return await new Promise<Blob>((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('no PNG'))), 'image/png'));
  } finally {
    URL.revokeObjectURL(url);
  }
}

export async function blobToBase64(blob: Blob): Promise<string> {
  const bytes = new Uint8Array(await blob.arrayBuffer());
  let bin = '';
  for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
  return btoa(bin);
}

// ---- Mermaid ----------------------------------------------------------------

const RESERVED = new Set(['end', 'graph', 'flowchart', 'subgraph', 'style', 'class', 'classdef', 'click', 'linkstyle', 'direction']);

/** Mermaid node ids: letters, digits and _; never a keyword; unique. */
function mermaidIds(items: readonly BoardItem[]): Map<string, string> {
  const out = new Map<string, string>();
  const used = new Set<string>();
  for (const i of items) {
    let id = i.id.replace(/[^A-Za-z0-9_]/g, '_');
    if (!/^[A-Za-z]/.test(id) || RESERVED.has(id.toLowerCase())) id = `n_${id}`;
    let k = id;
    for (let c = 2; used.has(k); c++) k = `${id}_${c}`;
    used.add(k);
    out.set(i.id, k);
  }
  return out;
}

/** Text safe inside a quoted Mermaid label. */
const mq = (s: string) => `"${s.replace(/"/g, '#quot;').replace(/\r?\n/g, '<br/>')}"`;

const SHAPE: Record<BoardItem['type'], [string, string]> = {
  box: ['[', ']'],
  rounded: ['(', ')'],
  pill: ['([', '])'],
  ellipse: ['((', '))'],
  diamond: ['{', '}'],
  cylinder: ['[(', ')]'],
  sticky: ['[', ']'],
  text: ['[', ']'],
  frame: ['[', ']'],
};

/** The board as a Mermaid flowchart: frames as subgraphs, shapes, labels, dashes and arrows kept. Colours and positions are not. */
export function boardMermaid(board: Board): string {
  const ids = mermaidIds(board.items);
  const lines = [`flowchart ${board.direction === 'LR' ? 'LR' : 'TD'}`];
  const node = (i: BoardItem) => `${ids.get(i.id)}${SHAPE[i.type][0]}${mq(i.text || ' ')}${SHAPE[i.type][1]}`;
  const frames = board.items.filter((i) => i.type === 'frame');
  const frameIds = new Set(frames.map((f) => f.id));
  for (const i of board.items) if (i.type !== 'frame' && !(i.parent && frameIds.has(i.parent))) lines.push(`  ${node(i)}`);
  for (const f of frames) {
    lines.push(`  subgraph ${ids.get(f.id)}[${mq(f.text || ' ')}]`);
    for (const i of board.items) if (i.parent === f.id && i.type !== 'frame') lines.push(`    ${node(i)}`);
    lines.push('  end');
  }
  for (const l of board.links) {
    const a = ids.get(l.from);
    const b = ids.get(l.to);
    if (!a || !b) continue;
    const dashed = l.style === 'dashed';
    const arrow = l.arrow ?? 'end';
    const head = arrow === 'none' ? '' : '>';
    const tail = arrow === 'both' ? '<' : '';
    const body = dashed ? `${tail}-.-${head}` : `${tail}--${head || '-'}`;
    lines.push(`  ${a} ${body}${l.label ? `|${mq(l.label)}|` : ''} ${b}`);
  }
  return `${lines.join('\n')}\n`;
}


// ---- Save as ------------------------------------------------------------

export type WhiteboardFormat = 'png' | 'svg' | 'mmd' | 'json';

/**
 * What to hand Rust for `format`: the drawn SVG, the PNG (base64), or the
 * Mermaid text, in the current theme. JSON is Rust's own, so it gets nothing.
 */
export async function exportContent(board: Board, format: WhiteboardFormat): Promise<string> {
  if (format === 'json') return '';
  if (format === 'mmd') return boardMermaid(board);
  const { svg, width, height } = boardSvg(layoutBoard(board), readPalette(), board.title);
  if (format === 'svg') return `<?xml version="1.0" encoding="UTF-8"?>\n${svg}`;
  return blobToBase64(await svgToPng(svg, width, height, 2));
}
