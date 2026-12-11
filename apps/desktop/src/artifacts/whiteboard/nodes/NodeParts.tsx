/// Pieces every whiteboard node shares: the four connection points an edge can
/// attach to, the colour class, the text block (a text box while the user
/// edits it) and the resize frame of a selected node.

import { createContext, useContext, useEffect, useRef, type KeyboardEvent, type ReactNode } from 'react';
import { Handle, NodeResizer, Position } from '@xyflow/react';
import type { BoardItem, ItemColor } from '../types';
import type { Rect } from '../wireRoute';

/** One class per colour, written out so the stylesheet's dead-rule check sees them. */
export const COLOR_CLASS: Record<ItemColor, string> = {
  gray: 'wb-c-gray',
  yellow: 'wb-c-yellow',
  coral: 'wb-c-coral',
  blue: 'wb-c-blue',
  green: 'wb-c-green',
  violet: 'wb-c-violet',
  teal: 'wb-c-teal',
};

export function colorClass(item: BoardItem): string {
  return COLOR_CLASS[item.color ?? (item.type === 'sticky' ? 'yellow' : 'gray')];
}

/** What a node may do on an editable board. The read-only default does nothing. */
export interface WbEdit {
  editable: boolean;
  /** The item whose text (a frame's title) is being typed, if any. */
  editingId: string | null;
  startEdit: (id: string) => void;
  /** Ends the edit; `text` null leaves the text as it was. */
  endEdit: (id: string, text: string | null) => void;
  resized: (id: string, r: { x: number; y: number; w: number; h: number }) => void;
  /** Accessible name of the text box. */
  textLabel: string;
}

const READ_ONLY: WbEdit = {
  editable: false,
  editingId: null,
  startEdit: () => {},
  endEdit: () => {},
  resized: () => {},
  textLabel: '',
};

export const WbEditContext = createContext<WbEdit>(READ_ONLY);

/** Where every card sits (board coordinates, frames left out), for wires to go around. */
export const WbObstacles = createContext<ReadonlyMap<string, Rect>>(new Map());

const SIDES = [
  ['top', Position.Top],
  ['bottom', Position.Bottom],
  ['left', Position.Left],
  ['right', Position.Right],
] as const;

/**
 * Both a source and a target at each side, under the id of that side: an edge
 * picks the side it leaves or enters by. On an editable board they show on
 * hover, and dragging from one to another item draws a link.
 */
export function Handles() {
  const { editable } = useContext(WbEditContext);
  return (
    <>
      {SIDES.flatMap(([id, position]) => [
        <Handle key={`s-${id}`} id={id} type="source" position={position} isConnectable={editable} className="wb-handle" />,
        <Handle key={`t-${id}`} id={id} type="target" position={position} isConnectable={editable} className="wb-handle" />,
      ])}
    </>
  );
}

/**
 * Text typed into an item. Enter (or leaving the box) keeps it, Shift+Enter
 * starts a new line, Escape puts the old text back. Keys stay in the box: the
 * board's shortcuts and the panel's Escape don't see them.
 */
export function TextEditor({ item, className, single }: { item: BoardItem; className?: string; single?: boolean }) {
  const { endEdit, textLabel } = useContext(WbEditContext);
  const ref = useRef<HTMLTextAreaElement>(null);
  const done = useRef(false);
  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.focus();
    el.select();
  }, []);
  const finish = (text: string | null) => {
    if (done.current) return;
    done.current = true;
    endEdit(item.id, text);
  };
  const onKeyDown = (e: KeyboardEvent<HTMLTextAreaElement>) => {
    e.stopPropagation();
    if (e.key === 'Escape') {
      e.preventDefault();
      finish(null);
    } else if (e.key === 'Enter' && (single || !e.shiftKey) && !e.nativeEvent.isComposing) {
      e.preventDefault();
      finish(e.currentTarget.value);
    }
  };
  return (
    <textarea
      ref={ref}
      className={`wb-text-input nodrag nopan nowheel${className ? ` ${className}` : ''}`}
      defaultValue={item.text}
      maxLength={280}
      aria-label={textLabel}
      onKeyDown={onKeyDown}
      onBlur={(e) => finish(e.currentTarget.value)}
    />
  );
}

export function NodeText({ item, className }: { item: BoardItem; className?: string }) {
  const { editingId } = useContext(WbEditContext);
  if (editingId === item.id) return <TextEditor item={item} className={className} />;
  return <div className={className ? `wb-text ${className}` : 'wb-text'}>{item.text}</div>;
}

const MIN = { w: 48, h: 32 };

export function NodeFrame({
  item,
  className,
  selected,
  children,
}: {
  item: BoardItem;
  className: string;
  selected?: boolean;
  children?: ReactNode;
}) {
  const { editable, resized } = useContext(WbEditContext);
  return (
    <div className={`wb-node ${className} ${colorClass(item)}`} title={item.text}>
      {editable ? (
        <NodeResizer
          isVisible={Boolean(selected)}
          minWidth={item.type === 'frame' ? 160 : MIN.w}
          minHeight={item.type === 'frame' ? 100 : MIN.h}
          lineClassName="wb-resize-line"
          handleClassName="wb-resize-handle"
          onResizeEnd={(_e, p) => resized(item.id, { x: p.x, y: p.y, w: p.width, h: p.height })}
        />
      ) : null}
      {children}
      <Handles />
    </div>
  );
}
