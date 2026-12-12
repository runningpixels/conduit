//! Applying the model's input to a board. Nothing the model sends is refused
//! outright: valid parts apply, and everything that was wrong, fixed up or
//! dropped comes back as `problems` (at most 20) for the model to fix in its
//! next call, as a spreadsheet write returns its formula errors.
//!
//! The model calls an item's group `frame`; it is stored as `parent`. A
//! `parent` from the model is read the same way.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use super::spec::{
    clip, is_valid_id, slug, Arrow, Author, Board, Color, Direction, Item, ItemType, Link,
    LinkStyle, Template, MAX_ITEMS, MAX_LABEL, MAX_LINKS, MAX_TEXT, MAX_TITLE,
};

/// Most problems reported at once.
pub const MAX_PROBLEMS: usize = 20;

/// What one write did: the board after it and what the model should fix.
#[derive(Debug)]
pub struct Applied {
    pub board: Board,
    pub problems: Vec<String>,
}

struct Ctx {
    board: Board,
    problems: Vec<String>,
    /// Problems past the cap, counted so the result can say so.
    more: usize,
    /// Ids of items added in this call (empty-frame check).
    added: HashSet<String>,
    /// Ids the model gave that weren't valid, and the id each item got
    /// instead, so links and frames written with the given id still land.
    renamed: HashMap<String, String>,
}

/// A JSON scalar as text: strings as they are, numbers and booleans written
/// out, anything else empty.
fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Bool(b)) => b.to_string(),
        _ => String::new(),
    }
}

/// A string field, None when absent or null.
fn opt_text(obj: &Value, key: &str) -> Option<String> {
    match obj.get(key) {
        None | Some(Value::Null) => None,
        other => Some(text_of(other)),
    }
}

/// The item's frame as the model sent it: `frame`, else `parent`. Some("")
/// means "no frame".
fn frame_field(obj: &Value) -> Option<String> {
    opt_text(obj, "frame").or_else(|| opt_text(obj, "parent"))
}

impl Ctx {
    fn new(board: Board) -> Ctx {
        Ctx {
            board,
            problems: Vec::new(),
            more: 0,
            added: HashSet::new(),
            renamed: HashMap::new(),
        }
    }

    /// The item `id` refers to: an id renamed in this call maps to its new
    /// id, and an id that isn't on the board but whose slug is ("API
    /// Gateway" for `api-gateway`) maps to that. Anything else is returned
    /// as given, for the caller to report.
    fn resolve(&self, id: &str) -> String {
        if let Some(to) = self.renamed.get(id) {
            return to.clone();
        }
        if self.board.item(id).is_none() {
            let slugged = slug(id);
            if !slugged.is_empty() && self.board.item(&slugged).is_some() {
                return slugged;
            }
        }
        id.to_string()
    }

    fn problem(&mut self, msg: impl Into<String>) {
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(msg.into());
        } else {
            self.more += 1;
        }
    }

    fn id_taken(&self, id: &str) -> bool {
        self.board.items.iter().any(|i| i.id == id) || self.board.links.iter().any(|l| l.id == id)
    }

    /// `base`, or `base-2`, `base-3`... whichever is free first.
    fn free_id(&self, base: &str) -> String {
        let base = if base.is_empty() { "item" } else { base };
        if !self.id_taken(base) {
            return base.to_string();
        }
        (2..)
            .map(|n| {
                let suffix = format!("-{n}");
                let keep = super::spec::MAX_ID - suffix.len();
                format!("{}{suffix}", clip(base, keep).trim_end_matches('-'))
            })
            .find(|candidate| !self.id_taken(candidate))
            .expect("an unbounded range always finds a free id")
    }

    fn add_item(&mut self, raw: &Value) {
        if !raw.is_object() {
            self.problem("an item is not an object; it was skipped");
            return;
        }
        let given = text_of(raw.get("id"));
        let text = text_of(raw.get("text"));
        if self.board.items.len() >= MAX_ITEMS {
            self.problem(format!(
                "the board has the most items it can hold ({MAX_ITEMS}); \"{given}\" was not added"
            ));
            return;
        }
        let id = if !is_valid_id(&given) {
            let base = if given.is_empty() { &text } else { &given };
            let id = self.free_id(&slug(base));
            if given.is_empty() {
                self.problem(format!("an item had no id; used \"{id}\""));
            } else {
                self.problem(format!(
                    "id \"{given}\" is not a lowercase slug (a-z, 0-9, - or _); used \"{id}\" (links and frames that use \"{given}\" were pointed at it)"
                ));
                self.renamed.insert(given, id.clone());
            }
            id
        } else if self.id_taken(&given) {
            let id = self.free_id(&given);
            self.problem(format!("duplicate id \"{given}\"; added as \"{id}\""));
            id
        } else {
            given
        };
        let type_name = opt_text(raw, "type").unwrap_or_default();
        let kind = if type_name.is_empty() {
            ItemType::Box
        } else {
            ItemType::parse(&type_name.to_ascii_lowercase()).unwrap_or_else(|| {
                self.problem(format!("{id}: unknown type \"{type_name}\"; used box"));
                ItemType::Box
            })
        };
        let text = self.checked_text(&id, kind, text);
        let color = self.checked_color(&id, opt_text(raw, "color"));
        let parent = frame_field(raw).filter(|f| !f.is_empty());
        self.added.insert(id.clone());
        self.board.items.push(Item {
            id,
            kind,
            text,
            color,
            parent,
            x: None,
            y: None,
            w: None,
            h: None,
            pinned: false,
            by: Some(Author::Model),
            edited_rev: None,
        });
    }

    fn checked_text(&mut self, id: &str, kind: ItemType, text: String) -> String {
        if text.trim().is_empty() && kind != ItemType::Frame {
            self.problem(format!("{id}: empty text"));
        }
        if text.chars().count() > MAX_TEXT {
            self.problem(format!("{id}: text cut to {MAX_TEXT} characters"));
            return clip(&text, MAX_TEXT);
        }
        text
    }

    fn checked_color(&mut self, id: &str, color: Option<String>) -> Option<Color> {
        let name = color.filter(|c| !c.is_empty())?;
        let parsed = Color::parse(&name.to_ascii_lowercase());
        if parsed.is_none() {
            self.problem(format!(
                "{id}: unknown color \"{name}\"; use gray, yellow, coral, blue, green, violet or teal"
            ));
        }
        parsed
    }

    fn add_link(&mut self, raw: &Value) {
        if !raw.is_object() {
            self.problem("a link is not an object; it was skipped");
            return;
        }
        if self.board.links.len() >= MAX_LINKS {
            self.problem(format!(
                "the board has the most links it can hold ({MAX_LINKS}); the link was not added"
            ));
            return;
        }
        let from = text_of(raw.get("from"));
        let to = text_of(raw.get("to"));
        if from.is_empty() || to.is_empty() {
            self.problem("a link needs both from and to");
            return;
        }
        if from == to {
            self.problem(format!("link {from} -> {to}: an item can't link to itself"));
            return;
        }
        let given = text_of(raw.get("id"));
        let id = if is_valid_id(&given) && !self.id_taken(&given) {
            given
        } else {
            let base = format!("l-{}-{}", slug(&from), slug(&to));
            self.free_id(clip(&base, super::spec::MAX_ID).trim_end_matches('-'))
        };
        let label = opt_text(raw, "label")
            .map(|l| clip(l.trim(), MAX_LABEL))
            .filter(|l| !l.is_empty());
        let style = match opt_text(raw, "style").as_deref() {
            None | Some("") | Some("solid") => None,
            Some("dashed") | Some("dotted") => Some(LinkStyle::Dashed),
            Some(other) => {
                self.problem(format!(
                    "link {from} -> {to}: unknown style \"{other}\"; use solid or dashed"
                ));
                None
            }
        };
        let arrow = match opt_text(raw, "arrow").as_deref() {
            None | Some("") | Some("end") => None,
            Some("both") => Some(Arrow::Both),
            Some("none") => Some(Arrow::None),
            Some(other) => {
                self.problem(format!(
                    "link {from} -> {to}: unknown arrow \"{other}\"; use end, both or none"
                ));
                None
            }
        };
        self.board.links.push(Link {
            id,
            from,
            to,
            label,
            style,
            arrow,
        });
    }

    fn linked(&self, a: &str, b: &str) -> bool {
        self.board
            .links
            .iter()
            .any(|l| (l.from == a && l.to == b) || (l.from == b && l.to == a))
    }

    /// Checks that need the whole board: every `parent` is a frame (frames
    /// don't nest), frames made in this call aren't empty, links point at
    /// items that exist, and no link is there twice.
    fn finish(&mut self) {
        // Point frames and links written with a renamed or unslugged id at
        // the item first, so the checks below see what the model meant.
        for n in 0..self.board.items.len() {
            if let Some(parent) = self.board.items[n].parent.clone() {
                self.board.items[n].parent = Some(self.resolve(&parent));
            }
        }
        for n in 0..self.board.links.len() {
            let from = self.resolve(&self.board.links[n].from);
            let to = self.resolve(&self.board.links[n].to);
            self.board.links[n].from = from;
            self.board.links[n].to = to;
        }
        for n in 0..self.board.items.len() {
            let (id, kind, Some(parent)) = (
                self.board.items[n].id.clone(),
                self.board.items[n].kind,
                self.board.items[n].parent.clone(),
            ) else {
                continue;
            };
            let parent_kind = self.board.item(&parent).map(|p| p.kind);
            let message = match parent_kind {
                None => Some(format!(
                    "{id}: frame \"{parent}\" doesn't exist; {id} was put at the top level"
                )),
                // Mind maps: models set the "frame" to the idea above as well
                // as drawing the arrow. The arrow already says it; drop quietly.
                Some(pk) if pk != ItemType::Frame && self.linked(&id, &parent) => None,
                Some(pk) if pk != ItemType::Frame => Some(format!(
                    "{id}: \"{parent}\" is a {}, not a frame; use an arrow to connect them instead",
                    pk.as_str()
                )),
                Some(_) if kind == ItemType::Frame => {
                    Some(format!("{id}: frames can't go inside frames"))
                }
                Some(_) => continue,
            };
            self.board.items[n].parent = None;
            if let Some(message) = message {
                self.problem(message);
            }
        }
        let empty_new_frames: Vec<String> = self
            .board
            .items
            .iter()
            .filter(|f| f.kind == ItemType::Frame && self.added.contains(&f.id))
            .filter(|f| {
                !self
                    .board
                    .items
                    .iter()
                    .any(|i| i.parent.as_deref() == Some(f.id.as_str()))
            })
            .map(|f| f.id.clone())
            .collect();
        for id in empty_new_frames {
            self.problem(format!(
                "frame {id} is empty (fine if the user will fill it in; otherwise set frame: \"{id}\" on its items)"
            ));
        }
        let links = std::mem::take(&mut self.board.links);
        let mut kept: Vec<Link> = Vec::with_capacity(links.len());
        for link in links {
            let missing = [&link.from, &link.to]
                .into_iter()
                .find(|id| self.board.item(id).is_none())
                .cloned();
            if let Some(missing) = missing {
                self.problem(format!(
                    "link {} -> {}: {missing} doesn't exist; link dropped",
                    link.from, link.to
                ));
                continue;
            }
            if link.from == link.to {
                self.problem(format!(
                    "link {} -> {}: an item can't link to itself",
                    link.from, link.to
                ));
                continue;
            }
            if kept.iter().any(|k| k.from == link.from && k.to == link.to) {
                continue;
            }
            kept.push(link);
        }
        self.board.links = kept;
    }

    fn done(mut self) -> Applied {
        if self.more > 0 {
            let more = self.more;
            self.problems
                .push(format!("... and {more} more problems like these"));
        }
        Applied {
            board: self.board,
            problems: self.problems,
        }
    }
}

fn array(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

/// Ids from `ids`, or a single `id`.
fn ids_of(op: &Value) -> Vec<String> {
    let ids: Vec<String> = array(op.get("ids"))
        .iter()
        .map(|v| text_of(Some(v)))
        .filter(|s| !s.is_empty())
        .collect();
    if ids.is_empty() {
        opt_text(op, "id")
            .filter(|s| !s.is_empty())
            .into_iter()
            .collect()
    } else {
        ids
    }
}

/// A new board from `create_whiteboard`'s arguments. The model's first write
/// is rev 1.
pub fn create(
    title: &str,
    direction: Option<&str>,
    items: Option<&Value>,
    links: Option<&Value>,
) -> Applied {
    create_from(title, direction, None, items, links)
}

/// The columns a retro starts with when the model gives none of its own.
const RETRO_COLUMNS: [(&str, &str, &str); 3] = [
    ("went-well", "What went well", "green"),
    ("to-improve", "To improve", "coral"),
    ("actions", "Action items", "blue"),
];

/// `create` with `create_whiteboard`'s `template`: it sets the direction
/// when none is given, and a retro without frames starts with
/// `RETRO_COLUMNS` (items may name them as their frame).
pub fn create_from(
    title: &str,
    direction: Option<&str>,
    template: Option<&str>,
    items: Option<&Value>,
    links: Option<&Value>,
) -> Applied {
    let template_name = template.map(str::trim).filter(|t| !t.is_empty());
    let template = template_name.and_then(Template::parse);
    let direction = direction
        .filter(|d| !d.trim().is_empty())
        .map(Direction::parse_lenient)
        .or(template.map(Template::direction))
        .unwrap_or_default();
    let title = clip(title.trim(), MAX_TITLE);
    let mut board = Board::empty(&title, direction);
    board.template = template;
    let mut ctx = Ctx::new(board);
    if let (Some(name), None) = (template_name, template) {
        ctx.problem(format!(
            "unknown template \"{name}\"; use retro, flowchart, architecture or mindmap"
        ));
    }
    let items = array(items);
    let has_frames = items
        .iter()
        .any(|i| opt_text(i, "type").is_some_and(|t| t.eq_ignore_ascii_case("frame")));
    if template == Some(Template::Retro) && !has_frames {
        for (id, text, color) in RETRO_COLUMNS {
            ctx.add_item(
                &serde_json::json!({ "id": id, "type": "frame", "text": text, "color": color }),
            );
        }
    } else if items.is_empty() {
        ctx.problem("no items given; the board is empty");
    }
    for item in items {
        ctx.add_item(item);
    }
    for link in array(links) {
        ctx.add_link(link);
    }
    ctx.finish();
    ctx.board.rev = 1;
    ctx.board.mark_model_write();
    ctx.done()
}

/// `edit_whiteboard`'s ops applied in order to `board` (the latest stored
/// version, with whatever the user changed). Errors only when there are no
/// ops at all; then nothing is saved.
pub fn edit(board: &Board, ops: &Value) -> Result<Applied, String> {
    let ops = array(Some(ops));
    if ops.is_empty() {
        return Err(
            "ops must be a non-empty list, such as [{\"op\": \"add\", \"items\": [...]}]".into(),
        );
    }
    let mut ctx = Ctx::new(board.clone());
    for (n, op) in ops.iter().enumerate() {
        let name = opt_text(op, "op").unwrap_or_default();
        let at = format!("op {} ({name})", n + 1);
        match name.as_str() {
            "add" => {
                let (items, links) = (array(op.get("items")), array(op.get("links")));
                if items.is_empty() && links.is_empty() {
                    ctx.problem(format!("{at}: nothing to add (give items and/or links)"));
                }
                for item in items {
                    ctx.add_item(item);
                }
                for link in links {
                    ctx.add_link(link);
                }
            }
            "update" => {
                let id = ctx.resolve(&opt_text(op, "id").unwrap_or_default());
                if ctx.board.item(&id).is_none() {
                    ctx.problem(format!("{at}: no item \"{id}\""));
                    continue;
                }
                let text = opt_text(op, "text");
                let kind = opt_text(op, "type").filter(|t| !t.is_empty());
                let color = opt_text(op, "color");
                let frame = frame_field(op);
                let text = text.map(|t| {
                    let kind = ctx.board.item(&id).map(|i| i.kind).unwrap_or(ItemType::Box);
                    ctx.checked_text(&id, kind, t)
                });
                let kind = kind.and_then(|t| {
                    let parsed = ItemType::parse(&t.to_ascii_lowercase());
                    if parsed.is_none() {
                        ctx.problem(format!("{at}: unknown type \"{t}\""));
                    }
                    parsed
                });
                let color = ctx.checked_color(&id, color);
                let item = ctx.board.item_mut(&id).expect("checked above");
                if let Some(text) = text {
                    item.text = text;
                }
                if let Some(kind) = kind {
                    item.kind = kind;
                }
                if let Some(color) = color {
                    item.color = Some(color);
                }
                if let Some(frame) = frame {
                    item.parent = Some(frame).filter(|f| !f.is_empty());
                }
                item.by = Some(Author::Model);
            }
            "remove" => {
                let ids: HashSet<String> = ids_of(op).iter().map(|id| ctx.resolve(id)).collect();
                if ids.is_empty() {
                    ctx.problem(format!("{at}: give ids to remove"));
                }
                let mut unknown: Vec<&String> = ids.iter().filter(|id| !ctx.id_taken(id)).collect();
                unknown.sort();
                for id in unknown {
                    ctx.problem(format!("{at}: no item \"{id}\""));
                }
                // A removed frame's items stay, at the top level.
                for item in &mut ctx.board.items {
                    if item.parent.as_ref().is_some_and(|p| ids.contains(p)) {
                        item.parent = None;
                    }
                }
                ctx.board.items.retain(|i| !ids.contains(&i.id));
                ctx.board.links.retain(|l| {
                    !ids.contains(&l.id) && !ids.contains(&l.from) && !ids.contains(&l.to)
                });
            }
            "link" => ctx.add_link(op),
            "unlink" => {
                let id = opt_text(op, "id").filter(|s| !s.is_empty());
                let from = ctx.resolve(&text_of(op.get("from")));
                let to = ctx.resolve(&text_of(op.get("to")));
                let before = ctx.board.links.len();
                ctx.board.links.retain(|l| match &id {
                    Some(id) => &l.id != id,
                    None => !(l.from == from && l.to == to),
                });
                if ctx.board.links.len() == before {
                    let which = id.unwrap_or_else(|| format!("{from} -> {to}"));
                    ctx.problem(format!("{at}: no link {which}"));
                }
            }
            "move" => {
                let frame = frame_field(op).unwrap_or_default();
                let ids: Vec<String> = ids_of(op).iter().map(|id| ctx.resolve(id)).collect();
                if ids.is_empty() {
                    ctx.problem(format!("{at}: give ids to move"));
                }
                for id in ids {
                    match ctx.board.item_mut(&id) {
                        Some(item) => {
                            item.parent = Some(frame.clone()).filter(|f| !f.is_empty());
                            item.by = Some(Author::Model);
                        }
                        None => ctx.problem(format!("{at}: no item \"{id}\"")),
                    }
                }
            }
            "arrange" => {
                for item in &mut ctx.board.items {
                    item.x = None;
                    item.y = None;
                    item.pinned = false;
                }
            }
            "set" => {
                if let Some(title) = opt_text(op, "title").filter(|t| !t.trim().is_empty()) {
                    ctx.board.title = clip(title.trim(), MAX_TITLE);
                }
                if let Some(direction) = opt_text(op, "direction").filter(|d| !d.is_empty()) {
                    ctx.board.direction = Direction::parse_lenient(&direction);
                }
            }
            _ => ctx.problem(format!(
                "{at}: unknown op; use add, update, remove, link, unlink, move, arrange or set"
            )),
        }
    }
    ctx.finish();
    ctx.board.rev += 1;
    ctx.board.mark_model_write();
    Ok(ctx.done())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn retro() -> Board {
        create(
            "Retro",
            None,
            Some(&json!([
                { "id": "went-well", "type": "frame", "text": "Went well" },
                { "id": "to-improve", "type": "frame", "text": "To improve" },
                { "id": "s1", "type": "sticky", "text": "Shipped", "frame": "went-well" },
                { "id": "s2", "type": "sticky", "text": "Flaky CI", "frame": "to-improve" }
            ])),
            None,
        )
        .board
    }

    #[test]
    fn create_stores_frame_as_parent_and_starts_at_rev_1() {
        let out = create(
            "  Refund  ",
            Some("LR"),
            Some(&json!([
                { "id": "start", "type": "pill", "text": "Ask", "color": "blue" },
                { "id": "ok", "type": "diamond", "text": "Within 30 days?" },
                { "id": "g", "type": "frame", "text": "Group" },
                { "id": "in", "type": "box", "text": "Inside", "frame": "g" }
            ])),
            Some(&json!([{ "from": "start", "to": "ok", "label": "Yes", "style": "dashed" }])),
        );
        assert!(out.problems.is_empty(), "{:?}", out.problems);
        let b = out.board;
        assert_eq!(
            (b.title.as_str(), b.direction, b.rev, b.last_model_rev),
            ("Refund", Direction::LR, 1, 1)
        );
        assert_eq!(b.item("in").unwrap().parent.as_deref(), Some("g"));
        assert_eq!(b.item("start").unwrap().color, Some(Color::Blue));
        assert_eq!(b.item("start").unwrap().by, Some(Author::Model));
        assert_eq!(b.links[0].id, "l-start-ok");
        assert_eq!(b.links[0].label.as_deref(), Some("Yes"));
        assert_eq!(b.links[0].style, Some(LinkStyle::Dashed));
        assert_eq!(b.links[0].arrow, None);
    }

    #[test]
    fn bad_ids_are_slugged_and_duplicates_renamed() {
        let out = create(
            "T",
            None,
            Some(&json!([
                { "id": "API Gateway", "type": "box", "text": "API" },
                { "id": "db", "type": "cylinder", "text": "DB" },
                { "id": "db", "type": "cylinder", "text": "DB 2" },
                { "type": "box", "text": "No id here" }
            ])),
            None,
        );
        let ids: Vec<&str> = out.board.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["api-gateway", "db", "db-2", "no-id-here"]);
        assert_eq!(out.problems.len(), 3, "{:?}", out.problems);
        assert!(out.problems[1].contains("added as \"db-2\""));
    }

    #[test]
    fn links_and_frames_follow_a_renamed_id() {
        // A live DeepSeek run wrote "escalate_q"-style ids before they were
        // valid; the rename dropped every link that used them.
        let out = create(
            "T",
            None,
            Some(&json!([
                { "id": "start", "type": "pill", "text": "Start" },
                { "id": "escalate_q", "type": "diamond", "text": "Escalate?" },
                { "id": "Support Team", "type": "frame", "text": "Support" },
                { "id": "Agent", "type": "box", "text": "Agent", "frame": "Support Team" }
            ])),
            Some(&json!([
                { "from": "start", "to": "escalate_q" },
                { "from": "escalate_q", "to": "Agent", "label": "Yes" }
            ])),
        );
        let b = &out.board;
        assert!(b.item("escalate_q").is_some(), "underscores are valid ids");
        assert_eq!(
            b.item("agent").unwrap().parent.as_deref(),
            Some("support-team")
        );
        let ends: Vec<(&str, &str)> = b
            .links
            .iter()
            .map(|l| (l.from.as_str(), l.to.as_str()))
            .collect();
        assert_eq!(ends, [("start", "escalate_q"), ("escalate_q", "agent")]);
        let all = out.problems.join(
            "
",
        );
        assert!(!all.contains("dropped"), "{all}");
        assert!(!all.contains("doesn't exist"), "{all}");
        assert_eq!(out.problems.len(), 2, "{all}");
    }

    #[test]
    fn edits_find_items_by_an_unslugged_id() {
        let board = create(
            "T",
            None,
            Some(&json!([
                { "id": "api-gateway", "type": "box", "text": "API" },
                { "id": "db", "type": "cylinder", "text": "DB" }
            ])),
            None,
        )
        .board;
        let out = edit(
            &board,
            &json!([
                { "op": "link", "from": "API Gateway", "to": "db" },
                { "op": "update", "id": "API Gateway", "color": "blue" },
                { "op": "link", "from": "API Gateway", "to": "api-gateway" }
            ]),
        )
        .unwrap();
        assert_eq!(
            out.board.item("api-gateway").unwrap().color,
            Some(Color::Blue)
        );
        assert_eq!(out.board.links.len(), 1);
        assert_eq!(out.board.links[0].from, "api-gateway");
        assert_eq!(
            out.problems,
            ["link api-gateway -> api-gateway: an item can't link to itself"]
        );
    }

    #[test]
    fn unknown_names_fall_back_and_are_reported() {
        let out = create(
            "T",
            None,
            Some(&json!([
                { "id": "a", "type": "circle", "text": "A", "color": "#f00" },
                { "id": "b", "type": "Sticky", "text": "", "color": "Grey" },
                { "id": "c", "type": "box", "text": "x".repeat(300) }
            ])),
            None,
        );
        let a = out.board.item("a").unwrap();
        assert_eq!((a.kind, a.color), (ItemType::Box, None));
        let b = out.board.item("b").unwrap();
        assert_eq!((b.kind, b.color), (ItemType::Sticky, Some(Color::Gray)));
        assert_eq!(out.board.item("c").unwrap().text.chars().count(), MAX_TEXT);
        let all = out.problems.join("\n");
        for needle in [
            "unknown type \"circle\"",
            "unknown color \"#f00\"",
            "b: empty text",
            "cut to 280",
        ] {
            assert!(all.contains(needle), "{needle} missing from {all}");
        }
    }

    #[test]
    fn frames_must_exist_be_frames_and_not_nest() {
        let out = create(
            "T",
            None,
            Some(&json!([
                { "id": "f", "type": "frame", "text": "F" },
                { "id": "g", "type": "frame", "text": "G", "frame": "f" },
                { "id": "root", "type": "box", "text": "Launch" },
                { "id": "kid", "type": "box", "text": "Ads", "frame": "root" },
                { "id": "lost", "type": "box", "text": "Lost", "frame": "nowhere" },
                { "id": "tree", "type": "box", "text": "Tree", "frame": "root" },
                { "id": "in-f", "type": "box", "text": "In", "parent": "f" }
            ])),
            Some(&json!([{ "from": "root", "to": "tree" }])),
        );
        let b = &out.board;
        assert_eq!(b.item("in-f").unwrap().parent.as_deref(), Some("f"));
        for id in ["g", "kid", "lost", "tree"] {
            assert_eq!(b.item(id).unwrap().parent, None, "{id}");
        }
        let all = out.problems.join("\n");
        assert!(all.contains("g: frames can't go inside frames"), "{all}");
        assert!(
            all.contains("\"root\" is a box, not a frame; use an arrow"),
            "{all}"
        );
        assert!(all.contains("frame \"nowhere\" doesn't exist"), "{all}");
        // tree is linked to root: the mind-map slip is dropped without a word.
        assert!(!all.contains("tree"), "{all}");
        // g has no items: reported softly as an empty new frame.
        assert!(
            all.contains("frame g is empty (fine if the user will fill it in"),
            "{all}"
        );
    }

    #[test]
    fn links_are_checked_and_deduplicated() {
        let out = create(
            "T",
            None,
            Some(&json!([
                { "id": "a", "type": "box", "text": "A" },
                { "id": "b", "type": "box", "text": "B" }
            ])),
            Some(&json!([
                { "from": "a", "to": "b" },
                { "from": "a", "to": "b", "label": "again" },
                { "from": "a", "to": "a" },
                { "from": "a" },
                { "from": "a", "to": "zz" },
                { "from": "b", "to": "a", "arrow": "sideways", "style": "wavy" }
            ])),
        );
        assert_eq!(out.board.links.len(), 2);
        let all = out.problems.join("\n");
        for needle in [
            "can't link to itself",
            "a link needs both from and to",
            "zz doesn't exist; link dropped",
            "unknown arrow \"sideways\"",
            "unknown style \"wavy\"",
        ] {
            assert!(all.contains(needle), "{needle} missing from {all}");
        }
    }

    #[test]
    fn empty_create_is_reported_and_kept() {
        let out = create("Empty", None, None, None);
        assert!(out.board.items.is_empty());
        assert_eq!(out.problems, ["no items given; the board is empty"]);
    }

    #[test]
    fn a_retro_template_starts_with_its_columns_unless_the_model_gives_frames() {
        let items = json!([
            { "id": "s1", "type": "sticky", "text": "Fast deploys", "frame": "went-well" },
            { "id": "s2", "type": "sticky", "text": "Flaky tests", "frame": "to-improve" },
        ]);
        let out = create_from("Sprint 12", None, Some("retro"), Some(&items), None);
        assert_eq!(out.board.template, Some(Template::Retro));
        assert_eq!(out.board.direction, Direction::TB);
        let frames: Vec<&str> = out
            .board
            .items
            .iter()
            .filter(|i| i.kind == ItemType::Frame)
            .map(|i| i.id.as_str())
            .collect();
        assert_eq!(frames, ["went-well", "to-improve", "actions"]);
        assert_eq!(
            out.board.item("s1").unwrap().parent.as_deref(),
            Some("went-well")
        );
        assert_eq!(
            out.board.item("s2").unwrap().parent.as_deref(),
            Some("to-improve")
        );

        // An empty retro is a fine start, not an empty board.
        let empty = create_from("Retro", None, Some("Retrospective"), None, None);
        assert_eq!(empty.board.items.len(), 3);
        assert!(!empty
            .problems
            .iter()
            .any(|p| p.contains("the board is empty")));

        // The model's own columns (in the user's language) replace ours.
        let own = json!([
            { "id": "gut", "type": "frame", "text": "Was lief gut" },
            { "id": "s1", "type": "sticky", "text": "Schnell", "frame": "gut" },
        ]);
        let out = create_from("Retro", None, Some("retro"), Some(&own), None);
        assert_eq!(out.board.items.len(), 2);
        assert!(out.board.item("went-well").is_none());
    }

    #[test]
    fn templates_set_the_direction_and_unknown_ones_are_reported() {
        let items = json!([{ "id": "idea", "type": "ellipse", "text": "Launch" }]);
        let mind = create_from("Launch", None, Some("mind map"), Some(&items), None);
        assert_eq!(mind.board.template, Some(Template::Mindmap));
        assert_eq!(mind.board.direction, Direction::LR);
        // An explicit direction wins.
        let tb = create_from("Launch", Some("TB"), Some("mindmap"), Some(&items), None);
        assert_eq!(tb.board.direction, Direction::TB);
        let odd = create_from("X", None, Some("kanban"), Some(&items), None);
        assert_eq!(odd.board.template, None);
        assert!(odd
            .problems
            .iter()
            .any(|p| p.contains("unknown template \"kanban\"")));
        // The template is stored and read back.
        let back = Board::from_stored(&mind.board.to_value()).unwrap();
        assert_eq!(back.template, Some(Template::Mindmap));
        assert_eq!(
            create("Plain", None, Some(&items), None).board.template,
            None
        );
    }

    #[test]
    fn caps_hold() {
        let items: Vec<Value> = (0..MAX_ITEMS + 2)
            .map(|n| json!({ "id": format!("n{n}"), "type": "sticky", "text": "x" }))
            .collect();
        let out = create("Big", None, Some(&Value::Array(items)), None);
        assert_eq!(out.board.items.len(), MAX_ITEMS);
        assert_eq!(out.problems.len(), 2);
        assert!(out.problems[0].contains("most items"));
    }

    #[test]
    fn problems_stop_at_twenty_with_a_count() {
        let items: Vec<Value> = (0..30)
            .map(|n| json!({ "id": format!("n{n}"), "type": "box", "text": "" }))
            .collect();
        let out = create("T", None, Some(&Value::Array(items)), None);
        assert_eq!(out.problems.len(), MAX_PROBLEMS + 1);
        assert_eq!(
            out.problems.last().unwrap(),
            "... and 10 more problems like these"
        );
    }

    #[test]
    fn edit_applies_ops_in_order_and_bumps_rev() {
        let mut board = retro();
        board.rev = 5; // the user saved since
        let out = edit(
            &board,
            &json!([
                { "op": "add", "items": [{ "id": "actions", "type": "frame", "text": "Actions" },
                                          { "id": "a1", "type": "sticky", "text": "Fix CI", "frame": "actions" }],
                  "links": [{ "from": "s2", "to": "a1" }] },
                { "op": "update", "id": "s1", "text": "Shipped on time", "color": "green" },
                { "op": "move", "ids": ["s2"], "frame": "went-well" },
                { "op": "set", "title": "Sprint 14 retro", "direction": "LR" }
            ]),
        )
        .unwrap();
        assert!(out.problems.is_empty(), "{:?}", out.problems);
        let b = out.board;
        assert_eq!((b.rev, b.last_model_rev), (6, 6));
        assert_eq!(b.title, "Sprint 14 retro");
        assert_eq!(b.direction, Direction::LR);
        assert_eq!(b.item("a1").unwrap().parent.as_deref(), Some("actions"));
        assert_eq!(b.item("s1").unwrap().text, "Shipped on time");
        assert_eq!(b.item("s1").unwrap().color, Some(Color::Green));
        assert_eq!(b.item("s2").unwrap().parent.as_deref(), Some("went-well"));
        assert_eq!(b.links.len(), 1);
        // The original board is untouched.
        assert_eq!(board.items.len(), 4);
    }

    #[test]
    fn remove_takes_links_and_frees_a_frames_items() {
        let mut board = retro();
        board.links.push(Link {
            id: "l1".into(),
            from: "s1".into(),
            to: "s2".into(),
            label: None,
            style: None,
            arrow: None,
        });
        let out = edit(
            &board,
            &json!([{ "op": "remove", "ids": ["went-well", "s2", "ghost"] }]),
        )
        .unwrap();
        let b = out.board;
        assert!(b.item("went-well").is_none() && b.item("s2").is_none());
        assert_eq!(b.item("s1").unwrap().parent, None);
        assert!(b.links.is_empty());
        assert_eq!(out.problems, ["op 1 (remove): no item \"ghost\""]);
    }

    #[test]
    fn unlink_by_ends_or_id_and_move_out_of_frames() {
        let mut board = retro();
        board.links.push(Link {
            id: "l1".into(),
            from: "s1".into(),
            to: "s2".into(),
            label: None,
            style: None,
            arrow: None,
        });
        let out = edit(
            &board,
            &json!([
                { "op": "unlink", "from": "s1", "to": "s2" },
                { "op": "unlink", "id": "l1" },
                { "op": "move", "ids": ["s1"], "frame": "" }
            ]),
        )
        .unwrap();
        assert!(out.board.links.is_empty());
        assert_eq!(out.board.item("s1").unwrap().parent, None);
        assert_eq!(out.problems, ["op 2 (unlink): no link l1"]);
    }

    #[test]
    fn arrange_clears_pins_and_user_items_survive_an_edit() {
        let mut board = retro();
        let user = Item {
            id: "u1".into(),
            kind: ItemType::Sticky,
            text: "Reviews took 3 days".into(),
            color: None,
            parent: Some("to-improve".into()),
            x: Some(10.0),
            y: Some(20.0),
            w: None,
            h: None,
            pinned: true,
            by: Some(Author::User),
            edited_rev: Some(2),
        };
        board.items.push(user.clone());
        let out = edit(
            &board,
            &json!([{ "op": "add", "items": [{ "id": "n", "type": "sticky", "text": "N" }] }]),
        )
        .unwrap();
        assert_eq!(out.board.item("u1"), Some(&user));
        let out = edit(&out.board, &json!([{ "op": "arrange" }])).unwrap();
        let u1 = out.board.item("u1").unwrap();
        assert_eq!((u1.x, u1.y, u1.pinned), (None, None, false));
        assert_eq!(u1.by, Some(Author::User));
    }

    #[test]
    fn edit_reports_bad_ops_and_refuses_none() {
        let board = retro();
        assert!(edit(&board, &json!([])).is_err());
        assert!(edit(&board, &json!({ "op": "add" })).is_err());
        let out = edit(
            &board,
            &json!([
                { "op": "paint" },
                { "op": "update", "id": "nope", "text": "x" },
                { "op": "update", "id": "s1", "type": "star" },
                { "op": "add" }
            ]),
        )
        .unwrap();
        let all = out.problems.join("\n");
        for needle in [
            "op 1 (paint): unknown op",
            "op 2 (update): no item \"nope\"",
            "unknown type \"star\"",
            "op 4 (add): nothing to add",
        ] {
            assert!(all.contains(needle), "{needle} missing from {all}");
        }
    }

    #[test]
    fn an_old_empty_frame_is_not_reported_again() {
        let board = create(
            "T",
            None,
            Some(&json!([{ "id": "f", "type": "frame", "text": "F" }])),
            None,
        )
        .board;
        let out = edit(
            &board,
            &json!([{ "op": "add", "items": [{ "id": "a", "type": "box", "text": "A" }] }]),
        )
        .unwrap();
        assert!(out.problems.is_empty(), "{:?}", out.problems);
    }
}
