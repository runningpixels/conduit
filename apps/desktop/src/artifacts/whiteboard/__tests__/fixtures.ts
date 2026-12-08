import type { Board, BoardItem, BoardLink } from '../types';
import flowchart from '../__fixtures__/flowchart.json';
import architecture from '../__fixtures__/architecture.json';
import retro from '../__fixtures__/retro.json';
import mindmap from '../__fixtures__/mindmap.json';
import cluster from '../__fixtures__/cluster.json';

export const FIXTURES: Record<string, Board> = {
  flowchart: flowchart as unknown as Board,
  architecture: architecture as unknown as Board,
  retro: retro as unknown as Board,
  mindmap: mindmap as unknown as Board,
  cluster: cluster as unknown as Board,
};

export function board(items: BoardItem[], links: BoardLink[] = [], direction: Board['direction'] = 'TB'): Board {
  return { v: 1, title: 't', direction, rev: 1, lastModelRev: 1, items, links };
}

export const item = (id: string, type: BoardItem['type'] = 'box', extra: Partial<BoardItem> = {}): BoardItem => ({ id, type, text: id, ...extra });
export const link = (from: string, to: string, extra: Partial<BoardLink> = {}): BoardLink => ({ id: `${from}-${to}`, from, to, ...extra });
