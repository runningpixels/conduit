import { memo } from 'react';
import { BaseEdge, EdgeLabelRenderer, Position, getSmoothStepPath, type EdgeProps } from '@xyflow/react';
import type { WbEdge } from '../boardToFlow';
import type { Side } from '../boardLayout';

const POSITION: Record<Side, Position> = {
  top: Position.Top,
  bottom: Position.Bottom,
  left: Position.Left,
  right: Position.Right,
};

/** Radius of a wire's bends, in canvas units (an SVG path, not CSS). */
const CORNER = 12;

/** DOM id of the arrowhead marker the renderer defines once per board. */
export const ARROW_ID = 'wb-arrow';

/**
 * A smoothstep wire. `stepPosition` (from the layout) moves where it bends so
 * wires sharing a gap run side by side and their labels stay apart; the label
 * sits on the bend.
 */
export const WhiteboardEdge = memo(function WhiteboardEdge(props: EdgeProps<WbEdge>) {
  const { id, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, data, selected } = props;
  const link = data?.link;
  const [path, labelX, labelY] = getSmoothStepPath({
    sourceX,
    sourceY,
    targetX,
    targetY,
    sourcePosition: data ? POSITION[data.sourceSide] : sourcePosition,
    targetPosition: data ? POSITION[data.targetSide] : targetPosition,
    borderRadius: CORNER,
    offset: 22,
    stepPosition: data?.stepPosition ?? 0.5,
  });
  const arrow = link?.arrow ?? 'end';
  const marker = `url(#${ARROW_ID})`;
  const cls = `wb-edge${link?.style === 'dashed' ? ' wb-edge-dashed' : ''}${selected ? ' wb-edge-selected' : ''}`;
  return (
    <>
      <BaseEdge
        id={id}
        path={path}
        className={cls}
        markerEnd={arrow === 'end' || arrow === 'both' ? marker : undefined}
        markerStart={arrow === 'both' ? marker : undefined}
        interactionWidth={14}
      />
      {link?.label ? (
        <EdgeLabelRenderer>
          <div className="wb-edge-label nodrag nopan" style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }} title={link.label}>
            {link.label}
          </div>
        </EdgeLabelRenderer>
      ) : null}
    </>
  );
});
