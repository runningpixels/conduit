import { beforeAll, describe, expect, it } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import type { Artifact } from '../../../ipc/contracts';
import { installReactFlowStubs } from '../../../test/reactFlowStubs';
import { WhiteboardRenderer } from '../WhiteboardRenderer';
import { LazyWhiteboardRenderer } from '../LazyWhiteboardRenderer';
import { FIXTURES } from './fixtures';

beforeAll(installReactFlowStubs);

const artifact = (contentJson: unknown): Artifact => ({
  id: 'a1',
  conversationId: 'c1',
  kind: 'whiteboard' as Artifact['kind'],
  title: 'Board',
  createdAt: '2026-12-08T00:00:00Z',
  contentJson,
});

describe('WhiteboardRenderer', () => {
  it.each(Object.entries(FIXTURES))('draws every item of the %s fixture', (_n, b) => {
    const { container } = render(<WhiteboardRenderer artifact={artifact(b)} />);
    for (const i of b.items) expect(container.querySelector(`.react-flow__node[data-id="${i.id}"]`), i.id).not.toBeNull();
    expect(container.querySelector('.react-flow__controls')).not.toBeNull();
  });

  it('shows the mini-map only on a board too big to take in at once', () => {
    const small = render(<WhiteboardRenderer artifact={artifact(FIXTURES.retro)} />);
    expect(small.container.querySelector('.react-flow__minimap')).toBeNull();
    small.unmount();
    const big = {
      ...FIXTURES.cluster,
      items: Array.from({ length: 30 }, (_, n) => ({ id: `n${n}`, type: 'sticky' as const, text: `Note ${n}` })),
      links: [],
    };
    const { container } = render(<WhiteboardRenderer artifact={artifact(big)} />);
    expect(container.querySelector('.react-flow__minimap')).not.toBeNull();
  });

  it('shows the full text of a node on hover', () => {
    const b = FIXTURES.flowchart;
    const { container } = render(<WhiteboardRenderer artifact={artifact(b)} />);
    const first = b.items[0];
    expect(container.querySelector(`.react-flow__node[data-id="${first.id}"] [title="${first.text}"]`)).not.toBeNull();
  });

  it('keeps nodes from being dragged or connected', () => {
    const { container } = render(<WhiteboardRenderer artifact={artifact(FIXTURES.flowchart)} />);
    expect(container.querySelector('.react-flow__node.draggable')).toBeNull();
    expect(container.querySelector('.react-flow__handle.connectable')).toBeNull();
  });

  it.each([null, undefined, 'junk', { items: [] }, { v: 1, items: [], links: [] }])('shows an empty state for %j', (content) => {
    const { container } = render(<WhiteboardRenderer artifact={artifact(content)} />);
    expect(container.querySelector('.wb-empty')).not.toBeNull();
    expect(container.querySelector('.react-flow')).toBeNull();
  });

  it('loads through the lazy wrapper', async () => {
    const { container } = render(<LazyWhiteboardRenderer artifact={artifact(FIXTURES.cluster)} />);
    await waitFor(() => expect(container.querySelector('.react-flow')).not.toBeNull());
    expect(screen.queryByRole('alert')).toBeNull();
  });
});
