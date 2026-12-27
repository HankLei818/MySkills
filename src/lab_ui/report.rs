//! Desktop reports use the frozen plan, not today's mutable case or task.
//! Full responses are transient and deliberately excluded from report JSON.
use super::*;
use crate::i18n::{msg, tr};
use egui::{Align, Align2, Button, Frame, Layout, Modal, ScrollArea, Stroke, vec2};

pub(super) struct Answers {
    pub(super) uid: String,
    pub(super) outputs: [String; 2],
    pub(super) manual: bool,
}

impl Answers {
    fn attach(report: &V, raw: &V) -> Result<Self> {
        let plan = &report["plan"];
        let [pair] = list(&report["pairs"]) else {
            anyhow::bail!("{}", tr("请选择单组配对报告"))
        };
        ensure!(
            raw.get("uid").is_none_or(|uid| uid == &plan["uid"]),
            "{}",
            tr("实验编号与报告不符")
        );
        ensure!(
            raw["labels"] == json!(lab::arms(plan)),
            "{}",
            tr("两组名称或顺序与报告不符")
        );
        let times = ["off", "on"].map(|k| &pair[k]["elapsedMs"]);
        ensure!(
            times.iter().all(|t| t.as_u64().is_some()) && raw["times"] == json!(times),
            "{}",
            tr("两组耗时与报告不符")
        );
        let outputs: [String; 2] =
            serde_json::from_value(raw["answers"].clone()).context(tr("answers 需要两段回答"))?;
        ensure!(
            outputs.iter().all(|a| !a.trim().is_empty()),
            "{}",
            tr("回答不能为空")
        );
        Ok(Self {
            uid: text(&plan["uid"]).into(),
            outputs,
            manual: true,
        })
    }
    // Private evidence is optional. Bind responses to the complete frozen plan,
    // both scored trials, and the exact response bytes. Never infer by date or order.
    fn digest(report: &V, answers: &V) -> String {
        use sha2::{Digest, Sha256};
        let pair = &report["pairs"][0];
        let mut values = json!([report["plan"], pair["off"], pair["on"], answers]);
        values.sort_all_objects();
        format!("{:x}", Sha256::digest(values.to_string().as_bytes()))
    }

    fn saved(data: &Path, report: &V) -> Option<Self> {
        let uid = text(&report["plan"]["uid"]);
        if uid.len() != 32
            || !uid.bytes().all(|b| b.is_ascii_hexdigit())
            || report["pairs"][0]["issue"] != ""
        {
            return None;
        }
        let root = data.join("lab-evidence");
        if !root.symlink_metadata().ok()?.is_dir() {
            return None;
        }
        let path = root.join(format!("{uid}.json"));
        let meta = path.symlink_metadata().ok()?;
        if !meta.is_file() || meta.len() > 1024 * 1024 {
            return None;
        }
        let raw: V = serde_json::from_reader(File::open(path).ok()?).ok()?;
        if raw["format"] != "myskills.answers/v1"
            || raw["uid"] != uid
            || raw["sha256"] != Self::digest(report, &raw["answers"])
        {
            return None;
        }
        let mut pair = Self::attach(report, &raw).ok()?;
        pair.manual = false;
        Some(pair)
    }
    fn choose(report: &V) -> Result<Option<Self>> {
        let Some(path) = rfd::FileDialog::new()
            .add_filter(tr("两组回答"), &["json"])
            .pick_file()
        else {
            return Ok(None);
        };
        let metadata = path.metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() <= 1024 * 1024,
            "{}",
            tr("请选择 1 MB 以内的 JSON 文件")
        );
        let raw: V =
            serde_json::from_reader(File::open(path)?).context(tr("回答文件需要 JSON 格式"))?;
        Ok(Some(Self::attach(report, &raw)?))
    }
}

pub(super) enum Inspect {
    Json(String),
    Inputs {
        details: [String; 2],
        stored: bool,
        confirm: bool,
    },
}

fn version(plan: &V, side: usize) -> &V {
    match (lab::comparison(plan), side) {
        (lab::SWITCH, 0) => &V::Null,
        (lab::VERSION, 1) => &plan["candidateVersion"],
        _ => &plan["version"],
    }
}

// Alternating the execution order must not swap input evidence between arms.
fn actual_input<'a>(raw: &'a V, plan: &V, row: &V, i: usize) -> Option<&'a str> {
    let index = if plan["batch"] == true {
        usize::try_from(row["index"].as_u64()?).ok()?
    } else {
        i
    };
    let input = raw["inputs"][index].as_str()?;
    (lab_agent::receipt(input)["sha256"] == row["input"]["sha256"]).then_some(input)
}

pub(super) fn inputs(ctx: &Workspace, plan: &V, case: &V, pair: &V) -> Inspect {
    let local = lab_agent::text_plan(plan);
    let source = ctx.call("inputs", json!({"uid":plan["uid"]}));
    let stored = source.as_ref().is_ok_and(|v| v["stored"] == true);
    let details = [0, 1].map(|i| {
        let row = &pair[["off", "on"][i]];
        let meta = &row["input"];
        let frozen_task = text(
            &case[if i == 1 && lab::comparison(plan) == lab::PROMPT {
                "candidateTask"
            } else {
                "task"
            }],
        );
        if !local || meta["sha256"].is_null() {
            return msg!(
                "未记录可核验的实际输入。以下仅为冻结任务。\n{frozen_task}",
                frozen_task
            );
        }
        let rule = if meta["clipped"] == true {
            tr("脱敏后保留首尾各 4,000 字")
        } else {
            tr("未裁剪")
        };
        let head = msg!(
            "{} · {rule} · {} 字节\nSHA-256  {}",
            text(&meta["recipe"]),
            rule,
            meta["bytes"],
            text(&meta["sha256"])
        );
        match &source {
            Ok(raw) => {
                let Some(input) = actual_input(raw, plan, row, i) else {
                    return msg!(
                        "{head}\n执行位置或摘要不符，仅显示冻结任务。\n{frozen_task}",
                        head,
                        frozen_task
                    );
                };
                format!(
                    "{head}\n{}\n\n{}",
                    if stored {
                        tr("本机保留的输入，已核对摘要")
                    } else {
                        tr("按冻结版本重新构造，已核对摘要")
                    },
                    input
                )
            }
            Err(error) => msg!(
                "{head}\n{error}\n冻结任务　{frozen_task}",
                head,
                error,
                frozen_task
            ),
        }
    });
    Inspect::Inputs {
        details,
        stored,
        confirm: false,
    }
}

pub(super) fn record_details(ui: &mut Ui, row: &V) {
    if row["index"].is_null() && row["cliVersion"].is_null() && row["modelActual"].is_null() {
        return;
    }
    let number = row["index"]
        .as_u64()
        .map(|k| msg!("第 {} 位 · ", k.saturating_add(1)))
        .unwrap_or_default();
    let at = row["started"]
        .as_f64()
        .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
        .map(|t| {
            t.with_timezone(&chrono::Local)
                .format("%m/%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| tr("时间未知").into());
    let cli = row["cliVersion"].as_str().unwrap_or(tr("版本未知"));
    let model = row["modelActual"].as_str().unwrap_or(tr("实际模型未知"));
    caption(ui, format!("{number}{at} · CLI {cli} · {model}"));
    let mut detail = vec![];
    if let Some(t) = row["elapsedMs"].as_f64() {
        detail.push(msg!("{:.1} 秒", format_args!("{:.1}", t / 1000.)));
    }
    if let Some(n) = row["tokens"].as_u64() {
        detail.push(format!("{n} Token"));
    }
    if let Some(cost) = row["costUsd"].as_f64() {
        detail.push(format!("＄{cost:.5}"));
    }
    if row["toolsObserved"] == true {
        detail.push(tr("有工具调用").into());
    }
    if !row["configDigest"].is_null() {
        detail.push(msg!("配置 {}", short(&row["configDigest"])));
    }
    if !detail.is_empty() {
        caption(ui, detail.join(" · "));
    }
}

pub(super) fn paired_metrics(ui: &mut Ui, plan: &V, score: &V) {
    if score["totalPairs"].is_null() {
        return;
    }
    let change = score["deltaPp"]
        .as_f64()
        .map(|v| msg!("通过率 {v:+.1} 个百分点", format_args!("{v:+.1}")))
        .unwrap_or_else(|| tr("没有可比结果").into());
    ui.horizontal_wrapped(|ui| {
        ui.label(heading(ui, change, 15.));
        caption(
            ui,
            msg!(
                "改善 {}　退步 {}　持平 {}　缺测 {}　排除 {}",
                score["improved"],
                score["declined"],
                score["same"],
                score["missing"],
                score["invalid"]
            ),
        );
    });
    if plan["question"] == "selection" {
        let n = &score["observedLoads"];
        caption(
            ui,
            msg!(
                "开放后明确加载 {} / {} 组 · 加载不代表完成任务",
                n["yes"],
                n["known"]
            ),
        );
    }
    let mut detail = vec![];
    for (key, name) in [
        ("elapsedMs", tr("秒")),
        ("tokens", "Token"),
        ("costUsd", tr("美元")),
    ] {
        let m = &score["matched"][key];
        let (Some(a), Some(b)) = (m["off"].as_f64(), m["on"].as_f64()) else {
            continue;
        };
        let sum = |n: f64| match key {
            "elapsedMs" => format!("{:.1}", n / 1000.),
            "costUsd" => format!("{n:.5}"),
            _ => format!("{n:.0}"),
        };
        detail.push(msg!(
            "{} → {} {name}（{} 组）",
            sum(a),
            sum(b),
            name,
            m["pairs"]
        ));
    }
    if !detail.is_empty() {
        caption(ui, msg!("两边都有记录的用量合计　{}", detail.join("　")));
    }
}

fn feedback_for(plan: &V, pair: &V, case: &V) -> String {
    use crate::advisor::clean;
    let arms = lab::arms(plan);
    msg!(
        "{} 的一组{} · 版本 {} · 第 {} 次。\n验收规则：{}\n{}（{}）：{}\n{}（{}）：{}",
        clean(text(&pair["agent"]), 64),
        kind(plan),
        short(&plan["version"]),
        pair["repeat"],
        clean(text(&case["rule"]), 450),
        arms[0],
        outcome(&pair["off"]),
        clean(text(&pair["off"]["evidence"]), 330),
        arms[1],
        outcome(&pair["on"]),
        clean(text(&pair["on"]["evidence"]), 330)
    )
}

fn badge(ui: &mut Ui, label: &str, good: bool) {
    Frame::new()
        .fill(if good {
            pal().tint
        } else {
            pal().blend(pal().bad, 0.12)
        })
        .inner_margin(egui::Margin::symmetric(7, 4))
        .corner_radius(6)
        .show(ui, |ui| {
            ui.label(heading(ui, label, 12.).color(if good { pal().accent } else { pal().bad }));
        });
}

fn row<R>(ui: &mut Ui, left: impl FnOnce(&mut Ui), right: impl FnOnce(&mut Ui) -> R) -> R {
    if ui.available_width() < 700. {
        ui.horizontal_wrapped(left);
        ui.horizontal_wrapped(right).inner
    } else {
        ui.horizontal(|ui| {
            left(ui);
            ui.with_layout(Layout::right_to_left(Align::Center), right)
                .inner
        })
        .inner
    }
}

fn title(pair: &V, arms: [&str; 2]) -> String {
    match grade(pair) {
        1 => msg!("{}通过，{}未通过", arms[1], arms[0]),
        2 => msg!("{}通过，{}未通过", arms[0], arms[1]),
        3 => tr("两组均通过").into(),
        4 => tr("两组均未通过").into(),
        _ => msg!("本组未计入结果 · {}", text(&pair["issue"])),
    }
}

fn date(plan: &V) -> String {
    plan["created"]
        .as_i64()
        .and_then(|n| chrono::DateTime::from_timestamp(n, 0))
        .map(|dt| {
            dt.with_timezone(&chrono::Local)
                .format("%m/%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

fn kind(plan: &V) -> &'static str {
    match lab::comparison(plan) {
        lab::PROMPT => tr("Prompt 对照"),
        lab::VERSION => tr("版本对照"),
        _ => tr("开关对照"),
    }
}

fn label(ui: &mut Ui, s: &str) {
    ui.label(heading(ui, s, 12.).color(pal().muted));
}

impl LabUi {
    pub(super) fn navigation(
        &mut self,
        ui: &mut Ui,
        skill: &V,
        counts: [usize; 4],
        ctx: &Workspace,
    ) -> Result<()> {
        row(
            ui,
            |ui| {
                ui.label(heading(ui, tr("对照实验"), 26.));
            },
            |ui| {
                if primary(ui, tr("新建实验")) {
                    if counts[1] == 0 {
                        self.fresh();
                        self.message = tr("先保存并冻结一个验收用例，再选择实验变量。").into();
                    } else {
                        self.begin(skill, None)
                    }
                }
                if secondary(ui, tr("＋  新建用例")) {
                    self.fresh()
                }
            },
        );
        ui.add_space(8.);
        let mut check = false;
        let mut target = None;
        row(
            ui,
            |ui| {
                let (r, response) = ui.allocate_exact_size(vec2(28., 28.), egui::Sense::click());
                let p = ui.painter();
                p.rect_filled(r, 7, pal().tint);
                let c = r.center();
                p.circle_stroke(c, 6.5, Stroke::new(1.3_f32, pal().accent));
                p.line_segment(
                    [c + vec2(-3., 0.), c + vec2(-1., 2.)],
                    Stroke::new(1.3_f32, pal().accent),
                );
                p.line_segment(
                    [c + vec2(-1., 2.), c + vec2(3., -2.)],
                    Stroke::new(1.3_f32, pal().accent),
                );
                check = response
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(if self.checks.is_null() {
                        tr("检查本机技能包")
                    } else {
                        tr("收起检查结果")
                    })
                    .clicked();
                if skill_picker(ui, text(&skill["slug"]), 274.) {
                    self.choose = true;
                }
            },
            |ui| {
                Frame::new()
                    .corner_radius(8)
                    .fill(pal().soft)
                    .inner_margin(3)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 3.;
                            let names = [tr("实验报告"), tr("用例"), tr("待完成"), tr("历史")];
                            let mut order = [0, 1, 2, 3];
                            if ui.layout().main_dir == egui::Direction::RightToLeft {
                                order.reverse();
                            }
                            for i in order {
                                let name = names[i];
                                let active = i == self.tab;
                                let name = if counts[i] == 0 {
                                    name.to_string()
                                } else {
                                    format!("{name}  {}", counts[i])
                                };
                                let t = if active {
                                    heading(ui, name, 13.)
                                } else {
                                    RichText::new(name).color(pal().muted).size(13.)
                                };
                                let b = Button::new(t)
                                    .min_size(vec2(if i == 0 { 76. } else { 60. }, 30.))
                                    .corner_radius(6);
                                let b = if active {
                                    b.fill(pal().panel).stroke(Stroke::new(1_f32, pal().line))
                                } else {
                                    b.frame(false)
                                };
                                if ui
                                    .add(b)
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .clicked()
                                    && !active
                                {
                                    target = Some(i)
                                }
                            }
                        });
                    });
            },
        );
        if let Some(tab) = target {
            self.switch(tab)
        }
        if check {
            if self.tab != 0 {
                self.switch(0);
            }
            self.checks = if self.checks.is_null() {
                ctx.call("check", json!({}))?
            } else {
                V::Null
            };
        }
        ui.add_space(8.);
        rule(ui);
        ui.add_space(9.);
        Ok(())
    }

    fn report_selector(&mut self, ui: &mut Ui, ctx: &Workspace) -> Result<()> {
        let plan = &self.report["plan"];
        let mut selected = None;
        row(
            ui,
            |ui| {
                let source = self.report["source"].as_str().unwrap_or("来源未知");
                if source.contains("未知") || source.contains("未确认") {
                    ui.label(heading(ui, tr(source), 13.).color(pal().warn));
                } else {
                    badge(ui, tr(source), true);
                }
                let agents = list(&plan["agents"])
                    .iter()
                    .map(text)
                    .collect::<Vec<_>>()
                    .join("、");
                let context = format!("{} · {} · {}", agents, date(plan), kind(plan));
                ui.add(
                    egui::Label::new(RichText::new(&context).color(pal().muted).size(13.))
                        .truncate(),
                )
                .on_hover_text(context);
            },
            |ui| {
                egui::ComboBox::from_id_salt("saved_experiments")
                    .width(255.)
                    .selected_text(text(&plan["name"]))
                    .truncate()
                    .show_ui(ui, |ui| {
                        for item in list(&self.status["plans"])
                            .iter()
                            .filter(|item| item["done"] == true)
                        {
                            let name = format!("{}    {}", text(&item["name"]), date(item));
                            if ui
                                .selectable_label(item["uid"] == plan["uid"], name)
                                .clicked()
                                && item["uid"] != plan["uid"]
                            {
                                selected = Some(item["uid"].clone());
                            }
                        }
                    });
            },
        );
        if let Some(uid) = selected {
            self.report = ctx.call("report", json!({"uid":uid}))?;
            self.switch(0);
        }
        Ok(())
    }

    pub(super) fn report_view(&mut self, ui: &mut Ui, ctx: &Workspace, skill: &V) -> Result<()> {
        self.report_selector(ui, ctx)?;
        if !self.checked_answers && self.answers.is_none() {
            self.checked_answers = true;
            self.answers = Answers::saved(ctx.data, &self.report);
        }
        ui.add_space(8.);
        let plan = &self.report["plan"];
        let arms = lab::arms(plan);
        let pairs = list(&self.report["pairs"]);
        let mut reload = false;
        let mut exact = false;
        let mut improve = false;
        let current = skill["version"] == plan["version"] && skill["slug"] == plan["skill"];
        let mut choose_answers = false;
        let mut hide_answers = false;
        let case_for = |pair: &V| {
            list(&plan["cases"])
                .iter()
                .find(|c| c["uid"] == pair["case"])
        };
        let workflow = plan["workflow"] == true;
        if self.report["source"].is_string() {
            ui.label(heading(ui, tr(text(&self.report["question"])), 15.));
            let limit = if workflow {
                msg!(
                    "已验收 {} / {} 次，单次通过 {} 次",
                    self.report["judged"],
                    self.report["positions"],
                    self.report["workflowPassed"]
                )
            } else if lab_agent::text_plan(plan) {
                tr("仅验证指令文本，未验证自然选用和整包运行").into()
            } else {
                String::new()
            };
            caption(
                ui,
                [text(&self.report["conclusion"]), &limit]
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · "),
            );
        }
        let feedback_pair = if let [pair] = pairs
            && !workflow
        {
            let case = case_for(pair).context(tr("找不到这组实验的冻结用例"))?;
            row(
                ui,
                |ui| {
                    ui.label(heading(ui, title(pair, arms), 22.));
                },
                |ui| {
                    if link(ui, tr("查看输入差异")) {
                        self.inspect = Some(inputs(ctx, plan, case, pair));
                    }
                },
            );
            ui.add_space(3.);
            ui.horizontal_wrapped(|ui| {
                label(ui, tr("验收规则"));
                ui.label(
                    RichText::new(text(&case["rule"]))
                        .size(14.)
                        .color(pal().text),
                );
            });
            ui.add_space(9.);
            let answers = self.answers.as_ref().filter(|a| a.uid == plan["uid"]);
            ui.scope(|ui| {
                ui.spacing_mut().item_spacing.x = 15.;
                two_columns(ui, |ui, side| {
                    let record = &pair[["off", "on"][side]];
                    let pass = record["outcome"] == "pass" && grade(pair) != 5;
                    let border = if pass {
                        pal().blend(pal().accent, 0.43)
                    } else {
                        pal().line
                    };
                    Frame::new()
                        .corner_radius(12)
                        .fill(pal().panel)
                        .stroke(Stroke::new(1_f32, border))
                        .inner_margin(21)
                        .show(ui, |ui| {
                            ui.set_min_width(ui.available_width());
                            ui.set_min_height(276.);
                            ui.spacing_mut().item_spacing.y = 7.;
                            ui.horizontal(|ui| {
                                ui.label(heading(ui, arms[side], 16.));
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    badge(
                                        ui,
                                        if grade(pair) == 5 {
                                            tr("未计入")
                                        } else {
                                            outcome(record)
                                        },
                                        pass,
                                    );
                                });
                            });
                            let mut byline = match version(plan, side).as_str() {
                                Some(v) => v.chars().take(8).collect::<String>(),
                                None if lab::comparison(plan) == lab::SWITCH && side == 0 => {
                                    tr("停用技能").into()
                                }
                                None => tr("版本未记录").into(),
                            };
                            if let Some(time) = record["elapsedMs"].as_i64() {
                                byline.push_str(&msg!(
                                    " · {:.1} 秒",
                                    format_args!("{:.1}", time as f64 / 1000.)
                                ));
                            }
                            ui.label(RichText::new(byline).size(13.).color(pal().muted));
                            record_details(ui, record);
                            ui.add_space(12.);
                            label(
                                ui,
                                if answers.is_some_and(|a| a.manual) {
                                    tr("手动载入的回答")
                                } else {
                                    tr("实际回答")
                                },
                            );
                            let top = ui.cursor().top();
                            if let Some(a) = answers {
                                ScrollArea::vertical()
                                    .id_salt(("response", text(&plan["uid"]), side))
                                    .max_height(205.)
                                    .auto_shrink([false, true])
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(&a.outputs[side])
                                                .size(14.)
                                                .color(pal().text)
                                                .line_height(Some(24.)),
                                        );
                                    });
                            } else {
                                caption(ui, tr("历史报告只保存了结论和验收依据。"));
                                if side == 0 && link(ui, tr("临时载入两组回答…")) {
                                    choose_answers = true
                                }
                            }
                            ui.add_space((top + 87. - ui.cursor().top()).max(0.));
                            ui.add_space(4.);
                            rule(ui);
                            ui.add_space(6.);
                            label(ui, tr("验收依据"));
                            ui.label(
                                RichText::new(text(&record["evidence"]))
                                    .size(14.)
                                    .color(pal().text)
                                    .line_height(Some(24.)),
                            );
                        });
                });
            });
            ui.add_space(8.);
            if answers.is_some_and(|a| a.manual) {
                ui.horizontal_wrapped(|ui| {
                    caption(
                        ui,
                        tr("仅核对了分组标签和耗时，未核验回答内容。切换报告后将清除。"),
                    );
                    hide_answers = link(ui, tr("移除回答"));
                });
            }
            Some(pair)
        } else {
            let selected = show_report(
                ui,
                &self.report,
                &mut self.report_agent,
                &mut self.report_filter,
                current,
                Some((ctx, &mut self.inspect)),
            );
            improve = selected.is_some();
            selected
        };
        let note = if workflow {
            tr("普通工作流含工具与全局指令，不能据此决定版本升级。")
        } else if pairs.len() == 1 {
            match grade(&pairs[0]) {
                3 => tr("两组都符合这条规则，暂时无法判断哪组更好。"),
                4 => tr("检查验收依据，调整下一版后可以用同一用例再测。"),
                5 => tr("本组配对无效，建议核对实验环境再测。"),
                _ => tr("仅有 1 组配对结果，换用其他任务前需要补充验证。"),
            }
        } else {
            tr("只统计条件一致、记录有效的配对结果。")
        };
        caption(ui, note);
        if !current {
            ui.colored_label(
                pal().warn,
                tr("当前技能与原基线不同，保留历史结论。可按当前版本另建计划。"),
            );
        } else if pairs.len() > 1 && !workflow {
            caption(ui, tr("展开具体用例，可单独带入该端、该轮验收依据。"));
        }
        let replayable = !lab_agent::text_plan(plan)
            || pairs.iter().all(|p| {
                ["off", "on"]
                    .iter()
                    .all(|k| p[*k]["input"]["recipe"] == lab_agent::RECIPE)
            });
        if !replayable {
            caption(ui, tr("缺少实际输入摘要，无法原样复测。"));
        }
        ui.horizontal_wrapped(|ui| {
            if pairs.len() == 1 && current && feedback_pair.is_some_and(|p| grade(p) != 5) {
                improve = primary(ui, tr("继续优化"));
            }
            if current && replayable {
                exact = secondary(
                    ui,
                    if lab_agent::text_plan(plan) {
                        tr("原样复测")
                    } else {
                        tr("按冻结条件复测")
                    },
                );
            }
            reload = secondary(ui, tr("按当前版本另建计划"));
            if link(ui, "JSON") {
                self.inspect = Some(Inspect::Json(
                    serde_json::to_string_pretty(&self.report).unwrap_or_default(),
                ));
            }
        });
        if lab::comparison(plan) == lab::VERSION && !workflow {
            let draft = ctx.skills.iter().find(|s| {
                s["slug"] == plan["skill"]
                    && s["version"] == plan["candidateVersion"]
                    && (plan["candidateId"].is_null() || s["id"] == plan["candidateId"])
                    && list(&s["locations"]).iter().any(|l| l["scope"] == "草稿")
            });
            if let Some(draft) = draft {
                let agent = text(&plan["agents"][self.report_agent]);
                if secondary(ui, tr("预览单端试用")) {
                    self.trial = Some(TrialRequest::from_report(&self.report, agent, draft));
                }
            } else {
                caption(ui, tr("原候选草稿已变化或移除，不能从本报告试用。"));
            }
        }
        if improve
            && current
            && let Some(pair) = feedback_pair
            && let Some(case) = case_for(pair)
        {
            let feedback = feedback_for(plan, pair, case);
            if lab::comparison(plan) == lab::PROMPT {
                self.prompt_feedback = Some((
                    text(&case["task"]).into(),
                    text(&case["candidateTask"]).into(),
                    feedback,
                ));
            } else {
                self.feedback = Some(feedback);
            }
        }
        if hide_answers {
            self.answers = None;
        }
        if choose_answers && let Some(answers) = Answers::choose(&self.report)? {
            self.error.clear();
            self.answers = Some(answers);
        }
        if let Some(inspect) = &mut self.inspect {
            let (close, repeat, forget) = inspect.show(ui, plan);
            if forget {
                ctx.call("forgetInputs", json!({"uid":plan["uid"]}))?;
                self.message = tr("已移除两组输入原文，保留摘要和验收记录。").into();
            }
            if close {
                self.inspect = None;
            }
            reload |= repeat;
        }
        if exact {
            let next = ctx.call("repeat", json!({"uid":plan["uid"]}))?;
            self.reload(ctx, 2, tr("已按原计划复制冻结条件。尚未执行。"))?;
            if lab_agent::text_plan(&next["plan"]) {
                self.preview_local(ctx, &next["plan"])?;
            }
        } else if reload {
            self.begin(skill, Some(plan.clone()));
            self.message = tr("使用当前版本另建计划。请核对候选、用例和执行条件。").into();
        }
        Ok(())
    }
}

impl Inspect {
    fn show(&mut self, ui: &Ui, plan: &V) -> (bool, bool, bool) {
        let ctx = ui.ctx();
        let id = egui::Id::new("report-details");
        let mut close = false;
        let mut repeat = false;
        let mut forget = false;
        let shown = Modal::new(id)
            .area(Modal::default_area(id).anchor(Align2::RIGHT_CENTER, egui::Vec2::ZERO))
            .frame(Frame::new().fill(pal().panel).inner_margin(24))
            .show(ctx, |ui| {
                let screen = ctx.screen_rect();
                ui.set_width((screen.width() - 68.).clamp(300., 565.));
                ui.set_min_height(screen.height() - 48.);
                ui.spacing_mut().item_spacing = vec2(10., 12.);
                ui.horizontal(|ui| {
                    ui.label(heading(
                        ui,
                        if matches!(&*self, Inspect::Json(_)) {
                            tr("报告 JSON")
                        } else {
                            tr("两组输入")
                        },
                        21.,
                    ));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = link(ui, tr("关闭"));
                    });
                });
                rule(ui);
                ScrollArea::vertical()
                    .id_salt((
                        "experiment-inspection",
                        text(&plan["uid"]),
                        matches!(&*self, Inspect::Json(_)),
                    ))
                    .max_height((screen.height() - 180.).max(100.))
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self {
                        Inspect::Json(raw) => {
                            ui.add(
                                egui::Label::new(RichText::new(raw.as_str()).monospace().size(13.)).wrap(),
                            );
                        }
                        Inspect::Inputs{details,..} => {
                            caption(ui,text(&plan["skill"]));
                            caption(ui,tr("仅展示经摘要核对的实际输入。文本对照使用冻结任务和对应的脱敏指令，不附验收规则。"));
                            for (i, name) in lab::arms(plan).iter().enumerate() {
                                rule(ui);
                                ui.horizontal(|ui| {
                                    ui.label(heading(ui, *name, 16.));
                                    caption(ui, short(version(plan, i)));
                                });
                                ui.add(egui::Label::new(&details[i]).wrap().selectable(true));
                            }
                        }
                    });
                rule(ui);
                match self {
                    Inspect::Inputs{stored,confirm,..} => {
                        ui.horizontal_wrapped(|ui|{
                            repeat=primary(ui,tr("按当前版本另建计划"));
                            if *stored {
                                if *confirm {
                                    forget=secondary(ui,tr("确认移除输入原文"));
                                    if link(ui,tr("取消")) { *confirm=false; }
                                } else if link(ui,tr("移除输入原文")) { *confirm=true; }
                            }
                        });
                    }
                    Inspect::Json(raw) => {
                        if primary(ui, tr("复制 JSON")) {
                            ctx.copy_text(raw.clone());
                            close = true;
                        }
                    }
                }
            });
        (close || forget || shown.should_close(), repeat, forget)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attach_only_matching_pairs_and_drop_answers_on_navigation() -> Result<()> {
        let report = json!({"plan":{"uid":"p","comparison":"prompt"},"pairs":[{
            "off":{"elapsedMs":100},"on":{"elapsedMs":230}
        }]});
        let raw = json!({"labels":["原 Prompt","改写稿"],"times":[100,230],"answers":["A","B"]});
        for (field, wrong) in [
            ("uid", json!("q")),
            ("times", json!([230, 100])),
            ("labels", json!(["A", "B"])),
            ("answers", json!(["A"])),
        ] {
            let mut input = raw.clone();
            input[field] = wrong;
            assert!(Answers::attach(&report, &input).is_err());
        }
        let mut lab = LabUi {
            answers: Some(Answers::attach(&report, &raw)?),
            report,
            ..Default::default()
        };
        assert!(lab.report.get("answers").is_none());
        lab.switch(3);
        assert!(lab.answers.is_none());
        Ok(())
    }

    #[test]
    fn saved_answers_require_the_same_frozen_plan_and_both_trials() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("lab-evidence");
        std::fs::create_dir(&root)?;
        let uid = "abcdef0123456789abcdef0123456789";
        let mut report = json!({"plan":{"uid":uid,"comparison":"prompt","version":"v1","cases":[{"uid":"a"}]},
            "pairs":[{"issue":"","off":{"elapsedMs":100,"outcome":"fail"},"on":{"elapsedMs":200,"outcome":"pass"}}]});
        let answers = json!(["Response A", "Response B"]);
        let raw = json!({"format":"myskills.answers/v1","uid":uid,"sha256":Answers::digest(&report,&answers),"labels":["原 Prompt","改写稿"],"times":[100,200],"answers":answers});
        std::fs::write(root.join(format!("{uid}.json")), raw.to_string())?;
        assert!(!Answers::saved(dir.path(), &report).unwrap().manual);
        report["plan"]["version"] = json!("v2");
        assert!(Answers::saved(dir.path(), &report).is_none());
        report["plan"]["version"] = json!("v1");
        report["pairs"][0]["on"]["outcome"] = json!("fail");
        assert!(Answers::saved(dir.path(), &report).is_none());
        Ok(())
    }

    #[test]
    fn later_repeat_uses_the_original_execution_position() {
        let plan = json!({"batch":true});
        let raw = json!({"inputs":["first","second","candidate","baseline"]});
        let mut row = json!({"index":3,"input":lab_agent::receipt("baseline")});
        assert_eq!(actual_input(&raw, &plan, &row, 0), Some("baseline"));
        row["index"] = json!(2);
        assert!(actual_input(&raw, &plan, &row, 0).is_none());
        row["index"] = V::Null;
        assert!(actual_input(&raw, &plan, &row, 0).is_none());
    }
    #[test]
    fn no_winner_when_pair_invalid() {
        let invalid =
            json!({"off":{"outcome":"pass"},"on":{"outcome":"fail"},"issue":"隔离未确认"});
        assert!(title(&invalid, ["A", "B"]).contains("未计入"));
    }
}
