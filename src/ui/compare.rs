//! One observation per session, independent of the number of matching events.
use super::*;
use crate::ui::library::history::{Counts, LABELS, Sample, UNKNOWN_TIME, timestamp};
use myskills::evidence::{Window, model};
use myskills::i18n::{msg, tr};
use std::collections::BTreeSet;
const FILTERS: [(usize, &str); 10] = [
    (0, "全部记录"),
    (8, "待核验"),
    (6, "通过"),
    (7, "未通过"),
    (4, "有失败信号"),
    (5, "随后恢复"),
    (1, "明确加载"),
    (2, "读取入口"),
    (3, "推断读取"),
    (9, "仅有请求"),
];

fn table(ui: &mut Ui, groups: &BTreeMap<String, Counts>, active: &mut String) {
    let mut rows = groups.iter().collect::<Vec<_>>();
    rows.sort_by_key(|(_, group)| std::cmp::Reverse(group.total()));
    let max = rows.first().map_or(1, |(_, g)| g.total().max(1)) as f32;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        let w = ui.available_width();
        let left = (w * 0.195).clamp(168., 230.);
        let bar = (w - left) * 0.35;
        let step = (w - left - bar - 4.) * 0.25;
        let mut header_height = 40_f32;
        let headers = ["Agent", tr("会话分布"), tr("会话"), tr("有失败信号"), tr("已复核"), tr("交付通过率")]
            .into_iter()
            .enumerate()
            .map(|(i, label)| {
                let span = match i {
                    0 => left - 20.,
                    1 => bar - 8.,
                    _ => step - 8.,
                };
                let galley = ui.painter().layout(
                    label.to_owned(), FontId::proportional(12.), pal().muted, span.max(1.),
                );
                header_height = header_height.max(galley.size().y + 12.);
                galley
            })
            .collect::<Vec<_>>();
        let (rect, _) = ui.allocate_exact_size(vec2(w, header_height), Sense::hover());
        let p = ui.painter();
        p.rect_filled(rect, 8, pal().soft);
        let x = rect.left();
        for (i, header) in headers.into_iter().enumerate() {
            let offset = match i {
                0 => 12.,
                1 => left,
                _ => left + bar + (i - 1) as f32 * step - 9. - header.size().x,
            };
            p.galley(
                pos2(x + offset, rect.center().y - header.size().y / 2.),
                header,
                pal().muted,
            );
        }
        for (name, g) in rows {
            let name = name.as_str();
            let n = g.total();
            let (r, response) = ui.allocate_exact_size(vec2(w, 51.), if n > 0 { Sense::click() } else { Sense::hover() });
            let p = ui.painter();
            if active == name || response.hovered() && n > 0 {
                p.rect_filled(r, 6, if active == name { pal().tint } else { pal().soft });
            }
            let y = r.center().y;
            agent_badge(p, pos2(x + 24., y), name);
            let tone = if n > 0 { pal().text } else { pal().muted };
            let label = clipped(p, name, FontId::new(13., medium()), tone, left - 48.);
            p.galley(pos2(x + 45., y - label.size().y / 2.), label, tone);
            let base = x + left;
            let span = bar - 8.;
            let track = Rect::from_min_size(pos2(base, y - 4.5), vec2(span, 9.));
            p.rect_filled(track, 4, pal().soft);
            let mut at = base;
            for (&count, color) in g.evidence.iter().zip([pal().accent, pal().blue, pal().blend(pal().muted, 0.65), pal().blend(pal().warn, 0.6)]) {
                if count == 0 {
                    continue;
                }
                let width = span * count as f32 / max;
                p.rect_filled(Rect::from_min_size(pos2(at, y - 4.5), vec2(width, 9.)), 2, color);
                at += width;
            }
            for (i, v) in [n.to_string(), g.fail.to_string(), format!("{} / {n}", g.reviewed), g.rate()]
                .iter()
                .enumerate()
            {
                p.text(
                    pos2(base + bar + (i + 1) as f32 * step - 9., y),
                    Align2::RIGHT_CENTER,
                    if n == 0 && i != 0 { "—" } else { v },
                    FontId::proportional(14.),
                    if i == 1 && g.fail > 0 { pal().bad } else { tone },
                );
            }
            p.hline(r.x_range(), r.bottom(), Stroke::new(1_f32, pal().line));
            if n > 0
                && response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(msg!("{name} · 明确加载 {} 场，读取入口 {} 场，推断 {} 场，仅请求 {} 场\n复核通过 {} / {} 场，点击筛选明细", name, g.evidence[0], g.evidence[1], g.evidence[2], g.evidence[3], g.passed, g.reviewed))
                    .clicked()
            {
                if active == name { active.clear() } else { *active = name.into() }
            }
        }
    });
    ui.add_space(5.);
    ui.horizontal_wrapped(|ui| {
        for (c, t) in [
            (pal().accent, tr("明确加载")),
            (pal().blue, tr("读取入口")),
            (pal().blend(pal().muted, 0.65), tr("推断读取")),
            (pal().blend(pal().warn, 0.6), tr("仅有请求")),
        ] {
            let (r, _) = ui.allocate_exact_size(vec2(9., 9.), Sense::hover());
            ui.painter().rect_filled(r, 2, c);
            ui.label(RichText::new(t).size(12.).color(pal().muted));
        }
        ui.label(
            RichText::new(tr("每场会话仅计最高等级证据"))
                .size(12.)
                .color(pal().muted),
        );
    });
}
fn list_filter(
    ui: &mut Ui,
    id: &str,
    prompt: &str,
    value: &mut String,
    options: &BTreeSet<String>,
    w: f32,
) {
    let current = if value.is_empty() {
        prompt
    } else {
        value.as_str()
    }
    .to_owned();
    bounded_combo(ui, id, &current, w, |ui| {
        ui.selectable_value(value, String::new(), prompt);
        for v in options {
            ui.selectable_value(value, v.to_string(), v.as_str());
        }
    });
}
impl App {
    pub(in crate::ui) fn records(&mut self, ui: &mut Ui, slug: &str, ids: &[usize]) {
        let window = Window::new(&self.data, 0);
        let rows = ids
            .iter()
            .filter_map(|&i| Sample::collect(&self.data.sessions[i], i, slug, window, false, ""))
            .collect::<Vec<_>>();
        self.record_rows(ui, slug, &rows, 0, false)
    }

    fn record_rows(
        &mut self,
        ui: &mut Ui,
        slug: &str,
        rows: &[Sample],
        mode: usize,
        level_filter: bool,
    ) {
        if rows.is_empty() {
            muted(ui, tr("暂无符合筛选条件的会话"));
            return;
        }
        let data = self.data.clone();
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            for sample in rows {
                let row = &data.sessions[sample.index];
                let event_index = sample.focus(mode, level_filter);
                let event = &row["events"][event_index];
                let rating = grade(row, slug);
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 69.), Sense::click());
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let p = ui.painter();
                let y = r.center().y;
                if response.hovered() {
                    p.rect_filled(r, 7, pal().soft);
                }
                let agent = text(&row["agent"]);
                agent_badge(p, r.left_center() + vec2(20., 0.), agent);
                let project = myskills::i18n::project(text(&row["project"]));
                let meta = format!(
                    "{agent}  ·  {}  ·  {}",
                    model(row, event),
                    timestamp(&event["time"])
                );
                let mut end = r.right() - 28.;
                p.text(
                    pos2(end + 15., y),
                    Align2::CENTER_CENTER,
                    "›",
                    FontId::proportional(19.),
                    pal().muted,
                );
                let color = [pal().muted, pal().accent, pal().bad][rating];
                let label = [tr("待核验"), tr("通过"), tr("未通过")][rating];
                let verdict = p.layout_no_wrap(label.into(), FontId::proportional(12.), color);
                let width = (verdict.size().x + 16.).max(58.);
                let badge = Rect::from_center_size(pos2(end - width * 0.5, y), vec2(width, 24.));
                p.rect_filled(
                    badge,
                    6,
                    if rating == 0 {
                        pal().soft
                    } else {
                        color.gamma_multiply(0.11)
                    },
                );
                p.galley(badge.center() - verdict.size() * 0.5, verdict, color);
                let signal = msg!("{} 条事件", sample.count);
                let count = p.text(
                    pos2(badge.left() - 16., y),
                    Align2::RIGHT_CENTER,
                    signal,
                    FontId::proportional(12.),
                    pal().muted,
                );
                end = count.left() - 16.;
                let failed = sample.failure.is_some();
                if r.width() > 480. {
                    let signal = p.text(
                        pos2(end, y),
                        Align2::RIGHT_CENTER,
                        if sample.recovered.is_some() {
                            tr("失败后恢复")
                        } else if failed {
                            tr("有失败信号")
                        } else {
                            tr(LABELS[sample.level])
                        },
                        FontId::proportional(12.),
                        if sample.recovered.is_some() {
                            pal().warn
                        } else if failed {
                            pal().bad
                        } else {
                            pal().muted
                        },
                    );
                    end = signal.left() - 16.;
                }
                let a = r.left() + 47.;
                for (title, face, c, dy) in [
                    (
                        if project.is_empty() { agent } else { project },
                        FontId::new(14., medium()),
                        pal().text,
                        -11.,
                    ),
                    (meta.as_str(), FontId::proportional(12.), pal().muted, 11.),
                ] {
                    let g = clipped(p, title, face, c, (end - a).max(10.));
                    p.galley(pos2(a, y + dy - g.size().y / 2.), g, c);
                }
                p.hline(r.x_range(), r.bottom(), Stroke::new(1_f32, pal().line));
                if response
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(msg!(
                        "{project}\n{meta}\n最高证据 · {} · 点击查看第 {} 条事件",
                        project,
                        meta,
                        tr(LABELS[sample.level]),
                        event_index + 1
                    ))
                    .clicked()
                {
                    let target = text(&row["id"]);
                    self.session(target, slug);
                    self.replay.focus_index(target, event_index);
                }
            }
        });
    }

    pub(in crate::ui) fn compare(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let Some(selected) = ds.skills.iter().find(|s| s["id"] == self.nav.id) else {
            heading(ui, tr("跨端对比"), 26.);
            muted(
                ui,
                tr("在技能库选择一个技能后查看不同 Agent 的使用和交付情况。"),
            );
            return;
        };
        let slug = text(&selected["slug"]);
        if self.comparison.slug != slug {
            self.comparison.slug = slug.to_string();
            self.comparison.limit = 15;
            self.comparison.days = 0;
        }
        let ids = self.lookup.get(slug).map(Vec::as_slice).unwrap_or_default();
        let choices = self.lib.history.choices(&ds, ids, slug);
        let mut lab = false;
        page_header(ui, |ui| {
            heading(ui, tr("跨端对比"), 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                lab = outline(ui, tr("对照实验"));
                if outline(ui, tr("各端能力")) {
                    self.open_capabilities();
                }
            });
        });
        if lab {
            self.go(Page::Labs);
            return;
        }
        ui.label(
            RichText::new(tr(
                "按事件发生日和当时模型筛选，同名技能在每场会话只计一次。",
            ))
            .size(14.)
            .color(pal().muted),
        );
        ui.add_space(10.);
        let prior = (
            self.comparison.days,
            self.nav.project.clone(),
            self.nav.model.clone(),
            self.nav.filter.clone(),
        );
        let w = ui.available_width();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 10.;
            ui.spacing_mut().interact_size.y = 35.;
            ui.visuals_mut().widgets.inactive.weak_bg_fill = pal().panel;
            let (r, _) = ui.allocate_exact_size(vec2(32., 32.), Sense::hover());
            tile(ui.painter(), r, slug);
            let fixed = (w * 0.245).clamp(166., 260.);
            if myskills::lab_ui::skill_picker(ui, slug, fixed) {
                self.open(Dialog::Choose)
            }
            let days = self.comparison.days;
            let period = if days == 0 {
                tr("全部时间").into()
            } else if days == UNKNOWN_TIME {
                tr("时间未知").into()
            } else {
                msg!("近 {days} 天", days)
            };
            bounded_combo(ui, "cmp_days", &period, 104., |ui| {
                for (n, t) in [
                    (0, tr("全部时间")),
                    (7, tr("近 7 天")),
                    (30, tr("近 30 天")),
                    (90, tr("近 90 天")),
                    (UNKNOWN_TIME, tr("时间未知")),
                ] {
                    ui.selectable_value(&mut self.comparison.days, n, t);
                }
            });
            let edge = ((w - fixed - 322.) / 2.).clamp(104., 164.);
            list_filter(
                ui,
                "cmp_project",
                tr("全部项目"),
                &mut self.nav.project,
                &choices.projects,
                edge,
            );
            list_filter(
                ui,
                "cmp_model",
                tr("全部模型"),
                &mut self.nav.model,
                &choices.models,
                edge,
            );
            let item = if self.nav.filter.is_empty() {
                tr("全部事件").into()
            } else {
                tr(&self.nav.filter).to_owned()
            };
            bounded_combo(ui, "cmp_level", &item, 142., |ui| {
                for (v, t) in [
                    ("", "全部事件"),
                    ("读取或加载", "明确读取或加载"),
                    ("明确加载", "只看明确加载"),
                ] {
                    ui.selectable_value(&mut self.nav.filter, v.to_string(), tr(t));
                }
            });
            if (days > 0
                || !self.nav.filter.is_empty()
                || !self.nav.model.is_empty()
                || !self.nav.project.is_empty()
                || !self.nav.agent.is_empty()
                || self.nav.mode != 0)
                && link(ui, tr("重置筛选"))
            {
                self.comparison.days = 0;
                self.nav.model.clear();
                self.nav.project.clear();
                self.nav.filter.clear();
                self.nav.agent.clear();
                self.nav.mode = 0;
            }
        });
        if prior
            != (
                self.comparison.days,
                self.nav.project.clone(),
                self.nav.model.clone(),
                self.nav.filter.clone(),
            )
        {
            self.nav.agent.clear();
            self.nav.mode = 0;
            self.comparison.limit = 15;
        }
        let ids = self.lookup.get(slug).map(Vec::as_slice).unwrap_or_default();
        let days = self.comparison.days;
        let report = self
            .lib
            .history
            .report(&ds, ids, slug, &self.nav, days, &self.agents);
        let range = match days {
            UNKNOWN_TIME => tr("仅时间未知").to_owned(),
            0 => tr("全部已索引事件").to_owned(),
            n => {
                let window = Window::new(&ds, i64::from(n));
                msg!(
                    "{} 至 {} · 本地日期",
                    window.start.unwrap_or(window.end),
                    window.end
                )
            }
        };
        ui.add_space(6.);
        muted(
            ui,
            msg!(
                "{range}　·　{} 场会话　·　{} 条事件　·　{}",
                range,
                report.threads,
                report.events,
                if days == 0 || days == UNKNOWN_TIME {
                    msg!("其中时间未知 {} 条", report.unknown)
                } else {
                    tr("不含时间未知事件").into()
                }
            ),
        );
        ui.add_space(7.);
        ScrollArea::vertical().id_salt(("compare", slug)).show(ui, |ui| {
            let agent = self.nav.agent.clone();
            let mode = self.nav.mode;
            ui.horizontal_wrapped(|ui|{
                // Move a whole sentence to the next line when it cannot fit beside the warning.
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                let observed=report.counts.values().filter(|c|c.total()>0).count();
                let warning=if observed<2 {tr("可核对的端不足两个。")} else {tr("各端历史任务条件不同。")};
                ui.colored_label(pal().warn,warning);
                muted(ui,tr("评测差异需运行相同的冻结任务。"));
                if link(ui,tr("创建相同用例  →")){
                    let id=self.nav.id.clone();
                    self.lab.new_rule(&id);
                    self.go(Page::Labs);
                }
            });
            table(ui, &report.counts, &mut self.nav.agent);
            ui.add_space(7.);
            Frame::new().fill(pal().soft).corner_radius(9).inner_margin(13).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(
                    RichText::new(tr("交付通过率只计已复核会话。请求失败信号与交付结果分开统计，同名技能可能有多个版本。"))
                        .color(pal().muted)
                        .size(14.),
                );
            });
            ui.add_space(10.);
            ui.horizontal(|ui| {
                let heading = if self.nav.agent.is_empty() {
                    tr("会话明细").into()
                } else {
                    msg!("{} · 会话明细", self.nav.agent)
                };
                sub(ui, &heading);
                muted(ui, report.rows.len().to_string());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let label = FILTERS.iter().find(|(k, _)| *k == self.nav.mode).map_or(tr("全部记录"), |v| tr(v.1));
                    bounded_combo(ui, "cmp_status", label, 134., |ui| {
                        for (i, label) in FILTERS { let label = tr(label);
                            ui.selectable_value(&mut self.nav.mode, i, label);
                        }
                    });
                    if !self.nav.agent.is_empty() && link(ui, tr("显示全部 Agent")) {
                        self.nav.agent.clear();
                    }
                });
            });
            if let Some(row) = report.counts.get(self.nav.agent.as_str()) {
                muted(
                    ui,
                    msg!("明确加载 {} 场　读取入口 {} 场　推断 {} 场　仅请求 {} 场　复核通过 {} 场", row.evidence[0], row.evidence[1], row.evidence[2], row.evidence[3], row.passed),
                );
            }
            if agent != self.nav.agent || mode != self.nav.mode {
                self.comparison.limit = 15;
            }
            let cap = self.comparison.limit.min(report.rows.len());
            self.record_rows(ui, slug, &report.rows[..cap], mode, !self.nav.filter.is_empty());
            if cap < report.rows.len() && link(ui, tr("显示更多")) {
                self.comparison.limit += 20;
            }
        });
    }
}

impl App {
    pub(crate) fn open_capabilities(&mut self) {
        let agents = self
            .advice
            .lab_agents(&self.db)
            .iter()
            .map(|a| a.kind.name())
            .collect::<Vec<_>>();
        let name = self.skill().map(|s| text(&s["slug"])).unwrap_or_default();
        self.open(Dialog::Capabilities(myskills::capabilities::snapshot(
            &self.data, name, &agents,
        )));
    }
    pub(crate) fn agent_capabilities(&mut self, ui: &mut Ui, report: &V) {
        heading(ui, tr("各端能力"), 21.);
        ui.horizontal_wrapped(|ui| {
            muted(
                ui,
                msg!(
                    "{}  ·  {}   ·   当前目录与历史加载分别核对",
                    truncate(text(&report["skill"]), 28),
                    shown(&report["scanned"])
                ),
            );
            if link(ui, tr("检查连接")) {
                self.go(Page::Settings);
                self.nav.tab = 4;
            }
        });
        muted(
            ui,
            tr("“曾加载”只代表选中技能有明确的历史加载记录。已安装命令行不代表模型服务可用。"),
        );
        ui.add_space(6.);
        // Measure the viewport before the scroll area offers unlimited width.
        let gap = 10.;
        let column = ((ui.available_width() - 6. * gap - 18.) / 7.).max(80.);
        ScrollArea::both()
            .id_salt("capability-grid")
            .max_height((ui.ctx().screen_rect().height() * 0.42).min(374.))
            .show(ui, |ui| {
                Grid::new("capability-rows")
                    .striped(true)
                    .min_col_width(72.)
                    .max_col_width(column)
                    .spacing(vec2(gap, 12.))
                    .show(ui, |ui| {
                        for label in [
                            "Agent",
                            tr("技能目录"),
                            tr("运行时可见"),
                            tr("日志"),
                            tr("分析连接"),
                            tr("隔离文本"),
                            tr("完整包"),
                        ] {
                            ui.add(Label::new(em(label, 14.)).wrap());
                        }
                        ui.end_row();
                        for r in list(&report["agents"]) {
                            let name = text(&r["agent"]);
                            ui.add(Label::new(name).truncate()).on_hover_text(name);
                            let state = self.advice.execution_state(name);
                            let isolation = myskills::capabilities::isolation(
                                name,
                                self.advice.has_client(name),
                            );
                            let dir = if r["directory"] == "已发现" {
                                msg!("{} 处", r["locations"])
                            } else {
                                text(&r["directory"]).into()
                            };
                            for (key, value) in [
                                ("directory", dir.as_str()),
                                ("runtime", text(&r["runtime"])),
                                ("logs", text(&r["logs"])),
                                ("analysis", state.unwrap_or(text(&r["analysis"]))),
                                ("isolation", isolation),
                                ("package", text(&r["package"])),
                            ] {
                                let color = if ["可用", "曾加载", "可隔离", "可读取"]
                                    .iter()
                                    .any(|s| tr(value) == tr(s))
                                {
                                    pal().accent
                                } else if ["登录失效", "受限", "有异常", "连接失败", "普通模式"]
                                    .iter()
                                    .any(|s| tr(value) == tr(s))
                                {
                                    pal().warn
                                } else if key == "directory"
                                    && r["locations"].as_u64().unwrap_or(0) > 0
                                {
                                    pal().text
                                } else {
                                    pal().muted
                                };
                                let rsp = ui
                                    .add(Label::new(RichText::new(tr(value)).color(color)).wrap());
                                if key == "runtime" && r["loadEvents"] != 0 {
                                    rsp.on_hover_text(msg!(
                                        "{} 条加载证据 · 最近 {}",
                                        r["loadEvents"],
                                        shown(&r["lastLoad"])
                                    ));
                                }
                            }
                            ui.end_row();
                        }
                    });
            });
        ui.add_space(7.);
        muted(
            ui,
            tr(
                "FreeHand 保留工具与全局指令，单列普通工作流。检查完整包时先导出任务，在独立环境运行后再导入。",
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::library::history::Index;
    use chrono::TimeZone;

    #[test]
    fn compare_only_counts_each_thread_once_at_highest_valid_level() {
        let ds = Arc::new(Dataset {
            sessions: vec![
                json!({"agent":"a", "events":[{"skill":"s","kind":"loaded","failed":true},{"skill":"s","kind":"read"},{"skill":"a","kind":"loaded"}]}),
                json!({"agent":"a", "events":[{"skill":"s","kind":"loaded"}], "reviews":{"s":{"result":"pass"}}}),
                json!({"agent":"a", "events":[{"skill":"s","kind":"inferred"}], "reviews":{"s":{"result":"fail"}}}),
                json!({"agent":"a", "events":[{"skill":"s","kind":"requested"}]}),
                json!({"agent":"a", "events":[], "stats":{"s":{"manual":true,"count":0}}, "reviews":{"s":{"result":"pass"}}}),
            ],
            ..Default::default()
        });
        let mut index = Index::default();
        let ids = &[0, 1, 2, 3, 4];
        let mut nav = Nav::default();
        let report = index.report(&ds, ids, "s", &nav, 0, &[]);
        let c = &report.counts["a"];
        assert_eq!(c.rate(), "50%");
        assert_eq!(c.total(), 4);
        assert_eq!(c.evidence, [1, 1, 1, 1]);
        assert_eq!((report.threads, report.events, report.unknown), (4, 5, 5));
        assert_eq!(report.rows[0].focus(4, false), 0);
        assert_eq!(report.rows[0].focus(5, false), 1);
        for (mode, i) in [(1, 1), (2, 0), (3, 2), (4, 0), (5, 0), (9, 3)] {
            nav.mode = mode;
            let r = index.report(&ds, ids, "s", &nav, 0, &[]);
            assert_eq!(r.rows.len(), 1);
            assert_eq!(r.rows[0].index, i);
        }
        assert_eq!(Counts::default().rate(), "—");
    }

    #[test]
    fn window_model_and_recovery_do_not_leak_between_turns_or_skills() {
        let stamp = |d| {
            chrono::Local
                .with_ymd_and_hms(2026, 5, d, 0, 0, 0)
                .earliest()
                .unwrap()
                .timestamp()
        };
        let ds = Arc::new(Dataset {
            status: json!({"finished":stamp(8)}),
            sessions: vec![
                json!({"agent":"a","model":"thread-model","time":stamp(8),"events":[
                    {"skill":"s","kind":"loaded","time":stamp(2)-1,"model":"old","turn":1},
                    {"skill":"s","kind":"requested","failed":true,"time":stamp(2),"model":"current","turn":2},
                    {"skill":"s","kind":"read","time":stamp(2),"model":"other","turn":2},
                    {"skill":"s","kind":"inferred","time":stamp(3),"model":"current","turn":2},
                    {"skill":"z","kind":"loaded","time":stamp(4),"model":"unrelated","turn":2},
                    {"skill":"s","kind":"loaded","time":null},
                    {"skill":"s","kind":"loaded","time":stamp(9),"model":"current"}]}),
                json!({"agent":"a","time":stamp(8),"events":[{"skill":"s","kind":"read","time":stamp(1)}]}),
            ],
            ..Default::default()
        });
        let ids = &[0, 1];
        let mut index = Index::default();
        let choices = index.choices(&ds, ids, "s");
        assert_eq!(choices.models.len(), 4);
        assert!(choices.models.contains("未知模型"));
        assert!(!choices.models.contains("thread-model"));
        assert!(!choices.models.contains("unrelated"));
        let mut nav = Nav::default();
        let all = index.report(&ds, ids, "s", &nav, 7, &[]);
        assert_eq!((all.threads, all.events), (1, 3));
        assert_eq!((all.rows[0].level, all.rows[0].recovered), (1, Some(2)));
        assert_eq!(all.rows[0].focus(2, false), 2);
        assert_eq!(all.rows[0].focus(0, false), 3);
        assert!(Arc::ptr_eq(
            &all,
            &index.report(&ds, ids, "s", &nav, 7, &[])
        ));
        nav.model = "current".into();
        let filtered = index.report(&ds, ids, "s", &nav, 7, &[]);
        assert_eq!((filtered.rows[0].level, filtered.rows[0].count), (2, 2));
        assert_eq!(filtered.rows[0].recovered, None);
        nav.filter = "读取或加载".into();
        assert_eq!(index.report(&ds, ids, "s", &nav, 7, &[]).threads, 0);
        nav = Nav::default();
        let unknown = index.report(&ds, ids, "s", &nav, UNKNOWN_TIME, &[]);
        assert_eq!(
            (unknown.events, unknown.unknown, unknown.rows[0].latest),
            (1, 1, 5)
        );
    }
}
