use super::*;
use myskills::i18n::{msg, tr};
use myskills::{
    advisor::{
        self, Evidence, Finding, Packet, Request, Scope, Target,
        discovery::{self, Agent, Kind},
        local,
    },
    lab, store,
};
use std::sync::{Weak, atomic::AtomicBool};
mod assistants;
mod community;
mod evaluation;
mod health;
mod picks;
mod prompts;
mod revision;

#[derive(Clone, Copy, PartialEq)]
enum Panel {
    Settings,
    Preview,
    Manual,
    Results,
    History,
    Cases,
    Sections,
    Edit,
    Diff,
    Prompts,
}

struct Job {
    rx: Receiver<Result<Vec<Finding>>>,
    stop: Arc<AtomicBool>,
    probe: bool,
    source: &'static str,
    started: Instant,
}
impl Job {
    fn launch(agent: Agent, packet: Option<Packet>, quick: bool) -> Self {
        let (tx, rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let quick = packet.is_some() && quick && agent.kind == Kind::FreeHand;
        let job = Self {
            rx,
            stop: stop.clone(),
            probe: packet.is_none(),
            source: if quick {
                tr("FreeHand · 快速")
            } else {
                agent.kind.name()
            },
            started: Instant::now(),
        };
        std::thread::spawn(move || {
            let response = if let Some(q) = packet {
                local::analyze(&agent, &q, quick, &stop)
            } else {
                local::probe(&agent, &stop).map(|_| vec![])
            };
            let _ = tx.send(response);
        });
        job
    }
    fn poll(&self, ctx: &Context) -> Option<Result<Vec<Finding>>> {
        ctx.request_repaint_after(Duration::from_millis(120));
        match self.rx.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(anyhow::anyhow!("{}", tr("运行中断，请重试")))),
            Ok(r) => Some(r),
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        // Give the worker a bounded chance to reap the child on window close.
        let _ = self.rx.recv_timeout(Duration::from_millis(400));
    }
}

struct Report {
    source: String,
    time: i64,
    input: Packet,
    findings: Vec<Finding>,
    basis: Weak<Dataset>,
}

#[derive(Default)]
pub(super) struct AdviceUi {
    connections: assistants::Connections,
    mode: Option<Panel>,
    local_agents: Vec<Agent>,
    selected: Option<Kind>,
    quick: bool,
    default_quick: bool,
    instructions: bool,
    configured: bool,
    discard_revision: bool,
    resume_preview: bool,
    manual_only: bool,
    scope: Scope,
    descriptions: bool,
    category: Option<String>,
    excerpt: String,
    from_report: bool,
    preview: Option<Packet>,
    preview_basis: Weak<Dataset>,
    preview_text: String,
    incoming: String,
    status: String,
    error: String,
    job: Option<Job>,
    reports: std::collections::VecDeque<Report>,
    report_index: usize,
    agent: String,
    task: String,
    picks: picks::Picks,
    community: community::Community,
    health: health::Health,
    evaluation: evaluation::Evaluation,
    results: Option<Vec<advisor::Match>>,
    search_basis: Weak<Dataset>,
    match_due: Option<Instant>,
    prompt: String,
    prior_prompt: Option<String>,
    issue: Option<(String, String)>,
    editor: Option<revision::Editor>,
    versions: prompts::Versions,
    cases: Vec<V>,
    cached: Option<(Weak<Dataset>, String, Evidence)>,
}
impl AdviceUi {
    pub(super) fn job_running(&self) -> bool {
        self.job.is_some()
    }
    /// Discard session evidence, including unfinished local ranking results.
    /// Prompt and section editors, assistant preferences and drafts are separate.
    pub(super) fn forget_sessions(&mut self) {
        self.reports.clear();
        self.report_index = 0;
        self.from_report = false;
        self.resume_preview = false;
        self.preview = None;
        self.preview_basis = Weak::new();
        self.preview_text.clear();
        self.incoming.clear();
        self.excerpt.clear();
        self.health = Default::default();
        self.evaluation = Default::default();
        self.picks = Default::default();
        self.cached = None;
        self.results = None;
        self.search_basis = Weak::new();
        self.match_due = None;
        self.status.clear();
        self.error.clear();
        self.task.clear();
        self.issue = None;
        self.cases.clear();
    }
    fn replace_prompt(&mut self, value: String) {
        if self.prompt != value {
            self.prior_prompt = Some(std::mem::replace(&mut self.prompt, value));
        }
    }
    pub(super) fn busy_dialog(&self) -> bool {
        self.mode.is_some() || self.connections.modal_open()
    }
    fn resume_running(&mut self) -> bool {
        if let Some(job) = &self.job {
            self.mode = Some(if job.probe {
                Panel::Settings
            } else {
                Panel::Preview
            });
            return true;
        }
        false
    }
    fn open(&mut self, mode: Panel) {
        self.status.clear();
        self.error.clear();
        self.mode = Some(mode)
    }
    fn ensure_profile(&mut self, db: &Store) {
        if self.configured {
            return;
        }
        self.update_defaults(db, &db.config().unwrap_or_default());
        self.configured = true;
    }
    pub(super) fn agent_name(&mut self, db: &Store) -> String {
        self.ensure_profile(db);
        if self.connections.disabled {
            return tr("暂不启用").into();
        }
        self.active()
            .map_or(tr("选择 Agent"), |a| a.kind.name())
            .into()
    }
    pub(super) fn has_client(&self, name: &str) -> bool {
        !self.connections.disabled && self.local_agents.iter().any(|a| a.kind.name() == name)
    }
    pub(super) fn lab_agents(&mut self, db: &Store) -> &[Agent] {
        self.ensure_profile(db);
        if self.connections.disabled {
            return &[];
        }
        &self.local_agents
    }
    fn active(&self) -> Option<&Agent> {
        if self.connections.disabled {
            return None;
        }
        self.local_agents
            .iter()
            .find(|a| Some(a.kind) == self.selected)
    }
    fn select_agent(&mut self, ui: &mut Ui, db: &Store) {
        let previous = self.selected;
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("分析助手"));
            for a in &self.local_agents {
                if small_btn(ui, a.kind.name(), self.selected == Some(a.kind)) {
                    self.selected = Some(a.kind)
                }
            }
            if self.mode == Some(Panel::Preview) && link(ui, tr("连接设置")) {
                self.open(Panel::Settings);
                self.resume_preview = true
            }
            if self.mode == Some(Panel::Preview) && self.selected == Some(Kind::FreeHand) {
                ui.checkbox(&mut self.quick, tr("快速模式"))
                    .on_hover_text(tr("仅本次使用低推理强度，保留原生工具和全局指令。"));
            }
        });
        if self.selected != previous
            && let Some(kind) = self.selected
        {
            self.status.clear();
            self.error.clear();
            if self.connections.legacy
                && let Err(e) = discovery::remember(db, kind)
            {
                self.error = e.to_string()
            }
        }
        if let Some(a) = self.active() {
            if self.mode == Some(Panel::Settings) {
                ui.add(
                    Label::new(
                        RichText::new(a.path.display().to_string())
                            .size(13.)
                            .color(pal().muted),
                    )
                    .wrap()
                    .selectable(true),
                );
            }
            ui.add_space(4.);
            muted(
                ui,
                if a.kind == Kind::FreeHand {
                    tr(
                        "FreeHand 保留工具、已配置的全局指令和会话记录。只读要求由提示词约束，工具权限不变。",
                    )
                } else if a.kind == Kind::Codex {
                    tr("沿用 Codex 登录，使用 CLI 默认模型。临时会话关闭工具，忽略自定义配置。")
                } else {
                    tr("使用临时会话，关闭工具。请求由该 Agent 的模型服务处理。")
                },
            );
        } else if self.connections.searching() {
            muted(ui, tr("正在检测本机命令行工具…"));
        } else if self.local_agents.is_empty() {
            muted(
                ui,
                tr(
                    "未发现可直接运行的 Agent。安装并登录 Codex、FreeHand 或 Pi 后重新检测，也可手动交换。",
                ),
            )
        } else {
            ui.colored_label(pal().warn, tr("上次选择的 Agent 已不可用，请重新选择。"));
        }
    }
    fn prepare(&mut self, ds: &Arc<Dataset>, nav: &Nav) {
        self.status.clear();
        self.error.clear();
        self.incoming.clear();
        self.preview_text.clear();
        self.preview = None;
        self.preview_basis = Arc::downgrade(ds);
        let request = Request {
            scope: self.scope,
            category: self.category.as_deref(),
            skill: &nav.id,
            session: &nav.sid,
            task: if self.scope == Scope::Revise {
                &self.excerpt
            } else {
                &self.task
            },
            agent: &self.agent,
            descriptions: self.descriptions && self.scope != Scope::Revise,
        };
        match advisor::prepare(ds, request).and_then(|mut packet| {
            if self.scope == Scope::Rewrite && self.from_report {
                packet.snapshot["evidence"]["E1"]["previousPrompt"] =
                    json!(advisor::clean(&self.prompt, 2000));
                packet.snapshot["evidence"]["E1"]["review"] =
                    json!(advisor::clean(&self.excerpt, 1000));
            }
            if self.scope == Scope::Revise && self.instructions {
                self.editor
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("{}", tr("请先选择指令段落。")))?
                    .attach(&mut packet)?
            }
            Ok(packet)
        }) {
            Ok(p) => {
                self.preview_text = serde_json::to_string_pretty(&p.snapshot).unwrap_or_default();
                self.preview = Some(p)
            }
            Err(e) => self.error = e.to_string(),
        }
    }
    fn start(&mut self, probe: bool) {
        if self.job.is_some() || self.manual_only {
            return;
        }
        let Some(agent) = self.active().cloned() else {
            self.error = tr("请先选择本机 Agent").into();
            return;
        };
        if !probe && self.preview.is_none() {
            return;
        }
        self.status.clear();
        self.error.clear();
        let packet = if probe { None } else { self.preview.clone() };
        self.job = Some(Job::launch(agent, packet, self.quick));
    }
    fn receive(&mut self, ctx: &Context) {
        let Some(job) = &self.job else { return };
        let Some(result) = job.poll(ctx) else { return };
        let probe = job.probe;
        let source = job.source;
        let cancelled = job.stop.load(Ordering::Relaxed);
        self.job = None;
        if cancelled {
            self.status = tr("已取消运行。").into();
            return;
        }
        self.connections.record(source, &result, probe);
        match result {
            Ok(_) if probe => self.status = msg!("{source} 已响应，未提交技能或会话摘要。", source),
            Ok(findings) => self.finish(findings, source.into()),
            Err(e) => self.error = e.to_string(),
        }
    }
    fn finish(&mut self, findings: Vec<Finding>, source: String) {
        if let Some(input) = self.preview.take() {
            self.report_index = 0;
            self.reports.push_front(Report {
                source,
                time: store::now(),
                input,
                findings,
                basis: self.preview_basis.clone(),
            });
            self.reports.truncate(10);
            self.incoming.clear();
            self.preview_text.clear();
            self.open(Panel::Results);
        }
    }
    fn dismiss(&mut self) {
        self.job = None;
        self.discard_revision = false;
        self.mode = None;
        self.resume_preview = false;
        self.manual_only = false;
        self.preview = None;
        self.excerpt.clear();
        self.preview_text.clear();
        self.incoming.clear();
        self.cases.clear();
        self.editor = None;
        self.versions.entries.clear();
        self.instructions = false;
    }
}

fn source_line(s: &V) -> String {
    format!(
        "{}  ·  {}",
        library::location_summary(s),
        short(&s["version"])
    )
}

impl App {
    pub(super) fn begin_revision(&mut self, skill_id: &str, summary: &str) {
        if !self.data.skills.iter().any(|s| s["id"] == skill_id) {
            self.note(tr("原技能已不可用，请重新扫描并核对来源。"));
            return;
        }
        self.open_organizer(Page::Organize);
        if self.nav.page == Page::Organize {
            self.nav.tab = 2;
            self.nav.id = skill_id.to_owned();
            self.advice.issue = Some((skill_id.to_owned(), summary.to_owned()));
        }
    }
    fn assistant_disabled(&mut self) -> bool {
        if self.data.config["assistant"] != "" {
            return false;
        }
        self.go(Page::Settings);
        self.nav.tab = 4;
        self.note(tr("分析助手已关闭。选用助手并保存后，即可继续分析。"));
        true
    }
    pub(super) fn prompt_from_report(&mut self, task: String, prompt: String, feedback: String) {
        if self.advice.resume_running() {
            return;
        }
        self.advice.versions.purpose.clear();
        self.advice.task = task;
        self.advice.prompt = prompt;
        self.advice.prior_prompt = None;
        self.advice.results = None;
        self.preview_feedback(Scope::Rewrite, feedback);
    }
    pub(super) fn advice_history(&mut self) {
        if self.advice.resume_running() {
            return;
        }
        self.advice.open(Panel::History);
    }
    pub(super) fn configure_advisor(&mut self) {
        if self.advice.resume_running() || self.assistant_disabled() {
            return;
        }
        if self.data.config["assistant"].is_string() {
            self.go(Page::Settings);
            self.nav.tab = 4;
            return;
        }
        self.advice.open(Panel::Settings);
        self.advice.resume_preview = false;
        self.advice.ensure_profile(&self.db);
    }
    pub(super) fn run_advisor(&mut self) {
        if self.nav.page == Page::Organize && self.evaluating() {
            self.note(tr(
                "此页只做本机评测。启用推荐并返回任务输入后，可另行分析。",
            ));
            return;
        }
        if self.advice.resume_running() || self.assistant_disabled() {
            return;
        }
        self.begin_preview(false);
        self.advice.prepare(&self.data, &self.nav);
    }
    fn begin_preview(&mut self, manual: bool) {
        self.advice.manual_only = manual || self.data.config["assistant"] == "";
        if !self.advice.manual_only {
            self.advice.ensure_profile(&self.db);
            if !self.advice.connections.legacy {
                self.advice.selected = self.advice.connections.preferred;
            }
            self.advice.quick = self.advice.default_quick;
        }
        self.advice.from_report = false;
        self.advice.scope = match self.nav.page {
            Page::Replay => Scope::Session,
            Page::Library | Page::Compare | Page::Labs => Scope::Revise,
            Page::Organize => match self.nav.tab {
                1 => Scope::Pick,
                2 => Scope::Revise,
                3 => Scope::Rewrite,
                _ => Scope::Library,
            },
            _ => Scope::Library,
        };
        self.advice.open(Panel::Preview);
        self.advice.descriptions = false;
        self.advice.instructions = false;
        self.advice.category = self.nav.category.clone();
        self.advice.excerpt.clear();
        if self.advice.scope == Scope::Revise
            && let Some((id, goal)) = &self.advice.issue
            && id == &self.nav.id
        {
            self.advice.excerpt.clone_from(goal);
        }
    }
    pub(super) fn revise_from_report(&mut self, feedback: String) {
        if !self.advice.resume_running() {
            self.preview_feedback(Scope::Revise, feedback);
        }
    }
    fn preview_feedback(&mut self, scope: Scope, feedback: String) {
        self.begin_preview(false);
        self.advice.manual_only |= self.advice.needs_reconnect();
        self.advice.scope = scope;
        self.advice.excerpt = feedback;
        self.advice.from_report = true;
        self.advice.prepare(&self.data, &self.nav);
    }
    pub(super) fn advice_body(&mut self, ui: &mut Ui, tab: usize) {
        if tab == 1 && self.advice.evaluation.open && !self.picks_disabled() {
            self.evaluation_body(ui);
            return;
        }
        if let Some(r) = self.advice.reports.front() {
            let label = msg!(
                "{}  ·  {} 条建议  ·  {}",
                tr(r.input.scope.label()),
                r.findings.len(),
                shown(&json!(r.time))
            );
            ui.horizontal_wrapped(|ui| {
                muted(ui, label);
                if link(ui, tr("查看上次报告")) {
                    self.advice.report_index = 0;
                    self.advice.open(Panel::Results)
                }
                if link(ui, tr("移除报告")) {
                    self.advice.reports.pop_front();
                }
            });
            ui.add_space(6.);
        }
        match tab {
            1 => self.recommendation(ui),
            2 => self.iteration(ui),
            3 => self.prompt_editor(ui),
            _ => {}
        }
    }

    fn choose_advice_case(&mut self) {
        match lab::handle(
            "status",
            &json!({"id":self.nav.id}),
            &self.db.data,
            &self.data.skills,
        ) {
            Ok(v) => {
                self.advice.cases = list(&v["cases"]).to_vec();
                self.advice.open(Panel::Cases)
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    fn task_input(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            muted(ui, tr("输入脱敏任务。不会自动提取会话原文。"));
            if link(ui, tr("从用例库选择")) {
                self.choose_advice_case();
            }
        });
        let response = ui.add(
            TextEdit::multiline(&mut self.advice.task)
                .id_salt("advice-task")
                .char_limit(2000)
                .desired_width(f32::INFINITY)
                .desired_rows(3)
                .margin(12.)
                .hint_text(tr("例如，读取指定表格，按主键汇总并写入飞书文档。")),
        );
        if response.changed() {
            self.advice.results = None;
            self.advice.match_due = Some(Instant::now() + Duration::from_millis(180));
            self.advice.replace_prompt(String::new());
        }
    }
    fn recommendation(&mut self, ui: &mut Ui) {
        self.picks_body(ui);
        if !self.picks_disabled() && self.nav.page == Page::Organize && self.nav.tab == 1 {
            section(ui);
            self.community_body(ui);
        } else if self.picks_disabled() {
            self.advice.community = Default::default();
        }
    }

    fn advisor_skill(&mut self, ui: &mut Ui) -> bool {
        let ds = self.data.clone();
        let skill = ds.skills.iter().find(|s| s["id"] == self.nav.id);
        ui.horizontal_wrapped(|ui| {
            if let Some(s) = skill {
                let (r, _) = ui.allocate_exact_size(vec2(30., 30.), Sense::hover());
                tile(ui.painter(), r, text(&s["slug"]));
                if myskills::lab_ui::skill_picker(ui, title(s), 274.) {
                    self.open(Dialog::Choose);
                }

                muted(ui, source_line(s));
                if self.nav.tab == 2 && outline(ui, tr("改进跟踪")) {
                    self.open_changes();
                }
            } else {
                muted(ui, tr("请先选择技能。"))
            }
            if skill.is_none() && link(ui, tr("切换技能")) {
                self.open(Dialog::Choose)
            }
        });
        skill.is_some()
    }
    fn iteration(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            if let Some((id, goal)) = &self.advice.issue
                && id == &self.nav.id
            {
                ui.add(Label::new(msg!("改进目标　{}", truncate(goal, 80))).wrap())
                    .on_hover_text(goal);
                if link(ui, tr("清除目标")) {
                    self.advice.issue = None;
                }
            }
        });
        ui.add_space(5.);
        if !self.advisor_skill(ui) {
            return;
        }
        let ds = self.data.clone();
        let Some(s) = ds.skills.iter().find(|s| s["id"] == self.nav.id) else {
            return;
        };
        let slug = text(&s["slug"]);
        let key = Arc::downgrade(&ds);
        if self
            .advice
            .cached
            .as_ref()
            .is_none_or(|(weak, name, _)| !weak.ptr_eq(&key) || name != slug)
        {
            self.advice.cached = Some((key, slug.into(), advisor::summarize(&ds, slug)));
        }
        if let Some((_, _, e)) = &self.advice.cached {
            ui.add_space(10.);
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.;
                    heading(
                        ui,
                        if e.caught > 0 {
                            tr("检查失败信号后的验证步骤")
                        } else if e.total > 0 {
                            tr("先建立可核验的通过条件")
                        } else {
                            tr("先补充一个代表性任务")
                        },
                        17.,
                    );
                    muted(
                        ui,
                        msg!(
                            "{} 场有事件 · {} 场有失败信号 · {} 场仅补录预期",
                            e.total,
                            e.caught,
                            e.expected_only
                        ),
                    );
                    muted(
                        ui,
                        msg!(
                            "{} 终验通过    {} 未通过    {} 待核验",
                            e.passed,
                            e.failed,
                            e.total - e.passed - e.failed
                        ),
                    );
                });
                if text(&s["version"]).is_empty() {
                    ui.colored_label(pal().warn, tr("当前来源没有可用指纹，先检查安装位置。"));
                } else {
                    ui.label(tr(e.next_step()));
                }
                muted(
                    ui,
                    tr("同名来源可能共享记录。当前版本不能代表过去实际加载的版本。"),
                );
            });
        }
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            ui.add_enabled_ui(!text(&s["version"]).is_empty(), |ui| {
                if primary(ui, tr("按段改写")) {
                    self.start_sections(s)
                }
                if outline(ui, tr("编辑为独立草稿")) {
                    self.edit(s)
                }
            });
            if self.data.config["assistant"] != "" && outline(ui, tr("分析改进方向")) {
                self.run_advisor();
            }
            if outline(ui, tr("手动交换")) && !self.advice.resume_running() {
                self.begin_preview(true);
                self.advice.prepare(&self.data, &self.nav);
            }
            if outline(ui, tr("新建实验")) {
                self.go(Page::Labs);
            }
            if outline(ui, tr("检查上游")) {
                self.open_upstream()
            }
            if link(ui, tr("查看安装位置")) {
                self.go(Page::Library);
                self.nav.tab = 3
            }
        });
        let drafts = ds
            .skills
            .iter()
            .filter(|x| {
                x["slug"] == slug
                    && x["id"] != s["id"]
                    && x["locations"][0]["scope"] == "草稿"
                    && x["archived"] != true
                    && !text(&x["version"]).is_empty()
            })
            .collect::<Vec<_>>();
        if !drafts.is_empty() {
            section(ui);
            sub(ui, tr("同名候选草稿"));
            for d in drafts.into_iter().take(8) {
                ui.horizontal_wrapped(|ui| {
                    ui.monospace(short(&d["version"]));
                    if d["version"] == s["version"] {
                        muted(ui, tr("与当前内容相同"))
                    } else if outline(ui, tr("对照当前版本与草稿")) {
                        self.lab.compare_version(text(&s["id"]), text(&d["id"]));
                        self.go(Page::Labs)
                    }
                    if link(ui, tr("比较整包"))
                        && let Some(i) = ds.skills.iter().position(|x| x["id"] == d["id"])
                    {
                        self.open(Dialog::Diff(i));
                    }
                });
            }
        }
        if let Some(exp) = self
            .home
            .latest
            .as_ref()
            .filter(|e| e.plan["skill"] == slug)
        {
            section(ui);
            sub(ui, tr("历史对照"));
            ui.label(text(&exp.plan["name"]));
            muted(ui, exp.result());
            if outline(ui, tr("查看报告")) {
                self.open_latest();
            }
        }
        section(ui);
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("最近的会话"));
            if link(ui, tr("跨端对比  →")) {
                self.go(Page::Compare)
            }
            if link(ui, tr("查看全部会话  →")) {
                self.go(Page::Replay);
                self.nav.mode = 1;
                self.nav.focus = slug.into();
            }
        });
        let ids = self.ids(slug);
        let selected = ids.iter().take(5).copied().collect::<Vec<_>>();
        self.records(ui, slug, &selected)
    }

    fn prompt_editor(&mut self, ui: &mut Ui) {
        let ready = self.advisor_skill(ui);
        ui.horizontal_wrapped(|ui| {
            if link(ui, tr("载入本机对照样本")) {
                if let Some(e) = self.home.latest.as_ref().filter(|e| {
                    e.plan["comparison"] == "prompt"
                        && e.plan["cases"][0]["candidateTask"].is_string()
                }) {
                    self.nav.id = e.id.clone();
                    self.advice.task = text(&e.plan["cases"][0]["task"]).into();
                    self.advice
                        .replace_prompt(text(&e.plan["cases"][0]["candidateTask"]).into());
                    self.advice.results = None;
                } else {
                    self.note(tr(
                        "最近一次实验没有可用的 Prompt 对照，可从用例库选择任务。",
                    ));
                }
            }
            if link(ui, tr("从用例库选择")) {
                self.choose_advice_case();
            }
        });
        ui.add_space(12.);
        self.prompt_archive(ui, ready);
        ui.add_space(6.);
        // Reduce only the minimum height. Longer prompts still grow with the text.
        let rows = if ui.ctx().screen_rect().height() <= 710. {
            5
        } else {
            10
        };
        let mut column = |ui: &mut Ui, side: usize| {
            sub(
                ui,
                if side == 0 {
                    tr("原始任务")
                } else {
                    tr("候选 Prompt")
                },
            );
            ui.add_space(7.);
            let value = if side == 0 {
                &mut self.advice.task
            } else {
                &mut self.advice.prompt
            };
            if ui
                .add(
                    TextEdit::multiline(value)
                        .id_salt(("prompt-editor", side))
                        .char_limit(2000)
                        .desired_width(f32::INFINITY)
                        .desired_rows(rows)
                        .margin(14.)
                        .hint_text(if side == 0 {
                            tr("输入需要优化的 Prompt")
                        } else {
                            tr("在这里编辑改写稿，或使用本机 Agent 改写。")
                        }),
                )
                .changed()
                && side == 0
            {
                self.advice.results = None;
            }
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if side == 0 {
                    if outline(ui, tr("按当前任务改写")) {
                        self.run_advisor();
                    }
                    if outline(ui, tr("生成本地提纲")) {
                        let task = self.advice.task.trim();
                        if task.is_empty() {
                            self.note(tr("请先输入任务描述"))
                        } else {
                            let mut answer = format!("{task}\n\n");
                            for (words, append) in [
                                (
                                    &["范围", "输入", "来源", "对象"][..],
                                    tr("先核对输入对象与处理范围，资料不足时列出缺失项。"),
                                ),
                                (
                                    &["不要", "禁止", "只读", "授权"][..],
                                    tr("仅执行已明确授权的操作，保留范围外的原始内容。"),
                                ),
                                (
                                    &["核对", "验收", "验证", "校验"][..],
                                    tr("交付前按原任务逐项核对完成情况，说明验证依据。"),
                                ),
                                (
                                    &["异常", "失败", "未完成"][..],
                                    tr("遇到未完成项，说明原因和下一步。"),
                                ),
                            ] {
                                if !words.iter().any(|w| {
                                    task.contains(w)
                                        || task.to_lowercase().contains(&tr(w).to_lowercase())
                                }) {
                                    answer.push('\n');
                                    answer.push_str(append)
                                }
                            }
                            if answer.trim() == task {
                                self.note(tr("原任务已含范围、约束、验证和异常处理，可直接编辑。"))
                            }
                            if answer.trim().chars().count() > 2000 {
                                self.note(tr("候选任务超过 2,000 字，请先缩短原任务。"));
                            } else {
                                self.advice.replace_prompt(answer.trim().to_string());
                            }
                        }
                    }

                    if link(ui, tr("改技能指令")) {
                        self.nav.tab = 2;
                    }
                } else {
                    if self.advice.prior_prompt.is_some() && link(ui, tr("撤销替换")) {
                        self.advice.prompt = self.advice.prior_prompt.take().unwrap_or_default();
                    }
                    ui.add_enabled_ui(!self.advice.prompt.trim().is_empty(), |ui| {
                        if outline(ui, tr("复制改写稿")) {
                            ui.ctx().copy_text(self.advice.prompt.clone());
                            self.note(tr("已复制改写稿"));
                        }
                        if ready && link(ui, tr("存为用例")) {
                            self.lab.save_prompt_case(&self.nav.id, &self.advice.prompt);
                            self.go(Page::Labs);
                        }
                        if ready && primary(ui, tr("拿去做对照")) {
                            if self.advice.task.trim().is_empty()
                                || self.advice.task.trim() == self.advice.prompt.trim()
                            {
                                self.note(tr("请填写两份不同的任务描述"));
                            } else {
                                self.lab.compare_prompt(
                                    &self.nav.id,
                                    &self.advice.task,
                                    &self.advice.prompt,
                                );
                                self.go(Page::Labs)
                            }
                        }
                    });
                }
            });
        };
        if ui.available_width() > 715. {
            ui.columns(2, |cols| {
                for (i, col) in cols.iter_mut().enumerate() {
                    column(col, i);
                }
            });
        } else {
            column(ui, 0);
            ui.add_space(14.);
            column(ui, 1);
        }
        section(ui);
        if let Some(e) = self.home.latest.as_ref().filter(|e| {
            e.id == self.nav.id
                && e.plan["cases"][0]["task"] == self.advice.task
                && e.plan["cases"][0]["candidateTask"] == self.advice.prompt
        }) {
            ui.label(e.result());
            if outline(ui, tr("查看实验")) {
                self.open_latest();
            }
        } else {
            muted(
                ui,
                tr("内容变更后需重新对照。建议同时保留原始目标与验收条件，每次只改一个因素。"),
            );
        }
    }
}

enum Follow {
    Source(Target, Option<i64>),
    Rewrite(String),
    Revise,
}

impl App {
    pub(super) fn advice_dialog(&mut self, ctx: &Context) {
        let background = self.advice.job.is_some() && self.advice.mode.is_none();
        self.advice.receive(ctx);
        if background && self.advice.job.is_none() {
            let message = if !self.advice.error.is_empty() {
                self.advice.error.clone()
            } else if !self.advice.status.is_empty() {
                self.advice.status.clone()
            } else {
                tr("分析完成，可在「智能优化」的分析记录中查看。").into()
            };
            self.advice.dismiss();
            self.note(message);
        }
        let Some(view) = self.advice.mode else {
            if let Some(job) = &self.advice.job {
                let label = msg!(
                    "{} · 运行中 · {} 秒",
                    job.source,
                    job.started.elapsed().as_secs()
                );
                egui::Area::new(Id::new("advisor-running"))
                    .order(Order::Foreground)
                    .anchor(Align2::RIGHT_BOTTOM, vec2(-22., -22.))
                    .show(ctx, |ui| {
                        if primary(ui, &label) {
                            self.advice.resume_running();
                        }
                    });
            }
            return;
        };
        let (heading_text, width) = match view {
            Panel::Settings => (tr("分析 Agent"), 530.),
            Panel::Preview => (tr("本次分析范围"), 620.),
            Panel::Manual => (tr("交给自己的 Agent"), 610.),
            Panel::Results => (tr("分析建议"), 610.),
            Panel::History => (tr("分析记录"), 560.),
            Panel::Cases => (tr("选择脱敏用例"), 520.),
            Panel::Sections => (tr("选择指令段落"), 660.),
            Panel::Edit => (tr("逐段核对修改"), 690.),
            Panel::Diff => (tr("SKILL.md 全文差异"), 790.),
            Panel::Prompts => (tr("本机 Prompt 版本"), 620.),
        };
        let mut close = false;
        let mut follow = None;
        let drawer = !matches!(view, Panel::Settings | Panel::Cases);
        let id = Id::new(("advisor-modal", drawer));
        let screen = ctx.screen_rect();
        let area = Modal::default_area(id);
        let modal = Modal::new(id)
            .area(if drawer { area.anchor(Align2::RIGHT_CENTER, Vec2::ZERO) } else { area })
            .backdrop_color(C::from_rgba_unmultiplied(12, 32, 25, 72))
            .frame(Frame::new().fill(pal().panel).inner_margin(24).corner_radius(if drawer { 0 } else { 14 }))
            .show(ctx, |ui| {
                // Area remembers the previous content size. A short connection
                // progress row must not become the next form's scroll limit.
                if drawer {
                    ui.set_height(screen.height() - 48.);
                } else {
                    ui.set_max_height(screen.height() - 48.);
                }
                ui.set_width((screen.width() - 74.).min(width));
                ui.horizontal(|ui| {
                    heading(ui, heading_text, 21.);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if link(ui, if self.advice.job.is_some() { tr("后台运行") } else { tr("关闭  ×") }) {
                            close = true
                        }
                        if view == Panel::Results && link(ui, tr("分析记录")) {
                            self.advice_history()
                        }
                    });
                });
                if self.advice.discard_revision && matches!(view,Panel::Edit|Panel::Diff){
                    ui.horizontal_wrapped(|ui|{
                        ui.colored_label(pal().warn,tr("当前修改尚未保存，关闭后会丢失。"));
                        if link(ui,tr("继续编辑")){self.advice.discard_revision=false;}
                        if outline(ui,tr("放弃修改")){self.advice.editor=None;close=true;}
                    });
                }
                ui.add_space(7.);
                ScrollArea::vertical()
                    .id_salt(("advisor", std::mem::discriminant(&view)))
                    .max_height(if drawer { screen.height() - 114. } else { screen.height() * 0.68 })
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        if let Some((source, elapsed)) = self.advice.job.as_ref().map(|job| (job.source, job.started.elapsed().as_secs())) {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(msg!("等待 {source} 响应  ·  {elapsed} 秒", source, elapsed));
                                if let Some(job) = &self.advice.job {
                                    if job.stop.load(Ordering::Relaxed) {
                                        muted(ui, tr("正在取消…"))
                                    } else if outline(ui, tr("取消运行")) {
                                        job.stop.store(true, Ordering::Relaxed);
                                    }
                                }
                            });
                            muted(ui, tr("可切换到后台继续工作。取消会停止本机进程，已发送的请求无法撤回。"));
                        } else {
                            match view {
                                Panel::Settings => close |= self.advisor_settings(ui),
                                Panel::Preview => self.advisor_preview(ui),
                                Panel::Manual => self.advisor_import(ui),
                                Panel::Results => follow = self.advisor_report(ui),
                                Panel::History => self.report_history(ui),
                                Panel::Prompts => close |= self.prompt_versions(ui),
                                Panel::Sections|Panel::Edit|Panel::Diff => close |= self.revision_panel(ui,view),
                                Panel::Cases => {
                                    muted(ui, tr("仅显示当前技能的用例。选择后带入任务，替换当前输入及候选稿。"));
                                    if self.advice.cases.is_empty() {
                                        ui.label(tr("暂时没有用例，可以直接输入任务。"));
                                    }
                                    for case in &self.advice.cases {
                                        ui.separator();
                                        if link(ui, text(&case["name"])) {
                                            self.advice.versions.purpose.clear();
                                            self.advice.task = text(&case["task"]).into();
                                            self.advice.prior_prompt = Some(std::mem::take(&mut self.advice.prompt));
                                            self.advice.results = None;
                                            close = true
                                        }
                                        muted(ui, truncate(text(&case["task"]), 90));
                                    }
                                }
                            }
                        }
                        if !self.advice.status.is_empty() {
                            ui.colored_label(pal().accent, &self.advice.status);
                        }
                        if !self.advice.error.is_empty() {
                            ui.colored_label(pal().bad, tr(&self.advice.error));
                        }
                    });
            });
        if close || modal.should_close() || follow.is_some() {
            if matches!(view, Panel::Edit | Panel::Diff)
                && self
                    .advice
                    .editor
                    .as_ref()
                    .is_some_and(revision::Editor::dirty)
            {
                self.advice.discard_revision = true;
                return;
            }
            if self.advice.job.is_some() {
                self.advice.mode = None;
            } else {
                self.advice.dismiss()
            }
        }
        if let Some(action) = follow {
            self.follow_advice(action)
        }
    }
    fn advisor_settings(&mut self, ui: &mut Ui) -> bool {
        let a = &mut self.advice;
        muted(
            ui,
            if a.connections.legacy {
                tr("沿用本机登录，无需填写密钥。切换后自动记住选择。")
            } else {
                tr("沿用本机登录。切换仅用于本次分析，默认助手可在设置中更改。")
            },
        );
        ui.add_space(12.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            a.select_agent(ui, &self.db);
        });
        ui.add_space(8.);
        muted(
            ui,
            tr("测试只发送一条短指令。可能访问 Agent 已配置的云端模型并消耗额度。"),
        );
        ui.add_space(10.);
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            if a.active().is_some() && outline(ui, tr("测试连接")) {
                a.start(true)
            }
            if a.job.is_none() && link(ui, tr("重新检测")) {
                a.error.clear();
                a.status.clear();
                a.discover_async(ui.ctx());
            }
            if a.job.is_none()
                && primary(
                    ui,
                    if a.resume_preview {
                        tr("返回预览")
                    } else {
                        tr("完成")
                    },
                )
            {
                if a.resume_preview {
                    a.open(Panel::Preview);
                    a.resume_preview = false;
                } else {
                    close = true;
                }
            }
        });
        close
    }
    fn advisor_preview(&mut self, ui: &mut Ui) {
        let a = &mut self.advice;
        if a.manual_only {
            if a.from_report && !a.connections.disabled && a.needs_reconnect() {
                ui.colored_label(pal().warn, tr("助手连接不可用，已保留本次实验反馈。"));
            }
            muted(
                ui,
                tr("手动交换仅在本机准备请求。请核对内容后自行复制，不会调用助手。"),
            );
        } else {
            a.select_agent(ui, &self.db);
        }
        ui.add_space(8.);
        ui.separator();
        ui.add_space(6.);
        let current = (a.scope, a.descriptions, a.instructions);
        let mut refresh = false;
        ui.horizontal_wrapped(|ui| {
            ComboBox::from_id_salt("analysis-scope")
                .selected_text(tr(a.scope.label()))
                .width(158.)
                .show_ui(ui, |ui| {
                    for s in Scope::ALL {
                        ui.selectable_value(&mut a.scope, s, tr(s.label()));
                    }
                });
            if a.scope == Scope::Revise {
                if outline(
                    ui,
                    if a.instructions {
                        tr("重选指令段落")
                    } else {
                        tr("选择指令段落")
                    },
                ) && let Some(skill) = self.data.skills.iter().find(|s| s["id"] == self.nav.id)
                    && let Err(e) = a.choose_sections(skill, true)
                {
                    a.error = e.to_string();
                }
                if a.instructions && link(ui, tr("移除段落")) {
                    a.instructions = false;
                }
            } else if matches!(a.scope, Scope::Library | Scope::Pick) {
                ui.checkbox(&mut a.descriptions, tr("附技能说明节选"));
            }
        });
        if a.scope == Scope::Library && !self.data.categories.is_empty() {
            let name = a
                .category
                .as_ref()
                .map(|k| {
                    self.data
                        .categories
                        .get(k)
                        .map(String::as_str)
                        .unwrap_or(tr("未分类"))
                })
                .unwrap_or(tr("全部分类"));
            ComboBox::from_id_salt("analysis-category")
                .selected_text(truncate(name, 20))
                .width(200.)
                .show_ui(ui, |ui| {
                    refresh |= ui
                        .selectable_value(&mut a.category, None, tr("全部分类"))
                        .changed();
                    refresh |= ui
                        .selectable_value(&mut a.category, Some(String::new()), tr("未分类"))
                        .changed();
                    for (k, name) in &self.data.categories {
                        refresh |= ui
                            .selectable_value(&mut a.category, Some(k.clone()), name)
                            .changed();
                    }
                });
        }
        if a.scope == Scope::Rewrite && a.from_report {
            ui.add_space(8.);
            sub(ui, tr("继续优化 Prompt"));
            muted(ui, tr("原始任务"));
            ui.label(&a.task);
            muted(ui, tr("上一次改写稿"));
            ui.label(&a.prompt);
            muted(ui, tr("实验反馈"));
            if ui
                .add(
                    TextEdit::multiline(&mut a.excerpt)
                        .char_limit(1000)
                        .desired_rows(3)
                        .desired_width(f32::INFINITY),
                )
                .changed()
            {
                refresh = true;
            }
        }
        if a.scope == Scope::Revise {
            CollapsingHeader::new(if a.from_report {
                tr("核对实验反馈 · 仅带入一组验收记录")
            } else {
                tr("补充脱敏指令或改进目标（可选）")
            })
            .default_open(a.from_report || !a.excerpt.is_empty())
            .show(ui, |ui| {
                if ui
                    .add(
                        TextEdit::multiline(&mut a.excerpt)
                            .char_limit(1000)
                            .desired_width(f32::INFINITY)
                            .desired_rows(2)
                            .hint_text(tr("粘贴需要改进的步骤，避免粘贴凭据和个人信息。")),
                    )
                    .changed()
                {
                    a.preview = None;
                }
            });
            if a.preview.is_none() && outline(ui, tr("更新预览")) {
                refresh = true
            }
        }
        if refresh || current != (a.scope, a.descriptions, a.instructions) {
            a.prepare(&self.data, &self.nav)
        }
        if a.scope.needs_task() && a.preview.is_none() {
            ui.label(tr("输入脱敏任务"));
            if ui
                .add(
                    TextEdit::multiline(&mut a.task)
                        .char_limit(2000)
                        .desired_width(f32::INFINITY)
                        .desired_rows(3),
                )
                .changed()
            {
                a.results = None;
                a.replace_prompt(String::new());
            }
            if outline(ui, tr("生成预览")) {
                a.prepare(&self.data, &self.nav)
            }
        }
        if let Some(packet) = a.preview.as_ref() {
            ui.add_space(7.);
            let selected = a
                .active()
                .map(|agent| agent.kind)
                .filter(|_| !a.manual_only);
            let evidence = &packet.snapshot["evidence"]["E1"];
            let summary = match packet.scope {
                Scope::Revise => msg!(
                    "{}  ·  {} 条同名会话  ·  {} 条有失败信号",
                    truncate(text(&evidence["skill"]), 36),
                    evidence["sameName"]["threads"],
                    evidence["sameName"]["failureSignal"]
                ),
                Scope::Library => msg!(
                    "{} 个条目  ·  {} 个样本",
                    evidence["entries"],
                    packet.links.len().saturating_sub(1)
                ),
                Scope::Session => msg!(
                    "{}  ·  {} 个技能",
                    text(&evidence["agent"]),
                    packet.links.len()
                ),
                Scope::Pick => {
                    msg!("任务与 {} 个匹配技能", packet.links.len().saturating_sub(1))
                }
                Scope::Rewrite => truncate(text(&evidence["task"]), 62),
            };
            Frame::new()
                .fill(pal().soft)
                .inner_margin(12)
                .corner_radius(10)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(summary).color(pal().text).size(15.));
                    if let Some(sections) = evidence["sections"].as_object() {
                        for (handle, body) in sections {
                            ui.add(
                                Label::new(format!("{handle}　{}", truncate(text(body), 90)))
                                    .wrap(),
                            );
                        }
                    }
                    if evidence["truncated"] == true {
                        muted(ui, tr("正文已截取前 6,000 个字符。"))
                    }
                    ui.collapsing(tr("核对脱敏摘要与指令"), |ui| {
                        ScrollArea::vertical()
                            .id_salt("advice-snapshot")
                            .max_height((ui.ctx().screen_rect().height() * 0.23).min(180.))
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    Label::new(
                                        RichText::new(&a.preview_text).monospace().size(13.),
                                    )
                                    .wrap()
                                    .selectable(true),
                                );
                                ui.separator();
                                ui.label(packet.instructions_for(selected == Some(Kind::FreeHand)));
                            });
                    });
                });
            ui.add_space(6.);
            if !a.manual_only {
                muted(
                    ui,
                    tr("不附原始会话。请核对敏感内容，提交后可能使用云端模型并消耗额度。"),
                );
            }
            ui.add_space(8.);
            ui.horizontal_wrapped(|ui| {
                if let Some(kind) = selected
                    && primary(ui, &msg!("用 {} 分析", kind.name()))
                {
                    a.start(false);
                }
                if a.job.is_none() && outline(ui, tr("手动交给 Agent")) {
                    a.open(Panel::Manual)
                }
            });
        }
    }
    fn advisor_import(&mut self, ui: &mut Ui) {
        let a = &mut self.advice;
        let Some(q) = &a.preview else { return };
        ui.label(tr(
            "将核对过的摘要和指令复制给你选择的 Agent，再粘贴返回的 JSON。",
        ));
        muted(
            ui,
            tr("粘贴前请检查目标应用的隐私和工具权限。工作台不会代你提交。"),
        );
        ui.horizontal_wrapped(|ui| {
            if outline(ui, tr("复制分析请求")) {
                ui.ctx().copy_text(q.manual_request());
                a.status = tr("已复制，请核实接收方。").into();
            }
        });
        ui.add(
            TextEdit::multiline(&mut a.incoming)
                .char_limit(65536)
                .desired_width(f32::INFINITY)
                .desired_rows(7)
                .hint_text(tr("粘贴包含 findings 列表和证据编号的 JSON")),
        );
        let mut parsed = None;
        ui.horizontal_wrapped(|ui| {
            if link(ui, tr("返回预览")) {
                a.mode = Some(Panel::Preview);
                a.status.clear();
                a.error.clear();
            }
            if primary(ui, tr("核对证据并查看")) {
                parsed = Some(advisor::parse(q, &a.incoming))
            }
        });
        match parsed {
            Some(Ok(v)) => a.finish(v, tr("手动导入").into()),
            Some(Err(e)) => a.error = e.to_string(),
            None => {}
        }
    }
    fn report_history(&mut self, ui: &mut Ui) {
        muted(
            ui,
            tr("仅在本次打开 MySkills 期间保留最近 10 次分析，关闭应用后清除。"),
        );
        if self.advice.reports.is_empty() {
            ui.add_space(35.);
            sub(ui, tr("暂无分析记录"));
            if primary(ui, tr("用 AI 分析")) {
                self.run_advisor()
            }
            return;
        }
        let mut selected = None;
        let mut remove = None;
        for (i, report) in self.advice.reports.iter().enumerate() {
            section(ui);
            ui.horizontal(|ui| {
                sub(ui, tr(report.input.scope.label()));
                muted(
                    ui,
                    msg!("{} · {} 条建议", report.source, report.findings.len()),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    muted(ui, shown(&json!(report.time)))
                });
            });
            if let Some(first) = report.findings.first() {
                ui.label(truncate(&first.observation, 96));
            }
            ui.horizontal(|ui| {
                if outline(ui, tr("查看报告")) {
                    selected = Some(i);
                }
                if link(ui, tr("移除")) {
                    remove = Some(i);
                }
            });
        }
        if let Some(i) = selected {
            self.advice.report_index = i;
            self.advice.open(Panel::Results);
        } else if let Some(i) = remove {
            self.advice.reports.remove(i);
        }
    }
    fn advisor_report(&self, ui: &mut Ui) -> Option<Follow> {
        let report = self.advice.reports.get(self.advice.report_index)?;
        let mut next = None;
        let is_old = !report.basis.ptr_eq(&Arc::downgrade(&self.data));
        let input = &report.input;
        muted(
            ui,
            format!(
                "{}  ·  {}  ·  {}",
                tr(input.scope.label()),
                report.source,
                shown(&json!(report.time))
            ),
        );
        if is_old {
            ui.colored_label(
                pal().warn,
                tr("本机索引已刷新。以下为历史快照，请先重新核对。"),
            );
        }
        muted(
            ui,
            tr("建议由模型生成，引用只校验证据编号。采纳建议不会替代人工验收。"),
        );
        ui.collapsing(tr("核对输入摘要"), |ui| {
            ui.add(
                Label::new(input.snapshot.to_string())
                    .wrap()
                    .selectable(true),
            );
        });
        for (idx, item) in report.findings.iter().enumerate() {
            section(ui);
            ui.push_id(idx, |ui| {
                ui.add(Label::new(em(&item.observation, 16.)).wrap());
                muted(ui, msg!("待核实　{}", item.gap));
                ui.add(Label::new(&item.action).wrap());
                ui.horizontal_wrapped(|ui| {
                    for reference in &item.refs {
                        let target = &input.links[reference];
                        let data = &input.snapshot["evidence"][reference];
                        let key = format!("{reference} · {}", truncate(text(&data["skill"]), 28));
                        match target {
                            Target::Overview | Target::Task => {
                                muted(
                                    ui,
                                    format!(
                                        "{reference} · {}",
                                        if matches!(target, Target::Task) {
                                            tr("任务")
                                        } else {
                                            tr("汇总")
                                        }
                                    ),
                                );
                            }
                            _ => {
                                let title = if let Target::Session { .. } = target {
                                    let subject = if input.scope == Scope::Revise {
                                        format!(
                                            "{reference} · {} · {}",
                                            text(&data["agent"]),
                                            text(&data["thread"])
                                        )
                                    } else {
                                        key
                                    };
                                    msg!(
                                        "{subject} · 第 {} 轮",
                                        subject,
                                        data["failureTurn"]
                                            .as_i64()
                                            .or_else(|| data["turn"].as_i64())
                                            .unwrap_or(1)
                                    )
                                } else {
                                    key
                                };
                                if link(ui, &title) {
                                    next = Some(Follow::Source(
                                        target.clone(),
                                        data["failureTurn"]
                                            .as_i64()
                                            .or_else(|| data["turn"].as_i64()),
                                    ))
                                }
                            }
                        }
                    }
                });
                if !item.draft.is_empty() || !item.prompt.is_empty() {
                    panel().show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        let draft = !item.draft.is_empty();
                        let body = if draft { &item.draft } else { &item.prompt };
                        ui.add(Label::new(body).wrap().selectable(true));
                        if draft {
                            if let Some(i) = item.section {
                                muted(ui, msg!("拟替换第 {} 段 · 尚未采纳", i + 1));
                            } else {
                                muted(ui, tr("未关联原文段落。请先选段再改写。"));
                            }
                        } else if catalog::key(&self.advice.task) == input.task_key {
                            if outline(ui, tr("作为候选 Prompt")) {
                                next = Some(Follow::Rewrite(body.clone()))
                            }
                        } else {
                            muted(ui, tr("原任务已更改，需重新分析。"))
                        }
                    });
                }
            });
        }
        if report.findings.iter().any(|f| f.section.is_some()) && primary(ui, tr("逐段核对修改"))
        {
            next = Some(Follow::Revise);
        }
        next
    }
    fn follow_advice(&mut self, action: Follow) {
        match action {
            Follow::Source(Target::Skill { id, .. }, _) => {
                if let Some(s) = self.data.skills.iter().find(|x| x["id"] == id) {
                    let archived = s["archived"] == true;
                    self.go(Page::Library);
                    self.nav.id = id;
                    if archived {
                        self.nav.filter = "已归档".into()
                    }
                } else {
                    self.note(tr("本机已找不到这个来源，请先扫描。"))
                }
            }
            Follow::Source(Target::Session { sid, slug }, turn) => {
                if self.data.sessions.iter().any(|r| r["id"] == sid) {
                    self.session(&sid, &slug);
                    if let Some(n) = turn {
                        self.replay.focus_event(&sid, &slug, n);
                    }
                } else {
                    self.note(tr("会话记录已更新，请重新分析。"))
                }
            }
            Follow::Source(_, _) => {}
            Follow::Rewrite(p) => {
                self.advice.replace_prompt(p);
                if self.nav.page != Page::Organize {
                    self.open_organizer(Page::Organize)
                }
                self.nav.tab = 3;
            }
            Follow::Revise => {
                let target = self
                    .advice
                    .reports
                    .get(self.advice.report_index)
                    .and_then(|r| r.input.links.get("E1"));
                let Some(Target::Skill { id, version }) = target else {
                    return;
                };
                let ds = self.data.clone();
                let Some(s) = ds
                    .skills
                    .iter()
                    .find(|x| x["id"] == *id && x["version"] == *version && !version.is_empty())
                else {
                    self.note(tr("目标内容已更改或不可用，请重新分析。"));
                    return;
                };
                let id = id.clone();
                if self.nav.page != Page::Organize {
                    self.open_organizer(Page::Organize)
                }
                self.nav.tab = 2;
                self.nav.id = id;
                if let Err(e) = self.advice.load_proposals(s) {
                    self.note(e.to_string());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn agent_settings_regain_full_height_after_connection_test() -> Result<()> {
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("home"))?;
        let db = Store::new(root.path().join("home"), root.path().join("state"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        let ctx = Context::default();
        let mut app = App::new(&ctx, db, Dataset::default(), false);
        app.advice.configured = true;
        app.advice.local_agents = [Kind::Codex, Kind::FreeHand, Kind::Pi]
            .into_iter()
            .map(|kind| Agent {
                kind,
                path: "fixture".into(),
            })
            .collect();
        let mut time = 0.;
        let mut render = |app: &mut App, size: Vec2| {
            time += 0.1;
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
                    time: Some(time),
                    ..Default::default()
                },
                |ctx| app.advice_dialog(ctx),
            )
        };
        for (dark, size, kind) in [
            (true, vec2(960., 660.), Kind::FreeHand),
            (false, vec2(1360., 868.), Kind::Codex),
            (true, vec2(1360., 868.), Kind::Pi),
        ] {
            style::apply(&ctx, dark, false);
            app.advice.selected = Some(kind);
            app.configure_advisor();
            for _ in 0..3 {
                render(&mut app, size);
            }
            let (tx, rx) = channel();
            app.advice.job = Some(Job {
                rx,
                stop: Arc::new(AtomicBool::new(false)),
                probe: true,
                source: kind.name(),
                started: Instant::now(),
            });
            for _ in 0..3 {
                render(&mut app, size);
            }
            let reply = match kind {
                Kind::Pi => Err(anyhow::anyhow!("登录失效，请重新登录后再试。")),
                _ => Ok(Vec::new()),
            };
            tx.send(reply).unwrap();
            for _ in 0..3 {
                render(&mut app, size);
            }
            let out = render(&mut app, size);
            assert!(app.advice.job.is_none());
            let feedback = if kind == Kind::Pi {
                &app.advice.error
            } else {
                &app.advice.status
            };
            assert!(!feedback.is_empty());
            for label in [
                "Codex",
                "FreeHand",
                "Pi",
                "测试连接",
                "重新检测",
                "完成",
                feedback,
            ] {
                let (bounds, clip) = out
                    .shapes
                    .iter()
                    .find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.job.text == label => {
                            Some((Rect::from_min_size(t.pos, t.galley.size()), s.clip_rect))
                        }
                        _ => None,
                    })
                    .unwrap_or_else(|| panic!("missing {label} at {size:?}"));
                assert!(
                    clip.contains_rect(bounds),
                    "{label} clipped at {size:?}: {bounds:?} in {clip:?}"
                );
            }
        }
        Ok(())
    }

    #[test]
    fn background_reports_keep_frozen_input_and_drop_cancelled_results() {
        let mut ui = AdviceUi::default();
        let ctx = Context::default();
        let ds = Arc::new(Dataset::default());
        ui.scope = Scope::Rewrite;
        ui.from_report = true;
        ui.prompt = "Check a@example.com".into();
        ui.excerpt = "Review /Users/sample/private/file".into();
        for i in 0..12 {
            ui.task = format!("request-{i}");
            ui.prepare(&ds, &Nav::default());
            assert!(!ui.preview_text.contains("a@example.com"));
            assert!(!ui.preview_text.contains("/Users/sample"));
            let (tx, rx) = channel();
            ui.job = Some(Job {
                rx,
                stop: Arc::new(AtomicBool::new(i == 11)),
                probe: false,
                source: "Codex",
                started: Instant::now(),
            });
            ui.mode = None;
            tx.send(Ok(Vec::new())).unwrap();
            ui.receive(&ctx);
            assert!(ui.job.is_none());
        }
        assert_eq!(ui.reports.len(), 10);
        assert_eq!(
            ui.reports[0].input.snapshot["evidence"]["E1"]["task"],
            "request-10"
        );
        assert_eq!(
            ui.reports[9].input.snapshot["evidence"]["E1"]["task"],
            "request-1"
        );
        assert!(ui.status.contains("取消"));
    }

    fn clicker(ctx: &Context) -> impl FnMut(&mut App, &str) + '_ {
        let mut time = 0.;
        let mut frame = move |app: &mut App, events| {
            time += 0.08;
            ctx.run(
                RawInput {
                    events,
                    time: Some(time),
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                    ..Default::default()
                },
                |ctx| app.render(ctx),
            )
        };
        move |app: &mut App, caption: &str| {
            frame(app, vec![]);
            frame(app, vec![]);
            let view = frame(app, vec![]);
            let p = view
                .shapes
                .iter()
                .find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.job.text == caption => {
                        let bounds = Rect::from_min_size(t.pos, t.galley.size());
                        assert!(
                            s.clip_rect.expand(1.).contains_rect(bounds),
                            "{caption} at {bounds:?} cut by {:?}",
                            s.clip_rect
                        );
                        Some(bounds.center())
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("expected {caption}"));
            for pressed in [true, false] {
                frame(
                    app,
                    vec![
                        Event::PointerMoved(p),
                        Event::PointerButton {
                            pos: p,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                );
            }
        }
    }

    #[test]
    fn prompt_versions_reopen_compare_and_discard_without_model_calls() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("home");
        let skill = home.join(".agents/skills/alpha");
        fs::create_dir_all(&skill)?;
        fs::write(skill.join("SKILL.md"), "检查表格")?;
        let db = Store::new(home, root.path().join("state"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        db.inventory()?;
        let ctx = Context::default();
        let mut click = clicker(&ctx);
        let app = || {
            let mut app = App::new(&ctx, db.clone(), db.load()?, false);
            app.start_at("prompt", Some("alpha"));
            Result::<App>::Ok(app)
        };
        let mut first = app()?;
        let skill_id = first.nav.id.clone();
        first.advice.versions.purpose = "表格交付".into();
        first.advice.task = "生成文档".into();
        first.advice.prompt = "生成文档并回读".into();
        click(&mut first, "存为本机版本");
        assert_eq!(advisor::rewrite::Prompt::list(&db, &skill_id)?.len(), 1);
        drop(first);
        let mut reopened = app()?;
        style::apply(&ctx, true, false);
        click(&mut reopened, "本机版本");
        click(&mut reopened, "载入并编辑");
        assert_eq!(reopened.advice.versions.purpose, "表格交付");
        assert_eq!(reopened.advice.task, "生成文档");
        assert_eq!(reopened.advice.prompt, "生成文档并回读");
        click(&mut reopened, "本机版本");
        click(&mut reopened, "直接对照");
        assert_eq!(reopened.nav.page, Page::Labs);
        assert!(reopened.advice.job.is_none());
        reopened.begin_revision(&skill_id, "缺少回读");
        assert_eq!(reopened.nav.tab, 2);
        click(&mut reopened, "按段改写");
        assert_eq!(reopened.advice.excerpt, "缺少回读");
        assert!(reopened.advice.job.is_none() && reopened.advice.preview.is_none());
        click(&mut reopened, "关闭  ×");
        reopened.nav.tab = 3;
        click(&mut reopened, "本机版本");
        click(&mut reopened, "移除版本");
        click(&mut reopened, "确认移除");
        assert!(advisor::rewrite::Prompt::list(&db, &skill_id)?.is_empty());
        Ok(())
    }
    #[test]
    fn advisor_clicks_keep_proposals_separate_from_installed_files() -> Result<()> {
        let root = tempfile::tempdir()?;
        let home = root.path().join("home");
        let installed = home.join(".agents/skills/alpha");
        fs::create_dir_all(&installed)?;
        let body = "---\nname: alpha\ndescription: 表格核对\n---\n检查表格";
        fs::write(installed.join("SKILL.md"), body)?;
        let db = Store::new(home, root.path().join("state"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        db.inventory()?;
        let ds = db.load()?;
        let ctx = Context::default();
        let mut app = App::new(&ctx, db, ds, false);
        app.start_at("improve", Some("alpha"));
        app.run_advisor();
        assert!(app.advice.preview.is_some(), "{}", app.advice.error);
        assert!(app.advice.job.is_none());
        let mut click = clicker(&ctx);
        app.advice.local_agents = [Kind::Codex, Kind::FreeHand]
            .into_iter()
            .map(|kind| Agent {
                kind,
                path: "fixture".into(),
            })
            .collect();
        app.advice.selected = Some(Kind::Codex);
        click(&mut app, "FreeHand");
        click(&mut app, "快速模式");
        assert!(app.advice.quick);
        assert_eq!(discovery::preference(&app.db)?, Some(Kind::FreeHand));
        click(&mut app, "选择指令段落");
        click(&mut app, "第 1 段");
        click(&mut app, "预览所选段落");
        assert!(app.advice.preview_text.contains("检查表格"));
        assert!(app.advice.job.is_none());
        click(&mut app, "连接设置");
        assert!(app.advice.mode == Some(Panel::Settings) && app.advice.resume_preview);
        click(&mut app, "返回预览");
        assert_eq!(app.advice.selected, Some(Kind::FreeHand));
        click(&mut app, "手动交给 Agent");
        assert!(app.advice.mode == Some(Panel::Manual));
        app.advice.incoming = json!({"findings":[{"refs":["E1"],"observation":"尚无验收","gap":"缺少测试","action":"先复核","draft":"输出前请核验主键。"}]}).to_string();
        click(&mut app, "核对证据并查看");
        assert!(app.advice.mode == Some(Panel::Results));
        click(&mut app, "逐段核对修改");
        assert!(app.advice.mode == Some(Panel::Edit));
        click(&mut app, "采纳此修改");
        click(&mut app, "关闭  ×");
        assert!(app.advice.discard_revision);
        click(&mut app, "继续编辑");
        assert!(!app.advice.discard_revision);
        click(&mut app, "查看全文差异");
        assert!(app.advice.mode == Some(Panel::Diff));
        let diff = app.advice.editor.as_ref().unwrap().diff.as_ref().unwrap();
        let expected = body.replace("检查表格", "输出前请核验主键。");
        assert_eq!(diff.body, expected);
        assert_eq!(fs::read_to_string(installed.join("SKILL.md"))?, body);
        assert!(!app.db.data.join("drafts").exists());
        click(&mut app, "保存独立草稿");
        let started = Instant::now();
        while app.task.is_some() {
            assert!(started.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
            app.poll(&ctx);
        }
        let draft = app
            .data
            .skills
            .iter()
            .find(|s| s["locations"][0]["scope"] == "草稿")
            .unwrap();
        assert_eq!(catalog::preview(draft, "SKILL.md")?, expected);
        assert_eq!(fs::read_to_string(installed.join("SKILL.md"))?, body);
        assert_eq!(app.nav.page, Page::Organize);
        assert_ne!(draft["id"], app.nav.id);
        Ok(())
    }
}
