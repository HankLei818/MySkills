//! Replay orders matched threads by recency. Folding is a view over those
//! matches; a parent outside the filter may supply context, never its events.
use super::*;
use myskills::i18n::{msg, tr};
use myskills::replay_ui::{FollowUps, SessionLabels};
use std::{collections::HashMap, sync::Weak};

#[derive(Clone, Copy, Default)]
struct Line {
    index: usize,
    root: usize,
    more: usize,
    nested: bool,
    open: bool,
}

#[derive(Default)]
pub(super) struct View {
    source: Weak<Vec<usize>>,
    open: Option<usize>,
    flat: bool,
    lines: Arc<Vec<Line>>,
    groups: usize,
    filters: Option<(String, String, String, String)>,
}

impl View {
    fn layout(
        &mut self,
        threads: &prepared::Threads,
        rows: &Arc<Vec<usize>>,
        flat: bool,
        open: Option<usize>,
    ) -> Arc<Vec<Line>> {
        let source = Arc::downgrade(rows);
        if self.source.ptr_eq(&source) && self.flat == flat && self.open == open {
            return Arc::clone(&self.lines);
        }
        let mut lines = Vec::<Line>::with_capacity(rows.len());
        let mut groups = HashMap::new();
        for &i in rows.iter() {
            let root = threads.root(i);
            if !flat && threads.has_children() {
                let group = *groups.entry(root).or_insert(lines.len());
                if let Some(first) = lines.get_mut(group) {
                    first.more += 1;
                    if i == root && open == Some(root) {
                        first.index = i;
                    }
                    continue;
                }
            }
            lines.push(Line {
                index: i,
                root,
                ..Default::default()
            });
        }
        self.groups = lines.len();
        if let Some(root) = open
            && let Some(&group) = groups.get(&root)
            && lines[group].more > 0
        {
            lines[group].open = true;
            let primary = lines[group].index;
            let children = rows
                .iter()
                .copied()
                .filter(|&i| i != primary && threads.root(i) == root)
                .map(|index| Line {
                    index,
                    root,
                    nested: true,
                    ..Default::default()
                });
            lines.splice(group + 1..group + 1, children);
        }
        self.source = source;
        self.open = open;
        self.flat = flat;
        self.lines = Arc::new(lines);
        Arc::clone(&self.lines)
    }
}

impl App {
    pub(super) fn session_sidebar(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        ui.horizontal(|ui| {
            ui.add_space(6.);
            heading(ui, tr("会话复盘"), 17.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(6.);
                let rows = self.session_entries();
                ui.label(
                    RichText::new(format!("{} / {}", rows.len(), ds.sessions.len()))
                        .size(12.5)
                        .color(pal().muted),
                )
                .on_hover_text(tr("筛选匹配的线程数 / 全部线程数。归组只改变显示方式。"));
            });
        });
        ui.add_space(7.);
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(7.);
                search(
                    ui,
                    &mut self.nav.query,
                    ui.available_width() - 7.,
                    (tr("搜索标题、项目、技能、模型"), tr("搜索")),
                    &mut self.search_next,
                )
            })
            .inner
            .on_hover_text(tr("搜索标题、编号、时间、项目、技能或模型"));
        if resp.changed() {
            self.reveal = true;
            self.nav.session_scroll = None;
        }
        ui.horizontal(|ui| {
            ui.add_space(7.);
            ui.visuals_mut().widgets.inactive.weak_bg_fill = pal().panel;
            let w = (ui.available_width() - 42.) * 0.5;
            let previous = (self.nav.agent.clone(), self.nav.filter.clone());
            let compact = w < 109.;
            let a = if self.nav.agent.is_empty() {
                if compact {
                    tr("全部")
                } else {
                    tr("全部 Agent")
                }
            } else {
                self.nav.agent.as_str()
            }
            .to_owned();
            let b = match self.nav.filter.as_str() {
                "有技能事件" if compact => tr("有技能"),
                "有失败回执" if compact => tr("有失败"),
                "补录预期" if compact => tr("已补录"),
                "" if compact => tr("全部"),
                "" => tr("全部会话"),
                "有技能事件" => tr("含技能事件"),
                "有失败回执" => tr("有失败信号"),
                x => tr(x),
            }
            .to_owned();
            bounded_combo(ui, "agents", &a, w, |ui| {
                ui.selectable_value(&mut self.nav.agent, String::new(), tr("全部 Agent"));
                let agents = ds
                    .sessions
                    .iter()
                    .map(|s| text(&s["agent"]))
                    .collect::<std::collections::BTreeSet<_>>();
                for a in agents {
                    ui.selectable_value(&mut self.nav.agent, a.to_owned(), a);
                }
            });
            bounded_combo(ui, "signals", &b, w, |ui| {
                for (v, t) in [
                    ("有技能事件", "含技能事件"),
                    ("有失败回执", "有失败信号"),
                    ("待核验", "待核验"),
                    ("补录预期", "补录预期"),
                    ("", "全部会话"),
                    ("主会话", "主会话"),
                    ("子线程", "子线程"),
                ] {
                    ui.selectable_value(&mut self.nav.filter, v.to_owned(), tr(t));
                }
            });
            if previous.0 != self.nav.agent || previous.1 != self.nav.filter {
                self.nav.session_scroll = None;
                self.reveal = true
            }
            if tool(
                ui,
                Glyph::Filter,
                "",
                25.,
                !self.nav.model.is_empty() || !self.nav.project.is_empty(),
                tr("更多筛选"),
            ) {
                self.open(Dialog::Filter)
            }
        });
        if (self.nav.mode == 1 || !self.nav.project.is_empty() || !self.nav.model.is_empty())
            && link(ui, tr("清除筛选"))
        {
            self.go(Page::Replay);
            return;
        }
        let mut rows = self.session_entries();
        let scheduled = self.lib.sessions.scheduled;
        if scheduled.total > 0 {
            let folded = self.nav.fold_scheduled;
            let summary = scheduled.summary();
            let (caption, tip) = if folded {
                (summary.as_str(), tr("展开巡检，优先定位失败"))
            } else {
                (tr("收起纯巡检"), summary.as_str())
            };
            let response = ui.add(
                Button::new(RichText::new(caption).size(12.5).color(pal().accent))
                    .min_size(vec2(ui.available_width(), 26.))
                    .wrap(),
            );
            if response
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text(tip)
                .clicked()
            {
                if folded {
                    self.expand_scheduled();
                } else {
                    self.nav.fold_scheduled = true;
                    self.nav.session_scroll = None;
                    self.reveal = true;
                }
                rows = self.session_entries();
                ui.ctx().request_repaint();
            }
        }
        let open = self.threads.get(&self.nav.open_thread);
        let had_titles = !self.names.titles.is_empty();
        let mut lines =
            self.lib
                .session_view
                .layout(&self.threads, &rows, self.nav.flat_threads, open);
        ui.horizontal_wrapped(|ui| {
            // Keep each control intact when the localized captions need a second row.
            ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
            ui.add_space(6.);
            let mut grouped = !self.nav.flat_threads;
            if ui
                .checkbox(&mut grouped, RichText::new(tr("按会话归组")).size(12.5))
                .on_hover_text(tr(
                    "同一主会话的子线程放在一起。点标题旁的箭头展开，取消后按时间逐条查看。",
                ))
                .changed()
            {
                self.nav.flat_threads = !grouped;
                self.nav.session_scroll = None;
                self.reveal = true;
            }
            if grouped && self.lib.session_view.groups < rows.len() {
                ui.label(
                    RichText::new(msg!("{} 组", self.lib.session_view.groups))
                        .size(12.)
                        .color(pal().muted),
                );
            }
            self.title_control(ui);
        });
        if had_titles && self.names.titles.is_empty() {
            // Do not render a result matched only by a title on the frame
            // that revokes access to those titles.
            self.nav.session_scroll = None;
            rows = self.session_entries();
            lines = self
                .lib
                .session_view
                .layout(&self.threads, &rows, self.nav.flat_threads, open);
        }
        ui.separator();
        if rows.is_empty() {
            self.no_match = true;
            return;
        }
        let current = self.threads.get(&self.nav.sid).filter(|i| rows.contains(i));
        let query = self.nav.query.trim().to_lowercase();
        let filters = (
            self.nav.sid.clone(),
            self.nav.filter.clone(),
            self.nav.model.clone(),
            query.clone(),
        );
        let changed = self
            .lib
            .session_view
            .filters
            .as_ref()
            .is_some_and(|old| old.0 == filters.0 && *old != filters);
        self.lib.session_view.filters = Some(filters);
        let selected = current.and_then(|i| {
            lines.iter().position(|l| l.index == i).or_else(|| {
                let root = self.threads.root(i);
                lines.iter().position(|l| l.root == root)
            })
        });
        let by = move_by(ui.ctx(), &resp, self);
        let i = (selected.unwrap_or(0) as i32 + by).clamp(0, lines.len() as i32 - 1) as usize;
        if by != 0 || selected.is_none() {
            self.nav.session_scroll = None;
            self.reveal = true;
            self.pick_sidebar(&ds.sessions[lines[i].index]);
        } else if changed && let Some(current) = current {
            self.pick_sidebar(&ds.sessions[current]);
        }
        let explain = !query.is_empty()
            || event_scoped(&self.nav)
            || !self.nav.agent.is_empty()
            || !self.nav.project.is_empty()
            || matches!(
                self.nav.filter.as_str(),
                "有失败回执" | "待核验" | "补录预期"
            );
        let extra = if explain { 20. } else { 0. };
        let h = if ui.ctx().screen_rect().height() < 720. {
            70.
        } else {
            77.
        } + extra;
        ui.spacing_mut().item_spacing.y = 2.;
        let mut scroll = ScrollArea::vertical()
            .id_salt("sessions")
            .auto_shrink([false; 2]);
        if self.reveal {
            let step = h + 2.;
            let preceding = (ui.available_height() * 0.35 / step).round() as usize;
            let offset = self
                .nav
                .session_scroll
                .as_ref()
                .filter(|(sid, _)| *sid == self.nav.sid)
                .map_or_else(|| i.saturating_sub(preceding) as f32 * step, |(_, y)| *y);
            scroll = scroll.vertical_scroll_offset(offset);
            self.reveal = false;
        }
        let viewport = scroll.show_rows(ui, h, lines.len(), |ui, range| {
            for idx in range {
                let line = lines[idx];
                let active = i == idx;
                let target = if active && by == 0 {
                    current.unwrap_or(line.index)
                } else {
                    line.index
                };
                let row = &ds.sessions[target];
                let root = &ds.sessions[line.root];
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width() - 2., h), Sense::click());
                let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                let c = r.left_center() - vec2(0., extra * 0.5);
                if active || resp.hovered() {
                    p.rect_filled(r, 9, if active { pal().tint } else { pal().soft });
                }
                let left = if line.nested {
                    let x = c.x + 19.;
                    p.line_segment(
                        [pos2(x, r.top()), pos2(x, c.y)],
                        Stroke::new(1_f32, pal().line),
                    );
                    p.line_segment(
                        [pos2(x, c.y), pos2(x + 9., c.y)],
                        Stroke::new(1_f32, pal().line),
                    );
                    c.x + 38.
                } else {
                    agent_badge(&p, c + vec2(21., -18.), text(&row["agent"]));
                    c.x + 40.
                };
                let right = r.right() - 9.;
                let mut title_right = right;
                let expand = line.more > 0;
                if expand {
                    let arrow = pos2(right - 6., c.y - 20.);
                    chev(&p, arrow, line.open);
                    let number = p.text(
                        arrow - vec2(11., 0.),
                        Align2::RIGHT_CENTER,
                        msg!("{} 条匹配", line.more + 1),
                        FontId::proportional(12.),
                        pal().accent,
                    );
                    title_right = number.left() - 6.;
                }
                let child = !text(&row["parent"]).is_empty();
                let hit = explain.then(|| self.session_hit(row, &query)).flatten();
                let event = hit.and_then(|h| h.event());
                let labels = SessionLabels {
                    titles: &self.names.titles,
                    widths: &self.threads.widths,
                    skill: event
                        .map(|j| text(&row["events"][j]["skill"]))
                        .or_else(|| matching_skill(row, &self.nav)),
                };
                let name = labels.with_skill(row, labels.skill);
                let root_name = labels.name(root);
                let grouped_child = child
                    && target != line.root
                    && !line.nested
                    && !self.nav.flat_threads
                    && self.names.titles.contains_key(text(&root["id"]));
                let main = if grouped_child { &root_name } else { &name };
                let date = history::timestamp(sidebar_time(row, &self.nav));
                let (count, failures) = sidebar_counts(row, &self.nav);
                let expected = manual(row).count();
                let skill = labels
                    .skill
                    .or_else(|| {
                        scoped_events(row, &self.nav)
                            .map(|(_, e)| text(&e["skill"]))
                            .find(|v| !v.is_empty())
                    })
                    .unwrap_or_default();
                let subtitle = if grouped_child {
                    msg!("子线程 · {name}", name)
                } else if child
                    && target != line.root
                    && self.nav.flat_threads
                    && self.names.titles.contains_key(text(&root["id"]))
                {
                    msg!("子线程 · {root_name}", root_name)
                } else if count > 0 && !main.contains(skill) {
                    if count > 1 && failures > 0 {
                        format!("{skill} +{}", count - 1)
                    } else if count > 1 {
                        msg!("{skill} 等 {count} 个技能", skill, count)
                    } else {
                        skill.to_owned()
                    }
                } else if count > 0 {
                    msg!(
                        "{} 轮 · {count} 个技能",
                        row["turns"].as_u64().unwrap_or(1),
                        count
                    )
                } else if expected > 0 {
                    msg!("仅补录 {expected} 项", expected)
                } else {
                    msg!("{} 轮 · 未见技能事件", row["turns"].as_u64().unwrap_or(1))
                };
                let title = if child && !grouped_child && !line.nested {
                    msg!("子线程 · {main}", main)
                } else {
                    main.to_owned()
                };
                draw_text(
                    &p,
                    pos2(left, c.y - 20.),
                    title_right - left,
                    &title,
                    FontId::new(14., medium()),
                    if active { pal().accent } else { pal().text },
                );
                let project = myskills::i18n::project(text(&row["project"]));
                let agent = text(&row["agent"]);
                let context = if project.is_empty() {
                    agent.to_owned()
                } else {
                    format!("{project} · {agent}")
                };
                let when = p.text(
                    pos2(right, c.y + 1.),
                    Align2::RIGHT_CENTER,
                    &date,
                    FontId::proportional(12.),
                    pal().muted,
                );
                draw_text(
                    &p,
                    pos2(left, c.y + 1.),
                    when.left() - left - 7.,
                    &context,
                    FontId::proportional(12.),
                    pal().muted,
                );
                let id = labels.reference(row);
                let reason = hit.map(|h| h.explanation(row, labels, &self.nav));
                if let Some(reason) = &reason {
                    draw_text(
                        &p,
                        pos2(left, c.y + 20.),
                        right - left,
                        reason,
                        FontId::proportional(12.),
                        pal().accent,
                    );
                }
                let code = p.text(
                    pos2(right, c.y + 20. + extra),
                    Align2::RIGHT_CENTER,
                    &id,
                    FontId::proportional(11.5),
                    pal().muted,
                );
                let (detail, tone) = if failures > 0 {
                    let (summary, tone) = FollowUps::new(row)
                        .scoped_status(scoped_events(row, &self.nav).map(|(i, _)| i));
                    (format!("{summary} · {subtitle}"), tone)
                } else {
                    (subtitle, pal().muted)
                };
                draw_text(
                    &p,
                    pos2(left, c.y + 20. + extra),
                    code.left() - left - 6.,
                    &detail,
                    FontId::proportional(12.),
                    tone,
                );
                let over_arrow = expand
                    && resp
                        .hover_pos()
                        .is_some_and(|v| v.x > title_right - 4. && v.y < c.y - 4.);
                let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                if resp.clicked() {
                    if over_arrow {
                        self.nav.open_thread = if line.open {
                            String::new()
                        } else {
                            text(&root["id"]).to_owned()
                        };
                    } else {
                        self.pick_sidebar(row);
                        self.replay.read_selected(text(&row["id"]));
                        if expand && !line.open {
                            self.nav.open_thread = text(&root["id"]).to_owned();
                        }
                    }
                }
                // When a tall tooltip is clamped to a short window, it can
                // cover the row while the first click is still being pressed.
                let hint = resp.with_new_rect(Rect::from_min_size(
                    r.right_top() + vec2(9., 0.),
                    Vec2::ZERO,
                ));
                if over_arrow {
                    hint.on_hover_text(if line.open {
                        tr("收起同组线程")
                    } else {
                        tr("展开同组线程")
                    });
                } else {
                    hint.on_hover_ui(|ui| {
                        ui.set_max_width(360.);
                        ui.strong(&name);
                        if let Some(reason) = &reason {
                            ui.colored_label(pal().accent, reason);
                        }
                        if let Some(j) = event {
                            let entry = &row["events"][j];
                            if entry["failed"] == true {
                                ui.colored_label(
                                    pal().bad,
                                    msg!("第 {} 轮请求失败", entry["turn"]),
                                );
                                for (_, caption) in FollowUps::new(row).links(j) {
                                    ui.label(caption);
                                }
                            } else {
                                ui.label(msg!("第 {} 轮", entry["turn"]));
                            }
                        }
                        if target != line.root {
                            ui.label(msg!("主会话 · {root_name}", root_name));
                        }
                        let models = scoped_events(row, &self.nav)
                            .map(|(_, e)| model(row, e))
                            .collect::<std::collections::BTreeSet<_>>()
                            .into_iter()
                            .collect::<Vec<_>>()
                            .join("、");
                        ui.label(msg!(
                            "{context} · {} · {date} · {} 轮",
                            context,
                            if event_scoped(&self.nav) {
                                tr("匹配事件")
                            } else {
                                tr("线程活动")
                            },
                            date,
                            row["turns"]
                        ));
                        if !models.is_empty() {
                            ui.label(msg!("事件模型 · {models}", models));
                        }
                        if failures > 0 {
                            ui.colored_label(tone, &detail);
                        }
                        ui.label(msg!(
                            "观测 {count} 个技能 · 另有 {expected} 项补录预期",
                            count,
                            expected
                        ));
                        ui.label(text(&row["id"]));
                        if expand {
                            ui.label(msg!(
                                "本组有 {} 条线程匹配，数字按单条线程统计。",
                                line.more + 1
                            ));
                        }
                        ui.label(tr("点击查看本线程。问答仅在本机读取，可随时隐藏。"));
                    });
                }
            }
        });
        self.nav.session_scroll = Some((self.nav.sid.clone(), viewport.state.offset.y));
    }
}
