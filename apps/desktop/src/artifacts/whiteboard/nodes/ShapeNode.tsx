import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, NodeText } from './NodeParts';

/** Box, rounded, pill and ellipse: a bordered div, the corner radius set by class. */
const SHAPE_CLASS = {
  box: 'wb-shape wb-box',
  rounded: 'wb-shape wb-rounded',
  pill: 'wb-shape wb-pill',
  ellipse: 'wb-shape wb-ellipse',
} as const;

export const ShapeNode = memo(function ShapeNode({ data, selected }: NodeProps<WbNode>) {
  const { item } = data;
  const cls = SHAPE_CLASS[item.type as keyof typeof SHAPE_CLASS] ?? SHAPE_CLASS.box;
  return (
    <NodeFrame item={item} className={cls} selected={selected}>
      <NodeText item={item} />
    </NodeFrame>
  );
});
