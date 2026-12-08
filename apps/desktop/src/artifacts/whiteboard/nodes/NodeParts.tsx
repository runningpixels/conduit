/// Pieces every whiteboard node shares: the four connection points an edge can
/// attach to, the colour class, and the text block.

import { Handle, Position } from '@xyflow/react';
import type { ReactNode } from 'react';
import type { BoardItem, ItemColor } from '../types';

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

const SIDES = [
  ['top', Position.Top],
  ['bottom', Position.Bottom],
  ['left', Position.Left],
  ['right', Position.Right],
] as const;

/** Both a source and a target at each side, under the id of that side: an edge picks the side it leaves or enters by. */
export function Handles() {
  return (
    <>
      {SIDES.flatMap(([id, position]) => [
        <Handle key={`s-${id}`} id={id} type="source" position={position} isConnectable={false} className="wb-handle" />,
        <Handle key={`t-${id}`} id={id} type="target" position={position} isConnectable={false} className="wb-handle" />,
      ])}
    </>
  );
}

export function NodeText({ text, className }: { text: string; className?: string }) {
  return <div className={className ? `wb-text ${className}` : 'wb-text'}>{text}</div>;
}

export function NodeFrame({ item, className, children }: { item: BoardItem; className: string; children?: ReactNode }) {
  return (
    <div className={`wb-node ${className} ${colorClass(item)}`} title={item.text}>
      {children}
      <Handles />
    </div>
  );
}
