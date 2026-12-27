use anyhow::Result;
use eframe::egui::{self, Color32 as C, *};
use myskills::i18n::{msg, tr};
use myskills::{
    backup_ui::BackupUi,
    catalog::{self, text},
    lab_ui::LabUi,
    manage,
    replay_ui::{Action, ReplayUi},
    store::{Dataset, Progress, Store},
};
use serde_json::{Value as V, json};
use std::{
    collections::{BTreeMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::Ordering,
        mpsc::{Receiver, channel},
    },
    time::{Duration, Instant},
};
mod access;
mod advice;
mod backup_schedule;
mod changes;
mod home;
mod setup;
mod shell;
mod task_review;
use myskills::palette::pal;
mod cleanup;
mod dialogs;
mod library;
#[cfg(target_os = "macos")]
mod mac_menu;
mod organizer;
mod prepared;
use prepared::Prepared;
mod privacy;
mod replay_names;
mod sample;
mod snapshots;
pub(crate) use snapshots::Recovery;
mod style;
mod upstream;
mod views;
pub use style::icon;
use style::*;

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash, Debug)]
enum Page {
    #[default]
    Home,
    Library,
    Organize,
    Collection,
    Clean,
    Archived,
    Bin,
    Matrix,
    Replay,
    Compare,
    Labs,
    Backup,
    Settings,
}

#[derive(Clone, Default)]
struct Nav {
    page: Page,
    id: String,
    sid: String,
    fold_scheduled: bool,
    session_scroll: Option<(String, f32)>,
    bookmark: Option<Box<myskills::replay_ui::ReplayBookmark>>,
    flat_threads: bool,
    open_thread: String,
    focus: String,
    tab: usize,
    filter: String,
    agent: String,
    mode: usize,
    query: String,
    category: Option<String>,
    tags: Vec<String>,
    personal: bool,
    project: String,
    model: String,
}
#[derive(Clone, Default)]
enum Dialog {
    #[default]
    None,
    Capabilities(V),
    Filter,
    Search,
    Review(String),
    Add,
    Edit(bool),
    Label,
    Install,
    History,
    Resume(V),
    Undo(V),
    Choose,
    Rule,
    Diff(usize),
    LabBaseline(String, std::sync::Weak<Dataset>),
    Organize(organizer::Action),
    Upstream,
    Index,
}
#[derive(Default)]
struct Input {
    deployment: dialogs::Deployment,
    focus_search: bool,
    cursor: usize,
    text: String,
    name: String,
    group: String,
    first: usize,
    result: usize,
    step: usize,
    cause: usize,
    rev: i64,
}
const REREAD: &str = "重新读取会话";
struct Task {
    rx: Receiver<(Result<String>, Result<Prepared>)>,
    original: std::sync::Weak<Dataset>,
    progress: Arc<Progress>,
    title: String,
    resume_answers: Option<String>,
}
pub struct App {
    brand: TextureHandle,
    setup: setup::Setup,
    access: access::AccessUi,
    lib: library::LibraryUi,
    comparison: myskills::replay_ui::ComparisonUi,
    shell: shell::Shell,
    home: home::Home,
    forward: Vec<Nav>,
    db: Store,
    data: Arc<Dataset>,
    nav: Nav,
    back: Vec<Nav>,
    dialog: Dialog,
    close_request: dialogs::CloseRequest,
    history: dialogs::UpgradeHistory,
    form: Input,
    lab: LabUi,
    trial: myskills::lab_ui::TrialUi,
    advice: advice::AdviceUi,
    cleanup: cleanup::CleanupUi,
    org: organizer::Organizer,
    upstream: upstream::SourceUi,
    backup: BackupUi,
    privacy: privacy::Privacy,
    snapshots: snapshots::Snapshots,
    schedule: backup_schedule::Schedule,
    replay: ReplayUi,
    sample: Option<sample::Sample>,
    resume: Option<(String, usize)>,
    names: replay_names::Names,
    tracking: changes::Hub,
    task_review: Option<task_review::Review>,
    next_review: Option<usize>,
    lookup: BTreeMap<String, Vec<usize>>,
    threads: prepared::Threads,
    selected: HashSet<String>,
    agents: Vec<String>,
    file: String,
    preview: String,
    files: Vec<String>,
    file_id: String,
    task: Option<Task>,
    notice: Option<(String, Instant)>,
    startup: bool,
    settings: V,
    search_next: bool,
    reveal: bool,
    no_match: bool,
}

fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn title(s: &V) -> &str {
    let a = text(&s["alias"]);
    if a.is_empty() { text(&s["name"]) } else { a }
}
fn short(v: &V) -> &str {
    text(v).get(..8).unwrap_or(tr("未核验"))
}
fn shown(v: &V) -> String {
    if !v.is_number() {
        return tr("尚未扫描").into();
    }
    chrono::DateTime::from_timestamp(v.as_f64().unwrap_or(0.) as i64, 0)
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%m/%d  %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
fn grade(r: &V, slug: &str) -> usize {
    match text(&r["reviews"][slug]["result"]) {
        "pass" => 1,
        "fail" => 2,
        _ => 0,
    }
}
fn status(s: &V) -> &'static str {
    if s["archived"] == true {
        tr("归档")
    } else if s["locations"][0]["broken"] == true {
        tr("断链")
    } else if s["locations"][0]["blocked"] == true {
        tr("受限")
    } else if text(&s["version"]).is_empty() {
        tr("待检查")
    } else if s["locations"][0]["scope"] == "草稿" {
        tr("草稿")
    } else {
        ""
    }
}

fn display_path(store: &Store, path: &str) -> String {
    path.replace(store.home.to_string_lossy().as_ref(), "~")
        .replace(r"\\?\", "")
}

impl App {
    pub fn new(ctx: &Context, db: Store, data: Dataset, startup: bool) -> Self {
        let shell = shell::Shell::new(&db);
        myskills::i18n::activate(shell.language);
        style::setup(ctx);
        let mut app = Self {
            brand: brand_texture(ctx),
            setup: setup::Setup::new(&db),
            sample: None,
            resume: db.replay_position().unwrap_or_default(),
            schedule: backup_schedule::Schedule::new(&db, startup),
            access: Default::default(),
            lib: Default::default(),
            shell,
            home: Default::default(),
            comparison: Default::default(),
            forward: vec![],
            db,
            data: Default::default(),
            nav: Nav::default(),
            back: vec![],
            dialog: Dialog::None,
            close_request: Default::default(),
            history: Default::default(),
            form: Input::default(),
            lab: Default::default(),
            trial: Default::default(),
            advice: Default::default(),
            cleanup: Default::default(),
            org: Default::default(),
            upstream: Default::default(),
            backup: Default::default(),
            privacy: Default::default(),
            snapshots: Default::default(),
            replay: Default::default(),
            names: Default::default(),
            tracking: Default::default(),
            task_review: None,
            next_review: None,
            lookup: BTreeMap::new(),
            threads: Default::default(),
            selected: HashSet::new(),
            agents: vec![],
            file: String::new(),
            preview: String::new(),
            files: vec![],
            file_id: String::new(),
            task: None,
            notice: None,
            startup,
            settings: V::Null,
            search_next: false,
            reveal: true,
            no_match: false,
        };
        app.load(data);
        app.initialize_setup();
        app.shell.activate(ctx);
        app.nav.personal = false;
        app
    }
    pub fn start_at(&mut self, view: &str, skill: Option<&str>) {
        if view == "sample" {
            self.open_sample();
            return;
        }
        if self.start_setup_view(view) {
            return;
        }
        if view == "capabilities" {
            self.go(Page::Compare);
            if let Some(name) = skill {
                self.open_capabilities_for(name);
            } else {
                self.open_capabilities();
            }
            return;
        }
        if let Some(name) = skill {
            self.open_skill(name, Page::Library);
        }
        if view == "idle" {
            self.show_cleanup(3);
            return;
        }
        if view == "packages" {
            self.go(Page::Library);
            let group: Vec<_> = self
                .data
                .skills
                .iter()
                .enumerate()
                .filter(|(_, s)| {
                    Some(text(&s["slug"])) == skill
                        && s["archived"] != true
                        && s["locations"][0]["scope"] != "草稿"
                })
                .map(|(i, _)| i)
                .collect();
            if group.is_empty() {
                self.note(tr("未找到安装位置"));
            } else {
                self.compare_installs(&group, None);
            }
            return;
        }
        if view == "backup-plan" {
            self.go(Page::Backup);
            self.nav.focus = "schedule".into();
            return;
        }
        if view == "changes" {
            self.open_changes();
            return;
        }
        if view == "tasks" {
            self.open_task_queue();
            return;
        }
        self.nav.page = match view {
            "home" => Page::Home,
            "" if skill.is_none() => Page::Home,
            "replay" => {
                self.nav.filter = "有技能事件".into();
                Page::Replay
            }
            "compare" => Page::Compare,
            "matrix" => Page::Matrix,
            "organize" | "ai" => Page::Organize,
            "collection" => {
                self.nav.personal = true;
                Page::Collection
            }
            "recommend" | "evaluate" => {
                if view == "evaluate" {
                    self.open_evaluation();
                }
                self.nav.tab = 1;
                Page::Organize
            }
            "improve" => {
                self.nav.tab = 2;
                Page::Organize
            }
            "prompt" => {
                self.nav.tab = 3;
                Page::Organize
            }
            "cleanup" => Page::Clean,
            "archived" => Page::Archived,
            "recovery" | "bin" => Page::Bin,
            "labs" => Page::Labs,
            "agents" | "agent-settings" => {
                self.nav.tab = 4;
                Page::Settings
            }
            "sources" => Page::Settings,
            "privacy" | "snapshots" => {
                self.snapshots.open = view == "snapshots";
                self.nav.tab = 1;
                Page::Settings
            }
            "analysis" => Page::Organize,
            "revise" => Page::Library,
            "backup" => Page::Backup,
            "appearance" => {
                self.nav.tab = 5;
                Page::Settings
            }
            "settings" => Page::Settings,
            "files" => {
                self.nav.tab = 1;
                Page::Library
            }
            "positions" => {
                self.nav.tab = 3;
                Page::Library
            }
            "search" => {
                self.open(Dialog::Search);
                Page::Library
            }
            _ => Page::Library,
        };
        if matches!(view, "analysis" | "revise") {
            self.run_advisor()
        } else if view == "agent-settings" {
            self.configure_advisor()
        }
    }
    fn handle_migration_action(&mut self, action: myskills::backup_ui::MigrationAction) {
        use myskills::backup_ui::MigrationAction;
        match action {
            MigrationAction::Sources => {
                self.go(Page::Settings);
                self.nav.tab = 0;
            }
            _ if self.setup.restored() => {
                self.note(tr("恢复后请先确认本机读取范围"));
            }
            _ if self.task.is_some() || self.privacy_busy() => {
                self.note(tr("请等待当前操作完成"));
            }
            MigrationAction::Undo { receipt, op } => {
                let install = self.data.changes.iter().find(|change| {
                    !receipt.is_empty()
                        && !op.is_empty()
                        && change["migration"] == receipt.as_str()
                        && change["op"] == op.as_str()
                        && change["action"] == "安装快照"
                        && change["historical"] != true
                        && change["undone"] == false
                });
                if let Some(change) = install {
                    self.open(Dialog::Undo(change.clone()));
                } else {
                    self.note(tr("当前记录无法继续，请核对文件和本机权限。"));
                }
            }
            MigrationAction::Snapshot => {
                self.go(Page::Settings);
                self.nav.tab = 1;
                self.snapshots.open = true;
            }
            MigrationAction::Deploy { draft_ids, agent } => {
                let valid_draft = matches!(draft_ids.as_slice(), [id] if !id.is_empty() &&
                self.data.skills.iter().any(|skill| {
                    skill["id"] == id.as_str()
                        && skill["locations"][0]["scope"] == "草稿"
                        && skill["locations"][0]["blocked"] != true
                }));
                if !valid_draft
                    || !manage::destinations_for(&self.db, &self.data.config)
                        .contains(&agent.as_str())
                {
                    self.note(tr("草稿或目标位置已变化，请重新检查"));
                    return;
                }
                self.selected = draft_ids.into_iter().collect();
                self.install_dialog();
                self.form.name = agent;
            }
        }
    }
    fn load(&mut self, ds: Dataset) {
        self.apply(Prepared::new(ds, &self.db));
    }
    fn apply(&mut self, ready: Prepared) {
        self.replay.close_answers();
        let ds = ready.ds;
        self.agents = ready.agents;
        self.lookup = ready.lookup;
        if self.data.scope_revision != ds.scope_revision
            || self.data.config != ds.config
            || self.data.status["finished"] != ds.status["finished"]
            || self.data.retained != ds.retained
            || ds.sessions.is_empty()
        {
            self.names.reset(false);
            // Event indexes belong to a single scan and permission scope.
            for entry in self.back.iter_mut().chain(&mut self.forward) {
                entry.bookmark = None;
            }
        }
        self.threads = ready.threads;
        if self
            .resume
            .as_ref()
            .is_some_and(|(sid, _)| self.threads.get(sid).is_none())
        {
            self.resume = None;
        }
        self.selected.retain(|id| {
            ds.skills
                .iter()
                .any(|s| s["id"] == *id && s["archived"] != true)
        });
        if !ds.skills.iter().any(|s| s["id"] == self.nav.id) {
            self.nav.id = ds
                .skills
                .first()
                .map(|s| text(&s["id"]).to_owned())
                .unwrap_or_default()
        }
        if self.threads.get(&self.nav.sid).is_none() {
            // Follow activity order. Opening replay must not jump months
            // back simply because an older thread contains a failure.
            self.nav.sid = ds
                .sessions
                .iter()
                .find(|r| !list(&r["events"]).is_empty())
                .or_else(|| ds.sessions.first())
                .map(|r| text(&r["id"]).into())
                .unwrap_or_default()
        }
        if self.settings.is_null()
            || self.settings == self.data.config
            || self.data.config != ds.config
        {
            self.settings = ds.config.clone();
        }
        self.org.summary = ready.summary;
        self.org.picked.clear();
        self.home.replace(ready.home);
        self.next_review = ready.next_review;
        self.tracking.refresh(&self.db);
        if self.data.skills.is_empty()
            && let Some(report) = &self.home.latest
        {
            self.nav.id.clone_from(&report.id);
        }
        let old = std::mem::replace(&mut self.data, Arc::new(ds));
        // A large JSON tree is also expensive to release. Keep the frame
        // publishing an updated scan responsive while the old snapshot drops.
        if old.sessions.len() >= 5000 && Arc::strong_count(&old) == 1 {
            std::thread::spawn(move || drop(old));
        }
        if matches!(self.dialog, Dialog::Capabilities(_)) {
            self.dialog = Dialog::None;
        }
        self.load_picks();
        self.cleanup.invalidate();
        self.history = Default::default();
        self.file_id.clear();
    }
    fn reload(&mut self) {
        match self.db.load() {
            Ok(d) => self.load(d),
            Err(e) => self.note(e.to_string()),
        }
    }
    fn note(&mut self, t: impl Into<String>) {
        let message = t.into();
        self.notice = Some((tr(&message).to_owned(), Instant::now()))
    }
    fn open(&mut self, d: Dialog) {
        self.form = Input::default();
        if matches!(d, Dialog::History) {
            self.history = Default::default();
        }
        self.search_next = false;
        self.form.focus_search = matches!(d, Dialog::Choose | Dialog::Search | Dialog::Add);
        self.dialog = d;
        self.notice = None;
    }
    fn nav_entry(&self) -> Nav {
        let mut entry = self.nav.clone();
        if entry.page == Page::Replay && !self.no_match && !self.privacy_busy() {
            entry.bookmark = self.replay.bookmark(&entry.sid).map(Box::new);
        }
        entry
    }
    fn revisit(&mut self, mut target: Nav) -> Nav {
        let previous = self.nav_entry();
        if let Some(place) = target.bookmark.take()
            && !self.privacy_busy()
            && self.threads.get(&target.sid).is_some()
            && !self.data.retained.contains(&target.sid)
        {
            self.lib.resume_session();
            self.replay.restore(*place);
        }
        self.nav = target;
        previous
    }
    fn go(&mut self, page: Page) {
        if self.guard_settings(setup::Destination::Page(page)) {
            return;
        }
        if matches!(page, Page::Home | Page::Organize) {
            self.home.read_lab(&self.db, &self.data);
        }
        self.org.picked.clear();
        let matrix =
            page == Page::Matrix && matches!(self.nav.page, Page::Library | Page::Collection);
        if self.nav.page != page {
            self.back.push(self.nav_entry());
            self.forward.clear();
        }
        self.reveal = true;
        self.nav = Nav {
            page,
            tab: 0,
            filter: if page == Page::Replay {
                "有技能事件".into()
            } else {
                String::new()
            },
            id: self.nav.id.clone(),
            sid: self.nav.sid.clone(),
            personal: page == Page::Collection || matrix && self.nav.personal,
            tags: if matrix {
                self.nav.tags.clone()
            } else {
                vec![]
            },
            category: if matrix {
                self.nav.category.clone()
            } else {
                None
            },
            query: if matrix {
                self.nav.query.clone()
            } else {
                String::new()
            },
            agent: if matrix {
                self.nav.agent.clone()
            } else {
                String::new()
            },
            ..Default::default()
        };
        self.dialog = Dialog::None;
    }
    fn prev(&mut self) {
        if self.guard_settings(setup::Destination::Back) {
            return;
        }
        self.org.picked.clear();
        self.reveal = true;
        if let Some(nav) = self.back.pop() {
            let current = self.revisit(nav);
            self.forward.push(current);
            if matches!(self.nav.page, Page::Home | Page::Organize) {
                self.home.read_lab(&self.db, &self.data);
            }
        }
        self.dialog = Dialog::None
    }
    fn skill(&self) -> Option<&V> {
        self.data.skills.iter().find(|s| s["id"] == self.nav.id)
    }
    fn open_skill(&mut self, slug: &str, page: Page) {
        // A new same-name draft must not hide the installed skill's lab history.
        if let Some(s) = self
            .data
            .skills
            .iter()
            .filter(|s| s["slug"] == slug)
            .min_by_key(|s| {
                (
                    s["archived"] == true,
                    s["locations"][0]["scope"] == "草稿",
                    text(&s["version"]).is_empty(),
                )
            })
        {
            let id = text(&s["id"]).to_owned();
            let archived = s["archived"] == true;
            self.go(page);
            if archived && page == Page::Library {
                self.nav.filter = "已归档".into();
            }
            self.nav.id = id
        } else {
            self.note(tr("历史出现过此技能名，当前目录未找到对应包。"))
        }
    }
    fn session(&mut self, id: &str, focus: &str) {
        if self.nav.page != Page::Replay || (self.nav.mode == 1 && self.nav.focus != focus) {
            self.go(Page::Replay)
        }
        if self.nav.page == Page::Replay
            && self.nav.sid != id
            && !self.nav.sid.is_empty()
            && self
                .data
                .sessions
                .iter()
                .find(|r| r["id"] == id)
                .is_some_and(|r| !self.matches_session(r, &self.nav.query.to_lowercase()))
        {
            self.back.push(self.nav_entry());
            self.go(Page::Replay);
        }
        self.reveal = true;
        if self.nav.filter == "有技能事件"
            && self
                .data
                .sessions
                .iter()
                .any(|r| r["id"] == id && list(&r["events"]).is_empty())
        {
            self.nav.filter.clear();
        }
        self.nav.sid = id.to_string();
        self.nav.focus = focus.to_string()
    }
    fn task(
        &mut self,
        title: &str,
        f: impl FnOnce(Store, Arc<Progress>) -> Result<String> + Send + 'static,
    ) {
        if self.task.is_some() {
            self.note(tr("请等待当前操作完成"));
            return;
        }
        let (tx, rx) = channel();
        let db = self.db.clone();
        let progress = Arc::new(Progress::default());
        let p = progress.clone();
        let language = self.shell.language;
        std::thread::spawn(move || {
            let result = myskills::i18n::in_locale(language, || f(db.clone(), p));
            let _ = tx.send((result, Prepared::read(&db)));
        });
        self.task = Some(Task {
            rx,
            original: Arc::downgrade(&self.data),
            progress,
            title: title.into(),
            resume_answers: None,
        })
    }
    fn scan(&mut self) {
        self.start_scan_request()
    }
    fn poll(&mut self, ctx: &Context) {
        if self.startup {
            self.startup = false;
            self.scan()
        }
        if let Some(t) = &self.task {
            ctx.request_repaint_after(Duration::from_millis(160));
            let (result, refreshed) = match t.rx.try_recv() {
                Ok(r) => r,
                Err(std::sync::mpsc::TryRecvError::Empty) => return,
                Err(_) => (
                    Err(anyhow::anyhow!("{}", tr("操作中断，请重新核对"))),
                    Prepared::read(&self.db),
                ),
            };
            // A review or category edit made while scanning must win over an
            // older snapshot. Normally all SQLite reads stay off the UI thread.
            let refreshed = if t.original.ptr_eq(&Arc::downgrade(&self.data)) {
                refreshed
            } else {
                Prepared::read(&self.db)
            };
            let scanned = t.title == "扫描本机";
            let reread = t.title == REREAD;
            let resume = t.resume_answers.clone();
            self.task = None;
            match refreshed {
                Ok(ds) => self.apply(ds),
                Err(e) => {
                    if scanned {
                        self.scan_finished(false);
                    }
                    self.note(msg!(
                        "刷新索引失败，请重新扫描。{e:#}",
                        format_args!("{e:#}")
                    ));
                    return;
                }
            }
            if scanned {
                let success = result.is_ok() && !matches!(&result,Ok(s) if s=="扫描已取消");
                self.names.reset(success);
                self.scan_finished(success);
            }
            match result {
                Ok(s) => {
                    if self.nav.page == Page::Replay
                        && resume.as_deref() == Some(&self.nav.sid)
                        && !self.privacy_busy()
                        && !self.data.retained.contains(&self.nav.sid)
                    {
                        self.replay.read_selected(&self.nav.sid);
                    }
                    if let Some(id) = s.strip_prefix("draft:") {
                        self.go(Page::Library);
                        self.nav.id = id.into();
                        self.nav.focus = id.into();
                        self.nav.tab = 1;
                        self.note(tr("已保存独立草稿"))
                    } else {
                        self.note(s)
                    }
                }
                Err(e) => {
                    if !scanned
                        && !reread
                        && let Some(io) = e.downcast_ref::<std::io::Error>()
                        && io.kind() == std::io::ErrorKind::PermissionDenied
                        && let Some(p) = self
                            .skill()
                            .and_then(|s| s["locations"][0]["path"].as_str())
                    {
                        self.write_issue(p.into())
                    }
                    self.note(format!("{e:#}"))
                }
            }
        }
    }
    fn last_replay(&self) -> Option<(String, usize)> {
        let (sid, n) = self.resume.as_ref()?;
        let row = self.data.sessions.get(self.threads.get(sid)?)?;
        let agent = text(&row["agent"]);
        (!self.data.retained.contains(sid)
            && myskills::access::enabled(&self.data.config, &format!("logs|{agent}"))
            && row["turns"]
                .as_u64()
                .is_some_and(|total| total >= *n as u64))
        .then(|| (sid.clone(), *n))
    }

    fn open_replay_event(&mut self, sid: &str, slug: &str, event: Option<usize>) {
        self.session(sid, slug);
        if self.nav.page == Page::Replay {
            if let Some(index) = event {
                self.replay.focus_index(sid, index);
            }
            self.replay.read_selected(sid);
        }
    }

    fn open_replay_turn(&mut self, sid: &str, n: usize) {
        self.session(sid, "");
        if self.nav.page == Page::Replay {
            self.replay.focus_turn(sid, n);
            self.replay.read_selected(sid);
        }
    }

    fn replay(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let action = self.replay.show_named(
            ui,
            self.threads
                .get(&self.nav.sid)
                .and_then(|i| ds.sessions.get(i)),
            self.threads.related(&ds.sessions, &self.nav.sid),
            &self.nav.focus,
            myskills::replay_ui::ReplayContext {
                source: self
                    .task
                    .as_ref()
                    .is_none_or(|t| t.title != REREAD)
                    .then_some((&self.db, &ds)),
                labels: myskills::replay_ui::SessionLabels {
                    titles: &self.names.titles,
                    widths: &self.threads.widths,
                    skill: self
                        .threads
                        .get(&self.nav.sid)
                        .and_then(|i| library::matching_skill(&ds.sessions[i], &self.nav)),
                },
                root: self
                    .threads
                    .get(&self.nav.sid)
                    .and_then(|i| ds.sessions.get(self.threads.root(i))),
            },
        );
        let sid = &self.nav.sid;
        if self.replay.answers_open()
            && !self.privacy_busy()
            && let Some(n) = self.replay.selected_turn(sid)
            && self
                .resume
                .as_ref()
                .is_none_or(|(last, turn)| last != sid || *turn != n)
            && self.db.save_replay_position(&ds, sid, n).is_ok()
        {
            self.resume = Some((sid.clone(), n));
        }
        let Some(action) = action else { return };
        match action {
            Action::Reread => {
                if self.task.is_some() || self.privacy_busy() {
                    self.note(tr("请等待当前操作完成"));
                    return;
                }
                let sid = self.nav.sid.clone();
                let resume = self.replay.answers_open().then(|| sid.clone());
                self.replay.close_answers();
                self.names.forget(&sid);
                self.lib.invalidate_sessions();
                self.task(REREAD, move |db, p| {
                    db.reread_session(&ds, &sid, p)?;
                    Ok("已重新读取本场会话".into())
                });
                if let Some(task) = &mut self.task {
                    task.resume_answers = resume;
                }
            }
            Action::InspectInstall(slug, index) => {
                let Some(row) = self
                    .threads
                    .get(&self.nav.sid)
                    .and_then(|i| ds.sessions.get(i))
                    .filter(|row| row["events"][index]["skill"] == slug)
                else {
                    self.note(tr("索引已变化，请重新核对事件"));
                    return;
                };
                let agent = text(&row["agent"]);
                self.open_capabilities_for(&slug);
                if let Dialog::Capabilities(report) = &self.dialog
                    && list(&report["agents"]).iter().any(|r| r["agent"] == agent)
                {
                    self.form.name = agent.to_owned();
                }
            }
            Action::Improve(slug, turn, index) => {
                let task_id = self
                    .data
                    .tasks
                    .locate(&self.nav.sid, turn)
                    .map(|i| self.data.tasks.items[i].id.clone())
                    .unwrap_or_default();
                let origin = index.and_then(|idx| {
                    self.threads
                        .get(&self.nav.sid)
                        .and_then(|i| ds.sessions.get(i))
                        .filter(|r| {
                            r["events"][idx]["skill"] == slug && r["events"][idx]["turn"] == turn
                        })
                        .and_then(|r| myskills::changes::Origin::from_event(r, idx))
                });
                if index.is_some() && (origin.is_none() || task_id.is_empty()) {
                    self.note(tr("索引已变化，请重新核对事件"));
                    return;
                }
                self.start_change_at(&task_id, &slug, origin);
            }
            Action::Analyze => self.run_advisor(),
            Action::Task(turn) => self.review_thread(turn),
            Action::Pick(id) => {
                let old = self.nav_entry();
                let depth = self.back.len();
                self.session(&id, "");
                if old.sid != self.nav.sid && self.back.len() == depth {
                    self.back.push(old);
                }
                self.forward.clear();
            }
            Action::Skill(slug) => self.open_skill(&slug, Page::Library),
            Action::Compare(slug) => self.open_skill(&slug, Page::Compare),
            Action::Review(slug) => self.review(slug),
            Action::Undo(slug) => {
                let rev = self.review_record(&slug)["rev"]
                    .as_i64()
                    .unwrap_or_default();
                match self.db.review(&self.nav.sid, &slug, rev, None) {
                    Ok(()) => {
                        self.reload();
                        self.note(tr("已撤销判定"))
                    }
                    Err(e) => self.note(e.to_string()),
                }
            }
            Action::Add => self.open(Dialog::Add),
            Action::Case(slug, round) => {
                if let Some(r) = ds.sessions.iter().find(|r| r["id"] == self.nav.sid) {
                    self.open_skill(&slug, Page::Labs);
                    if self.nav.page == Page::Labs {
                        self.lab
                            .new_case(&self.nav.id, text(&r["agent"]), text(&r["id"]), round)
                    }
                }
            }
        }
    }
}
impl eframe::App for App {
    #[cfg(target_os = "macos")]
    fn raw_input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        mac_menu::dispatch(Some(self), ctx, input);
    }
    fn clear_color(&self, visuals: &Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.render(ctx);
        #[cfg(target_os = "macos")]
        mac_menu::sync(Some(self), ctx);
        if !self.access.checking()
            && !self.names.busy()
            && self.task.is_none()
            && !self.replay.answers_open()
            && self.sample.as_ref().is_none_or(|s| s.ready())
        {
            style::capture(ctx);
        }
    }
}
impl App {
    fn navigation_available(&self, ctx: &Context) -> bool {
        self.sample.is_none()
            && self.close_request == dialogs::CloseRequest::Idle
            && !self.setup.blocks_navigation()
            && matches!(self.dialog, Dialog::None)
            && !self.privacy_busy()
            && !self.schedule.visible()
            && !self.advice.busy_dialog()
            && !self.tracking.visible()
            && self.task_review.is_none()
            && !self.home.in_dialog()
            && !self.shell.help
            && !self.cleanup.modal_open()
            && !self.access.is_open()
            && ctx.memory(|m| m.top_modal_layer().is_none())
    }

    fn find(&mut self) {
        if matches!(
            self.nav.page,
            Page::Library | Page::Replay | Page::Collection | Page::Archived
        ) {
            self.search_next = true;
        } else {
            self.open(Dialog::Search);
        }
    }

    fn render(&mut self, ctx: &Context) {
        self.render_workspace(ctx);
        self.handle_close(ctx);
    }

    fn render_workspace(&mut self, ctx: &Context) {
        self.shell.activate(ctx);
        if self.sample_screen(ctx) {
            return;
        }
        if self.nav.page != Page::Replay || self.privacy_busy() {
            self.replay.close_answers();
        }
        if self.nav.page != Page::Labs {
            self.lab.clear_answers();
        }
        self.apply_pending_labels();
        self.poll(ctx);
        self.poll_privacy(ctx);
        self.poll_titles(ctx);
        self.poll_setup(ctx);
        if self.setup_screen(ctx) {
            self.replay.close_answers();
            self.setup_dialogs(ctx);
            return;
        }
        self.snapshots.poll(ctx);
        self.schedule.tick(
            &self.db,
            ctx,
            self.task.is_none()
                && !self.privacy_busy()
                && !self.snapshots.busy()
                && !self.setup.restored()
                && self.nav.page != Page::Backup,
        );
        if self.navigation_available(ctx) {
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::K)) {
                self.open(Dialog::Search);
            }
            if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(Key::Slash)) {
                self.find();
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Comma)) {
                self.go(Page::Settings)
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Num1)) {
                self.go(Page::Library)
            }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(Key::Num2)) {
                self.go(Page::Replay)
            }
            if !ctx.wants_keyboard_input() {
                if ctx.input(|i| i.modifiers.alt && i.key_pressed(Key::ArrowLeft)) {
                    self.prev()
                }
                if ctx.input(|i| i.modifiers.alt && i.key_pressed(Key::ArrowRight)) {
                    self.next()
                }
            }
        }
        self.no_match = false;
        #[cfg(target_os = "macos")]
        let titlebar = Some(mac_menu::titlebar(ctx));
        #[cfg(not(target_os = "macos"))]
        let titlebar = None;
        if self.nav.page == Page::Settings {
            self.settings_chrome(ctx, titlebar);
        } else {
            self.navigation(ctx, titlebar);
        }
        if matches!(self.nav.page, Page::Library | Page::Replay) {
            self.side(ctx)
        }
        CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(pal().bg)
                    .inner_margin(self.shell.page_margin(ctx, self.nav.page)),
            )
            .show(ctx, |ui| {
                if self.no_match {
                    self.replay.close_answers();
                    ui.add_space(80.);
                    if self.nav.page == Page::Replay
                        && let Some(summary) = self.folded_summary()
                    {
                        ui.vertical_centered(|ui| {
                            muted(ui, summary);
                            if outline(ui, tr("展开巡检")) {
                                self.expand_scheduled();
                            }
                        });
                        return;
                    }
                    ui.vertical_centered(|ui| {
                        heading(ui, tr("没有匹配的记录"), 22.);
                        if self.nav.page == Page::Replay
                            && !self.nav.query.trim().is_empty()
                            && (!self.nav.filter.is_empty()
                                || !self.nav.model.is_empty()
                                || !self.nav.agent.is_empty()
                                || !self.nav.project.is_empty()
                                || self.nav.mode == 1)
                        {
                            muted(ui, tr("当前只搜索筛选范围内的线程。"));
                            if outline(ui, tr("在全部会话中搜索")) {
                                let query = std::mem::take(&mut self.nav.query);
                                self.go(Page::Replay);
                                self.nav.filter.clear();
                                self.nav.query = query;
                            }
                        } else {
                            muted(ui, tr("换个关键词，或清除筛选后再试。"));
                            if outline(ui, tr("清除筛选")) {
                                self.go(self.nav.page);
                            }
                        }
                    });
                    return;
                }
                if matches!(self.nav.page, Page::Home | Page::Backup) {
                    self.schedule.banner(&self.db, ui);
                }
                match self.nav.page {
                    Page::Home => self.dashboard(ui),
                    Page::Library => self.library(ui),
                    Page::Organize => self.overview(ui),
                    Page::Collection | Page::Archived => self.collection(ui),
                    Page::Clean | Page::Bin => self.cleanup_page(ui, self.nav.page == Page::Bin),
                    Page::Matrix => self.matrix(ui),
                    Page::Replay => self.replay(ui),
                    Page::Compare => self.compare(ui),
                    Page::Settings => self.settings_view(ui),
                    Page::Labs => {
                        if self.skill().is_some() {
                            self.lab.set_agents(self.advice.lab_agents(&self.db));
                            self.lab
                                .show(ui, &self.db.data, &self.data.skills, &self.nav.id);
                            if self.lab.take_choose() {
                                self.open(Dialog::Choose);
                            }
                            if let Some((sid, slug, turn)) = self.lab.take_source() {
                                self.open_replay_event(&sid, &slug, None);
                                self.replay.focus_event(&sid, &slug, turn);
                            }
                            if let Some((task, prompt, feedback)) = self.lab.take_prompt_feedback()
                            {
                                self.prompt_from_report(task, prompt, feedback);
                            }
                            if let Some(feedback) = self.lab.take_feedback() {
                                self.revise_from_report(feedback);
                            }
                            if let Some(request) = self.lab.take_trial() {
                                self.selected = HashSet::from([request.candidate_id.clone()]);
                                self.install_dialog();
                                self.form.name = request.agent.clone();
                                self.trial.bind(request);
                            }
                        } else {
                            self.lab.show(ui, &self.db.data, &self.data.skills, "");
                        }
                    }
                    Page::Backup => {
                        self.backup.bind_store(&self.db);
                        self.backup.set_restricted(self.setup.restored());
                        if self.task.is_none() && matches!(self.dialog, Dialog::None) {
                            self.backup.resume_progress();
                        }
                        if self.backup.show(
                            ui,
                            &self.db.data,
                            &self.data.skills,
                            if self.nav.mode == 1 {
                                Some(&self.nav.id)
                            } else {
                                None
                            },
                        ) {
                            self.task(tr("刷新草稿"), |db, _| {
                                db.inventory()?;
                                Ok(tr("已保存独立草稿").into())
                            })
                        }
                        if let Some(action) = self.backup.take_migration_action() {
                            self.handle_migration_action(action);
                        }
                        if self.backup.take_schedule() || self.nav.focus == "schedule" {
                            self.nav.focus.clear();
                            if !self.setup.restored() {
                                self.schedule.open(&self.db, ctx);
                            }
                        }
                    }
                }
            });
        self.status_area(ctx);
        self.task_review_dialog(ctx);
        self.change_board(ctx);
        self.dialog_view(ctx);
        self.advice_dialog(ctx);
        self.setup_dialogs(ctx);
        self.schedule.show(ctx, &self.db);
        if !ctx.fonts(|fonts| fonts.has_glyph(&FontId::proportional(15.), '技')) {
            Area::new("missing-cjk".into()).anchor(Align2::CENTER_BOTTOM,vec2(0.,-37.)).order(Order::Foreground).show(ctx,|ui|{
                Frame::popup(ui.style()).show(ui,|ui|{
                    ui.colored_label(pal().bad,"Chinese font missing. Install Noto Sans CJK or Microsoft YaHei, then relaunch MySkills.");
                });
            });
        }
    }
}

#[cfg(test)]
mod tests;
