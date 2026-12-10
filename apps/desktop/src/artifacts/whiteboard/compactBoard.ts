/// The board as text for the model, exactly as Rust's
/// `whiteboard::compact::compact` writes it for `read_whiteboard`: a header,
/// each frame with the items it contains, the loose items, then every arrow.
/// The chat puts the open board into the prompt in this form, so a turn can
/// edit it without a read round first.

import type { Board, BoardItem } from './types';

const quoted = (s: string): string => JSON.stringify(s);

function itemLine(item: BoardItem): string {
  return `${item.type} ${item.id} ${quoted(item.text)}${item.color ? ` [${item.color}]` : ''}`;
}

export function compactBoard(board: Board, artifactId: string): string {
  const out = [
    `Board ${quoted(board.title)} (artifact_id ${artifactId}, rev ${board.rev}, ${board.direction}, ${board.items.length} items, ${board.links.length} links)`,
  ];
  if (board.userChanges?.length) {
    out.push('The user changed since your last edit:');
    for (const c of board.userChanges) out.push(`  - ${c}`);
  }
  for (const frame of board.items.filter((i) => i.type === 'frame')) {
    const kids = board.items.filter((i) => i.parent === frame.id);
    out.push(`frame ${frame.id} ${quoted(frame.text)} contains:${kids.length ? '' : ' (empty)'}`);
    for (const kid of kids) out.push(`  ${itemLine(kid)}`);
  }
  for (const item of board.items) {
    if (item.type !== 'frame' && !item.parent) out.push(itemLine(item));
  }
  for (const link of board.links) {
    const label = link.label ? ` ${quoted(link.label)}` : '';
    const dashed = link.style === 'dashed' ? ' (dashed)' : '';
    const arrow = link.arrow === 'both' || link.arrow === 'none' ? ` (arrow ${link.arrow})` : '';
    out.push(`${link.from} -> ${link.to}${label}${dashed}${arrow}`);
  }
  return out.join('\n');
}
