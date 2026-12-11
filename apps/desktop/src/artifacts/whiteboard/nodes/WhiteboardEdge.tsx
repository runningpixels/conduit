import { memo, useContext, useEffect, useMemo, useRef } from 'react';
import { BaseEdge, EdgeLabelRenderer, Position, type EdgeProps } from '@xyflow/react';
import type { WbEdge } from '../boardToFlow';
import type { Side } from '../boardLayout';
import { WbEditContext, WbObstacles } from './NodeParts';
import { wirePath } from '../wireRoute';

const SIDE: Partial<Record<Position, Side>> = {
  [Position.Top]: 'top',
  [Position.Bottom]: 'bottom',
  [Position.Left]: 'left',
  [Position.Right]: 'right',
};

/** DOM id of the arrowhead marker the renderer defines once per board. */
export const ARROW_ID = 'wb-arrow';

/**
 * A wire between two cards' sides (`wirePath`): the smoothstep the layout
 * planned, whose `stepPosition` keeps wires that share a gap side by side and
 * their labels apart, or the way around when that would run behind a card.
 */
export const WhiteboardEdge = memo(function WhiteboardEdge(props: EdgeProps<WbEdge>) {
  const { id, source, target, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition, data, selected } = props;
  const link = data?.link;
  const cards = useContext(WbObstacles);
  const { d: path, label } = useMemo(() => {
    const others = [...cards].filter(([cid]) => cid !== source && cid !== target).map(([, r]) => r);
    return wirePath(
      { x: sourceX, y: sourceY },
      data?.sourceSide ?? SIDE[sourcePosition] ?? 'bottom',
      { x: targetX, y: targetY },
      data?.targetSide ?? SIDE[targetPosition] ?? 'top',
      data?.stepPosition ?? 0.5,
      others,
    );
  }, [cards, data, source, target, sourceX, sourceY, targetX, targetY, sourcePosition, targetPosition]);
  const labelX = label.x;
  const labelY = label.y;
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
