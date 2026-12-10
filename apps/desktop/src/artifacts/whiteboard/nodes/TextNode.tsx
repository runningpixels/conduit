import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, NodeText } from './NodeParts';

/** Free text: no box, just the words. */
export const TextNode = memo(function TextNode({ data, selected }: NodeProps<WbNode>) {
  return (
    <NodeFrame item={data.item} className="wb-freetext" selected={selected}>
      <NodeText item={data.item} />
    </NodeFrame>
  );
});
