//! Keep improvement notes, experiment evidence and deployment receipts linked.
use super::*;
use anyhow::{Context as _, ensure};
use myskills::i18n::{msg, tr};
use myskills::{changes, lab, replay_ui::SessionLabels};
mod decisions;
mod display;
mod history;
mod review;

#[derive(Default)]
pub(super) struct Hub {
    pub(super) items: Vec<V>,
    error: String,
    board: Option<Board>,
    pub(super) deployment: Option<V>,
}

#[derive(Default)]
struct Board {
    item: V,
    task: String,
    slug: String,
    skill: String,
    summary: String,
    draft: String,
    diagnosis: V,
    origin: Option<changes::Origin>,
    observed: V,
    decision_reason: String,
    decision: Option<decisions::Decision>,
    related_tasks: decisions::RelatedTasks,
    reports: Vec<V>,
    review: review::Selection,
    plans: HashSet<String>,
    agent: String,
    sandboxes: Vec<V>,
    error: String,
    confirm: bool,
    search: String,
    reselect: bool,
    discard: bool,
    dirty: bool,
    cached_for: String,
    last_read: Option<std::sync::Weak<Dataset>>,
    pending: Option<Command>,
}

fn stage(v: &V) -> &'static str {
    match text(&v["stage"]) {
        "draft" => tr("待对照"),
        "validated" => tr("可试用"),
        "trial" => tr("试用中"),
        "kept" => tr("已保留"),
        "reverted" => tr("已撤回"),
        "paused" => tr("已搁置"),
        _ => tr("待处理"),
    }
}
impl Hub {
    pub(super) fn visible(&self) -> bool {
        self.board.is_some()
    }
    pub(super) fn refresh(&mut self, db: &Store) {
        match changes::list(db) {
            Ok(items) => {
                self.items = items;
                self.error.clear();
            }
            Err(e) => self.error = msg!("暂时无法读取改进记录。{e}", e),
        }
    }
    fn current(&self) -> Option<&V> {
        self.items
            .iter()
            .filter(|item| {
                matches!(
                    text(&item["stage"]),
                    "trial" | "pending" | "draft" | "validated"
                )
            })
            .min_by_key(|item| item["stage"] != "trial")
    }
    pub(super) fn next(&self) -> Option<(String, String)> {
        self.current().map(|v| {
            let label = if v["stage"] == "trial" {
                tr("查看试用结果")
            } else {
                tr("继续改进")
            };
            (
                format!("{label} · {}", truncate(text(&v["slug"]), 20)),
                format!("{}   {}", stage(v), truncate(text(&v["summary"]), 24)),
            )
        })
    }
}
impl App {
    pub(super) fn open_changes(&mut self) {
        self.tracking.refresh(&self.db);
        let id = self.nav.id.clone();
        let item = self
            .tracking
            .items
            .iter()
            .find(|i| i["skillId"] == id)
            .cloned();
        if let Some(item) = item {
            self.show_change(item)
        } else {
            self.tracking.board = Some(Board {
                skill: id,
                ..Default::default()
            });
        }
    }
    pub(super) fn resume_change(&mut self) {
        if let Some(item) = self.tracking.current().cloned() {
            self.show_change(item);
        }
    }
    fn show_change(&mut self, item: V) {
        self.tracking.board = Some(Board {
            skill: text(&item["skillId"]).into(),
            task: text(&item["taskId"]).into(),
            origin: changes::Origin::from_pointer(&item["signal"]),
            slug: text(&item["slug"]).into(),
            item,
            ..Default::default()
        });
    }
    pub(super) fn start_change(&mut self, task: &str, slug: &str) {
        self.start_change_at(task, slug, None)
    }
    pub(super) fn start_change_at(
        &mut self,
        task: &str,
        slug: &str,
        origin: Option<changes::Origin>,
    ) {
        let mut sources = self.data.skills.iter().filter(|s| {
            s["slug"] == slug && s["archived"] != true && s["locations"][0]["scope"] != "草稿"
        });
        let first = sources.next();
        let skill = if sources.next().is_none() {
            first.map(|s| text(&s["id"])).unwrap_or_default()
        } else {
            ""
        };
        self.tracking.board = Some(Board {
            skill: skill.into(),
            origin,
            task: task.into(),
            slug: slug.into(),
            ..Default::default()
        });
    }
}
enum Command {
    Close,
    Open(V),
    New,
    Start,
    Edit,
    Pause,
    Resume,
    Sandbox(V),
    Remove(V),
    Event(V),
    Task(String),
    Case(V),
    Assign(String),
    Compare,
    Verify,
    Report(String),
    BindTrial,
    Recover(String),
    Keep,
    Undo,
    Reverted,
    Settings,
}
pub(super) fn update(db: &Store, item: &V, action: &str, body: V) -> Result<V> {
    changes::update(
        db,
        text(&item["id"]),
        item["rev"].as_i64().unwrap_or(0),
        action,
        &body,
    )
}
impl Board {
    fn fetch(&mut self, ds: &Arc<Dataset>, db: &Store) -> Result<()> {
        let weak = Arc::downgrade(ds);
        if self.skill == self.cached_for
            && self.last_read.as_ref().is_some_and(|old| old.ptr_eq(&weak))
        {
            return Ok(());
        }
        self.cached_for = self.skill.clone();
        self.last_read = Some(weak);
        self.diagnosis = V::Null;
        self.observed = V::Null;
        self.related_tasks = Default::default();
        self.reports.clear();
        self.review = review::Selection::default();
        self.confirm = false;
        self.sandboxes = manage::sandboxes(db)?;
        if self.skill.is_empty() {
            return Ok(());
        }
        let v = &self.item;
        self.diagnosis = changes::diagnose_at(ds, &self.task, &self.skill, self.origin.as_ref());
        if v.is_null() {
            return Ok(());
        }
        self.observed = changes::observe(ds, v);
        self.draft = text(&v["candidateId"]).into();
        self.plans = list(&v["planUids"])
            .iter()
            .map(|k| text(k).to_owned())
            .collect();
        self.agent = text(&v["agent"]).into();
        if self.draft.is_empty() {
            return Ok(());
        }
        let call = |action: &str, uid: &str| {
            lab::handle(
                action,
                &json!({"id":self.skill,"uid":uid}),
                &db.data,
                &ds.skills,
            )
        };
        let status = call("status", "")?;
        for p in list(&status["plans"]) {
            if p["done"] == true
                && p["comparison"] == lab::VERSION
                && p["version"] == v["baseline"]
                && p["candidateVersion"] == v["candidateVersion"]
                && p["candidateId"] == self.draft
            {
                self.reports.push(call("report", text(&p["uid"]))?);
            }
        }
        Ok(())
    }
    fn selected_reports(&self) -> Vec<V> {
        self.reports
            .iter()
            .filter(|r| self.plans.contains(text(&r["plan"]["uid"])))
            .cloned()
            .collect()
    }
}
impl App {
    pub(super) fn change_board(&mut self, ctx: &Context) {
        let Some(mut b) = self.tracking.board.take() else {
            return;
        };
        let ds = self.data.clone();
        if let Err(e) = b.fetch(&ds, &self.db) {
            b.error = e.to_string();
        }
        if !self.tracking.error.is_empty() {
            b.error.clone_from(&self.tracking.error);
        }
        let labels = SessionLabels {
            titles: &self.names.titles,
            widths: &self.threads.widths,
            skill: None,
        };
        let Some(action) = b.show(ctx, &ds, &self.tracking.items, self.task.is_some(), labels)
        else {
            self.tracking.board = Some(b);
            return;
        };
        b.error.clear();
        let result = self.change_action(&mut b, action);
        match result {
            Ok(true) => (),
            other => {
                if let Err(e) = other {
                    b.error = e.to_string();
                }
                self.tracking.board = Some(b);
            }
        }
    }
    fn change_action(&mut self, b: &mut Board, action: Command) -> Result<bool> {
        let ds = self.data.clone();
        let v = &b.item;
        let db = &self.db;
        let item = match action {
            Command::Close => return Ok(true),
            Command::New => {
                *b = Board {
                    skill: b.skill.clone(),
                    ..Default::default()
                };
                return Ok(false);
            }
            Command::Open(item) => item,
            Command::Start => {
                changes::start_at(db, &ds, &b.task, &b.skill, &b.summary, b.origin.as_ref())?
            }
            Command::Pause => update(db, v, "pause", V::Null)?,
            Command::Resume => update(db, v, "resume", V::Null)?,
            Command::Assign(id) => update(db, v, "draft", json!({"candidateId":id}))?,
            Command::Verify => update(db, v, "plan", json!({"agent":b.agent,"planUids":b.plans}))?,
            Command::Keep => changes::decide(db, &ds, v, "keep", &b.decision_reason)?,
            Command::Reverted => changes::decide(db, &ds, v, "revert", &b.decision_reason)?,
            Command::Recover(op) => update(db, v, "trial", json!({"op":op}))?,
            Command::Undo => {
                let op = ds
                    .changes
                    .iter()
                    .find(|op| {
                        op["op"] == v["op"] && op["undone"] == false && op["action"] == "升级快照"
                    })
                    .context(tr("没有可回退的部署回执，请检查变更记录"))?;
                self.open(Dialog::Undo(op.clone()));
                return Ok(true);
            }
            Command::Settings => {
                self.go(Page::Settings);
                return Ok(true);
            }
            Command::Sandbox(skill) => {
                self.task(tr("核对隔离副本"), move |db, _| {
                    manage::sandbox(&db, &skill)?;
                    Ok(tr("隔离副本已核对。可从改进跟踪查看位置。").into())
                });
                return Ok(false);
            }
            Command::Remove(copy) => {
                self.task(tr("移除未修改的隔离副本"), move |db, _| {
                    manage::discard_sandbox(&db, &copy)?;
                    Ok(tr("已移除本次隔离副本").into())
                });
                return Ok(false);
            }
            Command::Event(e) => {
                let r = ds
                    .sessions
                    .iter()
                    .find(|r| r["id"] == e["sid"])
                    .context(tr("原会话已移出索引"))?;
                let sid = text(&r["id"]);
                let slug = ds
                    .skills
                    .iter()
                    .find(|s| s["id"] == b.skill)
                    .map(|s| text(&s["slug"]))
                    .unwrap_or(&b.slug);
                let n = e["event"].as_u64().context(tr("没有可跳转的实际事件"))? as usize;
                ensure!(
                    r["events"][n]["skill"] == slug
                        && r["events"][n]["turn"] == e["turn"]
                        && !ds.retained.contains(sid)
                        && myskills::access::enabled(
                            &ds.config,
                            &format!("logs|{}", text(&r["agent"]))
                        )
                        && changes::Origin::from_pointer(&e).is_none_or(|o| o.matches(r, n)),
                    "{}",
                    tr("索引已变化，请重新核对事件")
                );
                self.open_replay_event(sid, slug, Some(n));
                return Ok(true);
            }
            Command::Task(id) => {
                let t = ds
                    .tasks
                    .items
                    .iter()
                    .find(|t| t.id == id)
                    .context(tr("任务范围已变化，请重新选择"))?;
                self.task_review = Some(task_review::Review::new(&ds, t));
                return Ok(true);
            }
            Command::Edit => {
                let src = ds
                    .skills
                    .iter()
                    .find(|s| s["id"] == b.skill)
                    .context(tr("技能已移出当前范围"))?;
                ensure!(
                    src["version"] == v["baseline"],
                    "{}",
                    tr("当前版本已变，需重新诊断")
                );
                self.begin_revision(&b.skill, text(&v["summary"]));
                return Ok(true);
            }
            Command::Case(e) => {
                self.go(Page::Labs);
                self.nav.id.clone_from(&b.skill);
                self.lab.new_case(
                    &b.skill,
                    text(&e["agent"]),
                    text(&e["sid"]),
                    e["turn"].as_i64().unwrap_or(1),
                );
                return Ok(true);
            }
            Command::Compare => {
                ensure!(
                    ds.skills
                        .iter()
                        .any(|s| s["id"] == b.skill && s["version"] == v["baseline"])
                        && ds
                            .skills
                            .iter()
                            .any(|s| s["id"] == b.draft && s["version"] == v["candidateVersion"]),
                    "{}",
                    tr("请先核对基线与草稿版本")
                );
                self.go(Page::Labs);
                self.nav.id.clone_from(&b.skill);
                self.lab.compare_version(&b.skill, &b.draft);
                return Ok(true);
            }
            Command::Report(uid) => {
                self.go(Page::Labs);
                self.nav.id.clone_from(&b.skill);
                self.lab.open_report(&b.skill, &uid);
                return Ok(true);
            }
            Command::BindTrial => {
                let draft = ds
                    .skills
                    .iter()
                    .find(|s| s["id"] == v["candidateId"] && s["version"] == v["candidateVersion"])
                    .context(tr("草稿已变化，请重新选择"))?;
                let reports = b.selected_reports();
                ensure!(
                    !reports.is_empty() && reports.len() == list(&v["planUids"]).len(),
                    "{}",
                    tr("验证依据不全，请重新核对报告")
                );
                self.selected = HashSet::from([b.draft.clone()]);
                self.install_dialog();
                self.form.name.clone_from(&b.agent);
                self.trial.bind_reviewed(&reports, &b.agent, draft);
                self.tracking.deployment = Some(v.clone());
                return Ok(true);
            }
        };
        self.tracking.refresh(&self.db);
        self.show_change(item);
        Ok(true)
    }
}
