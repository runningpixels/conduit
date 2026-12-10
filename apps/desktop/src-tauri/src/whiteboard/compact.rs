//! The board as text for the model (`read_whiteboard`): a header line, each
//! frame with the items it contains, the loose items, then every arrow.
//!
//! ```text
//! Board "Sprint 14 retro" (artifact_id a1, rev 3, TB, 5 items, 1 links)
//! frame went-well "Went well" contains:
//!   sticky s1 "Shipped search" [yellow]
//! pill start "Customer asks"
//! start -> valid "Yes"
//! ```

use super::spec::{Arrow, Board, Item, ItemType, LinkStyle};

fn quoted(s: &str) -> String {
    serde_json::to_string(s).expect("a string always serialises")
}

fn item_line(item: &Item) -> String {
    let color = item
        .color
        .map(|c| format!(" [{}]", c.as_str()))
        .unwrap_or_default();
    format!(
        "{} {} {}{color}",
        item.kind.as_str(),
        item.id,
        quoted(&item.text)
    )
}

pub fn compact(board: &Board, artifact_id: &str) -> String {
    let mut out = vec![format!(
        "Board {} (artifact_id {artifact_id}, rev {}, {}, {} items, {} links)",
        quoted(&board.title),
        board.rev,
        board.direction.as_str(),
        board.items.len(),
        board.links.len()
    )];
    if !board.user_changes.is_empty() {
        out.push("The user changed since your last edit:".to_string());
        out.extend(board.user_changes.iter().map(|c| format!("  - {c}")));
    }
    for frame in board.items.iter().filter(|i| i.kind == ItemType::Frame) {
        let kids: Vec<&Item> = board
            .items
            .iter()
            .filter(|i| i.parent.as_deref() == Some(frame.id.as_str()))
            .collect();
        let empty = if kids.is_empty() { " (empty)" } else { "" };
        out.push(format!(
            "frame {} {} contains:{empty}",
            frame.id,
            quoted(&frame.text)
        ));
        out.extend(kids.into_iter().map(|k| format!("  {}", item_line(k))));
    }
    out.extend(
        board
            .items
            .iter()
            .filter(|i| i.kind != ItemType::Frame && i.parent.is_none())
            .map(item_line),
    );
    for link in &board.links {
        let label = link
            .label
            .as_deref()
            .map(|l| format!(" {}", quoted(l)))
            .unwrap_or_default();
        let dashed = if link.style == Some(LinkStyle::Dashed) {
            " (dashed)"
        } else {
            ""
        };
        let arrow = match link.arrow {
            Some(Arrow::Both) => " (arrow both)",
            Some(Arrow::None) => " (arrow none)",
            _ => "",
        };
        out.push(format!(
            "{} -> {}{label}{dashed}{arrow}",
            link.from, link.to
        ));
    }
    out.join("\n")
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::whiteboard::ops::create;

    #[test]
    fn frames_list_their_items_then_loose_items_then_links() {
        let board = create(
            "Sprint \"14\"",
            None,
            Some(&json!([
                { "id": "went-well", "type": "frame", "text": "Went well" },
                { "id": "todo", "type": "frame", "text": "Actions" },
                { "id": "s1", "type": "sticky", "text": "Shipped", "color": "yellow", "frame": "went-well" },
                { "id": "start", "type": "pill", "text": "Start" },
                { "id": "end", "type": "pill", "text": "End" }
            ])),
            Some(&json!([
                { "from": "start", "to": "end", "label": "Yes", "style": "dashed", "arrow": "both" },
                { "from": "end", "to": "s1" }
            ])),
        )
        .board;
        assert_eq!(
            compact(&board, "art-1"),
            [
                "Board \"Sprint \\\"14\\\"\" (artifact_id art-1, rev 1, TB, 5 items, 2 links)",
                "frame went-well \"Went well\" contains:",
                "  sticky s1 \"Shipped\" [yellow]",
                "frame todo \"Actions\" contains: (empty)",
                "pill start \"Start\"",
                "pill end \"End\"",
                "start -> end \"Yes\" (dashed) (arrow both)",
                "end -> s1",
            ]
            .join("\n")
        );
    }

    #[test]
    fn the_users_changes_come_right_after_the_header() {
        let mut board = create(
            "Flow",
            None,
            Some(&json!([{ "id": "a", "type": "box", "text": "A" }])),
            None,
        )
        .board;
        board.user_changes = vec!["edited a: now \"A2\"".into(), "removed box b \"B\"".into()];
        let text = compact(&board, "x");
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[1..4],
            [
                "The user changed since your last edit:",
                "  - edited a: now \"A2\"",
                "  - removed box b \"B\"",
            ]
        );
    }
}
