//! Onboarding and permission edits share a draft. A completed scan publishes the
//! draft and index together; dismissing a wizard never changes the saved scope.
use super::*;
use myskills::i18n::tr;
mod quick;
mod welcome;
mod workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Welcome,
    Connect,
    Read,
    Agents,
    Scan,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Destination {
    Page(Page),
    Back,
    Forward,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Prompt {
    Privacy,
    Discard(Destination),
    QuitGuide,
    CancelScan,
    Replace,
    Empty,
    Purge,
    Restart,
    Git,
}

pub(super) struct Setup {
    quick: quick::Quick,
    state: String,
    stage: Option<Stage>,
    return_to: Option<Stage>,
    prompt: Option<Prompt>,
    original: V,
    editing: bool,
    checked: bool,
    startup_check: bool,
    needs_refresh: bool,
    pub(super) after_scan: bool,
    upgrade: bool,
    clicked_pause: bool,
}
impl Setup {
    pub(super) fn restored(&self) -> bool {
        self.state == "restored"
    }

    pub(super) fn blocks_navigation(&self) -> bool {
        self.stage.is_some() || self.prompt.is_some()
    }

    pub(super) fn new(db: &Store) -> Self {
        let state = db.setup_state().unwrap_or_else(|_| "new".into());
        Self {
            quick: Default::default(),
            upgrade: state == "upgrade",
            state,
            stage: None,
            return_to: None,
            prompt: None,
            original: V::Null,
            editing: false,
            checked: false,
            startup_check: false,
            needs_refresh: false,
            after_scan: false,
            clicked_pause: false,
        }
    }
    fn first(&self) -> bool {
        self.state == "new"
    }
}

fn initial() -> V {
    json!({"days":30,"roots":[],"noLogs":[],"noDirs":[],"skills":true,"project":false})
}
fn no_sources(c: &V) -> bool {
    c["days"] == 0
        && c["skills"] == false
        && list(&c["roots"])
            .iter()
            .all(|p| list(&c["disabledRoots"]).contains(p))
}
fn changed_scope(a: &V, b: &V) -> bool {
    [
        "days",
        "roots",
        "noLogs",
        "noDirs",
        "disabledRoots",
        "skills",
        "project",
    ]
    .iter()
    .any(|k| {
        let (a, b) = (&a[*k], &b[*k]);
        match *k {
            "project" | "skills" => (a == false) != (b == false),
            "days" => a != b,
            _ => list(a).len() != list(b).len() || list(a).iter().any(|v| !list(b).contains(v)),
        }
    })
}

impl App {
    pub(super) fn initialize_setup(&mut self) {
        if self.setup.first() {
            self.settings = initial();
            if self.startup {
                self.setup.stage = Some(Stage::Welcome);
            }
            self.startup = false;
        } else if matches!(
            self.setup.state.as_str(),
            "skipped" | "cleared" | "restored"
        ) || no_sources(&self.settings)
        {
            self.startup = false;
        } else if self.startup {
            // Verify the saved sources before an automatic refresh, including 0.4 indexes.
            self.startup = false;
            self.setup.startup_check = true;
            self.request_check();
        }
        self.setup.original = self.settings.clone();
    }
    pub(super) fn start_setup_view(&mut self, view: &str) -> bool {
        if self.setup.first() {
            self.snapshots.open = view == "snapshots";
        }
        let stage = match view {
            "quick" if self.setup.first() => {
                self.connect_session_source();
                return true;
            }
            "welcome" => Stage::Welcome,
            "access" => Stage::Read,
            "connect" => Stage::Agents,
            "" if self.setup.first() => Stage::Welcome,
            _ if self.setup.first() => Stage::Welcome,
            _ => return false,
        };
        self.setup.startup_check = false;
        self.access.stop_check();
        self.setup.stage = Some(stage);
        if stage != Stage::Welcome {
            self.prepare_edit(true);
        }
        true
    }
    fn prepare_edit(&mut self, check_sources: bool) {
        if !self.setup.editing {
            self.init_assistant();
            self.setup.original = self.settings.clone();
            self.setup.editing = true;
        }
        if check_sources && !self.setup.checked {
            self.request_check();
            self.setup.checked = true;
        }
    }
    fn restore_draft(&mut self) {
        self.settings = self.setup.original.clone();
        self.init_assistant();
    }
    pub(super) fn dirty(&self) -> bool {
        self.setup.editing
            && (changed_scope(&self.settings, &self.setup.original)
                || ["assistant", "quick"]
                    .iter()
                    .any(|k| self.settings[*k] != self.setup.original[*k]))
    }
    pub(super) fn guard_settings(&mut self, destination: Destination) -> bool {
        let Some(page) = (match destination {
            Destination::Page(page) => Some(page),
            Destination::Back => self.back.last().map(|nav| nav.page),
            Destination::Forward => self.forward.last().map(|nav| nav.page),
        }) else {
            return true;
        };
        if self.nav.page == Page::Settings && page != Page::Settings && self.dirty() {
            self.setup.prompt = Some(Prompt::Discard(destination));
            return true;
        }
        if page != Page::Home {
            self.setup.after_scan = false;
        }
        if self.nav.page == Page::Settings && page != Page::Settings {
            self.setup.editing = false;
            self.setup.checked = false;
        }
        false
    }
    fn begin_guide(&mut self) {
        if self.dirty() {
            self.setup.prompt = Some(Prompt::Restart);
            return;
        }
        if self.task.is_some() {
            self.note(tr("请等待当前操作完成"));
            return;
        }
        self.setup.editing = false;
        self.setup.checked = false;
        self.setup.startup_check = false;
        self.access.stop_check();
        self.settings = if self.setup.state == "skipped" {
            initial()
        } else {
            self.data.config.clone()
        };
        self.setup.original = self.settings.clone();
        self.setup.stage = Some(Stage::Welcome);
        self.setup.prompt = None;
        self.dialog = Dialog::None;
    }
    fn leave_guide(&mut self) {
        if self.dirty() {
            self.setup.prompt = Some(Prompt::QuitGuide);
            return;
        }
        self.close_guide();
    }
    fn close_guide(&mut self) {
        self.settings = self.data.config.clone();
        self.setup.stage = None;
        self.setup.editing = false;
        self.setup.checked = false;
        self.access.stop_check();
        self.go(Page::Settings);
    }
    fn skip_guide(&mut self) {
        if !self.setup.first() {
            self.leave_guide();
            return;
        }
        let c = json!({"days":0,"skills":false,"project":false,"roots":[],"noLogs":[],"noDirs":[],"assistant":"","quick":false});
        match self.db.save_preferences(&c, Some(true), Some(&self.data)) {
            Ok(()) => {
                self.access.stop_check();
                self.settings = c;
                self.reload();
                self.setup = Setup::new(&self.db);
                self.setup.original = self.settings.clone();
                self.init_assistant();
                self.go(Page::Home);
            }
            Err(e) => self.note(e.to_string()),
        }
    }
    pub(super) fn poll_setup(&mut self, ctx: &Context) {
        if self.setup.stage.is_none() && self.nav.page == Page::Settings {
            let check_sources = matches!(self.nav.tab, 0 | 4);
            if !self.setup.editing || (check_sources && !self.setup.checked) {
                self.setup.startup_check = false;
                self.prepare_edit(check_sources);
            }
        }
        self.poll_check(ctx);
        if self.access.report.as_ref().is_some_and(|r| r.stale()) {
            self.setup.needs_refresh = true;
        }
        if self.setup.startup_check && !self.access.checking() {
            self.setup.startup_check = false;
            if self.access.report.as_ref().is_some_and(|r| !r.stale()) && self.task.is_none() {
                self.run_scope(false, false);
            }
        }
    }
    pub(super) fn start_scan_request(&mut self) {
        if self.setup.first()
            || matches!(self.setup.state.as_str(), "skipped" | "restored")
                && no_sources(&self.settings)
        {
            self.go(Page::Settings);
            return;
        }
        if self.nav.page != Page::Settings && self.setup.stage.is_none() {
            self.settings = self.data.config.clone();
        }
        self.save_scope()
    }
    fn no_input(&self) -> bool {
        no_sources(&self.settings)
            || self.access.report.as_ref().is_some_and(|r| {
                r.skills == 0
                    && r.sessions == 0
                    && (r.issues().next().is_some()
                        || r.sources
                            .iter()
                            .all(|s| s.state != myskills::access::State::Ready))
            })
    }
    fn save_scope(&mut self) {
        if self.task.is_some() {
            self.note(tr("请等待当前操作完成"));
            return;
        }
        if self.access.checking() {
            self.note(tr("正在确认目录访问状态，请稍候"));
            return;
        }
        if self.setup.stage.is_none()
            && self.dirty()
            && !changed_scope(&self.setup.original, &self.settings)
        {
            match self
                .db
                .save_preferences(&self.settings, None, Some(&self.data))
            {
                Ok(()) => {
                    self.reload();
                    self.init_assistant();
                    self.setup.original = self.settings.clone();
                    self.note(tr("已保存分析助手设置"))
                }
                Err(e) => self.note(e.to_string()),
            }
            return;
        }
        if self.no_input() {
            if !no_sources(&self.settings)
                && self
                    .access
                    .report
                    .as_ref()
                    .is_some_and(|r| r.issues().next().is_some())
                && (!self.data.sessions.is_empty() || !self.data.skills.is_empty())
            {
                self.note(tr(
                    "当前没有可读数据，已保留上次索引。请恢复访问或明确停用来源。",
                ));
                if self.setup.stage == Some(Stage::Agents) {
                    self.setup.stage = Some(Stage::Read)
                }
                return;
            }
            if !self.data.sessions.is_empty() || !self.data.skills.is_empty() {
                self.setup.prompt = Some(Prompt::Empty);
                return;
            }
            match self
                .db
                .save_preferences(&self.settings, Some(false), Some(&self.data))
            {
                Ok(()) => {
                    self.reload();
                    self.finish_scope();
                    self.note(tr("已保留设置，未读取数据"))
                }
                Err(e) => self.note(e.to_string()),
            }
            return;
        }
        if self.setup.needs_refresh
            && self.access.report.as_ref().is_some_and(|r| {
                r.stale()
                    || r.issues().next().is_some()
                    || changed_scope(&self.data.config, &self.settings)
            })
        {
            self.setup.prompt = Some(Prompt::Replace);
            return;
        }
        self.run_scope(true, false)
    }
    fn run_scope(&mut self, foreground: bool, accept_loss: bool) {
        if self.task.is_some() {
            return;
        }
        let c = foreground.then(|| self.settings.clone());
        let prior = self.data.clone();
        if foreground {
            self.setup.return_to = self.setup.stage;
            self.setup.stage = Some(Stage::Scan);
            self.notice = None;
        }
        self.task("扫描本机", move |db, p| {
            db.scan_from(p.clone(), c.as_ref(), accept_loss, Some(&prior))?;
            Ok(
                if p.stop.load(Ordering::Acquire) && !p.committing.load(Ordering::Acquire) {
                    "扫描已取消"
                } else {
                    tr("本机索引已更新")
                }
                .into(),
            )
        })
    }
    fn finish_scope(&mut self) {
        // Only setup and settings lead to the dashboard. A manual refresh
        // should keep the current selection, filters and navigation history.
        let show_home =
            self.setup.stage.is_some() || matches!(self.nav.page, Page::Home | Page::Settings);
        self.setup.state = "ready".into();
        self.setup.original = self.settings.clone();
        self.setup.stage = None;
        self.setup.upgrade = false;
        self.setup.needs_refresh = false;
        self.setup.after_scan = show_home;
        self.setup.editing = false;
        self.setup.checked = false;
        self.init_assistant();
        self.access.stop_check();
        if show_home {
            self.go(Page::Home)
        }
    }
    pub(super) fn scan_finished(&mut self, success: bool) {
        let foreground = self.setup.stage == Some(Stage::Scan);
        if foreground {
            self.setup.stage = self.setup.return_to.take();
            self.setup.prompt = None;
            if success {
                self.settings = self.data.config.clone();
                self.finish_scope();
                return;
            }
        }
        if !success {
            self.request_check();
        } else {
            self.setup.needs_refresh = false;
            self.setup.state = "ready".into()
        }
    }
    pub(super) fn setup_screen(&mut self, ctx: &Context) -> bool {
        let Some(stage) = self.setup.stage else {
            return false;
        };
        CentralPanel::default()
            .frame(Frame::new().fill(pal().bg))
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                match stage {
                    Stage::Welcome => self.welcome(ui),
                    Stage::Connect => self.quick_page(ui),
                    Stage::Read | Stage::Agents => self.guide_page(ui, stage),
                    Stage::Scan => self.scan_page(ui),
                }
            });
        if stage != Stage::Scan {
            self.status_area(ctx)
        }
        true
    }
    pub(super) fn setup_dialogs(&mut self, ctx: &Context) {
        if self.access_modal(ctx) || self.agent_modal(ctx) {
            return;
        }
        if let Some(prompt) = self.setup.prompt {
            self.setup_prompt(ctx, prompt)
        }
    }
}
