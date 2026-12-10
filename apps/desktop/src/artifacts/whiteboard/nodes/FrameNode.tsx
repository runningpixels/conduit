import { memo, useContext } from 'react';
import type { NodeProps } from '@xyflow/react';
import type { WbNode } from '../boardToFlow';
import { NodeFrame, TextEditor, WbEditContext, colorClass } from './NodeParts';

/** A titled region; its children are separate nodes laid over it. Its title
 *  is another node (FrameTitleNode), drawn above the wires. */
export const FrameNode = memo(function FrameNode({ data, selected }: NodeProps<WbNode>) {
  return <NodeFrame item={data.item} className="wb-frame" selected={selected} />;
});

/** A frame's title, on a ground of the frame's own colour so a wire passing
 *  under it does not run through the words. While the user renames the
 *  frame, a one-line text box. */
export const FrameTitleNode = memo(function FrameTitleNode({ data }: NodeProps<WbNode>) {
  const { editingId } = useContext(WbEditContext);
  const editing = editingId === data.item.id;
  return (
    <div className={`wb-frame-title-band ${colorClass(data.item)}${editing ? ' wb-frame-title-editing' : ''}`}>
      {editing ? (
        <TextEditor item={data.item} className="wb-frame-title-input" single />
      ) : (
        <span className="wb-frame-title" title={data.item.text}>
          {data.item.text}
        </span>
      )}
    </div>
  );
});
