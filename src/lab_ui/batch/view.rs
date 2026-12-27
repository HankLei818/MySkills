use super::*;
use crate::i18n::{msg, tr};

fn state(slot: &V) -> &'static str {
    match text(&slot["status"]) {
        "pending" => tr("待发送"),
        "running" => tr("待核实"),
        "answered" => tr("待验收"),
        "graded" => tr("已验收"),
        "missing" => tr("缺测"),
        _ => tr("状态未知"),
    }
}

impl Queue {
    fn case_for(&self, i: usize) -> &V {
        list(&self.batch.plan["cases"])
            .iter()
            .find(|c| c["uid"] == self.batch.slots[i]["case"])
            .unwrap_or(&V::Null)
    }
    fn label(&self, i: usize) -> String {
        let slot = &self.batch.slots[i];
        let arm = usize::from(matches!(text(&slot["mode"]), "candidate" | "on"));
        let case = text(&self.case_for(i)["name"]);
        let active = self.job.as_ref().is_some_and(|j| j.index == i);
        msg!(
            "{} · {} · {} · 第 {} 次 · {} · {}",
            i + 1,
            case.chars().take(14).collect::<String>(),
            text(&slot["agent"]),
            slot["repeat"],
            lab::arms(&self.batch.plan)[arm],
            if active { tr("执行中") } else { state(slot) }
        )
    }

    fn choosing(&mut self, ui: &mut Ui) {
        let n = self.batch.slots.len();
        ui.horizontal_wrapped(|ui| {
            let width = (ui.available_width() - 135.).clamp(190., 520.);
            egui::ComboBox::from_id_salt(("batch-select", &self.batch.uid))
                .selected_text(self.label(self.selected))
                .width(width)
                .height(300.)
                .show_ui(ui, |ui| {
                    for i in 0..n {
                        let label = self.label(i);
                        ui.selectable_value(&mut self.selected, i, label);
                    }
                });
            if self.selected > 0 && link(ui, tr("上一项")) {
                self.selected -= 1;
            }
            if self.selected + 1 < n && link(ui, tr("下一项")) {
                self.selected += 1;
            }
        });
        let i = self.selected;
        let case = self.case_for(i);
        ui.label(heading(ui, text(&case["name"]), 16.));
        caption(ui, msg!("验收标准（不发送）　{}", text(&case["rule"])));
    }

    fn progress(&mut self, ui: &mut Ui) {
        let j = self.job.as_ref().unwrap();
        let stopping = j.stop.load(Ordering::Acquire);
        let mut pause = false;
        let mut stop = false;
        ui.horizontal_wrapped(|ui| {
            ui.spinner();
            ui.label(if stopping {
                tr("正在停止").into()
            } else {
                msg!(
                    "第 {} 项已运行 {} 秒，后续 {} 项",
                    j.index + 1,
                    j.started.elapsed().as_secs(),
                    self.remaining.len()
                )
            });
            if !stopping {
                if !self.remaining.is_empty() {
                    pause = secondary(ui, tr("本项后暂停"));
                }
                stop = secondary(ui, tr("停止当前请求"));
            }
        });
        if pause || stop {
            self.pause(stop);
        }
        caption(
            ui,
            tr("离开实验页会暂停后续请求。已发送的请求可能已计费，停止后不会自动重试。"),
        );
    }

    fn confirm(&mut self, ui: &mut Ui, pending: usize) -> bool {
        let seconds = self.batch.plan["timeout"].as_u64().unwrap_or_default();
        let mut run = false;
        let workflow = self.batch.plan["workflow"] == true;
        if workflow {
            ui.colored_label(pal().warn, tr(WORKFLOW_NOTICE));
        }
        if let Some(limit) = budget::adjust(ui, self.budget, pending) {
            self.budget = limit;
            self.clear_approval();
        }
        let estimate = self.batch.budget(self.budget);
        ui.horizontal_wrapped(|ui| {
            budget::split(ui, estimate);
            caption(
                ui,
                msg!(
                    "并发 1 · 单次 {seconds} 秒 · 超时合计 {} 秒",
                    seconds,
                    estimate.now as u64 * seconds
                ),
            );
        });
        let mut counts = std::collections::BTreeMap::<&str, usize>::new();
        let mut bytes = 0;
        for i in self.pending().take(self.budget) {
            *counts
                .entry(text(&self.batch.slots[i]["agent"]))
                .or_default() += 1;
            bytes += self.batch.inputs[i].len();
        }
        let destinations = counts
            .iter()
            .map(|(name, n)| format!("{name} × {n}"))
            .collect::<Vec<_>>()
            .join("，");
        caption(
            ui,
            msg!(
                "按待发送顺序运行前 {} 项 · {destinations} · 输入合计 {bytes} 字节。费用按模型服务计，价格未知。超时、出错或预算用完即停。",
                self.budget,
                destinations,
                bytes
            ),
        );
        let ready = counts
            .keys()
            .all(|name| self.runners.iter().any(|r| r.kind.name() == *name));
        if !ready {
            ui.colored_label(
                pal().warn,
                tr("部分计划端暂不可用。可调整预算，或连接后刷新进度。"),
            );
        }
        if workflow
            && ui
                .checkbox(
                    &mut self.accept_tools,
                    tr("确认使用 FreeHand 普通模式，接受工具权限与历史记录"),
                )
                .changed()
        {
            self.approval = None;
        }
        ui.horizontal_wrapped(|ui| {
            let mut checked = self.approval.is_some();
            let can_approve = ready && (!workflow || self.accept_tools);
            if ui
                .add_enabled(
                    can_approve,
                    egui::Checkbox::new(&mut checked, tr("已核对输入、执行端和请求预算")),
                )
                .changed()
            {
                self.notice.clear();
                self.approval = if checked {
                    self.batch
                        .approval(self.budget)
                        .map_err(|error| {
                            self.notice = tr(&error.to_string()).to_owned();
                        })
                        .ok()
                } else {
                    None
                };
            }
            let ok = can_approve && self.approval.is_some();
            run = ui
                .add_enabled_ui(ok, |ui| primary(ui, &msg!("确认发送 {} 项", estimate.now)))
                .inner;
            if self.approval.is_some() && link(ui, tr("取消本批")) {
                self.clear_approval();
                self.notice = tr("本批已取消，未发送请求。").into();
                run = false;
            }
        });
        run
    }

    fn review(&mut self, ui: &mut Ui) -> bool {
        let i = self.selected;
        let slot = &self.batch.slots[i];
        let status = text(&slot["status"]);
        if matches!(status, "graded" | "missing") {
            ui.label(heading(
                ui,
                format!("{} · {}", state(slot), outcome(slot)),
                16.,
            ));
            ui.label(text(&slot["evidence"]));
            return false;
        }
        let has_reply = self.answers[i].is_some() && status == "answered";
        if status == "running" {
            ui.colored_label(
                pal().warn,
                tr("上次请求的结果未确认。请核对其他窗口是否仍在执行，已中断的请求只能记为缺测。"),
            );
        } else if status == "answered" && !has_reply {
            ui.colored_label(
                pal().warn,
                tr("此项已返回，完整回答未保留。请记录缺测原因，系统不会重新发送。"),
            );
        }
        let decision = &mut self.decisions[i];
        ui.horizontal_wrapped(|ui| {
            if has_reply {
                ui.radio_value(&mut decision.outcome, "pass", tr("通过"));
                ui.radio_value(&mut decision.outcome, "fail", tr("未通过"));
            }
            ui.radio_value(&mut decision.outcome, "unknown", tr("记为缺测"));
        });
        if decision.outcome.is_empty() && !has_reply {
            return false;
        }
        ui.add(
            egui::TextEdit::multiline(&mut decision.evidence)
                .id_salt(("batch-evidence", i))
                .hint_text(tr(
                    "验收依据或缺测原因，限 360 字。请勿粘贴原始回答或敏感内容。",
                ))
                .char_limit(360)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        );
        let ready = !decision.evidence.trim().is_empty() && !decision.outcome.is_empty();
        ui.horizontal_wrapped(|ui| {
            let label = if decision.outcome == "unknown" {
                tr("确认缺测并跳过")
            } else {
                tr("保存本项验收")
            };
            let save = ui.add_enabled_ui(ready, |ui| primary(ui, label)).inner;
            caption(ui, tr("保存后锁定本项，不再重复发送。"));
            save
        })
        .inner
    }

    pub(super) fn render(&mut self, ui: &mut Ui) -> Option<Action> {
        let mut action = None;
        let n = self.batch.slots.len();
        let count = |status: &str| {
            self.batch
                .slots
                .iter()
                .filter(|s| s["status"] == status)
                .count()
        };
        let (graded, missing, answered, running, pending) = (
            count("graded"),
            count("missing"),
            count("answered"),
            count("running"),
            count("pending"),
        );
        let active = self.job.is_some();
        ui.horizontal_wrapped(|ui| {
            ui.label(heading(
                ui,
                msg!("实验队列 · {}", text(&self.batch.plan["name"])),
                20.,
            ));
            if !active {
                if link(ui, tr("刷新进度")) {
                    action = Some(Action::Refresh);
                }
                if link(ui, tr("返回待完成")) {
                    self.clear_approval();
                    if self.answers.iter().any(Option::is_some) {
                        self.leave = true;
                    } else {
                        action = Some(Action::Leave);
                    }
                }
            }
        });
        ui.add(
            egui::ProgressBar::new((graded + missing) as f32 / n as f32)
                .fill(pal().accent)
                .desired_height(5.),
        );
        ui.horizontal_wrapped(|ui| {
            let waiting = pending.saturating_sub(usize::from(active));
            caption(ui, msg!("共 {n} 项   ·   已验收 {graded}   ·   缺测 {missing}   ·   待发送 {waiting}   ·   待验收 {answered}", n, graded, missing, waiting, answered));
            if !active && answered > 0 && link(ui,tr("去验收"))
                && let Some(i) = self.batch.slots.iter().position(|s|s["status"]=="answered") {
                self.selected=i;
            }
            if !active && waiting>0 && link(ui,tr("定位下一项请求")) {
                let next = self.pending().next().unwrap_or(self.selected);
                self.selected = next;
            }
        });
        if !active && !self.stale {
            let estimate = self.batch.budget(self.budget);
            budget::formula(ui, estimate, lab::comparison(&self.batch.plan));
            if estimate.processed > 0 {
                caption(
                    ui,
                    msg!(
                        "已收到回执 {} 次 · 发送前取消 {} 次 · 是否发出待核实 {} 次",
                        estimate.sent,
                        estimate.cancelled,
                        estimate.uncertain
                    ),
                );
            }
        }
        if !self.notice.is_empty() {
            ui.colored_label(pal().accent, tr(&self.notice));
        }
        if self.leave {
            ui.colored_label(
                pal().warn,
                tr("离开后，未验收的完整回答将丢失。计划和已保存的验收仍可查看。"),
            );
            ui.horizontal_wrapped(|ui| {
                if secondary(ui, tr("继续核对")) {
                    self.leave = false;
                }
                if link(ui, tr("确认放弃未验收回答")) {
                    action = Some(Action::Leave);
                }
            });
            return action;
        }
        if self.stale {
            ui.colored_label(pal().warn, tr("进度未核实，请先刷新。"));
            return action;
        }
        if active {
            self.progress(ui);
        } else if graded + missing == n {
            if primary(ui, tr("确认保存报告")) {
                action = Some(Action::Finish);
            }
        } else if running > 0 {
            ui.colored_label(
                pal().warn,
                msg!("有 {running} 项执行状态待核实，已暂停后续请求。", running),
            );
            if link(ui, tr("定位待核实项")) {
                self.selected = self.first_open();
            }
        } else if pending > 0 && self.confirm(ui, pending) {
            action = Some(Action::Run);
        }
        rule(ui);
        self.choosing(ui);
        let i = self.selected;
        let slot = &self.batch.slots[i];
        if slot["elapsedMs"].is_number() || slot["tokens"].is_number() {
            caption(
                ui,
                msg!(
                    "用时 {} · 用量 {}",
                    slot["elapsedMs"]
                        .as_u64()
                        .map(|n| msg!("{} 毫秒", n))
                        .unwrap_or_else(|| tr("未知").to_owned()),
                    slot["tokens"]
                        .as_u64()
                        .map(|n| format!("{n} Token"))
                        .unwrap_or_else(|| tr("未知").to_owned())
                ),
            );
        }
        if let Some(reply) = self.answers[i].as_deref() {
            two_columns(ui, |ui, side| {
                let (label, value) = if side == 0 {
                    (tr("本项输入"), self.batch.inputs[i].as_str())
                } else {
                    (tr("本次回答 · 仅在内存中"), reply)
                };
                local::text_panel(ui, (&self.batch.uid, i * 2 + side), label, value);
            });
        } else {
            local::text_panel(
                ui,
                (&self.batch.uid, i * 2),
                tr("本项输入"),
                &self.batch.inputs[i],
            );
        }
        if !active && self.review(ui) {
            action = Some(Action::Grade);
        }
        action
    }
}
