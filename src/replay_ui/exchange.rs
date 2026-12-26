//! Reading primitives shared by the dialogue and its keyboard controls.
use super::*;
use crate::i18n::tr;
use crate::logreaders::dialog::Exchange;

// Only the final position is read from disk. Dragging over a hundred
// turns must not launch a hundred competing background readers.
pub(super) fn turn_picker(ui: &mut Ui, turn: usize, total: usize) -> Option<usize> {
    let id = ui.id().with(("jump-turn", turn, total));
    let mut n = ui.data(|m| m.get_temp::<usize>(id)).unwrap_or(turn);
    let response = ui
        .scope(|ui| {
            ui.spacing_mut().button_padding = vec2(5., 3.);
            ui.spacing_mut().interact_size.x = 36.;
            ui.add(
                egui::DragValue::new(&mut n)
                    .range(1..=total)
                    .speed(0.25)
                    .update_while_editing(false),
            )
        })
        .inner
        .on_hover_text(tr("点击输入轮次，回车跳转。也可拖动数字选择。"));
    if response.dragged() {
        ui.data_mut(|m| m.insert_temp(id, n));
        return None;
    }
    ui.data_mut(|m| m.remove::<usize>(id));
    (n != turn && (response.changed() || response.drag_stopped())).then_some(n)
}

pub(super) fn step(ui: &mut Ui, text: &str, enabled: bool) -> bool {
    ui.add_enabled(
        enabled,
        egui::Button::new(em(ui, text, 13., pal().accent))
            .frame(false)
            .min_size(vec2(0., 28.)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .on_hover_text(tr("在当前筛选范围中移动，左右方向键也可切换"))
    .clicked()
}

/// Selectable local text without a copy in widget telemetry. A long message
/// expands in place so that there is only one vertical reading surface.
fn selectable(ui: &mut Ui, text: &str, question: bool) {
    let style = if question {
        em(ui, text, 15., pal().text)
    } else {
        rt(text, 14., pal().text)
    };
    let (pos, galley, response) = egui::Label::new(style.line_height(Some(22.)))
        .wrap()
        .selectable(true)
        .layout_in_ui(ui);
    if ui.is_rect_visible(response.rect) {
        egui::text_selection::LabelSelectionState::label_text_selection(
            ui,
            &response,
            pos,
            galley,
            pal().text,
            Stroke::NONE,
        );
    }
}

pub(super) fn line(ui: &mut Ui, label: &str, ink: Color32, body: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 9.;
        let label_width = [tr("提问"), tr("技能"), tr("执行结果"), tr("最终回答")]
            .into_iter()
            .map(|s| {
                ui.painter()
                    .layout_no_wrap(s.into(), medium(ui, 13.), ink)
                    .size()
                    .x
                    .ceil()
            })
            .fold(54., f32::max);
        ui.allocate_ui_with_layout(
            vec2(label_width, 22.),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.set_min_width(label_width);
                ui.label(em(ui, label, 13., ink));
            },
        );
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(7., 3.);
            body(ui);
        });
    });
}
fn preview(text: &str, limit: usize) -> &str {
    let mut breaks = 0;
    for (i, (offset, c)) in text.char_indices().enumerate() {
        if c == '\n' {
            breaks += 1;
        }
        if i >= limit || breaks >= 4 {
            return text[..offset].trim_end();
        }
    }
    text
}
fn message(ui: &mut Ui, text: &str, question: bool, expanded: &mut bool) {
    let snippet = preview(text, if question { 116 } else { 190 });
    let long = snippet.len() < text.len();
    selectable(
        ui,
        if *expanded || !long { text } else { snippet },
        question,
    );
    if long
        && link(
            ui,
            if *expanded {
                tr("收起全文")
            } else {
                tr("展开全文")
            },
        )
    {
        *expanded = !*expanded;
    }
}

pub(super) fn prompt(ui: &mut Ui, data: &Exchange, child: bool, expanded: &mut bool) {
    if !data.question.is_empty() {
        line(ui, tr("提问"), pal().accent, |ui| {
            message(ui, &data.question, true, expanded)
        });
    } else if data.automation.is_none() {
        line(ui, tr("提问"), pal().muted, |ui| {
            ui.label(rt(
                if child {
                    tr("子线程未记录本轮的独立提问")
                } else {
                    tr("本轮未记录提问")
                },
                13.,
                pal().muted,
            ));
        });
    }
}

pub(super) fn result(ui: &mut Ui, data: &Exchange, expanded: &mut bool) {
    let automated = data.automation.is_some();
    line(
        ui,
        if automated {
            tr("执行结果")
        } else {
            tr("最终回答")
        },
        pal().muted,
        |ui| {
            if data.answer.is_empty() {
                ui.label(rt(
                    if automated {
                        tr("这次检查没有记录结果正文")
                    } else {
                        tr("本轮未记录最终回答")
                    },
                    13.,
                    pal().muted,
                ));
            } else {
                message(ui, &data.answer, false, expanded);
            }
            if data.truncated {
                ui.label(rt(tr("原文较长，已达到本机展示上限。"), 12., pal().muted));
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, FullOutput, Modifiers, PointerButton, Pos2, RawInput, Shape};

    fn locate(output: &FullOutput, text: &str) -> Pos2 {
        output
            .shapes
            .iter()
            .find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text() == text => {
                    Some(t.visual_bounding_rect().center())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing text {text}"))
    }
    fn button(pos: Pos2, pressed: bool) -> Event {
        Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }
    fn render(ctx: &egui::Context, events: Vec<Event>, f: impl FnOnce(&mut Ui)) -> FullOutput {
        let mut f = Some(f);
        ctx.run(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(480., 660.))),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| f.take().unwrap()(ui));
            },
        )
    }
    #[test]
    fn enter_jumps_to_a_distant_turn_without_requesting_intermediate_values() {
        let ctx = egui::Context::default();
        let frame = |events| {
            let mut goto = None;
            let output = render(&ctx, events, |ui| goto = turn_picker(ui, 136, 1200));
            (output, goto)
        };
        let pos = locate(&frame(vec![]).0, "136");
        frame(vec![Event::PointerMoved(pos), button(pos, true)]);
        frame(vec![button(pos, false)]);
        frame(vec![]);
        assert_eq!(frame(vec![Event::Text("1183".into())]).1, None);
        let enter = Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(vec![enter]).1, Some(1183));
    }
    #[test]
    fn double_click_selects_text_and_only_explicit_copy_exports_it() {
        let ctx = egui::Context::default();
        let frame = |events| render(&ctx, events, |ui| selectable(ui, "syntheticAnswer", false));
        let pos = locate(&frame(vec![]), "syntheticAnswer");
        for _ in 0..2 {
            frame(vec![Event::PointerMoved(pos), button(pos, true)]);
            let out = frame(vec![button(pos, false)]).platform_output;
            assert!(out.commands.is_empty());
            assert!(
                out.events
                    .iter()
                    .all(|e| e.widget_info().label.as_deref() != Some("syntheticAnswer"))
            );
        }
        assert!(
            matches!(frame(vec![Event::Copy]).platform_output.commands.as_slice(),
          [egui::OutputCommand::CopyText(text)] if text=="syntheticAnswer")
        );
    }
    #[test]
    fn long_text_expands_in_the_page_and_does_not_cover_the_answer() {
        let ctx = egui::Context::default();
        let data = Exchange {
            question: "核对一组数据。".repeat(90),
            answer: "done".into(),
            ..Default::default()
        };
        let mut full = false;
        let mut frame = |events| {
            render(&ctx, events, |ui| {
                prompt(ui, &data, false, &mut full);
                result(ui, &data, &mut false);
            })
        };
        let f = frame(vec![]);
        let more = locate(&f, "展开全文");
        assert!(more.y < locate(&f, "done").y);
        frame(vec![Event::PointerMoved(more), button(more, true)]);
        frame(vec![button(more, false)]);
        let big = frame(vec![]);
        assert!(locate(&big, &data.question).y < locate(&big, "收起全文").y);
        for s in &big.shapes {
            if let Shape::Text(t) = &s.shape {
                assert!(t.visual_bounding_rect().right() <= s.clip_rect.right() + 1.);
            }
        }
    }
    #[test]
    fn heartbeat_has_a_result_not_a_fake_question() {
        let ctx = egui::Context::default();
        let data = Exchange {
            automation: Some(Default::default()),
            answer: "无需重复发送。".into(),
            ..Default::default()
        };
        let f = render(&ctx, vec![], |ui| {
            prompt(ui, &data, false, &mut false);
            result(ui, &data, &mut false);
        });
        locate(&f, "执行结果");
        assert!(
            !f.shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text().contains("提问")))
        );
    }
}
