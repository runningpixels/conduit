import { memo, useContext, useEffect, useRef } from 'react';
import { BaseEdge, EdgeLabelRenderer, Position, getSmoothStepPath, type EdgeProps } from '@xyflow/react';
import type { WbEdge } from '../boardToFlow';
import type { Side } from '../boardLayout';
import { WbEditContext } from './NodeParts';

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
  const { editingId, endEdit, textLabel } = useContext(WbEditContext);
  const editing = editingId === id;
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
      {editing ? (
        <EdgeLabelRenderer>
          <LabelEditor
            initial={link?.label ?? ''}
            ariaLabel={textLabel}
            x={labelX}
            y={labelY}
            onDone={(text) => endEdit(id, text)}
          />
        </EdgeLabelRenderer>
      ) : link?.label ? (
        <EdgeLabelRenderer>
          <div className="wb-edge-label nodrag nopan" style={{ transform: `translate(-50%, -50%) translate(${labelX}px, ${labelY}px)` }} title={link.label}>
            {link.label}
          </div>
        </EdgeLabelRenderer>
      ) : null}
    </>
  );
});

/** A one-line box over the wire for its label. Enter or leaving it keeps the text, Escape doesn't. */
function LabelEditor({ initial, ariaLabel, x, y, onDone }: { initial: string; ariaLabel: string; x: number; y: number; onDone: (text: string | null) => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const done = useRef(false);
  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);
  const finish = (text: string | null) => {
    if (done.current) return;
    done.current = true;
    onDone(text);
  };
  return (
    <input
      ref={ref}
      className="wb-edge-label wb-edge-label-input nodrag nopan"
      style={{ transform: `translate(-50%, -50%) translate(${x}px, ${y}px)` }}
      defaultValue={initial}
      maxLength={80}
      aria-label={ariaLabel}
      onKeyDown={(e) => {
        e.stopPropagation();
        if (e.key === 'Escape') {
          e.preventDefault();
          finish(null);
        } else if (e.key === 'Enter' && !e.nativeEvent.isComposing) {
          e.preventDefault();
          finish(e.currentTarget.value);
        }
      }}
      onBlur={(e) => finish(e.currentTarget.value)}
    />
  );
}
