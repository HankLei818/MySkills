//! Main reading surface. A time-ordered page keeps each question, the
//! evidence of the skills involved and the actual answer together.
use super::navigation::{PAGE, Sequence};
use super::*;
use crate::i18n::{msg, tr};
use crate::logreaders::dialog::Exchange;

fn tab(ui: &mut Ui, text: &str, selected: bool) -> bool {
    let font = medium(ui, 14.);
    let color = if selected { pal().accent } else { pal().muted };
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, color);
    let (r, response) = ui.allocate_exact_size(vec2(galley.size().x + 10., 36.), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter()
            .rect_filled(r.shrink2(vec2(0., 4.)), 5, pal().soft);
    }
    ui.painter()
        .galley(r.center() - galley.size() / 2., galley, color);
    if selected {
        ui.painter().hline(
            r.x_range(),
            r.bottom() - 1.,
            Stroke::new(2_f32, pal().accent),
        );
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, text)
    });
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

impl ReplayUi {
    pub(super) fn heading(&mut self, ui: &mut Ui, row: &Value, map: &TurnMap<'_>, available: bool) {
        let compact = ui.available_width() < 630.;
        let observed = map.skills.len();
        let known = map
            .skills
            .keys()
            .filter(|&&skill| matches!(s(&row["reviews"][skill]["result"]), "pass" | "fail"))
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = if compact { 8. } else { 13. };
            if !s(&row["parent"]).is_empty() {
                ui.label(rt(tr("本线程"), 13., pal().muted));
            }
            ui.label(em(
                ui,
                if observed == 1 {
                    tr("1 个技能").to_owned()
                } else {
                    msg!("{observed} 个技能", observed)
                },
                14.,
                pal().text,
            ))
            .on_hover_text(tr("仅统计这条线程里留下事件的技能，补录预期单列"));
            ui.label(rt(
                if map.turns.len() == 1 {
                    tr("1 轮有技能").to_owned()
                } else {
                    msg!("{} 轮有技能", number(map.turns.len() as u64))
                },
                13.,
                pal().muted,
            ));
            if !compact {
                ui.label(rt(
                    if map.logs.len() == 1 {
                        tr("1 条记录").to_owned()
                    } else {
                        msg!("{} 条记录", number(map.logs.len() as u64))
                    },
                    13.,
                    pal().muted,
                ));
            }
            if map.failures.total > 0 {
                let (text, color) = map.failures.status();
                let response = ui
                    .add(egui::Button::new(em(ui, &text, 13., color)).frame(false))
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr(
                        "查看失败轮次。读取入口文件不等于已加载技能，交付结果需单独验收。",
                    ));
                if response.clicked() {
                    self.browse.view = View::Dialogue;
                    self.apply_filter(map, Range::Failures, String::new());
                    if let Some(i) = map
                        .logs
                        .iter()
                        .enumerate()
                        .filter(|(_, e)| e["failed"] == true)
                        .min_by_key(|(i, _)| !map.follow_ups.get(*i).is_empty())
                        .map(|(i, _)| i)
                    {
                        self.go_event(map, i, false);
                    }
                }
            }
            if observed > 0 && !compact {
                ui.label(rt(
                    if known == 0 {
                        tr("尚未复核").into()
                    } else {
                        msg!("已复核 {known}/{observed}", known, observed)
                    },
                    13.,
                    pal().muted,
                ))
                .on_hover_text(tr("本线程已明确判定最终结果的技能数"));
            }
        });
        ui.add_space(3.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = if compact { 6. } else { 16. };
            for (view, label) in [
                (View::Dialogue, tr("逐轮对话")),
                (View::Overview, tr("技能总览")),
                (View::Graph, tr("轨迹图")),
            ] {
                if view == View::Graph && map.turns.is_empty() {
                    continue;
                }
                if tab(ui, label, self.browse.view == view) && view != self.browse.view {
                    self.browse.view = view;
                    self.next_at = None;
                    self.scroll_up = true;
                    self.evidence = false;
                    self.browse.reveal = true;
                    self.answers.clear_page();
                    if view == View::Graph && !self.manual.is_empty() {
                        self.apply_filter(map, Range::Skills, String::new());
                    }
                }
            }
            if self.browse.view == View::Dialogue {
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if !available {
                        ui.label(rt(tr("原始日志未启用或不可读"), 12., pal().muted));
                    } else {
                        let visible = self.answers.open;
                        let label = if visible {
                            tr("隐藏问答")
                        } else {
                            tr("显示问答")
                        };
                        if ui
                            .add(
                                egui::Button::new(em(ui, label, 13., pal().accent)).frame(!visible),
                            )
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text(tr(
                                "只在本机读取当前页。隐藏后释放正文，不写入索引或发送给模型。",
                            ))
                            .clicked()
                        {
                            self.concealed = visible;
                            if visible {
                                self.close_answers();
                            } else {
                                self.answers.open = true;
                                self.browse.reveal = true;
                            }
                            ui.ctx().request_repaint();
                        }
                    }
                });
            }
        });
        rule(ui);
    }

    fn filters(&mut self, ui: &mut Ui, map: &TurnMap<'_>, allow_checks: bool) {
        let mut range = self.browse.range;
        let mut lane = self.lane.clone();
        let caption = match range {
            Range::All => msg!("全部 {} 轮", map.total),
            Range::Skills => msg!("有技能 {} 轮", map.list(Range::Skills, &lane, None).len()),
            Range::Failures => {
                msg!("有失败 {} 轮", map.list(Range::Failures, &lane, None).len())
            }
            Range::Conversation => tr("跳过纯巡检").into(),
        };
        egui::ComboBox::from_id_salt("rounds")
            .selected_text(rt(&caption, 13., pal().text))
            .width((ui.available_width() - 346.).clamp(107., 166.))
            .truncate()
            .show_ui(ui, |ui| {
                for (r, t) in [
                    (Range::All, msg!("全部轮次  ·  {}", map.total)),
                    (Range::Skills, msg!("有技能记录  ·  {}", map.turns.len())),
                    (
                        Range::Failures,
                        msg!(
                            "有失败记录  ·  {}",
                            map.list(Range::Failures, "", None).len()
                        ),
                    ),
                    (Range::Conversation, tr("跳过纯巡检").to_owned()),
                ] {
                    if r == Range::Skills && map.turns.is_empty()
                        || r == Range::Failures && map.failures.total == 0
                        || r == Range::Conversation && !allow_checks
                    {
                        continue;
                    }
                    if ui
                        .selectable_label(range == r && (lane.is_empty() || r == Range::Skills), t)
                        .on_hover_text(match r {
                            Range::All => tr("包括未出现技能记录的轮次，清除单技能筛选"),
                            Range::Conversation => {
                                tr("略过无人工输入且没有技能记录的定时任务，保留原始轮号")
                            }
                            Range::Skills => tr("仅看留下技能事件的轮次"),
                            Range::Failures => tr("查看所有请求失败的轮次"),
                        })
                        .clicked()
                    {
                        range = r;
                        if r != Range::Skills {
                            lane.clear();
                        }
                    }
                }
            })
            .response
            .on_hover_text(caption);
        if !map.skills.is_empty() {
            let width = (ui.available_width() - 256.).clamp(97., 210.);
            let label = if lane.is_empty() {
                tr("全部技能").to_owned()
            } else {
                lane.clone()
            };
            egui::ComboBox::from_id_salt("one-skill")
                .width(width)
                .truncate()
                .selected_text(rt(
                    &label,
                    13.,
                    if lane.is_empty() {
                        pal().text
                    } else {
                        pal().accent
                    },
                ))
                .show_ui(ui, |ui| {
                    ui.set_min_width(205.);
                    if ui
                        .selectable_label(lane.is_empty(), tr("全部技能"))
                        .clicked()
                    {
                        lane.clear();
                    }
                    for (name, events) in &map.skills {
                        if ui
                            .selectable_label(
                                lane == *name,
                                msg!("{}  ·  {events} 条", short(name, 36), events),
                            )
                            .on_hover_text(*name)
                            .clicked()
                        {
                            lane = (*name).to_owned();
                            range = Range::Skills;
                        }
                    }
                })
                .response
                .on_hover_text(label);
        }
        if range != self.browse.range || lane != self.lane {
            self.apply_filter(map, range, lane);
            ui.ctx().request_repaint();
        }
    }

    fn change_position(&mut self, ui: &mut Ui, map: &TurnMap<'_>, list: &Sequence, graph: bool) {
        let current = self.current(map.logs);
        let index = list.index(current).unwrap_or_default();
        let blocked = ui.memory(|m| m.top_modal_layer().is_some() || m.any_popup_open())
            || !ui.is_enabled()
            || !ui.input(|i| i.focused);
        if blocked || ui.ctx().wants_keyboard_input() {
            self.next_at = None;
        }
        let mut previous = false;
        let mut next = false;
        let mut play = false;
        if !blocked && !ui.ctx().wants_keyboard_input() {
            ui.input(|i| {
                if i.modifiers.is_none() {
                    previous = i.key_pressed(egui::Key::ArrowLeft);
                    next = i.key_pressed(egui::Key::ArrowRight);
                    play = i.key_pressed(egui::Key::Space);
                }
            });
        }
        let now = ui.input(|i| i.time);
        let advance = self.next_at.is_some_and(|t| now >= t);
        let mut direct = None;
        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = if ui.available_width() > 294. { 9. } else { 4. };
            ui.spacing_mut().button_padding = vec2(4., 4.);
            next |= exchange::step(ui, tr("下一轮"), index + 1 < list.len());
            if matches!(
                crate::i18n::current(),
                crate::i18n::Locale::Zh | crate::i18n::Locale::Ja
            ) {
                ui.label(rt(tr("轮"), 13., pal().muted));
            }
            direct = exchange::turn_picker(ui, current, map.total);
            ui.label(rt(tr("第"), 13., pal().muted));
            previous |= exchange::step(ui, tr("上一轮"), index > 0);
            if (graph || ui.available_width() > 75.) && list.len() > 1 {
                let label = if self.next_at.is_some() {
                    tr("暂停")
                } else {
                    tr("播放")
                };
                play |= ui
                    .add(egui::Button::new(rt(label, 13., pal().muted)).frame(false))
                    .on_hover_text(tr("空格播放或暂停，左右方向键切换轮次"))
                    .clicked();
            }
        });
        let target = if previous {
            list.get(index.saturating_sub(1))
        } else if next || advance {
            list.get(index + 1)
        } else {
            None
        };
        if let Some(n) = direct.or(target) {
            if direct.is_some() && graph && list.index(n).is_none() {
                self.browse.view = View::Dialogue;
            }
            if direct.is_some() && list.index(n).is_none() {
                self.remember_filter(map, current);
            }
            self.move_to(map, n);
            if direct.is_some() {
                self.align_page(map);
            }
            if advance && direct.is_none() && !previous && !next && index + 2 < list.len() {
                self.next_at = Some(now + 1.6);
            }
            ui.ctx().request_repaint();
        } else if advance {
            self.next_at = None;
        }
        if play && list.len() > 1 {
            if self.next_at.is_some() {
                self.next_at = None;
            } else {
                if index + 1 >= list.len() {
                    self.move_to(map, list.get(0).unwrap());
                }
                self.next_at = Some(now + 1.6);
            }
        }
        if let Some(at) = self.next_at {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64((at - now).max(0.)));
        }
    }

    pub(super) fn body(
        &mut self,
        ui: &mut Ui,
        row: &Value,
        map: &TurnMap<'_>,
        source: Option<Workspace<'_>>,
        root: Option<&Value>,
        action: &mut Option<Action>,
    ) {
        if self.browse.view == View::Overview {
            let mut chosen = None;
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .id_salt(("skill-overview", &self.sid))
                .show(ui, |ui| {
                    ui.add_space(9.);
                    chosen = overview::show(ui, row, &map.follow_ups, action, self.read_only);
                });
            if let Some(i) = chosen
                && let Some(event) = map.logs.get(i)
            {
                let returning = self.browse.range == Range::Failures && event["failed"] != true;
                if !returning {
                    self.apply_filter(map, Range::Skills, s(&event["skill"]).to_owned());
                }
                self.go_event(map, i, true);
                self.lane = s(&event["skill"]).to_owned();
                self.align_page(map);
                if source.is_some() && !self.concealed {
                    self.answers.open = true;
                }
                ui.ctx().request_repaint();
            }
            return;
        }
        let graph = self.browse.view == View::Graph;
        ui.add_space(3.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            ui.spacing_mut().button_padding = vec2(7., 6.);
            if graph {
                ui.label(em(ui, tr("技能轨迹"), 15., pal().text));
                if !self.lane.is_empty() && link(ui, tr("全部技能")) {
                    self.lane.clear();
                }
            } else {
                self.filters(ui, map, self.answers.open && row["agent"] == "Codex");
            }
            let scope = if graph {
                Range::Skills
            } else {
                self.browse.range
            };
            let mut list = map.list(scope, &self.lane, self.answers.hidden_turns());
            if graph
                && let Some(n) = self.browse.manual_turn
                && let Sequence::Only(turns) = &mut list
                && let Err(at) = turns.binary_search(&n)
            {
                turns.insert(at, n);
            }
            self.change_position(ui, map, &list, graph);
        });
        if self.browse.view == View::Graph {
            let visible = (0..map.logs.len())
                .filter(|&i| map.allowed(i, Range::Skills, &self.lane))
                .collect::<Vec<_>>();
            if !visible.is_empty() {
                self.timeline(ui, map, &visible);
                if self.browse.view == View::Dialogue {
                    self.align_page(map);
                    if source.is_some() && !self.concealed {
                        self.answers.open = true;
                    }
                }
            }
            ui.label(rt(
                tr("点击技能或事件，回到对应轮次的对话和证据。"),
                13.,
                pal().muted,
            ));
            return;
        }
        if self.browse.range == Range::Conversation
            && let Some(source) = source
            && !self.answers.classify(ui, source, &self.sid)
        {
            return;
        }
        let list = map.list(self.browse.range, &self.lane, self.answers.hidden_turns());
        if list.len() == 0 {
            ui.add_space(20.);
            ui.label(em(ui, tr("当前范围没有可显示的对话"), 16., pal().text));
            if link(ui, tr("查看全部轮次")) {
                self.apply_filter(map, Range::All, String::new());
            }
            return;
        }
        let mut current = self.current(map.logs);
        if list.index(current).is_none() {
            current = list.get(0).unwrap();
            self.move_to(map, current);
        }
        let index = list.index(current).unwrap_or(0);
        let page = if self.browse.single {
            vec![current]
        } else {
            list.page(index, self.browse.offset)
        };
        let can_return = root.filter(|main| {
            main["id"] != row["id"]
                && main["agent"] == row["agent"]
                && s(&main["parent"]).is_empty()
                && source.is_some_and(|(_, ds)| !ds.retained.contains(s(&main["id"])))
        });
        if let Some(source) = source
            && self.answers.open
            && self.answers.read_page(ui, source, &self.sid, &page)
        {
            self.browse.reveal = true;
        }
        if self.answers.failed() {
            ui.horizontal_wrapped(|ui| {
                ui.label(rt(
                    tr("无法核对这页问答，请检查来源或重新扫描。"),
                    13.,
                    pal().warn,
                ));
                if link(ui, tr("重试")) {
                    self.answers.clear_page();
                    ui.ctx().request_repaint();
                }
            });
        }
        if map.logs.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(rt(tr("这条线程没有可定位的技能事件"), 13., pal().muted));
                if !self.read_only && link(ui, tr("+ 补录预期技能")) {
                    *action = Some(Action::Add);
                }
            });
        }
        if self.browse.single {
            ui.horizontal(|ui| {
                ui.label(rt(tr("已定位到主会话的原始轮次"), 13., pal().muted));
                if link(ui, tr("查看前后对话")) {
                    self.reveal_turn();
                    ui.ctx().request_repaint();
                }
            });
        } else if (list.len() > PAGE || self.browse.back_to.is_some())
            && self.page_links(ui, map, &list, index)
        {
            return;
        }
        rule(ui);
        let restore = self.browse.restore_scroll;
        if !self.answers.is_loading() {
            self.browse.restore_scroll = None;
        }
        let scroll = std::mem::take(&mut self.scroll_up) || restore.is_some();
        let reveal = std::mem::take(&mut self.browse.reveal) && restore.is_none();
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("thread-dialogue", &self.sid))
            .auto_shrink([false, false])
            .animated(false);
        if scroll {
            area = area.vertical_scroll_offset(restore.unwrap_or(0.));
        }
        let mut goto = None;
        let mut first_visible = None;
        let mut active_visible = false;
        let viewport = area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            if !self.manual.is_empty() {
                let manual = self.manual.clone();
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 6.;
                    self.details(ui, row, map, &manual, None, action);
                });
                rule(ui);
            }
            for &n in &page {
                let rect = ui
                    .push_id(("round", n), |ui| {
                        ui.set_width((ui.available_width() - 5.).max(1.));
                        ui.spacing_mut().item_spacing = vec2(8., 6.);
                        let active = current == n && self.manual.is_empty();
                        let reply = self.answers.get(n);
                        let indices = map.at(n);
                        let auto = reply.as_ref().and_then(|x| x.automation);
                        let stamp = auto
                            .and_then(|x| x.at)
                            .map(|at| at.timestamp())
                            .or_else(|| reply.as_ref().and_then(|x| x.started))
                            .or_else(|| {
                                indices
                                    .first()
                                    .and_then(|&i| map.logs[i]["time"].as_f64())
                                    .filter(|ts| *ts > 0.)
                                    .map(|ts| ts as i64)
                            })
                            .and_then(|ts| DateTime::from_timestamp(ts, 0))
                            .map(|t| t.with_timezone(&Local).format("%m/%d %H:%M").to_string());
                        let offset = ui.cursor().min;
                        ui.horizontal(|ui| {
                            ui.add_space(24.);
                            ui.vertical(|ui| {
                                ui.set_width(ui.available_width());
                                ui.add_space(6.);
                                let top = ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().button_padding = vec2(4., 3.);
                                    let caption = msg!("第 {n} 轮", n);
                                    let head = ui
                                        .add(
                                            egui::Label::new(em(
                                                ui,
                                                &caption,
                                                15.,
                                                if active { pal().accent } else { pal().text },
                                            ))
                                            .sense(Sense::click()),
                                        )
                                        .on_hover_cursor(egui::CursorIcon::PointingHand)
                                        .on_hover_text(tr("选中这一轮，左右键查看相邻轮次"));
                                    if head.clicked() {
                                        goto = Some(n);
                                    }
                                    if let Some(trigger) = auto {
                                        ui.label(em(
                                            ui,
                                            if trigger.triggered {
                                                tr("定时检查")
                                            } else {
                                                tr("自动任务")
                                            },
                                            13.,
                                            pal().muted,
                                        ));
                                        if let Some(notify) = trigger.notify {
                                            ui.label(rt(
                                                if notify {
                                                    tr("建议通知")
                                                } else {
                                                    tr("无需通知")
                                                },
                                                12.5,
                                                pal().muted,
                                            ))
                                            .on_hover_text(tr(
                                                "自动任务的通知决定，不代表已通过验收",
                                            ));
                                        }
                                    }
                                    if let Some(when) = stamp {
                                        ui.label(rt(when, 12.5, pal().muted));
                                    }
                                    if let Some(main) = can_return
                                        && let Some(text) =
                                            reply.as_ref().filter(|x| x.origin.is_some())
                                        && let Some(source) = source
                                        && link(ui, self.answers.origin_label(n))
                                    {
                                        self.next_at = None;
                                        self.answers.origin(
                                            ui,
                                            source,
                                            s(&main["id"]),
                                            n,
                                            Arc::clone(text),
                                        );
                                    }
                                    if auto.is_some() && indices.is_empty() {
                                        ui.label(rt(tr("无技能记录"), 12.5, pal().muted));
                                    }
                                    if !indices.is_empty() {
                                        let opened = active && self.browse.detail;
                                        ui.with_layout(
                                            egui::Layout::right_to_left(Align::Center),
                                            |ui| {
                                                if link(
                                                    ui,
                                                    if opened {
                                                        tr("收起详情")
                                                    } else {
                                                        tr("本轮详情")
                                                    },
                                                ) {
                                                    let i = if active {
                                                        self.cursor
                                                    } else {
                                                        map.choose(
                                                            n,
                                                            self.browse.range,
                                                            &self.lane,
                                                            "",
                                                        )
                                                        .unwrap_or(indices[0])
                                                    };
                                                    self.go_event(map, i, !opened);
                                                    ui.ctx().request_repaint();
                                                }
                                                if self.browse.range != Range::All
                                                    && ui.available_width() > 86.
                                                    && link(ui, tr("看前后文"))
                                                {
                                                    self.show_context(map, n);
                                                    ui.ctx().request_repaint();
                                                }
                                            },
                                        );
                                    }
                                    head.rect.center().y
                                });
                                let dot = pos2(offset.x + 8., top.inner);
                                let ink = if active { pal().accent } else { pal().stroke };
                                ui.painter().circle_filled(
                                    dot,
                                    if active { 4.5 } else { 3.5 },
                                    ink,
                                );
                                if active {
                                    ui.painter().circle_stroke(
                                        dot,
                                        7.5,
                                        Stroke::new(1_f32, ink.gamma_multiply(0.48)),
                                    );
                                }
                                if let Some(data) = reply.as_ref() {
                                    self.text(ui, data, n, true, !s(&row["parent"]).is_empty());
                                } else if self.answers.is_loading() {
                                    ui.label(rt(tr("正在从本机读取这一页…"), 13., pal().muted));
                                }
                                if !indices.is_empty() {
                                    self.skill_line(ui, map, n, active);
                                } else if !map.logs.is_empty() && auto.is_none() {
                                    exchange::line(ui, tr("技能"), pal().muted, |ui| {
                                        ui.label(rt(tr("本轮未记录技能事件"), 13., pal().muted));
                                    });
                                }
                                if let Some(data) = reply.as_ref() {
                                    self.text(ui, data, n, false, false);
                                }
                                if active
                                    && self.browse.detail
                                    && !indices.is_empty()
                                    && self.browse.manual_turn.is_none()
                                    && let Some(e) =
                                        map.logs.get(self.cursor).filter(|e| turn(e) == n as i64)
                                {
                                    ui.add_space(3.);
                                    let before = self.cursor;
                                    egui::Frame::new()
                                        .fill(pal().soft)
                                        .corner_radius(9)
                                        .inner_margin(12)
                                        .show(ui, |ui| {
                                            ui.set_width(ui.available_width());
                                            self.details(
                                                ui,
                                                row,
                                                map,
                                                s(&e["skill"]),
                                                source.map(|(_, ds)| ds),
                                                action,
                                            );
                                        });
                                    if self.cursor != before {
                                        let target = self.cursor;
                                        self.cursor = before;
                                        self.go_event(map, target, true);
                                        ui.ctx().request_repaint();
                                    }
                                }
                                ui.add_space(12.);
                            });
                        });
                        let bottom = ui.min_rect().bottom();
                        let top_y = offset.y + 19.;
                        let spine = ui.painter();
                        if n != page[0] {
                            spine.vline(
                                offset.x + 8.,
                                offset.y..=top_y - 9.,
                                Stroke::new(1_f32, pal().line),
                            );
                        }
                        if n != *page.last().unwrap() {
                            spine.vline(
                                offset.x + 8.,
                                top_y + 10.0..=bottom,
                                Stroke::new(1_f32, pal().line),
                            );
                        }
                    })
                    .response
                    .rect;
                if reveal && n == current {
                    ui.scroll_to_rect(rect, Some(Align::Min));
                }
                let clip = ui.clip_rect().shrink(22.);
                if rect.intersects(clip) {
                    first_visible.get_or_insert(n);
                    active_visible |= n == current;
                }
                if n != *page.last().unwrap() {
                    rule(ui);
                }
            }
        });
        if let Some(n) = goto {
            self.move_to(map, n);
            ui.ctx().request_repaint();
        } else if !active_visible
            && !reveal
            && !scroll
            && !self.browse.reveal
            && !self.browse.detail
            && !self.answers.is_loading()
            && !self.evidence
            && self.next_at.is_none()
            && self.manual.is_empty()
            && viewport.state.offset.y != self.browse.scroll_offset
            && let Some(n) = first_visible
        {
            // User scrolling moved the selected question completely offscreen.
            // Update the toolbar without scrolling back or stealing text selection.
            self.move_to(map, n);
            self.browse.reveal = false;
            ui.ctx().request_repaint();
        }
        self.browse.scroll_offset = viewport.state.offset.y;
        if action.is_none()
            && let Some(main) = can_return
            && let Some((n, reply)) = self.answers.linked(ui)
        {
            self.pending = Some(Focus::Linked(s(&main["id"]).to_owned(), n, reply));
            *action = Some(Action::Pick(s(&main["id"]).to_owned()));
            ui.ctx().request_repaint();
        }
    }

    fn text(&mut self, ui: &mut Ui, data: &Exchange, n: usize, question: bool, child: bool) {
        let key = (n, question);
        let mut expanded = self.browse.long.contains(&key);
        if question {
            exchange::prompt(ui, data, child, &mut expanded);
        } else {
            exchange::result(ui, data, &mut expanded);
        }
        if expanded {
            self.browse.long.insert(key);
        } else {
            self.browse.long.remove(&key);
        }
    }

    fn page_links(
        &mut self,
        ui: &mut Ui,
        map: &TurnMap<'_>,
        list: &Sequence,
        index: usize,
    ) -> bool {
        let page = list.window(index, self.browse.offset);
        ui.horizontal(|ui| {
            ui.spacing_mut().button_padding = vec2(4., 2.);
            if let Some(previous) = &self.browse.back_to {
                let label = match previous.range {
                    Range::Failures => tr("返回失败筛选"),
                    Range::Skills => tr("返回技能筛选"),
                    Range::Conversation => tr("返回跳过巡检的对话"),
                    Range::All => tr("返回对话"),
                };
                if link(ui, label) {
                    self.return_to_filter(map);
                    ui.ctx().request_repaint();
                    return true;
                }
            }
            if list.len() <= PAGE {
                return false;
            }
            ui.label(rt(
                msg!(
                    "第 {}–{} 条，共 {} 条",
                    page.start + 1,
                    page.end,
                    number(list.len() as u64)
                ),
                12.5,
                pal().muted,
            ))
            .on_hover_text(tr("按当前筛选计数，每条对话保留原始轮号"));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let next = exchange::step(ui, tr("下一页"), page.end < list.len());
                let prev = exchange::step(ui, tr("上一页"), page.start > 0);
                let next_index = if next {
                    Some(page.end)
                } else if prev {
                    Some(page.start.saturating_sub(PAGE))
                } else {
                    None
                };
                if let Some(n) = next_index.and_then(|idx| list.get(idx)) {
                    self.move_to(map, n);
                    self.scroll_up = true;
                    ui.ctx().request_repaint();
                }
            });
            false
        })
        .inner
    }

    fn skill_line(&mut self, ui: &mut Ui, map: &TurnMap<'_>, n: usize, active: bool) {
        // Preserve log order, foregrounding the focused skill and failed requests.
        // Multiple reads of one file must never hide a failure in the same turn.
        let mut groups = skill_groups(map, n);
        let selected = active
            .then(|| map.logs.get(self.cursor))
            .flatten()
            .map(|e| s(&e["skill"]));
        groups.sort_by_key(|g| (self.lane != g.name, g.failed == 0, selected != Some(g.name)));
        let expanded = self.browse.expanded.contains(&n);
        let count = groups.len();
        let limit = if self.lane.is_empty() { 3 } else { 1 };
        exchange::line(ui, tr("技能"), pal().muted, |ui| {
            let width = ui.available_width();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(9., 4.);
                ui.spacing_mut().button_padding = vec2(3., 2.);
                for group in groups
                    .into_iter()
                    .take(if expanded { count } else { limit })
                {
                    let (name, i, k) = (group.name, group.event, group.count);
                    let on = selected == Some(name) && self.browse.detail;
                    let (summary, ink) = group.display(map.logs);
                    let hover = msg!(
                        "{name} · 第 {n} 轮，共 {k} 条事件\n点击查看本轮记录、复核或转为用例",
                        name,
                        n,
                        k
                    );
                    if skill_button(ui, name, &summary, ink, on || self.lane == name, width)
                        .on_hover_text(hover)
                        .clicked()
                    {
                        self.go_event(map, i, !on);
                        ui.ctx().request_repaint();
                    }
                    if on && i == self.cursor {
                        continue;
                    }
                    for (j, label) in map.follow_ups.links(i) {
                        if link(ui, &label) {
                            self.follow(map, i, j);
                            ui.ctx().request_repaint();
                        }
                    }
                }
                if count > limit {
                    let label = if expanded {
                        tr("收起技能").to_owned()
                    } else {
                        msg!("另有 {} 个", count - limit)
                    };
                    if link(ui, &label) {
                        if expanded {
                            self.browse.expanded.remove(&n);
                        } else {
                            self.browse.expanded.insert(n);
                        }
                        ui.ctx().request_repaint();
                    }
                }
            });
        });
    }
}

struct SkillGroup<'a> {
    name: &'a str,
    event: usize,
    count: usize,
    failed: usize,
    mixed: bool,
}
impl SkillGroup<'_> {
    fn display(&self, logs: &[Value]) -> (String, Color32) {
        let (signal, tone) = evidence_label(&logs[self.event]);
        let label = if self.failed > 0 && self.failed < self.count {
            msg!("{} 条 · {} 次失败", self.count, self.failed)
        } else if self.mixed {
            msg!("{} 条记录", self.count)
        } else if self.count > 1 {
            format!("{signal} ×{}", self.count)
        } else {
            signal.to_owned()
        };
        (
            label,
            if self.mixed && self.failed == 0 {
                pal().muted
            } else {
                tone
            },
        )
    }
}
fn skill_groups<'a>(map: &TurnMap<'a>, n: usize) -> Vec<SkillGroup<'a>> {
    let mut groups = vec![];
    let mut positions = HashMap::new();
    for &i in map.at(n) {
        let event = &map.logs[i];
        let name = s(&event["skill"]);
        let index = *positions.entry(name).or_insert_with(|| {
            groups.push(SkillGroup {
                name,
                event: i,
                count: 0,
                failed: 0,
                mixed: false,
            });
            groups.len() - 1
        });
        let g = &mut groups[index];
        g.count += 1;
        g.mixed |= evidence_label(&map.logs[g.event]).0 != evidence_label(event).0;
        if event["failed"] == true {
            if g.failed == 0
                || (!map.follow_ups.get(g.event).is_empty() && map.follow_ups.get(i).is_empty())
            {
                g.event = i;
            }
            g.failed += 1;
        }
    }
    groups
}

fn skill_button(
    ui: &mut Ui,
    name: &str,
    status: &str,
    ink: Color32,
    selected: bool,
    width: f32,
) -> egui::Response {
    let text = if selected { pal().accent } else { pal().text };
    let label = ui
        .painter()
        .layout_no_wrap(status.to_owned(), FontId::proportional(12.), ink);
    let mut job = egui::text::LayoutJob::simple_singleline(name.to_owned(), medium(ui, 13.), text);
    job.wrap.max_width = (width.min(290.) - label.size().x - 42.).max(16.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let title = ui.painter().layout_job(job);
    let w = title.size().x + label.size().x + 41.;
    let (r, response) = ui.allocate_exact_size(vec2(w, 27.), Sense::click());
    let p = ui.painter();
    let fill = if response.hovered() || response.has_focus() {
        pal().hover
    } else if selected {
        pal().tint
    } else if ink == pal().bad {
        pal().blend(ink, 0.09)
    } else {
        pal().soft
    };
    p.rect_filled(r, 6, fill);
    let center = r.left_center();
    crate::marks::tile(
        p,
        Rect::from_center_size(center + vec2(13., 0.), vec2(18., 18.)),
        name,
    );
    p.galley(center + vec2(27., -title.size().y / 2.), title, text);
    p.galley(
        r.right_center() - vec2(label.size().x + 7., label.size().y / 2.),
        label,
        ink,
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("{name} {status}"))
    });
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_retry_cannot_multiply_the_failure_count_or_hide_an_unresolved_failure() {
        let row = json!({"events":[
            {"turn":4,"skill":"alpha","failed":true,"recoveredByLine":18},
            {"turn":4,"skill":"alpha","kind":"read","line":18},
            {"turn":4,"skill":"alpha","kind":"read","line":20},
            {"turn":4,"skill":"beta","kind":"loaded"},
            {"turn":4,"skill":"beta","kind":"inferred"},
            {"turn":5,"skill":"alpha","failed":true,"recoveredByLine":30},
            {"turn":5,"skill":"alpha","kind":"read","line":30},
            {"turn":5,"skill":"alpha","failed":true,"recoveredByLine":null}
        ]});
        let map = TurnMap::new(&row);
        let first = skill_groups(&map, 4);
        assert_eq!(first.len(), 2);
        assert_eq!(first[0].display(map.logs).0, "3 条 · 1 次失败");
        assert_eq!(first[1].display(map.logs).0, "2 条记录");
        let second = skill_groups(&map, 5);
        assert_eq!(second[0].display(map.logs).0, "3 条 · 2 次失败");
        assert_eq!(second[0].event, 7);
    }

    #[test]
    fn every_jump_alignment_pages_forward_and_back_without_losing_a_turn() {
        for count in [1, 12, 13, 38, 1208] {
            let list = Sequence::Except(count, Vec::new());
            for offset in 0..PAGE {
                let mut pos = 0;
                let mut all = vec![];
                while pos < count {
                    let window = list.window(pos, offset);
                    assert!(window.contains(&pos) && window.len() <= PAGE);
                    if pos > 0 {
                        assert_eq!(list.window(pos.saturating_sub(PAGE), offset).end, pos);
                    }
                    all.extend(list.page(pos, offset));
                    pos = window.end;
                }
                assert_eq!(all, (1..=count).collect::<Vec<_>>());
            }
        }
    }
}
