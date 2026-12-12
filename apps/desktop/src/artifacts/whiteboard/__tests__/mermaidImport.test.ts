import { describe, expect, it } from 'vitest';
import { isMermaidFlowchart, parseMermaidFlowchart } from '../mermaidImport';
import { boardMermaid } from '../boardExport';
import type { Board } from '../types';

describe('parseMermaidFlowchart', () => {
  it('reads shapes, labels, link kinds and direction', () => {
    const b = parseMermaidFlowchart(`flowchart LR
      A[Start] --> B{Valid?}
      B -->|yes| C([Done])
      B -- no --> D[(Store)]
      C -.-> E((Hub))
      D --- E
      E <--> F(Rounded)
      F ==> G>Flag]
    `)!;
    expect(b.direction).toBe('LR');
    expect(b.items.map((i) => [i.id, i.type, i.text])).toEqual([
      ['a', 'box', 'Start'],
      ['b', 'diamond', 'Valid?'],
      ['c', 'pill', 'Done'],
      ['d', 'cylinder', 'Store'],
      ['e', 'ellipse', 'Hub'],
      ['f', 'rounded', 'Rounded'],
      ['g', 'box', 'Flag'],
    ]);
    expect(b.links).toEqual([
      { from: 'a', to: 'b' },
      { from: 'b', to: 'c', label: 'yes' },
      { from: 'b', to: 'd', label: 'no' },
      { from: 'c', to: 'e', style: 'dashed' },
      { from: 'd', to: 'e', arrow: 'none' },
      { from: 'e', to: 'f', arrow: 'both' },
      { from: 'f', to: 'g' },
    ]);
  });

  it('expands chains and & groups, skips styling and comments', () => {
    const b = parseMermaidFlowchart(`graph TD
      %% a comment
      classDef hot fill:#f00
      a & b --> c --> d
      class a hot
      style d fill:#0f0
      click d "https://example.com"
    `)!;
    expect(b.direction).toBe('TB');
    expect(b.items.map((i) => i.id)).toEqual(['a', 'b', 'c', 'd']);
    expect(b.links.map((l) => `${l.from}>${l.to}`)).toEqual(['a>c', 'b>c', 'c>d']);
  });

  it('turns subgraphs into frames and puts nodes inside them', () => {
    const b = parseMermaidFlowchart(`flowchart TB
      subgraph api [API layer]
        gw[Gateway] --> svc[Service]
      end
      subgraph "Data"
        db[(Postgres)]
      end
      svc --> db
      client --> api
    `)!;
    const byId = Object.fromEntries(b.items.map((i) => [i.id, i]));
    expect(byId.api).toMatchObject({ type: 'frame', text: 'API layer' });
    expect(byId.gw.parent).toBe('api');
    expect(byId.svc.parent).toBe('api');
    expect(byId.data).toMatchObject({ type: 'frame', text: 'Data' });
    expect(byId.db.parent).toBe('data');
    expect(byId.client.parent).toBeUndefined();
    expect(b.links).toContainEqual({ from: 'client', to: 'api' });
  });

  it('decodes quoted text, entities and line breaks; slugs and de-duplicates ids', () => {
    const b = parseMermaidFlowchart(`---
title: Order flow
---
flowchart LR
  Node1["Say #quot;hi#quot;<br/>twice"] --> node1["Lower"]
  Ünïcode --> 注文
`)!;
    expect(b.title).toBe('Order flow');
    expect(b.items.map((i) => [i.id, i.text])).toEqual([
      ['node1', 'Say "hi"\ntwice'],
      ['node1-2', 'Lower'],
      ['unicode', 'Ünïcode'],
      ['node', '注文'],
    ]);
  });

  it('reads a diagram a model wrote: quoted labels on every link form, dotted text links', () => {
    // From the 2026-12-11 live run (DeepSeek Flash), cut down.
    const b = parseMermaidFlowchart(`flowchart TD
    subgraph Finance["Finance"]
        D[Validate order and payment] --> E{Amount over $100?}
        E -- "No: $100 or less" --> F[Agent approves refund]
        H -->|"Approved"| I[Issue refund in ERP]
    end
    E -. "Over $100: second approver required" .-> G
`)!;
    expect(b.links).toEqual([
      { from: 'd', to: 'e' },
      { from: 'e', to: 'f', label: 'No: $100 or less' },
      { from: 'h', to: 'i', label: 'Approved' },
      { from: 'e', to: 'g', label: 'Over $100: second approver required', style: 'dashed' },
    ]);
    expect(b.items.find((i) => i.id === 'finance')).toMatchObject({ type: 'frame', text: 'Finance' });
  });

  it('says no to diagrams that are not flowcharts', () => {
    expect(parseMermaidFlowchart('sequenceDiagram\n  A->>B: hi')).toBeNull();
    expect(isMermaidFlowchart('sequenceDiagram\n  A->>B: hi')).toBe(false);
    expect(isMermaidFlowchart('%% note\nflowchart TD\n  a-->b')).toBe(true);
    expect(parseMermaidFlowchart('flowchart TD')).toBeNull();
  });

  it('reads back what Save as Mermaid writes', () => {
    const board: Board = {
      v: 1,
      title: 'Round trip',
      direction: 'LR',
      rev: 3,
      lastModelRev: 3,
      items: [
        { id: 'team', type: 'frame', text: 'Team "A"' },
        { id: 'end', type: 'diamond', text: 'Ship?', parent: 'team' },
        { id: 'db', type: 'cylinder', text: 'Store\nrows' },
        { id: 'p', type: 'pill', text: 'Go' },
      ],
      links: [
        { id: 'l1', from: 'end', to: 'db', label: 'yes', style: 'dashed' },
        { id: 'l2', from: 'db', to: 'p', arrow: 'both' },
        { id: 'l3', from: 'p', to: 'end', arrow: 'none' },
      ],
    };
    const back = parseMermaidFlowchart(boardMermaid(board))!;
    expect(back.direction).toBe('LR');
    const types = back.items.map((i) => [i.type, i.text]);
    expect(types).toContainEqual(['frame', 'Team "A"']);
    expect(types).toContainEqual(['diamond', 'Ship?']);
    expect(types).toContainEqual(['cylinder', 'Store\nrows']);
    expect(types).toContainEqual(['pill', 'Go']);
    const diamond = back.items.find((i) => i.type === 'diamond')!;
    const frame = back.items.find((i) => i.type === 'frame')!;
    expect(diamond.parent).toBe(frame.id);
    expect(back.links.map((l) => [l.label, l.style, l.arrow])).toEqual([
      ['yes', 'dashed', undefined],
      [undefined, undefined, 'both'],
      [undefined, undefined, 'none'],
    ]);
  });
});
