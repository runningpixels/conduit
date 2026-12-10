import { describe, expect, it } from 'vitest';
import { pathHits, polylineOf, roundedPath, routeAround, segmentHits, type Pt, type Rect } from '../wireRoute';

const orthogonal = (pts: Pt[]) => pts.every((p, i) => i === 0 || p.x === pts[i - 1].x || p.y === pts[i - 1].y);

describe('wire routing', () => {
  it('knows when a segment passes through a card', () => {
    const r: Rect = { x: 100, y: 100, w: 50, h: 50 };
    expect(segmentHits({ x: 0, y: 125 }, { x: 300, y: 125 }, r)).toBe(true);
    expect(segmentHits({ x: 0, y: 90 }, { x: 300, y: 90 }, r)).toBe(false);
    expect(segmentHits({ x: 0, y: 100 }, { x: 300, y: 100 }, r)).toBe(false);
    expect(segmentHits({ x: 0, y: 95 }, { x: 300, y: 95 }, r, 8)).toBe(true);
  });

  it('reads the corners of a smoothstep path', () => {
    expect(polylineOf('M 0 0 L 10 0 Q 20 0 20 10 L 20 30')).toEqual([
      { x: 0, y: 0 },
      { x: 10, y: 0 },
      { x: 20, y: 0 },
      { x: 20, y: 10 },
      { x: 20, y: 30 },
    ]);
  });

  it('goes around a card that sits between the two ends, with room to spare', () => {
    const blocker: Rect = { x: 200, y: 60, w: 120, h: 80 };
    const route = routeAround({ x: 100, y: 100 }, 'right', { x: 420, y: 100 }, 'left', [blocker])!;
    expect(route).not.toBeNull();
    expect(orthogonal(route)).toBe(true);
    expect(route[0]).toEqual({ x: 100, y: 100 });
    expect(route.at(-1)).toEqual({ x: 420, y: 100 });
    expect(pathHits(route, [blocker], 13)).toBe(false);
    // Around, not a long detour: a few bends.
    expect(route.length).toBeLessThanOrEqual(6);
  });

  it('finds a way through a row of cards when there is a gap', () => {
    const row: Rect[] = [0, 1, 2, 3].map((i) => ({ x: 100 + i * 200, y: 200, w: 160, h: 90 }));
    const route = routeAround({ x: 400, y: 100 }, 'bottom', { x: 420, y: 400 }, 'top', row)!;
    expect(route).not.toBeNull();
    expect(pathHits(route, row, 13)).toBe(false);
  });

  it('gives up rather than draw through cards when an end is boxed in', () => {
    const wall: Rect = { x: 110, y: 60, w: 30, h: 80 };
    expect(routeAround({ x: 100, y: 100 }, 'right', { x: 400, y: 100 }, 'left', [wall])).toBeNull();
  });

  it('routes a crowded board quickly', () => {
    const cards: Rect[] = [];
    for (let i = 0; i < 8; i++) for (let j = 0; j < 8; j++) cards.push({ x: i * 220, y: j * 140, w: 168, h: 96 });
    const from = cards[0];
    const to = cards[63];
    const others = cards.slice(1, 63);
    const t0 = performance.now();
    const route = routeAround({ x: from.x + from.w, y: from.y + 48 }, 'right', { x: to.x, y: to.y + 48 }, 'left', others);
    expect(performance.now() - t0).toBeLessThan(150);
    expect(route).not.toBeNull();
    expect(pathHits(route!, others, 13)).toBe(false);
  });

  it('draws rounded bends and puts the label on the longest run', () => {
    const { d, label } = roundedPath(
      [
        { x: 0, y: 0 },
        { x: 100, y: 0 },
        { x: 100, y: 300 },
        { x: 140, y: 300 },
      ],
      12,
    );
    expect(d.startsWith('M 0 0 L 88 0 Q 100 0 100 12')).toBe(true);
    expect(d.endsWith('L 140 300')).toBe(true);
    expect(label).toEqual({ x: 100, y: 150 });
  });
});
