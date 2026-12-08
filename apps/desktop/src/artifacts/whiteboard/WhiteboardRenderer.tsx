/// Read-only canvas for `whiteboard` artifacts. `artifact.contentJson` is a
/// `Board` (types.ts); `boardLayout.ts` positions it, and React Flow draws it:
/// pan, zoom, fit, mini-map. Nothing can be dragged, connected or deleted here.
/// The view refits when the board changes (its `rev`) or another board opens.

import '@xyflow/react/dist/style.css';
import './whiteboard.css';
import { memo, useEffect, useMemo, type ReactElement } from 'react';
import { Background, Controls, MiniMap, ReactFlow, ReactFlowProvider, useReactFlow, type NodeTypes, type EdgeTypes } from '@xyflow/react';
import type { Artifact } from '../../ipc/contracts';
import { useT } from '../../i18n';
import { boardToFlow, type WbNode } from './boardToFlow';
import { parseBoard } from './parseBoard';
import { CylinderNode } from './nodes/CylinderNode';
import { DiamondNode } from './nodes/DiamondNode';
import { FrameNode, FrameTitleNode } from './nodes/FrameNode';
import { ShapeNode } from './nodes/ShapeNode';
import { StickyNode } from './nodes/StickyNode';
import { TextNode } from './nodes/TextNode';
import { ARROW_ID, WhiteboardEdge } from './nodes/WhiteboardEdge';

const NODE_TYPES: NodeTypes = {
  wbShape: ShapeNode,
  wbDiamond: DiamondNode,
  wbCylinder: CylinderNode,
  wbSticky: StickyNode,
  wbText: TextNode,
  wbFrame: FrameNode,
  wbFrameTitle: FrameTitleNode,
};
const EDGE_TYPES: EdgeTypes = { wbEdge: WhiteboardEdge };
/** React Flow 13 reads a bare number as pixels; a percentage is a share of the pane. */
const FIT = { padding: '6%', minZoom: 0.1, maxZoom: 1.25 } as const;
const PRO_OPTIONS = { hideAttribution: true } as const;
/** A small board fits the panel whole; a map would only cover part of it. */
const MINIMAP_MIN_ITEMS = 30;

/** Colour of a node in the mini-map, from its item colour class. A frame's
 *  title node is part of the frame there: not drawn. */
const MINIMAP_COLOR = (n: WbNode): string =>
  n.type === 'wbFrameTitle' ? 'transparent' : `var(--wb-${n.data.item.color ?? (n.data.item.type === 'sticky' ? 'yellow' : 'gray')}-line)`;

function Canvas({ artifact }: { artifact: Artifact }): ReactElement {
  const t = useT();
  const board = useMemo(() => parseBoard(artifact.contentJson), [artifact.contentJson]);
  const flow = useMemo(() => (board && board.items.length ? boardToFlow(board) : null), [board]);
  const { fitView } = useReactFlow();
  const fitKey = `${artifact.id}:${board?.rev ?? 0}:${flow?.nodes.length ?? 0}`;

  useEffect(() => {
    if (!flow) return undefined;
    const frame = requestAnimationFrame(() => void fitView({ ...FIT, duration: 0 }));
    return () => cancelAnimationFrame(frame);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- refit on a new board or revision only, not on every fitView identity
  }, [fitKey]);

  if (!flow) {
    return (
      <div className="wb-empty" role="status">
        {t('artifacts.whiteboard.empty')}
      </div>
    );
  }
  return (
    <>
      <svg className="wb-defs" width="0" height="0" aria-hidden="true">
        <defs>
          <marker id={ARROW_ID} viewBox="0 0 10 10" refX="9" refY="5" markerWidth="8" markerHeight="8" orient="auto-start-reverse">
            <path className="wb-arrowhead" d="M0,0 L10,5 L0,10 z" />
          </marker>
        </defs>
      </svg>
      <ReactFlow
        nodes={flow.nodes}
        edges={flow.edges}
        nodeTypes={NODE_TYPES}
        edgeTypes={EDGE_TYPES}
        nodesDraggable={false}
        nodesConnectable={false}
        edgesReconnectable={false}
        elementsSelectable
        deleteKeyCode={null}
        selectionKeyCode={null}
        multiSelectionKeyCode={null}
        fitView
        fitViewOptions={FIT}
        minZoom={FIT.minZoom}
        maxZoom={2}
        proOptions={PRO_OPTIONS}
        aria-label={artifact.title ?? board?.title}
      >
        <Background gap={22} size={1} />
        <Controls showInteractive={false} />
        {board && board.items.length >= MINIMAP_MIN_ITEMS ? (
          <MiniMap pannable zoomable nodeColor={MINIMAP_COLOR} nodeStrokeWidth={0} />
        ) : null}
      </ReactFlow>
    </>
  );
}

function WhiteboardRendererImpl({ artifact }: { artifact: Artifact }): ReactElement {
  return (
    <div className="wb-canvas">
      <ReactFlowProvider>
        <Canvas artifact={artifact} />
      </ReactFlowProvider>
    </div>
  );
}

export const WhiteboardRenderer = memo(WhiteboardRendererImpl);
