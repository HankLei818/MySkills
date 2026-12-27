use super::*;
use myskills::i18n::{msg, tr};

fn instance(s: &V) -> String {
    let loc = &s["locations"][0];
    format!(
        "{}   ·   {}   ·   {}   ·   {}",
        truncate(text(&s["slug"]), 30),
        tr(text(&loc["agent"])),
        tr(text(&loc["scope"])),
        short(&s["version"])
    )
}
fn card(ui: &mut Ui, label: &str, event: &V, cmd: &mut Option<Command>) {
    panel().show(ui, |ui| {
        ui.set_width(ui.available_width());
        sub(ui, label);
        if event.is_null() {
            muted(
                ui,
                if label == tr("相似记录") {
                    tr("尚无合适的反例，需另补原先通过的任务。")
                } else {
                    tr("暂未找到失败证据。可先核对任务验收。")
                },
            );
        } else {
            ui.label(tr(text(&event["label"])));
            muted(
                ui,
                msg!(
                    "{}  ·  第 {} 轮  ·  {}",
                    text(&event["agent"]),
                    event["turn"],
                    truncate(text(&event["model"]), 20)
                ),
            );
            ui.horizontal_wrapped(|ui| {
                if event["event"].is_u64() && link(ui, tr("查看证据")) {
                    *cmd = Some(Command::Event(event.clone()));
                }
                if event["taskId"].is_string() && link(ui, tr("核对验收")) {
                    *cmd = Some(Command::Task(text(&event["taskId"]).into()));
                }
            });
        }
    });
}
pub(super) fn amount(v: &V) -> String {
    v.as_u64()
        .map(|n| n.to_string())
        .unwrap_or_else(|| tr("未知").to_owned())
}
pub(super) fn rate(v: &V) -> String {
    let n = v["firstKnown"].as_u64().unwrap_or(0);
    if n == 0 {
        return tr("暂无可判定结果").to_string();
    }
    let passed = v["firstPass"].as_u64().unwrap_or(0);
    format!("{:.1}%   {passed} / {n}", 100. * passed as f64 / n as f64)
}
impl Board {
    pub(super) fn show(
        &mut self,
        ctx: &Context,
        ds: &Dataset,
        items: &[V],
        busy: bool,
        labels: SessionLabels<'_>,
    ) -> Option<Command> {
        if let Some(choice) = self.decision {
            return self.confirm_decision(ctx, ds, busy, choice);
        }
        let mut cmd = None;
        let space = ctx.screen_rect();
        let w = (space.width() - 80.).clamp(240., 850.);
        let narrow = w < 670.;
        let m = Modal::new(Id::new("improvement-tracker"))
            .frame(
                Frame::window(&ctx.style())
                    .inner_margin(22)
                    .corner_radius(16),
            )
            .show(ctx, |ui| {
                ui.set_width(w);
                ui.set_max_height((space.height() - 72.).max(260.));
                ui.spacing_mut().item_spacing.y = 9.;
                let actions = |ui: &mut Ui, cmd: &mut Option<Command>| {
                    if !self.item.is_null() && link(ui, tr("新建改进")) {
                        *cmd = Some(Command::New);
                    }
                    if !items.is_empty() {
                        let current = if self.item.is_null() {
                            msg!("已保存  {}", items.len())
                        } else {
                            truncate(text(&self.item["slug"]), 22)
                        };
                        let width = ui.available_width().clamp(88., 215.);
                        bounded_combo(ui, "tracked-changes", &current, width, |ui| {
                            for i in items {
                                let label = format!(
                                    "{}  ·  {}  ·  {}",
                                    stage(i),
                                    text(&i["slug"]),
                                    truncate(text(&i["summary"]), 27)
                                );
                                if ui
                                    .selectable_label(i["id"] == self.item["id"], label)
                                    .clicked()
                                {
                                    *cmd = Some(Command::Open(i.clone()));
                                    ui.close_menu();
                                }
                            }
                        });
                    }
                };
                let inline = w >= 780.;
                ui.horizontal_wrapped(|ui| {
                    heading(ui, tr("改进跟踪"), 21.);
                    if !self.item.is_null() {
                        ui.colored_label(pal().accent, stage(&self.item));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if link(ui, tr("关闭  ×")) {
                            cmd = Some(Command::Close);
                        }
                        if inline {
                            actions(ui, &mut cmd);
                        }
                    });
                });
                if !inline && (!items.is_empty() || !self.item.is_null()) {
                    ui.horizontal_wrapped(|ui| actions(ui, &mut cmd));
                }
                let at = match text(&self.item["stage"]) {
                    "pending" => 1,
                    "draft" => 2,
                    "validated" => 3,
                    "trial" | "kept" | "reverted" => 4,
                    _ => 0,
                };
                ui.horizontal_wrapped(|ui| {
                    for (i, label) in [
                        tr("核对问题"),
                        tr("明确改法"),
                        tr("验证草稿"),
                        tr("单端试用"),
                        tr("跟踪结果"),
                    ]
                    .iter()
                    .enumerate()
                    {
                        if narrow && i != at {
                            continue;
                        }
                        if !narrow && i > 0 {
                            muted(ui, "—");
                        }
                        let tone = if at == i { pal().accent } else { pal().muted };
                        ui.label(
                            RichText::new(if narrow {
                                format!("{} / 5  ·  {label}", i + 1)
                            } else {
                                format!("{}  {label}", i + 1)
                            })
                            .size(14.)
                            .strong()
                            .color(tone),
                        );
                    }
                });
                ui.separator();
                let stacked = !inline || self.discard || !self.error.is_empty();
                let footer = if narrow {
                    144.
                } else if stacked {
                    108.
                } else {
                    72.
                };
                let h = (ui.available_height() - footer).clamp(86., 554.);
                ui.allocate_ui_with_layout(vec2(w, h), Layout::top_down(Align::Min), |ui| {
                    ScrollArea::vertical()
                        .id_salt((
                            "tracking-body",
                            text(&self.item["id"]),
                            text(&self.item["stage"]),
                        ))
                        .max_height(h)
                        .auto_shrink([false; 2])
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if self.item.is_null() {
                                self.create(ui, ds, &mut cmd);
                            } else {
                                self.details(ui, ds, labels, &mut cmd);
                            }
                            if !self.skill.is_empty() {
                                self.sandbox_area(ui, ds, &mut cmd, busy);
                            }
                        });
                });
                ui.separator();
                let layout = if stacked {
                    Layout::top_down(Align::Min)
                } else {
                    Layout::left_to_right(Align::Center)
                };
                ui.allocate_ui_with_layout(
                    vec2(w, if stacked { 68. } else { 38. }),
                    layout,
                    |ui| {
                        if self.discard {
                            ui.colored_label(pal().warn, tr("尚未保存这段摘要。"));
                            ui.horizontal_wrapped(|ui| {
                                if link(ui, tr("继续编辑")) {
                                    self.discard = false;
                                    self.pending = None;
                                }
                                if outline(ui, tr("放弃并继续")) {
                                    cmd = self.pending.take();
                                    self.dirty = false;
                                    self.discard = false;
                                }
                            });
                            return;
                        }
                        let tip = if !self.error.is_empty() {
                            &self.error
                        } else if busy {
                            tr("正在处理本机文件…")
                        } else if self.item.is_null() {
                            tr("仅保留你确认的摘要和证据位置。")
                        } else if self.item["stage"] == "draft" && self.review.count() > 0 {
                            tr("试用前请先核对以下问题。")
                        } else if self.item["stage"] == "paused" {
                            tr("搁置不会撤回已安装的版本。")
                        } else {
                            tr("进度保存在本机，关闭后可继续。")
                        };
                        let tone = if self.error.is_empty() {
                            pal().muted
                        } else {
                            pal().bad
                        };
                        let width = if stacked { w } else { (w * 0.46).min(372.) };
                        ui.allocate_ui_with_layout(
                            vec2(width, 24.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                ui.add(Label::new(RichText::new(tip).color(tone)).truncate())
                                    .on_hover_text(tip);
                            },
                        );
                        if stacked {
                            ui.add_enabled_ui(!busy, |ui| {
                                ui.horizontal_wrapped(|ui| self.next_button(ui, ds, &mut cmd));
                            });
                        } else {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.add_enabled_ui(!busy, |ui| self.next_button(ui, ds, &mut cmd));
                            });
                        }
                    },
                );
            });
        if m.should_close() && cmd.is_none() && !self.discard {
            cmd = Some(Command::Close);
        }
        if self.dirty
            && cmd.is_some()
            && !matches!(
                cmd,
                Some(Command::Start | Command::Sandbox(_) | Command::Remove(_))
            )
        {
            self.pending = cmd.take();
            self.discard = true;
        }
        cmd
    }
    fn next_button(&mut self, ui: &mut Ui, ds: &Dataset, cmd: &mut Option<Command>) {
        let v = &self.item;
        let state = text(&v["stage"]);
        match state {
            "" => {
                let ready = self.confirm
                    && !self.summary.trim().is_empty()
                    && !self.skill.is_empty()
                    && self.diagnosis.is_object()
                    && list(&self.diagnosis["blockers"]).is_empty();
                if ui
                    .add_enabled_ui(ready, |ui| primary(ui, tr("保存并跟踪")))
                    .inner
                {
                    *cmd = Some(Command::Start);
                }
            }
            "pending" if primary(ui, tr("逐段改写")) => *cmd = Some(Command::Edit),
            "draft" => {
                if !self.plans.is_empty() && self.review.ready() {
                    if primary(ui, tr("核对所选报告")) {
                        *cmd = Some(Command::Verify);
                    }
                } else if self.review.count() > 0 {
                    if primary(ui, &msg!("定位问题 · {}", self.review.count())) {
                        self.review.focus_next();
                    }
                } else if primary(ui, tr("创建版本对照")) {
                    *cmd = Some(Command::Compare);
                }
            }
            "validated" if primary(ui, tr("预览单端试用")) => *cmd = Some(Command::BindTrial),
            "paused" if primary(ui, tr("继续处理")) => *cmd = Some(Command::Resume),
            "trial" | "kept" => {
                let undone = ds
                    .changes
                    .iter()
                    .any(|op| op["op"] == v["op"] && op["undone"] == true);
                if undone {
                    if primary(ui, tr("核对撤回结果")) {
                        self.decision_reason.clear();
                        self.decision = Some(decisions::Decision::Revert);
                    }
                } else {
                    if state == "trial" && primary(ui, tr("保留当前版本")) {
                        self.decision_reason.clear();
                        self.decision = Some(decisions::Decision::Keep);
                    }
                    if outline(ui, tr("预览回退")) {
                        *cmd = Some(Command::Undo);
                    }
                }
            }
            "reverted" if primary(ui, tr("完成")) => *cmd = Some(Command::Close),
            _ => (),
        }
        if matches!(state, "pending" | "draft" | "validated" | "trial") && link(ui, tr("搁置")) {
            *cmd = Some(Command::Pause);
        }
    }
    fn create(&mut self, ui: &mut Ui, ds: &Dataset, cmd: &mut Option<Command>) {
        let selected = ds.skills.iter().find(|s| s["id"] == self.skill);
        let caption = selected
            .map(instance)
            .unwrap_or_else(|| tr("选择这次要改进的安装位置").to_string());
        ui.horizontal(|ui| {
            sub(ui, tr("基线"));
            bounded_combo(ui, "change-source", &caption, 455., |ui| {
                ui.add(TextEdit::singleline(&mut self.search).hint_text(tr("搜索技能或安装路径")));
                let q = self.search.trim().to_lowercase();
                for s in ds
                    .skills
                    .iter()
                    .filter(|s| {
                        s["archived"] != true
                            && (self.slug.is_empty() || s["slug"] == self.slug)
                            && s["locations"][0]["scope"] != "草稿"
                            && (q.is_empty()
                                || text(&s["slug"]).to_lowercase().contains(&q)
                                || text(&s["locations"][0]["path"]).to_lowercase().contains(&q))
                    })
                    .take(60)
                {
                    if ui
                        .selectable_value(&mut self.skill, text(&s["id"]).to_string(), instance(s))
                        .on_hover_text(text(&s["locations"][0]["path"]))
                        .clicked()
                    {
                        self.diagnosis = V::Null;
                        self.confirm = false;
                        ui.close_menu();
                    }
                }
            });
            if !self.task.is_empty() && link(ui, tr("回到任务验收")) {
                *cmd = Some(Command::Task(self.task.clone()));
            }
        });
        if selected.is_none() {
            if !self.slug.is_empty() {
                muted(
                    ui,
                    msg!(
                        "{} · 同名位置须手工核对。找不到时请检查来源和扫描范围。",
                        truncate(&self.slug, 30)
                    ),
                );
            }
            if link(ui, tr("查看权限与目录")) {
                *cmd = Some(Command::Settings);
            }
            return;
        }
        let d = &self.diagnosis;
        ui.columns(2, |cols| {
            card(&mut cols[0], tr("问题证据"), &d["signal"], cmd);
            card(&mut cols[1], tr("相似记录"), &d["counter"], cmd);
        });
        for b in list(&d["blockers"]) {
            ui.colored_label(pal().bad, tr(text(b)));
        }
        if !list(&d["blockers"]).is_empty() && link(ui, tr("先检查来源和权限")) {
            *cmd = Some(Command::Settings);
        }
        if let Some((first, more)) = list(&d["cautions"]).split_first() {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(pal().warn, tr(text(first)));
                if !more.is_empty() {
                    ui.collapsing(msg!("另有 {} 项提示", more.len()), |ui| {
                        for hint in more {
                            muted(ui, tr(text(hint)));
                        }
                    });
                }
            });
        }
        sub(ui, tr("希望解决什么问题"));
        self.dirty |= ui
            .add(
                TextEdit::multiline(&mut self.summary)
                    .desired_width(f32::INFINITY)
                    .desired_rows(2)
                    .char_limit(800)
                    .hint_text(tr("用脱敏摘要说明失败表现、期望结果和不能改变的行为")),
            )
            .changed();
        self.dirty &= !self.summary.trim().is_empty();
        ui.checkbox(
            &mut self.confirm,
            tr("在本机保留改进摘要、依据和进度，不发送给模型"),
        );
    }
    fn sandbox_area(&self, ui: &mut Ui, ds: &Dataset, cmd: &mut Option<Command>, busy: bool) {
        ui.separator();
        ui.collapsing(tr("隔离副本与本机验证"),|ui|{
            muted(ui,tr("核对整包后复制到工作区，不安装到任何 Agent，不自动运行脚本。手工验证完成后可移除未变更的副本。"));
            if let Some(s)=ds.skills.iter().find(|s|s["id"]==self.skill) && ui.add_enabled_ui(!busy,|ui|outline(ui,tr("创建隔离副本"))).inner{
                *cmd=Some(Command::Sandbox(s.clone()));
            }
            for x in &self.sandboxes {
                ui.push_id(text(&x["op"]),|ui|{
                    ui.horizontal_wrapped(|ui|{
                        ui.label(format!("{}   {}",truncate(text(&x["slug"]),22),short(&x["version"])));
                        let path=text(&x["path"]);
                        if link(ui,tr("复制位置")){ui.ctx().copy_text(path.into());}
                        if !busy && link(ui,tr("移除未改动的副本")){*cmd=Some(Command::Remove(x.clone()));}
                    });
                    muted(ui,text(&x["path"]));
                });
            }
        });
    }
}
