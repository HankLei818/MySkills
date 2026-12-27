use super::*;
use myskills::i18n::{msg, tr};

fn group_label(group: &str, agent: &str) -> &'static str {
    match group {
        "ready" => tr("目标端已发现"),
        "draft" => tr("仅有草稿"),
        _ if agent.is_empty() => tr("本机已有 · 待选目标端"),
        _ => tr("需安装或核对可见性"),
    }
}
fn limitation(group: &str, agent: &str) -> &'static str {
    match group {
        "ready" => {
            tr("已在目标端个人、内置或系统目录发现。实际能否调用还取决于加载配置和工具权限。")
        }
        "draft" => tr("草稿尚未发布。先检查内容并复测，再决定是否分发。"),
        _ if agent.is_empty() => tr("未选择目标端，暂不能判断当前技能是否可用。"),
        _ => tr("目标端没有可核实的直接入口。共享目录、插件缓存及项目来源仍需核对。"),
    }
}

impl App {
    fn pick_action(&mut self, s: &V, action: ResponseAction<'_>) {
        let a = &mut self.advice;
        if let Err(e) = a
            .picks
            .feedback
            .record(&self.db, &a.picks.run, s, &a.agent, action)
        {
            self.note(e.to_string());
            self.load_picks();
            return;
        }
        a.picks.report = Check::Idle;
        a.choose_visible();
    }

    fn pick_detail(&mut self, ui: &mut Ui, s: &V, row: &V) {
        muted(ui, limitation(text(&row["group"]), &self.advice.agent));
        if row["passed"].is_null() {
            muted(
                ui,
                tr("按名称、别名和说明匹配。勾选「参考本机验收记录」后才会核对相似任务和反例。"),
            );
        } else if list(&row["examples"]).is_empty() {
            muted(
                ui,
                tr("本次只匹配到技能资料。暂无相似标签、同名且通过或未通过终验的任务。"),
            );
        } else {
            muted(
                ui,
                msg!(
                    "相似标签任务 · 终验通过 {} 个，未通过 {} 个。任务结果不能直接归因到此技能。",
                    row["passed"],
                    row["failed"]
                ),
            );
            for ex in list(&row["examples"]) {
                ui.horizontal_wrapped(|ui| {
                    let name = if ex["outcome"] == "pass" {
                        tr("通过示例")
                    } else {
                        tr("失败反例")
                    };
                    if link(ui, name) {
                        self.pick_action(s, ResponseAction::Click);
                        let sid = text(&ex["sid"]);
                        self.open_replay_event(
                            sid,
                            text(&s["slug"]),
                            ex["event"].as_u64().map(|i| i as usize),
                        );
                    }
                    let tags = list(&ex["terms"])
                        .iter()
                        .map(text)
                        .collect::<Vec<_>>()
                        .join("、");
                    let ver = if text(&ex["version"]).is_empty() {
                        tr("同名 · 版本未知")
                    } else {
                        tr("同版本")
                    };
                    let count = ex["corrections"]
                        .as_u64()
                        .map_or_else(|| tr("纠正次数未知").into(), |n| msg!("纠正 {n} 次", n));
                    muted(
                        ui,
                        format!(
                            "{} · {ver} · {count} · {}",
                            text(&ex["agent"]),
                            truncate(&tags, 24)
                        ),
                    );
                });
            }
        }
        if row["group"] != "ready" && !self.advice.agent.is_empty() && outline(ui, tr("预览分发"))
        {
            if !manage::destinations_for(&self.db, &self.data.config)
                .contains(&self.advice.agent.as_str())
            {
                self.note(tr("该目标端未配置分发位置或已停用，请先核对设置。"));
                return;
            }
            self.pick_action(s, ResponseAction::Click);
            self.selected = HashSet::from([text(&s["id"]).to_owned()]);
            self.install_dialog();
            self.form.name = self.advice.agent.clone();
        }
    }

    fn pick_item(&mut self, ui: &mut Ui, s: &V, row: &V) {
        let id = text(&s["id"]);
        let adopted = row["adopted"] == true;
        ui.horizontal_wrapped(|ui| {
            heading(ui, &truncate(title(s), 30), 16.);
            muted(ui, truncate(&source_line(s), 35));
            if link(ui, tr("查看位置")) {
                self.pick_action(s, ResponseAction::Click);
                self.go(Page::Library);
                self.nav.id = id.into();
                self.nav.focus = id.into();
                self.nav.tab = 3;
            }
            if outline(ui, tr("用此技能复测")) {
                self.pick_action(s, ResponseAction::Click);
                self.go(Page::Labs);
                self.nav.id = id.into();
                self.lab.save_prompt_case(id, &self.advice.task);
            }
        });
        let desc = text(&s["desc"]);
        if !desc.is_empty() {
            ui.label(truncate(desc, 85)).on_hover_text(desc);
        }
        let terms = text(&row["terms"]);
        ui.horizontal_wrapped(|ui| {
            muted(ui, msg!("匹配词  {}", truncate(terms, 35)));
            let expanded = self.advice.picks.details == id;
            if link(
                ui,
                if expanded {
                    tr("收起依据")
                } else {
                    tr("查看依据")
                },
            ) {
                if expanded {
                    self.advice.picks.details.clear();
                } else {
                    self.pick_action(s, ResponseAction::Click);
                    self.advice.picks.details = id.into();
                }
            }
        });
        if self.advice.picks.details == id {
            self.pick_detail(ui, s, row);
        }
        ui.horizontal_wrapped(|ui| {
            if adopted {
                ui.colored_label(pal().accent, tr("已采纳 · 待核对后续使用"));
                if link(ui, tr("撤销采纳")) {
                    self.pick_action(s, ResponseAction::UndoAdopt);
                }
            } else {
                if outline(ui, tr("采纳")) {
                    self.pick_action(s, ResponseAction::Adopt);
                }
                if link(ui, tr("忽略此版本")) {
                    self.pick_action(s, ResponseAction::Ignore);
                }
                if link(ui, tr("暂缓 7 天")) {
                    self.pick_action(s, ResponseAction::Later);
                }
                ui.menu_button(tr("不适用"), |ui| {
                    muted(ui, tr("选择原因后隐藏此版本"));
                    for &reason in suggestions::REASONS {
                        if ui.button(reason).clicked() {
                            self.pick_action(s, ResponseAction::Unfit(reason));
                            ui.close_menu();
                        }
                    }
                });
            }
        });
    }

    pub(super) fn pick_cards(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let visible = self.advice.picks.visible.clone();
        sub(ui, tr("推荐先核对这些技能"));
        muted(
            ui,
            tr("仅记录主动点击、采纳与反馈，匹配不保存任务原文。采纳不会安装或运行技能。"),
        );
        for group in ["ready", "install", "draft"] {
            let mut first = true;
            for row in visible.iter().filter(|r| r["group"] == group) {
                let Some(skill) = row["index"]
                    .as_u64()
                    .and_then(|i| ds.skills.get(i as usize))
                    .filter(|s| s["id"] == row["id"])
                else {
                    continue;
                };
                if first {
                    ui.add_space(5.);
                    ui.label(
                        RichText::new(group_label(group, &self.advice.agent))
                            .strong()
                            .color(pal().accent),
                    );
                    first = false;
                }
                ui.push_id(text(&row["id"]), |ui| self.pick_item(ui, skill, row));
                ui.separator();
            }
        }
        if let Some((a, b, both)) = pair(&visible) {
            ui.label(
                RichText::new(msg!("组合核对 · {} + {}", truncate(a, 25), truncate(b, 25)))
                    .strong(),
            );
            muted(
                ui,
                if both {
                    tr(
                        "两项技能的名称曾在同一通过终验的相似任务中出现。先核对职责和依赖，具体执行顺序仍需验证。",
                    )
                } else {
                    tr("两者分别覆盖不同匹配词，可核对职责是否互补。尚无共同验收证据。")
                },
            );
        }
    }
}

fn pair(rows: &[V]) -> Option<(&str, &str, bool)> {
    let mut candidate = None;
    for (i, a) in rows.iter().enumerate() {
        for b in &rows[i + 1..] {
            let names = (text(&a["slug"]), text(&b["slug"]));
            if list(&a["combo"]).iter().any(|n| n == names.1)
                || list(&b["combo"]).iter().any(|n| n == names.0)
            {
                return Some((names.0, names.1, true));
            }
            let first = text(&a["terms"]).split(" · ").collect::<HashSet<_>>();
            let other = text(&b["terms"]).split(" · ").collect::<HashSet<_>>();
            if candidate.is_none() && !first.is_subset(&other) && !other.is_subset(&first) {
                candidate = Some((names.0, names.1, false));
            }
        }
    }
    candidate
}
