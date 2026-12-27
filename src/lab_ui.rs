//! Desktop view for local preflight, frozen cases and paired experiments.
use crate::i18n::{msg, tr};
use crate::{
    advisor::discovery::{Agent, Kind},
    lab, lab_agent,
};
mod batch;
mod coverage;
mod local;
mod report;
mod share;
mod trial;
use crate::palette::pal;
use anyhow::{Context, Result, ensure};
use eframe::egui::{self, RichText, Ui};
use serde_json::{Value as V, json};
use std::{fs::File, io::Write, path::Path};
pub use trial::{TrialRequest, TrialUi};

const LOCAL_TIMEOUT: i64 = 180;
fn text(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn short(v: &V) -> String {
    text(v).chars().take(12).collect()
}

fn heading(ui: &Ui, label: impl Into<String>, size: f32) -> RichText {
    let medium = egui::FontFamily::Name("medium".into());
    let t = RichText::new(label).size(size).color(pal().text);
    if ui.fonts(|fonts| fonts.families().contains(&medium)) {
        t.family(medium)
    } else {
        t.strong()
    }
}
fn caption(ui: &mut Ui, value: impl Into<String>) {
    ui.label(RichText::new(value).size(14.).color(pal().muted));
}
/// Compact selector shared by experiments, the Prompt editor and session comparison.
pub fn skill_picker(ui: &mut Ui, slug: &str, width: f32) -> bool {
    use egui::{Stroke, vec2};
    let width = width.min(ui.available_width()).max(42.);
    let (r, resp) = ui.allocate_exact_size(vec2(width, 35.), egui::Sense::click());
    let p = ui.painter();
    p.rect_filled(
        r,
        7,
        if resp.hovered() {
            pal().soft
        } else {
            pal().panel
        },
    );
    p.rect_stroke(
        r,
        7,
        Stroke::new(1_f32, pal().stroke),
        egui::StrokeKind::Inside,
    );
    let font = egui::FontId::new(14., egui::TextStyle::Heading.resolve(ui.style()).family);
    let mut job = egui::text::LayoutJob::simple_singleline(slug.to_owned(), font, pal().text);
    job.wrap.max_width = width - 37.;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = p.layout_job(job);
    p.galley(
        r.left_center() + vec2(12., -galley.size().y * 0.5),
        galley,
        pal().text,
    );
    let c = r.right_center() - vec2(14., 0.);
    p.add(egui::Shape::line(
        vec![c - vec2(5., 2.), c + vec2(0., 3.), c + vec2(5., -2.)],
        Stroke::new(1.65_f32, pal().text),
    ));
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, slug));
    resp.on_hover_text(msg!("切换技能 · {slug}", slug))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn primary(ui: &mut Ui, label: &str) -> bool {
    let response = ui.add(
        egui::Button::new(heading(ui, label, 14.).color(pal().on))
            .fill(pal().accent)
            .min_size(egui::vec2(104., 38.))
            .corner_radius(8),
    );
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn secondary(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).color(pal().text).size(14.))
            .fill(pal().panel)
            .stroke(egui::Stroke::new(1_f32, pal().line))
            .min_size(egui::vec2(88., 38.))
            .corner_radius(8),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
    .clicked()
}
fn link(ui: &mut Ui, label: &str) -> bool {
    ui.add(egui::Button::new(RichText::new(label).size(14.).color(pal().accent)).frame(false))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
}
fn field(ui: &mut Ui, label: &str, s: &mut String) {
    ui.label(heading(ui, label, 14.));
    ui.add(
        egui::TextEdit::singleline(s)
            .margin(egui::Margin::symmetric(11, 9))
            .desired_width(f32::INFINITY),
    );
}
fn rule(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.), egui::Sense::hover());
    ui.painter().hline(
        r.x_range(),
        r.center().y,
        egui::Stroke::new(1_f32, pal().line),
    );
}

fn two_columns(ui: &mut Ui, mut show: impl FnMut(&mut Ui, usize)) {
    if ui.available_width() < 720. {
        for i in 0..2 {
            ui.push_id(i, |ui| show(ui, i));
        }
    } else {
        ui.columns(2, |cols| {
            for (i, col) in cols.iter_mut().enumerate() {
                show(col, i);
            }
        });
    }
}

// Illustrate the two controls, never example scores or a suggested winner.
fn paired_diagram(ui: &Ui, bounds: egui::Rect) {
    use egui::{Align2, FontId, Rect, Stroke, StrokeKind, vec2};
    let painter = ui.painter();
    let scale = (bounds.width() / 390.).clamp(0.78, 1.13);
    let pt = |x: f32, y: f32| bounds.center() + vec2(x - 195., y - 86.) * scale;
    let box_at = |x, y, w, h| Rect::from_center_size(pt(x, y), vec2(w, h) * scale);
    let edge = Stroke::new(1_f32, pal().stroke);
    for col in 0..=23 {
        for row in 0..=10 {
            painter.circle_filled(
                pt(11. + 16. * col as f32, 6. + 16. * row as f32),
                0.95,
                pal().line,
            );
        }
    }
    let wire = |points: &[(f32, f32)], color| {
        painter.add(egui::Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            Stroke::new(1.65 * scale, color),
        ));
    };
    wire(
        &[
            (65., 86.),
            (99., 86.),
            (106., 80.),
            (106., 48.),
            (112., 42.),
            (130., 42.),
        ],
        pal().blend(pal().accent, 0.43),
    );
    wire(
        &[
            (65., 86.),
            (99., 86.),
            (106., 92.),
            (106., 124.),
            (112., 130.),
            (130., 130.),
        ],
        pal().accent,
    );
    wire(
        &[
            (263., 42.),
            (281., 42.),
            (287., 48.),
            (287., 80.),
            (294., 86.),
            (322., 86.),
        ],
        pal().blend(pal().accent, 0.43),
    );
    wire(
        &[
            (263., 130.),
            (281., 130.),
            (287., 124.),
            (287., 92.),
            (294., 86.),
            (322., 86.),
        ],
        pal().accent,
    );
    for (x, y) in [(99., 86.), (294., 86.)] {
        painter.circle_filled(pt(x, y), 3., pal().accent);
    }
    for x in [37., 353.] {
        let r = box_at(x, 86., 56., 62.);
        painter.rect_filled(r.translate(vec2(0., 3.)), 12, pal().tint);
        painter.rect(r, 12, pal().panel, edge, StrokeKind::Inside);
    }
    painter.rect_stroke(
        box_at(37., 86., 24., 30.),
        4,
        Stroke::new(1.8_f32, pal().accent),
        StrokeKind::Inside,
    );
    for y in [80., 86., 92.] {
        wire(
            &[(31., y), (if y == 92. { 39. } else { 43. }, y)],
            pal().accent,
        );
    }
    for (y, on) in [(42., false), (130., true)] {
        let r = box_at(196., y, 134., 51.);
        painter.rect_filled(r.translate(vec2(0., 3.)), 10, pal().tint);
        painter.rect(r, 10, pal().panel, edge, StrokeKind::Inside);
        painter.rect_filled(
            box_at(160., y, 27., 25.),
            7,
            if on { pal().accent } else { pal().muted },
        );
        painter.text(
            pt(160., y),
            Align2::CENTER_CENTER,
            if on { "B" } else { "A" },
            FontId::proportional((14. * scale).max(12.)),
            pal().on,
        );
        let color = if on { pal().accent } else { pal().muted };
        let label = painter.layout(
            if on { tr("候选组") } else { tr("基准组") }.into(),
            FontId::proportional((13. * scale).max(11.)),
            color,
            78. * scale,
        );
        painter.galley(pt(218., y) - label.size() * 0.5, label, color);
    }
    // Balanced comparison symbol avoids implying a result before any trial.
    for (y, color) in [(80., pal().blend(pal().accent, 0.43)), (92., pal().accent)] {
        painter.rect_filled(box_at(353., y, 28., 6.), 3, color);
    }
}

fn pct(v: &V) -> String {
    v.as_f64()
        .map(|n| format!("{:.1}%", 100. * n))
        .unwrap_or_else(|| "—".into())
}

#[derive(Default)]
struct Editor {
    base: V,
    name: String,
    task: String,
    alternative: String,
    compare_task: bool,
    rule: String,
    group: usize,
}
impl Editor {
    fn from(item: &V, copy: bool) -> Self {
        let mut base = item.clone();
        if copy {
            base["uid"] = V::Null;
            base["a"] = item["agent"].clone();
        }
        Self {
            base,
            name: text(&item["name"]).into(),
            task: text(&item["task"]).into(),
            alternative: text(&item["candidateTask"]).into(),
            compare_task: item["candidateTask"].is_string(),
            rule: text(&item["rule"]).into(),
            group: lab::GROUPS
                .iter()
                .position(|g| item["group"] == *g)
                .unwrap_or(0),
        }
    }
}

#[derive(Default)]
struct Setup {
    name: String,
    local: bool,
    workflow: bool,
    batch: bool,
    question: String,
    runners: Vec<String>,
    first: String,
    second: String,
    model: String,
    environment: String,
    cases: Vec<String>,
    grouping: coverage::Grouping,
    batch_limit: Option<usize>,
    repeat: i64,
    timeout: i64,
    comparison: String,
    candidate: String,
    initial_version: String,
}

#[derive(Default)]
pub struct LabUi {
    choose: bool,
    offline: share::Offline,
    source: Option<(String, String, i64)>,
    requested: Option<String>,
    focus_case: Option<String>,
    answers: Option<report::Answers>,
    checked_answers: bool,
    inspect: Option<report::Inspect>,
    prompt_feedback: Option<(String, String, String)>,
    id: String,
    agents: Vec<Agent>,
    session: Option<local::Session>,
    queue: Option<batch::Queue>,
    tab: usize,
    message: String,
    status: V,
    checks: V,
    report: V,
    incoming: V,
    error: String,
    editor: Option<Editor>,
    setup: Option<Setup>,
    review: String,
    approved: bool,
    picker: Option<Picker>,
    report_agent: usize,
    report_filter: usize,
    next_draft: String,
    prompt_case: String,
    trial: Option<TrialRequest>,
    feedback: Option<String>,
}

#[derive(Default)]
struct Picker {
    id: String,
    search: String,
    cases: Vec<V>,
}
struct Workspace<'a> {
    data: &'a Path,
    skills: &'a [V],
    selected: &'a str,
}
impl Workspace<'_> {
    fn call(&self, action: &str, mut body: V) -> Result<V> {
        body["id"] = json!(self.selected);
        lab::handle(action, &body, self.data, self.skills)
    }
    fn item(&self) -> Result<&V> {
        self.skills
            .iter()
            .find(|s| s["id"] == self.selected)
            .context(tr("请先选择已登记的技能"))
    }
}

impl LabUi {
    fn reset(&mut self, skill_id: &str) {
        *self = Self {
            id: skill_id.to_owned(),
            agents: std::mem::take(&mut self.agents),
            ..Default::default()
        };
    }
    pub fn open_report(&mut self, skill_id: &str, uid: &str) {
        self.reset(skill_id);
        self.requested = Some(uid.to_owned());
    }
    pub fn open_case(&mut self, skill_id: &str, uid: &str) {
        self.reset(skill_id);
        self.tab = 1;
        self.focus_case = Some(uid.to_owned());
    }
    pub fn new_rule(&mut self, skill_id: &str) {
        self.reset(skill_id);
        self.fresh();
    }
    pub fn take_choose(&mut self) -> bool {
        std::mem::take(&mut self.choose)
    }
    pub fn take_source(&mut self) -> Option<(String, String, i64)> {
        self.source.take()
    }
    pub fn set_agents(&mut self, agents: &[Agent]) {
        if self.agents != agents {
            agents.clone_into(&mut self.agents);
        }
    }

    pub fn save_prompt_case(&mut self, skill_id: &str, task: &str) {
        self.new_rule(skill_id);
        let editor = self.editor.as_mut().unwrap();
        editor.name = tr("任务复测").into();
        editor.task = task.into();
    }
    pub fn compare_prompt(&mut self, skill_id: &str, task: &str, rewrite: &str) {
        self.save_prompt_case(skill_id, task);
        let editor = self.editor.as_mut().unwrap();
        editor.name = tr("Prompt 对照").into();
        editor.alternative = rewrite.into();
        editor.compare_task = true;
    }
    pub fn compare_version(&mut self, skill_id: &str, candidate_id: &str) {
        self.reset(skill_id);
        self.next_draft = candidate_id.into();
        self.tab = 1;
        self.message = tr("已带入候选草稿。请选冻结用例，或先建立新的验收标准。").into();
    }
    pub fn take_trial(&mut self) -> Option<TrialRequest> {
        self.trial.take()
    }
    pub fn take_prompt_feedback(&mut self) -> Option<(String, String, String)> {
        self.prompt_feedback.take()
    }
    pub fn clear_answers(&mut self) {
        self.offline = Default::default();
        self.checked_answers = false;
        self.answers = None;
        self.inspect = None;
    }
    pub fn take_feedback(&mut self) -> Option<String> {
        self.feedback.take()
    }
    pub fn new_case(&mut self, skill_id: &str, agent: &str, sid: &str, round: i64) {
        self.new_rule(skill_id);
        self.editor.as_mut().unwrap().base = json!({"a":agent,"sid":sid,"round":round.max(1)});
    }
    pub fn show(&mut self, ui: &mut Ui, data: &Path, skills: &[V], selected: &str) {
        if self.id != selected {
            self.reset(selected);
        }
        let ctx = Workspace {
            data,
            skills,
            selected,
        };
        let selected_exists = ctx.item().is_ok();
        ui.spacing_mut().item_spacing = egui::vec2(10., 10.);
        if self.offline.active || !selected_exists {
            self.offline.show(ui, selected_exists);
            return;
        }
        let result = egui::ScrollArea::vertical()
            .id_salt((
                "lab_page",
                selected,
                self.tab,
                self.setup.is_some(),
                self.adding_case(),
                self.editor.is_some(),
                self.picker.is_some(),
                self.incoming.is_null(),
                self.session.as_ref().map(local::Session::page),
                self.queue.as_ref().map(batch::Queue::page),
            ))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                self.content(ui, &ctx)
            })
            .inner;
        if let Err(err) = result {
            let message = err.to_string();
            if self.error != message {
                ui.ctx().request_repaint();
            }
            self.error = message;
            self.message.clear();
        }
    }
    fn switch(&mut self, tab: usize) {
        self.clear_answers();
        self.focus_case = None;
        self.tab = tab;
        self.session = None;
        self.queue = None;
        self.editor = None;
        self.setup = None;
        self.picker = None;
        self.report_agent = 0;
        self.report_filter = 0;
        self.incoming = V::Null;
        self.review.clear();
        self.approved = false;
        self.error.clear();
        self.message.clear();
    }
    fn reload(&mut self, ctx: &Workspace, tab: usize, msg: &str) -> Result<()> {
        self.status = ctx.call("status", json!({}))?;
        self.switch(tab);
        self.message = msg.into();
        Ok(())
    }
    fn content(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let skill = ctx.item()?;
        if self.status.is_null() {
            if !self.error.is_empty() {
                ui.colored_label(pal().bad, tr(&self.error));
                if !secondary(ui, tr("重新读取")) {
                    return Ok(());
                }
            }
            self.status = ctx.call("status", json!({}))?;
            self.error.clear();
        }
        if let Some(uid) = self.requested.take() {
            self.report = ctx.call("report", json!({"uid":uid}))?;
        }
        if self.queue.is_some() {
            if !self.error.is_empty() {
                ui.colored_label(pal().bad, tr(&self.error));
            }
            return self.batch_session(ui, ctx);
        }
        if self.session.is_some() {
            if !self.error.is_empty() {
                ui.colored_label(pal().bad, tr(&self.error));
            }
            if !self.incoming.is_null() {
                return self.confirm_report(ui, ctx);
            }
            return self.local_session(ui, ctx);
        }
        let counts = [
            0,
            list(&self.status["cases"]).len(),
            list(&self.status["plans"])
                .iter()
                .filter(|r| r["done"] == false)
                .count(),
            list(&self.status["plans"])
                .iter()
                .filter(|r| r["done"] == true)
                .count(),
        ];
        if self.editor.is_none()
            && self.setup.is_none()
            && self.picker.is_none()
            && self.incoming.is_null()
        {
            self.navigation(ui, skill, counts, ctx)?;
            if link(ui, tr("离线核对")) {
                self.offline.active = true;
                return Ok(());
            }
        }
        if !self.error.is_empty() {
            ui.colored_label(pal().bad, tr(&self.error));
        }
        if !self.message.is_empty() {
            ui.colored_label(pal().accent, tr(&self.message));
        }
        if self.editor.is_some() {
            return self.edit(ui, ctx);
        }
        if self.adding_case() {
            return self.cases_view(ui, ctx);
        }
        if self.setup.is_some() {
            return self.setup_plan(ui, ctx);
        }
        if self.picker.is_some() {
            return self.picker_view(ui, ctx);
        }
        if !self.incoming.is_null() {
            return self.confirm_report(ui, ctx);
        }
        match self.tab {
            1 => self.cases_view(ui, ctx)?,
            2 | 3 => self.history(ui, ctx)?,
            _ => {
                if !self.checks.is_null() {
                    egui::Frame::new()
                        .fill(pal().soft)
                        .corner_radius(10)
                        .inner_margin(16)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            for c in list(&self.checks["checks"]) {
                                let issues = list(&c["issues"]);
                                let label = if issues.is_empty() {
                                    msg!("通过 · {}", short(&c["version"]))
                                } else {
                                    issues.iter().map(text).collect::<Vec<_>>().join("，")
                                };
                                ui.colored_label(
                                    if issues.is_empty() {
                                        pal().accent
                                    } else {
                                        pal().bad
                                    },
                                    format!("{}　{label}", text(&c["agent"])),
                                );
                            }
                            caption(
                                ui,
                                tr("只读检查入口、字段、正文和包指纹。静态检查不计入任务通过率。"),
                            );
                        });
                    ui.add_space(6.);
                }
                if self.report.is_null()
                    && let Some(plan) = list(&self.status["plans"])
                        .iter()
                        .find(|p| p["done"] == true)
                {
                    self.report = ctx.call("report", json!({"uid":plan["uid"]}))?;
                }
                if self.report.is_null() {
                    self.landing(ui, skill, counts[2]);
                } else if !self.offline.report_actions(ui, &self.report)? {
                    self.report_view(ui, ctx, skill)?;
                }
            }
        }
        Ok(())
    }
    fn confirm_report(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let local = self.session.is_some();
        ui.label(heading(ui, tr("核对实验结果"), 19.));
        caption(
            ui,
            if local {
                tr("请核对两组结论和依据。保存后仅保留验收记录，不保存完整回答。")
            } else {
                tr("版本、模型和分组已匹配。请确认执行记录来自可信的隔离环境。")
            },
        );
        if let Some(s) = &mut self.session {
            ui.checkbox(
                &mut s.retain_inputs,
                tr("同时在本机保存两组脱敏输入，便于版本移除后查看"),
            );
            caption(
                ui,
                tr("默认只保留输入摘要与构造规则。输入原文可在报告中移除，不随报告 JSON 导出。"),
            );
        }
        let (save, back) = ui
            .horizontal_wrapped(|ui| {
                (
                    primary(ui, tr("确认保存报告")),
                    link(
                        ui,
                        if local {
                            tr("返回验收")
                        } else {
                            tr("放弃导入")
                        },
                    ),
                )
            })
            .inner;
        if save {
            let mut body =
                json!({"uid":self.report["plan"]["uid"],"data":self.incoming,"confirm":true});
            if let Some(s) = &self.session {
                body["localInputs"] = json!(s.preview.inputs);
                body["retainInputs"] = json!(s.retain_inputs);
            }
            self.report = ctx.call("import", body)?;
            let answers = self
                .session
                .as_ref()
                .and_then(local::Session::review_answers);
            self.reload(ctx, 0, tr("报告已保存，可在历史报告中查看。"))?;
            self.answers = answers;
        } else if back {
            self.report = V::Null;
            self.incoming = V::Null;
            self.error.clear();
            if !local {
                self.switch(2);
            }
            return Ok(());
        }
        show_report(
            ui,
            &self.report,
            &mut self.report_agent,
            &mut self.report_filter,
            false,
            None,
        );
        Ok(())
    }
    fn fresh(&mut self) {
        self.switch(1);
        self.editor = Some(Editor {
            base: json!({}),
            ..Default::default()
        });
    }

    fn choose_cases(&mut self) {
        self.switch(1);
        self.picker = Some(Picker {
            id: self.id.clone(),
            cases: list(&self.status["cases"]).to_vec(),
            ..Default::default()
        });
    }

    fn landing(&mut self, ui: &mut Ui, skill: &V, pending: usize) {
        let available = list(&self.status["cases"]);
        let count = available.len();
        let ready = available.iter().filter(|c| c["frozen"] == true).count();
        let (hero, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 220.), egui::Sense::hover());
        ui.painter().rect_filled(hero, 16, pal().soft);
        let margin = if hero.width() > 1000. { 42. } else { 30. };
        let inner = hero.shrink2(egui::vec2(margin, 0.));
        let mut area = inner;
        if hero.width() > 790. {
            let mut visual = inner;
            visual.min.x += inner.width() * 0.54;
            paired_diagram(ui, visual);
            area.max.x = visual.left() - 8.;
        }
        area.min.y += 34.;
        let mut left = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        left.spacing_mut().item_spacing.y = 8.;
        let (title, description, prompt, action) = if pending > 0 {
            (
                msg!("{pending} 份实验计划待完成", pending),
                tr("继续本机实验，或导入外部执行的 JSON 结果。"),
                tr("核对两组表现和验收依据后，保存报告。"),
                tr("查看待完成"),
            )
        } else if ready > 0 {
            (
                msg!("{ready} 个用例已准备好", ready),
                tr("选择冻结用例，让一个或两个 Agent 分别运行两组。"),
                tr("可对照技能开关、新旧版本或两份 Prompt。"),
                tr("选择用例并复测"),
            )
        } else if count > 0 {
            (
                msg!("{count} 个草稿等待确认", count),
                tr("检查脱敏后的任务输入和验收条件，冻结用例。"),
                tr("确认后，两组实验会使用同一份验收规则。"),
                tr("核对用例"),
            )
        } else {
            (
                tr("这次改动让任务完成得更好吗？").into(),
                tr("用相同任务对照技能开关、新旧版本或两份 Prompt。"),
                tr("再用相同标准验收，看看哪些用例有改善或退步。"),
                tr("新建用例"),
            )
        };
        left.label(heading(
            &left,
            title,
            if hero.width() > 1020. { 26. } else { 23. },
        ));
        left.add_space(3.);
        caption(&mut left, description);
        caption(&mut left, prompt);
        left.add_space(9.);
        left.horizontal(|ui| {
            if primary(ui, action) {
                if pending > 0 {
                    self.switch(2)
                } else if ready > 0 {
                    self.begin(skill, None)
                } else if count > 0 {
                    self.switch(1)
                } else {
                    self.fresh()
                }
            }
            if pending > 0 && ready > 0 {
                if secondary(ui, tr("新建实验")) {
                    self.begin(skill, None);
                }
            } else if count == 0 && pending == 0 {
                if secondary(ui, tr("选择已有用例")) {
                    self.choose_cases()
                }
            } else if secondary(ui, tr("新建用例")) {
                self.fresh()
            }
        });
        ui.add_space(18.);
        ui.label(heading(ui, tr("一次配对实验怎么做"), 18.));
        ui.add_space(8.);
        let active = if pending > 0 {
            2
        } else if ready > 0 {
            1
        } else {
            0
        };
        let steps = [
            (
                tr("准备验收用例"),
                tr("写下脱敏任务和验收条件。\n也可以从会话中转入用例。"),
            ),
            (
                tr("运行两组任务"),
                tr("预览文本后交给本机 Agent。\n也可导出 JSON 在外部执行。"),
            ),
            (
                tr("核对结果"),
                tr("对照标准逐组验收。\n记录依据，比较改善与退步。"),
            ),
        ];
        ui.columns(3, |columns| {
            for (i, col) in columns.iter_mut().enumerate() {
                let (line, _) = col.allocate_exact_size(
                    egui::vec2(col.available_width(), 28.),
                    egui::Sense::hover(),
                );
                let center = line.left_center() + egui::vec2(14., 0.);
                col.painter().circle_filled(
                    center,
                    14.,
                    if i == active {
                        pal().accent
                    } else {
                        pal().soft
                    },
                );
                col.painter().text(
                    center,
                    egui::Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    egui::FontId::proportional(14.),
                    if i == active { pal().on } else { pal().accent },
                );
                if i < 2 {
                    col.painter().hline(
                        (center.x + 26.)..=(line.right() - 8.),
                        center.y,
                        egui::Stroke::new(1_f32, pal().line),
                    );
                }
                col.label(heading(col, steps[i].0, 16.));
                col.set_max_width((col.available_width() - 22.).max(100.));
                caption(col, steps[i].1);
            }
        });
        ui.add_space(13.);
        rule(ui);
        caption(
            ui,
            tr(
                "本机实验只比较文本回答。需要验证工具调用或完整技能包时，请导出 JSON 在隔离环境执行。",
            ),
        );
    }

    fn picker_view(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        ui.label(heading(ui, tr("选择已有用例"), 20.));
        caption(
            ui,
            tr("当前技能的冻结用例可直接复测。其他技能的用例会复制为新草稿，不影响原件。"),
        );
        let picker = self.picker.as_mut().unwrap();
        let before = picker.id.clone();
        let label = |s: &V| {
            format!(
                "{}  ·  {}",
                text(&s["name"]),
                text(&s["locations"][0]["agent"])
            )
        };
        let name = ctx
            .skills
            .iter()
            .find(|s| s["id"] == picker.id)
            .map(label)
            .unwrap_or_else(|| tr("请选择技能").to_owned());
        ui.horizontal(|ui| {
            egui::ComboBox::from_id_salt("lab-picker")
                .selected_text(name)
                .width(300.)
                .show_ui(ui, |ui| {
                    for s in ctx.skills {
                        ui.selectable_value(&mut picker.id, text(&s["id"]).to_string(), label(s));
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut picker.search)
                    .hint_text(tr("搜索用例名"))
                    .desired_width(200.),
            );
        });
        if before != picker.id {
            picker.cases.clear();
            picker.cases = list(
                &lab::handle("status", &json!({"id":picker.id}), ctx.data, ctx.skills)?["cases"],
            )
            .to_vec();
        }
        let mut picked = None;
        let mut shown = 0;
        for item in picker.cases.iter().filter(|c| {
            text(&c["name"])
                .to_lowercase()
                .contains(&picker.search.trim().to_lowercase())
        }) {
            shown += 1;
            rule(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(heading(ui, text(&item["name"]), 16.));
                let direct = picker.id == ctx.selected && item["frozen"] == true;
                if link(
                    ui,
                    if direct {
                        tr("复测此用例")
                    } else {
                        tr("复制为草稿")
                    },
                ) {
                    picked = Some((direct, item.clone()))
                }
            });
            caption(ui, text(&item["rule"]));
        }
        if shown == 0 {
            ui.add_space(14.);
            caption(ui, tr("没有匹配的用例。可以切换来源技能，或新建用例。"));
        }
        ui.add_space(8.);
        let (new, back) = ui
            .horizontal(|ui| (primary(ui, tr("新建用例")), link(ui, tr("返回"))))
            .inner;
        if let Some((direct, item)) = picked {
            if direct {
                self.begin(ctx.item()?, None);
                if let Some(s) = &mut self.setup {
                    s.cases = vec![text(&item["uid"]).into()]
                }
            } else {
                self.switch(1);
                self.editor = Some(Editor::from(&item, true));
            }
        } else if new {
            self.fresh()
        } else if back {
            self.switch(0)
        }
        Ok(())
    }

    fn edit(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let adding = self.adding_case();
        let e = self.editor.as_mut().unwrap();
        ui.label(heading(
            ui,
            if e.base["uid"].is_string() {
                tr("编辑用例")
            } else {
                tr("新建验收用例")
            },
            20.,
        ));
        if e.base["sid"].is_string() {
            caption(
                ui,
                msg!(
                    "来自 {} 第 {} 轮，仅保留来源标记，不会带入会话原文。",
                    e.base["a"].as_str().unwrap_or(text(&e.base["agent"])),
                    e.base["round"]
                ),
            );
        } else {
            caption(
                ui,
                tr("把任务和验收标准分开写。实验中，Agent 只接收任务，验收者据此独立核对结果。"),
            );
        }
        ui.add_space(8.);
        ui.spacing_mut().item_spacing.x = 18.;
        ui.columns(2, |cols| {
            field(&mut cols[0], tr("用例名"), &mut e.name);
            let group = &mut cols[1];
            group.label(heading(group, tr("适用场景"), 14.));
            group.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                for (i, g) in lab::GROUPS.iter().enumerate() {
                    ui.selectable_value(&mut e.group, i, *g);
                }
            });
        });
        ui.add_space(8.);
        ui.columns(2, |cols| {
            for (col, (title, hint, s, limit)) in cols.iter_mut().zip([
                (
                    tr("脱敏任务"),
                    tr("例如，将样例表格的 12 行记录追加到文档副本。"),
                    &mut e.task,
                    2000,
                ),
                (
                    tr("验收条件"),
                    tr("例如，回读文档后，新增行数和主键必须与源表一致。"),
                    &mut e.rule,
                    1000,
                ),
            ]) {
                col.label(heading(col, title, 14.));
                col.add(
                    egui::TextEdit::multiline(s)
                        .hint_text(hint)
                        .char_limit(limit)
                        .margin(egui::Margin::same(12))
                        .desired_width(f32::INFINITY)
                        .desired_rows(7),
                );
                caption(col, format!("{} / {limit}", s.chars().count()));
            }
        });
        coverage::duplicate(ui, list(&self.status["cases"]), e);
        ui.checkbox(&mut e.compare_task, tr("添加改写稿，对照两份 Prompt"));
        if e.compare_task {
            ui.add(
                egui::TextEdit::multiline(&mut e.alternative)
                    .hint_text(tr("候选 Prompt · 两份输入须使用同一验收条件"))
                    .char_limit(2000)
                    .margin(egui::Margin::same(12))
                    .desired_width(f32::INFINITY)
                    .desired_rows(4),
            );
        }
        caption(
            ui,
            tr("请移除凭据、个人信息和真实写入目标。保存后仍可编辑，确认冻结后才能复测。"),
        );
        ui.add_space(6.);
        let (save, back) = ui
            .horizontal(|ui| (primary(ui, tr("保存草稿")), link(ui, tr("取消"))))
            .inner;
        if save {
            let mut body = e.base.clone();
            body["name"] = json!(e.name);
            body["task"] = json!(e.task);
            body["rule"] = json!(e.rule);
            body["group"] = json!(lab::GROUPS[e.group]);
            if e.compare_task {
                ensure!(
                    !e.alternative.trim().is_empty(),
                    "{}",
                    tr("请填写改写稿或关闭 Prompt 对照")
                );
                body["candidateTask"] = json!(e.alternative);
            } else {
                body["candidateTask"] = V::Null;
            }
            let saved = ctx.call("save", body)?;
            let uid = text(&saved["case"]["uid"]).to_owned();
            let prompt = e.compare_task;
            if adding {
                self.status = ctx.call("status", json!({}))?;
                self.review = uid;
                self.approved = false;
                self.editor = None;
                self.error.clear();
                return Ok(());
            }
            self.reload(ctx, 1, tr("草稿已保存。核对并冻结后，即可加入复测。"))?;
            self.review = uid.clone();
            if prompt {
                self.prompt_case = uid;
            }
        } else if back {
            if adding {
                self.finish_adding(None);
            } else {
                self.switch(1)
            }
        }
        Ok(())
    }

    fn cases_view(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let n = list(&self.status["cases"]).len();
        let frozen = list(&self.status["cases"])
            .iter()
            .filter(|c| c["frozen"] == true)
            .count();
        let adding = self.adding_case();
        if adding {
            if link(ui, tr("返回计划")) {
                self.finish_adding(None);
                return Ok(());
            }
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.label(heading(ui, tr("验收用例"), 20.));
                caption(ui, msg!("{frozen} 个已冻结，{} 个草稿", frozen, n - frozen));
                if secondary(ui, tr("选择已有用例")) {
                    self.choose_cases()
                }
            });
        }
        if n == 0 {
            ui.add_space(56.);
            ui.vertical_centered(|ui| {
                ui.label(heading(ui, tr("从一次具体的任务开始"), 19.));
                caption(
                    ui,
                    tr("可以直接写下验收条件，也可以从会话复盘中选择一次技能记录。"),
                );
                if link(ui, tr("新建第一个用例")) {
                    self.fresh();
                }
            });
        }
        let mut selected = None;
        let focus = self.focus_case.take();
        for c in list(&self.status["cases"]) {
            let uid = text(&c["uid"]);
            if adding && self.review != uid {
                continue;
            }
            let frozen = c["frozen"] == true;
            if focus.as_deref() == Some(uid) {
                ui.scroll_to_cursor(Some(egui::Align::Min));
            }
            rule(ui);
            ui.horizontal_wrapped(|ui| {
                ui.label(heading(ui, text(&c["name"]), 16.));
                ui.colored_label(
                    if frozen { pal().accent } else { pal().muted },
                    if frozen {
                        tr("已冻结")
                    } else {
                        tr("草稿")
                    },
                );
                caption(ui, text(&c["group"]));
                if c["sid"].is_string() {
                    caption(ui, msg!("{} · 第 {} 轮", text(&c["agent"]), c["round"]));
                    if link(ui, tr("查看来源")) {
                        self.source = Some((
                            text(&c["sid"]).into(),
                            text(&ctx.item().unwrap()["slug"]).into(),
                            c["round"].as_i64().unwrap_or(1),
                        ));
                    }
                }
            });
            ui.columns(2, |cols| {
                caption(&mut cols[0], msg!("任务　{}", text(&c["task"])));
                caption(&mut cols[1], msg!("验收　{}", text(&c["rule"])));
            });
            if let Some(alt) = c["candidateTask"].as_str() {
                caption(ui, msg!("改写　{alt}", alt));
            }
            ui.horizontal_wrapped(|ui| {
                if frozen && link(ui, tr("复测此用例")) {
                    selected = Some(uid.to_owned())
                }
                if !frozen && self.review != uid && link(ui, tr("核对并冻结")) {
                    self.review = uid.into();
                    self.approved = false;
                }
                if link(
                    ui,
                    if frozen {
                        tr("复制并编辑")
                    } else {
                        tr("编辑草稿")
                    },
                ) {
                    self.editor = Some(Editor::from(c, frozen));
                    self.review.clear();
                    self.approved = false;
                }
            });
            if self.review == uid {
                let freeze = egui::Frame::new()
                    .fill(pal().soft)
                    .corner_radius(10)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.checkbox(&mut self.approved, tr("已确认输入脱敏，条件可独立验证"));
                            let clicked = ui
                                .add_enabled_ui(self.approved, |ui| primary(ui, tr("确认冻结")))
                                .inner;
                            if !adding && link(ui, tr("取消")) {
                                self.review.clear();
                            }
                            clicked
                        })
                        .inner
                    })
                    .inner;
                if freeze {
                    let resume = self.prompt_case == uid || !self.next_draft.is_empty();
                    let case_id = uid.to_string();
                    ctx.call(
                        "freeze",
                        json!({"uid":uid,"rev":c["rev"],"reviewed":self.approved}),
                    )?;
                    if adding {
                        self.status = ctx.call("status", json!({}))?;
                        self.finish_adding(Some(case_id));
                        return Ok(());
                    }
                    self.reload(ctx, 1, tr("用例已冻结，可以创建复测计划。"))?;
                    if resume {
                        self.begin(ctx.item()?, None);
                        self.select_case(&case_id);
                    }
                    return Ok(());
                }
            }
        }
        if let Some(uid) = selected {
            self.begin(ctx.item()?, None);
            self.select_case(&uid);
        }
        Ok(())
    }

    fn select_case(&mut self, uid: &str) {
        if let Some(setup) = &mut self.setup {
            setup.cases = vec![uid.into()];
            if setup.comparison != lab::VERSION
                && list(&self.status["cases"])
                    .iter()
                    .any(|c| c["uid"] == uid && c["candidateTask"].is_string())
            {
                setup.comparison = lab::PROMPT.into();
            }
        }
        self.prompt_case.clear();
    }

    fn begin(&mut self, skill: &V, retry: Option<V>) {
        let selected = retry
            .as_ref()
            .map(|v| list(&v["cases"]))
            .unwrap_or_else(|| list(&self.status["cases"]));
        let local = retry.as_ref().is_none_or(lab_agent::text_plan);
        let cases: Vec<_> = selected
            .iter()
            .filter(|c| retry.is_some() || c["frozen"] == true)
            .take(if retry.is_none() { 1 } else { 40 })
            .map(|c| text(&c["uid"]).to_owned())
            .collect();
        if cases.is_empty() {
            self.switch(1);
            self.message = tr("请先创建并冻结至少一个验收用例").into();
            return;
        }
        let previous = retry.unwrap_or_default();
        let workflow = previous["workflow"] == true;
        let runners = if local && !previous.is_null() && !workflow {
            list(&previous["agents"])
                .iter()
                .map(|a| text(a).to_owned())
                .collect()
        } else {
            self.agents
                .iter()
                .find(|a| a.kind != Kind::FreeHand)
                .map(|a| a.kind.name().to_owned())
                .into_iter()
                .collect()
        };
        let mut agents: Vec<&str> = vec![];
        for l in list(&skill["locations"]) {
            let a = text(&l["agent"]);
            if !matches!(a, "共享目录" | "草稿" | "源码库" | "自定义" | "") && !agents.contains(&a)
            {
                agents.push(a)
            }
        }
        self.switch(0);
        let version = !self.next_draft.is_empty() && previous.is_null();
        self.setup = Some(Setup {
            grouping: coverage::Grouping::from_plan(&previous),
            batch_limit: previous["batchLimit"]
                .as_u64()
                .and_then(|n| n.try_into().ok()),
            name: msg!("{}复测", text(&skill["slug"])),
            local,
            workflow,
            batch: previous["batch"] == true,
            question: if previous["question"] == "selection" {
                "selection"
            } else {
                "package"
            }
            .to_owned(),
            runners,
            cases,
            first: previous["agents"][0]
                .as_str()
                .or_else(|| agents.first().copied())
                .unwrap_or_default()
                .into(),
            second: previous["agents"][1]
                .as_str()
                .or_else(|| agents.get(1).copied())
                .unwrap_or_default()
                .into(),
            model: if local {
                String::new()
            } else {
                text(&previous["model"]).into()
            },
            environment: if local {
                String::new()
            } else {
                text(&previous["environment"]).into()
            },
            repeat: previous["repeat"].as_i64().unwrap_or(1),
            timeout: previous["timeout"].as_i64().unwrap_or(LOCAL_TIMEOUT),
            comparison: if version {
                lab::VERSION
            } else {
                lab::comparison(&previous)
            }
            .into(),
            candidate: if version {
                self.next_draft.clone()
            } else {
                text(&previous["candidateVersion"]).into()
            },
            initial_version: text(&skill["version"]).into(),
        });
    }
    fn setup_plan(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let s = self.setup.as_mut().unwrap();
        let skill = ctx.item()?;
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(ui, tr("创建复测计划"), 20.));
            caption(ui, msg!("技能版本  {}", short(&skill["version"])));
        });
        let pool = list(&self.status["cases"]);
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(ui, tr("执行方式"), 14.));
            for (local, workflow, label) in [
                (true, false, tr("本机 Agent")),
                (true, true, tr("FreeHand 普通模式")),
                (false, false, tr("外部实验 · JSON")),
            ] {
                if ui
                    .selectable_label(s.local == local && s.workflow == workflow, label)
                    .clicked()
                {
                    s.local = local;
                    s.workflow = workflow;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(ui, tr("对照内容"), 14.));
            for (mode, title) in [
                (
                    lab::SWITCH,
                    if s.local {
                        tr("无指令 / 提供指令")
                    } else {
                        tr("关闭 / 启用")
                    },
                ),
                (lab::VERSION, tr("旧版 / 草稿")),
                (lab::PROMPT, tr("原 Prompt / 改写稿")),
            ] {
                if ui
                    .selectable_value(&mut s.comparison, mode.into(), title)
                    .changed()
                    && mode == lab::PROMPT
                {
                    s.cases.retain(|id| {
                        pool.iter()
                            .any(|c| c["uid"] == *id && c["candidateTask"].is_string())
                    });
                }
            }
        });
        if s.comparison == lab::SWITCH && !s.local {
            ui.horizontal_wrapped(|ui| {
                ui.label(heading(ui, tr("验证问题"), 14.));
                ui.selectable_value(&mut s.question, "selection".into(), tr("自然选择"));
                ui.selectable_value(&mut s.question, "package".into(), tr("完整技能包"));
            });
            caption(
                ui,
                if s.question == "selection" {
                    tr("不点名技能。记录运行时能否发现、是否实际选择，再核对交付。")
                } else {
                    tr("在独立环境切换整个技能包，验证真实工具、脚本和依赖。")
                },
            );
        }
        let options = || {
            ctx.skills.iter().filter(|d| {
                d["slug"] == skill["slug"]
                    && d["version"] != skill["version"]
                    && !text(&d["version"]).is_empty()
                    && list(&d["locations"]).iter().any(|l| l["scope"] == "草稿")
            })
        };
        let mut candidate = None;
        if s.comparison == lab::VERSION {
            let found = options().find(|d| d["id"] == s.candidate || d["version"] == s.candidate);
            if let Some(d) = found {
                s.candidate = text(&d["id"]).into();
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("候选草稿"));
                egui::ComboBox::from_id_salt("lab-draft")
                    .width(250.)
                    .selected_text(
                        found
                            .map(draft_label)
                            .unwrap_or_else(|| tr("选择与旧版内容不同的草稿").into()),
                    )
                    .show_ui(ui, |ui| {
                        for d in options() {
                            ui.selectable_value(
                                &mut s.candidate,
                                text(&d["id"]).into(),
                                draft_label(d),
                            );
                        }
                    });
                caption(
                    ui,
                    if s.local {
                        tr("固定任务与验收，只替换技能指令文本。")
                    } else {
                        tr("固定输入与验收，仅更换技能包。")
                    },
                );
            });
            candidate = options().find(|d| d["id"] == s.candidate);
            s.grouping.mode(ui, s.workflow);
            if options().next().is_none() {
                caption(
                    ui,
                    tr("当前没有可对比的同名草稿，请从技能详情的「文件」编辑为草稿。"),
                );
            }
        } else if s.comparison == lab::PROMPT {
            caption(
                ui,
                tr("仅显示已冻结改写稿的用例。固定技能与验收条件，只更换任务输入。"),
            );
        }
        ui.add_space(5.);
        ui.spacing_mut().item_spacing.x = 26.;
        let frozen: Vec<_> = pool
            .iter()
            .filter(|c| {
                c["frozen"] == true
                    && (s.comparison != lab::PROMPT || c["candidateTask"].is_string())
            })
            .collect();
        let paired = s.comparison == lab::VERSION && !s.workflow && !s.grouping.explore;
        two_columns(ui, |col, index| {
            col.spacing_mut().item_spacing.x = 12.;
            if index == 0 {
                let left = col;
                field(left, tr("实验名称"), &mut s.name);
                left.add_space(6.);
                left.horizontal(|ui| {
                    ui.label(heading(ui, tr("已冻结的用例"), 15.));
                    caption(ui, msg!("已选 {} 个", s.cases.len()));
                });
                if frozen.is_empty() {
                    caption(left, tr("请先到用例库编辑任务，勾选添加改写稿并冻结。"));
                }
                if frozen.len() > 1 {
                    left.horizontal(|ui| {
                        if link(ui, tr("全选")) {
                            s.cases = frozen
                                .iter()
                                .take(40)
                                .map(|c| text(&c["uid"]).into())
                                .collect();
                        }
                        if link(ui, tr("清空")) {
                            s.cases.clear();
                        }
                    });
                }
                egui::ScrollArea::vertical()
                    .max_height(220.)
                    .id_salt("lab-selection")
                    .show(left, |ui| {
                        for c in &frozen {
                            let uid = text(&c["uid"]).to_string();
                            let mut picked = s.cases.contains(&uid);
                            ui.add_enabled_ui(picked || s.cases.len() < 40, |ui| {
                                if ui
                                    .checkbox(&mut picked, text(&c["name"]))
                                    .on_hover_text(text(&c["rule"]))
                                    .changed()
                                {
                                    if picked {
                                        s.cases.push(uid.clone())
                                    } else {
                                        s.cases.retain(|a| *a != uid)
                                    }
                                }
                                if picked && paired {
                                    ui.push_id(&uid, |ui| s.grouping.choice(ui, &uid));
                                }
                            });
                        }
                    });
                return;
            }
            let right = col;
            if s.local {
                s.local_options(right, &self.agents);
            } else {
                right.columns(2, |pair| {
                    field(&mut pair[0], "Agent 1", &mut s.first);
                    field(&mut pair[1], tr("Agent 2（可选）"), &mut s.second);
                });
                field(right, tr("固定模型与参数"), &mut s.model);
                field(right, tr("隔离环境、工具与预算约束"), &mut s.environment);
            }
            right.add_space(8.);
            right.horizontal_wrapped(|ui| {
                ui.label(tr("重复"));
                ui.add(
                    egui::DragValue::new(&mut s.repeat)
                        .range(1..=5)
                        .suffix(tr(" 次")),
                );
                ui.label(tr("单次超时"));
                ui.add(
                    egui::DragValue::new(&mut s.timeout)
                        .range(1..=3600)
                        .suffix(tr(" 秒")),
                );
            });
        });
        ui.add_space(10.);
        rule(ui);
        let sufficient = !paired || s.grouping.summary(ui, pool, &s.cases);
        if s.grouping.creating.is_some() {
            self.editor = Some(Editor {
                base: json!({}),
                ..Default::default()
            });
            self.review.clear();
            self.approved = false;
            self.error.clear();
            self.message.clear();
            return Ok(());
        }
        let estimate = s.request_plan(ui);
        let agents = s.selected_agents();
        let batch = s.local
            && (s.batch
                || s.workflow
                || s.cases.len() > 1
                || agents.len() > 1
                || s.repeat > 1
                || estimate.remaining > 0);
        let (model, environment) = if s.local {
            (lab_agent::MODEL, lab_agent::ENVIRONMENT)
        } else {
            (s.model.as_str(), s.environment.as_str())
        };
        let question = if s.workflow {
            "workflow"
        } else if s.comparison != lab::SWITCH {
            &s.comparison
        } else if s.local {
            "instruction"
        } else {
            &s.question
        };
        if s.local {
            caption(
                ui,
                msg!(
                    "串行执行，单次限时 {} 秒。{}保存计划后可核对输入，确认前不会发送。",
                    s.timeout,
                    if batch { tr("出错即暂停。") } else { "" }
                ),
            );
        } else {
            caption(
                ui,
                tr("保存前会核对本机包指纹。到待完成列表导出 JSON，在独立环境执行。"),
            );
        }
        let ready = sufficient
            && !s.cases.is_empty()
            && !agents.is_empty()
            && (!s.local
                || agents
                    .iter()
                    .all(|name| self.agents.iter().any(|a| a.kind.name() == *name)))
            && (s.comparison != lab::VERSION || candidate.is_some());
        let (save, back) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled_ui(ready, |ui| {
                        primary(
                            ui,
                            if s.local {
                                tr("保存并预览输入")
                            } else {
                                tr("核验并保存计划")
                            },
                        )
                    })
                    .inner,
                    link(ui, tr("取消")),
                )
            })
            .inner;
        if save {
            ensure!(
                skill["version"] == s.initial_version,
                "{}",
                tr("原版本在编辑期间发生变化，请重新建立计划")
            );
            let mut body = json!({
                "name": s.name, "version": skill["version"], "agents": agents, "cases": s.cases,
                "comparison": s.comparison, "candidateId": candidate.map(|c| &c["id"]),
                "candidateVersion": candidate.map(|c| &c["version"]),
                "environment": environment, "model": model, "repeat": s.repeat, "timeout": s.timeout,
                "batch":batch, "workflow":s.workflow, "question":question
            });
            if paired {
                body["caseRoles"] = json!(s.grouping.roles);
            }
            if batch && s.batch_limit.is_some() {
                body["batchLimit"] = json!(estimate.now);
            }
            let plan = ctx.call("plan", body)?;
            self.next_draft.clear();
            if s.local {
                self.reload(ctx, 2, tr("已保存实验计划，尚未发送。"))?;
                return self.preview_local(ctx, &plan["plan"]);
            }
            self.reload(
                ctx,
                2,
                tr("计划已保存。请导出 JSON，按文件说明在独立环境中执行。"),
            )?;
        } else if back {
            self.switch(0)
        }
        Ok(())
    }

    fn history(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let done = self.tab == 3;
        ui.label(heading(
            ui,
            if done {
                tr("已保存报告")
            } else {
                tr("待完成的实验")
            },
            20.,
        ));
        caption(
            ui,
            if done {
                tr("报告保留逐条验收依据，不同计划分开显示。")
            } else {
                tr("批量实验保留已完成项，续跑只发送尚未执行的请求。外部实验按计划导入 JSON。")
            },
        );
        let plans: Vec<_> = list(&self.status["plans"])
            .iter()
            .filter(|p| p["done"] == done)
            .collect();
        if plans.is_empty() {
            ui.add_space(48.);
            ui.vertical_centered(|ui| {
                ui.label(heading(
                    ui,
                    if done {
                        tr("还没有保存的报告")
                    } else {
                        tr("没有待完成的计划")
                    },
                    19.,
                ));
                caption(
                    ui,
                    if done {
                        tr("核对两组结果并确认保存后，报告会出现在这里。")
                    } else {
                        tr("先从一个冻结用例新建配对实验。")
                    },
                );
            });
            if ui
                .vertical_centered(|ui| link(ui, tr("前往配对实验")))
                .inner
            {
                self.switch(0);
            }
            return Ok(());
        }
        if !done {
            caption(
                ui,
                tr("导出的计划包含完整题面和验收规则，请只交给可信的实验执行者。"),
            );
        }
        for p in plans {
            ui.separator();
            let uid = text(&p["uid"]);
            ui.label(heading(ui, text(&p["name"]), 16.));
            ui.weak(msg!(
                "{} · {} · {} 例 × {} 次 · {} · {}",
                list(&p["agents"])
                    .iter()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join("、"),
                text(&p["model"]),
                p["count"],
                p["repeat"],
                short(&p["version"]),
                lab::arms(p).join(" / ")
            ));
            if done {
                if secondary(ui, tr("查看报告")) {
                    self.report = ctx.call("report", json!({"uid":uid}))?;
                    self.switch(0);
                    return Ok(());
                }
            } else {
                let local = lab_agent::text_plan(p);
                if local && p["batch"] != true && p["recipe"] != lab_agent::RECIPE {
                    caption(
                        ui,
                        tr("旧计划未记录输入构造规则。可只读导出原计划，或按当前版本另建。"),
                    );
                    if secondary(ui, tr("按当前版本另建计划")) {
                        let plan = ctx.call("export", json!({"uid":uid}))?;
                        self.begin(ctx.item()?, Some(plan["plan"].clone()));
                        return Ok(());
                    }
                }
                let (run, save, load) = ui
                    .horizontal_wrapped(|ui| {
                        (
                            if p["batch"] == true {
                                primary(ui, tr("查看队列 / 续跑"))
                            } else {
                                local
                                    && p["recipe"] == lab_agent::RECIPE
                                    && primary(ui, tr("预览并运行"))
                            },
                            secondary(ui, tr("导出计划")),
                            if p["batch"] == true {
                                false
                            } else if local {
                                p["recipe"] == lab_agent::RECIPE && link(ui, tr("导入结果"))
                            } else {
                                primary(ui, tr("导入结果"))
                            },
                        )
                    })
                    .inner;
                if run {
                    let plan = p.clone();
                    return self.preview_local(ctx, &plan);
                }
                if save {
                    let data = ctx.call("export", json!({"uid":uid}))?;
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name(format!("myskills-{uid}.json"))
                        .save_file()
                    {
                        let mut file = File::create_new(path)
                            .context(tr("请选择新的文件名，避免覆盖已有文件"))?;
                        file.write_all(&serde_json::to_vec_pretty(&data)?)?;
                        self.error.clear();
                        self.message = tr("已导出计划").into();
                    }
                }
                if load
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JSON", &["json"])
                        .pick_file()
                {
                    let meta = std::fs::symlink_metadata(&path)?;
                    ensure!(
                        meta.is_file() && meta.len() <= 6 * 1024 * 1024,
                        "{}",
                        tr("请选择不超过 6 MB 的 JSON 文件")
                    );
                    let input: V = serde_json::from_reader(File::open(path)?)
                        .context(tr("无法解析 JSON 文件"))?;
                    self.report = ctx.call("import", json!({"uid":uid,"data":input}))?;
                    self.incoming = input;
                    self.error.clear();
                    self.message.clear();
                    return Ok(());
                }
            }
        }
        Ok(())
    }
}

fn draft_label(d: &V) -> String {
    format!(
        "{}   ·   {}",
        short(&d["version"]),
        text(&d["id"]).chars().take(6).collect::<String>()
    )
}

fn grade(pair: &V) -> usize {
    if pair["issue"] != "" {
        return 5;
    }
    match (
        pair["off"]["outcome"] == "pass",
        pair["on"]["outcome"] == "pass",
    ) {
        (false, true) => 1,
        (true, false) => 2,
        (true, true) => 3,
        _ => 4,
    }
}
fn outcome(v: &V) -> &str {
    match text(&v["outcome"]) {
        "pass" => tr("通过"),
        "fail" => tr("未通过"),
        "timeout" => tr("超时"),
        "environment_error" => tr("环境异常"),
        "cancelled" => tr("取消"),
        _ => tr("未知"),
    }
}
fn comparison_chart(ui: &mut Ui, report: &V) {
    use egui::{Align2, FontId, Rect, Stroke, pos2, vec2};
    let scores = list(&report["scores"]);
    let (frame, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), 76. + scores.len() as f32 * 85.),
        egui::Sense::hover(),
    );
    let painter = ui.painter_at(frame);
    let normal = FontId::proportional(14.);
    let small = FontId::proportional(12.5);
    let med = egui::FontFamily::Name("medium".into());
    let larger = if ui.fonts(|f| f.families().contains(&med)) {
        FontId::new(16., med)
    } else {
        FontId::proportional(16.)
    };
    let y = frame.top() + 29.;
    let compact = frame.width() < 650.;
    let x0 = frame.left() + if compact { 138. } else { 183. };
    let x1 = frame.right() - if compact { 156. } else { 223. };
    let delta_left = frame.right() - if compact { 78. } else { 110. };
    let title = |x, label| {
        painter.text(
            pos2(x, y),
            Align2::LEFT_CENTER,
            label,
            normal.clone(),
            pal().muted,
        );
    };
    title(frame.left() + 10., "Agent");
    title(delta_left, tr("通过率变化"));
    let ticks = if x1 - x0 < 200. { 2 } else { 4 };
    for n in 0..=ticks {
        let x = egui::lerp(x0..=x1, n as f32 / ticks as f32);
        painter.text(
            pos2(x, y),
            Align2::CENTER_CENTER,
            format!("{}%", n * 100 / ticks),
            small.clone(),
            pal().muted,
        );
        painter.vline(
            x,
            (y + 19.)..=(frame.bottom() - 10.),
            Stroke::new(1_f32, pal().line),
        );
    }
    for (i, s) in scores.iter().enumerate() {
        let cy = y + 61. + i as f32 * 85.;
        let row = Rect::from_min_max(pos2(frame.left(), cy - 42.), pos2(frame.right(), cy + 42.));
        if ui.rect_contains_pointer(row) {
            painter.rect_filled(row, 7, pal().soft);
        }
        let name = painter.layout_no_wrap(text(&s["agent"]).to_owned(), larger.clone(), pal().text);
        painter
            .with_clip_rect(
                row.intersect(ui.clip_rect())
                    .intersect(Rect::from_min_max(row.min, pos2(x0 - 15., row.bottom()))),
            )
            .galley(pos2(row.left() + 10., cy - 20.), name, pal().text);
        painter.text(
            pos2(row.left() + 10., cy + 13.),
            Align2::LEFT_CENTER,
            msg!("{} 例 · {} 对有效", s["cases"], s["valid"]),
            small.clone(),
            pal().muted,
        );
        for (key, dy, tint) in [
            ("off", -13., pal().blend(pal().accent, 0.43)),
            ("on", 13., pal().accent),
        ] {
            let yy = cy + dy;
            let track = Rect::from_min_max(pos2(x0, yy - 6.), pos2(x1, yy + 6.));
            painter.rect_filled(track, 4, pal().soft);
            if let Some(rate) = s[key].as_f64()
                && rate > 0.
            {
                let mut bar = track;
                bar.max.x = egui::lerp(x0..=x1, rate as f32);
                painter.rect_filled(bar, 4, tint);
            }
            painter.text(
                pos2(x1 + 14., yy),
                Align2::LEFT_CENTER,
                pct(&s[key]),
                normal.clone(),
                if key == "on" {
                    pal().accent
                } else {
                    pal().muted
                },
            );
        }
        let (delta, color) = if let (Some(a), Some(b)) = (s["off"].as_f64(), s["on"].as_f64()) {
            (
                format!("{:+.1}", (b - a) * 100.),
                if b < a { pal().bad } else { pal().accent },
            )
        } else {
            ("—".into(), pal().muted)
        };
        painter.text(
            pos2(delta_left, cy - 10.),
            Align2::LEFT_CENTER,
            delta,
            larger.clone(),
            color,
        );
        painter.text(
            pos2(delta_left, cy + 13.),
            Align2::LEFT_CENTER,
            tr("个百分点"),
            small.clone(),
            pal().muted,
        );
    }
}
fn show_report<'a>(
    ui: &mut Ui,
    report: &'a V,
    agent: &mut usize,
    filter: &mut usize,
    allow_feedback: bool,
    mut inspect: Option<(&Workspace, &mut Option<report::Inspect>)>,
) -> Option<&'a V> {
    let mut picked = None;
    let plan = &report["plan"];
    let [a, b] = lab::arms(plan);
    if plan["workflow"] == true {
        batch::workflow_report(ui, report);
        return None;
    }
    let scores = list(&report["scores"]);
    if scores.is_empty() {
        caption(ui, tr("没有可对比的结果。"));
        return None;
    }
    ui.add_space(7.);
    ui.label(heading(ui, text(&plan["name"]), 20.));
    caption(
        ui,
        msg!(
            "{}  ·  {}  ·  每例 {} 次  ·  超时 {} 秒  ·  版本 {}",
            text(&plan["model"]),
            text(&plan["environment"]),
            plan["repeat"],
            plan["timeout"],
            if lab::comparison(plan) == lab::VERSION {
                format!(
                    "{} → {}",
                    short(&plan["version"]),
                    short(&plan["candidateVersion"])
                )
            } else {
                short(&plan["version"])
            }
        ),
    );
    ui.add_space(4.);
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(ui, tr("各端通过率"), 17.));
        ui.add_space(20.);
        for (title, color) in [(a, pal().blend(pal().accent, 0.43)), (b, pal().accent)] {
            let (r, _) = ui.allocate_exact_size(egui::vec2(15., 9.), egui::Sense::hover());
            ui.painter().rect_filled(r, 3, color);
            caption(ui, title);
        }
    });
    comparison_chart(ui, report);
    caption(
        ui,
        tr(
            "只比较各端共同有效的配对，先分别平均同一用例的多次结果，再对各用例等权汇总。小样本仅供复查。",
        ),
    );
    ui.add_space(5.);
    rule(ui);
    *agent = (*agent).min(scores.len() - 1);
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(ui, tr("逐例核对"), 17.));
        for (i, s) in scores.iter().enumerate() {
            if ui.selectable_value(agent, i, text(&s["agent"])).clicked() {
                *filter = 0
            }
        }
    });
    let score = &scores[*agent];
    let selected: Vec<_> = list(&report["pairs"])
        .iter()
        .filter(|pair| pair["agent"] == score["agent"])
        .collect();
    let mut counts = [0; 6];
    for pair in &selected {
        counts[0] += 1;
        counts[grade(pair)] += 1;
    }
    const GRADES: [&str; 6] = ["全部", "改善", "退步", "均通过", "均未通过", "已排除"];
    ui.horizontal_wrapped(|ui| {
        for (k, label) in GRADES.map(tr).iter().enumerate() {
            ui.selectable_value(filter, k, format!("{label}  {}", counts[k]));
        }
    });
    report::paired_metrics(ui, plan, score);
    if counts[*filter] == 0 {
        caption(ui, tr("当前分组没有记录。"))
    }
    for (i, pair) in selected
        .iter()
        .enumerate()
        .filter(|(_, p)| *filter == 0 || *filter == grade(p))
    {
        let case = list(&plan["cases"])
            .iter()
            .find(|c| c["uid"] == pair["case"]);
        let name = case.map(|c| text(&c["name"])).unwrap_or_default();
        let g = grade(pair);
        let tint = if g == 1 {
            pal().accent
        } else if g == 2 {
            pal().bad
        } else {
            pal().text
        };
        let title = msg!(
            "{}　{}  ·  第 {} 次　　 {a} {}　→　{b} {}",
            tr(GRADES[g]),
            name,
            pair["repeat"],
            a,
            outcome(&pair["off"]),
            b,
            outcome(&pair["on"])
        );
        ui.push_id((&plan["uid"], *agent, i), |ui| {
            egui::CollapsingHeader::new(RichText::new(title).color(tint).size(15.)).show(
                ui,
                |ui| {
                    if g == 5 {
                        ui.colored_label(pal().bad, text(&pair["issue"]));
                    }
                    if let Some(c) = case {
                        ui.label(msg!("任务　{}", text(&c["task"])));
                        if let Some(alt) = c["candidateTask"].as_str() {
                            ui.label(msg!("改写　{alt}", alt));
                        }
                        ui.label(msg!("验收　{}", text(&c["rule"])));
                    }
                    two_columns(ui, |col, i| {
                        let (key, label) = [("off", a), ("on", b)][i];
                        let row = &pair[key];
                        let loaded = match row["injected"].as_bool() {
                            Some(true) => tr("已提供指令"),
                            Some(false) => tr("无技能指令"),
                            None => match row["loaded"].as_bool() {
                                Some(true) => tr("已加载"),
                                Some(false) => tr("未加载"),
                                None => tr("加载状态未知"),
                            },
                        };
                        let title = if label == loaded {
                            format!("{} · {}", label, outcome(row))
                        } else {
                            format!("{} · {} · {}", label, outcome(row), loaded)
                        };
                        col.label(heading(col, title, 14.));
                        caption(col, text(&row["evidence"]));
                        report::record_details(col, row);
                        if row["input"]["sha256"].is_string() {
                            caption(
                                col,
                                msg!(
                                    "输入 {} · {} 字节",
                                    short(&row["input"]["sha256"]),
                                    row["input"]["bytes"]
                                ),
                            );
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if allow_feedback && g != 5 && secondary(ui, tr("用此例继续优化")) {
                            picked = Some(*pair);
                        }
                        if let Some((ctx, target)) = &mut inspect
                            && let Some(c) = case
                            && link(ui, tr("查看输入差异"))
                        {
                            **target = Some(report::inputs(ctx, plan, c, pair));
                        }
                    });
                },
            );
        });
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn views_fit_desktop_and_narrow_workspace() {
        let dir = tempfile::tempdir().unwrap();
        let skill = json!({"id":"demo","slug":"sample","name":"sample","locations":[{"agent":"Codex"},{"agent":"FreeHand"}]});
        let case = json!({"name":"Copy rows","group":"自然请求","task":"Copy 12 rows","rule":"Verify 12 rows","uid":"one","frozen":true});
        let draft = json!({"id":"draft","slug":"sample","version":"c6eae049a871","locations":[{"scope":"草稿"}]});
        let plan = json!({"name":"Row check","model":"same","cases":[case],"repeat":1,"timeout":30,"environment":"isolated","uid":"p"});
        let report = json!({"plan":plan,"scores":[
            {"agent":"Codex","off":0.6,"on":0.8,"cases":10,"valid":10},
            {"agent":"FreeHand","off":0.7,"on":0.6,"cases":10,"valid":10}],
            "pairs":[{"case":"one","agent":"Codex","repeat":1,"issue":"","off":{"outcome":"fail"},"on":{"outcome":"pass"}}]});
        for width in [870., 1350.] {
            for page in [
                "start",
                "cases",
                "edit",
                "setup",
                "report",
                "picker",
                "history",
                "prompt",
                "versions",
                "version-report",
            ] {
                let ctx = egui::Context::default();
                let mut view = LabUi {
                    id: "demo".into(),
                    status: json!({"cases":[case],"plans":[]}),
                    ..Default::default()
                };
                match page {
                    "start" => view.status["cases"] = json!([]),
                    "cases" => view.switch(1),
                    "edit" => view.fresh(),
                    "setup" => view.begin(&skill, None),
                    "prompt" => view.compare_prompt("demo", "Copy rows", "Copy all rows"),
                    "versions" => {
                        view.next_draft = "draft".into();
                        view.begin(&skill, None);
                    }
                    "version-report" => {
                        view.report = report.clone();
                        view.report["plan"]["comparison"] = json!(lab::VERSION);
                        view.report["plan"]["skill"] = json!("sample");
                        view.report["plan"]["candidateVersion"] = draft["version"].clone();
                    }
                    "report" => view.report = report.clone(),
                    "picker" => view.choose_cases(),
                    _ => view.switch(3),
                }
                let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, 630.));
                let output = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                view.show(ui, dir.path(), &[skill.clone(), draft.clone()], "demo");
                            });
                    },
                );
                assert!(view.error.is_empty(), "{page}: {}", view.error);
                let mut seen = 0;
                let mut tabs = [f32::NAN; 4];
                for s in output.shapes {
                    if let egui::Shape::Text(t) = s.shape
                        && !t.galley.text().trim().is_empty()
                    {
                        seen += 1;
                        let rect = t.visual_bounding_rect();
                        if let Some(i) = ["实验报告", "用例  1", "待完成", "历史"]
                            .iter()
                            .position(|name| *name == t.galley.text())
                        {
                            tabs[i] = rect.left();
                        }
                        assert!(
                            rect.right() <= width + 2.,
                            "{page} {width}: {:?} {rect:?}",
                            t.galley.text()
                        );
                    }
                }
                if page == "report" {
                    assert!(
                        tabs.windows(2).all(|pair| pair[0] < pair[1]),
                        "Wrong navigation order at {width}: {tabs:?}"
                    );
                }
                assert!(seen > 5, "{page} should have visible labels");
            }
        }
    }
}
