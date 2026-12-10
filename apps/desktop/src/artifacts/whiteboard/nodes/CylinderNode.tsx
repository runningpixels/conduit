import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, NodeText } from './NodeParts';

const CAP = 9;

export const CylinderNode = memo(function CylinderNode({ data, selected }: NodeProps<WbNode>) {
  const { item, w, h } = data;
  const rx = w / 2 - 1;
  return (
    <NodeFrame item={item} className="wb-svg-shape wb-cylinder" selected={selected}>
      <svg className="wb-svg" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden="true">
        <path className="wb-fill" d={`M1,${CAP + 1} v${h - 2 * CAP - 2} a${rx},${CAP} 0 0 0 ${w - 2},0 v${-(h - 2 * CAP - 2)}`} />
        <ellipse className="wb-fill" cx={w / 2} cy={CAP + 1} rx={rx} ry={CAP} />
      </svg>
      <NodeText item={item} className="wb-text-cylinder" />
    </NodeFrame>
  );
});
