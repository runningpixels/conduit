import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, NodeText } from './NodeParts';

export const DiamondNode = memo(function DiamondNode({ data, selected }: NodeProps<WbNode>) {
  const { item, w, h } = data;
  return (
    <NodeFrame item={item} className="wb-svg-shape wb-diamond" selected={selected}>
      <svg className="wb-svg" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden="true">
        <polygon className="wb-fill" points={`${w / 2},1 ${w - 1},${h / 2} ${w / 2},${h - 1} 1,${h / 2}`} />
      </svg>
      <NodeText item={item} className="wb-text-inset" />
    </NodeFrame>
  );
});
