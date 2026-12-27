//! Keep a decision separate from previewing a rollback. The receipt must
//! already confirm the rollback before a withdrawal can be recorded.
use super::display::amount;
use super::*;
use myskills::i18n::{msg, tr};
use std::collections::HashMap;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Decision {
    Keep,
    Revert,
}

fn result(ui: &mut Ui, after: &V) {
    let known = after["finalKnown"].as_u64().unwrap_or(0);
    let passed = after["finalPass"].as_u64().unwrap_or(0).min(known);
    let total = after["tasks"].as_u64().unwrap_or(0);
    if known == 0 {
        ui.colored_label(pal().warn, tr("待观察 · 还没有可核对的试用终验结果。"));
    } else {
        ui.label(msg!(
            "{} 终验通过    {} 未通过    {} 待核验",
            passed,
            known - passed,
            total.saturating_sub(known)
        ));
    }
}

fn excluded(ui: &mut Ui, observation: &V, others: usize) {
    muted(
        ui,
        msg!(
            "版本或时间不明 {} 项 · 排除 {} 项，其中其他端 {} 项",
            amount(&observation["unknown"]),
            amount(&observation["excluded"]),
            others
        ),
    );
}

pub(super) fn summary(ui: &mut Ui, item: &V, o: &V) {
    muted(
        ui,
        msg!(
            "试用起点 {} · 试用版本 {} · {} 份报告",
            shown(&item["trialAt"]),
            short(&item["candidateVersion"]),
            list(&item["planUids"]).len()
        ),
    );
    result(ui, &o["after"]);
    excluded(ui, o, list(&o["otherAgentIds"]).len());
}

pub(super) fn history(ui: &mut Ui, item: &V, reports: &[V], cmd: &mut Option<Command>) {
    let decisions = list(&item["decisions"]);
    if decisions.is_empty() {
        return;
    }
    ui.separator();
    sub(ui, tr("决定记录 · 当时的结果"));
    for entry in decisions.iter().rev() {
        let action = match text(&entry["action"]) {
            "keep" => tr("已保留"),
            "revert" => tr("已撤回"),
            _ => continue,
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(action);
            muted(
                ui,
                format!(
                    "{}  ·  {}  ·  {}",
                    shown(&entry["time"]),
                    text(&entry["agent"]),
                    short(&entry["version"])
                ),
            );
        });
        let reason = text(&entry["reason"]).trim();
        if !reason.is_empty() {
            ui.label(reason);
        }
        result(ui, &entry["after"]);
        excluded(
            ui,
            entry,
            entry["otherAgents"].as_u64().unwrap_or(0) as usize,
        );
        ui.horizontal_wrapped(|ui| {
            muted(ui, msg!("试用回执 {}", short(&entry["op"])));
            for uid in list(&entry["planUids"]) {
                if !text(uid).is_empty() && reports.iter().any(|r| r["plan"]["uid"] == *uid) {
                    let label = format!("{} · {}", tr("打开报告"), short(uid));
                    if link(ui, &label) {
                        *cmd = Some(Command::Report(text(uid).to_owned()));
                    }
                } else {
                    muted(ui, msg!("报告 {} 不可用", short(uid)));
                }
            }
        });
    }
}

impl Board {
    pub(super) fn confirm_decision(
        &mut self,
        ctx: &Context,
        ds: &Dataset,
        busy: bool,
        choice: Decision,
    ) -> Option<Command> {
        let withdrawn = choice == Decision::Revert;
        let valid = ds.changes.iter().any(|o| {
            o["op"] == self.item["op"]
                && o["action"] == "升级快照"
                && o["undone"] == withdrawn
                && o["historical"] != true
        }) && (self.item["stage"] == "trial"
            || (withdrawn && self.item["stage"] == "kept"));
        let mut cancel = false;
        let mut cmd = None;
        let screen = ctx.screen_rect();
        let modal = Modal::new(Id::new("confirm-trial-decision"))
            .frame(
                Frame::window(&ctx.style())
                    .inner_margin(20)
                    .corner_radius(14),
            )
            .show(ctx, |ui| {
                ui.set_width((screen.width() - 80.).clamp(240., 610.));
                ui.set_max_height((screen.height() - 68.).max(250.));
                heading(
                    ui,
                    if withdrawn {
                        tr("核对撤回结果")
                    } else {
                        tr("保留当前版本")
                    },
                    20.,
                );
                let h = (ui.available_height() - 104.).clamp(124., 420.);
                ScrollArea::vertical()
                    .id_salt(("decision", text(&self.item["id"]), withdrawn))
                    .max_height(h)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(
                            RichText::new(format!("{} · {}", text(&self.item["slug"]), self.agent))
                                .strong(),
                        );
                        ui.label(text(&self.item["summary"]));
                        summary(ui, &self.item, &self.observed);
                        muted(
                            ui,
                            tr("理由选填，最多 400 字。仅保存在本机，不会发送给模型。"),
                        );
                        ui.add(
                            TextEdit::multiline(&mut self.decision_reason)
                                .id(Id::new(("trial-reason", text(&self.item["id"]), withdrawn)))
                                .desired_width(f32::INFINITY)
                                .desired_rows(3)
                                .char_limit(400),
                        );
                        if !valid {
                            ui.colored_label(pal().bad, tr("回执已变化，请重新预览"));
                        } else if !self.error.is_empty() {
                            ui.colored_label(pal().bad, tr(&self.error));
                        }
                    });
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    let label = if withdrawn {
                        tr("确认记录撤回")
                    } else {
                        tr("确认保留")
                    };
                    if ui
                        .add_enabled_ui(!busy && valid, |ui| primary(ui, label))
                        .inner
                    {
                        cmd = Some(if withdrawn {
                            Command::Reverted
                        } else {
                            Command::Keep
                        });
                    }
                    cancel = link(ui, tr("取消"));
                });
            });
        if cmd.is_none() && (cancel || modal.should_close()) {
            self.decision = None;
            self.decision_reason.clear();
            self.error.clear();
        }
        cmd
    }
}

#[derive(Default)]
pub(super) struct RelatedTasks {
    group: usize,
    page: usize,
    locations: Option<Vec<Option<usize>>>,
}

impl RelatedTasks {
    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        ds: &Dataset,
        o: &V,
        labels: SessionLabels<'_>,
        cmd: &mut Option<Command>,
    ) {
        let groups = [
            (tr("试用期间"), list(&o["after"]["taskIds"])),
            (tr("改前"), list(&o["before"]["taskIds"])),
            (tr("版本或时间不明"), list(&o["unknownIds"])),
            (tr("非试用端"), list(&o["otherAgentIds"])),
            (tr("其他排除"), list(&o["excludedIds"])),
        ];
        ui.horizontal_wrapped(|ui| {
            for (index, (label, items)) in groups.iter().enumerate() {
                let title = format!("{label}  {}", items.len());
                if ui
                    .add_enabled(
                        !items.is_empty(),
                        SelectableLabel::new(self.group == index, title),
                    )
                    .clicked()
                    && self.group != index
                {
                    self.group = index;
                    self.page = 0;
                    self.locations = None;
                }
            }
        });
        let ids = groups[self.group].1;
        if ids.is_empty() {
            return;
        }
        let positions = self.locations.get_or_insert_with(|| {
            let wanted = ids
                .iter()
                .enumerate()
                .map(|(i, id)| (text(id), i))
                .collect::<HashMap<_, _>>();
            let mut entries = vec![None; ids.len()];
            for (i, task) in ds.tasks.items.iter().enumerate() {
                if let Some(&index) = wanted.get(task.id.as_str()) {
                    entries[index] = Some(i);
                }
            }
            entries
        });
        if ids.len() > 12 {
            crate::ui::cleanup::manage_pages(ui, &mut self.page, ids.len());
        }
        for (id, index) in ids
            .iter()
            .zip(positions.iter())
            .skip(self.page * 12)
            .take(12)
        {
            let task = index
                .and_then(|i| ds.tasks.items.get(i))
                .filter(|t| t.id == text(id));
            let Some((task, part, session)) = task.and_then(|task| {
                let part = task.parts.first()?;
                Some((task, part, ds.sessions.get(part.session)?))
            }) else {
                muted(
                    ui,
                    format!("{}  ·  {}", short(id), tr("任务范围已变化，请重新选择")),
                );
                continue;
            };
            let verdict = if task.formal() {
                match text(&task.review["final"]) {
                    "pass" => tr("终验通过"),
                    "fail" => tr("终验未通过"),
                    _ => tr("待验收"),
                }
            } else {
                tr("待验收")
            };
            let when = if task.latest > 0. {
                shown(&json!(task.latest))
            } else {
                tr("时间未知").into()
            };
            // Use the same in-memory labels as replay. Never persist a title or
            // open a transcript to populate the list.
            let label = format!(
                "{}  ·  {}  ·  {}  ·  {}  ·  {}{}",
                truncate(&labels.name(session), 42),
                verdict,
                text(&session["agent"]),
                when,
                labels.reference(session),
                msg!(" · 第 {turn} 轮", part.start)
            );
            ui.push_id(&task.id, |ui| {
                if ui
                    .add(
                        Button::new(RichText::new(&label).color(pal().accent))
                            .frame(false)
                            .wrap(),
                    )
                    .on_hover_text(&label)
                    .clicked()
                {
                    *cmd = Some(Command::Task(task.id.clone()));
                }
            });
        }
    }
}
