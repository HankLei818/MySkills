//! Permissions are a draft until a scan is committed. Discovery never runs on the UI thread.
use super::*;
use myskills::access::{Report, Source, State, inspect};
use myskills::i18n::{msg, tr};
use std::{path::Path, sync::mpsc::TryRecvError};
mod dialogs;
mod panel;
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Group {
    Skills,
    Logs,
    Project,
}
impl Group {
    fn key(self) -> &'static str {
        match self {
            Self::Skills => "skills",
            Self::Logs => "logs",
            Self::Project => "project",
        }
    }
    fn title(self) -> &'static str {
        match self {
            Self::Skills => tr("技能目录"),
            Self::Logs => tr("会话记录"),
            Self::Project => tr("项目目录"),
        }
    }
    fn includes(self, source: &Source) -> bool {
        source.id.split('|').next() == Some(self.key())
    }
    fn active(self, cfg: &V) -> bool {
        match self {
            Self::Skills => cfg["skills"] != false,
            Self::Logs => cfg["days"] != 0,
            Self::Project => Self::Skills.active(cfg) && cfg["project"] != false,
        }
    }
    fn toggle(self, cfg: &mut V, last_days: &mut i64) {
        let on = !self.active(cfg);
        match self {
            Self::Skills => {
                cfg["skills"] = json!(on);
                if !on {
                    cfg["project"] = json!(false);
                }
            }
            Self::Logs => {
                if !on {
                    *last_days = cfg["days"].as_i64().unwrap_or(30);
                }
                cfg["days"] = json!(if !on {
                    0
                } else if *last_days != 0 {
                    *last_days
                } else {
                    30
                });
            }
            Self::Project => cfg["project"] = json!(on && Self::Skills.active(cfg)),
        }
    }
}

#[derive(Clone)]
enum Popup {
    Sources(Group),
    Issues,
    Repair(Source),
    Remove(String),
    Grant {
        path: PathBuf,
        previous: Option<String>,
    },
    Write(PathBuf),
    Help,
    Estimate,
}

#[derive(Default)]
pub(super) struct AccessUi {
    pub(super) report: Option<Report>,
    // At most one worker and one queued update. A stale result is never applied.
    worker: Option<Receiver<Result<Report>>>,
    due: Option<Instant>,
    scope: Option<V>,
    last_days: i64,
    focused: bool,
    error: bool,
    popup: Option<Popup>,
    feedback: bool,
}
const KEYS: [&str; 7] = [
    "skills",
    "project",
    "days",
    "roots",
    "noDirs",
    "noLogs",
    "disabledRoots",
];
impl AccessUi {
    pub(super) fn checking(&self) -> bool {
        self.worker.is_some() || self.due.is_some()
    }
    pub(super) fn is_open(&self) -> bool {
        self.popup.is_some()
    }
    pub(super) fn stop_check(&mut self) {
        *self = Self::default();
    }
    fn queue(&mut self, cfg: &V, delay: Duration) {
        self.scope = Some(cfg.clone());
        self.error = false;
        self.due = Some(Instant::now() + delay);
    }
    fn recheck(&mut self, cfg: &V) {
        self.feedback = true;
        self.queue(cfg, Duration::ZERO);
    }
}

impl App {
    pub(super) fn request_check(&mut self) {
        self.access.queue(&self.settings, Duration::ZERO);
    }

    pub(super) fn poll_check(&mut self, ctx: &Context) {
        let access = &mut self.access;
        let Some(scope) = access.scope.as_ref() else {
            return;
        };
        let focus = ctx.input(|i| i.focused);
        let returned = focus && !access.focused;
        access.focused = focus;
        if KEYS.iter().any(|k| scope[*k] != self.settings[*k]) {
            access.queue(&self.settings, Duration::from_millis(125));
        } else if returned
            && !access.checking()
            && access
                .report
                .as_ref()
                .is_some_and(|r| r.issues().next().is_some())
        {
            access.queue(&self.settings, Duration::ZERO);
        }
        if let Some(rx) = &access.worker {
            match rx.try_recv() {
                Ok(Err(error)) => {
                    access.stop_check();
                    if !self.dirty() && self.task.is_none() {
                        self.reload();
                    }
                    self.note(msg!("读取范围检查已停止。{error}", error));
                    return;
                }
                Ok(Ok(report)) => {
                    access.worker = None;
                    if access.due.is_none() {
                        if let Some(Popup::Repair(source)) = &access.popup
                            && let Some(current) = report.find(&source.id)
                            && current.state != source.state
                        {
                            if current.state.issue() {
                                access.popup = Some(Popup::Repair(current.clone()));
                            } else {
                                access.popup = None;
                                access.feedback = true;
                            }
                        }
                        access.report = Some(report);
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    access.worker = None;
                    access.error = access.due.is_none();
                    if access.error {
                        access.report = None;
                    }
                }
                Err(TryRecvError::Empty) => {}
            }
        }
        if access.worker.is_none() && access.due.is_some_and(|t| t <= Instant::now()) {
            access.due = None;
            let (tx, rx) = channel();
            let db = self.db.clone();
            let config = self.settings.clone();
            let data = self.data.clone();
            let repaint = ctx.clone();
            access.worker = Some(rx);
            std::thread::spawn(move || {
                let old = if data.status["readable"].is_null() {
                    myskills::access::legacy(&data.skills, &data.sessions)
                } else {
                    data.status["readable"].clone()
                };
                let report = db.check_sources(&data).and_then(|()| {
                    let report = inspect(&db.home, &db.data, &config, &old);
                    db.check_sources(&data)?;
                    Ok(report)
                });
                if tx.send(report).is_ok() {
                    repaint.request_repaint();
                }
            });
        }
        if access.checking() {
            ctx.request_repaint_after(Duration::from_millis(70));
        } else if std::mem::take(&mut access.feedback) {
            let message = match &access.report {
                None => tr("检查未完成，请重试").to_owned(),
                Some(r) => match r.issues().count() {
                    0 if r.sources.iter().any(|s| s.state == State::Ready) => {
                        tr("已检查，当前可用来源均可读取").into()
                    }
                    0 => tr("当前没有可读取的来源").into(),
                    n => msg!("仍有 {n} 个来源受限，可稍后处理", n),
                },
            };
            self.note(message);
        }
    }
    pub(super) fn write_issue(&mut self, path: PathBuf) {
        self.access.popup = Some(Popup::Write(path));
    }
}

fn exclusion(id: &str) -> Option<(&'static str, &str)> {
    let (group, name) = id.split_once('|')?;
    Some((
        match group {
            "skills" => "noDirs",
            "logs" => "noLogs",
            "folder" => "disabledRoots",
            _ => return None,
        },
        name,
    ))
}
fn set_source(cfg: &mut V, id: &str, on: bool) {
    if id == "project" {
        cfg["project"] = json!(on && Group::Skills.active(cfg));
        return;
    }
    if let Some((key, name)) = exclusion(id) {
        // Older profiles had a single "自定义" switch. Enabling one folder
        // must not implicitly grant access to all its disabled neighbours.
        if key == "disabledRoots" && on && list(&cfg["noDirs"]).iter().any(|s| s == "自定义") {
            cfg["disabledRoots"] = cfg["roots"].clone();
            set_source(cfg, "skills|自定义", true);
        }
        let mut entries = list(&cfg[key]).to_vec();
        entries.retain(|x| x != name);
        if !on {
            entries.push(json!(name));
        }
        entries.sort_by(|a, b| text(a).cmp(text(b)));
        if !entries.is_empty() || !cfg[key].is_null() {
            cfg[key] = V::Array(entries);
        }
    }
}
fn source_title(s: &Source) -> String {
    match s.id.split('|').next() {
        Some("logs") => msg!("{} · 会话记录", s.name),
        Some("skills") => msg!("{} · 技能目录", s.name),
        Some("project") => tr("项目目录").into(),
        _ => s
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}
fn forget_folder(cfg: &mut V, path: &str) {
    if let Some(a) = cfg["roots"].as_array_mut() {
        a.retain(|v| v != path);
    }
    set_source(cfg, &format!("folder|{path}"), true);
}
fn register_folder(db: &Store, cfg: &mut V, path: &Path, previous: Option<&str>) -> Result<()> {
    let path = path.canonicalize()?;
    anyhow::ensure!(
        path.is_dir()
            && path.parent().is_some()
            && !db.home.starts_with(&path)
            && !path.starts_with(&db.data),
        "{}",
        tr("请选择具体技能目录，避开主目录与 MySkills 数据目录")
    );
    let name = path
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("{}", tr("目录名称无法保存")))?;
    let duplicate = list(&cfg["roots"]).iter().map(text).any(|p| {
        Some(p) != previous
            && (p == name
                || (myskills::access::enabled(cfg, &format!("folder|{p}"))
                    && Path::new(p).canonicalize().ok().as_ref() == Some(&path)))
    });
    anyhow::ensure!(!duplicate, "{}", tr("该目录已添加"));
    if let Some(old) = previous {
        forget_folder(cfg, old);
    }
    let mut entries = list(&cfg["roots"]).to_vec();
    entries.push(json!(name));
    cfg["roots"] = V::Array(entries);
    set_source(cfg, &format!("folder|{name}"), true);
    Ok(())
}

pub(super) fn shield(p: &Painter, pt: Pos2, color: C) {
    let pen = Stroke::new(1.4_f32, color);
    p.add(Shape::closed_line(
        [
            (-6., -5.),
            (0., -7.),
            (6., -5.),
            (6., 1.),
            (4., 4.),
            (0., 7.),
            (-4., 4.),
            (-6., 1.),
        ]
        .map(|(x, y)| pt + vec2(x, y))
        .to_vec(),
        pen,
    ));
    p.add(Shape::line(
        vec![
            pt + vec2(-2.6, 0.),
            pt + vec2(-0.6, 1.9),
            pt + vec2(2.7, -2.),
        ],
        pen,
    ));
}
