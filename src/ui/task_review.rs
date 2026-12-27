//! A review belongs to a delivery. Existing per-skill notes remain visible in
//! the thread where they were made and are never silently promoted to verdicts.
use super::*;
use myskills::i18n::{msg, tr};
use myskills::tasks::Task as Delivery;
mod panels;
mod threads;

pub(super) fn next(ds: &Dataset) -> Option<usize> {
    ds.tasks
        .items
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.formal() && t.review["canUndo"] != true)
        .filter_map(|(i, t)| {
            let mut seen = false;
            let mut failure = false;
            for part in &t.parts {
                for e in list(&ds.sessions[part.session]["events"]) {
                    if part.contains(e["turn"].as_i64().unwrap_or(1)) {
                        seen = true;
                        failure |= e["failed"] == true;
                    }
                }
            }
            seen.then_some((!failure, t.uncertain, i))
        })
        .min()
        .map(|(_, _, i)| i)
}

#[derive(Default)]
pub(super) struct Review {
    id: String,
    tab: usize,
    draft: V,
    original: V,
    tags: String,
    reason: String,
    evidence: String,
    summary: V,
    metrics: Option<V>,
    pick: String,
    add: String,
    filter: usize,
    search: String,
    page: usize,
    part: usize,
    split: i64,
    parent: String,
    parent_turn: i64,
    message: String,
    separate: bool,
    discard: bool,
    error: bool,
    pending: Option<Command>,
}

#[derive(Debug)]
enum Command {
    Improve(String),
    Save,
    Undo,
    Close,
    Move(usize),
    Event(usize, Option<usize>),
    Split(String, i64, bool),
    Assign(String, Option<String>),
    Case(usize, String, i64),
}

impl Review {
    pub(super) fn new(ds: &Dataset, t: &Delivery) -> Self {
        let r = &t.review;
        let mut view = Self {
            id: t.id.clone(),
            draft: if r.is_object() { r.clone() } else { json!({}) },
            reason: text(&r["reason"]).into(),
            evidence: text(&r["evidence"]).into(),
            tags: list(&r["tags"])
                .iter()
                .map(text)
                .collect::<Vec<_>>()
                .join("，"),
            summary: t.summary(&ds.sessions),
            split: t.parts[0].start + 1,
            parent_turn: 1,
            ..Default::default()
        };
        view.original = view.payload();
        view
    }
    fn payload(&self) -> V {
        let mut v = self.draft.clone();
        v["tags"] = json!(
            self.tags
                .split([',', '，'])
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        );
        v["reason"] = json!(self.reason.trim());
        v["evidence"] = json!(self.evidence.trim());
        v
    }
    pub(super) fn dirty(&self) -> bool {
        self.original != self.payload()
    }
    fn render(&mut self, ctx: &Context, ds: &Dataset, t: &Delivery) -> Option<Command> {
        let mut cmd = None;
        let response = Modal::new(Id::new("task-review")).show(ctx, |ui| {
            let screen = ctx.screen_rect();
            let width = (screen.width() - 86.).min(824.);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 8.;
            let row = &ds.sessions[t.parts[0].session];
            ui.horizontal(|ui| {
                heading(ui, tr("任务验收"), 21.);
                ui.add_space(6.);
                muted(
                    ui,
                    msg!(
                        "{}  ·  {} 个线程  ·  {}",
                        truncate(myskills::i18n::project(text(&row["project"])), 23),
                        t.parts.len(),
                        threads::stamp(t)
                    ),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link(ui, tr("关闭  ×")) {
                        cmd = Some(Command::Close);
                    }
                    if t.uncertain {
                        ui.colored_label(pal().warn, tr("归属待确认"));
                    }
                });
            });
            ui.horizontal(|ui| {
                for (i, label) in [
                    tr("验收结果"),
                    tr("技能职责"),
                    tr("线程与成本"),
                    tr("质量概览"),
                    tr("全部任务"),
                ]
                .iter()
                .enumerate()
                {
                    if tab(ui, label, self.tab == i) {
                        self.tab = i;
                        self.message.clear();
                    }
                }
            });
            ui.separator();
            let h = (screen.height() - 264.).clamp(280., 520.);
            ui.allocate_ui_with_layout(vec2(width, h), Layout::top_down(Align::Min), |ui| {
                ScrollArea::vertical()
                    .id_salt(("task-page", &self.id, self.tab))
                    .auto_shrink([false; 2])
                    .max_height(h)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        match self.tab {
                            0 => self.verdict(ui, t),
                            1 => self.responsibility(ui, ds, t, &mut cmd),
                            2 => self.threads(ui, ds, t, &mut cmd),
                            3 => self.quality(ui, ds),
                            _ => self.queue(ui, ds, &mut cmd),
                        }
                    });
            });
            ui.separator();
            ui.horizontal(|ui| {
                if self.discard {
                    ui.colored_label(pal().warn, tr("本次编辑尚未保存。"));
                    if link(ui, tr("继续编辑")) {
                        self.discard = false;
                        self.pending = None;
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if outline(ui, tr("放弃并继续")) {
                            cmd = self.pending.take();
                            self.discard = false;
                            self.original = self.payload();
                        }
                    });
                    return;
                }
                let status = if !self.message.is_empty() && (self.error || !self.dirty()) {
                    self.message.as_str()
                } else if self.dirty() {
                    tr("修改尚未保存")
                } else if t.formal() {
                    tr("已有验收依据 · 计入质量指标")
                } else if t.review["canUndo"] == true {
                    tr("仅本机记录 · 未计入通过率")
                } else {
                    tr("尚未验收 · 本次交付只计一次")
                };
                ui.add(
                    Label::new(RichText::new(truncate(status, 34)).color(if self.error {
                        pal().bad
                    } else {
                        pal().muted
                    }))
                    .truncate(),
                )
                .on_hover_text(status);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if self.tab <= 1 {
                        if ui
                            .add_enabled_ui(self.dirty(), |ui| primary(ui, tr("保存记录")))
                            .inner
                        {
                            cmd = Some(Command::Save);
                        }
                        if t.review["canUndo"] == true && !self.dirty() && link(ui, tr("撤销上次"))
                        {
                            cmd = Some(Command::Undo);
                        }
                    } else if link(ui, tr("返回验收")) {
                        self.tab = 0;
                    }
                });
            });
        });
        if response.should_close() && !self.discard && cmd.is_none() {
            cmd = Some(Command::Close);
        }
        if self.dirty() && cmd.is_some() && !matches!(cmd, Some(Command::Save)) {
            self.pending = cmd.take();
            self.discard = true;
        }
        cmd
    }
}

impl App {
    pub(super) fn open_task_queue(&mut self) {
        if let Some(t) = self.data.tasks.items.get(self.next_review.unwrap_or(0)) {
            self.task_review = Some(Review::new(&self.data, t));
        } else {
            self.note(tr("扫描会话后可复核任务"));
        }
    }
    pub(super) fn review_thread(&mut self, turn: i64) {
        if let Some(i) = self.data.tasks.locate(&self.nav.sid, turn) {
            let t = &self.data.tasks.items[i];
            let mut r = Review::new(&self.data, t);
            r.part = t
                .parts
                .iter()
                .position(|p| {
                    self.data.sessions[p.session]["id"] == self.nav.sid && p.contains(turn)
                })
                .unwrap_or(0);
            r.split = turn.max(t.parts[r.part].start + 1);
            self.task_review = Some(r);
        } else {
            self.note(tr("未找到该回合对应的任务"));
        }
    }
    pub(super) fn task_review_dialog(&mut self, ctx: &Context) {
        let Some(mut view) = self.task_review.take() else {
            return;
        };
        let ds = self.data.clone();
        let Some(t) = ds.tasks.items.iter().find(|t| t.id == view.id) else {
            self.note(tr("任务范围已更新，请重新选择"));
            return;
        };
        let Some(action) = view.render(ctx, &ds, t) else {
            self.task_review = Some(view);
            return;
        };
        let rev = view.draft["rev"].as_i64().unwrap_or(0);
        let mut sid = text(&ds.sessions[t.parts[0].session]["id"]).to_owned();
        let mut turn = t.parts[0].start;
        let result = match action {
            Command::Close => return,
            Command::Improve(slug) => {
                self.start_change(&t.id, &slug);
                return;
            }
            Command::Move(i) => {
                self.task_review = Some(Review::new(&ds, &ds.tasks.items[i]));
                return;
            }
            Command::Event(i, event) => {
                let r = &ds.sessions[i];
                let id = text(&r["id"]);
                let slug = event
                    .map(|n| text(&r["events"][n]["skill"]))
                    .unwrap_or_default();
                self.session(id, slug);
                if let Some(n) = event {
                    self.replay.focus_index(id, n);
                }
                return;
            }
            Command::Case(i, slug, n) => {
                let r = &ds.sessions[i];
                self.open_skill(&slug, Page::Labs);
                if self.nav.page == Page::Labs {
                    self.lab
                        .new_case(&self.nav.id, text(&r["agent"]), text(&r["id"]), n);
                } else {
                    self.task_review = Some(view);
                }
                return;
            }
            Command::Save => self.db.review_task(&t.id, rev, view.payload()),
            Command::Undo => self.db.undo_task_review(&t.id, rev),
            Command::Split(s, n, split) => {
                sid = s;
                turn = n;
                self.db.split_task(&sid, n, split)
            }
            Command::Assign(s, parent) => {
                sid = s;
                turn = 1;
                match parent.as_deref() {
                    Some(p) if !p.is_empty() => self.db.assign_task_at(&sid, p, view.parent_turn),
                    p => self.db.assign_task(&sid, p),
                }
            }
        };
        match result {
            Ok(()) => {
                self.reload();
                if let Some(i) = self.data.tasks.locate(&sid, turn) {
                    let tab = view.tab;
                    let t = &self.data.tasks.items[i];
                    view = Review::new(&self.data, t);
                    view.tab = tab;
                    view.message = if t.formal() {
                        tr("已保存验收依据，计入质量指标")
                    } else {
                        tr("已保存在本机，未计入通过率")
                    }
                    .into();
                } else {
                    return;
                }
            }
            Err(e) => {
                view.message = e.to_string();
                view.error = true;
            }
        }
        self.task_review = Some(view);
    }
}
