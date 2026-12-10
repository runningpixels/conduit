import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, NodeText } from './NodeParts';

export const StickyNode = memo(function StickyNode({ data, selected }: NodeProps<WbNode>) {
  return (
    <NodeFrame item={data.item} className="wb-sticky" selected={selected}>
      <NodeText item={data.item} className="wb-text-start" />
    </NodeFrame>
  );
});
