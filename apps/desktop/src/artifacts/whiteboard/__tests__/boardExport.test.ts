import { describe, expect, it } from 'vitest';
import { boardMermaid, boardSvg, mix, sidePoint, type Palette } from '../boardExport';
import { layoutBoard } from '../boardLayout';
import { ITEM_COLORS, type Board, type ItemColor } from '../types';
import { FIXTURES } from './fixtures';
import { parseMermaidFlowchart } from '../mermaidImport';
import { REFUND_LIVE } from './refundLive';

const palette: Palette = {
  bg: '#101010',
  ink: '#eeeeee',
  ink2: '#bbbbbb',
  ink3: '#888888',
  font: '"Inter", system-ui',
  colors: Object.fromEntries(ITEM_COLORS.map((c) => [c, { fill: '#222222', line: '#444444', ink: '#dddddd' }])) as Record<ItemColor, { fill: string; line: string; ink: string }>,
};

const board = (items: Board['items'], links: Board['links'] = [], direction: Board['direction'] = 'TB'): Board => ({
  v: 1,
  title: 'T',
  direction,
  rev: 1,
  lastModelRev: 1,
  items,
  links,
});

describe('a board as SVG', () => {
  it('draws every card, frame, wire and label in the palette, escaped, sized to the board', () => {
    const b = board(
      [
        { id: 'f', type: 'frame', text: 'Team <A>' },
        { id: 'a', type: 'box', text: 'Start & go', parent: 'f' },
        { id: 'b', type: 'diamond', text: 'Ok?' },
        { id: 'c', type: 'cylinder', text: 'DB' },
      ],
      [
        { id: 'l1', from: 'a', to: 'b', label: 'next "step"' },
        { id: 'l2', from: 'b', to: 'c', style: 'dashed', arrow: 'both' },
      ],
    );
    const laid = layoutBoard(b);
    const { svg, width, height } = boardSvg(laid, palette, 'My <board>');
    expect(svg.startsWith('<svg xmlns="http://www.w3.org/2000/svg"')).toBe(true);
    expect(width).toBeGreaterThanOrEqual(Math.ceil(laid.bounds.w + 64));
    expect(height).toBeGreaterThanOrEqual(Math.ceil(laid.bounds.h + 64));
    expect(svg).toContain('<title>My &lt;board&gt;</title>');
    expect(svg).toContain('Team &lt;A&gt;');
    expect(svg).toContain('Start &amp; go');
    expect(svg).toContain('next &quot;step&quot;');
    expect(svg).toContain('<polygon');
    expect(svg).toContain('stroke-dasharray="6 5"');
    expect(svg).toContain('marker-start="url(#wb-arrow)"');
    expect(svg).toContain('font-family="&quot;Inter&quot;, system-ui"');
    expect(svg).not.toMatch(/var\(--/);
    // Well-formed XML.
    const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
    expect(doc.getElementsByTagName('parsererror')).toHaveLength(0);
  });

  it('draws every fixture board as valid XML', () => {
    for (const [name, b] of Object.entries(FIXTURES)) {
      const { svg } = boardSvg(layoutBoard(b), palette, name);
      const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
      expect(doc.getElementsByTagName('parsererror'), name).toHaveLength(0);
    }
  });

  it('holds wires and labels that reach past the cards (live-run refund board)', () => {
    const parsed = parseMermaidFlowchart(REFUND_LIVE)!;
    const b = board(
      parsed.items,
      parsed.links.map((l, i) => ({ id: `l${i}`, ...l })),
    );
    for (const [name, one] of [['refund', b], ...Object.entries(FIXTURES)] as const) {
      const { svg } = boardSvg(layoutBoard(one), palette, name);
      const doc = new DOMParser().parseFromString(svg, 'image/svg+xml');
      const [vx, vy, vw, vh] = doc.documentElement.getAttribute('viewBox')!.split(' ').map(Number);
      for (const r of Array.from(doc.getElementsByTagName('rect'))) {
        const x = Number(r.getAttribute('x'));
        const y = Number(r.getAttribute('y'));
        expect(x, name).toBeGreaterThanOrEqual(vx);
        expect(y, name).toBeGreaterThanOrEqual(vy);
        expect(x + Number(r.getAttribute('width')), name).toBeLessThanOrEqual(vx + vw + 0.01);
        expect(y + Number(r.getAttribute('height')), name).toBeLessThanOrEqual(vy + vh + 0.01);
      }
    }
  });

  it('meets cards at the middle of a side, and mixes colours like color-mix', () => {
    const r = { x: 10, y: 20, w: 100, h: 40 };
    expect(sidePoint(r, 'top')).toEqual({ x: 60, y: 20 });
    expect(sidePoint(r, 'right')).toEqual({ x: 110, y: 40 });
    expect(mix('#ffffff', 0.4, '#000000')).toBe('#666666');
    expect(mix('rgba(255, 0, 0, 0.5)', 1, '#000000')).toBe('#800000');
  });
});

describe('a board as Mermaid', () => {
  it('writes a flowchart with subgraphs, shapes, labels, dashes and arrow kinds', () => {
    const b = board(
      [
        { id: 'grp', type: 'frame', text: 'Backend' },
        { id: 'api-gw', type: 'rounded', text: 'API "gateway"', parent: 'grp' },
        { id: 'db', type: 'cylinder', text: 'Postgres' },
        { id: 'end', type: 'pill', text: 'Done' },
        { id: 'q', type: 'diamond', text: 'Two\nlines' },
      ],
      [
        { id: 'l1', from: 'api-gw', to: 'db', label: 'SQL' },
        { id: 'l2', from: 'db', to: 'end', style: 'dashed' },
        { id: 'l3', from: 'end', to: 'q', arrow: 'none' },
        { id: 'l4', from: 'q', to: 'api-gw', arrow: 'both' },
      ],
      'LR',
    );
    expect(boardMermaid(b)).toBe(
      [
        'flowchart LR',
        '  db[("Postgres")]',
        '  n_end(["Done"])',
        '  q{"Two<br/>lines"}',
        '  subgraph grp["Backend"]',
        '    api_gw("API #quot;gateway#quot;")',
        '  end',
        '  api_gw -->|"SQL"| db',
        '  db -.-> n_end',
        '  n_end --- q',
        '  q <--> api_gw',
        '',
      ].join('\n'),
    );
  });

  it('keeps ids unique after cleaning them', () => {
    const out = boardMermaid(board([{ id: 'a-b', type: 'box', text: 'x' }, { id: 'a_b', type: 'box', text: 'y' }]));
    expect(out).toContain('a_b["x"]');
    expect(out).toContain('a_b_2["y"]');
  });
});
