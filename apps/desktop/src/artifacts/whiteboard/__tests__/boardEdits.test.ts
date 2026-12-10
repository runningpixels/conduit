import { describe, expect, it } from 'vitest';
import { layoutBoard } from '../boardLayout';
import {
  FRAME_INSET,
  MAX_TEXT,
  PASTE_OFFSET,
  addItem,
  addLink,
  copyItems,
  freeId,
  moveItems,
  pasteClip,
  pinAll,
  removeIds,
  resizeItem,
  setColor,
  setLinkLabel,
  setText,
  setType,
  unpinAll,
} from '../boardEdits';
import { board, item } from './fixtures';

const retro = () =>
  board([
    item('good', 'frame'),
    item('bad', 'frame'),
    item('s1', 'sticky', { parent: 'good' }),
    item('s2', 'sticky', { parent: 'bad' }),
    item('loose', 'sticky'),
  ]);

describe('boardEdits', () => {
  it('makes ids that are free, readable and valid', () => {
    const b = board([item('sticky-1', 'sticky'), item('a'), item('b')], [{ id: 'l-a-b', from: 'a', to: 'b' }]);
    expect(freeId(b, 'sticky')).toBe('sticky-2');
    expect(freeId(b, 'l-a-b')).toBe('l-a-b-1');
    expect(freeId(b, 'Fresh Idea!')).toBe('fresh-idea');
    expect(freeId(b, '日本')).toBe('item');
    expect(freeId(b, 'x'.repeat(60))).toMatch(/^[a-z0-9_-]{1,40}$/);
  });

  it('pins every item where the layout drew it, children relative to their frame', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const pinned = pinAll(b, laid);
    for (const it of pinned.items) {
      const l = laid.byId[it.id];
      expect([it.x, it.y, it.pinned], it.id).toEqual([Math.round(l.relX), Math.round(l.relY), true]);
    }
    // Pinned, the layout draws the same board.
    const again = layoutBoard(pinned);
    for (const it of pinned.items) {
      expect(Math.abs(again.byId[it.id].x - laid.byId[it.id].x), it.id).toBeLessThanOrEqual(1);
      expect(Math.abs(again.byId[it.id].y - laid.byId[it.id].y), it.id).toBeLessThanOrEqual(1);
    }
    expect(pinAll(pinned, again)).toBe(pinned);
  });

  it('drops a dragged item into the frame under it, and out of every frame', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const bad = laid.byId.bad;
    // The loose note dragged onto the middle of "bad".
    const into = moveItems(b, laid, [{ id: 'loose', x: bad.x + bad.w / 2 - 20, y: bad.y + bad.h / 2 - 20 }]);
    const moved = into.items.find((i) => i.id === 'loose')!;
    expect(moved.parent).toBe('bad');
    expect(moved.x).toBeGreaterThanOrEqual(FRAME_INSET.x);
    expect(moved.y).toBeGreaterThanOrEqual(FRAME_INSET.y);
    // s1 dragged far away from every frame.
    const out = moveItems(b, laid, [{ id: 's1', x: -2000, y: -2000 }]);
    const s1 = out.items.find((i) => i.id === 's1')!;
    expect(s1.parent).toBeUndefined();
    expect([s1.x, s1.y]).toEqual([-2000, -2000]);
    // Everything else is pinned where it was.
    expect(out.items.every((i) => i.pinned)).toBe(true);
  });

  it('keeps a child near the top of its frame clear of the title band', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const good = laid.byId.good;
    const out = moveItems(b, laid, [{ id: 's1', x: good.x + 30, y: good.y - 20 + 40 }]);
    const s1 = out.items.find((i) => i.id === 's1')!;
    expect(s1.parent).toBe('good');
    expect(s1.y).toBe(FRAME_INSET.y);
  });

  it('moves a frame with its children', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const out = moveItems(b, laid, [
      { id: 'good', x: 500, y: 600 },
      { id: 's1', x: 520, y: 660 },
    ]);
    const good = out.items.find((i) => i.id === 'good')!;
    const s1 = out.items.find((i) => i.id === 's1')!;
    expect([good.x, good.y]).toEqual([500, 600]);
    expect(s1.parent).toBe('good');
    expect([s1.x, s1.y]).toEqual([Math.round(laid.byId.s1.relX), Math.round(laid.byId.s1.relY)]);
  });

  it('resizes, retypes, recolours and rewrites', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const r = resizeItem(b, laid, 'loose', { x: 10, y: 20, w: 300, h: 200 });
    expect(r.items.find((i) => i.id === 'loose')).toMatchObject({ x: 10, y: 20, w: 300, h: 200, pinned: true });
    expect(setText(b, 'loose', 'x'.repeat(400)).items.find((i) => i.id === 'loose')!.text).toHaveLength(MAX_TEXT);
    expect(setText(b, 'loose', 'loose')).toBe(b);
    expect(setColor(b, ['s1', 's2'], 'coral').items.filter((i) => i.color === 'coral')).toHaveLength(2);
    const typed = setType(b, ['good', 'loose'], 'diamond');
    expect(typed.items.find((i) => i.id === 'good')!.type).toBe('frame');
    expect(typed.items.find((i) => i.id === 'loose')!.type).toBe('diamond');
    expect(setType(b, ['loose'], 'frame')).toBe(b);
  });

  it('adds an item where asked, pinning the rest', () => {
    const b = retro();
    const { board: next, id } = addItem(b, layoutBoard(b), 'sticky', 'New note', { x: 2000.4, y: 50.6 });
    // Dropped where another note already is, a new one moves to clear space.
    const laid = layoutBoard(next);
    const on = laid.byId[id]!;
    const { board: again, id: id2 } = addItem(next, laid, 'sticky', 'Another', { x: on.x, y: on.y }, { w: on.w, h: on.h });
    const placed = again.items.find((i) => i.id === id2)!;
    const overlaps = layoutBoard(again).items.some(
      (l) =>
        l.id !== id2 &&
        l.item.type !== 'frame' &&
        placed.x! < l.x + l.w &&
        l.x < placed.x! + on.w &&
        placed.y! < l.y + l.h &&
        l.y < placed.y! + on.h,
    );
    expect(overlaps).toBe(false);
    expect(id).toBe('sticky-1');
    expect(next.items.find((i) => i.id === id)).toMatchObject({ type: 'sticky', text: 'New note', x: 2000, y: 51, pinned: true });
    expect(next.items.every((i) => i.pinned)).toBe(true);
  });

  it('removes items with their links and frees a removed frame’s children where they were drawn', () => {
    const b = { ...retro(), links: [{ id: 'l1', from: 's1', to: 'loose' }, { id: 'l2', from: 's2', to: 'loose' }] };
    const laid = layoutBoard(b);
    const pinned = pinAll(b, laid);
    const out = removeIds(pinned, layoutBoard(pinned), ['good', 'l2']);
    expect(out.items.map((i) => i.id)).toEqual(['bad', 's1', 's2', 'loose']);
    const s1 = out.items.find((i) => i.id === 's1')!;
    expect(s1.parent).toBeUndefined();
    expect([s1.x, s1.y]).toEqual([laid.byId.s1.x, laid.byId.s1.y].map(Math.round));
    expect(out.links.map((l) => l.id)).toEqual(['l1']);
    expect(removeIds(out, null, ['s1']).links).toEqual([]);
    expect(removeIds(out, null, ['nothing'])).toBe(out);
  });

  it('links two items once, never an item to itself', () => {
    const b = retro();
    const one = addLink(b, 's1', 's2');
    expect(one.links).toEqual([{ id: 'l-s1-s2', from: 's1', to: 's2' }]);
    expect(addLink(one, 's1', 's2')).toBe(one);
    expect(addLink(one, 's1', 's1')).toBe(one);
    expect(addLink(one, 's1', 'gone')).toBe(one);
    const labelled = setLinkLabel(one, 'l-s1-s2', '  causes  ');
    expect(labelled.links[0].label).toBe('causes');
    expect(setLinkLabel(labelled, 'l-s1-s2', '').links[0]).not.toHaveProperty('label');
  });

  it('copies a frame with its children and pastes them beside it with new ids', () => {
    const b = { ...retro(), links: [{ id: 'l1', from: 's1', to: 'loose' }] };
    const laid = layoutBoard(b);
    const clip = copyItems(b, laid, ['good', 'loose'])!;
    expect(clip.items.map((i) => i.id)).toEqual(['good', 's1', 'loose']);
    expect(clip.links.map((l) => l.id)).toEqual(['l1']);
    const { board: out, ids } = pasteClip(b, laid, clip);
    expect(ids).toEqual(['good-1', 's1-1', 'loose-1']);
    const frame = out.items.find((i) => i.id === 'good-1')!;
    const kid = out.items.find((i) => i.id === 's1-1')!;
    expect(kid.parent).toBe('good-1');
    expect([frame.x, frame.y]).toEqual([Math.round(laid.byId.good.x) + PASTE_OFFSET, Math.round(laid.byId.good.y) + PASTE_OFFSET]);
    expect([kid.x, kid.y]).toEqual([Math.round(laid.byId.s1.relX), Math.round(laid.byId.s1.relY)]);
    expect(out.links.find((l) => l.from === 's1-1')).toMatchObject({ to: 'loose-1' });
    // A child copied alone stays in its frame.
    const alone = pasteClip(b, laid, copyItems(b, laid, ['s2'])!);
    expect(alone.board.items.find((i) => i.id === 's2-1')!.parent).toBe('bad');
  });

  it('hands the board back to the auto layout, keeping sizes', () => {
    const b = retro();
    const laid = layoutBoard(b);
    const r = resizeItem(b, laid, 'loose', { x: 1, y: 2, w: 300, h: 200 });
    const tidy = unpinAll(r);
    expect(tidy.items.some((i) => i.pinned || i.x !== undefined || i.y !== undefined)).toBe(false);
    expect(tidy.items.find((i) => i.id === 'loose')).toMatchObject({ w: 300, h: 200 });
    expect(unpinAll(tidy)).toBe(tidy);
  });
});
