//! Native session replay. The graph shows recorded events; only explicit human
//! reviews contribute to the first and final acceptance fractions.
use crate::i18n::{msg, tr};
use crate::{
    palette::pal,
    store::{Dataset, Store},
};
use std::sync::Arc;
mod answers;
mod dialogue;
mod exchange;
mod follow_up;
mod navigation;
mod overview;
mod triage;
use answers::Answers;
pub use follow_up::FollowUps;
use follow_up::{FailureSummary, FollowUp};
pub use navigation::ReplayBookmark;
use navigation::{Browse, Range, TurnMap, View};

use chrono::{DateTime, Local};
use eframe::egui::{
    self, Align, Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2,
};
use serde_json::Value;
use std::{collections::HashMap, time::Duration};

type Workspace<'a> = (&'a Store, &'a Arc<Dataset>);

pub struct ReplayContext<'a> {
    pub labels: SessionLabels<'a>,
    pub root: Option<&'a Value>,
    pub source: Option<Workspace<'a>>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    Improve(String, i64, Option<usize>),
    InspectInstall(String, usize),
    Task(i64),
    Analyze,
    Reread,
    Pick(String),
    Review(String),
    Undo(String),
    Compare(String),
    Case(String, i64),
    Skill(String),
    Add,
}

enum Focus {
    Resume(String, usize),
    Turn(String, String, i64),
    Event(String, usize),
    Linked(String, usize, crate::logreaders::dialog::Exchange),
}

#[derive(Default)]
pub struct ReplayUi {
    read_only: bool,
    sid: String,
    focus: String,
    cursor: usize,
    manual: String,
    lane: String,
    next_at: Option<f64>,
    evidence: bool,
    triage: triage::Advice,
    scroll_up: bool,
    pending: Option<Focus>,
    answers: Answers,
    browse: Browse,
    read_request: Option<String>,
    concealed: bool,
    last_turn: HashMap<String, usize>,
}

#[derive(Default)]
pub struct ComparisonUi {
    pub days: u16,
    pub limit: usize,
    pub slug: String,
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}
#[derive(Clone, Copy)]
pub struct SessionLabels<'a> {
    pub titles: &'a HashMap<String, String>,
    pub widths: &'a HashMap<String, usize>,
    pub skill: Option<&'a str>,
}

impl SessionLabels<'_> {
    pub fn reference(&self, row: &Value) -> String {
        let id = s(&row["id"]);
        let width = self.widths.get(id).copied().unwrap_or(6);
        format!("#{}", id.chars().take(width).collect::<String>())
    }

    pub fn name(&self, row: &Value) -> String {
        self.with_skill(row, None)
    }
    pub fn with_skill(&self, row: &Value, skill: Option<&str>) -> String {
        if let Some(name) = self.titles.get(s(&row["id"])).filter(|v| !v.is_empty()) {
            return name.clone();
        }
        let project = s(&row["project"]);
        let skill = skill
            .or_else(|| {
                entries(row)
                    .iter()
                    .map(|e| s(&e["skill"]))
                    .find(|v| !v.is_empty())
            })
            .unwrap_or_default();
        let generic = matches!(project, "" | "new-chat" | "本地" | "本机会话");
        match (generic, skill.is_empty()) {
            (false, false) => format!("{project} · {skill}"),
            (false, true) => project.to_owned(),
            (true, false) => skill.to_owned(),
            (true, true) => format!(
                "{} · {}",
                if s(&row["parent"]).is_empty() {
                    tr("本机会话")
                } else {
                    tr("子线程")
                },
                date(if row["created"].is_number() {
                    &row["created"]
                } else {
                    &row["time"]
                })
            ),
        }
    }
}
fn entries(row: &Value) -> &[Value] {
    row["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}
fn short(v: &str, n: usize) -> String {
    if v.chars().count() <= n {
        v.into()
    } else {
        v.chars().take(n.saturating_sub(1)).chain(['…']).collect()
    }
}
fn date(v: &Value) -> String {
    v.as_f64()
        .and_then(|t| DateTime::from_timestamp(t as i64, 0))
        .map(|d| d.with_timezone(&Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| tr("时间未知").into())
}
fn rt(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).size(size).color(color)
}

fn medium(ui: &Ui, size: f32) -> FontId {
    // The app registers its medium family as Heading. Tests and embedded users
    // may use the stock egui style, where Heading resolves to Proportional.
    FontId::new(size, egui::TextStyle::Heading.resolve(ui.style()).family)
}
fn em(ui: &Ui, label: impl Into<String>, size: f32, color: Color32) -> RichText {
    rt(label, size, color).font(medium(ui, size))
}
fn number(n: u64) -> String {
    let digits = n.to_string();
    let mut output = String::new();
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (digits.len() - idx).is_multiple_of(3) {
            output.push(',');
        }
        output.push(ch);
    }
    output
}
fn link(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        egui::Button::new(em(ui, label, 14., pal().accent))
            .frame(false)
            .min_size(vec2(0., 28.)),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}
fn badge(ui: &mut Ui, label: &str, color: Color32) {
    let fill = if color == pal().warn {
        pal().blend(pal().warn, 0.13)
    } else if color == pal().bad {
        pal().blend(pal().bad, 0.12)
    } else {
        pal().tint
    };
    egui::Frame::new()
        .fill(fill)
        .corner_radius(6)
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(em(ui, label, 12., color));
        });
}
fn doc(p: &egui::Painter, at: egui::Pos2, color: Color32) {
    let pt = |x, y| at + vec2(x, y);
    let pen = Stroke::new(1.25_f32, color);
    p.add(egui::Shape::line(
        vec![
            pt(-5., -6.),
            pt(1., -6.),
            pt(5., -2.),
            pt(5., 6.),
            pt(-5., 6.),
            pt(-5., -6.),
        ],
        pen,
    ));
    p.add(egui::Shape::line(
        vec![pt(1., -6.), pt(1., -2.), pt(5., -2.)],
        pen,
    ));
    for y in [0.5, 3.] {
        p.line_segment([pt(-2., y), pt(2., y)], pen);
    }
}
fn controls(ui: &mut Ui, label: &str, icon: &str, primary: bool) -> bool {
    let color = if primary {
        pal().on
    } else if icon == "compare" {
        pal().muted
    } else {
        pal().text
    };
    let font = medium(ui, 13.);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, color);
    let (r, resp) = ui.allocate_exact_size(vec2(galley.size().x + 47., 35.), Sense::click());
    let p = ui.painter();
    let ghost = icon == "compare";
    let fill = if primary {
        pal().accent
    } else if resp.hovered() {
        pal().soft
    } else if ghost {
        Color32::TRANSPARENT
    } else {
        pal().panel
    };
    p.rect_filled(r, 8, fill);
    if primary && resp.hovered() {
        p.rect_filled(r, 8, Color32::from_black_alpha(20));
    }
    if !ghost && !primary {
        p.rect_stroke(
            r,
            8,
            Stroke::new(1_f32, pal().line),
            egui::StrokeKind::Inside,
        );
    }
    let at = r.left_center() + vec2(18., 0.);
    let pt = |x, y| at + vec2(x, y);
    let pen = Stroke::new(1.45_f32, color);
    match icon {
        "review" => {
            p.circle_stroke(at, 6., pen);
            p.add(egui::Shape::line(
                vec![pt(-3., 0.), pt(-1., 2.), pt(3., -2.)],
                pen,
            ));
        }
        "add" => {
            p.line_segment([pt(-5., 0.), pt(5., 0.)], pen);
            p.line_segment([pt(0., -5.), pt(0., 5.)], pen);
        }
        "compare" => {
            for (x, h) in [(-5., 4.), (-1., 9.), (3., 12.), (7., 7.)] {
                p.line_segment([pt(x, 6.), pt(x, 6. - h)], pen);
            }
        }
        "analyze" => {
            p.add(egui::Shape::closed_line(
                vec![
                    pt(-1., -6.),
                    pt(1., -1.),
                    pt(5., 0.),
                    pt(1., 2.),
                    pt(-1., 7.),
                    pt(-3., 2.),
                    pt(-7., 0.),
                    pt(-3., -1.),
                ],
                pen,
            ));
            p.line_segment([pt(4., -5.), pt(8., -5.)], pen);
            p.line_segment([pt(6., -7.), pt(6., -3.)], pen);
        }
        _ => doc(p, at, color),
    }
    p.galley(
        r.left_center() + vec2(34., -galley.size().y / 2.),
        galley,
        color,
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}

fn event_mark(
    p: &egui::Painter,
    at: egui::Pos2,
    e: &Value,
    active: bool,
    hovered: bool,
    count: usize,
) {
    let (title, color) = evidence_label(e);
    let c = if active || hovered { pal().on } else { color };
    let pen = Stroke::new(1.4_f32, c);
    let a = |x, y| at + vec2(x, y);
    p.circle_filled(
        at,
        12.,
        if active || hovered {
            color
        } else {
            pal().panel
        },
    );
    p.circle_stroke(at, 12., Stroke::new(1_f32, color.gamma_multiply(0.55)));
    if active {
        p.circle_stroke(at, 15., Stroke::new(1.4_f32, color));
    }
    match title {
        value if value == tr("请求失败") => {
            p.add(egui::Shape::closed_line(
                vec![a(0., -6.), a(-6., 5.), a(6., 5.)],
                pen,
            ));
            p.line_segment([a(0., -2.), a(0., 1.)], pen);
            p.circle_filled(a(0., 3.), 0.8, c);
        }
        value if value == tr("明确加载") => {
            p.add(egui::Shape::closed_line(
                vec![
                    a(1., -6.),
                    a(-5., 1.),
                    a(0., 1.),
                    a(-1., 6.),
                    a(5., -1.),
                    a(1., -1.),
                ],
                pen,
            ));
        }
        value if value == tr("仅有请求") => {
            p.circle_stroke(at, 6., pen);
            p.add(egui::Shape::line(vec![a(0., -3.), at, a(3., 1.)], pen));
        }
        _ => {
            p.add(egui::Shape::closed_line(
                vec![
                    a(-6., 0.),
                    a(-3., -3.),
                    a(0., -4.),
                    a(3., -3.),
                    a(6., 0.),
                    a(3., 3.),
                    a(0., 4.),
                    a(-3., 3.),
                ],
                pen,
            ));
            p.circle_stroke(at, 1.6, pen);
        }
    }
    if count > 1 {
        let n = at + vec2(10., -10.);
        p.circle_filled(n, 7.5, pal().panel);
        p.circle_stroke(n, 7.5, Stroke::new(1_f32, pal().line));
        p.text(
            n,
            Align2::CENTER_CENTER,
            if count > 9 {
                "9+".into()
            } else {
                count.to_string()
            },
            FontId::proportional(11.),
            color,
        );
    }
}
fn turn(e: &Value) -> i64 {
    e["turn"].as_i64().unwrap_or_default()
}
// A turn can contain several events from one or more skills. Movement keeps the
// active skill when possible, while individual events remain selectable below.
fn turn_index(logs: &[Value], visible: &[usize], n: i64, slug: &str) -> Option<usize> {
    visible
        .iter()
        .copied()
        .filter(|&i| turn(&logs[i]) == n)
        .min_by_key(|&i| (logs[i]["skill"] != slug, logs[i]["failed"] != true))
}
fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .hline(rect.x_range(), rect.top(), Stroke::new(1_f32, pal().line));
}
fn verdict(note: &Value) -> (&'static str, Color32) {
    match s(&note["result"]) {
        "pass" if note["first"] == "fail" => (tr("修复后通过"), pal().accent),
        "pass" => (tr("通过"), pal().accent),
        "fail" => (tr("未通过"), pal().bad),
        _ => (tr("待核验"), pal().muted),
    }
}
fn evidence_label(e: &Value) -> (&'static str, Color32) {
    if e["failed"] == true {
        return (tr("请求失败"), pal().bad);
    }
    match s(&e["kind"]) {
        "loaded" => (tr("明确加载"), pal().accent),
        "read" => (tr("读取入口"), pal().blue),
        "inferred" => (tr("推断读取"), pal().muted),
        "requested" => (tr("仅有请求"), pal().warn),
        _ => (tr("人工补录"), pal().muted),
    }
}
fn first_hit(logs: &[Value], focus: &str) -> Option<usize> {
    let matches = |v: &Value| focus.is_empty() || v["skill"] == focus;
    logs.iter()
        .position(|e| matches(e) && e["failed"] == true)
        .or_else(|| logs.iter().position(matches))
}
impl ReplayUi {
    pub fn set_read_only(&mut self, value: bool) {
        self.read_only = value;
    }
    pub fn answers_settled(&self) -> bool {
        self.answers.failed()
            || self
                .selected_turn(&self.sid)
                .is_some_and(|n| self.answers.get(n).is_some())
    }
    pub fn selected_turn(&self, sid: &str) -> Option<usize> {
        self.last_turn.get(sid).copied()
    }
    pub fn focus_turn(&mut self, sid: &str, n: usize) {
        self.pending = Some(Focus::Resume(sid.into(), n));
    }
    pub fn focus_event(&mut self, sid: &str, slug: &str, turn: i64) {
        self.pending = Some(Focus::Turn(sid.into(), slug.into(), turn));
        self.scroll_up = true;
    }
    /// Select a particular observed event, even when the same turn has
    /// multiple requests, reads or failures for the same skill.
    pub fn focus_index(&mut self, sid: &str, index: usize) {
        self.pending = Some(Focus::Event(sid.into(), index));
        self.scroll_up = true;
    }
    fn jump(&mut self, cursor: usize) {
        self.browse.manual_turn = None;
        self.cursor = cursor;
        self.next_at = None;
        self.manual.clear();
        self.evidence = false;
    }
    fn select(&mut self, row: &Value, slug: &str) {
        self.lane.clear();
        let logs = entries(row);
        if let Some(index) = first_hit(logs, slug) {
            self.jump(index);
        } else if !slug.is_empty() && !row["stats"][slug].is_null() {
            self.jump(0);
            self.manual = slug.into();
        } else {
            self.jump(first_hit(logs, "").unwrap_or(0));
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        sessions: &[Value],
        sid: &str,
        focus: &str,
    ) -> Option<Action> {
        let row = sessions.iter().find(|r| r["id"] == sid);
        let related = row
            .map(|row| {
                let mut related: Vec<_> = sessions
                    .iter()
                    .filter(|x| x["id"] == row["parent"] || x["parent"] == row["id"])
                    .collect();
                related.sort_by_key(|x| x["id"] != row["parent"]);
                related
            })
            .unwrap_or_default();
        self.show_related(ui, row, related, focus)
    }

    pub fn show_related(
        &mut self,
        ui: &mut Ui,
        row: Option<&Value>,
        related: Vec<&Value>,
        focus: &str,
    ) -> Option<Action> {
        self.show_named(
            ui,
            row,
            related,
            focus,
            ReplayContext {
                labels: SessionLabels {
                    titles: &HashMap::new(),
                    widths: &HashMap::new(),
                    skill: None,
                },
                root: None,
                source: None,
            },
        )
    }

    pub fn show_named(
        &mut self,
        ui: &mut Ui,
        row: Option<&Value>,
        related: Vec<&Value>,
        focus: &str,
        context: ReplayContext<'_>,
    ) -> Option<Action> {
        let ReplayContext {
            labels,
            root,
            source,
        } = context;
        let Some(row) = row else {
            self.close_answers();
            ui.add_space(36.);
            ui.label(em(ui, tr("选择一场会话"), 22., pal().text));
            ui.label(rt(
                tr("可按技能或项目筛选，查看每次调用及复核结果。"),
                14.,
                pal().muted,
            ));
            return None;
        };
        let sid = s(&row["id"]);
        let map = TurnMap::new(row);
        let logs = map.logs;
        let standalone = source.is_none();
        let source = source.filter(|(_, ds)| {
            ds.config["days"] != 0
                && crate::access::enabled(&ds.config, &format!("logs|{}", s(&row["agent"])))
        });
        // Failed scans may be repaired, but their old index must never authorize Q&A.
        let can_reread = source.is_some() && !self.read_only;
        let source = source.filter(|(_, ds)| !ds.retained.contains(sid));
        if self.sid != sid {
            self.answers = Answers::default();
        }
        if source.is_none() {
            self.close_answers();
        }
        if self.sid != sid
            || self.focus != focus
            || self.cursor >= logs.len().max(1)
            || self
                .browse
                .manual_turn
                .is_some_and(|n| n > map.total || !map.at(n).is_empty())
            || (!self.manual.is_empty() && row["stats"][&self.manual].is_null())
            || (!self.lane.is_empty() && !map.skills.contains_key(self.lane.as_str()))
        {
            self.sid = sid.into();
            self.focus = focus.into();
            self.browse = Browse {
                range: map.initial(),
                ..Default::default()
            };
            self.scroll_up = true;
            self.select(row, focus);
            if !focus.is_empty() && map.skills.contains_key(focus) {
                self.lane = focus.to_owned();
                self.browse.range = Range::Skills;
                self.browse.detail = true;
            } else if self.manual.is_empty() && !standalone {
                let start = self
                    .last_turn
                    .get(sid)
                    .copied()
                    .filter(|n| *n <= map.total)
                    .or_else(|| map.list(self.browse.range, "", None).get(0))
                    .unwrap_or(1);
                self.move_to(&map, start);
            } else {
                self.browse.detail = true;
            }
        }
        if self.read_request.take().is_some_and(|id| id == sid) {
            self.answers.open = true;
            self.browse.view = View::Dialogue;
            self.browse.reveal = true;
        }
        let jump = match self.pending.take() {
            Some(Focus::Linked(target, n, reply))
                if sid == target && source.is_some() && n <= map.total =>
            {
                self.browse.view = View::Dialogue;
                self.browse.range = Range::All;
                self.lane.clear();
                self.move_to(&map, n);
                self.browse.single = true;
                self.browse.detail = false;
                self.answers.focus_link(n, reply);
                None
            }
            Some(Focus::Resume(target, n)) if sid == target => {
                self.browse.view = View::Dialogue;
                self.browse.range = map.initial();
                self.lane.clear();
                self.move_to(&map, n);
                None
            }
            Some(Focus::Event(target, i)) if sid == target && i < logs.len() => Some(i),
            Some(Focus::Turn(target, slug, n)) if sid == target => {
                map.choose(n.max(1) as usize, Range::All, &slug, "")
            }
            _ => None,
        };
        if let Some(i) = jump {
            self.go_event(&map, i, true);
        }
        ui.spacing_mut().item_spacing = vec2(10., 4.);
        ui.spacing_mut().interact_size.y = 22.;
        let mut action = self.header(ui, row, related, labels, root, can_reread);
        self.heading(ui, row, &map, source.is_some());
        self.body(ui, row, &map, source, root, &mut action);
        if action.is_some() {
            self.next_at = None;
        }
        // Remember a number for back navigation, never a conversation excerpt.
        let current = self.current(logs);
        if let Some(n) = self.last_turn.get_mut(sid) {
            *n = current;
        } else {
            if self.last_turn.len() >= 64 {
                self.last_turn.clear();
            }
            self.last_turn.insert(sid.to_owned(), current);
        }
        action
    }

    fn header(
        &self,
        ui: &mut Ui,
        row: &Value,
        related: Vec<&Value>,
        labels: SessionLabels<'_>,
        root: Option<&Value>,
        can_reread: bool,
    ) -> Option<Action> {
        let mut action = None;
        let title = labels.with_skill(row, labels.skill);
        if let Some(parent) = root.filter(|r| r["id"] != row["id"]) {
            let name = labels.name(parent);
            let parent_label = msg!("主会话  ›  {name}   {}", name, labels.reference(parent));
            if ui
                .add(
                    egui::Label::new(em(ui, &parent_label, 13., pal().accent))
                        .truncate()
                        .sense(Sense::click()),
                )
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(msg!("{parent_label}\n打开主会话", parent_label))
                .clicked()
            {
                action = Some(Action::Pick(s(&parent["id"]).into()));
            }
        }
        ui.horizontal(|ui| {
            let w = (ui.available_width() - if self.read_only { 0. } else { 232. }).max(60.);
            ui.allocate_ui_with_layout(
                vec2(w, 35.),
                egui::Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        egui::Label::new(em(
                            ui,
                            &title,
                            if w < 365. { 19. } else { 22. },
                            pal().text,
                        ))
                        .truncate(),
                    )
                    .on_hover_text(format!(
                        "{}\n{} · {}",
                        title,
                        crate::i18n::project(s(&row["project"])),
                        s(&row["id"])
                    ));
                },
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if self.read_only {
                    return;
                }
                if controls(ui, tr("分析会话"), "analyze", false) {
                    action = Some(Action::Analyze)
                }
                if controls(ui, tr("任务验收"), "review", true) {
                    action = Some(Action::Task(self.current(entries(row)) as i64));
                }
            });
        });
        let compact =
            ui.available_width() < 650. || (!related.is_empty() && ui.available_width() < 815.);
        let metadata = |ui: &mut Ui| {
            ui.spacing_mut().item_spacing.x = 11.;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            ui.label(rt(short(s(&row["model"]), 24), 13., pal().muted))
                .on_hover_text(s(&row["model"]));
            let full = date(&row["time"]);
            ui.label(rt(
                full.get(5..).unwrap_or(&full).replace('-', "/"),
                13.,
                pal().muted,
            ))
            .on_hover_text(&full);
            ui.label(rt(
                msg!("{} 轮", number(row["turns"].as_u64().unwrap_or_default())),
                13.,
                pal().muted,
            ));
            if let Some(n) = row["tokens"].as_u64() {
                ui.label(rt(format!("{} Token", number(n)), 13., pal().muted))
                    .on_hover_text(tr("线程累计用量，不分摊到单个技能"));
            }
        };
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 11.;
            ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Extend);
            let agent = s(&row["agent"]);
            let (icon, _) = ui.allocate_exact_size(vec2(22., 22.), Sense::hover());
            crate::marks::agent_badge(ui.painter(), icon.center(), agent);
            ui.add_space(-8.);
            ui.label(em(ui, agent, 14., pal().text));
            if !s(&row["parent"]).is_empty() {
                ui.label(rt(tr("子线程"), 13., pal().muted));
            }
            let project = crate::i18n::project(s(&row["project"]));
            if !project.is_empty()
                && (labels.titles.contains_key(s(&row["id"])) || !title.starts_with(project))
            {
                ui.label(rt(
                    short(project, if compact { 14 } else { 19 }),
                    13.,
                    pal().muted,
                ))
                .on_hover_text(project);
            }
            ui.label(rt(labels.reference(row), 12., pal().muted))
                .on_hover_text(s(&row["id"]));
            if !compact {
                metadata(ui);
            }
            if !related.is_empty() {
                ui.spacing_mut().button_padding = vec2(5., 3.);
                ui.visuals_mut().widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
                ui.visuals_mut().widgets.inactive.bg_stroke = Stroke::NONE;
                ui.menu_button(
                    em(ui, msg!("关联线程  {}", related.len()), 13., pal().accent),
                    |ui| {
                        ui.set_min_width(300.);
                        egui::ScrollArea::vertical()
                            .max_height(310.)
                            .show(ui, |ui| {
                                for r in related {
                                    let role = if r["id"] == row["parent"] {
                                        tr("父线程")
                                    } else {
                                        tr("子线程")
                                    };
                                    let n = r["stats"].as_object().map_or(0, |o| {
                                        o.values().filter(|v| crate::evidence::observed(v)).count()
                                    });
                                    let caption = msg!(
                                        "{}   {} · {}    {} 个技能",
                                        role,
                                        short(&labels.name(r), 18),
                                        labels.reference(r),
                                        n
                                    );
                                    if ui
                                        .button(caption)
                                        .on_hover_text(format!(
                                            "{}\n{} · {} · {}",
                                            labels.name(r),
                                            crate::i18n::project(s(&r["project"])),
                                            date(&r["time"]),
                                            s(&r["id"])
                                        ))
                                        .clicked()
                                    {
                                        action = Some(Action::Pick(s(&r["id"]).to_owned()));
                                        ui.close_menu();
                                    }
                                }
                            });
                    },
                );
            }
            if can_reread
                && ui
                    .add(egui::Button::new(em(ui, tr("重新读取"), 13., pal().accent)).frame(false))
                    .on_hover_text(msg!(
                        "跳过缓存，只重新读取 {} 的这场会话。保留复核记录。",
                        agent
                    ))
                    .clicked()
            {
                action = Some(Action::Reread);
            }
        });
        if compact {
            ui.horizontal_wrapped(metadata);
        }
        action
    }

    fn timeline(&mut self, ui: &mut Ui, map: &TurnMap<'_>, visible: &[usize]) {
        let logs = map.logs;
        let mut turns: Vec<_> = visible.iter().map(|&i| turn(&logs[i])).collect();
        turns.sort_unstable();
        turns.dedup();
        if turns.is_empty() {
            return;
        }
        let selected = self.current(logs) as i64;
        let index = turns.binary_search(&selected).unwrap_or_else(|at| {
            turns.insert(at, selected);
            at
        });
        let screen = ui.ctx().screen_rect().width();
        let capacity = if screen >= 1380. {
            8
        } else if screen >= 1160. {
            6
        } else if screen >= 980. {
            5
        } else {
            3
        };
        let max_cols = ((ui.available_width() - 138.).max(55.) / 55.) as usize;
        let count = turns.len().min(capacity).min(max_cols.max(1));
        let from = index.saturating_sub(count / 2).min(turns.len() - count);
        let shown = &turns[from..from + count];
        let mut lanes = vec![];
        let mut cells = std::collections::BTreeMap::<(&str, i64), Vec<usize>>::new();
        let mut legend = Vec::new();
        for &i in visible {
            let e = &logs[i];
            let name = s(&e["skill"]);
            if !lanes.contains(&name) {
                lanes.push(name);
            }
            if shown.contains(&turn(e)) {
                cells.entry((name, turn(e))).or_default().push(i);
            }
            let point = evidence_label(e);
            if !legend.contains(&point) {
                legend.push(point);
            }
        }
        let all = lanes.len();
        lanes.retain(|&name| shown.iter().any(|&n| cells.contains_key(&(name, n))));
        let mut chosen = None;
        let rh = if ui.ctx().screen_rect().height() < 740. {
            38.
        } else {
            42.
        };
        let w = (ui.available_width() - 6.).max(1.);
        let axis = (w * 0.32).clamp(122., 276.);
        ui.add_space(4.);
        let (rect, _) = ui.allocate_exact_size(vec2(w, 36.), Sense::hover());
        let p = ui.painter_at(rect);
        let x0 = rect.left() + axis;
        let col = (w - axis) / count as f32;
        let cx = |i: usize| x0 + col * (i as f32 + 0.5);
        let current = cx(index - from);
        let band = Rect::from_center_size(pos2(current, rect.center().y), vec2(col, rect.height()));
        if self.manual.is_empty() {
            p.rect_filled(band, 7, pal().tint);
        }
        p.text(
            rect.left_top() + vec2(2., 18.),
            Align2::LEFT_CENTER,
            if self.browse.manual_turn.is_some() {
                msg!("第 {selected} 轮无事件", selected)
            } else {
                msg!("{all} 个技能合计", all)
            },
            FontId::proportional(12.),
            pal().muted,
        );
        for (k, &n) in shown.iter().enumerate() {
            let pos = pos2(cx(k), rect.top() + 18.);
            let resp = ui.interact(
                Rect::from_center_size(pos, vec2(col, 34.)),
                ui.id().with(("turn", n)),
                Sense::click(),
            );
            let active = index == from + k;
            p.text(
                pos,
                Align2::CENTER_CENTER,
                msg!("第 {n} 轮", n),
                if active {
                    medium(ui, 12.)
                } else {
                    FontId::proportional(12.)
                },
                if active || resp.hovered() {
                    pal().accent
                } else {
                    pal().muted
                },
            );
            if resp
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .clicked()
            {
                chosen = turn_index(logs, visible, n, s(&logs[self.cursor]["skill"]));
            }
        }
        let rows = ((ui.available_height() - 67.) / rh).floor().max(1.);
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("tracks", &self.sid))
            .max_height(rows * rh)
            .auto_shrink([false, true])
            .animated(false);
        if std::mem::take(&mut self.browse.reveal) {
            let j = lanes
                .iter()
                .position(|name| logs[self.cursor]["skill"] == *name)
                .unwrap_or(0);
            area = area.vertical_scroll_offset((j as f32 - rows / 2.).floor().max(0.) * rh);
        }
        area.show(ui, |ui| {
            let (rect, _) =
                ui.allocate_exact_size(vec2(w, rh * lanes.len() as f32), Sense::hover());
            let p = ui.painter_at(rect);
            p.rect_filled(
                Rect::from_center_size(pos2(current, rect.center().y), vec2(col, rect.height())),
                5,
                pal().tint,
            );
            for (j, &name) in lanes.iter().enumerate() {
                let y = rect.top() + (j as f32 + 0.5) * rh;
                let hit = Rect::from_min_max(
                    pos2(rect.left(), y - rh * 0.5),
                    pos2(x0 - 5., y + rh * 0.5),
                );
                let resp = ui.interact(hit, ui.id().with(("lane", name)), Sense::click());
                let active = logs[self.cursor]["skill"] == name
                    && self.manual.is_empty()
                    && self.browse.manual_turn.is_none();
                if resp.hovered() {
                    p.rect_filled(hit.shrink(1.), 6, pal().soft);
                }
                let center = hit.left_center() + vec2(12., 0.);
                let tile = Rect::from_center_size(center, vec2(23., 23.));
                crate::marks::tile(&p, tile, name);
                let color = if active { pal().accent } else { pal().text };
                let mut job = egui::text::LayoutJob::simple_singleline(
                    name.to_owned(),
                    medium(ui, 14.),
                    color,
                );
                job.wrap.max_width = (axis - 43.).max(30.);
                job.wrap.max_rows = 1;
                job.wrap.break_anywhere = true;
                let g = p.layout_job(job);
                p.galley(pos2(rect.left() + 32., y - g.size().y * 0.5), g, color);
                if resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(name)
                    .clicked()
                {
                    chosen = cells
                        .get(&(name, turns[index]))
                        .and_then(|events| events.first().copied())
                        .or_else(|| {
                            shown.iter().find_map(|&n| {
                                cells.get(&(name, n)).and_then(|x| x.first().copied())
                            })
                        });
                }
                p.hline(x0..=rect.right(), y, Stroke::new(1_f32, pal().line));
                for (k, &n) in shown.iter().enumerate() {
                    let c = pos2(cx(k), y);
                    if let Some(group) = cells.get(&(name, n)) {
                        let i = group
                            .iter()
                            .copied()
                            .find(|&i| i == self.cursor)
                            .or_else(|| group.iter().copied().find(|&i| logs[i]["failed"] == true))
                            .unwrap_or(group[0]);
                        let target = Rect::from_center_size(c, vec2(col.min(46.), rh));
                        let resp = ui.interact(target, ui.id().with(("event", i)), Sense::click());
                        event_mark(
                            &p,
                            c,
                            &logs[i],
                            self.cursor == i
                                && self.manual.is_empty()
                                && self.browse.manual_turn.is_none(),
                            resp.hovered(),
                            group.len(),
                        );
                        if resp
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_ui(|ui| {
                                ui.label(msg!(
                                    "{name} · 第 {n} 轮 · {} · {} 条事件",
                                    name,
                                    n,
                                    evidence_label(&logs[i]).0,
                                    group.len()
                                ));
                                for (_, caption) in map.follow_ups.links(i) {
                                    ui.label(caption);
                                }
                            })
                            .clicked()
                        {
                            chosen = Some(i);
                        }
                    } else {
                        p.circle_filled(c, 2., pal().muted.gamma_multiply(0.4));
                    }
                }
            }
        });
        if let Some(i) = chosen {
            self.go_event(map, i, true);
            if self.browse.range != Range::Failures {
                self.browse.range = Range::Skills;
            }
            ui.ctx().request_repaint();
        }
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            for (label, tone) in legend {
                let (r, _) = ui.allocate_exact_size(vec2(7., 7.), Sense::hover());
                ui.painter().circle_filled(r.center(), 3.5, tone);
                ui.label(rt(label, 12., pal().muted));
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(rt(
                    msg!(
                        "{} 轮有技能记录",
                        turns.len() - usize::from(self.browse.manual_turn.is_some())
                    ),
                    12.,
                    pal().muted,
                ));
            });
        });
    }
    fn details(
        &mut self,
        ui: &mut Ui,
        row: &Value,
        map: &TurnMap<'_>,
        name: &str,
        dataset: Option<&Arc<Dataset>>,
        action: &mut Option<Action>,
    ) {
        let logs = map.logs;
        let event = if self.manual.is_empty() {
            logs.get(self.cursor)
        } else {
            None
        };
        let review = &row["reviews"][name];
        let saved = !review["at"].is_null();
        let (result, tone) = verdict(review);
        let (status, color) = event
            .map(evidence_label)
            .unwrap_or((tr("人工补录"), pal().muted));
        ui.horizontal(|ui| {
            ui.label(em(
                ui,
                event.map_or_else(
                    || tr("补录的预期技能").into(),
                    |e| msg!("第 {} 轮证据", e["turn"]),
                ),
                18.,
                pal().text,
            ));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                badge(ui, result, tone)
            });
        });
        ui.add_space(5.);
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(29., 29.), Sense::hover());
            crate::marks::tile(ui.painter(), rect, name);
            let label = short(name, if ui.available_width() < 450. { 24 } else { 45 });
            if self.read_only {
                ui.label(em(ui, label, 15., pal().text));
            } else if ui
                .add(egui::Label::new(em(ui, label, 15., pal().text)).sense(Sense::click()))
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text(msg!("查看技能 · {name}", name))
                .clicked()
            {
                *action = Some(Action::Skill(name.into()));
            }
            badge(ui, status, color);
            if event.is_some()
                && link(
                    ui,
                    if self.lane == name {
                        tr("全部技能")
                    } else {
                        tr("只看这个技能")
                    },
                )
            {
                let lane = if self.lane == name {
                    String::new()
                } else {
                    name.to_owned()
                };
                self.apply_filter(map, Range::Skills, lane);
                ui.ctx().request_repaint();
            }
            if event.is_some_and(|e| e["failed"] == true) {
                for (i, caption) in map.follow_ups.links(self.cursor) {
                    if link(ui, &caption) {
                        next = Some(i);
                    }
                }
            } else if event.is_some() {
                let previous = self.browse.back_to.as_ref().and_then(|back| back.event);
                if let Some(i) = map.follow_ups.origin(self.cursor, previous)
                    && link(ui, &msg!("查看第 {} 轮失败", logs[i]["turn"]))
                {
                    next = Some(i);
                }
            }
        });
        if let Some(e) = event {
            let mut related = vec![];
            for (i, x) in logs
                .iter()
                .enumerate()
                .filter(|(_, x)| x["turn"] == e["turn"])
            {
                let current = s(&x["skill"]);
                if current == name {
                    related.push((i, x));
                }
            }
            if related.len() > 1 {
                ui.horizontal_wrapped(|ui| {
                    for (n, (i, item)) in related.iter().enumerate() {
                        if ui
                            .selectable_label(
                                *i == self.cursor,
                                rt(
                                    format!("{} · {}", n + 1, evidence_label(item).0),
                                    12.,
                                    if *i == self.cursor {
                                        pal().accent
                                    } else {
                                        pal().muted
                                    },
                                ),
                            )
                            .clicked()
                        {
                            next = Some(*i);
                        }
                    }
                });
            }
        }
        let step = match (dataset, event) {
            (Some(ds), Some(e)) if !self.read_only => {
                self.triage.show(ui, ds, s(&row["id"]), self.cursor, e)
            }
            _ => None,
        };
        if let Some(next) = step {
            if !matches!(next, triage::Next::Shown) {
                self.next_at = None;
            }
            match next {
                triage::Next::Inspect(action_for_event) => *action = Some(action_for_event),
                triage::Next::Verify => self.evidence = true,
                triage::Next::Stay | triage::Next::Shown => (),
            }
        } else {
            let reason = match event {
                None => tr("手动补录的预期技能，目前没有匹配的技能事件。").to_owned(),
                Some(e) if e["failed"] == true => {
                    let note = tr("请求失败与后续访问均不能证明交付结果，请单独核验。");
                    if map.follow_ups.get(self.cursor).is_empty() {
                        format!("{} {note}", tr("未发现后续读取或加载的确认记录。"))
                    } else {
                        note.to_owned()
                    }
                }
                Some(e) => match s(&e["kind"]) {
                    "loaded" => tr("日志确认已加载或注入技能，交付结果需单独核验。"),
                    "read" => tr("已确认读取 SKILL.md，也可能是在查看或维护技能。"),
                    "inferred" => tr("观察到读取动作，缺少可配对的成功回执。"),
                    _ => tr("记录了请求，尚未确认成功加载。"),
                }
                .to_owned(),
            };
            ui.add_space(2.);
            ui.add(egui::Label::new(rt(reason, 14., pal().muted).line_height(Some(22.))).wrap());
        }
        if saved {
            egui::Frame::new()
                .fill(pal().soft)
                .corner_radius(8)
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(rt(
                        msg!("复核依据　{}", s(&review["note"])),
                        14.,
                        pal().text,
                    ));
                    ui.horizontal_wrapped(|ui| {
                        for (label, key) in [(tr("步骤"), "step"), (tr("来源"), "cause")] {
                            if !s(&review[key]).is_empty() {
                                ui.label(rt(
                                    format!("{label} · {}", s(&review[key])),
                                    12.,
                                    pal().muted,
                                ));
                            }
                        }
                        ui.label(rt(date(&review["at"]), 12., pal().muted));
                        if !self.read_only && link(ui, tr("撤销复核")) {
                            *action = Some(Action::Undo(name.into()));
                        }
                    });
                });
        }
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 8.;
            if !self.read_only
                && controls(
                    ui,
                    if saved {
                        tr("修改复核")
                    } else {
                        tr("人工复核")
                    },
                    "review",
                    true,
                )
            {
                *action = Some(Action::Review(name.into()));
            }
            if let Some(e) = event {
                if controls(
                    ui,
                    if self.evidence {
                        tr("收起证据")
                    } else {
                        tr("查看证据")
                    },
                    "proof",
                    false,
                ) {
                    self.triage.verifying = false;
                    self.evidence = !self.evidence;
                }
                if !self.read_only && controls(ui, tr("转为用例"), "add", false) {
                    *action = Some(Action::Case(name.into(), turn(e).max(1)));
                }
            }
            if !self.read_only && controls(ui, tr("跨端对比"), "compare", false) {
                *action = Some(Action::Compare(name.into()));
            }
        });
        if let Some(i) = next {
            self.jump(i);
        }
        if let Some(e) = event.filter(|_| self.evidence) {
            self.next_at = None;
            self.proof(ui, row, name, e, action);
        }
    }

    fn proof(&mut self, ui: &Ui, row: &Value, name: &str, e: &Value, action: &mut Option<Action>) {
        let id = egui::Id::new("event-proof");
        let ctx = ui.ctx();
        let screen = ctx.screen_rect();
        let line = |v: &Value| {
            v.as_u64()
                .map_or(tr("未记录").into(), |n| msg!("日志第 {} 行", number(n)))
        };
        let mut close = false;
        let mut next = None;
        let modal = egui::Modal::new(id)
            .area(egui::Modal::default_area(id).anchor(Align2::RIGHT_CENTER, egui::Vec2::ZERO))
            .frame(egui::Frame::new().inner_margin(24).fill(pal().panel))
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 80.).min(514.));
                ui.set_min_height(screen.height() - 48.);
                ui.spacing_mut().item_spacing = vec2(10., 12.);
                ui.horizontal(|ui| {
                    ui.label(em(ui, tr("事件证据"), 22., pal().text));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        close = link(ui, tr("关闭  ×"));
                    });
                });
                rule(ui);
                egui::ScrollArea::vertical()
                    .id_salt(("proof", self.cursor))
                    .max_height((screen.height() - 195.).max(110.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            if self.read_only {
                                ui.label(em(ui, name, 14., pal().text));
                            } else if link(ui, name) {
                                *action = Some(Action::Skill(name.into()));
                            }
                            let (status, tone) = evidence_label(e);
                            badge(ui, status, tone);
                        });
                        if self.triage.verifying && !self.read_only {
                            ui.label(rt(
                                tr("按调用和回执行号，回到客户端核对工具输出与权限。"),
                                14.,
                                pal().accent,
                            ));
                        }
                        let when = &e["time"];
                        for (key, value) in [
                            ("Agent", s(&row["agent"]).into()),
                            (tr("项目"), crate::i18n::project(s(&row["project"])).into()),
                            (tr("观测时间"), date(when)),
                            (tr("事件模型"), crate::evidence::model(row, e).to_owned()),
                            (tr("所在轮次"), msg!("第 {} 轮", e["turn"])),
                            (tr("请求位置"), line(&e["line"])),
                            (tr("回执位置"), line(&e["resultLine"])),
                            (
                                tr("版本证据"),
                                if let Some(v) = e["version"].as_str() {
                                    format!("{} · {}", short(v, 12), s(&e["versionSource"]))
                                } else {
                                    tr("当时未记录").into()
                                },
                            ),
                            (
                                tr("触发方式"),
                                match s(&e["trigger"]) {
                                    "named" => tr("用户点名"),
                                    "natural" => tr("自然触发"),
                                    _ => tr("未记录"),
                                }
                                .to_owned(),
                            ),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(rt(key, 14., pal().muted));
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    let value = if value.is_empty() {
                                        tr("未记录")
                                    } else {
                                        &value
                                    };
                                    ui.add(egui::Label::new(rt(value, 14., pal().text)).truncate())
                                        .on_hover_text(value);
                                });
                            });
                        }
                        egui::Frame::new()
                            .fill(pal().soft)
                            .corner_radius(9)
                            .inner_margin(13)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.label(rt(
                                    tr("仅包含本机索引定位信息，不提供原始会话、命令及工具输出。"),
                                    13.,
                                    pal().muted,
                                ));
                            });
                        ui.add_space(5.);
                        ui.label(em(ui, tr("同一技能的其他事件"), 17., pal().text));
                        let mut any = false;
                        for (i, event) in entries(row)
                            .iter()
                            .enumerate()
                            .filter(|(i, ev)| *i != self.cursor && ev["skill"] == name)
                        {
                            any = true;
                            if link(
                                ui,
                                &msg!(
                                    "第 {} 轮　{}　{}",
                                    event["turn"],
                                    evidence_label(event).0,
                                    line(&event["line"])
                                ),
                            ) {
                                next = Some(i);
                            }
                        }
                        if !any {
                            ui.label(rt(tr("暂无其他事件"), 14., pal().muted));
                        }
                    });
                rule(ui);
                ui.horizontal_wrapped(|ui| {
                    if !self.read_only && controls(ui, tr("人工复核"), "review", true) {
                        *action = Some(Action::Review(name.into()));
                    }
                    if self.triage.verifying
                        && !self.read_only
                        && !self.concealed
                        && link(ui, tr("查看原轮次"))
                    {
                        let sid = s(&row["id"]);
                        self.focus_index(sid, self.cursor);
                        self.read_selected(sid);
                        close = true;
                    }
                    if link(ui, tr("复制定位")) {
                        ui.ctx().copy_text(msg!(
                            "{} / {} / {} / 第 {} 轮 / {} / 回执 {}",
                            s(&row["id"]),
                            s(&row["agent"]),
                            name,
                            e["turn"],
                            line(&e["line"]),
                            line(&e["resultLine"])
                        ));
                    }
                });
            });
        if let Some(i) = next {
            self.jump(i);
        }
        if close || modal.should_close() || action.is_some() {
            self.evidence = false;
            self.triage.verifying = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record() -> Value {
        json!({
            "id":"thread-a","parent":"","agent":"Codex","model":"model","turns":1300,
            "project":"a-long-project-name-for-width-tests","time":1700000000,
            "stats":{"alpha":{"turn":1,"count":2,"read":true},
                     "beta":{"turn":4,"count":3,"failureTurn":4,"recovered":true,"loaded":true},
                     "expected":{"turn":1,"manual":true,"count":0}},
            "reviews":{"beta":{"first":"fail","result":"pass","at":1111,"note":"checked"}},
            "events":[
                {"skill":"alpha","kind":"read","turn":1,"line":4},
                {"skill":"beta","kind":"requested","failed":true,"turn":4,"line":17,"resultLine":20},
                {"skill":"alpha","kind":"loaded","turn":5,"line":26},
                {"skill":"beta","kind":"inferred","turn":1000,"line":94},
                {"skill":"beta","kind":"loaded","turn":1300,"line":732}
            ]
        })
    }

    #[test]
    fn concurrent_read_is_not_a_recovery_after_a_late_failure() {
        let rows = json!([
            {"skill":"alpha","failed":true,"line":2,"resultLine":4,"recoveredByLine":8},
            {"skill":"alpha","kind":"read","line":3,"resultLine":5},
            {"skill":"alpha","kind":"read","line":7,"resultLine":8}
        ]);
        let mut events = rows.as_array().unwrap().clone();
        let outcome = |events: &[Value]| FollowUps::new(&json!({"events":events})).get(0);
        assert_eq!(outcome(&events).targets().next(), Some(2));
        events[0]["recoveredByLine"] = Value::Null;
        assert!(outcome(&events).is_empty());
    }
    #[test]
    fn failure_focus_and_recovery_require_the_same_skill() {
        let row = record();
        let logs = entries(&row);
        assert_eq!(first_hit(logs, ""), Some(1));
        assert_eq!(first_hit(logs, "alpha"), Some(0));
        assert_eq!(first_hit(logs, "expected"), None);
        let follow_ups = FollowUps::new(&row);
        assert_eq!(follow_ups.get(1).targets().next(), Some(4));
        assert!(follow_ups.get(3).is_empty());
        assert_eq!(verdict(&row["reviews"]["beta"]).0, "修复后通过");
        let mut view = ReplayUi::default();
        view.select(&row, "expected");
        assert_eq!(view.manual, "expected");
        view.select(&row, "beta");
        assert!(view.manual.is_empty());
        assert_eq!(view.cursor, 1);
    }

    #[test]
    fn proof_link_finds_a_failure_at_the_requested_turn_among_repeated_events() {
        let mut r = record();
        r["events"].as_array_mut().unwrap().extend([
            json!({"skill":"beta","turn":1300,"kind":"requested","failed":true}),
            json!({"skill":"beta","turn":1300,"kind":"read","line":200}),
            json!({"skill":"alpha","turn":1300,"kind":"read","line":205}),
        ]);
        let mut view = ReplayUi::default();
        let ctx = egui::Context::default();
        view.focus_event("thread-a", "beta", 1300);
        let _ = ctx.run(Default::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                view.show(ui, std::slice::from_ref(&r), "thread-a", "beta");
            });
        });
        assert_eq!(view.cursor, 5);
        assert_eq!(FollowUps::new(&r).get(5).targets().next(), Some(6));
        for (sid, index) in [("thread-a", 6), ("thread-b", 5), ("thread-a", 10)] {
            view.focus_index(sid, index);
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(ui, std::slice::from_ref(&r), "thread-a", "beta");
                });
            });
            assert_eq!(view.cursor, 6);
        }
        let visible = (0..8).collect::<Vec<_>>();
        assert_eq!(turn_index(entries(&r), &visible, 1300, "alpha"), Some(7));
        assert_eq!(turn_index(entries(&r), &visible, 1300, "beta"), Some(5));
    }

    #[test]
    fn narrow_and_wide_views_support_playback_and_focus_changes() {
        let ctx = egui::Context::default();
        let mut view = ReplayUi::default();
        let data = [
            record(),
            json!({"id":"thread-b","parent":"thread-a","stats":{},"events":[]}),
        ];
        let frame = |view: &mut ReplayUi, width, time, sid, focus| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(width, 850.))),
                time: Some(time),
                ..Default::default()
            };
            let frame = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    assert_eq!(view.show(ui, &data, sid, focus), None);
                    assert!(ui.min_rect().right() <= width + 1.);
                });
            });
            assert!(!frame.shapes.is_empty());
        };
        frame(&mut view, 600., 0.0, "thread-a", "");
        assert_eq!(view.cursor, 1);
        view.next_at = Some(1.);
        frame(&mut view, 620., 1.1, "thread-a", "");
        assert_eq!(view.cursor, 2);
        frame(&mut view, 1350., 2.0, "thread-a", "beta");
        assert_eq!(view.cursor, 1);
        assert!(view.next_at.is_none());
        view.evidence = true;
        frame(&mut view, 620., 3.0, "thread-a", "beta");
        frame(&mut view, 620., 4.0, "thread-a", "expected");
        assert_eq!(view.manual, "expected");
        frame(&mut view, 620., 5.0, "thread-b", "");
        assert!(view.manual.is_empty());
        frame(&mut view, 620., 6.0, "missing", "");
    }

    #[test]
    fn header_is_left_aligned_and_numeric_groups_are_stable() {
        assert_eq!(number(0), "0");
        assert_eq!(number(1200), "1,200");
        assert_eq!(number(166697787), "166,697,787");
        let ctx = egui::Context::default();
        let mut view = ReplayUi::default();
        let mut row = record();
        row["tokens"] = json!(166697787);
        let frame = ctx.run(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1350., 970.))),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(ui, std::slice::from_ref(&row), "thread-a", "");
                });
            },
        );
        let x_at = |label: &str| {
            frame
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(t) if t.galley.job.text.starts_with(label) => Some(t.pos.x),
                    _ => None,
                })
                .unwrap()
        };
        assert!((x_at("a-long-project") - x_at("逐轮对话")).abs() <= 6.);
        assert!(x_at("166,697,787 Token") < 600.);
    }

    #[test]
    fn modal_blocks_arrow_and_space_without_edit_focus() {
        let ctx = egui::Context::default();
        let mut view = ReplayUi::default();
        let data = [record()];
        for key in [None, Some(egui::Key::ArrowRight), Some(egui::Key::Space)] {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(800., 900.))),
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    view.show(ui, &data, "thread-a", "");
                });
                egui::Modal::new(egui::Id::new("workspace-dialog")).show(ctx, |ui| {
                    ui.label("Review in progress");
                });
            });
            assert_eq!(view.cursor, 1);
            assert!(view.next_at.is_none());
        }
    }

    #[test]
    fn keyboard_step_and_case_button_use_the_visible_skill_and_turn() {
        let ctx = egui::Context::default();
        let data = [record()];
        let mut state = ReplayUi::default();
        let mut frame = |events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(720., 990.))),
                events,
                ..Default::default()
            };
            let mut action = None;
            let rendered = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    action = state.show(ui, &data, "thread-a", "");
                });
            });
            (rendered, action, state.cursor)
        };
        let (_, _, first) = frame(vec![]);
        assert_eq!(first, 1);
        let key = |pressed| egui::Event::Key {
            key: egui::Key::ArrowRight,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, _, next) = frame(vec![key(true)]);
        assert_eq!(next, 2);
        let (output, _, _) = frame(vec![key(false)]);
        let pos = output
            .shapes
            .iter()
            .find_map(|shape| match &shape.shape {
                egui::Shape::Text(t) if t.galley.job.text == "转为用例" => {
                    Some(t.pos + t.galley.size() * 0.5)
                }
                _ => None,
            })
            .expect("case button must be visible");
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), click(true)]);
        let (_, action, _) = frame(vec![click(false)]);
        assert_eq!(action, Some(Action::Case("alpha".into(), 5)));
    }
}
