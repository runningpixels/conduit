/// React Flow and dagre are only needed once a whiteboard opens, so the
/// renderer loads on demand. This is what `selectRenderer` registers.

import { lazy, Suspense, type ReactElement } from 'react';
import type { WhiteboardRendererProps } from './WhiteboardRenderer';

const Renderer = lazy(() => import('./WhiteboardRenderer').then((m) => ({ default: m.WhiteboardRenderer })));

export function LazyWhiteboardRenderer(props: WhiteboardRendererProps): ReactElement {
  return (
    <Suspense fallback={<div className="artifact-skeleton" role="status" />}>
      <Renderer {...props} />
    </Suspense>
  );
}
