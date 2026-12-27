//! Native backup workspace; network and Git only run on a worker thread.
use crate::i18n::{msg, tr};
use crate::{palette::pal, repository};
mod merge;
mod move_plan;
mod portable;
mod progress;
mod targets;
use eframe::egui::{self, Align2, FontFamily, FontId, RichText, Shape, Stroke, vec2};
pub use move_plan::MigrationAction;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::mpsc::{self, Receiver},
};

fn title(ui: &egui::Ui, label: &str, size: f32) -> RichText {
    let medium = FontFamily::Name("medium".into());
    let text = RichText::new(label).color(pal().text).size(size);
    if ui.fonts(|f| f.families().contains(&medium)) {
        text.family(medium)
    } else {
        text.strong()
    }
}
fn hint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(pal().muted).size(13.));
}

// Draw the three storage locations at the current UI scale. No icon font required.
fn transfer_diagram(ui: &mut egui::Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 94.), egui::Sense::hover());
    let p = ui.painter();
    let step = (r.width() - 54.) / 2.;
    let line = Stroke::new(1.65_f32, pal().accent);
    for (i, label) in [tr("本机技能"), tr("Git 仓库"), tr("独立草稿")]
        .iter()
        .enumerate()
    {
        let c = r.left_top() + vec2(27. + i as f32 * step, 31.);
        let pt = |x: f32, y: f32| c + vec2(x, y);
        if i < 2 {
            p.line_segment(
                [pt(30., 0.), pt(step - 30., 0.)],
                Stroke::new(1_f32, pal().stroke),
            );
            p.add(Shape::line(
                vec![pt(step - 35., -4.), pt(step - 30., 0.), pt(step - 35., 4.)],
                Stroke::new(1.4_f32, pal().muted),
            ));
        }
        let rect = egui::Rect::from_center_size(c, vec2(48., 48.));
        p.rect_filled(rect, 13., if i == 1 { pal().accent } else { pal().panel });
        if i != 1 {
            p.rect_stroke(
                rect,
                13.,
                Stroke::new(1_f32, pal().line),
                egui::StrokeKind::Inside,
            );
        }
        match i {
            0 => {
                for y in [-4., 0., 4.] {
                    p.add(Shape::line(
                        vec![pt(-10., y), pt(0., y + 5.), pt(10., y)],
                        line,
                    ));
                }
                p.add(Shape::line(
                    vec![pt(-10., -4.), pt(0., -9.), pt(10., -4.)],
                    line,
                ));
            }
            1 => {
                let stroke = Stroke::new(1.65_f32, pal().on);
                p.add(Shape::line(
                    vec![
                        pt(-5., 6.),
                        pt(-8., 5.),
                        pt(-10., 2.),
                        pt(-9., -1.),
                        pt(-7., -3.),
                        pt(-5., -3.),
                        pt(-3., -6.),
                        pt(0., -8.),
                        pt(4., -7.),
                        pt(6., -5.),
                        pt(7., -2.),
                        pt(9., 0.),
                        pt(10., 3.),
                        pt(8., 5.),
                        pt(6., 6.),
                        pt(-5., 6.),
                    ],
                    stroke,
                ));
                p.line_segment([pt(0., 3.), pt(0., -3.)], stroke);
                p.add(Shape::line(
                    vec![pt(-3., 0.), pt(0., -3.), pt(3., 0.)],
                    stroke,
                ));
            }
            _ => {
                p.add(Shape::line(
                    vec![
                        pt(-9., 8.),
                        pt(-8., 4.),
                        pt(5., -9.),
                        pt(9., -5.),
                        pt(-4., 8.),
                        pt(-9., 8.),
                    ],
                    line,
                ));
                p.line_segment([pt(2., -6.), pt(6., -2.)], line);
                p.line_segment([pt(-9., 8.), pt(9., 8.)], line);
            }
        }
        p.text(
            pt(0., 43.),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(14.),
            pal().text,
        );
    }
}
fn guide(ui: &mut egui::Ui) {
    let margin = if ui.available_width() < 420. { 22 } else { 36 };
    egui::Frame::new()
        .fill(pal().soft)
        .corner_radius(16)
        .inner_margin(margin)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(12., 7.);
            transfer_diagram(ui);
            ui.add_space(4.);
            ui.separator();
            for (i, (action, explanation)) in [
                (
                    tr("选择备份范围"),
                    tr("只选个人技能、共享技能或草稿，可逐项核对版本。"),
                ),
                (
                    tr("遇到冲突先暂停"),
                    tr("同步前查看差异，冲突项默认跳过，保留两端内容。"),
                ),
                (
                    tr("从历史恢复"),
                    tr("从任一备份中取回技能，先存为独立草稿，再决定是否部署。"),
                ),
            ]
            .into_iter()
            .enumerate()
            {
                ui.add_space(if i == 0 { 17. } else { 23. });
                ui.horizontal_top(|ui| {
                    ui.label(
                        RichText::new(format!("0{}", i + 1))
                            .size(13.)
                            .monospace()
                            .color(pal().accent),
                    );
                    ui.vertical(|ui| {
                        ui.label(title(ui, action, 15.));
                        hint(ui, explanation);
                    });
                });
            }
        });
}

fn segment(ui: &mut egui::Ui, labels: [&str; 2], selected: &mut bool) -> bool {
    let before = *selected;
    egui::Frame::new()
        .fill(pal().soft)
        .corner_radius(10)
        .inner_margin(4)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                let w = (ui.available_width() - 4.) * 0.5;
                for (index, label) in labels.into_iter().enumerate() {
                    let value = index == 1;
                    let active = *selected == value;
                    let color = if active { pal().text } else { pal().muted };
                    let (fill, stroke) = if active {
                        (pal().panel, Stroke::new(1_f32, pal().line))
                    } else {
                        (pal().soft, Stroke::NONE)
                    };
                    if ui
                        .add_sized(
                            vec2(w, 34.),
                            egui::Button::new(title(ui, label, 13.).color(color))
                                .fill(fill)
                                .stroke(stroke)
                                .corner_radius(7),
                        )
                        .clicked()
                    {
                        *selected = value
                    }
                }
            });
        });
    *selected != before
}

fn repository_url(raw: &str, lab: bool, gitlab_host: &str) -> String {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with("https://") || raw.starts_with("git@") {
        return raw.into();
    }
    let host = if !lab {
        "github.com"
    } else if gitlab_host.trim().is_empty() {
        "gitlab.com"
    } else {
        gitlab_host.trim()
    };
    format!("https://{host}/{raw}")
}

fn toggle_choice(repo: &str, rows: &[Value], selected: &Value) -> Value {
    let mut prefer = BTreeMap::new();
    for row in rows {
        if (row["state"] == "已选本机版本") != (row["id"] == selected["id"]) {
            prefer.insert(
                field(row, "id"),
                [field(row, "local"), field(row, "remote")],
            );
        }
    }
    let ids = rows.iter().map(|r| field(r, "id")).collect::<Vec<_>>();
    json!({"repo":repo,"ids":ids,"preferLocal":prefer})
}
fn button(ui: &mut egui::Ui, label: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(label).color(pal().on))
            .fill(pal().accent)
            .min_size(egui::vec2(85., 36.)),
    )
    .clicked()
}
fn field<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or_default()
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn short(v: &Value) -> &str {
    v.as_str().and_then(|s| s.get(..8)).unwrap_or("—")
}
fn coverage_label(report: &Value) -> String {
    match field(report, "status") {
        "complete" => tr("完整备份").into(),
        "partial" => msg!("部分备份 · 排除 {} 项", report["excluded"]),
        "unavailable" => tr("本次不可恢复").into(),
        _ => tr("完整性未知").into(),
    }
}

fn coverage_details(report: &Value) -> String {
    use repository::coverage::{EFFECTS, REASONS};
    let mut details = Vec::new();
    for (code, label) in REASONS {
        if let Some(n) = report["reasons"][*code].as_u64() {
            details.push(msg!("{label} {n} 项", tr(label), n));
        }
    }
    for (code, label) in EFFECTS {
        if report["effects"][*code].is_u64() {
            details.push(tr(label).to_owned());
        }
    }
    if report["status"] == "unknown" {
        details.push(tr("旧清单或排除记录无法核实，仅可核对已收录文件").into());
    }
    details.join(" · ")
}

fn show_coverage(ui: &mut egui::Ui, scope: &str, report: &Value) {
    let color = match field(report, "status") {
        "complete" => pal().accent,
        "unavailable" => pal().bad,
        _ => pal().warn,
    };
    ui.colored_label(color, format!("{scope} · {}", coverage_label(report)));
    let details = coverage_details(report);
    if !details.is_empty() {
        hint(ui, &details);
    }
}

fn coverage_summary(reports: &Value) -> String {
    let Some(map) = reports.as_object() else {
        return tr("完整性未知").into();
    };
    let full = map.values().filter(|v| v["status"] == "complete").count();
    let partial = map.values().filter(|v| v["status"] == "partial").count();
    let unknown = map.len() - full - partial;
    let mut pieces = vec![msg!("完整 {full} 项", full)];
    if partial > 0 {
        pieces.push(msg!("部分备份 {partial} 项", partial));
    }
    if unknown > 0 {
        pieces.push(msg!("待核实 {unknown} 项", unknown));
    }
    pieces.join(" · ")
}

fn local_time(timestamp: &str) -> String {
    chrono::DateTime::parse_from_rfc3339(timestamp)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|_| tr("尚未确认").to_owned())
}
fn edit(ui: &mut egui::Ui, title: &str, s: &mut String, hint: &str) {
    ui.label(RichText::new(title).color(pal().text).size(14.));
    ui.add(
        egui::TextEdit::singleline(s)
            .hint_text(hint)
            .margin(egui::Margin::symmetric(10, 10))
            .desired_width((ui.available_width() - 20.).max(80.)),
    );
}
fn name(s: &Value) -> &str {
    s["alias"]
        .as_str()
        .filter(|s| !s.is_empty())
        .unwrap_or(field(s, "name"))
}
#[derive(Default)]
pub struct BackupUi {
    schedule_requested: bool,
    restricted: bool,
    progress: Option<progress::Board>,
    planner: Option<move_plan::Planner>,
    planned: Option<BTreeSet<String>>,
    merge: Option<merge::Review>,
    target_inspection: targets::Inspector,
    retrieved: Option<targets::Retrieved>,
    migration_action: Option<MigrationAction>,
    metadata: bool,
    review: portable::Review,
    inbox: Option<Receiver<Result<Value, String>>>,
    pending: &'static str,
    loaded: bool,
    repos: Vec<Value>,
    repo: String,
    tab: usize,
    message: String,
    error: String,
    create: bool,
    lab: bool,
    gitlab_host: String,
    login: String,
    url: String,
    new_name: String,
    path: String,
    branch: String,
    scope: BTreeMap<String, String>,
    mode: usize,
    query: String,
    category: Option<String>,
    staged: Option<BTreeMap<String, Source>>,
    confirm: bool,
    preview: Value,
    history: Value,
    restore: Value,
    keys: BTreeSet<String>,
    all: bool,
    disconnect: bool,
    focused: Option<String>,
}
impl BackupUi {
    pub fn bind_store(&mut self, store: &crate::store::Store) {
        let switching = self.target_inspection.store.is_some();
        if self.target_inspection.bind(store) && switching {
            self.reset_migration(self.restricted);
        }
    }
    pub fn set_restricted(&mut self, restricted: bool) {
        if restricted != self.restricted {
            self.reset_migration(restricted);
        }
    }
    fn reset_migration(&mut self, restricted: bool) {
        let store = self.target_inspection.store.take();
        *self = Self {
            restricted,
            ..Default::default()
        };
        self.target_inspection.store = store;
    }
    pub fn take_migration_action(&mut self) -> Option<MigrationAction> {
        self.migration_action.take()
    }
    pub fn take_schedule(&mut self) -> bool {
        std::mem::take(&mut self.schedule_requested)
    }
    fn run(
        &mut self,
        ctx: &egui::Context,
        action: &'static str,
        body: Value,
        data: &Path,
        skills: &[Value],
    ) {
        if self.inbox.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let ctx = ctx.clone();
        self.pending = action;
        self.merge = None;
        self.inbox = Some(rx);
        if matches!(
            action,
            "preview" | "apply" | "restorePreview" | "restore" | "mergePreview" | "mergeDraft"
        ) {
            self.target_inspection.clear();
            self.review = portable::Review::default();
            self.confirm = false;
        }
        if matches!(action, "preview" | "apply" | "mergeDraft") {
            self.preview = Value::Null;
        }
        self.error.clear();
        if action != "status" {
            self.message.clear()
        }
        let data = data.to_owned();
        let skills = if matches!(
            action,
            "preview" | "configure" | "apply" | "mergePreview" | "mergeDraft"
        ) {
            skills.to_vec()
        } else {
            vec![]
        };
        std::thread::spawn(move || {
            let result =
                repository::handle(action, &body, &data, &skills).map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }
    fn reset(&mut self) {
        self.planner = None;
        self.planned = None;
        self.merge = None;
        self.target_inspection.clear();
        if self.retrieved.as_ref().is_some_and(|r| r.repo != self.repo) {
            self.retrieved = None;
        }
        self.confirm = false;
        self.disconnect = false;
        self.review = portable::Review::default();
        self.metadata = false;
        self.history = Value::Null;
        self.preview = Value::Null;
        self.restore = Value::Null;
        self.keys.clear();
        self.scope.clear();
        self.query.clear();
        self.category = None;
        self.staged = None;
        if let Some(r) = self.repos.iter().find(|r| r["id"] == self.repo) {
            self.metadata = r["metadata"] == true;
            self.mode = match field(r, "mode") {
                "sync" => 1,
                "pull" => 2,
                _ => 0,
            };
            for s in list(&r["scope"]) {
                self.scope
                    .insert(field(s, "id").into(), field(s, "path").into());
            }
        }
    }
    fn poll(&mut self, selected: Option<&str>) -> bool {
        let Some(rx) = &self.inbox else { return false };
        let result = match rx.try_recv() {
            Ok(v) => v,
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err(tr("仓库任务中断，请先核对远端状态").into()),
        };
        self.inbox = None;
        if self.pending == "discard-preview" {
            return false;
        }
        let v = match result {
            Ok(v) => v,
            Err(e) => {
                self.error = e;
                self.loaded = true;
                return false;
            }
        };
        match self.pending {
            "status" => {
                self.loaded = true;
                self.repos = list(&v["repos"]).to_vec();
                if !self.repos.iter().any(|r| r["id"] == self.repo) {
                    self.repo = self
                        .repos
                        .iter()
                        .find(|r| {
                            list(&r["scope"])
                                .iter()
                                .any(|s| Some(field(s, "id")) == selected)
                        })
                        .or(self.repos.first())
                        .map(|r| field(r, "id").to_owned())
                        .unwrap_or_default();
                }
                self.reset();
            }
            "identity" => self.login = field(&v, "login").to_owned(),
            "connect" | "create" | "configure" => {
                self.repo = field(&v["repo"], "id").to_owned();
                self.message = if self.pending == "configure" {
                    tr("范围已保存，未改动远端")
                } else {
                    tr("已连接，请选择备份范围。尚未上传内容")
                }
                .into();
                self.tab = if self.pending == "configure" { 0 } else { 2 };
                self.login.clear();
                self.loaded = false;
            }
            "disconnect" => {
                self.loaded = false;
                self.tab = 0;
                self.message = tr("已断开连接，远端和本机技能保持不变").into()
            }
            "history" => {
                self.history = v["history"].clone();
                self.restore = Value::Null;
                self.keys.clear()
            }
            "preview" => {
                self.preview = v;
                self.confirm = false
            }
            "apply" => {
                self.message = msg!(
                    "已核验清单 {} 项 · {} · {}",
                    v["count"],
                    short(&v["head"]),
                    coverage_summary(&v["coverage"])
                );
                self.loaded = false;
            }
            "mergePreview" => self.merge = Some(merge::Review::new(v)),
            "mergeDraft" => {
                self.message = msg!(
                    "已另存 {} 的合并草稿，未改动原件或仓库。",
                    field(&v, "slug")
                );
                return true;
            }
            "restorePreview" => self.review = portable::Review::new(v),
            "restore" => {
                self.loaded = false;
                self.message = msg!(
                    "已取回 {} 项到草稿 · {} · {}",
                    v["count"],
                    coverage_summary(&v["coverage"]),
                    field(&v, "path")
                );
                self.retrieved = targets::Retrieved::new(self.repo.clone(), v);
                self.restore = Value::Null;
                self.keys.clear();
                return true;
            }
            _ => {}
        }
        false
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        data: &Path,
        skills: &[Value],
        selected: Option<&str>,
    ) -> bool {
        if self.restricted || self.progress.is_some() {
            self.show_progress(ui);
            return false;
        }
        let restored = self.poll(selected);
        ui.horizontal_wrapped(|ui| {
            ui.label(title(ui, tr("备份同步"), 26.));
            if self.planner.is_some() {
                if ui.button(tr("返回备份同步")).clicked() {
                    self.planner = None;
                }
            } else {
                if ui.button(tr("备份计划")).clicked() {
                    self.schedule_requested = true;
                }
                if ui
                    .add_enabled(
                        self.loaded && self.inbox.is_none(),
                        egui::Button::new(tr("换机清单")),
                    )
                    .clicked()
                {
                    let repo = self
                        .repos
                        .iter()
                        .find(|r| r["id"] == self.repo)
                        .unwrap_or(&Value::Null);
                    self.planner = Some(move_plan::Planner::new(
                        repo,
                        selected.filter(|_| !self.all),
                        self.planned.as_ref(),
                    ));
                }
                if let Some(store) = self.target_inspection.store.as_ref()
                    && ui
                        .add_enabled(self.inbox.is_none(), egui::Button::new(tr("换机进度")))
                        .clicked()
                {
                    self.progress = Some(progress::Board::read(store));
                    self.target_inspection.clear();
                    self.confirm = false;
                }
            }
        });
        hint(
            ui,
            tr("将技能保存在自己的 GitHub 或 GitLab 仓库，随时按版本找回。"),
        );
        ui.add_space(6.);
        if self.focused.as_deref() != selected {
            self.focused = selected.map(str::to_owned);
            self.planned = None;
            if self.inbox.is_some()
                && matches!(self.pending, "preview" | "restorePreview" | "mergePreview")
            {
                // Let an in-flight read finish, but never adopt its old scope.
                self.pending = "discard-preview";
            }
            self.merge = None;
            self.target_inspection.clear();
            self.planner = None;
            self.review = portable::Review::default();
            self.all = false;
            self.preview = Value::Null;
            self.restore = Value::Null;
            self.keys.clear();
            self.confirm = false;
            self.tab = 0;
        }
        if !self.loaded && self.inbox.is_none() {
            if self.branch.is_empty() {
                self.branch = "main".into()
            }
            if self.path.is_empty() {
                self.path = "myskills".into()
            }
            self.run(ui.ctx(), "status", json!({}), data, skills)
        }
        if self.inbox.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(tr("正在核对仓库，请稍候…"));
            });
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(200));
            return restored;
        }
        if let Some(planner) = self.planner.as_mut() {
            use move_plan::Next;
            let repo = self
                .repos
                .iter()
                .find(|r| r["id"] == self.repo)
                .unwrap_or(&Value::Null);
            let next = egui::ScrollArea::vertical()
                .id_salt("migration-checklist")
                .show(ui, |ui| planner.show(ui, data, repo))
                .inner;
            match next {
                Some(Next::Scope) => {
                    self.tab = if repo.is_null() { 3 } else { 2 };
                    self.planner = None;
                    self.review = portable::Review::default();
                    self.confirm = false;
                    self.target_inspection.clear();
                    self.merge = None;
                }
                Some(Next::Preview(ids)) => {
                    let request = self.plan_preview(ids);
                    self.run(ui.ctx(), "preview", request, data, skills);
                }
                Some(Next::Snapshot) => self.migration_action = Some(MigrationAction::Snapshot),
                None => {}
            }
            return restored;
        }
        if !self.message.is_empty() {
            ui.colored_label(pal().accent, tr(&self.message));
        }
        if !self.error.is_empty() {
            ui.colored_label(pal().bad, tr(&self.error));
            if matches!(
                self.pending,
                "apply" | "identity" | "configure" | "create" | "preview"
            ) {
                hint(
                    ui,
                    tr(
                        "若登录失效，请在 GitHub 或 GitLab 重新登录，并核对目标仓库的读写权限。重新预览后再同步。",
                    ),
                );
                if self.pending == "apply" {
                    self.confirm = false;
                    self.preview = Value::Null;
                }
            }
        }
        let mut request = None;
        let mut selected = selected;
        ui.horizontal_wrapped(|ui| {
            for r in &self.repos {
                let id = field(r, "id");
                if ui
                    .selectable_label(self.tab != 3 && self.repo == id, field(r, "name"))
                    .clicked()
                {
                    self.repo = id.into();
                    self.tab = 0;
                    self.message.clear();
                    self.error.clear();
                    self.scope.clear();
                    self.loaded = false;
                }
            }
            if !self.repos.is_empty() && ui.button(tr("＋ 连接仓库")).clicked() {
                self.tab = 3;
                self.error.clear();
                self.login.clear()
            }
        });
        let repo = self
            .repos
            .iter()
            .find(|r| r["id"] == self.repo)
            .cloned()
            .unwrap_or_default();
        let id = self.repo.clone();
        let scope = list(&repo["scope"]);
        if self.tab != 3 && !repo.is_null() {
            ui.add_space(8.);
            egui::Frame::new()
                .fill(pal().soft)
                .corner_radius(12)
                .inner_margin(16)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.strong(msg!(
                        "{}  ·  {} / {}   ·   {} 个技能",
                        field(&repo, "host"),
                        field(&repo, "branch"),
                        field(&repo, "path"),
                        scope.len()
                    ));
                    ui.weak(msg!("最近核验　{}", local_time(field(&repo, "last"))));
                    if repository::rehearsed(&repo) {
                        let stamp = repo["lastRestore"]
                            .as_i64()
                            .and_then(|t| chrono::DateTime::from_timestamp(t, 0))
                            .map(|t| {
                                t.with_timezone(&chrono::Local)
                                    .format("%Y-%m-%d %H:%M")
                                    .to_string()
                            })
                            .unwrap_or_default();
                        hint(
                            ui,
                            &msg!(
                                "已完成恢复演练 · {stamp} · 提交 {}",
                                stamp,
                                short(&repo["restoredHead"])
                            ),
                        );
                    } else {
                        hint(ui, tr("首次使用计划前，请从同步历史手动取回一份独立草稿。"));
                    }
                    if !field(&repo, "last").is_empty() {
                        ui.label(msg!(
                            "上次确认范围 · {}",
                            coverage_summary(&repo["lastCoverage"])
                        ));
                    }
                });
            let mut changed = false;
            ui.horizontal_wrapped(|ui| {
                for (i, label) in [tr("预览同步"), tr("同步历史"), tr("备份范围")]
                    .iter()
                    .enumerate()
                {
                    if ui.selectable_label(self.tab == i, *label).clicked() {
                        self.tab = i;
                        self.merge = None;
                        self.target_inspection.clear();
                        self.review = portable::Review::default();
                        self.error.clear();
                        self.message.clear()
                    }
                }
                if (self.tab != 0 || self.planned.is_none())
                    && let Some(s) = selected.and_then(|k| skills.iter().find(|s| s["id"] == k))
                {
                    changed = ui
                        .checkbox(&mut self.all, msg!("查看全部 · 当前 {}", name(s)))
                        .changed();
                }
            });
            if self.tab == 0
                && let Some(ids) = &self.planned
            {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(msg!(
                        "本次换机选中 {} 项 · 连接范围 {} 项",
                        ids.len(),
                        scope.len()
                    ));
                    changed = ui.button(tr("退出本次选择")).clicked();
                });
            }
            if changed {
                self.planned = None;
                self.confirm = false;
                self.preview = Value::Null;
                self.merge = None;
                self.target_inspection.clear();
                self.review = portable::Review::default();
                self.restore = Value::Null
            }
            if self.all {
                selected = None
            }
            ui.separator();
        }
        egui::ScrollArea::vertical()
            .id_salt(("backup", self.tab, &id, self.merge.is_some()))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.tab == 3 || repo.is_null() {
                    if ui.available_width() >= 674. {
                        ui.scope(|ui| {
                            ui.spacing_mut().item_spacing.x =
                                (ui.available_width() * 0.062).clamp(30., 68.);
                            ui.columns(2, |col| {
                                col[0].spacing_mut().item_spacing.x = 12.;
                                self.panel(&mut col[0], &repo, skills, selected, &mut request);
                                guide(&mut col[1]);
                            });
                        });
                    } else {
                        self.panel(ui, &repo, skills, selected, &mut request);
                        ui.add_space(20.);
                        guide(ui);
                    }
                } else {
                    self.panel(ui, &repo, skills, selected, &mut request)
                }
            });
        if let Some((action, body)) = request {
            self.run(ui.ctx(), action, body, data, skills)
        }
        restored
    }
    fn panel(
        &mut self,
        ui: &mut egui::Ui,
        repo: &Value,
        skills: &[Value],
        selected: Option<&str>,
        request: &mut Option<(&'static str, Value)>,
    ) {
        let id = &self.repo;
        let scope = list(&repo["scope"]);
        ui.spacing_mut().item_spacing.y = 9.;
        if self.tab == 3 || repo.is_null() {
            ui.add_space(8.);
            ui.label(title(ui, tr("连接 Git 仓库"), 18.));
            ui.add_space(12.);
            let switched = segment(ui, ["GitHub", "GitLab"], &mut self.lab);
            ui.add_space(9.);
            if segment(
                ui,
                [tr("使用已有仓库"), tr("新建私有仓库")],
                &mut self.create,
            ) || switched
            {
                self.login.clear();
                self.error.clear();
            }
            ui.add_space(9.);
            if self.create {
                edit(ui, tr("个人仓库名称"), &mut self.new_name, "my-skills");
                hint(
                    ui,
                    if self.lab {
                        tr("通过本机 glab 核对 gitlab.com 账号后再创建。")
                    } else {
                        tr("通过本机 gh 核对 github.com 账号后再创建。")
                    },
                );
            } else {
                if self.lab
                    && !self.url.trim().starts_with("https://")
                    && !self.url.trim().starts_with("git@")
                {
                    edit(ui, tr("GitLab 主机"), &mut self.gitlab_host, "gitlab.com");
                    ui.add_space(9.);
                }
                edit(
                    ui,
                    tr("仓库路径或 HTTPS、SSH 地址"),
                    &mut self.url,
                    "owner/repository",
                );
            }
            ui.add_space(9.);
            let provider = if self.lab { "GitLab" } else { "GitHub" };
            ui.columns(2, |col| {
                edit(&mut col[0], tr("分支"), &mut self.branch, "main");
                edit(&mut col[1], tr("备份目录"), &mut self.path, "myskills");
            });
            ui.add_space(9.);
            hint(ui, tr("无需填写令牌。连接时不会上传技能、会话或评价记录。"));
            ui.add_space(10.);
            let action = |ui: &mut egui::Ui, text: &str| ui.horizontal(|ui| button(ui, text)).inner;
            if !self.create && action(ui, tr("检查并连接")) {
                let url = repository_url(&self.url, self.lab, &self.gitlab_host);
                *request = Some((
                    "connect",
                    json!({"url":url,"provider":provider,"path":self.path.trim(),"branch":self.branch.trim()}),
                ))
            } else if self.create && self.login.is_empty() && action(ui, tr("核对登录账号")) {
                *request = Some(("identity", json!({"provider":provider})))
            } else if self.create && !self.login.is_empty() {
                ui.strong(msg!(
                    "{provider}  ·  {}/{}  ·  私有",
                    provider,
                    self.login,
                    self.new_name
                ));
                if action(ui, tr("确认创建私有仓库")) {
                    *request = Some((
                        "create",
                        json!({"confirm":true,"name":self.new_name,"login":self.login,"provider":provider,"path":self.path,"branch":self.branch}),
                    ))
                }
            }
            return;
        }
        if let Some(review) = self.merge.as_mut() {
            if review.show(ui, id, request) {
                self.merge = None;
            }
            return;
        }
        if self.review.active() {
            self.review
                .show(ui, id, request, &mut self.target_inspection);
            return;
        }
        if self.tab != 2
            && let Some(batch) = self.retrieved.as_ref().filter(|r| r.repo == *id)
        {
            if let Some(action) = self.target_inspection.show(ui, &batch.rows, None) {
                self.migration_action = Some(action);
            }
            if ui.button(tr("关闭草稿核对")).clicked() {
                self.retrieved = None;
                self.target_inspection.clear();
            }
            ui.separator();
        }
        if self.tab == 2 {
            ui.horizontal_wrapped(|ui| {
                for (i, l) in [tr("单向备份"), tr("双向同步"), tr("只拉取")]
                    .iter()
                    .enumerate()
                {
                    ui.selectable_value(&mut self.mode, i, *l);
                }
            });
            ui.weak(tr(
                "手动同步。远端版本仅取回为本机草稿。取消选择不会删除文件。",
            ));
            if self.mode != 2 {
                ui.checkbox(&mut self.metadata, tr("上传所选技能的分类和标签"));
                if self.metadata {
                    hint(
                        ui,
                        tr(
                            "仅上传原始名称、分类和标签，不含本机别名、会话或备注。启用后只支持手动备份。",
                        ),
                    );
                }
            }
            self.scope_picker(ui, repo, skills, selected, request);
        } else if self.tab == 1 {
            ui.weak(tr(
                "最近 40 次清单变更。恢复只新增本机草稿，不运行脚本或覆盖 Agent。",
            ));
            if button(ui, tr("读取远端历史")) {
                *request = Some(("history", json!({"repo":id})))
            }
            if self.history.is_array() && list(&self.history).is_empty() {
                ui.label(tr("此分支还没有备份清单。"));
            }
            for entry in list(&self.history) {
                ui.horizontal_wrapped(|ui| {
                    ui.label(msg!(
                        "{}   ·   {}   ·   {} 项",
                        field(entry, "date"),
                        short(&entry["oid"]),
                        list(&entry["keys"]).len()
                    ));
                    if ui.button(tr("选择版本")).clicked() {
                        self.restore = entry.clone();
                        self.keys.clear();
                        if let Some(key) = scope
                            .iter()
                            .find(|s| Some(field(s, "id")) == selected)
                            .map(|s| field(s, "key"))
                            .filter(|k| list(&entry["keys"]).iter().any(|v| v == *k))
                        {
                            self.keys.insert(key.to_string());
                        }
                    }
                });
                if self.restore["oid"] == entry["oid"] {
                    for key in list(&entry["keys"]).iter().filter_map(Value::as_str) {
                        let mut checked = self.keys.contains(key);
                        let report = &entry["coverage"][key];
                        if ui
                            .checkbox(
                                &mut checked,
                                format!(
                                    "{} · {}",
                                    portable::summary(&entry["packages"][key], key),
                                    coverage_label(report)
                                ),
                            )
                            .changed()
                        {
                            if checked {
                                self.keys.insert(key.into());
                            } else {
                                self.keys.remove(key);
                            }
                        }
                        if checked && report["status"] != "complete" {
                            ui.colored_label(pal().warn, coverage_details(report));
                        }
                    }
                    if !self.keys.is_empty() && button(ui, tr("预览所选草稿")) {
                        *request = Some((
                            "restorePreview",
                            json!({"repo":id,"oid":entry["oid"],"keys":self.keys}),
                        ))
                    }
                }
            }
        } else {
            let items = scope
                .iter()
                .filter(|s| {
                    self.planned.as_ref().map_or_else(
                        || selected.is_none_or(|k| s["id"] == k),
                        |ids| ids.contains(field(s, "id")),
                    )
                })
                .collect::<Vec<_>>();
            if items.is_empty() {
                ui.label(tr("尚未选择此范围中的技能。"));
                if button(ui, tr("选择技能")) {
                    self.tab = 2
                }
                return;
            }
            if button(ui, tr("检查并预览")) {
                *request = Some(("preview", self.preview_request(&items)))
            }
            if self.preview.is_null() {
                for s in items {
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(field(s, "key"));
                        ui.label(field(s, "agent"));
                        ui.weak(field(s, "path"));
                    });
                }
            } else {
                let rows = list(&self.preview["rows"]);
                let n = rows.iter().filter(|r| r["ready"] == true).count();
                let visibility = match self.preview["private"].as_bool() {
                    Some(true) => tr("私有"),
                    Some(false) => tr("非私有"),
                    None => tr("可见性未核实"),
                };
                ui.label(msg!(
                    "远端 {} · {visibility} · {n} 项待上传",
                    short(&self.preview["head"]),
                    visibility,
                    n
                ));
                hint(
                    ui,
                    tr("同步状态只比较清单中的文件。整包完整性以本次扫描为准，不含设备环境。"),
                );
                for r in rows {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(portable::summary(&r["package"], field(r, "key")));
                        ui.label(field(r, "agent"));
                        let color = if r["ready"] == true || r["state"] == "已一致" {
                            pal().accent
                        } else {
                            pal().warn
                        };
                        let state = if r["state"] == "已一致" {
                            tr("清单文件已一致")
                        } else {
                            field(r, "state")
                        };
                        ui.colored_label(color, tr(state));
                    });
                    show_coverage(ui, tr("本机快照"), &r["coverage"]);
                    if !r["remoteCoverage"].is_null() && r["remoteCoverage"] != r["coverage"] {
                        show_coverage(ui, tr("当前仓库"), &r["remoteCoverage"]);
                    }
                    ui.weak(msg!(
                        "共同版本 {}　 本机 {}　 远端 {}",
                        short(&r["base"]),
                        short(&r["local"]),
                        short(&r["remote"])
                    ));
                    ui.push_id(field(r, "id"), |ui| {
                        portable::differences(ui,r);
                        let both=r["state"]=="已选保留两份";
                        let resolved=r["state"]=="已选本机版本" || both;
                        let mismatch=matches!(field(r,"state"),"远端更新"|"双方差异"|"文件缺失，保留远端"|"旧版名称待核对");
                        if mismatch || resolved{
                            if both {
                                hint(ui,tr("确认后仓库将保留原包，并为本机版本另建标识。以后此来源将更新新包。"));
                            } else if resolved{
                                ui.colored_label(pal().warn,tr("确认上传后将更新仓库，历史版本仍可恢复。"));
                            } else if !list(&r["removed"]).is_empty() {
                                hint(ui,tr("本机缺少仓库文件。可保留两份，避免误删远端内容。"));
                            } else {
                                hint(ui,tr("本次默认跳过，保留两端内容。"));
                            }
                            ui.horizontal_wrapped(|ui|{
                                let available=!field(r,"remote").is_empty();
                                if !resolved && available && !field(r,"local").is_empty() && ui.button(tr("逐文件核对并合并")).clicked() {
                                    *request=Some(("mergePreview",merge::preview(id,&self.preview,r)));
                                }
                                if repo["mode"]!="pull" && available {
                                    if resolved {
                                        if ui.button(tr("改为跳过")).clicked(){
                                            *request=Some(("preview",portable::choice(id,&self.preview,r,both)));
                                        }
                                    } else {
                                        if list(&r["removed"]).is_empty() && ui.button(tr("使用本机版本，重新预览")).clicked(){
                                            *request=Some(("preview",portable::choice(id,&self.preview,r,false)));
                                        }
                                        if ui.button(tr("仓库保留两份，重新预览")).clicked(){
                                            *request=Some(("preview",portable::choice(id,&self.preview,r,true)));
                                        }
                                    }
                                }
                                if !resolved && available && ui.button(tr("取回仓库版本为独立草稿")).clicked(){
                                    *request=Some(("restorePreview",json!({"repo":id,"oid":self.preview["head"],"keys":[r["key"]],"current":true})));
                                }
                            });
                        }
                        for (key, title) in [
                            ("files", tr("本机文件")),
                            ("changed", tr("新增或修改")),
                            ("skipped", tr("已排除")),
                            ("removed", tr("仅远端保留")),
                            ("executable", tr("可执行文件")),
                        ] {
                            let files = list(&r[key]);
                            if !files.is_empty() {
                                ui.collapsing(format!("{title} · {}", files.len()), |ui| {
                                    for f in files {
                                        ui.label(f.as_str().unwrap_or_default());
                                    }
                                });
                            }
                        }
                    });
                }
                if n > 0 {
                    let partial = rows
                        .iter()
                        .filter(|r| r["ready"] == true && r["coverage"]["status"] == "partial")
                        .collect::<Vec<_>>();
                    if !partial.is_empty() {
                        let excluded: u64 = partial
                            .iter()
                            .filter_map(|r| r["coverage"]["excluded"].as_u64())
                            .sum();
                        ui.separator();
                        ui.colored_label(
                            pal().warn,
                            msg!(
                                "将上传 {} 份部分备份，排除 {excluded} 项。请保留本机原件。",
                                partial.len(),
                                excluded
                            ),
                        );
                        for row in partial {
                            hint(
                                ui,
                                &format!(
                                    "{} · {}",
                                    field(row, "key"),
                                    coverage_details(&row["coverage"])
                                ),
                            );
                        }
                    }
                    ui.label(tr(
                        "扫描可能遗漏敏感信息，推送可能触发 CI。未处理的冲突项不上传。",
                    ));
                    ui.checkbox(&mut self.confirm, tr("已核对仓库可见性及上传文件"));
                }
                if ((n > 0 && self.confirm)
                    || (n == 0 && rows.iter().any(|r| r["state"] == "已一致")))
                    && button(
                        ui,
                        if n > 0 {
                            tr("确认上传")
                        } else {
                            tr("确认清单文件一致")
                        },
                    )
                {
                    *request = Some(("apply", json!({"repo":id,"token":self.preview["token"]})))
                }
                if self.mode > 0 && ui.button(tr("从历史取回远端草稿")).clicked() {
                    self.tab = 1;
                    *request = Some(("history", json!({"repo":id})))
                }
            }
        }
    }
}

fn group(s: &Value) -> &str {
    let label = field(s, "group").trim();
    if label.is_empty() {
        tr("未分类")
    } else {
        label
    }
}

fn usable(loc: &Value) -> bool {
    loc["blocked"] != true && loc["broken"] != true && Path::new(field(loc, "path")).is_absolute()
}

fn matches_filter(s: &Value, category: Option<&str>, query: &str) -> bool {
    category.is_none_or(|c| group(s) == c)
        && (query.is_empty()
            || [name(s), field(s, "name"), field(s, "slug"), group(s)]
                .iter()
                .any(|v| v.to_lowercase().contains(query))
            || list(&s["locations"]).iter().any(|l| {
                ["agent", "path"]
                    .iter()
                    .any(|k| field(l, k).to_lowercase().contains(query))
            }))
}

// Pin the identity shown in the preview. Refiltering, rescanning or changing the
// selected source invalidates it. The final save still has to pass Git's checks.
#[derive(Clone, PartialEq)]
struct Source {
    path: String,
    target: String,
    version: String,
    agent: String,
}

fn batch_source(s: &Value) -> Option<Source> {
    let [loc] = list(&s["locations"]) else {
        return None;
    };
    if s["archived"] == true
        || !usable(loc)
        || field(s, "version").is_empty()
        || !matches!(field(loc, "scope"), "个人" | "共享" | "草稿")
        || !Path::new(field(loc, "target")).is_absolute()
    {
        return None;
    }
    Some(Source {
        path: field(loc, "path").into(),
        target: field(loc, "target").into(),
        version: field(s, "version").into(),
        agent: field(loc, "agent").into(),
    })
}

fn same_source(old: &Value, loc: &Value) -> bool {
    usable(loc)
        && old["path"] == loc["path"]
        && old["agent"] == loc["agent"]
        && old["target"] == loc["target"]
}

impl BackupUi {
    fn stage_sources(&mut self, sources: &BTreeMap<String, Source>) -> bool {
        let same = self.staged.as_ref() == Some(sources);
        self.staged = None;
        if same {
            for (sid, source) in sources {
                self.scope
                    .entry(sid.clone())
                    .or_insert_with(|| source.path.clone());
            }
        }
        same
    }

    fn scope_picker(
        &mut self,
        ui: &mut egui::Ui,
        repo: &Value,
        skills: &[Value],
        selected: Option<&str>,
        request: &mut Option<(&'static str, Value)>,
    ) {
        let groups: BTreeSet<_> = skills.iter().map(group).collect();
        ui.horizontal_wrapped(|ui| {
            egui::ComboBox::from_id_salt("backup_category")
                .selected_text(self.category.as_deref().unwrap_or(tr("全部分类")))
                .width(145.)
                .show_ui(ui, |ui| {
                    if ui
                        .selectable_value(&mut self.category, None, tr("全部分类"))
                        .changed()
                    {
                        self.staged = None
                    }
                    for group in groups {
                        if ui
                            .selectable_value(&mut self.category, Some(group.into()), group)
                            .changed()
                        {
                            self.staged = None
                        }
                    }
                });
            if ui
                .add(
                    egui::TextEdit::singleline(&mut self.query)
                        .hint_text(tr("技能、Agent 或路径"))
                        .desired_width(235.)
                        .margin(egui::Margin::symmetric(8, 7)),
                )
                .changed()
            {
                self.staged = None;
            }
            if (self.category.is_some() || !self.query.is_empty())
                && ui.button(tr("清除筛选")).clicked()
            {
                self.category = None;
                self.query.clear();
                self.staged = None;
            }
        });
        let query = self.query.trim().to_lowercase();
        let approved: BTreeMap<_, _> = list(&repo["scope"])
            .iter()
            .map(|s| (field(s, "id"), s))
            .collect();
        let indexed: BTreeMap<_, _> = skills.iter().map(|s| (field(s, "id"), s)).collect();
        let mut rows = Vec::new();
        let mut bulk = BTreeMap::new();
        let mut approved_count = 0;
        let mut visible_checked = 0;
        let mut unavailable = 0;
        for s in skills
            .iter()
            .filter(|s| matches_filter(s, self.category.as_deref(), &query))
        {
            let sid = field(s, "id");
            let locs = list(&s["locations"]);
            let existing = approved.get(sid);
            let valid = existing.is_some_and(|old| locs.iter().any(|l| same_source(old, l)));
            if valid {
                approved_count += 1
            }
            if !locs.iter().any(usable) {
                unavailable += 1
            }
            if self.scope.contains_key(sid) {
                visible_checked += 1
            } else if (self.category.is_some() || !query.is_empty())
                && (existing.is_none() || valid)
                && let Some(choice) = batch_source(s)
            {
                bulk.insert(sid.to_owned(), choice);
            }
            rows.push(s);
        }
        if let Some(i) = rows.iter().position(|s| Some(field(s, "id")) == selected) {
            rows[..=i].rotate_right(1);
        }
        ui.horizontal_wrapped(|ui|{
            hint(ui,&msg!("匹配 {} 项  ·  已授权可用 {approved_count}  ·  来源不可用 {unavailable}  ·  筛选外保留 {} 项", rows.len(), approved_count, unavailable, self.scope.len()-visible_checked));
            if self.staged.is_none() && !bulk.is_empty() && (self.category.is_some()|| !query.is_empty())
                && ui.button(msg!("预览批选 · {} 项", bulk.len())).clicked() {
                self.staged=Some(bulk.clone());
            }
        });
        if self.staged.is_some() {
            if self.staged.as_ref() != Some(&bulk) {
                self.staged = None;
                self.error = tr("来源已变化，请重新预览。原选择保留。").into();
                return;
            }
            ui.label(title(ui, tr("即将勾选以下来源"), 16.));
            hint(
                ui,
                tr("只包括有唯一来源的个人、共享技能和草稿。确认勾选后，仍需单独保存范围。"),
            );
            egui::ScrollArea::vertical()
                .id_salt("scope-preview")
                .max_height(215.)
                .show_rows(ui, 25., bulk.len(), |ui, range| {
                    for (sid, source) in bulk.iter().skip(range.start).take(range.len()) {
                        let label = format!(
                            "{}　{}　{}",
                            name(indexed[sid.as_str()]),
                            source.agent,
                            source.path
                        );
                        ui.add(egui::Label::new(&label).truncate())
                            .on_hover_text(label);
                    }
                });
            ui.horizontal(|ui| {
                if button(ui, &msg!("确认勾选 {} 项", bulk.len())) {
                    self.stage_sources(&bulk);
                    self.message = tr("已勾选，尚未保存或上传。").into();
                }
                if ui.button(tr("取消")).clicked() {
                    self.staged = None
                }
            });
            return;
        }
        let mut missing = vec![];
        let mut picks = Vec::with_capacity(self.scope.len());
        for (sid, path) in &self.scope {
            let matching = indexed.get(sid.as_str()).and_then(|s| {
                list(&s["locations"]).iter().position(|l| {
                    l["path"] == *path
                        && usable(l)
                        && approved
                            .get(sid.as_str())
                            .is_none_or(|old| old["path"] != *path || same_source(old, l))
                })
            });
            if let Some(loc) = matching {
                picks.push((sid.clone(), loc, path.clone()));
            } else if ui
                .button(msg!("取消缺失或变化的来源 · {path}", path))
                .clicked()
            {
                missing.push(sid.clone());
            }
        }
        for sid in missing {
            self.scope.remove(&sid);
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(picks.len() == self.scope.len(), |ui| {
                    button(ui, &msg!("保存范围 · {} 项", self.scope.len()))
                })
                .inner
            {
                let mode = ["backup", "sync", "pull"][self.mode];
                let scope = picks
                    .into_iter()
                    .map(|(id, location, path)| json!({"id":id,"location":location,"path":path}))
                    .collect::<Vec<_>>();
                *request = Some((
                    "configure",
                    json!({"repo":self.repo,"scope":scope,"mode":mode,"metadata":self.metadata && self.mode!=2}),
                ));
            }
            hint(ui, tr("保存只修改本机范围，上传前仍可逐项预览。"));
            if ui.button(tr("断开连接")).clicked() {
                self.disconnect = true
            }
        });
        if self.disconnect {
            ui.label(tr("仅移除本机绑定，保留远端与本机技能。"));
            ui.horizontal(|ui| {
                if ui.button(tr("取消")).clicked() {
                    self.disconnect = false
                }
                if ui.button(tr("确认断开")).clicked() {
                    *request = Some(("disconnect", json!({"repo":self.repo})))
                }
            });
        }
        if rows.is_empty() {
            hint(ui, tr("没有匹配技能。可以改换分类或清除筛选。"));
            return;
        }
        let h = ui.available_height().clamp(190., 480.);
        egui::ScrollArea::vertical()
            .id_salt(("backup-rows", &self.category, &query))
            .max_height(h)
            .auto_shrink([false, true])
            .show_rows(ui, 32., rows.len(), |ui, range| {
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                for s in &rows[range] {
                    let sid = field(s, "id");
                    ui.push_id(sid, |ui| {
                        ui.horizontal(|ui| {
                            let mut locs = list(&s["locations"]).iter().filter(|l| usable(l));
                            let first = locs.next();
                            let several = locs.next().is_some();
                            let mut enabled = self.scope.contains_key(sid);
                            let width = (ui.available_width() * 0.34).min(320.);
                            let original = enabled;
                            ui.add_enabled_ui(enabled || first.is_some() && !several, |ui| {
                                ui.add_sized(
                                    [width, 30.],
                                    egui::Checkbox::new(&mut enabled, name(s)),
                                )
                                .on_hover_text(format!(
                                    "{} · {}",
                                    name(s),
                                    group(s)
                                ));
                            });
                            if enabled != original {
                                if enabled && let Some(loc) = first {
                                    self.scope.insert(sid.into(), field(loc, "path").into());
                                } else {
                                    self.scope.remove(sid);
                                }
                            }
                            let Some(first) = first else {
                                ui.weak(tr("来源不可用"));
                                return;
                            };
                            if several || enabled {
                                let current = self.scope.get(sid).and_then(|p| {
                                    list(&s["locations"])
                                        .iter()
                                        .find(|l| l["path"] == *p && usable(l))
                                });
                                let label =
                                    current.map(|l| field(l, "agent")).unwrap_or(tr("指定来源"));
                                egui::ComboBox::from_id_salt("source")
                                    .selected_text(label)
                                    .width(146.)
                                    .show_ui(ui, |ui| {
                                        for l in list(&s["locations"]).iter().filter(|l| usable(l))
                                        {
                                            let path = field(l, "path");
                                            let label = format!("{} · {path}", field(l, "agent"));
                                            if ui
                                                .selectable_label(
                                                    self.scope.get(sid).is_some_and(|p| p == path),
                                                    &label,
                                                )
                                                .on_hover_text(&label)
                                                .clicked()
                                            {
                                                self.scope.insert(sid.into(), path.into());
                                            }
                                        }
                                    });
                            } else {
                                ui.label(field(first, "agent"));
                            }
                            let summary =
                                self.scope.get(sid).map(String::as_str).unwrap_or_else(|| {
                                    if several {
                                        tr("多处安装，请指定一个来源")
                                    } else {
                                        field(first, "path")
                                    }
                                });
                            ui.add(
                                egui::Label::new(RichText::new(summary).color(pal().muted))
                                    .truncate(),
                            )
                            .on_hover_text(summary);
                        });
                    });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Value {
        let path = std::env::temp_dir().join(id);
        json!({"id":id,"group":"办公","name":"示例","slug":"sample","version":"fresh",
            "locations":[{"scope":"个人","agent":"Codex","path":path,"target":path}]})
    }

    #[test]
    fn category_scope_requires_unique_source_and_explicit_confirmation() {
        let s = item("demo");
        assert!(matches_filter(&s, Some("办公"), "codex"));
        assert!(!matches_filter(&s, Some("办公"), "unknown"));
        assert!(!matches_filter(&s, Some("未分类"), ""));
        let mut changed = s.clone();
        changed["group"] = Value::Null;
        assert!(matches_filter(&changed, Some("未分类"), "sample"));
        for key in ["blocked", "broken"] {
            changed["locations"][0][key] = json!(true);
            assert!(batch_source(&changed).is_none());
            changed["locations"][0][key] = json!(false);
        }
        changed["locations"] = json!([s["locations"][0], s["locations"][0]]);
        assert!(batch_source(&changed).is_none());
        let mut backup = BackupUi::default();
        backup.scope.insert("existing".into(), "keep".into());
        let pinned = BTreeMap::from([("demo".to_owned(), batch_source(&s).unwrap())]);
        assert!(!backup.stage_sources(&pinned));
        backup.staged = Some(pinned.clone());
        let mut stale = pinned.clone();
        stale.get_mut("demo").unwrap().version = "changed".into();
        assert!(!backup.stage_sources(&stale));
        assert_eq!(backup.scope.len(), 1);
        backup.staged = Some(pinned.clone());
        assert!(backup.stage_sources(&pinned));
        assert_eq!(backup.scope.len(), 2);
        assert_eq!(backup.scope["existing"], "keep");
        assert!(backup.inbox.is_none());
    }

    #[test]
    fn category_picker_renders_only_visible_rows_and_keeps_original_scope() {
        let skills: Vec<_> = (0..500).map(|i| item(&format!("example-{i}"))).collect();
        let mut backup = BackupUi {
            loaded: true,
            tab: 2,
            category: Some("办公".into()),
            ..Default::default()
        };
        backup.scope.insert(
            "example-1".into(),
            field(&skills[1]["locations"][0], "path").into(),
        );
        let untouched = backup.scope.clone();
        let ctx = egui::Context::default();
        let mut request = None;
        let out = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    vec2(870., 610.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    backup.panel(
                        ui,
                        &json!({"id":"fixture","scope":[]}),
                        &skills,
                        None,
                        &mut request,
                    )
                });
            },
        );
        assert_eq!(backup.scope, untouched);
        assert!(request.is_none() && backup.inbox.is_none());
        let visible = out
            .shapes
            .iter()
            .filter(|s| matches!(&s.shape,Shape::Text(t) if t.galley.text()=="示例"))
            .count();
        assert!((1..30).contains(&visible), "{visible}");
    }

    #[test]
    fn repo_addresses_and_conflict_choices_stay_scoped() {
        assert_eq!(
            repository_url(" owner/repo ", false, "unused"),
            "https://github.com/owner/repo"
        );
        assert_eq!(
            repository_url("group/team/repo", true, "git.team.org"),
            "https://git.team.org/group/team/repo"
        );
        assert_eq!(
            repository_url("git@gitlab.com:org/my.git", true, ""),
            "git@gitlab.com:org/my.git"
        );
        let rows = [
            json!({"id":"a","state":"已选本机版本","local":"la","remote":"ra"}),
            json!({"id":"b","state":"双方差异","local":"lb","remote":"rb"}),
            json!({"id":"c","state":"已一致"}),
        ];
        let select = toggle_choice("private", &rows, &rows[1]);
        assert_eq!(select["ids"], json!(["a", "b", "c"]));
        assert_eq!(
            select["preferLocal"],
            json!({"a":["la","ra"],"b":["lb","rb"]})
        );
        assert_eq!(
            toggle_choice("private", &rows, &rows[0])["preferLocal"],
            json!({})
        );
    }
    #[test]
    fn partial_backup_warning_is_visible_before_confirmation_in_both_themes() {
        let ctx = egui::Context::default();
        let report =
            json!({"status":"partial","excluded":1,"reasons":{"private":1},"effects":{"script":1}});
        let row = json!({"id":"demo","key":"demo","agent":"Codex","ready":true,
            "state":"首次备份","files":["SKILL.md"],"skipped":["scripts/local.py"],"coverage":report});
        let repo = json!({"id":"repo","name":"test","scope":[{"id":"demo","key":"demo"}]});
        for (width, dark) in [(660., true), (1080., false)] {
            crate::palette::activate(dark);
            let mut backup = BackupUi {
                loaded: true,
                repos: vec![repo.clone()],
                repo: "repo".into(),
                preview: json!({"rows":[row],"private":true}),
                ..Default::default()
            };
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 850.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!backup.show(ui, Path::new("."), &[], None));
                    });
                },
            );
            let mut text = String::new();
            for shape in output.shapes {
                if let Shape::Text(t) = shape.shape {
                    assert!(
                        t.pos.x + t.galley.size().x <= width + 1.,
                        "overflow at {width}"
                    );
                    text.push_str(t.galley.text());
                }
            }
            assert!(text.contains("部分备份 · 排除 1 项"), "{text}");
            assert!(text.contains("敏感内容或本机路径 1 项"));
            assert!(text.contains("脚本或依赖可能无法运行"));
            assert!(text.contains("请保留本机原件"));
            assert!(!backup.confirm && backup.inbox.is_none());
        }
    }
    #[test]
    fn repository_connection_form_and_guide_fit_both_widths() {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        if let Ok(bytes) = std::fs::read("/System/Library/Fonts/Hiragino Sans GB.ttc") {
            fonts
                .font_data
                .insert("zh".into(), egui::FontData::from_owned(bytes).into());
            fonts
                .families
                .get_mut(&FontFamily::Proportional)
                .unwrap()
                .push("zh".into());
        }
        ctx.set_fonts(fonts);
        for width in [740., 870., 1080., 1220.] {
            for create in [false, true] {
                let mut backup = BackupUi {
                    loaded: true,
                    branch: "main".into(),
                    path: "myskills".into(),
                    create,
                    ..Default::default()
                };
                let input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 610.),
                    )),
                    ..Default::default()
                };
                let out = ctx.run(input, |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        assert!(!backup.show(ui, Path::new("."), &[], None));
                    });
                });
                let mut titles = Vec::new();
                for s in out.shapes {
                    if let Shape::Text(t) = s.shape {
                        let text = t.galley.job.text.as_str();
                        if text == "连接 Git 仓库" || text == "选择备份范围" {
                            titles.push(t.pos.x)
                        }
                        assert!(
                            t.pos.x + t.galley.size().x <= width + 1.,
                            "{text} overflows at {width}"
                        );
                    }
                }
                assert_eq!(titles.len(), 2);
                assert!(titles[0] < width / 2. && titles[1] > width / 2.);
                assert!(backup.inbox.is_none());
            }
        }
    }
}
