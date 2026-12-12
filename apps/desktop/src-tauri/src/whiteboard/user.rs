//! Saving a board the user edited on the canvas. The renderer sends the whole
//! board; it is checked (the canvas makes its own ids, so anything invalid is
//! a bug and is refused rather than repaired), stamped with who changed what,
//! and compared with the board as the model last left it, so the model's next
//! turn reads "the user added sticky n7 ..." (`Board::user_changes`).

use std::collections::{HashMap, HashSet};

use super::spec::{
    clip, is_valid_id, Author, Board, ItemType, ModelView, ViewItem, MAX_ITEMS, MAX_LABEL,
    MAX_LINKS, MAX_TEXT,
};

/// Most change lines kept for the model; past it, one line counts the rest.
pub const MAX_CHANGE_LINES: usize = 40;

/// Why a save was refused.
#[derive(Debug, PartialEq)]
pub enum SaveError {
    /// The board was saved since the renderer read it (`base_rev` is stale).
    Conflict { stored_rev: u64 },
    /// The board breaks a rule the canvas should have kept.
    Invalid(String),
}

impl std::fmt::Display for SaveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SaveError::Conflict { stored_rev } => write!(
                f,
                "This whiteboard changed since it was opened (now at revision {stored_rev})."
            ),
            SaveError::Invalid(why) => write!(f, "This whiteboard can't be saved: {why}"),
        }
    }
}

fn invalid(why: impl Into<String>) -> SaveError {
    SaveError::Invalid(why.into())
}

/// Every rule a stored board keeps: ids valid and unique across items and
/// links, frames only as parents and never nested, links between two items
/// that exist, at most one link each way per pair, and the caps.
fn check(board: &mut Board) -> Result<(), SaveError> {
    if board.items.len() > MAX_ITEMS {
        return Err(invalid(format!("more than {MAX_ITEMS} items")));
    }
    if board.links.len() > MAX_LINKS {
        return Err(invalid(format!("more than {MAX_LINKS} links")));
    }
    let mut ids = HashSet::new();
    for id in board
        .items
        .iter()
        .map(|i| &i.id)
        .chain(board.links.iter().map(|l| &l.id))
    {
        if !is_valid_id(id) {
            return Err(invalid(format!("\"{id}\" is not a valid id")));
        }
        if !ids.insert(id.clone()) {
            return Err(invalid(format!("the id \"{id}\" is used twice")));
        }
    }
    let kinds: HashMap<String, ItemType> =
        board.items.iter().map(|i| (i.id.clone(), i.kind)).collect();
    for item in &mut board.items {
        item.text = clip(&item.text, MAX_TEXT);
        for v in [item.x, item.y, item.w, item.h].into_iter().flatten() {
            if !v.is_finite() {
                return Err(invalid(format!(
                    "{} has a position that isn't a number",
                    item.id
                )));
            }
        }
        if let Some(parent) = &item.parent {
            if item.kind == ItemType::Frame {
                return Err(invalid(format!(
                    "frame {} is inside another frame",
                    item.id
                )));
            }
            if kinds.get(parent) != Some(&ItemType::Frame) {
                return Err(invalid(format!(
                    "{} is in \"{parent}\", which is not a frame",
                    item.id
                )));
            }
        }
    }
    let mut pairs = HashSet::new();
    for link in &mut board.links {
        if !kinds.contains_key(&link.from) || !kinds.contains_key(&link.to) {
            return Err(invalid(format!(
                "link {} joins an item that doesn't exist",
                link.id
            )));
        }
        if link.from == link.to {
            return Err(invalid(format!("link {} joins an item to itself", link.id)));
        }
        if !pairs.insert((link.from.clone(), link.to.clone())) {
            return Err(invalid(format!(
                "{} -> {} is linked twice",
                link.from, link.to
            )));
        }
        link.label = link
            .label
            .take()
            .map(|l| clip(l.trim(), MAX_LABEL))
            .filter(|l| !l.is_empty());
    }
    Ok(())
}

/// `incoming` saved over `stored`: refused when the renderer's `base_rev` is
/// not the stored revision, or when the board breaks a rule. Items that differ
/// from the stored ones are marked as the user's (`by`, `editedRev`), the
/// revision goes up by one, and the change list is redone against the model's
/// last view. The title, the model's revision and its view are the stored ones:
/// the canvas doesn't change them.
pub fn save(stored: &Board, mut incoming: Board, base_rev: u64) -> Result<Board, SaveError> {
    if base_rev != stored.rev {
        return Err(SaveError::Conflict {
            stored_rev: stored.rev,
        });
    }
    check(&mut incoming)?;
    let rev = stored.rev + 1;
    let before: HashMap<&str, &super::spec::Item> =
        stored.items.iter().map(|i| (i.id.as_str(), i)).collect();
    for item in &mut incoming.items {
        let changed = match before.get(item.id.as_str()) {
            None => true,
            Some(old) => {
                // Who touched it last is ours to say, not the renderer's.
                let mut probe = item.clone();
                probe.by = old.by;
                probe.edited_rev = old.edited_rev;
                // Moving one item pins every item where the layout had put
                // it; giving a laid-out item its place is not an edit.
                if old.x.is_none() && old.y.is_none() {
                    probe.x = None;
                    probe.y = None;
                    probe.pinned = old.pinned;
                }
                if old.w.is_none() && old.h.is_none() {
                    probe.w = None;
                    probe.h = None;
                }
                probe != **old
            }
        };
        if changed {
            item.by = Some(Author::User);
            item.edited_rev = Some(rev);
        } else if let Some(old) = before.get(item.id.as_str()) {
            item.by = old.by;
            item.edited_rev = old.edited_rev;
        }
    }
    let base = stored
        .model_view
        .clone()
        .unwrap_or_else(|| ModelView::of(stored));
    let board = Board {
        v: 1,
        title: stored.title.clone(),
        direction: incoming.direction,
        // The model chose it; the canvas only carries it back.
        template: stored.template,
        rev,
        last_model_rev: stored.last_model_rev,
        user_changes: Vec::new(),
        model_view: Some(base),
        items: incoming.items,
        links: incoming.links,
    };
    let user_changes = changes(board.model_view.as_ref().expect("set above"), &board);
    Ok(Board {
        user_changes,
        ..board
    })
}

fn quoted(s: &str) -> String {
    serde_json::to_string(s).expect("a string always serialises")
}

fn short(s: &str) -> String {
    let clipped = clip(s, 60);
    if clipped.chars().count() < s.chars().count() {
        quoted(&format!("{clipped}..."))
    } else {
        quoted(s)
    }
}

fn where_is(parent: Option<&str>) -> String {
    match parent {
        Some(frame) => format!("into frame {frame}"),
        None => "out of its frame".to_string(),
    }
}

/// What differs between the model's view and `board`, in words: items added,
/// removed, retitled, retyped, recoloured or moved between frames, and links
/// added or removed (or relabelled). Positions and sizes are not changes the
/// model needs to hear about.
pub fn changes(view: &ModelView, board: &Board) -> Vec<String> {
    let mut out = Vec::new();
    let old: HashMap<&str, &ViewItem> = view.items.iter().map(|i| (i.id.as_str(), i)).collect();
    let now: HashSet<&str> = board.items.iter().map(|i| i.id.as_str()).collect();
    for item in &board.items {
        let kind = item.kind.as_str();
        let id = &item.id;
        let Some(was) = old.get(id.as_str()) else {
            let place = item
                .parent
                .as_deref()
                .map(|f| format!(" in frame {f}"))
                .unwrap_or_default();
            out.push(format!("added {kind} {id} {}{place}", short(&item.text)));
            continue;
        };
        if was.text != item.text {
            out.push(format!("edited {id}: now {}", short(&item.text)));
        }
        if was.kind != item.kind {
            out.push(format!("made {id} a {kind}"));
        }
        if was.color != item.color {
            let color = item
                .color
                .map(|c| c.as_str())
                .unwrap_or("the default colour");
            out.push(format!("coloured {id} {color}"));
        }
        if was.parent != item.parent {
            out.push(format!("moved {id} {}", where_is(item.parent.as_deref())));
        }
    }
    for was in &view.items {
        if !now.contains(was.id.as_str()) {
            out.push(format!(
                "removed {} {} {}",
                was.kind.as_str(),
                was.id,
                short(&was.text)
            ));
        }
    }
    let label = |l: &Option<String>| {
        l.as_deref()
            .map(|l| format!(" {}", short(l)))
            .unwrap_or_default()
    };
    for link in &board.links {
        match view
            .links
            .iter()
            .find(|v| v.from == link.from && v.to == link.to)
        {
            None => out.push(format!(
                "linked {} -> {}{}",
                link.from,
                link.to,
                label(&link.label)
            )),
            Some(v) if v.label != link.label => out.push(format!(
                "relabelled {} -> {}:{}",
                link.from,
                link.to,
                if link.label.is_some() {
                    label(&link.label)
                } else {
                    " no label".into()
                }
            )),
            Some(_) => {}
        }
    }
    for v in &view.links {
        if !board.links.iter().any(|l| l.from == v.from && l.to == v.to) {
            out.push(format!("unlinked {} -> {}", v.from, v.to));
        }
    }
    if out.len() > MAX_CHANGE_LINES {
        let more = out.len() - (MAX_CHANGE_LINES - 1);
        out.truncate(MAX_CHANGE_LINES - 1);
        out.push(format!("... and {more} more changes"));
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::whiteboard::ops::{create, edit};

    fn retro() -> Board {
        create(
            "Retro",
            None,
            Some(&json!([
                { "id": "good", "type": "frame", "text": "Went well" },
                { "id": "bad", "type": "frame", "text": "To improve" },
                { "id": "s1", "type": "sticky", "text": "Shipped search", "frame": "good" },
                { "id": "s2", "type": "sticky", "text": "Flaky CI", "frame": "bad" },
                { "id": "s3", "type": "sticky", "text": "Late reviews" }
            ])),
            Some(&json!([{ "from": "s2", "to": "s3", "label": "causes" }])),
        )
        .board
    }

    fn from(value: serde_json::Value) -> Board {
        Board::from_stored(&value).unwrap()
    }

    #[test]
    fn a_save_keeps_the_template_the_model_chose() {
        let mut stored = retro();
        stored.template = Some(crate::whiteboard::spec::Template::Retro);
        let mut mine = stored.clone();
        // A canvas that dropped the field still keeps it.
        mine.template = None;
        mine.item_mut("s1").unwrap().text = "Shipped search fast".into();
        let saved = save(&stored, mine, stored.rev).unwrap();
        assert_eq!(
            saved.template,
            Some(crate::whiteboard::spec::Template::Retro)
        );
    }

    #[test]
    fn a_save_marks_changed_items_and_lists_the_changes() {
        let stored = retro();
        let mut mine = stored.clone();
        // A drag: position only, so it is the user's but not a change to tell.
        mine.item_mut("s1").unwrap().x = Some(40.0);
        mine.item_mut("s1").unwrap().y = Some(60.0);
        mine.item_mut("s1").unwrap().pinned = true;
        mine.item_mut("s3").unwrap().parent = Some("bad".into());
        mine.item_mut("s2").unwrap().text = "CI fails one run in five".into();
        mine.items.retain(|i| i.id != "good");
        mine.item_mut("s1").unwrap().parent = None;
        let mut n7 = mine.item("s3").unwrap().clone();
        n7.id = "n7".into();
        n7.text = "Pair on reviews".into();
        mine.items.push(n7);
        mine.links.clear();
        let saved = save(&stored, mine, stored.rev).unwrap();
        assert_eq!(saved.rev, stored.rev + 1);
        assert_eq!(saved.last_model_rev, stored.last_model_rev);
        let s1 = saved.item("s1").unwrap();
        assert_eq!(
            (s1.by, s1.edited_rev),
            (Some(Author::User), Some(saved.rev))
        );
        assert_eq!(saved.item("bad").unwrap().by, Some(Author::Model));
        assert_eq!(
            saved.user_changes,
            vec![
                "moved s1 out of its frame",
                "edited s2: now \"CI fails one run in five\"",
                "moved s3 into frame bad",
                "added sticky n7 \"Pair on reviews\" in frame bad",
                "removed frame good \"Went well\"",
                "unlinked s2 -> s3",
            ]
        );
    }

    #[test]
    fn pinning_laid_out_items_in_place_is_not_an_edit() {
        let stored = retro();
        let mut mine = stored.clone();
        for item in &mut mine.items {
            if item.x.is_none() {
                item.x = Some(10.0);
                item.y = Some(20.0);
                item.w = item.w.or(Some(160.0));
                item.h = item.h.or(Some(90.0));
                item.pinned = true;
            }
        }
        mine.item_mut("s2").unwrap().text = "CI fails one run in five".into();
        let saved = save(&stored, mine, stored.rev).unwrap();
        for item in &saved.items {
            let was = stored.item(&item.id).unwrap();
            if item.id == "s2" {
                assert_eq!(item.by, Some(Author::User));
            } else {
                assert_eq!(
                    (item.by, item.edited_rev),
                    (was.by, was.edited_rev),
                    "{}",
                    item.id
                );
            }
        }
    }

    #[test]
    fn changes_add_up_over_saves_and_a_model_write_clears_them() {
        let stored = retro();
        let mut mine = stored.clone();
        mine.item_mut("s3").unwrap().text = "Reviews wait two days".into();
        let first = save(&stored, mine, stored.rev).unwrap();
        let mut again = first.clone();
        again.item_mut("s3").unwrap().color = Some(super::super::spec::Color::Coral);
        again.links[0].label = None;
        let second = save(&first, again, first.rev).unwrap();
        assert_eq!(
            second.user_changes,
            vec![
                "edited s3: now \"Reviews wait two days\"",
                "coloured s3 coral",
                "relabelled s2 -> s3: no label",
            ]
        );
        // Undoing a change takes it off the list.
        let mut back = second.clone();
        back.item_mut("s3").unwrap().text = "Late reviews".into();
        let third = save(&second, back, second.rev).unwrap();
        assert_eq!(third.user_changes.len(), 2);
        let after = edit(&third, &json!([{ "op": "set", "title": "Sprint 14" }]))
            .unwrap()
            .board;
        assert!(after.user_changes.is_empty());
        assert_eq!(after.last_model_rev, after.rev);
        assert_eq!(after.model_view, Some(ModelView::of(&after)));
        // The user's marks survive the model's write.
        assert_eq!(after.item("s3").unwrap().by, Some(Author::User));
    }

    #[test]
    fn a_stale_revision_is_a_conflict() {
        let stored = retro();
        let err = save(&stored, stored.clone(), stored.rev - 1).unwrap_err();
        assert_eq!(
            err,
            SaveError::Conflict {
                stored_rev: stored.rev
            }
        );
        assert!(err.to_string().contains("changed since"));
    }

    #[test]
    fn the_title_and_model_fields_are_the_stored_ones() {
        let stored = retro();
        let mut mine = stored.clone();
        mine.title = "Hijacked".into();
        mine.last_model_rev = 99;
        mine.user_changes = vec!["forged".into()];
        mine.model_view = None;
        let saved = save(&stored, mine, stored.rev).unwrap();
        assert_eq!(saved.title, "Retro");
        assert_eq!(saved.last_model_rev, stored.last_model_rev);
        assert!(saved.user_changes.is_empty());
        assert_eq!(saved.model_view, stored.model_view);
    }

    #[test]
    fn a_board_from_before_model_views_compares_with_its_stored_self() {
        let stored = from(json!({
            "v": 1, "title": "Old", "rev": 3, "lastModelRev": 3,
            "items": [{ "id": "a", "type": "box", "text": "A" }]
        }));
        let mut mine = stored.clone();
        mine.item_mut("a").unwrap().text = "A2".into();
        let saved = save(&stored, mine, 3).unwrap();
        assert_eq!(saved.user_changes, vec!["edited a: now \"A2\""]);
        assert_eq!(saved.model_view, Some(ModelView::of(&stored)));
    }

    #[test]
    fn broken_boards_are_refused() {
        let stored = retro();
        type Breaker = Box<dyn Fn(&mut Board)>;
        let cases: Vec<(Breaker, &str)> = vec![
            (
                Box::new(|b| b.items[2].id = "Bad Id".into()),
                "not a valid id",
            ),
            (Box::new(|b| b.items[3].id = "s1".into()), "used twice"),
            (Box::new(|b| b.links[0].id = "s1".into()), "used twice"),
            (
                Box::new(|b| b.items[2].parent = Some("s3".into())),
                "not a frame",
            ),
            (
                Box::new(|b| b.items[0].parent = Some("bad".into())),
                "inside another frame",
            ),
            (Box::new(|b| b.links[0].to = "gone".into()), "doesn't exist"),
            (Box::new(|b| b.links[0].to = "s2".into()), "to itself"),
            (
                Box::new(|b| {
                    let mut twin = b.links[0].clone();
                    twin.id = "l-twin".into();
                    b.links.push(twin);
                }),
                "linked twice",
            ),
            (
                Box::new(|b| b.items[2].x = Some(f64::NAN)),
                "isn't a number",
            ),
        ];
        for (break_it, why) in cases {
            let mut mine = stored.clone();
            break_it(&mut mine);
            let err = save(&stored, mine, stored.rev).unwrap_err().to_string();
            assert!(err.contains(why), "{err} (wanted {why})");
        }
    }

    #[test]
    fn text_and_labels_are_clipped_and_blank_labels_dropped() {
        let stored = retro();
        let mut mine = stored.clone();
        mine.item_mut("s3").unwrap().text = "x".repeat(400);
        mine.links[0].label = Some("   ".into());
        let saved = save(&stored, mine, stored.rev).unwrap();
        assert_eq!(saved.item("s3").unwrap().text.chars().count(), MAX_TEXT);
        assert_eq!(saved.links[0].label, None);
    }

    #[test]
    fn long_change_lists_stop_with_a_count() {
        let stored = retro();
        let mut mine = stored.clone();
        for n in 0..60 {
            let mut s = mine.item("s3").unwrap().clone();
            s.id = format!("n{n}");
            mine.items.push(s);
        }
        let saved = save(&stored, mine, stored.rev).unwrap();
        assert_eq!(saved.user_changes.len(), MAX_CHANGE_LINES);
        assert_eq!(
            saved.user_changes.last().unwrap(),
            "... and 21 more changes"
        );
    }
}
