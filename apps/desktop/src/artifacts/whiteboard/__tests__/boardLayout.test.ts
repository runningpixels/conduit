import { describe, expect, it } from 'vitest';
import { itemSize, layoutBoard, wrapText, type LaidOutItem } from '../boardLayout';
import { FIXTURES, board, item, link } from './fixtures';

const overlap = (a: LaidOutItem, b: LaidOutItem) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;

function pairs<T>(xs: T[]): Array<[T, T]> {
  return xs.flatMap((a, i) => xs.slice(i + 1).map((b) => [a, b] as [T, T]));
}

describe('text size estimate', () => {
  it('counts CJK as wide and wraps by character', () => {
    const latin = itemSize({ type: 'box', text: 'abcdefghij' });
    const cjk = itemSize({ type: 'box', text: '这是一个很长的中文标签用来测试换行是否正确' });
    expect(cjk.lines.length).toBeGreaterThan(latin.lines.length);
    expect(wrapText('这是一个很长的中文标签', 56).every((l) => [...l].length <= 4)).toBe(true);
  });
  it('never returns zero lines', () => {
    expect(wrapText('', 100)).toEqual(['']);
  });
});

describe.each(Object.entries(FIXTURES))('layout of the %s fixture', (_name, b) => {
  const laid = layoutBoard(b);

  it('is deterministic', () => {
    expect(layoutBoard(b)).toEqual(laid);
    expect(layoutBoard(structuredClone(b))).toEqual(laid);
  });
  it('lays out every item, with finite boxes', () => {
    expect(laid.items).toHaveLength(b.items.length);
    for (const l of laid.items) for (const v of [l.x, l.y, l.w, l.h]) expect(Number.isFinite(v)).toBe(true);
  });
  it('overlaps no two top-level nodes', () => {
    const top = laid.items.filter((l) => !l.parent);
    for (const [a, c] of pairs(top)) expect(overlap(a, c), `${a.id} / ${c.id}`).toBe(false);
  });
  it('overlaps no two siblings inside a frame', () => {
    for (const f of laid.items.filter((l) => l.item.type === 'frame')) {
      const kids = laid.items.filter((l) => l.parent === f.id);
      for (const [a, c] of pairs(kids)) expect(overlap(a, c), `${a.id} / ${c.id}`).toBe(false);
    }
  });
  it('keeps every child inside its frame', () => {
    for (const l of laid.items.filter((x) => x.parent)) {
      const f = laid.byId[l.parent!];
      expect(l.x).toBeGreaterThanOrEqual(f.x);
      expect(l.y).toBeGreaterThanOrEqual(f.y);
      expect(l.x + l.w).toBeLessThanOrEqual(f.x + f.w);
      expect(l.y + l.h).toBeLessThanOrEqual(f.y + f.h);
      expect(l.x - f.x).toBeCloseTo(l.relX);
      expect(l.y - f.y).toBeCloseTo(l.relY);
    }
  });
  it('routes every link between existing items', () => {
    expect(laid.links).toHaveLength(b.links.length);
    for (const l of laid.links) expect(['top', 'bottom', 'left', 'right']).toContain(l.sourceSide);
  });
});

describe('layout rules', () => {
  it('packs the stickies of an unlinked frame into one column', () => {
    const b = board([item('f', 'frame'), ...['a', 'b', 'c'].map((id) => item(id, 'sticky', { parent: 'f' }))]);
    const laid = layoutBoard(b);
    const kids = ['a', 'b', 'c'].map((id) => laid.byId[id]);
    expect(new Set(kids.map((k) => k.x)).size).toBe(1);
    expect(kids[0].y).toBeLessThan(kids[1].y);
    expect(kids[1].y).toBeLessThan(kids[2].y);
  });
  it('uses two columns for a frame of more than six stickies', () => {
    const ids = Array.from({ length: 8 }, (_, i) => `s${i}`);
    const laid = layoutBoard(board([item('f', 'frame'), ...ids.map((id) => item(id, 'sticky', { parent: 'f' }))]));
    expect(new Set(ids.map((id) => laid.byId[id].x)).size).toBe(2);
  });
  it('puts unlinked frames in a row with aligned tops', () => {
    const b = board([item('f1', 'frame'), item('f2', 'frame'), item('f3', 'frame'), item('a', 'sticky', { parent: 'f1' }), item('b', 'sticky', { parent: 'f2' }), item('c', 'sticky', { parent: 'f3' })]);
    const laid = layoutBoard(b);
    const fs = ['f1', 'f2', 'f3'].map((id) => laid.byId[id]);
    expect(new Set(fs.map((f) => f.y)).size).toBe(1);
    expect(fs[0].x).toBeLessThan(fs[1].x);
    expect(fs[1].x).toBeLessThan(fs[2].x);
  });
  it('wraps unlinked frames after four', () => {
    const laid = layoutBoard(board(Array.from({ length: 5 }, (_, i) => item(`f${i}`, 'frame'))));
    expect(laid.byId.f4.y).toBeGreaterThan(laid.byId.f0.y);
    expect(laid.byId.f4.x).toBe(laid.byId.f0.x);
  });
  it('runs top to bottom for TB and left to right for LR', () => {
    const items = [item('a'), item('b'), item('c')];
    const links = [link('a', 'b'), link('b', 'c')];
    const tb = layoutBoard(board(items, links, 'TB'));
    expect(tb.byId.a.y).toBeLessThan(tb.byId.b.y);
    expect(tb.byId.b.y).toBeLessThan(tb.byId.c.y);
    expect(tb.links[0]).toMatchObject({ sourceSide: 'bottom', targetSide: 'top' });
    const lr = layoutBoard(board(items, links, 'LR'));
    expect(lr.byId.a.x).toBeLessThan(lr.byId.b.x);
    expect(lr.byId.b.x).toBeLessThan(lr.byId.c.x);
    expect(lr.links[0]).toMatchObject({ sourceSide: 'right', targetSide: 'left' });
  });
  it('lays a mind map out with branches on both sides of its centre', () => {
    const branches = ['mkt', 'sales', 'eng', 'support'];
    const items = [item('launch'), ...branches.map((b) => item(b)), ...branches.map((b) => item(`${b}-1`)), item('eng-2')];
    const links = [
      ...branches.map((b) => link('launch', b)),
      ...branches.map((b) => link(b, `${b}-1`)),
      link('eng', 'eng-2'),
    ];
    const plain = layoutBoard(board(items, links, 'LR'));
    const centre = (l: LaidOutItem) => l.x + l.w / 2;
    // Without the template everything is to the right of the root.
    expect(branches.every((b) => centre(plain.byId[b]) > centre(plain.byId.launch))).toBe(true);

    const mind = layoutBoard({ ...board(items, links, 'LR'), template: 'mindmap' });
    const root = centre(mind.byId.launch);
    const right = branches.filter((b) => centre(mind.byId[b]) > root);
    const left = branches.filter((b) => centre(mind.byId[b]) < root);
    expect(right.length).toBe(2);
    expect(left.length).toBe(2);
    // Each sub-branch sits further out on its branch's side; wires leave the
    // root on the side they go to.
    for (const b of left) expect(centre(mind.byId[`${b}-1`])).toBeLessThan(centre(mind.byId[b]));
    for (const b of right) expect(centre(mind.byId[`${b}-1`])).toBeGreaterThan(centre(mind.byId[b]));
    const toLeft = mind.links.find((l) => l.link.from === 'launch' && l.link.to === left[0])!;
    expect(toLeft).toMatchObject({ sourceSide: 'left', targetSide: 'right' });
    // Shorter than the one-sided tree, and nothing overlaps.
    expect(mind.bounds.h).toBeLessThan(plain.bounds.h);
    const top = mind.items.filter((l) => !l.parent);
    for (let i = 0; i < top.length; i++)
      for (let j = i + 1; j < top.length; j++) {
        const a = top[i];
        const z = top[j];
        expect(a.x < z.x + z.w && z.x < a.x + a.w && a.y < z.y + z.h && z.y < a.y + a.h, `${a.id}/${z.id}`).toBe(false);
      }
  });

  it('lays a mind map with frames or several roots out as a normal graph', () => {
    const items = [item('a'), item('b'), item('c'), item('d'), item('x')];
    const links = [link('a', 'b'), link('a', 'c'), link('a', 'd'), link('x', 'd')];
    const plain = layoutBoard(board(items, links, 'LR'));
    const mind = layoutBoard({ ...board(items, links, 'LR'), template: 'mindmap' });
    expect(mind.byId.b).toMatchObject({ x: plain.byId.b.x, y: plain.byId.b.y });
  });

  it('respects pinned x and y, and lays the rest out around them', () => {
    const b = board([item('a', 'box', { x: 500, y: -300, pinned: true }), item('b'), item('c')], [link('b', 'c')]);
    const laid = layoutBoard(b);
    expect(laid.byId.a).toMatchObject({ x: 500, y: -300 });
    expect(laid.byId.b.y).toBeLessThan(laid.byId.c.y);
  });
  it('treats a pinned child position as relative to its frame', () => {
    const b = board([item('f', 'frame', { x: 100, y: 50 }), item('a', 'box', { parent: 'f', x: 30, y: 60, pinned: true })]);
    const laid = layoutBoard(b);
    expect(laid.byId.a).toMatchObject({ x: 130, y: 110, relX: 30, relY: 60 });
    expect(laid.byId.a.x + laid.byId.a.w).toBeLessThanOrEqual(laid.byId.f.x + laid.byId.f.w);
  });
  it('lists children in order inside a frame that has links among them', () => {
    const b = board([item('f', 'frame'), item('a', 'box', { parent: 'f' }), item('b', 'box', { parent: 'f' }), item('c', 'box', { parent: 'f' })], [link('a', 'b'), link('a', 'c')]);
    const laid = layoutBoard(b);
    expect(laid.byId.b.x).toBeLessThan(laid.byId.c.x);
  });
  it('orders a frame\'s children by where their outside neighbours are', () => {
    // x1 sits left of x2 (list order); a is wired to x2 and b to x1, so b must come before a.
    const b = board(
      [item('x1'), item('x2'), item('f', 'frame'), item('a', 'box', { parent: 'f' }), item('b', 'box', { parent: 'f' })],
      [link('x1', 'b'), link('x2', 'a')],
    );
    const laid = layoutBoard(b);
    expect(laid.byId.x1.x).toBeLessThan(laid.byId.x2.x);
    expect(laid.byId.b.x).toBeLessThan(laid.byId.a.x);
  });
  it('spreads the bends of edges that share a gap', () => {
    const b = board([item('a'), item('b'), item('c'), item('d')], [link('a', 'b', { label: 'one' }), link('a', 'c', { label: 'two' }), link('a', 'd', { label: 'three' })]);
    const steps = layoutBoard(b).links.map((l) => l.stepPosition);
    expect(new Set(steps).size).toBe(3);
    for (const s of steps) {
      expect(s).toBeGreaterThanOrEqual(0.2);
      expect(s).toBeLessThanOrEqual(0.8);
    }
  });
  it('bends a wire between frames in the gap, never inside a frame', () => {
    const laid = layoutBoard(FIXTURES.architecture);
    let crossing = 0;
    for (const l of laid.links) {
      const from = laid.byId[l.link.from];
      const to = laid.byId[l.link.to];
      if (!from.parent || !to.parent || from.parent === to.parent) continue;
      if (l.sourceSide !== 'bottom' || l.targetSide !== 'top') continue;
      crossing += 1;
      const start = from.y + from.h;
      const bend = start + l.stepPosition * (to.y - start);
      const sourceFrame = laid.byId[from.parent];
      const targetFrame = laid.byId[to.parent];
      expect(bend, l.id).toBeGreaterThan(sourceFrame.y + sourceFrame.h);
      expect(bend, l.id).toBeLessThan(targetFrame.y);
    }
    expect(crossing).toBeGreaterThan(2);
  });
  it('widens the gap between frames for the labels of the wires that cross it', () => {
    const laid = layoutBoard(FIXTURES.architecture);
    const frames = laid.items.filter((i) => i.item.type === 'frame').sort((a, b) => a.y - b.y);
    const gaps = frames.slice(1).map((f, i) => f.y - (frames[i].y + frames[i].h));
    // Backend to data carries five labelled wires: room for five labels.
    expect(Math.max(...gaps)).toBeGreaterThanOrEqual(5 * 26);
  });
  it('gives wires running both ways through one gap their own rows', () => {
    // From a live run: services write down into the data layer while Kafka
    // feeds the notification service back up; their labels sat on one another.
    const b = board(
      [
        item('backend', 'frame'),
        item('data', 'frame'),
        item('order', 'box', { parent: 'backend' }),
        item('pay', 'box', { parent: 'backend' }),
        item('notify', 'box', { parent: 'backend' }),
        item('pg', 'cylinder', { parent: 'data' }),
        item('kafka', 'box', { parent: 'data' }),
      ],
      [
        link('order', 'pg', { label: 'read/write' }),
        link('pay', 'pg', { label: 'transactions' }),
        link('order', 'kafka', { label: 'events' }),
        link('pay', 'kafka', { label: 'payments' }),
        link('kafka', 'notify', { label: 'consume' }),
      ],
    );
    const laid = layoutBoard(b);
    const edge = (n: (typeof laid.items)[number], side: string) =>
      side === 'top' ? n.y : side === 'bottom' ? n.y + n.h : side === 'left' ? n.x : n.x + n.w;
    const bends = laid.links.map((l) => {
      const start = edge(laid.byId[l.link.from], l.sourceSide);
      const end = edge(laid.byId[l.link.to], l.targetSide);
      return start + l.stepPosition * (end - start);
    });
    expect(bends).toHaveLength(5);
    const sorted = [...bends].sort((a, z) => a - z);
    for (let i = 1; i < sorted.length; i += 1) {
      expect(sorted[i] - sorted[i - 1]).toBeGreaterThanOrEqual(20);
    }
  });
  it('ignores a parent that is not a frame, and links to nothing', () => {
    const b = board([item('a'), item('b', 'box', { parent: 'a' }), item('c', 'box', { parent: 'ghost' })], [link('a', 'zzz')]);
    const laid = layoutBoard(b);
    expect(laid.items.every((l) => l.parent === null)).toBe(true);
    expect(laid.links).toHaveLength(0);
  });
  it('lays out an empty board', () => {
    expect(layoutBoard(board([])).bounds).toEqual({ x: 0, y: 0, w: 0, h: 0 });
  });
});

describe('a board the user arranged', () => {
  const arranged = () => {
    const b = FIXTURES.flowchart;
    const laid = layoutBoard(b);
    return {
      ...b,
      items: b.items.map((i) => ({ ...i, x: Math.round(laid.byId[i.id].relX), y: Math.round(laid.byId[i.id].relY), pinned: true })),
    };
  };

  it('puts a new item the model linked beyond its neighbour, overlapping nothing', () => {
    const b = arranged();
    const anchor = b.items[0];
    const next = { ...b, items: [...b.items, item('added', 'box')], links: [...b.links, link(anchor.id, 'added')] };
    const laid = layoutBoard(next);
    for (const i of b.items) expect([laid.byId[i.id].x, laid.byId[i.id].y], i.id).toEqual([i.x, i.y]);
    const added = laid.byId.added;
    expect(added.y).toBeGreaterThan(laid.byId[anchor.id].y + laid.byId[anchor.id].h);
    for (const other of laid.items) if (other.id !== 'added') expect(overlap(added, other), other.id).toBe(false);
  });

  it('puts an unlinked new item under everything', () => {
    const b = arranged();
    const laid = layoutBoard({ ...b, items: [...b.items, item('note', 'sticky')] });
    const bottom = Math.max(...b.items.map((i) => laid.byId[i.id].y + laid.byId[i.id].h));
    expect(laid.byId.note.y).toBeGreaterThan(bottom);
  });

  it('puts a new frame next to the frames the user placed, as another column', () => {
    const b = board([
      item('c1', 'frame', { x: 0, y: 0, pinned: true }),
      item('c2', 'frame', { x: 240, y: 0, pinned: true }),
      item('a', 'sticky', { parent: 'c1', x: 20, y: 52, pinned: true }),
      item('b', 'sticky', { parent: 'c2', x: 20, y: 52, pinned: true }),
      item('c3', 'frame'),
      item('n', 'sticky', { parent: 'c3' }),
    ]);
    const laid = layoutBoard(b);
    expect(laid.byId.c3.y).toBe(0);
    expect(laid.byId.c3.x).toBeGreaterThanOrEqual(laid.byId.c2.x + laid.byId.c2.w);
    for (const other of laid.items) if (other.id !== 'c3' && other.id !== 'n') expect(overlap(laid.byId.c3, other), other.id).toBe(false);
  });

  it('puts a new child of a frame below the children the user placed', () => {
    const b = board([item('f', 'frame'), item('a', 'sticky', { parent: 'f', x: 20, y: 52, pinned: true }), item('n', 'sticky', { parent: 'f' })]);
    const laid = layoutBoard(b);
    expect(laid.byId.n.relY).toBeGreaterThanOrEqual(52 + laid.byId.a.h);
    expect(overlap(laid.byId.a, laid.byId.n)).toBe(false);
  });
});
