use super::display::*;
use super::*;
use myskills::i18n::{msg, tr};
impl Board {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        ds: &Dataset,
        labels: SessionLabels<'_>,
        cmd: &mut Option<Command>,
    ) {
        let item = &self.item;
        let state = text(&item["stage"]);
        ui.horizontal_wrapped(|ui| {
            sub(ui, &truncate(text(&item["slug"]), 40));
            muted(
                ui,
                msg!(
                    "基线 {}  ·  {}",
                    short(&item["baseline"]),
                    shown(&item["created"])
                ),
            );
            if item["candidateVersion"].is_string() {
                ui.colored_label(
                    pal().accent,
                    msg!("候选 {}", short(&item["candidateVersion"])),
                );
            }
        });
        ui.label(text(&item["summary"]));
        ui.horizontal_wrapped(|ui| {
            if !self.task.is_empty() && link(ui, tr("任务验收")) {
                *cmd = Some(Command::Task(self.task.clone()));
            }
            for (field, label) in [("signal", tr("原始证据")), ("counter", tr("相似记录"))]
            {
                if item[field]["event"].is_u64() && link(ui, label) {
                    *cmd = Some(Command::Event(item[field].clone()));
                }
            }
        });
        if state == "paused" {
            muted(ui, tr("先暂停这项改进。原有验证、部署与试用记录仍在本机。"));
            return;
        }
        if matches!(state, "trial" | "kept" | "reverted") {
            decisions::history(ui, item, &self.reports, cmd);
            self.observations(ui);
            self.related_tasks.show(ui, ds, &self.observed, labels, cmd);
        }
        if matches!(state, "pending" | "draft" | "validated") {
            for b in list(&self.diagnosis["blockers"]) {
                ui.colored_label(pal().warn, text(b));
            }
            if state == "validated" {
                ui.checkbox(&mut self.reselect, tr("重新选择草稿，关联后需重新验证"));
            }
            let linked = state == "draft"
                && ds.skills.iter().any(|s| {
                    s["id"] == item["candidateId"]
                        && s["version"] == item["candidateVersion"]
                        && s["archived"] != true
                        && s["locations"][0]["scope"] == "草稿"
                });
            if (!linked && state != "validated") || self.reselect {
                ui.separator();
                let choices = ds.skills.iter().filter(|s| {
                    s["slug"] == item["slug"]
                        && s["locations"][0]["scope"] == "草稿"
                        && s["archived"] != true
                        && s["version"] != item["baseline"]
                        && !text(&s["version"]).is_empty()
                });
                sub(ui, tr("选择要验证的独立草稿"));
                let mut seen = false;
                for s in choices {
                    seen = true;
                    ui.push_id(text(&s["id"]), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(short(&s["version"]))
                                .on_hover_text(text(&s["version"]));
                            let description = text(&s["description"]);
                            if description.is_empty() {
                                muted(ui, short(&s["id"]));
                            } else {
                                muted(
                                    ui,
                                    msg!(
                                        "草稿 {} · {}",
                                        short(&s["id"]),
                                        truncate(description, 30)
                                    ),
                                );
                            }
                            if s["id"] == item["candidateId"]
                                && s["version"] == item["candidateVersion"]
                            {
                                ui.colored_label(pal().accent, tr("本次候选"));
                            } else if link(ui, tr("关联这份草稿")) {
                                *cmd = Some(Command::Assign(text(&s["id"]).into()));
                            }
                        });
                    });
                }
                if !seen {
                    muted(ui, tr("暂无内容不同的同名草稿。可先逐段改写，再回来关联。"));
                }
            }
            if state == "draft" {
                ui.horizontal_wrapped(|ui| {
                    if linked
                        && link(
                            ui,
                            if self.reselect {
                                tr("收起草稿")
                            } else {
                                tr("更换草稿")
                            },
                        )
                    {
                        self.reselect = !self.reselect;
                    }
                    if link(ui, tr("继续改写")) {
                        *cmd = Some(Command::Edit);
                    }
                    if link(ui, tr("添加目标用例")) {
                        *cmd = Some(Command::Case(item["signal"].clone()));
                    }
                    if link(ui, tr("添加原先通过的用例")) {
                        *cmd = Some(Command::Case(item["counter"].clone()));
                    }
                    if link(ui, tr("创建对照")) {
                        *cmd = Some(Command::Compare);
                    }
                });
            }
        }
        if state == "validated" {
            ui.separator();
            let proof = if item["textOnly"] == true {
                tr("仅验证指令文本。整包依赖、工具和自然触发尚未验证。")
            } else {
                tr("完整包的结论以导入的验收依据为限。")
            };
            ui.colored_label(pal().warn, proof);
            muted(
                ui,
                msg!(
                    "目标 {}  ·  修复 {} 项  ·  保持通过 {} 项",
                    self.agent,
                    amount(&item["fixed"]),
                    amount(&item["guards"])
                ),
            );
            for op in ds.changes.iter().filter(|o| {
                o["action"] == "升级快照"
                    && o["undone"] == false
                    && o["id"] == item["candidateId"]
                    && o["version"] == item["candidateVersion"]
                    && o["agent"] == item["agent"]
                    && o["previousVersion"] == item["baseline"]
            }) {
                ui.horizontal(|ui| {
                    muted(ui, msg!("发现同版本部署  {}", shown(&op["time"])));
                    if link(ui, tr("核对并关联回执")) {
                        *cmd = Some(Command::Recover(text(&op["op"]).into()));
                    }
                });
            }
        }
        if state != "pending" {
            ui.separator();
            sub(ui, tr("版本对照依据"));
            let picking = state == "draft";
            if picking {
                if self.plans.is_empty() {
                    muted(
                        ui,
                        tr(
                            "需覆盖原先失败和原先通过的不同用例。同一目标、环境和版本的已完成报告可一起核对。",
                        ),
                    );
                }
                let mut agents = std::collections::BTreeSet::new();
                for report in &self.reports {
                    agents.extend(list(&report["plan"]["agents"]).iter().map(text));
                }
                if self.agent.is_empty() && agents.len() == 1 {
                    self.agent = agents.first().unwrap().to_string();
                }
                if !agents.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        muted(ui, tr("试用目标"));
                        for a in agents {
                            ui.selectable_value(&mut self.agent, a.to_string(), a);
                        }
                    });
                }
            }
            if self.reports.is_empty() {
                muted(ui, tr("尚无版本与候选均匹配的完整报告。"));
            }
            for r in &self.reports {
                let p = &r["plan"];
                let uid = text(&p["uid"]);
                let mut on = self.plans.contains(uid);
                if !picking && !on {
                    continue;
                }
                ui.push_id(uid, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let title = format!(
                            "{}   ·   {}",
                            truncate(text(&p["name"]), 25),
                            short(&p["uid"])
                        );
                        if picking {
                            if ui.checkbox(&mut on, title).changed() {
                                if on {
                                    self.plans.insert(uid.to_owned());
                                } else {
                                    self.plans.remove(uid);
                                }
                            }
                        } else {
                            ui.label(title);
                        }
                        muted(
                            ui,
                            msg!(
                                "{}  ·  {} 组",
                                tr(text(&r["source"])),
                                list(&r["pairs"]).len()
                            ),
                        );
                        if link(ui, tr("打开报告")) {
                            *cmd = Some(Command::Report(uid.to_owned()));
                        }
                    });
                });
            }
            if picking {
                self.review_selection(ui, cmd);
            }
        }
    }
    fn observations(&self, ui: &mut Ui) {
        ui.separator();
        let o = &self.observed;
        sub(ui, &msg!("当前记录 · {} 上的相似任务", self.agent));
        decisions::summary(ui, &self.item, o);
        let metrics = |ui: &mut Ui, key: &str, label: &str| {
            let group = &o[key];
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                sub(
                    ui,
                    &msg!("{label}   ·   {} 项", label, amount(&group["tasks"])),
                );
                ui.strong(msg!("首验通过   {}", rate(group)));
                let retries = if group["correctionsKnown"].as_u64().unwrap_or(0) > 0 {
                    amount(&group["corrections"])
                } else {
                    tr("未知").into()
                };
                muted(
                    ui,
                    msg!(
                        "有依据的验收 {} 项  ·  纠正 {} 次",
                        amount(&group["reviewed"]),
                        retries
                    ),
                );
                let duration = group["elapsedMs"]["median"]
                    .as_f64()
                    .map(|n| msg!("{:.1} 秒", format_args!("{:.1}", n / 1000.)))
                    .unwrap_or_else(|| tr("未知").into());
                muted(
                    ui,
                    msg!(
                        "耗时中位数 {duration} · Token {}",
                        duration,
                        amount(&group["tokens"]["total"])
                    ),
                );
                let models = list(&group["models"])
                    .iter()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join("、");
                if !models.is_empty() {
                    muted(ui, msg!("模型 {}", truncate(&models, 26)));
                }
            });
        };
        CollapsingHeader::new(tr("对比验收与用量"))
            .id_salt(("trial-metrics", text(&self.item["id"])))
            .show(ui, |ui| {
                let phases = [("before", tr("改前")), ("after", tr("试用期间"))];
                if ui.available_width() < 510. {
                    for (key, label) in phases {
                        metrics(ui, key, label);
                    }
                } else {
                    ui.columns(2, |cols| {
                        for (col, (key, label)) in cols.iter_mut().zip(phases) {
                            metrics(col, key, label);
                        }
                    });
                }
            });
        ui.colored_label(pal().warn, tr(text(&o["message"])));
    }
}
