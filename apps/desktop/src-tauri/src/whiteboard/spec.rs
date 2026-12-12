//! The stored board (an artifact's `content_json`), mirrored by hand in
//! `src/artifacts/whiteboard/types.ts`. Items carry no position until a user
//! drags one (`pinned`); the renderer lays out the rest.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Most items on one board.
pub const MAX_ITEMS: usize = 300;
/// Most links on one board.
pub const MAX_LINKS: usize = 400;
/// Longest item text, in characters.
pub const MAX_TEXT: usize = 280;
/// Longest link label, in characters.
pub const MAX_LABEL: usize = 80;
/// Longest board title, in characters.
pub const MAX_TITLE: usize = 120;
/// Longest id, in characters.
pub const MAX_ID: usize = 40;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ItemType {
    Box,
    Rounded,
    Pill,
    Ellipse,
    Diamond,
    Cylinder,
    Sticky,
    Text,
    Frame,
}

impl ItemType {
    pub const ALL: [ItemType; 9] = [
        ItemType::Box,
        ItemType::Rounded,
        ItemType::Pill,
        ItemType::Ellipse,
        ItemType::Diamond,
        ItemType::Cylinder,
        ItemType::Sticky,
        ItemType::Text,
        ItemType::Frame,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ItemType::Box => "box",
            ItemType::Rounded => "rounded",
            ItemType::Pill => "pill",
            ItemType::Ellipse => "ellipse",
            ItemType::Diamond => "diamond",
            ItemType::Cylinder => "cylinder",
            ItemType::Sticky => "sticky",
            ItemType::Text => "text",
            ItemType::Frame => "frame",
        }
    }

    pub fn parse(s: &str) -> Option<ItemType> {
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Color {
    Gray,
    Yellow,
    Coral,
    Blue,
    Green,
    Violet,
    Teal,
}

impl Color {
    pub const ALL: [Color; 7] = [
        Color::Gray,
        Color::Yellow,
        Color::Coral,
        Color::Blue,
        Color::Green,
        Color::Violet,
        Color::Teal,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Color::Gray => "gray",
            Color::Yellow => "yellow",
            Color::Coral => "coral",
            Color::Blue => "blue",
            Color::Green => "green",
            Color::Violet => "violet",
            Color::Teal => "teal",
        }
    }

    pub fn parse(s: &str) -> Option<Color> {
        // "grey" is the same colour to most people.
        let s = if s == "grey" { "gray" } else { s };
        Self::ALL.into_iter().find(|c| c.as_str() == s)
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Direction {
    #[default]
    TB,
    LR,
}

impl Direction {
    pub fn as_str(self) -> &'static str {
        match self {
            Direction::TB => "TB",
            Direction::LR => "LR",
        }
    }

    /// LR for "LR" (any case) and the spellings models use for it; TB otherwise.
    pub fn parse_lenient(s: &str) -> Direction {
        match s.trim().to_ascii_uppercase().as_str() {
            "LR" | "RL" | "LEFT-RIGHT" | "HORIZONTAL" => Direction::LR,
            _ => Direction::TB,
        }
    }
}

/// The kind of board `create_whiteboard` started from. A retro starts with its
/// three columns; a mind map is laid out with branches on both sides of its
/// centre (`boardLayout.ts`); flowchart and architecture set the direction.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Template {
    Retro,
    Flowchart,
    Architecture,
    Mindmap,
}

impl Template {
    pub fn parse(s: &str) -> Option<Template> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace([' ', '-', '_'], "")
            .as_str()
        {
            "retro" | "retrospective" => Some(Template::Retro),
            "flowchart" | "flow" | "process" => Some(Template::Flowchart),
            "architecture" | "systemdiagram" => Some(Template::Architecture),
            "mindmap" => Some(Template::Mindmap),
            _ => None,
        }
    }

    /// Mind maps read left to right; the others top to bottom.
    pub fn direction(self) -> Direction {
        match self {
            Template::Mindmap => Direction::LR,
            _ => Direction::TB,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Author {
    Model,
    User,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LinkStyle {
    Solid,
    Dashed,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Arrow {
    End,
    Both,
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ItemType,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    /// The frame this item sits in (the model calls it `frame`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub h: Option<f64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<Author>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited_rev: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    pub id: String,
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Absent means solid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<LinkStyle>,
    /// Absent means end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrow: Option<Arrow>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Board {
    pub v: u32,
    pub title: String,
    #[serde(default)]
    pub direction: Direction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<Template>,
    #[serde(default)]
    pub rev: u64,
    #[serde(default)]
    pub last_model_rev: u64,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub links: Vec<Link>,
    /// The board as the model last left it, without positions: what the
    /// user's saves are compared with (`user::changes`). Absent on boards no
    /// model write has touched since this field was added.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_view: Option<ModelView>,
    /// What the user changed since the model's last write, one line each, for
    /// the model to read. Cleared by the model's next write.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub user_changes: Vec<String>,
}

/// An item as the model sees it: no position or size.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewItem {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ItemType,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ViewLink {
    pub from: String,
    pub to: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(rename_all = "camelCase")]
pub struct ModelView {
    #[serde(default)]
    pub items: Vec<ViewItem>,
    #[serde(default)]
    pub links: Vec<ViewLink>,
}

impl ModelView {
    pub fn of(board: &Board) -> ModelView {
        ModelView {
            items: board
                .items
                .iter()
                .map(|i| ViewItem {
                    id: i.id.clone(),
                    kind: i.kind,
                    text: i.text.clone(),
                    color: i.color,
                    parent: i.parent.clone(),
                })
                .collect(),
            links: board
                .links
                .iter()
                .map(|l| ViewLink {
                    from: l.from.clone(),
                    to: l.to.clone(),
                    label: l.label.clone(),
                })
                .collect(),
        }
    }
}

impl Board {
    pub fn empty(title: &str, direction: Direction) -> Board {
        Board {
            v: 1,
            title: title.to_string(),
            direction,
            template: None,
            rev: 0,
            last_model_rev: 0,
            items: Vec::new(),
            links: Vec::new(),
            model_view: None,
            user_changes: Vec::new(),
        }
    }

    /// Record a model write: the board as the model now knows it, and no
    /// outstanding user changes.
    pub fn mark_model_write(&mut self) {
        self.last_model_rev = self.rev;
        self.user_changes.clear();
        self.model_view = Some(ModelView::of(self));
    }

    /// A board as stored: every write went through `ops`, so a failure here
    /// means the content was changed outside the app or by a newer version.
    pub fn from_stored(value: &Value) -> Result<Board, String> {
        let board: Board = serde_json::from_value(value.clone())
            .map_err(|e| format!("This whiteboard can't be read: {e}"))?;
        if board.v != 1 {
            return Err(format!(
                "This whiteboard was saved by a newer version of the app (format {}).",
                board.v
            ));
        }
        Ok(board)
    }

    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).expect("a board always serialises")
    }

    pub fn item(&self, id: &str) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    pub fn item_mut(&mut self, id: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }
}

/// A valid item or link id: 1 to 40 lowercase ASCII letters, digits, dashes
/// or underscores (models write `escalate_q` as often as `escalate-q`).
pub fn is_valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= MAX_ID
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

/// `text` as a slug: lowercase ASCII letters, digits and dashes, at most 40
/// characters, no dashes at either end. Empty when nothing usable is left.
pub fn slug(text: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for c in text.chars().flat_map(|c| c.to_lowercase()) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            if dash && !out.is_empty() {
                out.push('-');
            }
            dash = false;
            out.push(c);
        } else {
            dash = true;
        }
        if out.len() >= MAX_ID {
            break;
        }
    }
    out.truncate(MAX_ID);
    out.trim_end_matches('-').to_string()
}

/// The first `max` characters of `s`.
pub fn clip(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_board_round_trips_in_the_stored_shape() {
        let stored = json!({
            "v": 1, "title": "Retro", "direction": "LR", "rev": 4, "lastModelRev": 3,
            "items": [
                { "id": "went-well", "type": "frame", "text": "Went well" },
                { "id": "s1", "type": "sticky", "text": "Shipped", "color": "yellow",
                  "parent": "went-well", "x": 10.0, "y": 20.0, "pinned": true,
                  "by": "user", "editedRev": 4 }
            ],
            "links": [{ "id": "l1", "from": "s1", "to": "went-well", "label": "x",
                        "style": "dashed", "arrow": "both" }]
        });
        let board = Board::from_stored(&stored).unwrap();
        assert_eq!(board.direction, Direction::LR);
        assert_eq!(board.items[1].parent.as_deref(), Some("went-well"));
        assert!(board.items[1].pinned);
        assert_eq!(board.to_value(), stored);
    }

    #[test]
    fn defaults_are_left_out_of_the_stored_shape() {
        let board = Board::from_stored(&json!({
            "v": 1, "title": "T",
            "items": [{ "id": "a", "type": "box", "text": "A" }],
            "links": [{ "id": "l", "from": "a", "to": "a" }]
        }))
        .unwrap();
        let v = board.to_value();
        assert_eq!(
            v["items"][0],
            json!({ "id": "a", "type": "box", "text": "A" })
        );
        assert_eq!(v["links"][0], json!({ "id": "l", "from": "a", "to": "a" }));
        assert_eq!(v["direction"], "TB");
        assert_eq!(v["lastModelRev"], 0);
    }

    #[test]
    fn a_newer_format_is_refused_with_a_reason() {
        let err = Board::from_stored(&json!({ "v": 2, "title": "T" })).unwrap_err();
        assert!(err.contains("newer version"), "{err}");
        assert!(Board::from_stored(&json!({ "title": "T" })).is_err());
    }

    #[test]
    fn ids_and_slugs() {
        assert!(is_valid_id("went-well"));
        assert!(is_valid_id("s1"));
        assert!(is_valid_id("escalate_q"));
        assert!(!is_valid_id(""));
        assert!(!is_valid_id("Went well"));
        assert!(!is_valid_id(&"a".repeat(41)));
        assert_eq!(slug("API Gateway"), "api-gateway");
        assert_eq!(slug("  --Ünïcode & co.!  "), "n-code-co");
        assert_eq!(slug("日本"), "");
        assert_eq!(slug(&"ab ".repeat(30)).len(), 40);
        assert!(!slug(&"ab ".repeat(30)).ends_with('-'));
    }

    #[test]
    fn names_parse() {
        assert_eq!(ItemType::parse("cylinder"), Some(ItemType::Cylinder));
        assert_eq!(ItemType::parse("circle"), None);
        assert_eq!(Color::parse("grey"), Some(Color::Gray));
        assert_eq!(Color::parse("#ff0000"), None);
        assert_eq!(Direction::parse_lenient("lr"), Direction::LR);
        assert_eq!(Direction::parse_lenient("down"), Direction::TB);
    }
}
