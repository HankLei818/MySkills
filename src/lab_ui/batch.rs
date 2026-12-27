//! Native queue UI. No command is sent while building a plan or opening a preview.
use super::*;
use crate::i18n::{msg, tr};
use lab::batch::{self as storage, Batch};
use std::{
    collections::VecDeque,
    sync::{Arc, atomic::Ordering},
};
mod budget;
mod runner;
#[cfg(test)]
mod tests;
mod view;

const WORKFLOW_NOTICE: &str = "FreeHand 普通模式保留工具、全局指令和会话历史。工具权限不变，可能访问本机文件。只核对实际工作流，不计入隔离对照。";

impl Setup {
    pub(super) fn selected_agents(&self) -> Vec<&str> {
        if self.workflow {
            return vec![Kind::FreeHand.name()];
        }
        if self.local {
            return self
                .runners
                .iter()
                .map(String::as_str)
                .filter(|r| matches!(*r, "Codex" | "Pi"))
                .collect();
        }
        [self.first.trim(), self.second.trim()]
            .into_iter()
            .filter(|name| !name.is_empty())
            .collect()
    }

    pub(super) fn local_options(&mut self, ui: &mut Ui, agents: &[Agent]) {
        if self.workflow {
            ui.colored_label(pal().warn, tr(WORKFLOW_NOTICE));
            if !agents.iter().any(|a| a.kind == Kind::FreeHand) {
                caption(ui, tr("本机未启用 FreeHand，请先检查连接设置。"));
            }
            return;
        }
        ui.label(heading(ui, tr("隔离文本 · 选择一至两端"), 14.));
        let mut found = false;
        ui.horizontal_wrapped(|ui| {
            for a in agents.iter().filter(|a| a.kind != Kind::FreeHand) {
                found = true;
                let name = a.kind.name();
                let mut selected = self.runners.iter().any(|r| r == name);
                if ui
                    .checkbox(&mut selected, name)
                    .on_hover_text(a.path.display().to_string())
                    .changed()
                {
                    if selected {
                        self.runners.push(name.to_owned());
                    } else {
                        self.runners.retain(|r| r != name);
                    }
                }
            }
        });
        if !found {
            caption(ui, tr("请先启用 Codex 或 Pi，或改用外部实验。"));
        } else if self
            .runners
            .iter()
            .any(|r| !agents.iter().any(|a| a.kind.name() == r))
        {
            ui.colored_label(pal().warn, tr("原计划的部分 Agent 不可用。"));
            if link(ui, tr("移除不可用端")) {
                self.runners
                    .retain(|r| agents.iter().any(|a| a.kind.name() == r));
            }
        }
        caption(
            ui,
            tr("关闭工具，使用默认模型。只验证指令文本，不能证明会自然选中或整包可用。"),
        );
        if self.cases.len() > 1 || self.runners.len() > 1 || self.repeat > 1 {
            caption(ui, tr("已启用逐条验收，支持暂停和续跑。"));
        } else {
            ui.checkbox(&mut self.batch, tr("逐条验收 · 可暂停续跑"));
        }
    }
}

pub(super) fn workflow_report(ui: &mut Ui, report: &V) {
    let plan = &report["plan"];
    ui.label(heading(ui, tr("真实工作流 · 逐条核对"), 19.));
    caption(ui, tr(WORKFLOW_NOTICE));
    let labels = lab::arms(plan);
    for (index, pair) in list(&report["pairs"]).iter().enumerate() {
        let case = list(&plan["cases"])
            .iter()
            .find(|c| c["uid"] == pair["case"]);
        let name = case.map(|c| text(&c["name"])).unwrap_or(tr("未命名用例"));
        let title = msg!(
            "{} · {} · 第 {} 次",
            text(&pair["agent"]),
            name,
            pair["repeat"]
        );
        egui::CollapsingHeader::new(title)
            .id_salt(("workflow", index))
            .default_open(index == 0)
            .show(ui, |ui| {
                if let Some(case) = case {
                    caption(ui, msg!("验收　{}", text(&case["rule"])));
                }
                for (key, label) in ["off", "on"].into_iter().zip(labels) {
                    let row = &pair[key];
                    ui.label(heading(ui, format!("{label} · {}", outcome(row)), 15.));
                    caption(
                        ui,
                        if text(&row["evidence"]).is_empty() {
                            tr("缺少验收依据")
                        } else {
                            text(&row["evidence"])
                        },
                    );
                }
            });
    }
}

#[derive(Default)]
struct Decision {
    outcome: &'static str,
    evidence: String,
}

pub(super) struct Queue {
    batch: Arc<Batch>,
    runners: Vec<Agent>,
    selected: usize,
    answers: Vec<Option<String>>,
    decisions: Vec<Decision>,
    remaining: VecDeque<usize>,
    job: Option<runner::Job>,
    last_pass: u64,
    budget: usize,
    approval: Option<storage::Approval>,
    accept_tools: bool,
    leave: bool,
    stale: bool,
    notice: String,
    #[cfg(test)]
    simulate: bool,
}
impl Queue {
    fn new(batch: Batch, agents: &[Agent]) -> Result<Self> {
        let n = batch.slots.len();
        ensure!(
            n > 0 && n == batch.inputs.len() && batch.plan["batch"] == true,
            "{}",
            tr("执行位置和预览输入不一致。")
        );
        let workflow = batch.plan["workflow"] == true;
        let runners = agents
            .iter()
            .filter(|a| {
                (a.kind == Kind::FreeHand) == workflow
                    && list(&batch.plan["agents"])
                        .iter()
                        .any(|name| *name == a.kind.name())
            })
            .cloned()
            .collect::<Vec<_>>();
        let mut q = Self {
            batch: Arc::new(batch),
            runners,
            selected: 0,
            answers: vec![None; n],
            decisions: (0..n).map(|_| Decision::default()).collect(),
            remaining: VecDeque::new(),
            job: None,
            last_pass: 0,
            budget: 0,
            approval: None,
            accept_tools: false,
            leave: false,
            stale: false,
            notice: String::new(),
            #[cfg(test)]
            simulate: false,
        };
        let pending = q.pending().count();
        q.budget = q.batch.plan["batchLimit"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(pending)
            .min(pending);
        q.selected = q.first_open();
        Ok(q)
    }
    pub(super) fn page(&self) -> (&str, usize, bool) {
        (&self.batch.uid, self.selected, self.job.is_some())
    }
    fn first_open(&self) -> usize {
        ["running", "answered", "pending"]
            .iter()
            .find_map(|status| self.batch.slots.iter().position(|s| s["status"] == *status))
            .unwrap_or(self.selected)
    }
    fn pending(&self) -> impl Iterator<Item = usize> + '_ {
        self.batch
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (s["status"] == "pending").then_some(i))
    }
    fn clear_approval(&mut self) {
        self.approval = None;
        self.accept_tools = false;
    }
    fn refresh(&mut self, latest: Result<Batch>) -> Result<()> {
        self.clear_approval();
        self.stale = true;
        let latest = latest?;
        ensure!(
            self.batch.uid == latest.uid
                && latest.plan == self.batch.plan
                && latest.inputs == self.batch.inputs
                && self.batch.slots.len() == latest.slots.len(),
            "{}",
            tr("冻结条件或输入已变化，已暂停。请返回待完成重新预览。")
        );
        self.batch = Arc::new(latest);
        self.stale = false;
        self.budget = self.budget.min(self.pending().count());
        Ok(())
    }
    fn reload(&mut self, ctx: &Workspace, agents: &[Agent]) -> Result<()> {
        let latest = storage::prepare(ctx.data, ctx.skills, ctx.selected, &self.batch.uid, agents);
        self.refresh(latest)?;
        self.runners = agents
            .iter()
            .filter(|a| {
                list(&self.batch.plan["agents"])
                    .iter()
                    .any(|n| *n == a.kind.name())
            })
            .cloned()
            .collect();
        Ok(())
    }
    fn grade(&mut self, ctx: &Workspace, agents: &[Agent]) -> Result<()> {
        let i = self.selected;
        let decision = &self.decisions[i];
        ensure!(
            decision.outcome == "unknown" || self.answers[i].is_some(),
            "{}",
            tr("本机未保留此项回答，请记为缺测。")
        );
        self.batch.grade(i, decision.outcome, &decision.evidence)?;
        self.answers[i] = None;
        self.decisions[i] = Decision::default();
        self.reload(ctx, agents)?;
        self.selected = self.first_open();
        self.notice = tr("已记录本项验收，未保存完整回答。").into();
        Ok(())
    }
}

enum Action {
    Run,
    Refresh,
    Grade,
    Finish,
    Leave,
}

impl LabUi {
    pub(super) fn preview_batch(&mut self, ctx: &Workspace, plan: &V) -> Result<()> {
        let uid = text(&plan["uid"]);
        ensure!(!uid.is_empty(), "{}", tr("缺少计划编号。"));
        let batch = storage::prepare(ctx.data, ctx.skills, ctx.selected, uid, &self.agents)?;
        let queue = Queue::new(batch, &self.agents)?;
        self.switch(2);
        self.queue = Some(queue);
        Ok(())
    }
    pub(super) fn batch_session(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let q = self.queue.as_mut().unwrap();
        q.poll(ui.ctx(), ctx, &self.agents)?;
        let Some(action) = q.render(ui) else {
            return Ok(());
        };
        self.error.clear();
        q.notice.clear();
        match action {
            Action::Leave => self.switch(2),
            Action::Run => {
                let order = q.approved_order(&self.agents);
                q.clear_approval();
                q.remaining = order?;
                q.dispatch(ui.ctx(), ctx, &self.agents)?;
            }
            Action::Refresh => q.reload(ctx, &self.agents)?,
            Action::Grade => q.grade(ctx, &self.agents)?,
            Action::Finish => {
                self.report = q.batch.finish()?;
                self.reload(ctx, 0, tr("已保存逐项验收记录，完整回答未保留。"))?;
            }
        }
        Ok(())
    }
}
