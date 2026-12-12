/// A whiteboard artifact's content (`contentJson`, kind `whiteboard`), as Rust
/// `whiteboard::spec::Board` stores it (serde camelCase). Hand-written: Rust
/// is the source of truth and validates every write, so the renderer can trust
/// the shape but must still tolerate unknown fields and missing optional ones.
///
/// The model never gives positions or sizes: an item without `x`/`y` is laid
/// out by `boardLayout.ts`. A user drag sets `x`/`y` and `pinned` (boardEdits.ts).

export type ItemType = 'box' | 'rounded' | 'pill' | 'ellipse' | 'diamond' | 'cylinder' | 'sticky' | 'text' | 'frame';

export type ItemColor = 'gray' | 'yellow' | 'coral' | 'blue' | 'green' | 'violet' | 'teal';

export const ITEM_TYPES: readonly ItemType[] = [
  'box',
  'rounded',
  'pill',
  'ellipse',
  'diamond',
  'cylinder',
  'sticky',
  'text',
  'frame',
];

export const ITEM_COLORS: readonly ItemColor[] = ['gray', 'yellow', 'coral', 'blue', 'green', 'violet', 'teal'];

export type BoardTemplate = 'retro' | 'flowchart' | 'architecture' | 'mindmap';

export interface BoardItem {
  /** Readable slug, `[a-z0-9_-]{1,40}`, unique among items and links. */
  id: string;
  type: ItemType;
  /** At most 280 characters. For a frame, its title. */
  text: string;
  /** Absent: stickies draw yellow, everything else gray. */
  color?: ItemColor;
  /** Id of the frame this item sits in. Always a frame; frames never have one. */
  parent?: string;
  x?: number;
  y?: number;
  w?: number;
  h?: number;
  pinned?: boolean;
  /** Who last touched the item. */
  by?: 'model' | 'user';
  /** Board `rev` of the item's last user edit. */
  editedRev?: number;
}

export interface BoardLink {
  id: string;
  from: string;
  to: string;
  label?: string;
  /** Absent means solid. */
  style?: 'solid' | 'dashed';
  /** Absent means end. */
  arrow?: 'end' | 'both' | 'none';
}

export interface Board {
  v: 1;
  title: string;
  /** Auto-layout direction: top to bottom or left to right. */
  direction: 'TB' | 'LR';
  /** What kind of board the model started (`create_whiteboard`'s template).
   *  A mind map's branches are laid out on both sides of its centre. */
  template?: BoardTemplate;
  /** Bumped on every save (model or user). */
  rev: number;
  /** `rev` of the model's last write. */
  lastModelRev: number;
  items: BoardItem[];
  links: BoardLink[];
  /** What the user changed since the model's last write, one line each (Rust
   *  `user::changes`); the model reads them. Written only by Rust. */
  userChanges?: string[];
}
