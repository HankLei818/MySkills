//! Keep the review tied to the board's frozen reports and selected client.
//! Recompute once per selection. The full evidence stays in the original report.
use super::*;
use myskills::changes::{Blocker, Review};
use myskills::i18n::{msg, tr};

#[cfg(test)]
mod tests;

const PAGE: usize = 6;

#[derive(Default)]
pub(super) struct Selection {
    agent: String,
    plans: HashSet<String>,
    result: Review,
    page: usize,
    open: Option<usize>,
    scroll_to_open: bool,
}

impl Selection {
    pub(super) fn count(&self) -> usize {
        self.result.blockers.len()
    }

    pub(super) fn focus_next(&mut self) {
        let total = self.count();
        if total == 0 {
            return;
        }
        let index = self.open.map_or(self.page * PAGE, |i| i + 1) % total;
        self.page = index / PAGE;
        self.open = Some(index);
        self.scroll_to_open = true;
    }

    pub(super) fn ready(&self) -> bool {
        self.result.ready()
    }
}

impl Board {
    pub(super) fn review_selection(&mut self, ui: &mut Ui, cmd: &mut Option<Command>) {
        if self.plans.is_empty() || self.agent.is_empty() {
            self.review = Selection::default();
            if !self.plans.is_empty() {
                ui.colored_label(pal().warn, tr("请选择要试用的 Agent。"));
            }
            return;
        }
        if self.review.agent != self.agent || self.review.plans != self.plans {
            let reports = self.selected_reports();
            self.review = Selection {
                agent: self.agent.clone(),
                plans: self.plans.clone(),
                result: if reports.len() == self.plans.len() {
                    changes::review(&reports, &self.agent)
                } else {
                    Review {
                        problem: Some("所选报告已变化，请重新选择。".into()),
                        ..Default::default()
                    }
                },
                ..Default::default()
            };
        }
        let selection = &mut self.review;
        let review = &selection.result;
        ui.separator();
        let title = msg!(
            "目标 {}  ·  修复 {} 项  ·  保持通过 {} 项",
            self.agent,
            review.fixed,
            review.guards
        );
        ui.label(RichText::new(title).strong());
        if !review.fixed_cases.is_empty() {
            let names = review
                .fixed_cases
                .iter()
                .filter_map(|(plan, case)| {
                    let (_, frozen, number) = find(&self.reports, plan, case)?;
                    Some(format!("#{number} {}", text(&frozen["name"])))
                })
                .collect::<Vec<_>>();
            ui.label(
                RichText::new(msg!("由失败转为通过的用例 · {}", names.join(" / ")))
                    .color(pal().accent),
            );
        }
        if let Some(reason) = &review.problem {
            ui.colored_label(pal().warn, tr(reason));
        }
        let total = review.blockers.len();
        if total == 0 {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(pal().warn, msg!("还有 {} 组结果阻止试用", total));
            if total > PAGE {
                if selection.page > 0 && link(ui, tr("上一页")) {
                    selection.page -= 1;
                    selection.open = None;
                }
                muted(ui, msg!("第 {} 页", selection.page + 1));
                if (selection.page + 1) * PAGE < total && link(ui, tr("下一页")) {
                    selection.page += 1;
                    selection.open = None;
                }
            }
        });
        for (index, reason) in review
            .blockers
            .iter()
            .enumerate()
            .skip(selection.page * PAGE)
            .take(PAGE)
        {
            let Some((report, case, number)) =
                find(&self.reports, &reason.plan_uid, &reason.case_uid)
            else {
                ui.colored_label(pal().warn, tr("所选报告已变化，请重新选择。"));
                continue;
            };
            ui.push_id(
                (
                    &reason.plan_uid,
                    &reason.case_uid,
                    &reason.agent,
                    reason.repeat,
                ),
                |ui| {
                    let is_open = selection.open == Some(index);
                    if is_open && std::mem::take(&mut selection.scroll_to_open) {
                        ui.scroll_to_cursor(Some(Align::Min));
                    }
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("#{number}"));
                        ui.label(RichText::new(text(&case["name"])).strong().size(15.));
                        muted(
                            ui,
                            msg!(
                                "{} · {} · 第 {} 次",
                                reason.agent,
                                truncate(&reason.plan_uid, 8),
                                reason.repeat
                            ),
                        );
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(pal().bad, tr(reason.kind.message()));
                        if reason.present {
                            muted(
                                ui,
                                format!("{} → {}", outcome(&reason.before), outcome(&reason.after)),
                            );
                        }
                        let label = if is_open {
                            tr("收起")
                        } else if reason.present {
                            tr("查看证据")
                        } else {
                            tr("查看冻结题目")
                        };
                        if link(ui, label) {
                            selection.open = (!is_open).then_some(index);
                        }
                        if link(ui, tr("打开报告")) {
                            *cmd = Some(Command::Report(reason.plan_uid.clone()));
                        }
                    });
                    if selection.open == Some(index) {
                        detail(ui, report, case, reason);
                    }
                },
            );
        }
    }
}

fn find<'a>(reports: &'a [V], plan: &str, case: &str) -> Option<(&'a V, &'a V, usize)> {
    let report = reports.iter().find(|r| r["plan"]["uid"] == plan)?;
    let (index, frozen) = list(&report["plan"]["cases"])
        .iter()
        .enumerate()
        .find(|(_, c)| c["uid"] == case)?;
    Some((report, frozen, index + 1))
}

fn outcome(value: &str) -> &'static str {
    match value {
        "pass" => tr("通过"),
        "fail" => tr("未通过"),
        "cancelled" => tr("取消"),
        "timeout" => tr("超时"),
        "environment_error" => tr("环境异常"),
        "" | "unknown" => tr("缺测"),
        _ => tr("未知"),
    }
}

fn detail(ui: &mut Ui, report: &V, case: &V, reason: &Blocker) {
    panel().show(ui, |ui| {
        ui.set_width(ui.available_width());
        for (title, field) in [(tr("任务"), "task"), (tr("验收规则"), "rule")] {
            muted(ui, title);
            ui.label(text(&case[field]));
        }
        if !reason.present {
            return;
        }
        let Some(pair) = list(&report["pairs"]).iter().find(|p| {
            p["case"] == reason.case_uid
                && p["agent"] == reason.agent
                && p["repeat"] == reason.repeat
        }) else {
            return;
        };
        ui.separator();
        let arms = [(tr("旧版"), &pair["off"]), (tr("候选草稿"), &pair["on"])];
        let arm = |ui: &mut Ui, (label, r): (&str, &V)| {
            ui.label(RichText::new(format!("{label} · {}", outcome(text(&r["outcome"])))).strong());
            let evidence = text(&r["evidence"]);
            if evidence.trim().is_empty() {
                muted(ui, tr("未记录"));
            } else {
                ui.label(evidence);
            }
        };
        if ui.available_width() >= 500. {
            ui.columns(2, |cols| {
                for (col, pair) in cols.iter_mut().zip(arms) {
                    arm(col, pair);
                }
            });
        } else {
            for pair in arms {
                arm(ui, pair);
            }
        }
    });
}
