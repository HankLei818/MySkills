//! Use the same arithmetic at setup and confirmation. The cap applies to
//! this batch only; no approval or unspent allowance survives a refresh.
use super::*;

pub(super) fn formula(ui: &mut Ui, budget: lab::Budget, comparison: &str) {
    if comparison == lab::VERSION {
        let label = msg!(
            "{} 道题 × {} 个 Agent × 2 版 × {} 次 · 共 {} 次请求",
            budget.cases,
            budget.agents,
            budget.repeat,
            budget.total
        );
        ui.label(heading(ui, label, 16.));
        return;
    }
    ui.label(heading(
        ui,
        msg!(
            "{} 个用例 × {} 个 Agent × 2 组 × {} 次　共 {requests} 次运行",
            budget.cases,
            budget.agents,
            budget.repeat,
            budget.total
        ),
        16.,
    ));
}

pub(super) fn split(ui: &mut Ui, budget: lab::Budget) {
    ui.label(heading(
        ui,
        msg!("本批 {} 次 · 批后剩余 {} 次", budget.now, budget.remaining),
        14.,
    ));
}

pub(super) fn adjust(ui: &mut Ui, current: usize, pending: usize) -> Option<usize> {
    let mut next = current;
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(ui, tr("本批上限"), 14.));
        ui.add(
            egui::DragValue::new(&mut next)
                .range(1..=pending)
                .suffix(tr(" 次请求")),
        );
        if next < pending && link(ui, tr("全部")) {
            next = pending;
        }
    });
    (next != current).then_some(next)
}

impl Setup {
    pub(in crate::lab_ui) fn request_plan(&mut self, ui: &mut Ui) -> lab::Budget {
        let agents = self.selected_agents().len();
        let cases = self.cases.len();
        let repeat = self.repeat as usize;
        let mut estimate = lab::budget(
            cases,
            agents,
            repeat,
            self.batch_limit.unwrap_or(usize::MAX),
        );
        formula(ui, estimate, &self.comparison);
        if self.local && estimate.total > 0 {
            if let Some(limit) = adjust(ui, estimate.now, estimate.total) {
                self.batch_limit = (limit < estimate.total).then_some(limit);
                estimate = lab::budget(cases, agents, repeat, limit);
            }
            split(ui, estimate);
        }
        estimate
    }
}
