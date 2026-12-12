/// Reads an artifact's `contentJson` as a `Board`, tolerating anything: Rust
/// validates every write, but an old or hand-edited row must never crash the
/// panel. Unknown fields are kept out, unknown item types and links to nothing
/// are dropped, and a missing optional field gets its default.

import { ITEM_COLORS, ITEM_TYPES, type Board, type BoardItem, type BoardLink, type BoardTemplate, type ItemColor, type ItemType } from './types';

const TEMPLATES: readonly BoardTemplate[] = ['retro', 'flowchart', 'architecture', 'mindmap'];

const isRecord = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const num = (v: unknown): number | undefined => (typeof v === 'number' && Number.isFinite(v) ? v : undefined);

export function parseBoard(json: unknown): Board | null {
  if (!isRecord(json) || !Array.isArray(json.items)) return null;
  const seen = new Set<string>();
  const items: BoardItem[] = [];
  for (const raw of json.items) {
    if (!isRecord(raw) || typeof raw.id !== 'string' || seen.has(raw.id)) continue;
    if (!ITEM_TYPES.includes(raw.type as ItemType)) continue;
    seen.add(raw.id);
    const item: BoardItem = { id: raw.id, type: raw.type as ItemType, text: typeof raw.text === 'string' ? raw.text : '' };
    if (ITEM_COLORS.includes(raw.color as ItemColor)) item.color = raw.color as ItemColor;
    if (typeof raw.parent === 'string') item.parent = raw.parent;
    for (const k of ['x', 'y', 'w', 'h'] as const) {
      const n = num(raw[k]);
      if (n !== undefined) item[k] = n;
    }
    if (raw.pinned === true) item.pinned = true;
    if (raw.by === 'model' || raw.by === 'user') item.by = raw.by;
    const edited = num(raw.editedRev);
    if (edited !== undefined) item.editedRev = edited;
    items.push(item);
  }
  const links: BoardLink[] = [];
  const linkIds = new Set<string>();
  for (const raw of Array.isArray(json.links) ? json.links : []) {
    if (!isRecord(raw) || typeof raw.id !== 'string' || typeof raw.from !== 'string' || typeof raw.to !== 'string') continue;
    if (linkIds.has(raw.id) || !seen.has(raw.from) || !seen.has(raw.to)) continue;
    linkIds.add(raw.id);
    const link: BoardLink = { id: raw.id, from: raw.from, to: raw.to };
    if (typeof raw.label === 'string' && raw.label) link.label = raw.label;
    if (raw.style === 'dashed' || raw.style === 'solid') link.style = raw.style;
    if (raw.arrow === 'end' || raw.arrow === 'both' || raw.arrow === 'none') link.arrow = raw.arrow;
    links.push(link);
  }
  const changes = Array.isArray(json.userChanges) ? json.userChanges.filter((c): c is string => typeof c === 'string') : [];
  return {
    v: 1,
    title: typeof json.title === 'string' ? json.title : '',
    direction: json.direction === 'LR' ? 'LR' : 'TB',
    ...(TEMPLATES.includes(json.template as BoardTemplate) ? { template: json.template as BoardTemplate } : {}),
    rev: num(json.rev) ?? 0,
    lastModelRev: num(json.lastModelRev) ?? 0,
    items,
    links,
    ...(changes.length ? { userChanges: changes } : {}),
  };
}
