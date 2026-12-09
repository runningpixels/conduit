import { describe, expect, it } from 'vitest';
import { boardToFlow, frameTitleId, NODE_KIND } from '../boardToFlow';
import { ITEM_TYPES } from '../types';
import { parseBoard } from '../parseBoard';
import { FIXTURES, board, item } from './fixtures';

describe.each(Object.entries(FIXTURES))('boardToFlow on the %s fixture', (_n, b) => {
  const { nodes, edges, laid } = boardToFlow(b);
  it('makes a node per item and an edge per link', () => {
    const titles = b.items.filter((i) => i.type === 'frame').map((i) => frameTitleId(i.id));
    expect(nodes.map((n) => n.id).sort()).toEqual([...b.items.map((i) => i.id), ...titles].sort());
    for (const id of titles) expect(nodes.find((n) => n.id === id)).toMatchObject({ type: 'wbFrameTitle', selectable: false });
    expect(edges.map((e) => e.id).sort()).toEqual(b.links.map((l) => l.id).sort());
    for (const e of edges) {
      const l = b.links.find((x) => x.id === e.id)!;
      expect([e.source, e.target]).toEqual([l.from, l.to]);
    }
  });
  it('sets parentId on children, with the parent first and a relative position', () => {
    for (const i of b.items) {
      const n = nodes.find((x) => x.id === i.id)!;
      if (i.type === 'frame') {
        expect(nodes.findIndex((x) => x.id === i.id)).toBeLessThan(nodes.findIndex((x) => x.id === frameTitleId(i.id)));
      }
      if (i.parent) {
        expect(n.parentId).toBe(i.parent);
        expect(nodes.findIndex((x) => x.id === i.parent)).toBeLessThan(nodes.indexOf(n));
        expect(n.position).toEqual({ x: laid.byId[i.id].relX, y: laid.byId[i.id].relY });
      } else {
        expect(n.parentId).toBeUndefined();
      }
    }
  });
  it('is read-only', () => {
    for (const n of nodes) expect(n).toMatchObject({ draggable: false, connectable: false, deletable: false });
  });
});

describe('node kinds', () => {
  it('has a component family for every item type', () => {
    for (const t of ITEM_TYPES) expect(NODE_KIND[t]).toBeTruthy();
  });
});

describe('parseBoard', () => {
  it('rejects what is not a board', () => {
    for (const v of [null, undefined, 3, 'x', [], {}, { items: 'no' }]) expect(parseBoard(v)).toBeNull();
  });
  it('drops unknown item types, duplicate ids and dangling links, and defaults the rest', () => {
    const b = parseBoard({
      items: [{ id: 'a', type: 'box', text: 'A', color: 'nope', extra: 1 }, { id: 'a', type: 'box', text: 'dup' }, { id: 'b', type: 'hexagon', text: 'B' }, { id: 'c', type: 'sticky' }],
      links: [{ id: 'l1', from: 'a', to: 'c' }, { id: 'l2', from: 'a', to: 'b' }, { id: 'l3', from: 'a' }],
    })!;
    expect(b.items.map((i) => i.id)).toEqual(['a', 'c']);
    expect(b.items[0].color).toBeUndefined();
    expect(b.items[1].text).toBe('');
    expect(b.links.map((l) => l.id)).toEqual(['l1']);
    expect(b.direction).toBe('TB');
  });
  it('round-trips a fixture through the parser', () => {
    for (const b of Object.values(FIXTURES)) expect(parseBoard(b)!.items).toHaveLength(b.items.length);
    expect(boardToFlow(board([item('a')])).nodes).toHaveLength(1);
  });
});
