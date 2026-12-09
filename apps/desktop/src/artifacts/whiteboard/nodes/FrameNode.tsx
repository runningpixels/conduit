import { memo } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, colorClass } from './NodeParts';

/** A titled region; its children are separate nodes laid over it. Its title
 *  is another node (FrameTitleNode), drawn above the wires. */
export const FrameNode = memo(function FrameNode({ data }: NodeProps<WbNode>) {
  return <NodeFrame item={data.item} className="wb-frame" />;
});

/** A frame's title, on a ground of the frame's own colour so a wire passing
 *  under it does not run through the words. */
export const FrameTitleNode = memo(function FrameTitleNode({ data }: NodeProps<WbNode>) {
  return (
    <div className={`wb-frame-title-band ${colorClass(data.item)}`}>
      <span className="wb-frame-title" title={data.item.text}>
        {data.item.text}
      </span>
    </div>
  );
});
