//! Local text only lives in the displayed page. Closing the view drops its
//! receivers and cancels the corresponding bounded reads.
use super::*;
use crate::i18n::tr;
use crate::logreaders::dialog::{self, Exchange};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
};

type Page = BTreeMap<usize, Arc<Exchange>>;
struct Pending<T> {
    stop: Arc<AtomicBool>,
    rx: Receiver<Option<T>>,
}
impl<T> Drop for Pending<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
enum Read<T> {
    #[default]
    Idle,
    Busy(Pending<T>),
    Ready(T),
    Failed,
}

impl<T: Send + 'static> Read<T> {
    fn start(
        ui: &Ui,
        source: Workspace<'_>,
        sid: &str,
        read: impl FnOnce(&Store, &Dataset, &str, &AtomicBool) -> anyhow::Result<T> + Send + 'static,
    ) -> Self {
        let (db, ds) = (source.0.clone(), Arc::clone(source.1));
        let sid = sid.to_owned();
        let (tx, rx) = mpsc::sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Arc::clone(&stop);
        let ctx = ui.ctx().clone();
        let thread = std::thread::Builder::new()
            .name("replay-page".into())
            .spawn(move || {
                let result = read(&db, &ds, &sid, &cancel).ok();
                if tx.send(result).is_ok() {
                    ctx.request_repaint();
                }
            });
        if thread.is_ok() {
            Self::Busy(Pending { stop, rx })
        } else {
            Self::Failed
        }
    }
    fn poll(&mut self, ui: &Ui) -> bool {
        let Self::Busy(p) = self else { return false };
        *self = match p.rx.try_recv() {
            Ok(Some(reply)) => Self::Ready(reply),
            Err(TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(120));
                return false;
            }
            _ => Self::Failed,
        };
        true
    }
}

#[derive(Default)]
pub(super) struct Answers {
    pub(super) open: bool,
    numbers: Vec<usize>,
    page: Read<Page>,
    automated: Read<BTreeSet<usize>>,
    related: Read<(usize, Exchange)>,
    from: usize,
}

impl Answers {
    pub(super) fn hidden_turns(&self) -> Option<&BTreeSet<usize>> {
        match &self.automated {
            Read::Ready(set) => Some(set),
            _ => None,
        }
    }
    pub(super) fn stop_filter(&mut self) {
        if matches!(self.automated, Read::Busy(_) | Read::Failed) {
            self.automated = Read::Idle;
        }
    }
    pub(super) fn classify(&mut self, ui: &mut Ui, source: Workspace<'_>, sid: &str) -> bool {
        if matches!(self.automated, Read::Idle) {
            self.automated = Read::start(ui, source, sid, dialog::automated_turns);
        }
        self.automated.poll(ui);
        match self.automated {
            Read::Ready(_) => true,
            Read::Failed => {
                ui.horizontal_wrapped(|ui| {
                    ui.label(rt(
                        tr("无法核对定时任务，请检查来源或重新扫描。"),
                        14.,
                        pal().warn,
                    ));
                    if link(ui, tr("重试")) {
                        self.automated = Read::Idle;
                    }
                });
                false
            }
            _ => {
                ui.label(rt(
                    tr("正在核对定时任务，保留有技能记录的轮次…"),
                    14.,
                    pal().muted,
                ));
                false
            }
        }
    }
    pub(super) fn clear_page(&mut self) {
        self.page = Read::Idle;
        self.numbers.clear();
        self.cancel_link();
    }
    pub(super) fn cancel_link(&mut self) {
        self.related = Read::Idle;
        self.from = 0;
    }
    pub(super) fn read_page(
        &mut self,
        ui: &Ui,
        source: Workspace<'_>,
        sid: &str,
        numbers: &[usize],
    ) -> bool {
        if numbers != self.numbers {
            self.clear_page();
            self.numbers = numbers.to_vec();
            let selected = self.numbers.clone();
            self.page = Read::start(ui, source, sid, move |db, ds, id, cancel| {
                Ok(dialog::read_turns(db, ds, id, &selected, cancel)?
                    .into_iter()
                    .map(|(n, x)| (n, Arc::new(x)))
                    .collect())
            });
        }
        self.page.poll(ui)
    }
    pub(super) fn get(&self, n: usize) -> Option<Arc<Exchange>> {
        match &self.page {
            Read::Ready(entries) => entries.get(&n).cloned(),
            _ => None,
        }
    }
    pub(super) fn is_loading(&self) -> bool {
        matches!(self.page, Read::Busy(_))
    }
    pub(super) fn failed(&self) -> bool {
        matches!(self.page, Read::Failed)
    }
    pub(super) fn origin_label(&self, n: usize) -> &'static str {
        if self.from == n {
            match self.related {
                Read::Busy(_) => return tr("取消查找"),
                Read::Failed => return tr("未找到对应轮次 · 重试"),
                _ => (),
            }
        }
        tr("查看主会话问答")
    }
    pub(super) fn origin(
        &mut self,
        ui: &Ui,
        source: Workspace<'_>,
        main: &str,
        n: usize,
        child: Arc<Exchange>,
    ) {
        if n == self.from && matches!(self.related, Read::Busy(_)) {
            self.cancel_link();
            return;
        }
        self.from = n;
        self.related = Read::start(ui, source, main, move |db, ds, id, cancel| {
            dialog::read_origin(db, ds, id, &child, cancel)
        });
    }
    pub(super) fn linked(&mut self, ui: &Ui) -> Option<(usize, Exchange)> {
        if self.related.poll(ui)
            && matches!(self.related, Read::Ready(_))
            && let Read::Ready(reply) = std::mem::take(&mut self.related)
        {
            return Some(reply);
        }
        None
    }
    pub(super) fn focus_link(&mut self, n: usize, reply: Exchange) {
        self.open = true;
        self.numbers = vec![n];
        self.page = Read::Ready(BTreeMap::from([(n, Arc::new(reply))]));
    }
}
impl ReplayUi {
    pub fn close_answers(&mut self) {
        self.answers = Answers::default();
        self.read_request = None;
        if self
            .browse
            .back_to
            .as_ref()
            .is_some_and(|f| f.range == Range::Conversation)
        {
            self.browse.back_to = None;
        }
        self.browse.single = false;
        self.browse.long.clear();
        if self.browse.range == Range::Conversation {
            self.browse.range = Range::All;
        }
        if matches!(self.pending, Some(Focus::Linked(..))) {
            self.pending = None;
        }
    }
    pub fn answers_open(&self) -> bool {
        self.answers.open
    }
    /// Only a deliberate click on a session, never a search result auto-selection.
    pub fn read_selected(&mut self, sid: &str) {
        if !self.concealed {
            self.read_request = Some(sid.to_owned());
        }
    }
}
