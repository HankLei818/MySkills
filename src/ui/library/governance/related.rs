use super::*;
use myskills::i18n::{msg, tr};

fn dependency_lines(db: &Store, current: &V, peer: &V) -> Result<Vec<String>> {
    let mut out = vec![];
    for info in organize::review_dependencies(db, current, peer)? {
        let explicit = if info["peer"] == true {
            tr("有对另一技能的显式引用")
        } else {
            tr("未见对另一技能的显式引用")
        };
        let refs = if list(&info["referenced"]).is_empty() {
            tr("未见直接引用包内文件").into()
        } else {
            msg!("入口引用 {}", strings(&info["referenced"]))
        };
        out.push(msg!(
            "{} · 附属文件 {} 份 · {refs} · {explicit}",
            text(&info["slug"]),
            info["extra"],
            refs,
            explicit
        ));
    }
    Ok(out)
}

impl App {
    pub(in crate::ui::library) fn start_related(&mut self, s: &V) {
        let source = text(&s["id"]).to_owned();
        let ds = self.data.clone();
        self.lib.governance = State {
            source: source.clone(),
            dataset: Arc::downgrade(&ds),
            ..Default::default()
        };
        self.lib
            .governance
            .related
            .start(move || organize::related(&ds, &source));
        self.open(Dialog::Organize(Panel::Related));
    }
    pub(in crate::ui) fn related_dialog(&mut self, ui: &mut Ui) -> bool {
        let state = &mut self.lib.governance;
        let Some(ds) = state
            .dataset
            .upgrade()
            .filter(|ds| Arc::ptr_eq(ds, &self.data))
        else {
            muted(ui, tr("技能库已刷新，请重新打开以核对最新证据。"));
            return false;
        };
        let Some(current) = ds.skills.iter().find(|s| s["id"] == state.source) else {
            return false;
        };
        heading(ui, tr("核对相似职责"), 20.);
        let source = format!(
            "{} · {} · {}",
            text(&current["slug"]),
            text(&current["locations"][0]["agent"]),
            short(&current["version"])
        );
        ui.label(RichText::new(source).color(pal().accent));
        muted(ui, truncate(text(&current["desc"]), 110));
        muted(
            ui,
            tr(
                "按说明中的共同词查找不同名称的来源，最多展示 12 份。任务按名称统计，只计成功加载或读取，无法据此归因到当前版本。",
            ),
        );
        let rows = match state.related.poll(ui.ctx()) {
            None => {
                muted(ui, tr("正在核对说明、触发与任务凭据…"));
                return false;
            }
            Some(Err(e)) => {
                ui.colored_label(pal().warn, e.to_string());
                return false;
            }
            Some(Ok(rows)) => rows,
        };
        if rows.is_empty() {
            section(ui);
            muted(
                ui,
                tr("没有找到说明重叠充分的其他名称。未记录的职责仍需手动核对。"),
            );
            return false;
        }
        let mut open_peer = None;
        let mut replay = None;
        for row in rows {
            let id = text(&row["id"]);
            let name = text(&row["slug"]);
            ui.push_id(id, |ui| {
                section(ui);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(truncate(name, 36)).strong())
                        .on_hover_text(name);
                    muted(
                        ui,
                        format!(
                            "{} · {} · {}",
                            text(&row["agent"]),
                            tr(text(&row["scope"])),
                            short(&row["version"])
                        ),
                    );
                    if link(ui, tr("查看此来源")) {
                        open_peer = Some(id.to_owned());
                    }
                });
                let desc = text(&row["desc"]);
                ui.label(truncate(desc, 120)).on_hover_text(desc);
                let overlap = strings(&row["terms"]);
                ui.label(
                    RichText::new(msg!("共同词 · {}", truncate(&overlap, 48))).color(pal().accent),
                )
                .on_hover_text(overlap);
                let triggers = list(&row["triggers"])
                    .iter()
                    .map(|v| {
                        if v == "named" {
                            tr("点名")
                        } else {
                            tr("自然触发")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("、");
                let triggers = if triggers.is_empty() {
                    tr("尚无共同触发方式的证据")
                } else {
                    &triggers
                };
                muted(
                    ui,
                    msg!(
                        "关联任务 · 当前 {} 个，候选 {} 个，共同出现 {} 个 · {triggers}",
                        row["sourceTasks"],
                        row["tasks"],
                        row["together"],
                        triggers
                    ),
                );
                let outcome = |pass: &V, fail: &V| {
                    if pass.is_null() {
                        tr("缺少终验凭据").to_owned()
                    } else {
                        msg!("通过 {pass}，未通过 {fail}", pass, fail)
                    }
                };
                muted(
                    ui,
                    msg!(
                        "任务终验 · 当前{} · 候选{}",
                        outcome(&row["sourcePass"], &row["sourceFail"]),
                        outcome(&row["pass"], &row["fail"])
                    ),
                );
                if !list(&row["examples"]).is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        muted(ui, tr("回放示例"));
                        for ex in list(&row["examples"]) {
                            let result = if ex["result"] == "pass" {
                                tr("通过")
                            } else {
                                tr("未通过")
                            };
                            let attachment = match text(&ex["role"]) {
                                "both" => tr("共同"),
                                "source" => tr("仅当前"),
                                _ => tr("仅候选"),
                            };
                            if ui
                                .link(format!("{attachment} · {result}"))
                                .on_hover_text(text(&ex["evidence"]))
                                .clicked()
                            {
                                replay = Some((
                                    text(&ex["sid"]).to_owned(),
                                    text(&ex["skill"]).to_owned(),
                                    ex["event"].as_u64().unwrap_or(0) as usize,
                                ));
                            }
                        }
                    });
                }
                let advice = if row["together"] != 0 {
                    tr("共同出现可能表示协作，先核对依赖与分工。")
                } else if list(&row["examples"]).iter().any(|e| e["result"] == "fail") {
                    tr("先回放未通过的任务，核对是否需拆分触发条件。")
                } else if !list(&row["triggers"]).is_empty()
                    && !row["pass"].is_null()
                    && !row["sourcePass"].is_null()
                {
                    tr("两者都曾单独出现在通过的任务中。核对依赖后，可比较是否有重复入口。")
                } else {
                    tr("目前证据不足以判断可否互相替代，建议分别保留。")
                };
                muted(ui, advice);
                let check = state.dependencies.entry(id.to_owned()).or_default();
                if matches!(check, dialogs::Check::Idle) {
                    if outline(ui, tr("核对两份包内依赖"))
                        && let Some(peer) = ds.skills.iter().find(|s| s["id"] == id)
                    {
                        let (db, current, peer) = (self.db.clone(), current.clone(), peer.clone());
                        check.start(move || dependency_lines(&db, &current, &peer));
                        ui.ctx().request_repaint();
                    }
                } else {
                    match check.poll(ui.ctx()) {
                        None => muted(ui, tr("正在核对两份来源的文件和入口引用…")),
                        Some(Err(e)) => {
                            ui.colored_label(pal().warn, msg!("暂无法核对依赖 · {e}", e));
                            if link(ui, tr("重试")) {
                                *check = Default::default();
                            }
                        }
                        Some(Ok(lines)) => {
                            for line in lines {
                                ui.label(line);
                            }
                            muted(ui, tr("仅核对两份入口中的直接引用，脚本运行时依赖需另查。"));
                        }
                    }
                }
            });
        }
        section(ui);
        muted(ui, tr("仅提供核对建议，不会自动合并、拆分或修改任何技能。"));
        if let Some((sid, slug, event)) = replay {
            self.session(&sid, &slug);
            self.replay.focus_index(&sid, event);
            return true;
        }
        if let Some(id) = open_peer
            && let Some(peer) = ds.skills.iter().find(|s| s["id"] == id)
        {
            self.library_section("all");
            self.pick_source(peer, true, 0);
            return true;
        }
        false
    }
}
