//! The review card of each AI turn the app keeps ([`CadApp::ai_turns`]), under the conversation:
//! where the turn drew, what it added, changed and erased by kind, the places it marked, and Keep /
//! Discard once it ended.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cadcraft_engine::cmd::tag_ref;
use cadcraft_engine::doc::{Entity, EntityKind, Handle};
use egui::{RichText, Sense, Stroke};
use serde_json::json;

use super::panel::State;
use crate::{AiTurn, AiTurnStatus, CadApp};

/// The kind of object a card counts, from its `arch.apply` tag, else from its entity type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Group {
    Wall,
    Opening,
    Room,
    Grid,
    Dimension,
    Text,
    Other,
}

impl Group {
    fn of(e: &Entity) -> Group {
        let tagged = tag_ref(e).and_then(|tag| match tag.kind.as_str() {
            // The fills belong to the walls they fill.
            "wall" | "wall_fill" => Some(Group::Wall),
            "opening" => Some(Group::Opening),
            "room" => Some(Group::Room),
            "grid" => Some(Group::Grid),
            "dims" => Some(Group::Dimension),
            "text" => Some(Group::Text),
            _ => None,
        });
        tagged.unwrap_or(match e.kind {
            EntityKind::Dimension(_) => Group::Dimension,
            EntityKind::Text(_) | EntityKind::MText(_) => Group::Text,
            _ => Group::Other,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Group::Wall => crate::tl!("Tường"),
            Group::Opening => crate::tl!("Cửa"),
            Group::Room => crate::tl!("Phòng"),
            Group::Grid => crate::tl!("Trục"),
            Group::Dimension => crate::tl!("Kích thước"),
            Group::Text => crate::tl!("Chữ"),
            Group::Other => crate::tl!("Khác"),
        }
    }
}

/// The objects `turn` added, changed or erased: as the tab holds them now, else as the turn left
/// them; an erased one as it was before the turn.
fn touched(app: &CadApp, turn: &AiTurn) -> Vec<(Handle, Arc<Entity>)> {
    let doc = app.session.docs.iter().find(|doc| doc.uid == turn.uid).map(|doc| &doc.doc);
    let summary = turn.ledger.summary();
    let now = |h: &Handle| doc.and_then(|doc| doc.model.get(*h).cloned()).or_else(|| turn.ledger.after().get(h).cloned().flatten());
    let kept = summary.added.iter().chain(&summary.changed).filter_map(|h| now(h).map(|e| (*h, e)));
    let erased = summary.erased.iter().filter_map(|h| turn.ledger.before().get(h).map(|e| (*h, e.clone())));
    kept.chain(erased).collect()
}

/// How many objects of each kind `turn` touched; only kinds it touched, in the enum order.
pub fn group_counts(app: &CadApp, turn: &AiTurn) -> Vec<(Group, usize)> {
    let mut counts = BTreeMap::new();
    for (_, e) in touched(app, turn) {
        *counts.entry(Group::of(&e)).or_insert(0) += 1;
    }
    counts.into_iter().collect()
}

/// One row of an expanded group: an `arch.apply` object by its id (all its pieces), or one
/// untagged object.
struct Item {
    label: String,
    handles: Vec<Handle>,
}

fn items(app: &CadApp, turn: &AiTurn, group: Group) -> Vec<Item> {
    let mut items: Vec<Item> = Vec::new();
    let mut by_id: HashMap<String, usize> = HashMap::new();
    for (h, e) in touched(app, turn).into_iter().filter(|(_, e)| Group::of(e) == group) {
        match tag_ref(&e).filter(|tag| !tag.id.is_empty()) {
            Some(tag) => {
                if let Some(&at) = by_id.get(&tag.id) {
                    items[at].handles.push(h);
                    continue;
                }
                let label = match &tag.name {
                    Some(name) => format!("{} {} «{name}»", group.label(), tag.id),
                    None => format!("{} {}", group.label(), tag.id),
                };
                by_id.insert(tag.id, items.len());
                items.push(Item { label, handles: vec![h] });
            }
            None => items.push(Item { label: format!("{} {}", crate::i18n::t(e.kind.type_name()), h.hex()), handles: vec![h] }),
        }
    }
    items
}

/// A discard waiting for the user to confirm it: the turn's tab and chat, and how many of its
/// objects were changed after it.
#[derive(Default)]
pub struct Review {
    confirm: Option<(u64, String, usize)>,
}

/// What the user did on a card this frame; turns by their position in [`CadApp::ai_turns`].
pub(super) enum Action {
    /// Go to the turn's tab and zoom to it, or to these of its objects.
    View(usize, Option<Vec<Handle>>),
    /// Go to the turn's tab and zoom to its mark.
    Mark(usize, usize),
    Keep(usize),
    Discard {
        index: usize,
        confirmed: bool,
    },
    Cancel,
    Highlight(usize, bool),
}

/// Every kept turn's card, oldest first; a turn that only marked shows on its own tab only.
pub(super) fn cards(ui: &mut egui::Ui, app: &CadApp, review: &Review) -> Option<Action> {
    let in_view = app.session.state().ok().map(|st| st.uid);
    let mut action = None;
    for (index, turn) in app.ai_turns.iter().enumerate() {
        let Some(tab) = app.session.docs.iter().find(|doc| doc.uid == turn.uid) else { continue };
        if marks_only(turn) && in_view != Some(turn.uid) {
            continue;
        }
        if let Some(done) = ui.push_id((turn.uid, &turn.root, index), |ui| card(ui, app, review, index, turn, &tab.title)).inner {
            action = Some(done);
        }
        ui.add_space(6.0);
    }
    action
}

fn marks_only(turn: &AiTurn) -> bool {
    turn.ledger.summary().is_empty() && !turn.marks.is_empty()
}

fn card(ui: &mut egui::Ui, app: &CadApp, review: &Review, index: usize, turn: &AiTurn, tab: &str) -> Option<Action> {
    let t = crate::theme::Tokens::get();
    let summary = turn.ledger.summary();
    let ended = turn.status != AiTurnStatus::Open;
    // Marking draws nothing, so such a turn never says the AI is drawing, even while it runs.
    let marks_only = marks_only(turn);
    let title = match turn.status {
        _ if marks_only => crate::tf!("AI đánh dấu ở {tab}", tab = tab),
        AiTurnStatus::Open => crate::tf!("AI đang vẽ ở {tab}…", tab = tab),
        AiTurnStatus::Completed => crate::tf!("AI đã vẽ ở {tab}", tab = tab),
        AiTurnStatus::Aborted => crate::tf!("Đã dừng. AI đã vẽ ở {tab} trước khi dừng.", tab = tab),
        AiTurnStatus::Error => crate::tf!("Lượt AI gặp lỗi. AI đã vẽ ở {tab}.", tab = tab),
    };
    let confirming = review.confirm.as_ref().filter(|(uid, root, _)| *uid == turn.uid && *root == turn.root).map(|(_, _, n)| *n);
    let mut action = None;
    egui::Frame::NONE.fill(t.field).stroke(Stroke::new(1.0, t.ai_highlight)).corner_radius(4.0).inner_margin(8.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(title).strong()).wrap());
        if !marks_only {
            let counts = crate::tf!(
                "Thêm {added} · Sửa {changed} · Xoá {erased}",
                added = summary.added.len(),
                changed = summary.changed.len(),
                erased = summary.erased.len()
            );
            ui.add(egui::Label::new(RichText::new(counts).color(t.text_dim)).wrap());
        }
        for (group, n) in group_counts(app, turn) {
            egui::CollapsingHeader::new(format!("{} ({n})", group.label())).id_salt(group).show(ui, |ui| {
                for item in items(app, turn, group) {
                    let row = egui::Label::new(RichText::new(&item.label).small()).sense(Sense::click()).wrap();
                    if ui.add(row).clicked() {
                        action = Some(Action::View(index, Some(item.handles)));
                    }
                }
            });
        }
        if !turn.marks.is_empty() {
            ui.add(egui::Label::new(RichText::new(crate::tl!("Đánh dấu của AI")).color(t.text_dim)).wrap());
            for (i, mark) in turn.marks.iter().enumerate() {
                let row = egui::Label::new(RichText::new(format!("{}. {}", i + 1, mark.label)).small()).sense(Sense::click()).wrap();
                if ui.add(row).clicked() {
                    action = Some(Action::Mark(index, i));
                }
            }
        }
        if matches!(turn.status, AiTurnStatus::Aborted | AiTurnStatus::Error) && !marks_only {
            ui.add(egui::Label::new(RichText::new(crate::tl!("Bấm Bỏ để hoàn tác cả lượt, hoặc Ctrl+Z.")).color(t.text_dim)).wrap());
        }
        ui.add_space(4.0);
        if let Some(n) = confirming {
            let text = crate::tf!("{n} đối tượng của lượt này đã bị sửa sau đó. Bỏ sẽ hoàn lại cả các sửa đó.", n = n);
            ui.add(egui::Label::new(RichText::new(text).color(t.warn)).wrap());
            ui.horizontal_wrapped(|ui| {
                if ui.button(crate::tl!("Vẫn bỏ")).clicked() {
                    action = Some(Action::Discard { index, confirmed: true });
                }
                if ui.button(crate::tl!("Huỷ")).clicked() {
                    action = Some(Action::Cancel);
                }
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button(crate::tl!("Xem")).clicked() {
                action = Some(Action::View(index, None));
            }
            if marks_only {
                if ui.button(crate::tl!("Ẩn")).clicked() {
                    action = Some(Action::Keep(index));
                }
                return;
            }
            // Keep and Discard only once the turn has stopped drawing.
            // A draft (Live Draft v1) is applied or rejected, as on the bar over the drawing.
            if ended {
                let (keep, discard) = if turn.draft.is_some() {
                    (crate::tl!("Áp dụng"), crate::tl!("Từ chối"))
                } else {
                    (crate::tl!("Giữ"), crate::tl!("Bỏ"))
                };
                if ui.button(keep).clicked() {
                    action = Some(Action::Keep(index));
                }
                if ui.button(discard).clicked() {
                    action = Some(Action::Discard { index, confirmed: false });
                }
            }
            let mut on = turn.highlight;
            if ui.checkbox(&mut on, crate::tl!("Tô sáng")).changed() {
                action = Some(Action::Highlight(index, on));
            }
        });
    });
    action
}

pub(super) fn apply(app: &mut CadApp, state: &mut State, action: Action) {
    match action {
        Action::View(index, only) => {
            if let Err(error) = crate::canvas::ai_highlight::view_turn(app, index, only.as_deref()) {
                app.set_status(error);
            }
        }
        Action::Mark(index, mark) => {
            if let Err(error) = crate::canvas::ai_marks::view_mark(app, index, mark) {
                app.set_status(error);
            }
        }
        Action::Keep(index) => {
            state.review.confirm = None;
            app.ai_turn_keep(index);
        }
        Action::Discard { index, confirmed } => discard(app, state, index, confirmed),
        Action::Cancel => state.review.confirm = None,
        Action::Highlight(index, on) => {
            if let Some(turn) = app.ai_turns.get_mut(index) {
                turn.highlight = on;
            }
        }
    }
}

/// "Bỏ": on the turn's tab, take the turn back, after the user confirmed it when objects of the
/// turn were changed since.
fn discard(app: &mut CadApp, state: &mut State, index: usize, confirmed: bool) {
    state.review.confirm = None;
    let Some(turn) = app.ai_turns.get(index) else { return };
    // Going to the turn's tab would cancel the running command.
    if app.session.running.is_some() || app.session.lisp_running() {
        state.notify(crate::tl!("Kết thúc lệnh đang chạy rồi bấm Bỏ."));
        return;
    }
    let Some(at) = app.session.docs.iter().position(|doc| doc.uid == turn.uid) else { return };
    let tab = &app.session.docs[at];
    if tab.ai_group.is_some() {
        state.notify(crate::tl!("AI khác đang vẽ trên bản vẽ này; đợi xong rồi bấm Bỏ."));
        return;
    }
    let changed = turn.ledger.conflicts(&tab.doc).len();
    if changed > 0 && !confirmed {
        state.review.confirm = Some((turn.uid, turn.root.clone(), changed));
        return;
    }
    if app.session.active != at
        && let Err(error) = app.run("document.switch", json!({ "index": at }))
    {
        state.notify(error);
        return;
    }
    match app.ai_turn_discard(index) {
        Ok(report) if report.partial => state
            .notify(crate::tf!("Đã bỏ {n} thay đổi của AI. Thay đổi ngoài Model (layout, block, thiết lập) chưa được hoàn tác.", n = report.objects)),
        Ok(report) => state.notify(crate::tf!("Đã bỏ {n} thay đổi của AI.", n = report.objects)),
        Err(error) => state.notify(crate::i18n::echo(&error).into_owned()),
    }
}

#[cfg(test)]
mod tests {
    use cadcraft_engine::Session;
    use cadcraft_engine::doc::RawTag;

    use super::*;
    use crate::Services;

    fn tagged(kind: &str, id: &str) -> Vec<RawTag> {
        let data = json!({"kind": kind, "id": id}).to_string();
        vec![RawTag { code: 1001, value: "PICORE_ARCH".into() }, RawTag { code: 1000, value: data }]
    }

    #[test]
    fn group_counts_by_tag_kind() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.session.new_drawing(true);
        let uid = app.session.state().unwrap().uid;
        let before = app.session.state().unwrap().doc.clone();
        let mut made = Vec::new();
        for (kind, id, y) in [("wall", "w1", 0.0), ("wall", "w1", 200.0), ("wall", "w2", 400.0), ("opening", "d1", 600.0)] {
            app.session.execute("line", &json!({"points": [[0.0, y], [100.0, y]]})).unwrap();
            made.push((kind, id));
        }
        for (name, y) in [("Bếp", 800.0), ("12 m²", 900.0)] {
            app.session.execute("text", &json!({"at": [0.0, y], "text": name})).unwrap();
            made.push(("room", "r2"));
        }
        let st = app.session.state_mut().unwrap();
        let mut doc = (*st.doc).clone();
        let handles: Vec<Handle> = doc.model.iter().map(|e| e.handle).collect();
        for (h, (kind, id)) in handles.iter().zip(&made) {
            doc.modify_entity(*h, |e| e.common.xdata = tagged(kind, id)).unwrap();
        }
        st.doc = Arc::new(doc);
        let after = st.doc.clone();
        app.ai_turn_mut(uid, "s1").ledger.record(&before, &after);
        let turn = &app.ai_turns[0];
        assert_eq!(group_counts(&app, turn), [(Group::Wall, 3), (Group::Opening, 1), (Group::Room, 2)]);
        let walls: Vec<_> = items(&app, turn, Group::Wall).into_iter().map(|item| (item.label, item.handles.len())).collect();
        assert_eq!(walls, [("Tường w1".to_owned(), 2), ("Tường w2".to_owned(), 1)], "one row per wall, all its pieces");
    }

    #[test]
    fn untagged_objects_count_by_type_and_list_by_handle() {
        let mut app = CadApp::new(Session::empty(), Services::default());
        app.session.new_drawing(true);
        let uid = app.session.state().unwrap().uid;
        let before = app.session.state().unwrap().doc.clone();
        app.session.execute("line", &json!({"points": [[0.0, 0.0], [100.0, 0.0]]})).unwrap();
        app.session.execute("text", &json!({"at": [0.0, 50.0], "text": "A"})).unwrap();
        let after = app.session.state().unwrap().doc.clone();
        app.ai_turn_mut(uid, "s1").ledger.record(&before, &after);
        let turn = &app.ai_turns[0];
        assert_eq!(group_counts(&app, turn), [(Group::Text, 1), (Group::Other, 1)]);
        let line = after.model.iter().find(|e| matches!(e.kind, EntityKind::Line(_))).unwrap().handle;
        let other: Vec<_> = items(&app, turn, Group::Other).into_iter().map(|item| item.label).collect();
        assert_eq!(other, [format!("Line {}", line.hex())]);
    }
}
