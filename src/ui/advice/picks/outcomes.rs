use super::*;
use myskills::i18n::{msg, tr};

fn fraction(known: &V, total: &V) -> String {
    if total == 0 {
        tr("无可核对样本").into()
    } else {
        format!("{known}/{total}")
    }
}
fn summary(ui: &mut Ui, v: &V) {
    muted(
        ui,
        msg!(
            "已操作 {} 项 · 查看 {} · 采纳 {} · 后续使用 {}",
            v["interacted"],
            fraction(&v["clicked"], &v["interacted"]),
            fraction(&v["adopted"], &v["interacted"]),
            fraction(&v["used"], &v["adopted"])
        ),
    );
    muted(
        ui,
        msg!(
            "后续 {} 个任务 · 首验通过 {} · 终验通过 {} · 终验未定 {} 个",
            v["tasks"],
            fraction(&v["firstPassed"], &v["firstKnown"]),
            fraction(&v["passed"], &v["accepted"]),
            v["unjudged"]
        ),
    );
    if v["correctionsKnown"] == 0 {
        muted(ui, tr("纠正次数和返工情况未知。"));
    } else {
        muted(
            ui,
            msg!(
                "{} 个任务已记录纠正次数，共 {} 次 · 有返工 {}",
                v["correctionsKnown"],
                v["corrections"],
                fraction(&v["rework"], &v["correctionsKnown"])
            ),
        );
    }
    if v["unknownVersion"] != 0 {
        muted(
            ui,
            msg!(
                "另有 {} 项仅发现同名使用，版本不明，未计入后续使用。",
                v["unknownVersion"]
            ),
        );
    }
    ui.collapsing(tr("统计口径"),|ui|{
        muted(ui,tr("每次匹配按已操作来源去重，查看与采纳可重叠。后续使用要求采纳后有同名、同版本的真实读取或加载记录，指定目标端时还需端相同。"));
        muted(ui,tr("同一事件只关联最近一次采纳。任务去重，首验与终验分别只统计有凭据的已判定结果。有纠正记录且次数大于零计作返工。时间相关不能证明由推荐引起。"));
    });
}

impl App {
    pub(super) fn pick_outcomes(&mut self, ui: &mut Ui) {
        let mut changed = None;
        let a = &mut self.advice;
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                sub(ui, tr("本机推荐反馈"));
                if a.picks.clear_confirm {
                    if outline(ui, tr("确认清除全部反馈")) {
                        changed = Some(a.picks.feedback.clear(&self.db));
                        a.picks.clear_confirm = false;
                    }
                    if link(ui, tr("取消")) {
                        a.picks.clear_confirm = false;
                    }
                } else if !a.picks.feedback.rows().is_empty() && link(ui, tr("清除反馈")) {
                    a.picks.clear_confirm = true;
                }
            });
            if a.picks.feedback.rows().is_empty() {
                muted(
                    ui,
                    tr("还没有操作记录。仅在查看、采纳或反馈时记录版本、目标端和动作。"),
                );
                return;
            }
            if matches!(a.picks.report, Check::Idle) {
                let (feedback, ds) = (a.picks.feedback.clone(), self.data.clone());
                a.picks.report.start(move || Ok(feedback.report(&ds)));
            }
            match a.picks.report.poll(ui.ctx()) {
                None => muted(ui, tr("正在核对后续使用与验收记录…")),
                Some(Ok(report)) => summary(ui, report),
                Some(Err(e)) => {
                    ui.colored_label(pal().warn, e.to_string());
                }
            }
            let at = store::now();
            let hidden = a
                .picks
                .feedback
                .rows()
                .iter()
                .rev()
                .filter(|r| suggestions::active(r, at))
                .collect::<Vec<_>>();
            if hidden.is_empty() {
                return;
            }
            ui.label(
                RichText::new(msg!("已隐藏 {} 项 · 仅影响同一版本和目标端", hidden.len())).strong(),
            );
            let mut restore = None;
            ScrollArea::vertical()
                .id_salt("picks-hidden")
                .max_height(132.)
                .show_rows(ui, 30., hidden.len(), |ui, range| {
                    for i in range {
                        let row = hidden[i];
                        let agent = if row["agent"] == "" {
                            tr("全部 Agent")
                        } else {
                            text(&row["agent"])
                        };
                        let label = match text(&row["dismissed"]) {
                            "later" => msg!("暂缓至 {}", shown(&row["until"])),
                            "unfit" => text(&row["reason"]).to_string(),
                            _ => tr("已忽略").into(),
                        };
                        let description = format!(
                            "{} · {} · {} · {label}",
                            text(&row["slug"]),
                            short(&row["version"]),
                            agent
                        );
                        ui.horizontal(|ui| {
                            if link(ui, tr("恢复显示")) {
                                restore = Some(text(&row["key"]).to_owned());
                            }
                            ui.add(Label::new(&description).truncate())
                                .on_hover_text(description);
                        });
                    }
                });
            if let Some(id) = restore {
                changed = Some(a.picks.feedback.restore(&self.db, &id));
            }
        });
        if let Some(result) = changed {
            a.picks.report = Check::Idle;
            if a.results.is_some() {
                a.choose_visible();
            }
            if let Err(e) = result {
                self.note(e.to_string());
                self.load_picks();
            }
        }
    }
}
