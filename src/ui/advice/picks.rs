//! A query is kept in the existing editor only. The ranking and outcome scan
//! run on immutable snapshots. Changed text, target or data invalidates results.
use super::*;
use dialogs::Check;
use myskills::i18n::{msg, tr};
use myskills::suggestions::{self, Action as ResponseAction, Feedback};
mod cards;
mod outcomes;

#[derive(Default)]
pub(super) struct Picks {
    feedback: Feedback,
    failure: Option<String>,
    pending: Check<Vec<V>>,
    report: Check<V>,
    signature: String,
    run: String,
    ranked: Vec<V>,
    visible: Arc<Vec<V>>,
    details: String,
    show_feedback: bool,
    clear_confirm: bool,
}

impl AdviceUi {
    fn clear_matches(&mut self) {
        self.results = None;
        self.picks.pending = Check::Idle;
        self.picks.ranked.clear();
        self.picks.visible = Arc::default();
        self.picks.details.clear();
    }
    fn choose_visible(&mut self) {
        let at = store::now();
        let mut rows = self
            .picks
            .ranked
            .iter()
            .filter(|r| !self.picks.feedback.hidden(r, &self.agent, at))
            .take(3)
            .cloned()
            .collect::<Vec<_>>();
        for row in &mut rows {
            let key = Feedback::run_key(&self.picks.run, row, &self.agent);
            row["adopted"] = json!(
                self.picks
                    .feedback
                    .rows()
                    .iter()
                    .rev()
                    .any(|v| v["key"] == key && v["adopted"].is_i64())
            );
        }
        self.results = Some(
            rows.iter()
                .map(|r| advisor::Match {
                    id: text(&r["id"]).to_owned(),
                    terms: text(&r["terms"]).to_owned(),
                })
                .collect(),
        );
        self.picks.visible = Arc::new(rows);
    }
}

impl App {
    pub(in crate::ui) fn load_picks(&mut self) {
        self.advice.clear_matches();
        self.advice.picks = match Feedback::read(&self.db) {
            Ok(feedback) => Picks {
                feedback,
                ..Default::default()
            },
            Err(e) => Picks {
                failure: Some(e.to_string()),
                ..Default::default()
            },
        };
    }
    pub(in crate::ui) fn picks_disabled(&self) -> bool {
        self.advice.picks.failure.is_some() || self.advice.picks.feedback.disabled()
    }
    fn pick_settings(&mut self, disabled: bool, personal: bool) {
        if let Err(e) = self
            .advice
            .picks
            .feedback
            .settings(&self.db, disabled, personal)
        {
            self.note(e.to_string());
            self.load_picks();
            return;
        }
        if disabled {
            self.advice.health = Default::default();
        }
        self.advice.clear_matches();
        self.advice.picks.report = Check::Idle;
        self.advice.picks.show_feedback = false;
        self.advice.picks.signature.clear();
        self.advice.match_due = None;
    }
    fn pick_search(&mut self) {
        self.advice.clear_matches();
        self.advice.match_due = None;
        if self.advice.task.trim().is_empty() {
            self.note(tr("请先输入任务描述"));
            return;
        }
        let a = &mut self.advice;
        a.search_basis = Arc::downgrade(&self.data);
        a.picks.run = format!(
            "{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap_or_default()
        );
        if a.picks.feedback.personal() {
            let (ds, query, agent) = (self.data.clone(), a.task.clone(), a.agent.clone());
            a.picks
                .pending
                .start(move || Ok(suggestions::rank(&ds, &query, &agent, None)));
        } else {
            a.picks.ranked = suggestions::baseline(&self.data, &a.task, &a.agent);
            a.choose_visible();
        }
    }
    fn poll_picks(&mut self, ui: &mut Ui) {
        let a = &mut self.advice;
        if !a.search_basis.ptr_eq(&Arc::downgrade(&self.data)) {
            if a.results.is_some() || !matches!(a.picks.pending, Check::Idle) {
                a.clear_matches();
            }
            return;
        }
        if !matches!(a.picks.pending, Check::Checking(_)) {
            return;
        }
        if a.picks.pending.poll(ui.ctx()).is_none() {
            muted(ui, tr("正在核对本机任务标签和验收结果…"));
            return;
        }
        match std::mem::take(&mut a.picks.pending) {
            Check::Checked(Ok(rows)) => {
                a.picks.ranked = rows;
                a.choose_visible();
            }
            Check::Checked(Err(e)) => self.note(e.to_string()),
            _ => {}
        }
    }
    pub(super) fn picks_body(&mut self, ui: &mut Ui) {
        if let Some(message) = &self.advice.picks.failure {
            ui.colored_label(
                pal().warn,
                msg!("无法确认推荐偏好，已暂停推荐 · {message}", message),
            );
            if outline(ui, tr("重新读取偏好")) {
                self.load_picks();
            }
            return;
        }
        if self.picks_disabled() {
            sub(ui, tr("技能推荐已关闭"));
            muted(ui, tr("恢复后先使用关键词匹配。已保存的反馈仍然保留。"));
            if primary(ui, tr("恢复推荐")) {
                self.pick_settings(false, false);
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            sub(ui, tr("你想完成什么任务？"));
            selector(
                ui,
                "match_agent",
                &mut self.advice.agent,
                tr("全部 Agent"),
                self.agents
                    .iter()
                    .filter(|agent| {
                        !matches!(agent.as_str(), "共享目录" | "草稿" | "自定义" | "源码库")
                    })
                    .cloned(),
            );
            if link(ui, tr("关闭推荐")) {
                self.pick_settings(true, false);
            }
        });
        if self.picks_disabled() {
            return;
        }
        ui.add_space(5.);
        let keyboard = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        ScrollArea::vertical()
            .id_salt("local-pick-input")
            .max_height(146.)
            .auto_shrink([false, true])
            .show(ui, |ui| self.task_input(ui));
        let mut personal = self.advice.picks.feedback.personal();
        ui.horizontal_wrapped(|ui| {
            if ui
                .checkbox(&mut personal, tr("参考本机验收记录"))
                .on_hover_text(tr("只用已核验的任务标签与技能加载记录。不会读取会话原文。"))
                .changed()
            {
                self.pick_settings(false, personal);
            }
            if link(
                ui,
                if self.advice.picks.show_feedback {
                    tr("收起反馈")
                } else {
                    tr("推荐反馈")
                },
            ) {
                self.advice.picks.show_feedback = !self.advice.picks.show_feedback;
                self.advice.picks.clear_confirm = false;
            }
        });
        let signature = catalog::key(&format!("{}\0{}", self.advice.agent, self.advice.task));
        let now = Instant::now();
        if self.advice.picks.signature != signature {
            self.advice.clear_matches();
            self.advice.picks.signature = signature;
            if self.advice.task.trim().is_empty() {
                self.advice.match_due = None;
            } else {
                self.advice.match_due.get_or_insert(now);
            }
        }
        if let Some(due) = self.advice.match_due
            && due > now
        {
            ui.ctx().request_repaint_after(due - now);
        }
        let auto_match = self.advice.match_due.is_some_and(|due| due <= now)
            && !self.advice.task.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if primary(ui, tr("匹配本机技能")) || keyboard || auto_match {
                self.pick_search();
            }
            if outline(ui, tr("优化任务描述")) {
                self.nav.tab = 3;
            }
            if link(ui, tr("查找备份中的版本  →")) {
                self.go(Page::Backup);
            }
            if link(ui, tr("新建技能草稿")) {
                self.open(Dialog::Edit(false));
                self.form.text = "---\nname: \ndescription: \n---\n".into();
            }
        });
        if self.nav.page != Page::Organize || self.nav.tab != 1 {
            return;
        }
        self.poll_picks(ui);
        if self.advice.picks.show_feedback {
            self.pick_outcomes(ui);
        }
        section(ui);
        match &self.advice.results {
            None if matches!(self.advice.picks.pending, Check::Idle) => {
                panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    heading(ui, tr("先从已有技能里找"), 16.);
                    muted(
                        ui,
                        tr("本机匹配不联网。可选目标 Agent，再输入文件格式、工具或具体任务。"),
                    );
                });
            }
            Some(items) if items.is_empty() => {
                if self.advice.picks.ranked.is_empty() {
                    sub(ui, tr("本机暂未找到合适的技能"));
                    muted(
                        ui,
                        tr("可以换用更具体的文件格式、工具或任务名。简单任务也可直接完成。"),
                    );
                } else {
                    muted(ui, tr("匹配到的技能已隐藏，可在「推荐反馈」中恢复。"));
                }
            }
            Some(_) => self.pick_cards(ui),
            _ => {}
        }
    }
}
