/// Mermaid flowchart text → the arguments `create_whiteboard` takes (items
/// and links with readable ids, no positions), for "Open as whiteboard".
///
/// Our own parser rather than mermaid's internal flowchart DB: it is small,
/// stable across mermaid releases, and testable without a DOM. It reads
/// `graph`/`flowchart` with a direction, node shapes, every link form
/// (`-->`, `---`, `-.->`, `==>`, `<-->`, `-- text -->`, `-->|text|`), `&`
/// groups, chains and `subgraph … end`. Styling (`classDef`, `class`,
/// `style`, `linkStyle`, `click`) has no place on a board and is skipped.
/// Rust validates and clips everything this returns, as it does the model's.

import type { ItemType } from './types';

export interface ImportedItem {
  id: string;
  type: ItemType;
  text: string;
  parent?: string;
}

export interface ImportedLink {
  from: string;
  to: string;
  label?: string;
  style?: 'dashed';
  arrow?: 'both' | 'none';
}

export interface ImportedBoard {
  /** From a `title:` in the diagram's front matter. */
  title?: string;
  direction: 'TB' | 'LR';
  items: ImportedItem[];
  links: ImportedLink[];
}

const HEADER = /^(?:graph|flowchart)(?:\s+(TD|TB|BT|LR|RL))?\b/i;
const SKIP = /^(?:classDef|class|style|linkStyle|click|direction|accTitle|accDescr)\b/;

/** True when `source` is a Mermaid flowchart (what "Open as whiteboard" reads). */
export function isMermaidFlowchart(source: string): boolean {
  const first = statements(stripFrontMatter(source).body)[0];
  return first !== undefined && HEADER.test(first);
}

/** The board a Mermaid flowchart describes, or null if it isn't one. */
export function parseMermaidFlowchart(source: string): ImportedBoard | null {
  const { body, title } = stripFrontMatter(source);
  const lines = statements(body);
  const header = lines.length > 0 ? HEADER.exec(lines[0]) : null;
  if (!header) return null;
  const dir = (header[1] ?? 'TD').toUpperCase();
  const builder = new Builder();
  const rest = lines[0].slice(header[0].length).trim();
  const todo = rest ? [rest, ...lines.slice(1)] : lines.slice(1);
  for (const line of todo) builder.statement(line);
  const board = builder.finish();
  if (board.items.length === 0) return null;
  return {
    ...(title ? { title } : {}),
    direction: dir === 'LR' || dir === 'RL' ? 'LR' : 'TB',
    ...board,
  };
}

function stripFrontMatter(source: string): { body: string; title?: string } {
  const text = source.replace(/\r\n?/g, '\n').replace(/^﻿/, '');
  const m = /^\s*---\n([\s\S]*?)\n---[ \t]*(?:\n|$)/.exec(text);
  if (!m) return { body: text };
  const t = /^title:\s*(.+?)\s*$/m.exec(m[1]);
  const title = t ? t[1].replace(/^(["'])(.*)\1$/, '$2').trim() : undefined;
  return { body: text.slice(m[0].length), title: title || undefined };
}

/** Lines split on newlines and on `;` outside quotes and brackets, without
 *  `%%` comments or blanks. */
function statements(body: string): string[] {
  const out: string[] = [];
  for (const raw of body.split('\n')) {
    const line = raw.trim();
    if (!line || line.startsWith('%%')) continue;
    let depth = 0;
    let quoted = false;
    let start = 0;
    for (let i = 0; i < line.length; i++) {
      const c = line[i];
      if (c === '"') quoted = !quoted;
      else if (!quoted && '[({'.includes(c)) depth++;
      else if (!quoted && '])}'.includes(c)) depth = Math.max(0, depth - 1);
      else if (c === ';' && !quoted && depth === 0) {
        const part = line.slice(start, i).trim();
        if (part) out.push(part);
        start = i + 1;
      }
    }
    const part = line.slice(start).trim();
    if (part) out.push(part);
  }
  return out;
}

/** Shapes by opening delimiter, longest first so `((` wins over `(`. */
const SHAPES: { open: string; close: string[]; type: ItemType }[] = [
  { open: '(((', close: [')))'], type: 'ellipse' },
  { open: '((', close: ['))'], type: 'ellipse' },
  { open: '([', close: ['])'], type: 'pill' },
  { open: '[(', close: [')]'], type: 'cylinder' },
  { open: '[[', close: [']]'], type: 'box' },
  { open: '[/', close: ['/]', '\\]'], type: 'box' },
  { open: '[\\', close: ['\\]', '/]'], type: 'box' },
  { open: '{{', close: ['}}'], type: 'box' },
  { open: '{', close: ['}'], type: 'diamond' },
  { open: '(', close: [')'], type: 'rounded' },
  { open: '[', close: [']'], type: 'box' },
  { open: '>', close: [']'], type: 'box' },
];

/** `@{ shape: … }` names (Mermaid 11) that have a board shape. */
const NAMED_SHAPES: Record<string, ItemType> = {
  rounded: 'rounded',
  stadium: 'pill',
  pill: 'pill',
  circle: 'ellipse',
  circ: 'ellipse',
  'dbl-circ': 'ellipse',
  'sm-circ': 'ellipse',
  ellipse: 'ellipse',
  diam: 'diamond',
  diamond: 'diamond',
  decision: 'diamond',
  question: 'diamond',
  cyl: 'cylinder',
  cylinder: 'cylinder',
  database: 'cylinder',
  db: 'cylinder',
  text: 'text',
};

const ID = /^[\p{L}\p{N}_]+(?:[-.][\p{L}\p{N}_]+)*/u;

interface Node {
  key: string;
  type: ItemType;
  text?: string;
  parent?: string;
}

interface Frame {
  key: string;
  text: string;
}

interface Edge {
  start: number;
  end: number;
  style?: 'dashed';
  arrow?: 'both' | 'none';
  label?: string;
}

class Builder {
  private nodes = new Map<string, Node>();
  private frames = new Map<string, Frame>();
  private order: string[] = [];
  private links: { from: string; to: string; label?: string; style?: 'dashed'; arrow?: 'both' | 'none' }[] = [];
  private stack: string[] = [];

  statement(line: string): void {
    if (/^end$/.test(line)) {
      this.stack.pop();
      return;
    }
    const sub = /^subgraph\b\s*(.*)$/.exec(line);
    if (sub) {
      this.subgraph(sub[1].trim());
      return;
    }
    if (SKIP.test(line)) return;
    this.chain(line);
  }

  private subgraph(rest: string): void {
    let key: string;
    let text: string;
    const quoted = /^"([^"]*)"$/.exec(rest);
    const withTitle = /^([^\s[]+)\s*\[\s*(?:"([^"]*)"|([^\]]*))\s*\]$/.exec(rest);
    if (withTitle) {
      key = withTitle[1];
      text = (withTitle[2] ?? withTitle[3] ?? '').trim() || key;
    } else if (quoted) {
      text = quoted[1];
      key = text;
    } else {
      text = rest || 'Group';
      key = rest || `group${this.frames.size + 1}`;
    }
    if (!this.frames.has(key)) {
      this.frames.set(key, { key, text: clean(text) });
      this.order.push(`f:${key}`);
    }
    this.stack.push(key);
  }

  /** `A & B --> C -- label --> D`: groups of nodes joined by links. */
  private chain(line: string): void {
    let pos = 0;
    const groups: string[][] = [];
    const edges: Edge[] = [];
    for (;;) {
      const group: string[] = [];
      for (;;) {
        pos = skipSpace(line, pos);
        const node = this.node(line, pos);
        if (!node) return;
        group.push(node.key);
        pos = skipSpace(line, node.end);
        if (line[pos] === '&') {
          pos++;
          continue;
        }
        break;
      }
      groups.push(group);
      if (pos >= line.length) break;
      const edge = readEdge(line, pos);
      if (!edge) break;
      edges.push(edge);
      pos = edge.end;
    }
    groups.forEach((g) => g.forEach((k) => this.mention(k)));
    edges.forEach((edge, i) => {
      for (const from of groups[i]) {
        for (const to of groups[i + 1] ?? []) {
          this.links.push({
            from,
            to,
            ...(edge.label ? { label: edge.label } : {}),
            ...(edge.style ? { style: edge.style } : {}),
            ...(edge.arrow ? { arrow: edge.arrow } : {}),
          });
        }
      }
    });
  }

  /** A node reference at `pos`, with its shape and text if it has them. */
  private node(line: string, pos: number): { key: string; end: number } | null {
    const id = ID.exec(line.slice(pos));
    if (!id) return null;
    const key = id[0];
    let end = pos + key.length;
    // `:::className` styles the node; nothing to keep.
    const cls = /^:::[\w-]+/.exec(line.slice(end));
    if (cls) end += cls[0].length;
    let type: ItemType | undefined;
    let text: string | undefined;
    const at = /^@\{([^}]*)\}/.exec(line.slice(end));
    if (at) {
      const shape = /shape\s*:\s*([\w-]+)/.exec(at[1]);
      const label = /label\s*:\s*"((?:[^"\\]|\\.)*)"/.exec(at[1]);
      type = shape ? (NAMED_SHAPES[shape[1]] ?? 'box') : 'box';
      text = label ? label[1] : undefined;
      end += at[0].length;
    } else {
      const shaped = readShape(line, end);
      if (shaped) {
        type = shaped.type;
        text = shaped.text;
        end = shaped.end;
      }
    }
    if (!this.frames.has(key) || type) {
      const existing = this.nodes.get(key);
      if (!existing) {
        this.nodes.set(key, { key, type: type ?? 'box', text: text === undefined ? undefined : clean(text) });
        this.order.push(`n:${key}`);
      } else if (type) {
        existing.type = type;
        if (text !== undefined) existing.text = clean(text);
      }
    }
    if (cls === null) {
      const after = /^:::[\w-]+/.exec(line.slice(end));
      if (after) end += after[0].length;
    }
    return { key, end };
  }

  /** A node first named inside a subgraph belongs to it. */
  private mention(key: string): void {
    const frame = this.stack[this.stack.length - 1];
    const node = this.nodes.get(key);
    if (frame && node && node.parent === undefined && key !== frame) node.parent = frame;
  }

  finish(): { items: ImportedItem[]; links: ImportedLink[] } {
    const ids = new Map<string, string>();
    const used = new Set<string>();
    const idOf = (kind: 'n' | 'f', key: string): string => {
      const k = `${kind}:${key}`;
      const known = ids.get(k);
      if (known) return known;
      let base = slugId(key) || (kind === 'f' ? 'group' : 'node');
      let id = base;
      for (let n = 2; used.has(id); n++) {
        const suffix = `-${n}`;
        base = base.slice(0, 40 - suffix.length);
        id = `${base}${suffix}`;
      }
      used.add(id);
      ids.set(k, id);
      return id;
    };
    const items: ImportedItem[] = [];
    for (const entry of this.order) {
      const kind = entry.slice(0, 1) as 'n' | 'f';
      const key = entry.slice(2);
      if (kind === 'f') {
        const frame = this.frames.get(key)!;
        items.push({ id: idOf('f', key), type: 'frame', text: frame.text });
      } else {
        const node = this.nodes.get(key)!;
        items.push({
          id: idOf('n', key),
          type: node.type,
          text: node.text ?? key,
          ...(node.parent !== undefined ? { parent: idOf('f', node.parent) } : {}),
        });
      }
    }
    // A link to a subgraph's id points at its frame.
    const end = (key: string): string =>
      this.nodes.has(key) ? idOf('n', key) : this.frames.has(key) ? idOf('f', key) : idOf('n', key);
    const links = this.links
      .map((l) => ({ ...l, from: end(l.from), to: end(l.to) }))
      .filter((l) => l.from !== l.to);
    return { items, links };
  }
}

function skipSpace(line: string, pos: number): number {
  while (pos < line.length && /\s/.test(line[pos])) pos++;
  return pos;
}

function readShape(line: string, pos: number): { type: ItemType; text: string; end: number } | null {
  for (const shape of SHAPES) {
    if (!line.startsWith(shape.open, pos)) continue;
    let i = pos + shape.open.length;
    i = skipSpace(line, i);
    let text: string;
    if (line[i] === '"') {
      const close = line.indexOf('"', i + 1);
      if (close < 0) return null;
      text = line.slice(i + 1, close);
      i = skipSpace(line, close + 1);
      const closer = shape.close.find((c) => line.startsWith(c, i));
      if (!closer) continue;
      return { type: shape.type, text, end: i + closer.length };
    }
    let best = -1;
    let closer = '';
    for (const c of shape.close) {
      const at = line.indexOf(c, i);
      if (at >= 0 && (best < 0 || at < best)) {
        best = at;
        closer = c;
      }
    }
    if (best < 0) continue;
    text = line.slice(i, best);
    return { type: shape.type, text, end: best + closer.length };
  }
  return null;
}

/** A link at `pos`: `-->`, `---`, `-.->`, `==>`, `<-->`, `--o`, plus a
 *  `|label|` after it, or the `-- label -->` form. */
function readEdge(line: string, pos: number): Edge | null {
  const rest = line.slice(pos);
  // `-- text -->`, `-. text .->`, `== text ==>`
  const open = /^(<)?(--|==|-\.)\s+/.exec(rest);
  if (open && !/^(<)?(--|==|-\.)\s*(?:-|=|>|\.)/.test(rest)) {
    const close = /\s(-{2,}>|-{3,}|={2,}>|={3,}|\.-+>|\.-+|-{2,}[ox]|={2,}[ox])(?=\s|$|[\p{L}\p{N}_"])/u.exec(
      rest.slice(open[0].length - 1),
    );
    if (close) {
      // `-- "No: $100 or less" -->`: the quotes are Mermaid's, not the label's.
      const label = rest
        .slice(open[0].length, open[0].length - 1 + close.index)
        .trim()
        .replace(/^"([\s\S]*)"$/, '$1');
      const tail = close[1];
      const headless = !/[>ox]$/.test(tail);
      return {
        start: pos,
        end: pos + open[0].length - 1 + close.index + close[0].length,
        ...(open[2] === '-.' || tail.startsWith('.') ? { style: 'dashed' as const } : {}),
        ...arrowOf(open[1] === '<', headless),
        ...(label ? { label: clean(label) } : {}),
      };
    }
  }
  const m = /^(<|o(?=[-=])|x(?=[-=]))?(-\.+-|-{2,}|={2,})(>|o(?![\p{L}\p{N}_])|x(?![\p{L}\p{N}_]))?/u.exec(rest);
  if (!m || (m[2].length < 3 && !m[3] && !m[2].includes('.'))) return null;
  let end = pos + m[0].length;
  let label: string | undefined;
  const piped = /^\s*\|([^|]*)\|/.exec(line.slice(end));
  if (piped) {
    label = piped[1].trim().replace(/^"(.*)"$/, '$1');
    end += piped[0].length;
  }
  return {
    start: pos,
    end,
    ...(m[2].includes('.') ? { style: 'dashed' as const } : {}),
    ...arrowOf(m[1] === '<', !m[3]),
    ...(label ? { label: clean(label) } : {}),
  };
}

function arrowOf(back: boolean, headless: boolean): { arrow?: 'both' | 'none' } {
  if (back && !headless) return { arrow: 'both' };
  if (headless) return { arrow: 'none' };
  return {};
}

/** Label text as a reader sees it: entities decoded, `<br>` as a line break,
 *  other tags and markdown-string backticks dropped. */
function clean(text: string): string {
  return text
    .replace(/^`([\s\S]*)`$/, '$1')
    .replace(/<br\s*\/?>/gi, '\n')
    .replace(/<[^>]+>/g, '')
    .replace(/#quot;/g, '"')
    .replace(/#amp;/g, '&')
    .replace(/#lt;/g, '<')
    .replace(/#gt;/g, '>')
    .replace(/#(\d+);/g, (_, n: string) => String.fromCodePoint(Number(n)))
    .replace(/\\n/g, '\n')
    .replace(/[ \t]+/g, ' ')
    .trim();
}

/** A board id (`[a-z0-9_-]{1,40}`) from a Mermaid id; empty when nothing
 *  of it survives (an id written in another script). */
function slugId(key: string): string {
  return key
    .normalize('NFKD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9_-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    .slice(0, 40)
    .replace(/-+$/, '');
}
