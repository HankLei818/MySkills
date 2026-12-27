//! Per-skill evidence in the selected thread. Return a real event index so a
//! return to the conversation can distinguish multiple calls in one turn.
use super::*;
use crate::i18n::{msg, tr};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Skill<'a> {
    name: &'a str,
    first: Option<usize>,
    turns: BTreeSet<i64>,
    kinds: BTreeMap<&'static str, usize>,
    failures: FailureSummary,
    first_unresolved: Option<usize>,
    first_follow_up: Option<(usize, FollowUp)>,
}

impl Skill<'_> {
    fn target(&self) -> Option<usize> {
        self.first_unresolved
            .or_else(|| self.first_follow_up.map(|(i, _)| i))
            .or(self.first)
    }

    fn breakdown(&self) -> String {
        self.kinds
            .iter()
            .map(|(kind, n)| format!("{kind} {n}"))
            .collect::<Vec<_>>()
            .join(" · ")
    }

    fn access(&self) -> (String, Color32) {
        if self.first.is_none() {
            return (tr("补录预期").into(), pal().muted);
        }
        if self.failures.total > 0 {
            return self.failures.status();
        }
        (self.breakdown(), pal().text)
    }
}

fn skills<'a>(row: &'a Value, follow_ups: &FollowUps) -> Vec<Skill<'a>> {
    let mut skills = BTreeMap::new();
    let logs = entries(row);
    for (index, event) in logs.iter().enumerate() {
        let name = s(&event["skill"]);
        let item = skills.entry(name).or_insert_with(|| Skill {
            name,
            ..Default::default()
        });
        item.first.get_or_insert(index);
        item.turns.insert(turn(event));
        if event["failed"] == true {
            let result = follow_ups.get(index);
            item.failures.add(result);
            // A successful retry does not clear unrelated, earlier failures.
            if result.is_empty() {
                item.first_unresolved.get_or_insert(index);
            } else {
                item.first_follow_up.get_or_insert((index, result));
            }
        } else {
            *item.kinds.entry(evidence_label(event).0).or_default() += 1;
        }
    }
    for (name, stat) in row["stats"].as_object().into_iter().flatten() {
        if stat["manual"] == true {
            skills.entry(name).or_insert_with(|| Skill {
                name,
                ..Default::default()
            });
        }
    }
    let mut skills: Vec<_> = skills.into_values().collect();
    skills.sort_by_key(|item| {
        (
            item.failures.unresolved == 0,
            item.failures.total == 0,
            item.first.is_none(),
            item.target(),
        )
    });
    skills
}

fn fraction(row: &Value, items: &[Skill<'_>], field: &str) -> String {
    let mut passed = 0;
    let mut judged = 0;
    for item in items {
        match s(&row["reviews"][item.name][field]) {
            "pass" => {
                passed += 1;
                judged += 1;
            }
            "fail" => judged += 1,
            _ => (),
        }
    }
    if judged == 0 {
        tr("暂无").into()
    } else {
        format!("{passed}/{judged}")
    }
}

fn cell(ui: &Ui, x: f32, y: f32, width: f32, value: &str, font: FontId, color: Color32) {
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_owned(), font, color);
    job.wrap.max_width = (width - 6.).max(1.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    ui.painter()
        .galley(pos2(x, y - galley.size().y / 2.), galley, color);
}

pub(super) fn show(
    ui: &mut Ui,
    row: &Value,
    follow_ups: &FollowUps,
    action: &mut Option<Action>,
    read_only: bool,
) -> Option<usize> {
    let items = skills(row, follow_ups);
    if items.is_empty() {
        ui.label(rt(
            tr("本线程没有技能记录。可以补录你原本期待使用的技能。"),
            14.,
            pal().muted,
        ));
        if !read_only && link(ui, tr("+ 补录预期技能")) {
            *action = Some(Action::Add);
        }
        return None;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 14.;
        for (title, key) in [(tr("首次通过"), "first"), (tr("最终通过"), "result")] {
            ui.label(rt(
                format!("{title}  {}", fraction(row, &items, key)),
                13.,
                pal().muted,
            ))
            .on_hover_text(tr(
                "按本线程已人工判定的技能统计，含补录的预期技能。待核验项不计入分母。",
            ));
        }
        let manual = items.iter().filter(|item| item.first.is_none()).count();
        if manual > 0 && ui.available_rect_before_wrap().width() >= 220. {
            ui.label(rt(msg!("含补录 {manual} 项", manual), 13., pal().muted))
                .on_hover_text(tr("补录的预期技能参与人工验收，不计入技能访问次数。"));
        }
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if !read_only && link(ui, tr("+ 补录预期技能")) {
                *action = Some(Action::Add);
            }
        });
    });

    let mut target = None;
    let w = ui.available_width();
    let compact = w < 635.;
    let review = w - BUTTON - if compact { 107. } else { 154. };
    let evidence = if compact { 40. } else { (w * 0.38).max(252.) };
    let cols = Columns {
        read_only,
        compact,
        evidence,
        review,
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = vec2(0., 0.);
        let (r, _) = ui.allocate_exact_size(vec2(w, 32.), Sense::hover());
        ui.painter().rect_filled(r, 5, pal().soft);
        let headings = if compact {
            &[(8., tr("技能与记录")), (review, tr("人工验收"))][..]
        } else {
            &[
                (8., tr("技能与轮次")),
                (evidence, tr("访问记录")),
                (review, tr("首次验收")),
                (review + 71., tr("最终验收")),
            ][..]
        };
        for &(x, label) in headings {
            ui.painter().text(
                pos2(r.left() + x, r.center().y),
                Align2::LEFT_CENTER,
                label,
                FontId::proportional(13.),
                pal().muted,
            );
        }
        for item in &items {
            if let Some(index) = skill_row(ui, row, item, cols, action) {
                target = Some(index);
            }
            rule(ui);
        }
    });
    ui.add_space(8.);
    ui.label(rt(
        tr("点击技能回看异常或首次记录。技能读取和交付验收分开记录。"),
        13.,
        pal().muted,
    ));
    target
}

const BUTTON: f32 = 60.;

#[derive(Clone, Copy)]
struct Columns {
    read_only: bool,
    compact: bool,
    evidence: f32,
    review: f32,
}

fn skill_row(
    ui: &mut Ui,
    row: &Value,
    item: &Skill<'_>,
    cols: Columns,
    action: &mut Option<Action>,
) -> Option<usize> {
    let Columns {
        read_only,
        compact,
        evidence,
        review,
    } = cols;
    let name = item.name;
    let id = ui.id().with(("skill-overview", s(&row["id"]), name));
    let w = ui.available_width();
    let index = item.target();
    let note = &row["reviews"][name];
    let logs = entries(row);
    let mut shortcuts = Vec::new();
    if let Some((failed, result)) = item.first_follow_up {
        for i in result.targets() {
            let caption = FollowUp::label(&logs[i]);
            let origin = msg!("第 {} 轮请求失败", turn(&logs[failed]));
            let hint = format!("{origin} → {caption}");
            shortcuts.push((caption, hint, Some(i)));
        }
    } else if index.is_none() && !note["at"].is_null() {
        shortcuts.push((
            tr("撤销补录").into(),
            msg!("撤销 {name} 的本次人工判定", name),
            None,
        ));
    }
    let extra = shortcuts.len().saturating_sub(usize::from(!compact)) as f32 * 25.;
    let height = if compact { 86. } else { 65. } + extra;
    let (r, _) = ui.allocate_exact_size(vec2(w, height), Sense::hover());
    let main = Rect::from_min_max(r.min, r.max - vec2(BUTTON, 0.));
    let resp = ui.interact(main, id, Sense::click());
    if resp.gained_focus() {
        resp.scroll_to_me(None);
    }
    if !ui.is_rect_visible(r) {
        return None;
    }
    if resp.hovered() || resp.has_focus() {
        ui.painter().rect_filled(r, 5, pal().hover);
    }
    if resp.has_focus() {
        ui.painter().rect_stroke(
            main.shrink(1.),
            5,
            Stroke::new(1_f32, pal().accent),
            egui::StrokeKind::Inside,
        );
    }

    let at = index.map(|i| turn(&logs[i]));
    let top = r.top() + 21.;
    let bottom = top + 22.;
    let text = |x: f32, y: f32, width: f32, value: &str, color: Color32| {
        cell(
            ui,
            r.left() + x,
            y,
            width,
            value,
            FontId::proportional(13.),
            color,
        );
    };
    let title_width = (if compact { review } else { evidence }) - 42.;
    let tile = Rect::from_center_size(pos2(r.left() + 20., top), vec2(24., 24.));
    crate::marks::tile(ui.painter(), tile, name);
    let color = if resp.hovered() {
        pal().accent
    } else {
        pal().text
    };
    cell(
        ui,
        r.left() + 40.,
        top,
        title_width,
        name,
        medium(ui, 14.),
        color,
    );
    let sum = item.failures.total + item.kinds.values().sum::<usize>();
    let count = if sum == 0 {
        tr("未记录技能事件").to_owned()
    } else if item.failures.total > 0 && item.failures.total < sum {
        msg!(
            "{} 轮 · {sum} 条 · {}",
            item.turns.len(),
            sum,
            item.breakdown()
        )
    } else {
        msg!("{} 轮 · {sum} 条记录", item.turns.len(), sum)
    };
    text(40., bottom, title_width, &count, pal().muted);

    let (early, early_color) = match s(&note["first"]) {
        "pass" => (tr("通过"), pal().accent),
        "fail" => (tr("未通过"), pal().bad),
        _ => (tr("待核验"), pal().muted),
    };
    let (result, result_color) = verdict(note);
    if compact {
        text(
            review,
            top,
            107.,
            &msg!("首次  {early}", early),
            early_color,
        );
        text(
            review,
            bottom,
            107.,
            &msg!("最终  {result}", result),
            result_color,
        );
    } else {
        text(review, r.center().y, 71., early, early_color);
        text(review + 71., r.center().y, 83., result, result_color);
    }

    let access_y = if compact { bottom + 21. } else { top };
    let access_width = if compact {
        w - evidence - 12.
    } else {
        review - evidence
    };
    let (mut access, tone) = item.access();
    if item.failures.total == 1
        && let Some((failed, _)) = item.first_follow_up
    {
        access = msg!("第 {} 轮请求失败", turn(&logs[failed]));
    }
    text(evidence, access_y, access_width, &access, tone);
    let mut target = None;
    if shortcuts.is_empty()
        && !compact
        && let Some(n) = at
    {
        let caption = if item.failures.total == 0 {
            msg!("首次见于第 {n} 轮", n)
        } else {
            msg!("第 {n} 轮请求失败", n)
        };
        text(evidence, bottom, review - evidence, &caption, pal().muted);
    }
    for (k, (caption, hint, event)) in shortcuts.into_iter().enumerate() {
        let x = evidence;
        let y = access_y + 25. * (k + 1) as f32;
        let rect = Rect::from_min_size(pos2(r.left() + x, y - 12.5), vec2(access_width, 25.));
        let go = ui.interact(rect, id.with(("shortcut", k)), Sense::click());
        if go.hovered() || go.has_focus() {
            ui.painter().rect_filled(rect, 5, pal().tint);
        }
        text(x, y, rect.width(), &caption, pal().accent);
        go.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &hint));
        if go
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(hint)
            .clicked()
        {
            if let Some(i) = event {
                target = Some(i);
            } else {
                *action = Some(Action::Undo(name.to_owned()));
            }
        }
    }

    let label = match at {
        Some(n) => msg!("{name} · 回看第 {n} 轮", name, n),
        None => msg!("复核补录的技能 {name}", name),
    };
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            msg!(
                "{label}，{count}，{access}，首次{early}，最终{result}",
                label,
                count,
                access,
                early,
                result
            ),
        )
    });
    if resp
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_ui(|ui| {
            ui.set_max_width(365.);
            ui.label(em(ui, &label, 14., pal().text));
            if index.is_some() {
                ui.label(rt(&count, 13., pal().muted));
                ui.label(rt(&access, 13., tone));
            }
            if !s(&note["note"]).is_empty() {
                ui.label(rt(s(&note["note"]), 13., pal().muted));
            }
        })
        .clicked()
    {
        if let Some(i) = index {
            target = Some(i);
        } else {
            *action = Some(Action::Review(name.to_owned()));
        }
    }
    if read_only {
        return target;
    }
    let edit_center = pos2(
        r.right() - BUTTON / 2.,
        if compact { top + 10. } else { r.center().y },
    );
    let edit_rect = Rect::from_center_size(edit_center, vec2(BUTTON - 2., 32.));
    // A child keeps the button from moving the parent's cursor into this row.
    let mut edit = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(id.with("review"))
            .max_rect(edit_rect)
            .layout(egui::Layout::centered_and_justified(
                egui::Direction::TopDown,
            )),
    );
    if edit
        .add(egui::Button::new(em(ui, tr("复核"), 13., pal().accent)).frame(false))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(msg!("复核本线程的 {name}", name))
        .clicked()
    {
        *action = Some(Action::Review(name.to_owned()));
    }
    target
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape};
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "id": "session",
            "events": [
                {"turn":1, "skill":"loaded", "kind":"loaded"},
                {"turn":2, "skill":"retry", "failed":true},
                {"turn":3, "skill":"retry", "kind":"read"},
                {"turn":4, "skill":"mixed", "kind":"read"},
                {"turn":4, "skill":"mixed", "failed":true, "recoveredByLine":null},
                {"turn":5, "skill":"mixed", "failed":true, "recoveredByLine":21},
                {"turn":6, "skill":"mixed", "kind":"inferred", "line":20},
                {"turn":6, "skill":"mixed", "kind":"read", "resultLine":21}
            ],
            "stats":{"expected":{"manual":true, "turn":1}},
            "reviews":{
                "loaded":{"first":"pass", "result":"pass"},
                "mixed":{"first":"fail", "result":"pass"},
                "expected":{"first":"unknown", "result":"fail","at":50}
            }
        })
    }

    #[test]
    fn unresolved_comes_first_even_after_a_later_recovered_failure() {
        let row = sample();
        let items = skills(&row, &FollowUps::new(&row));
        assert_eq!(items.len(), 4);
        let item = &items[0];
        assert_eq!(item.name, "mixed");
        assert_eq!((item.failures.total, item.failures.unresolved), (2, 1));
        assert_eq!(item.target(), Some(4));
        let (failed, result) = item.first_follow_up.unwrap();
        assert_eq!((failed, result.targets().next()), (5, Some(7)));
        assert_eq!(item.turns.len(), 3);
        assert_eq!(item.kinds["读取入口"], 2);
        assert_eq!(item.kinds["推断读取"], 1);
        assert_eq!(items[1].target(), Some(1));
        assert_eq!(items[2].target(), Some(0));
        assert!(items[3].turns.is_empty());
        assert_eq!(items[3].target(), None);
        assert_eq!(fraction(&row, &items, "first"), "1/2");
        assert_eq!(fraction(&row, &items, "result"), "2/3");
    }

    #[test]
    fn unreviewed_skills_do_not_count_as_passes_or_failures() {
        let row = json!({"events":[{"skill":"a","turn":1,"kind":"read"}]});
        let items = skills(&row, &FollowUps::new(&row));
        assert_eq!(fraction(&row, &items, "first"), "暂无");
        assert_eq!(fraction(&row, &items, "result"), "暂无");
    }

    fn render(
        ctx: &egui::Context,
        width: f32,
        row: &Value,
        events: Vec<Event>,
    ) -> (FullOutput, Option<usize>, Option<Action>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width + 16., 660.))),
            events,
            ..Default::default()
        };
        let (mut jump, mut action) = (None, None);
        let output = ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.spacing_mut().button_padding = vec2(12., 7.);
                let edge = ui.available_rect_before_wrap().right();
                jump = show(ui, row, &FollowUps::new(row), &mut action, false);
                assert!(ui.min_rect().right() <= edge + 1.);
            });
        });
        (output, jump, action)
    }

    fn hit(row: &Value, width: f32, label: &str) -> (Option<usize>, Option<Action>) {
        let ctx = egui::Context::default();
        let frame = |events| render(&ctx, width, row, events);
        let output = frame(vec![]).0;
        let pos = output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == label => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing {label}"));
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(pos), button(true)]);
        let (_, jump, action) = frame(vec![button(false)]);
        (jump, action)
    }

    #[test]
    fn pointer_hits_recovery_and_review_independently_of_the_row() {
        let row = sample();
        for width in [420., 730.] {
            assert_eq!(hit(&row, width, "mixed"), (Some(4), None));
            assert_eq!(hit(&row, width, "第 6 轮已读取入口"), (Some(7), None));
            assert_eq!(
                hit(&row, width, "复核"),
                (None, Some(Action::Review("mixed".into())))
            );
            assert_eq!(
                hit(&row, width, "expected"),
                (None, Some(Action::Review("expected".into())))
            );
            assert_eq!(
                hit(&row, width, "撤销补录"),
                (None, Some(Action::Undo("expected".into())))
            );
            assert_eq!(
                hit(&row, width, "+ 补录预期技能"),
                (None, Some(Action::Add))
            );
            assert_eq!(
                hit(&json!({}), width, "+ 补录预期技能"),
                (None, Some(Action::Add))
            );
        }
    }

    #[test]
    fn keyboard_can_open_the_row_and_the_retry() {
        let ctx = egui::Context::default();
        let row = sample();
        let key = |key| Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        let frame = |events| render(&ctx, 480., &row, events);
        frame(vec![]);
        frame(vec![key(egui::Key::Tab)]);
        frame(vec![key(egui::Key::Tab)]);
        assert_eq!(frame(vec![key(egui::Key::Enter)]).1, Some(4));
        frame(vec![key(egui::Key::Tab)]);
        assert_eq!(frame(vec![key(egui::Key::Enter)]).1, Some(7));
    }

    #[test]
    fn long_names_truncate_and_never_overlap_adjacent_cells() {
        let mut row = sample();
        let name = "validate-data-长名称".repeat(16);
        row["events"][0]["skill"] = json!(name);
        for dark in [false, true] {
            crate::palette::activate(dark);
            let ctx = egui::Context::default();
            ctx.set_visuals(if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            });
            for width in [420., 480., 634., 635., 730., 1100.] {
                let output = render(&ctx, width, &row, vec![]).0;
                let mut seen = Vec::<Rect>::new();
                let mut elided = false;
                for shape in output.shapes {
                    let Shape::Text(t) = shape.shape else {
                        continue;
                    };
                    let bounds = t.visual_bounding_rect();
                    assert!(
                        bounds.right() <= width + 9.,
                        "overflow: {}",
                        t.galley.text()
                    );
                    assert!(
                        seen.iter().all(|prev| !bounds.intersects(*prev)),
                        "overlap: {}",
                        t.galley.text()
                    );
                    seen.push(bounds);
                    if t.galley.text() == name {
                        elided = t.galley.elided;
                    }
                }
                assert!(elided);
            }
        }
        crate::palette::activate(false);
    }
}
