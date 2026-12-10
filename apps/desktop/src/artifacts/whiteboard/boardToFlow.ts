/// A laid-out board as React Flow nodes and edges. Frames come first (a parent
/// must precede its children) and their children carry `parentId` with a
/// position relative to the frame. With `editable`, items can be dragged,
/// connected and deleted, and links deleted; the renderer turns what React Flow
/// reports into board changes (boardEdits.ts).

import type { Edge, Node } from '@xyflow/react';
import { layoutBoard, type LaidOutBoard, type Side } from './boardLayout';
import type { Board, BoardItem, BoardLink, ItemType } from './types';

export type WbNodeKind = 'wbShape' | 'wbDiamond' | 'wbCylinder' | 'wbSticky' | 'wbText' | 'wbFrame' | 'wbFrameTitle';

/** Id of the node that draws a frame's title, above the wires (see laidOutToFlow). */
export const frameTitleId = (frameId: string): string => `${frameId}::title`;
/** The board item a canvas node stands for: a frame's title node is the frame. */
export const itemIdOf = (nodeId: string): string => nodeId.replace(/::title$/, '');
/** Height of a frame's title band, in canvas units: the layout keeps children below it. */
const TITLE_BAND = 44;

export const NODE_KIND: Record<ItemType, WbNodeKind> = {
  box: 'wbShape',
  rounded: 'wbShape',
  pill: 'wbShape',
  ellipse: 'wbShape',
  diamond: 'wbDiamond',
  cylinder: 'wbCylinder',
  sticky: 'wbSticky',
  text: 'wbText',
  frame: 'wbFrame',
};

export interface WbNodeData extends Record<string, unknown> {
  item: BoardItem;
  w: number;
  h: number;
}

export interface WbEdgeData extends Record<string, unknown> {
  link: BoardLink;
  sourceSide: Side;
  targetSide: Side;
  stepPosition: number;
}

export type WbNode = Node<WbNodeData>;
export type WbEdge = Edge<WbEdgeData>;

export function laidOutToFlow(laid: LaidOutBoard, editable = false): { nodes: WbNode[]; edges: WbEdge[] } {
  const nodes: WbNode[] = laid.items.map((l) => ({
    id: l.id,
    type: NODE_KIND[l.item.type],
    position: l.parent ? { x: l.relX, y: l.relY } : { x: l.x, y: l.y },
    ...(l.parent ? { parentId: l.parent } : {}),
    width: l.w,
    height: l.h,
    style: { width: l.w, height: l.h },
    draggable: editable,
    connectable: editable,
    deletable: editable,
    // A frame sits behind everything, its children above it.
    zIndex: l.item.type === 'frame' ? 0 : 1,
    data: { item: l.item, w: l.w, h: l.h },
  }));
  // A frame's title is its own node, drawn above the wires: a wire into a
  // frame crosses the top of it, and would run through the title's words.
  const titles: WbNode[] = laid.items
    .filter((l) => l.item.type === 'frame')
    .map((l) => ({
      id: frameTitleId(l.id),
      type: 'wbFrameTitle',
      position: { x: 0, y: 0 },
      parentId: l.id,
      width: l.w,
      height: TITLE_BAND,
      style: { width: l.w, height: TITLE_BAND, pointerEvents: 'none' },
      draggable: false,
      connectable: false,
      deletable: false,
      selectable: false,
      focusable: false,
      zIndex: 3,
      data: { item: l.item, w: l.w, h: TITLE_BAND },
    }));
  const edges: WbEdge[] = laid.links.map((l) => ({
    id: l.id,
    type: 'wbEdge',
    source: l.link.from,
    target: l.link.to,
    sourceHandle: l.sourceSide,
    targetHandle: l.targetSide,
    deletable: editable,
    reconnectable: false,
    focusable: true,
    data: { link: l.link, sourceSide: l.sourceSide, targetSide: l.targetSide, stepPosition: l.stepPosition },
  }));
  return { nodes: [...nodes, ...titles], edges };
}

export function boardToFlow(board: Board, editable = false): { nodes: WbNode[]; edges: WbEdge[]; laid: LaidOutBoard } {
  const laid = layoutBoard(board);
  return { ...laidOutToFlow(laid, editable), laid };
}
