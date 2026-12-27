//! Display-only names. No additions to the dataset used for exports,
//! diagnostics, backups, recommendation requests, or saved experiments.
use super::*;
use dialogs::Check;
use myskills::i18n::tr;
use std::collections::HashMap;

#[derive(Default)]
pub(super) struct Names {
    pub(super) titles: HashMap<String, String>,
    folded: HashMap<String, String>,
    read: Check<HashMap<String, String>>,
    main: Option<Receiver<HashMap<String, String>>>,
    hidden: bool,
    pending: bool,
    requested: bool,
}

impl Names {
    pub(super) fn forget(&mut self, sid: &str) {
        self.titles.remove(sid);
        self.folded.remove(sid);
        // Results already in flight belong to the previous file.
        self.read = Default::default();
        self.main = None;
        self.pending = false;
        self.requested = false;
    }
    pub(super) fn busy(&self) -> bool {
        matches!(self.read, Check::Checking(_))
    }
    pub(super) fn reset(&mut self, after_scan: bool) {
        *self = Self {
            hidden: self.hidden,
            pending: after_scan && !self.hidden,
            ..Default::default()
        };
    }
    pub(super) fn matches(&self, row: &V, query: &str) -> bool {
        self.folded
            .get(text(&row["id"]))
            .is_some_and(|t| t.contains(query))
    }
}

impl App {
    pub(super) fn matches_title(&self, i: usize, query: &str) -> bool {
        if self.names.titles.is_empty() {
            return false;
        }
        let rows = &self.data.sessions;
        let root = self.threads.root(i);
        self.names.matches(&rows[i], query) || (root != i && self.names.matches(&rows[root], query))
    }
    pub(super) fn set_titles(&mut self, titles: HashMap<String, String>) {
        self.names.folded = titles
            .iter()
            .map(|(k, v)| (k.clone(), v.to_lowercase()))
            .collect();
        self.names.titles = titles;
        self.lib.invalidate_sessions();
        self.reveal = true;
    }
    fn request_titles(&mut self, manual: bool) {
        self.names.pending = false;
        self.names.requested = manual;
        self.names.hidden = false;
        let ds = self.data.clone();
        let store = self.db.clone();
        let (tx, rx) = channel();
        self.names.main = Some(rx);
        self.names.read.start(move || {
            myskills::logreaders::titles::read_in_stages(&store, &ds, |main| {
                tx.send(main.clone()).is_ok()
            })
        });
    }
    pub(super) fn poll_titles(&mut self, ctx: &Context) {
        if self.names.pending
            && (self.nav.page == Page::Replay || matches!(self.dialog, Dialog::Search))
            && self.task.is_none()
            && !self.privacy_busy()
            && !self.data.sessions.is_empty()
        {
            self.request_titles(false);
        }
        if self.names.read.poll(ctx).is_none() {
            if let Some(main) = self.names.main.as_ref().and_then(|rx| rx.try_recv().ok()) {
                self.names.main = None;
                if !main.is_empty() && self.db.check_sources(&self.data).is_ok() {
                    self.set_titles(main);
                }
            }
            return;
        }
        self.names.main = None;
        let Check::Checked(result) = std::mem::take(&mut self.names.read) else {
            return;
        };
        if let Ok(titles) = result
            && self.db.check_sources(&self.data).is_ok()
        {
            if titles.is_empty() && self.names.requested {
                self.note(tr("没有匹配的本机标题，已按项目和技能显示。"));
            }
            self.set_titles(titles);
        } else {
            self.set_titles(HashMap::new());
            if self.names.requested {
                self.note(tr("本机标题不可用，请检查会话来源后重试。"));
            }
        }
    }
    pub(super) fn title_control(&mut self, ui: &mut Ui) {
        if self.names.busy() {
            ui.spinner();
            return;
        }
        if self.data.config["days"] == 0 || self.data.sessions.is_empty() {
            return;
        }
        let empty = self.names.titles.is_empty();
        let label = if empty {
            tr("读取标题")
        } else {
            tr("隐藏标题")
        };
        let response = ui.add_enabled(
            self.task.is_none(),
            Button::new(RichText::new(label).size(12.).color(pal().accent)).frame(false),
        );
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(if empty {
            tr("只从已启用的会话来源核对本机标题与子线程名，含 Codex 的 session_index.jsonl。仅在本窗口显示和搜索，不读取提问作为标题。")
        } else {
            tr("本窗口移除标题和标题搜索，保留项目、技能和短编号。")
        }).clicked() {
            if empty {
                self.request_titles(true);
            } else {
                self.names.hidden=true;
                self.names.reset(false);
                self.lib.invalidate_sessions();
                self.reveal=true;
            }
        }
    }
}
