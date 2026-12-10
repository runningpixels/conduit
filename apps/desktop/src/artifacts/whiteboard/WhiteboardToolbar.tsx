/// The editable board's toolbar: add a sticky, box, text or frame; with items
/// selected, their colour and shape and Delete; then Undo, Redo and Tidy up.

import type { ReactElement, ReactNode } from 'react';
import { useT } from '../../i18n';
import { TrashIcon } from '../../icons';
import { COLOR_CLASS } from './nodes/NodeParts';
import { ITEM_COLORS, type ItemColor, type ItemType } from './types';

/** The shapes an item can be switched to (a frame stays a frame). */
const SHAPES: readonly ItemType[] = ['sticky', 'box', 'rounded', 'pill', 'ellipse', 'diamond', 'cylinder', 'text'];

const ADD: readonly ItemType[] = ['sticky', 'box', 'text', 'frame'];

function Glyph({ children }: { children: ReactNode }) {
  return (
    <svg viewBox="0 0 24 24" width="16" height="16" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      {children}
    </svg>
  );
}

const ADD_GLYPH: Record<string, ReactElement> = {
  sticky: (
    <Glyph>
      <path d="M5 4h14v10l-5 6H5z" />
      <path d="M14 20v-6h5" />
    </Glyph>
  ),
  box: (
    <Glyph>
      <rect x="4" y="6" width="16" height="12" rx="1.5" />
    </Glyph>
  ),
  text: (
    <Glyph>
      <path d="M6 6h12M12 6v13" />
    </Glyph>
  ),
  frame: (
    <Glyph>
      <rect x="3.5" y="4.5" width="17" height="15" rx="1.5" strokeDasharray="3 2.5" />
      <path d="M7 8.5h6" />
    </Glyph>
  ),
};

const UNDO = (
  <Glyph>
    <path d="M9 14 4 9l5-5" />
    <path d="M4 9h10a6 6 0 0 1 0 12h-3" />
  </Glyph>
);
const REDO = (
  <Glyph>
    <path d="m15 14 5-5-5-5" />
    <path d="M20 9H10a6 6 0 0 0 0 12h3" />
  </Glyph>
);
const TIDY = (
  <Glyph>
    <rect x="4" y="4" width="6" height="6" rx="1" />
    <rect x="14" y="4" width="6" height="6" rx="1" />
    <rect x="4" y="14" width="6" height="6" rx="1" />
    <rect x="14" y="14" width="6" height="6" rx="1" />
  </Glyph>
);

export interface WhiteboardToolbarProps {
  /** Items selected (links don't count): shows colour and shape. */
  selection: number;
  /** Anything selected, links included: shows Delete. */
  anySelected: boolean;
  canUndo: boolean;
  canRedo: boolean;
  /** Some item has a place the user gave it. */
  canTidy: boolean;
  onAdd: (type: ItemType) => void;
  onColor: (color: ItemColor) => void;
  onShape: (type: ItemType) => void;
  onDelete: () => void;
  onUndo: () => void;
  onRedo: () => void;
  onTidy: () => void;
}

export function WhiteboardToolbar(p: WhiteboardToolbarProps): ReactElement {
  const t = useT();
  const button = (label: string, icon: ReactNode, onClick: () => void, disabled = false) => (
    <button type="button" className="wb-tool" aria-label={label} title={label} onClick={onClick} disabled={disabled}>
      {icon}
    </button>
  );
  return (
    <div className="wb-toolbar" role="toolbar" aria-label={t('artifacts.whiteboard.toolbar')}>
      {ADD.map((type) => button(t(`artifacts.whiteboard.add.${type}`), ADD_GLYPH[type], () => p.onAdd(type)))}
      {p.selection > 0 ? (
        <>
          <span className="wb-tool-sep" aria-hidden="true" />
          <div className="wb-swatches" role="group" aria-label={t('artifacts.whiteboard.colour')}>
            {ITEM_COLORS.map((c) => (
              <button
                key={c}
                type="button"
                className={`wb-swatch ${COLOR_CLASS[c]}`}
                aria-label={t(`artifacts.whiteboard.colours.${c}`)}
                title={t(`artifacts.whiteboard.colours.${c}`)}
                onClick={() => p.onColor(c)}
              />
            ))}
          </div>
          <select
            className="wb-shape-select"
            aria-label={t('artifacts.whiteboard.shape')}
            title={t('artifacts.whiteboard.shape')}
            value=""
            onChange={(e) => {
              if (e.target.value) p.onShape(e.target.value as ItemType);
            }}
          >
            <option value="" disabled>
              {t('artifacts.whiteboard.shape')}
            </option>
            {SHAPES.map((s) => (
              <option key={s} value={s}>
                {t(`artifacts.whiteboard.shapes.${s}`)}
              </option>
            ))}
          </select>
        </>
      ) : null}
      {p.anySelected ? button(t('artifacts.whiteboard.delete'), <TrashIcon width={16} height={16} />, p.onDelete) : null}
      <span className="wb-tool-sep" aria-hidden="true" />
      {button(t('artifacts.whiteboard.undo'), UNDO, p.onUndo, !p.canUndo)}
      {button(t('artifacts.whiteboard.redo'), REDO, p.onRedo, !p.canRedo)}
      {button(t('artifacts.whiteboard.tidy'), TIDY, p.onTidy, !p.canTidy)}
    </div>
  );
}
