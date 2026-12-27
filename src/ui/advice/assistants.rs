//! Reading a directory, finding an installed CLI and verifying its login are independent.
use super::*;
use myskills::access::{Report as Sources, State};
use myskills::i18n::{msg, tr};
use std::sync::mpsc::TryRecvError;

const TARGETS: [Kind; 3] = [Kind::Codex, Kind::FreeHand, Kind::Pi];
const TOP: [&str; 6] = [
    "Codex",
    "FreeHand",
    "Claude Code",
    "DeepSeek Harness",
    "Hanako",
    "Pi",
];

fn kind_for(name: &str) -> Option<Kind> {
    TARGETS.into_iter().find(|kind| kind.name() == name)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Status {
    Searching,
    Missing,
    Installed,
    Verified,
    Expired,
    Failed,
}
impl Status {
    fn label(self) -> &'static str {
        match self {
            Self::Searching => tr("检测中"),
            Self::Missing => tr("未检测到"),
            Self::Installed => tr("已安装"),
            Self::Verified => tr("可用"),
            Self::Expired => tr("登录失效"),
            Self::Failed => tr("连接失败"),
        }
    }
    fn color(self) -> C {
        match self {
            Self::Installed | Self::Verified => pal().accent,
            Self::Expired => pal().warn,
            Self::Failed => pal().bad,
            _ => pal().muted,
        }
    }
    fn needs_fix(self) -> bool {
        matches!(self, Self::Missing | Self::Expired | Self::Failed)
    }
}

#[derive(Clone, Copy)]
struct Prompt {
    kind: Kind,
    select: bool,
    confirm: bool,
}

#[derive(Default)]
pub(super) struct Connections {
    pub(super) preferred: Option<Kind>,
    pub(super) legacy: bool,
    pub(super) disabled: bool,
    found: Option<Receiver<Vec<Agent>>>,
    discovered: bool,
    checked: BTreeMap<&'static str, Status>,
    expanded: bool,
    all: bool,
    prompt: Option<Prompt>,
    probe: Option<Job>,
    detail: String,
}

impl Connections {
    pub(super) fn modal_open(&self) -> bool {
        self.prompt.is_some()
    }
    pub(super) fn searching(&self) -> bool {
        self.found.is_some() || !self.discovered
    }
    pub(super) fn record(&mut self, source: &str, result: &Result<Vec<Finding>>, probe: bool) {
        let Some(kind) = kind_for(source.split(' ').next().unwrap_or_default()) else {
            return;
        };
        let state = match result {
            Ok(_) => Status::Verified,
            Err(e) => match e.downcast_ref::<local::ConnectionFailure>() {
                Some(local::ConnectionFailure::Login) => Status::Expired,
                Some(local::ConnectionFailure::Missing) => Status::Missing,
                Some(local::ConnectionFailure::Transport) => Status::Failed,
                None if probe => Status::Failed,
                // A malformed model answer is not a connection failure.
                None => return,
            },
        };
        self.checked.insert(kind.name(), state);
    }
    fn show(&mut self, kind: Kind, select: bool, confirm: bool) {
        self.detail.clear();
        self.prompt = Some(Prompt {
            kind,
            select,
            confirm,
        });
    }
}

impl AdviceUi {
    pub(super) fn update_defaults(&mut self, db: &Store, cfg: &V) {
        let saved = cfg["assistant"].as_str();
        self.connections.disabled = saved == Some("");
        self.connections.legacy = saved.is_none();
        self.connections.preferred = match saved {
            Some(name) => kind_for(name),
            None => discovery::preference(db).unwrap_or_default(),
        };
        self.default_quick = cfg["quick"]
            .as_bool()
            .unwrap_or_else(|| discovery::quick_mode(db).unwrap_or_default());
        self.selected = self.connections.preferred;
        if self.connections.disabled {
            self.configured = true
        }
    }
    pub(super) fn set_agents(&mut self, agents: Vec<Agent>) {
        self.connections.checked.retain(|name, _| {
            self.local_agents
                .iter()
                .any(|a| a.kind.name() == *name && agents.contains(a))
        });
        self.local_agents = agents;
        self.connections.discovered = true;
        if self.connections.legacy && self.selected.is_none() {
            self.selected = self.local_agents.first().map(|a| a.kind);
        }
        self.configured = true;
    }
    pub(super) fn discover_async(&mut self, ctx: &Context) {
        if self.connections.found.is_some() {
            return;
        }
        let ctx = ctx.clone();
        let (tx, rx) = channel();
        self.connections.found = Some(rx);
        std::thread::spawn(move || {
            let agents = std::env::home_dir()
                .map(|p| discovery::discover(&p))
                .unwrap_or_default();
            let _ = tx.send(agents);
            ctx.request_repaint();
        });
    }
    pub(in crate::ui) fn execution_state(&self, name: &str) -> Option<&'static str> {
        let kind = kind_for(name)?;
        Some(if self.connections.disabled {
            tr("已停用")
        } else {
            self.status_for(kind).label()
        })
    }
    pub(super) fn needs_reconnect(&self) -> bool {
        self.connections.discovered
            && self
                .selected
                .is_some_and(|k| self.status_for(k).needs_fix())
    }
    fn status_for(&self, kind: Kind) -> Status {
        if self.connections.found.is_some() {
            return Status::Searching;
        }
        if !self.local_agents.iter().any(|a| a.kind == kind) {
            return Status::Missing;
        }
        self.connections
            .checked
            .get(kind.name())
            .copied()
            .unwrap_or(Status::Installed)
    }
    fn run_probe(&mut self, kind: Kind) {
        let Some(agent) = self.local_agents.iter().find(|a| a.kind == kind).cloned() else {
            return;
        };
        if self.connections.probe.is_some() || self.job.is_some() {
            return;
        }
        self.connections.probe = Some(Job::launch(agent, None, false));
    }
}

impl App {
    pub(in crate::ui) fn assistant_summary(
        &mut self,
        ctx: &Context,
    ) -> [(&'static str, &'static str, C); 3] {
        self.check_agents(ctx, true);
        TARGETS.map(|kind| {
            let status = self.advice.status_for(kind);
            (kind.name(), status.label(), status.color())
        })
    }

    /// A missing field means 0.4 preferences. An explicit empty string means disabled.
    pub(in crate::ui) fn init_assistant(&mut self) {
        if !self.settings.is_object() {
            return;
        }
        let a = &mut self.advice;
        a.update_defaults(&self.db, &self.settings);
        if self.settings["assistant"].is_null()
            && let Some(kind) = a.connections.preferred
        {
            self.settings["assistant"] = json!(kind.name());
        }
        if self.settings["quick"].is_null() {
            self.settings["quick"] = json!(a.default_quick);
        }
        if a.connections.legacy && a.selected.is_none() {
            a.selected = a.local_agents.first().map(|a| a.kind);
        }
        if !a.connections.disabled && a.local_agents.is_empty() {
            a.configured = false;
        }
    }

    fn check_agents(&mut self, ctx: &Context, settings: bool) {
        let a = &mut self.advice;
        if !a.connections.discovered && a.local_agents.is_empty() {
            a.discover_async(ctx);
        }
        if let Some(rx) = &a.connections.found {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => {
                    ctx.request_repaint_after(Duration::from_millis(80));
                    return;
                }
                result => {
                    a.connections.found = None;
                    a.set_agents(result.unwrap_or_default());
                    if a.mode == Some(Panel::Settings) {
                        a.status = msg!("找到 {} 个本机 Agent", a.local_agents.len());
                    }
                    ctx.request_repaint();
                }
            }
        }
        // Only initial setup chooses a default automatically. Upgrading users
        // keep their saved preference, even if the executable disappeared.
        if !settings && self.settings["assistant"].is_null() {
            self.settings["assistant"] = json!(a.selected.map_or("", Kind::name));
        }
    }

    pub(in crate::ui) fn guide_agents(&mut self, ui: &mut Ui, settings: bool) {
        self.check_agents(ui.ctx(), settings);
        ui.scope(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(9., 0.);
            if settings {
                self.assistant_picker(ui, true);
                ui.add_space(24.);
                ui.separator();
                ui.add_space(17.);
                heading(ui, tr("本机连接"), 16.);
                ui.add_space(5.);
                paragraph(
                    ui,
                    tr("读取目录和调用助手单独控制。确认分析后，才会把所选内容发给助手的模型服务。"),
                    13.,
                    21.,
                );
                ui.add_space(15.);
            }
            let compact = !settings
                && (ui.ctx().screen_rect().height() <= 755. || ui.available_width() < 680.);
            let report = self.access.report.as_ref();
            if compact {
                let n = report.map_or(0, |r| r.issues().count());
                let count = if n > 0 {
                    msg!("{n} 个来源受限", n)
                } else {
                    msg!("已检测到 {} 个助手", self.advice.local_agents.len())
                };
                expand(
                    ui,
                    tr("本机连接状态"),
                    &count,
                    &mut self.advice.connections.expanded,
                    51.,
                );
            }
            if !compact || self.advice.connections.expanded {
                self.advice.connections_table(ui, report, &TOP, settings);
                let mut extra = Vec::new();
                if let Some(report) = report {
                    for row in &report.sources {
                        if let Some(("skills" | "logs", name)) = row.id.split_once('|')
                            && !TOP.contains(&name)
                            && !extra.contains(&name)
                            && row.state != State::Missing
                        {
                            extra.push(name);
                        }
                    }
                }
                if !extra.is_empty() {
                    expand(
                        ui,
                        &msg!("其他数据来源（{}）", extra.len()),
                        "",
                        &mut self.advice.connections.all,
                        34.,
                    );
                    if self.advice.connections.all {
                        self.advice.connections_table(ui, report, &extra, settings);
                    }
                }
            }
            if !settings {
                ui.add_space(if compact { 24. } else { 14. });
                self.assistant_picker(ui, false);
            }
        });
    }

    fn assistant_picker(&mut self, ui: &mut Ui, settings: bool) {
        let t = pal();
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 22.),
            Layout::left_to_right(Align::Center),
            |ui| {
                heading(ui, tr("默认分析助手"), 16.);
                muted(ui, tr("可选"));
            },
        );
        if settings {
            ui.add_space(5.);
            paragraph(
                ui,
                tr("复用本机 Agent 登录，无需配置 API 密钥。每次分析前都能更换助手。"),
                13.,
                21.,
            );
        }
        ui.add_space(if settings { 16. } else { 10. });
        let a = &mut self.advice;
        let mut selected = self.settings["assistant"].as_str().and_then(kind_for);
        if self.settings["assistant"].is_null() {
            selected = a.selected;
        }
        let options = [
            Some(Kind::Codex),
            Some(Kind::FreeHand),
            Some(Kind::Pi),
            None,
        ];
        let label = |option: Option<Kind>| option.map_or(tr("暂不启用"), Kind::name);
        // Keep the badge, the translated label and the selection mark in separate slots.
        let card_width = options
            .into_iter()
            .map(|option| {
                ui.painter()
                    .layout_no_wrap(label(option).into(), FontId::new(14.5, medium()), t.text)
                    .size()
                    .x
                    + 78.
            })
            .fold(153., f32::max);
        let narrow = ui.available_width() < card_width * 4. + 27.;
        let cols = if !narrow {
            4
        } else if ui.available_width() >= card_width * 2. + 9. {
            2
        } else {
            1
        };
        let w = (ui.available_width() - 9. * (cols - 1) as f32) / cols as f32;
        for (i, row) in options.chunks(cols).enumerate() {
            if i > 0 {
                ui.add_space(9.);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 9.;
                for &option in row {
                    let label = label(option);
                    let state = option.map(|kind| a.status_for(kind));
                    let issue = state.is_some_and(Status::needs_fix);
                    let active = selected == option;
                    let (r, resp) = ui.allocate_exact_size(vec2(w, 44.), Sense::click());
                    let p = ui.painter();
                    p.rect(
                        r,
                        10,
                        if active {
                            t.tint
                        } else if resp.hovered() {
                            t.soft
                        } else {
                            t.bg
                        },
                        Stroke::new(
                            1_f32,
                            if active {
                                t.accent
                            } else if resp.hovered() {
                                t.muted
                            } else {
                                t.stroke
                            },
                        ),
                        StrokeKind::Inside,
                    );
                    focus(ui, &resp);
                    let ink = if active { t.accent } else { t.text };
                    let mark = r.left_center() + vec2(24., 0.);
                    if option.is_some() {
                        agent_badge(p, mark, label)
                    } else {
                        p.line_segment(
                            [mark - vec2(5., 0.), mark + vec2(5., 0.)],
                            Stroke::new(1.6_f32, t.muted),
                        );
                    }
                    p.text(
                        r.left_center() + vec2(44., 0.),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::new(14.5, medium()),
                        ink,
                    );
                    let indicator = r.right_center() - vec2(20., 0.);
                    if issue {
                        warning(p, indicator, t.warn)
                    } else if active {
                        tick(p, indicator, t.accent)
                    }
                    resp.widget_info(|| {
                        WidgetInfo::selected(WidgetType::RadioButton, true, active, label)
                    });
                    let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
                    let resp = if let Some(s) = state {
                        resp.on_hover_text(s.label())
                    } else {
                        resp
                    };
                    if resp.clicked() {
                        if let Some(kind) = option
                            && issue
                        {
                            a.connections.show(kind, true, false)
                        } else if state != Some(Status::Searching) {
                            self.settings["assistant"] = json!(option.map_or("", Kind::name));
                            selected = option;
                        }
                    }
                }
            });
        }
        ui.add_space(10.);
        let state = selected.map(|kind| a.status_for(kind));
        let issue = state.is_some_and(Status::needs_fix);
        let free = selected == Some(Kind::FreeHand) && !issue;
        let mut quick = self.settings["quick"] == true;
        let msg = match selected {
            Some(kind) if issue => msg!(
                "{} {}。可继续扫描，恢复连接后再使用分析。",
                kind.name(),
                state.unwrap().label()
            ),
            Some(Kind::Codex) => {
                tr("沿用 Codex 登录和默认模型，使用临时会话，关闭工具调用。").into()
            }
            Some(Kind::Pi) => tr("沿用 Pi 登录，使用临时会话，关闭工具调用。").into(),
            Some(Kind::FreeHand) if quick => {
                tr("降低推理强度，仍保留工具、全局指令和会话记录。").into()
            }
            Some(Kind::FreeHand) => tr("保留原生工具、全局指令和会话记录，工具权限不变。").into(),
            None => tr("关闭 AI 不影响本机技能和会话管理。之后可随时在设置中开启。").into(),
        };
        if free && narrow {
            effort(ui, &mut quick);
            ui.add_space(7.);
        }
        let w = ui.available_width();
        let action = if issue {
            tr("查看处理方式")
        } else {
            tr("测试连接")
        };
        let button_width = selected.map_or(0., |_| {
            let text =
                ui.painter()
                    .layout_no_wrap(action.into(), FontId::proportional(14.), t.text);
            (text.size().x + 2. * ui.spacing().button_padding.x).max(88.)
                + ui.spacing().item_spacing.x
        });
        ui.allocate_ui_with_layout(vec2(w, 38.), Layout::left_to_right(Align::Center), |ui| {
            if free && !narrow {
                effort(ui, &mut quick);
            }
            ui.allocate_ui_with_layout(
                vec2((ui.available_width() - button_width).max(1.), 38.),
                Layout::left_to_right(Align::Center),
                |ui| {
                    ui.add(
                        Label::new(RichText::new(msg).size(13.).color(if issue {
                            t.warn
                        } else {
                            t.muted
                        }))
                        .wrap(),
                    );
                },
            );
            if let Some(kind) = selected {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            state != Some(Status::Searching),
                            Button::new(RichText::new(action).size(14.))
                                .fill(t.panel)
                                .stroke(Stroke::new(1_f32, t.stroke))
                                .min_size(vec2(88., 37.)),
                        )
                        .clicked()
                    {
                        a.connections.show(kind, false, !issue);
                    }
                });
            }
        });
        if free && quick != (self.settings["quick"] == true) {
            self.settings["quick"] = json!(quick);
        }
    }
}

fn tick(p: &Painter, c: Pos2, color: C) {
    p.add(Shape::line(
        vec![c + vec2(-5., 0.), c + vec2(-1., 4.), c + vec2(6., -4.)],
        Stroke::new(1.5_f32, color),
    ));
}
fn focus(ui: &Ui, response: &Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.),
            11,
            Stroke::new(1.5_f32, pal().accent),
            StrokeKind::Outside,
        );
    }
}
fn warning(p: &Painter, c: Pos2, color: C) {
    let stroke = Stroke::new(1.3_f32, color);
    p.add(Shape::closed_line(
        vec![c + vec2(0., -7.), c + vec2(-7., 6.), c + vec2(7., 6.)],
        stroke,
    ));
    p.line_segment([c + vec2(0., -2.), c + vec2(0., 1.)], stroke);
    p.circle_filled(c + vec2(0., 3.5), 0.85, color);
}
fn expand(ui: &mut Ui, label: &str, detail: &str, open: &mut bool, height: f32) {
    let t = pal();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    focus(ui, &resp);
    let p = ui.painter();
    let c = r.left_center() + vec2(15., 0.);
    if height > 40. {
        for y in [r.top(), r.bottom()] {
            p.hline(r.x_range(), y, Stroke::new(1_f32, t.line));
        }
    }
    let ink = if resp.hovered() { t.accent } else { t.muted };
    let dir = if *open { Vec2::Y } else { Vec2::X };
    p.add(Shape::line(
        vec![
            c - dir * 2. + dir.rot90() * 4.,
            c + dir * 2.,
            c - dir * 2. - dir.rot90() * 4.,
        ],
        Stroke::new(1.5_f32, ink),
    ));
    p.text(
        r.left_center() + vec2(28., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(if height > 40. { 14. } else { 12.5 }),
        ink,
    );
    p.text(
        r.right_center() - vec2(7., 0.),
        Align2::RIGHT_CENTER,
        detail,
        FontId::proportional(13.),
        t.muted,
    );
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, label));
    if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        *open = !*open;
    }
}
fn effort(ui: &mut Ui, quick: &mut bool) {
    let t = pal();
    let modes = [(false, tr("普通模式")), (true, tr("快速模式"))];
    let width = modes
        .into_iter()
        .map(|(_, name)| {
            ui.painter()
                .layout_no_wrap(name.into(), FontId::proportional(12.), t.text)
                .size()
                .x
                + 16.
        })
        .fold(74., f32::max);
    let r = ui
        .allocate_exact_size(vec2(2. * width + 8., 34.), Sense::hover())
        .0;
    let r = r.shrink(3.);
    ui.painter().rect_filled(r.expand(3.), 9, t.soft);
    for (fast, name) in modes {
        let rect = Rect::from_min_size(
            r.min + vec2(if fast { width + 2. } else { 0. }, 0.),
            vec2(width, 28.),
        );
        let response = ui.interact(rect, ui.id().with(name), Sense::click());
        focus(ui, &response);
        if *quick == fast || response.hovered() {
            ui.painter().rect_filled(rect, 6, t.panel);
        }
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            name,
            FontId::proportional(12.),
            if *quick == fast { t.text } else { t.muted },
        );
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, true, *quick == fast, name)
        });
        if response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            *quick = fast;
        }
    }
}

fn cell_text(p: &Painter, cell: Rect, name: &str, size: f32, color: C) -> Rect {
    let mut job = egui::text::LayoutJob::simple(
        name.into(),
        FontId::proportional(size),
        color,
        cell.width().max(1.),
    );
    job.wrap.max_rows = 2;
    let text = p.layout_job(job);
    let rect = Rect::from_center_size(cell.center(), text.size());
    p.galley(rect.min, text, color);
    rect
}

impl AdviceUi {
    fn connections_table(
        &mut self,
        ui: &mut Ui,
        report: Option<&Sources>,
        rows: &[&str],
        settings: bool,
    ) {
        let t = pal();
        let w = ui.available_width();
        let head = ui.allocate_exact_size(vec2(w, 32.), Sense::hover()).0;
        let col = |row: Rect, j: usize| {
            let width = w * 0.65 / 3.;
            let center = pos2(
                head.left() + w * 0.35 + width * (j as f32 + 0.5),
                row.center().y,
            );
            Rect::from_center_size(center, vec2(width - 8., row.height() - 4.))
        };
        ui.painter().rect_filled(head, 8, t.soft);
        ui.painter().text(
            head.left_center() + vec2(12., 0.),
            Align2::LEFT_CENTER,
            tr("来源"),
            FontId::proportional(12.),
            t.muted,
        );
        for (j, name) in [tr("技能目录"), tr("会话记录"), tr("AI 分析")]
            .iter()
            .enumerate()
        {
            cell_text(ui.painter(), col(head, j), name, 12., t.muted);
        }
        for &name in rows {
            let row = ui
                .allocate_exact_size(vec2(w, if settings { 46. } else { 40. }), Sense::hover())
                .0;
            if !ui.is_rect_visible(row) {
                continue;
            }
            let p = ui.painter();
            let y = row.center().y;
            p.hline(row.x_range(), row.bottom(), Stroke::new(1_f32, t.line));
            agent_badge(p, row.left_center() + vec2(24., 0.), name);
            let label = clipped(p, name, FontId::new(14.5, medium()), t.text, 0.35 * w - 48.);
            p.galley(
                pos2(row.left() + 45., y - label.size().y * 0.5),
                label,
                t.text,
            );
            for (i, kind) in ["skills", "logs"].iter().enumerate() {
                let id = format!("{kind}|{name}");
                let state = report.and_then(|r| r.find(&id)).map(|s| s.state);
                let cell = col(row, i);
                let (label, color) = match state {
                    Some(State::Ready) => {
                        let text = cell_text(
                            p,
                            cell.with_min_x(cell.left() + 18.),
                            tr("可读取"),
                            13.,
                            t.accent,
                        );
                        tick(p, text.left_center() - vec2(12., 0.), t.accent);
                        continue;
                    }
                    Some(s) if s.issue() && report.is_some_and(|r| r.partially_readable(&id)) => {
                        (tr("部分可读"), t.warn)
                    }
                    Some(s) => (
                        tr(s.label()),
                        if s == State::Error {
                            t.bad
                        } else if s.issue() {
                            t.warn
                        } else {
                            t.muted
                        },
                    ),
                    None if report.is_none() => (tr("待检查"), t.muted),
                    None => ("—", t.muted),
                };
                cell_text(p, cell, label, 13., color);
            }
            let cell = col(row, 2);
            if let Some(kind) = kind_for(name) {
                let s = self.status_for(kind);
                let issue = s.needs_fix();
                if s != Status::Searching {
                    let button = ui.interact(cell, ui.id().with(("connect", name)), Sense::click());
                    focus(ui, &button);
                    if button.hovered() {
                        p.rect_filled(button.rect, 7, t.soft);
                    }
                    button.widget_info(|| {
                        WidgetInfo::labeled(
                            WidgetType::Button,
                            true,
                            format!("{} {}", name, s.label()),
                        )
                    });
                    if button
                        .on_hover_cursor(CursorIcon::PointingHand)
                        .on_hover_text(if issue {
                            tr("查看处理方式")
                        } else {
                            tr("测试连接")
                        })
                        .clicked()
                    {
                        self.connections.show(kind, false, !issue);
                    }
                }
                let body = if issue {
                    cell.with_max_x(cell.right() - 14.)
                } else if s != Status::Searching {
                    cell.with_min_x(cell.left() + 14.)
                } else {
                    cell
                };
                let text = cell_text(p, body, s.label(), 13., s.color());
                if issue {
                    glyph(
                        p,
                        text.right_center() + vec2(10., 0.),
                        Glyph::Next,
                        s.color(),
                    );
                } else if s != Status::Searching {
                    p.circle_filled(text.left_center() - vec2(10., 0.), 3., t.sea);
                }
            } else {
                cell_text(p, cell, "—", 13., t.muted);
            }
        }
    }
}

impl App {
    pub(in crate::ui) fn agent_modal(&mut self, ctx: &Context) -> bool {
        let a = &self.advice;
        if a.connections.found.is_some()
            || (a.configured
                && !a.connections.disabled
                && !a.connections.discovered
                && a.local_agents.is_empty())
        {
            self.check_agents(ctx, true);
        }
        let Some(prompt) = self.advice.connections.prompt else {
            return false;
        };
        let kind = prompt.kind;
        let name = kind.name();
        let a = &mut self.advice;
        if let Some(job) = &a.connections.probe
            && let Some(result) = job.poll(ctx)
        {
            a.connections.probe = None;
            a.connections.record(name, &result, true);
            match result {
                Ok(_) => {
                    if prompt.select {
                        self.settings["assistant"] = json!(name);
                    }
                    a.connections.prompt = None;
                    self.note(msg!("{name} 已响应，未提交技能或会话摘要。", name));
                    return true;
                }
                Err(e) => {
                    a.connections.detail = e.to_string();
                    a.connections.prompt = Some(Prompt {
                        confirm: false,
                        ..prompt
                    });
                }
            }
        }
        let state = a.status_for(kind);
        let mut close = false;
        let current = self.settings["assistant"] == name;
        let prompt = a.connections.prompt.unwrap();
        let testing = a.connections.probe.is_some();
        let title = if testing || prompt.confirm {
            msg!("测试 {name} 连接", name)
        } else {
            format!("{name} · {}", state.label())
        };
        let m=Modal::new(Id::new("assistant-connection"))
            .backdrop_color(C::from_rgba_unmultiplied(12,32,25,78))
            .frame(Frame::new().inner_margin(24).corner_radius(16).fill(pal().panel))
            .show(ctx,|ui|{
                ui.set_width((ctx.screen_rect().width()-76.).min(467.));
                ui.set_max_height(ctx.screen_rect().height()-74.);
                ui.horizontal(|ui|{
                    heading(ui,&title,20.);
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if link(ui,tr("关闭  ×")){close=true;}
                    });
                });
                ScrollArea::vertical().id_salt("connection-description").auto_shrink([false,true])
                    .max_height((ctx.screen_rect().height()-204.).max(72.)).show(ui,|ui|{
                        ui.set_width(ui.available_width());
                        if let Some(job)=&a.connections.probe{
                            ui.horizontal(|ui|{ui.spinner();ui.label(msg!("等待 {name} 响应  ·  {} 秒", name, job.started.elapsed().as_secs()));});
                            muted(ui,tr("关闭将取消测试，已发送的请求无法撤回。"));
                        }else if state==Status::Searching{
                            ui.horizontal(|ui|{ui.spinner();ui.label(tr("正在检测本机命令行工具…"));});
                        }else if prompt.confirm{
                            paragraph(ui,tr("测试会发送一条简短指令，可能使用模型额度。仅验证连接，不附带技能或会话摘要。"),14.,23.);
                            if kind==Kind::FreeHand{
                                paragraph(ui,tr("FreeHand 会加载本机工具和全局指令，可能保留测试记录。"),14.,23.);
                            }
                            if let Some(agent)=a.local_agents.iter().find(|agent|agent.kind==kind){
                                ui.add(Label::new(RichText::new(display_path(&self.db,&agent.path.to_string_lossy())).monospace().size(12.).color(pal().muted)).wrap());
                            }
                            if a.job.is_some(){muted(ui,tr("正在运行分析，请等待任务完成后再测试。"));}
                        }else{
                            let msg=match state{
                                Status::Expired=>msg!("请先在 {name} 中重新登录，再回到 MySkills 测试连接。无需在这里填写账号或密钥。", name),
                                Status::Missing=>msg!("确认当前用户已安装 {name} 命令行工具，再重新检测。只要目录可读，仍可使用技能和会话。", name),
                                Status::Failed if !a.connections.detail.is_empty()=>a.connections.detail.clone(),
                                Status::Failed=>msg!("请检查网络和 {name} 的登录状态，再测试连接。", name),
                                _=>msg!("已发现 {name} 命令行工具。登录状态需通过连接测试确认。", name)
                            };
                            paragraph(ui,&msg,14.,23.);
                        }
                    });
                ui.separator();
                ui.horizontal(|ui|{
                    if !testing&&current&&!prompt.confirm&&link(ui,tr("暂不启用")){
                        self.settings["assistant"]=json!("");close=true;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center),|ui|{
                        if testing{
                            if outline(ui,tr("取消测试")){close=true}
                        }else if state!=Status::Searching{
                            if state==Status::Missing{
                                if primary(ui,tr("重新检测")){
                                    a.connections.checked.remove(name);
                                    a.discover_async(ctx);
                                }
                            }else if prompt.confirm{
                                if a.job.is_none()&&primary(ui,if prompt.select&&!current{tr("测试并选用")}else{tr("开始测试")}){a.run_probe(kind)}
                            }else if primary(ui,tr("测试连接")){
                                a.connections.prompt=Some(Prompt{confirm:true,..prompt});
                            }
                            if !prompt.confirm&&prompt.select&&!current&&!state.needs_fix()&&outline(ui,tr("选用")){
                                self.settings["assistant"]=json!(name);close=true;
                            }
                            if outline(ui,if prompt.confirm{tr("取消")}else{tr("稍后处理")}){close=true;}
                        }
                    });
                });
            });
        if close || m.should_close() {
            self.advice.connections.prompt = None;
            self.advice.connections.probe = None;
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn case() -> Result<(tempfile::TempDir, Context, App)> {
        let root = tempfile::tempdir()?;
        let db = Store::new(root.path().into(), root.path().join("state"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        let ctx = Context::default();
        let ds = db.load()?;
        let mut app = App::new(&ctx, db, ds, false);
        app.init_assistant();
        app.advice.set_agents(
            TARGETS
                .into_iter()
                .map(|kind| Agent {
                    kind,
                    path: "never-executed".into(),
                })
                .collect(),
        );
        Ok((root, ctx, app))
    }

    #[test]
    fn manual_exchange_after_login_failure_keeps_feedback_and_saved_assistant() -> Result<()> {
        let (_tmp, ctx, mut app) = case()?;
        app.settings["assistant"] = json!("Pi");
        app.db.configure(&app.settings)?;
        app.reload();
        app.init_assistant();
        let saved = app.db.config()?;
        app.advice
            .connections
            .record("Pi", &Err(local::ConnectionFailure::Login.into()), true);
        app.go(Page::Labs);
        app.prompt_from_report("写文档".into(), "写后回读".into(), "缺少回读".into());
        assert!(app.advice.manual_only);
        let request = app.advice.preview.as_ref().unwrap().manual_request();
        assert!(request.contains("写后回读") && request.contains("缺少回读"));
        let draw = |app: &mut App| ctx.run(Default::default(), |ctx| app.advice_dialog(ctx));
        draw(&mut app);
        let output = draw(&mut app);
        let shown = |label| {
            output
                .shapes
                .iter()
                .any(|s| matches!(&s.shape, Shape::Text(t) if t.galley.job.text == label))
        };
        assert!(shown("手动交给 Agent") && !shown("用 Pi 分析"));
        assert!(app.advice.job.is_none() && app.advice.connections.probe.is_none());
        assert_eq!(app.db.config()?, saved);
        app.advice.dismiss();
        app.configure_advisor();
        assert_eq!(app.nav.page, Page::Settings);
        assert_eq!(app.nav.tab, 4);
        Ok(())
    }

    #[test]
    fn legacy_preferences_survive_draft_and_explicit_disable_wins() -> Result<()> {
        let (_tmp, _, mut app) = case()?;
        discovery::remember(&app.db, Kind::FreeHand)?;
        discovery::set_quick_mode(&app.db, true)?;
        app.settings = app.db.config()?;
        app.init_assistant();
        assert_eq!(app.settings["assistant"], "FreeHand");
        assert_eq!(app.settings["quick"], true);
        assert!(app.db.config()?["assistant"].is_null());
        app.settings["assistant"] = json!("");
        app.db.configure(&app.settings)?;
        app.reload();
        app.init_assistant();
        assert!(app.advice.lab_agents(&app.db).is_empty());
        assert!(app.advice.active().is_none());
        app.run_advisor();
        assert!(app.advice.job.is_none());
        assert!(app.nav.page == Page::Settings && app.nav.tab == 4);
        Ok(())
    }

    #[test]
    fn cli_availability_is_distinct_from_read_access_and_login() -> Result<()> {
        let (_tmp, ctx, mut app) = case()?;
        let a = &mut app.advice;
        assert_eq!(a.status_for(Kind::Codex), Status::Installed);
        a.connections.show(Kind::Codex, true, true);
        assert!(a.connections.probe.is_none());
        let (tx, rx) = channel();
        a.connections.probe = Some(Job {
            rx,
            probe: true,
            stop: Arc::new(AtomicBool::new(false)),
            source: "Codex",
            started: Instant::now(),
        });
        tx.send(Err(local::ConnectionFailure::Login.into()))
            .unwrap();
        let _ = ctx.run(Default::default(), |ctx| assert!(app.agent_modal(ctx)));
        assert_eq!(app.advice.status_for(Kind::Codex), Status::Expired);
        assert!(app.settings["assistant"].is_null());
        assert!(app.advice.connections.probe.is_none());
        app.advice.connections.record("Codex", &Ok(vec![]), true);
        assert_eq!(app.advice.status_for(Kind::Codex), Status::Verified);
        app.advice.set_agents(vec![]);
        assert_eq!(app.advice.status_for(Kind::Codex), Status::Missing);
        Ok(())
    }
    #[test]
    fn switching_and_cancelling_probe_leave_saved_settings_and_agents_untouched() -> Result<()> {
        let (_tmp, ctx, mut app) = case()?;
        let saved = app.db.config()?;
        let mut time = 0.;
        let mut frame = |app: &mut App, events| {
            time += 0.1;
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| {
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(Rect::from_min_size(pos2(85., 80.), vec2(790., 480.))),
                            |ui| app.guide_agents(ui, false),
                        );
                    });
                    app.agent_modal(ctx);
                },
            )
        };
        let mut click = |app: &mut App, name: &str| {
            frame(app, vec![]);
            frame(app, vec![]);
            let output = frame(app, vec![]);
            let pos = output
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.job.text == name => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("missing {name}"));
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            pressed,
                            button: PointerButton::Primary,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        click(&mut app, "FreeHand");
        click(&mut app, "快速模式");
        assert_eq!(app.settings["assistant"], "FreeHand");
        assert_eq!(app.settings["quick"], true);
        click(&mut app, "测试连接");
        assert!(app.advice.connections.modal_open());
        assert!(app.advice.connections.probe.is_none());
        click(&mut app, "取消");
        assert!(!app.advice.connections.modal_open());
        click(&mut app, "暂不启用");
        assert_eq!(app.settings["assistant"], "");
        assert_eq!(app.db.config()?, saved);
        Ok(())
    }

    #[test]
    fn translated_assistant_labels_stay_clear_of_status_icons() -> Result<()> {
        use myskills::{access::Source, i18n::Locale};
        let (_tmp, ctx, mut app) = case()?;
        app.settings["assistant"] = json!("");
        app.advice
            .connections
            .checked
            .insert("Codex", Status::Failed);
        app.advice
            .connections
            .checked
            .insert("Pi", Status::Verified);
        let mut report = Sources::default();
        for (kind, state) in [("skills", State::Ready), ("logs", State::Denied)] {
            report.sources.push(Source {
                id: format!("{kind}|Codex"),
                name: "Codex".into(),
                state,
                path: Default::default(),
                paths: vec![],
            });
        }
        for locale in Locale::ALL {
            myskills::i18n::in_locale(locale, || {
                for (width, dark) in [(480., false), (640., true), (790., false)] {
                    style::apply(&ctx, dark, width < 640.);
                    let frame = ctx.run(
                        RawInput {
                            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                            ..Default::default()
                        },
                        |ctx| {
                            CentralPanel::default().show(ctx, |ui| {
                                let r = Rect::from_min_size(
                                    ui.max_rect().min,
                                    vec2(width, ui.available_height()),
                                );
                                ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                                    app.assistant_picker(ui, true);
                                    app.advice.connections_table(
                                        ui,
                                        Some(&report),
                                        &["Codex", "Pi"],
                                        true,
                                    );
                                });
                            });
                        },
                    );
                    for label in ["暂不启用", "可读取", "连接失败", "可用", "权限不足"]
                    {
                        let label = tr(label);
                        let text = frame
                            .shapes
                            .iter()
                            .find_map(|s| match &s.shape {
                                Shape::Text(t) if t.galley.text() == label => {
                                    Some(Rect::from_min_size(t.pos, t.galley.size()))
                                }
                                _ => None,
                            })
                            .unwrap_or_else(|| panic!("missing {label}"));
                        assert!(text.right() <= width + 9., "{label} overflows at {width}");
                        for shape in &frame.shapes {
                            if matches!(shape.shape, Shape::Path(_) | Shape::Circle(_)) {
                                let icon = shape.shape.visual_bounding_rect();
                                assert!(
                                    !text.intersects(icon),
                                    "{label} {text:?} overlaps {icon:?} at {width}"
                                );
                            }
                        }
                    }
                }
            });
        }
        Ok(())
    }

    #[test]
    fn assistant_cards_and_test_actions_fit_both_themes() -> Result<()> {
        let (_tmp, ctx, mut app) = case()?;
        app.settings["assistant"] = json!("FreeHand");
        app.advice.connections.checked.insert("Pi", Status::Expired);
        for (size, w, settings) in [
            (vec2(960., 660.), 790., false),
            (vec2(1360., 868.), 790., false),
            (vec2(960., 660.), 630., true),
        ] {
            for dark in [true, false] {
                style::apply(&ctx, dark, false);
                let out = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            let r = Rect::from_min_size(
                                ui.max_rect().min,
                                vec2(w, ui.available_height()),
                            );
                            ui.scope_builder(UiBuilder::new().max_rect(r), |ui| {
                                app.guide_agents(ui, settings)
                            });
                        });
                    },
                );
                for label in [
                    "Codex",
                    "FreeHand",
                    "Pi",
                    "暂不启用",
                    "快速模式",
                    "普通模式",
                    "测试连接",
                ] {
                    let mut found = false;
                    for shape in &out.shapes {
                        if let Shape::Text(t) = &shape.shape
                            && t.galley.job.text == label
                            // The scrollable table below the settings controls
                            // repeats the three CLI names.
                            && !(settings && t.pos.y > 320.)
                        {
                            let r = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                shape.clip_rect.contains_rect(r),
                                "{label}: {r:?} / {:?}",
                                shape.clip_rect
                            );
                            assert!(r.right() <= w + 9., "{label} out of width {w} at {r:?}");
                            found = true;
                        }
                    }
                    assert!(found, "{label} missing");
                }
                assert!(app.advice.connections.probe.is_none());
            }
        }
        Ok(())
    }
}
