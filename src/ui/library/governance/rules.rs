use super::*;
use myskills::i18n::{msg, tr};
use std::collections::BTreeSet;

fn labels(v: &V) -> String {
    let mut group = text(&v["group"]).to_owned();
    if group.is_empty() {
        group = organize::UNCATEGORIZED.into();
    }
    if !list(&v["tags"]).is_empty() {
        group.push_str(" · ");
        group.push_str(&strings(&v["tags"]));
    }
    group
}

fn preview_rows(ui: &mut Ui, rows: &[V], top: f32) {
    let available = ui.ctx().screen_rect().height() * 0.69 - (ui.cursor().min.y - top) - 52.;

    ScrollArea::vertical()
        .id_salt("rule-rows")
        .max_height(available.clamp(60., 240.))
        .auto_shrink([false, true])
        .show_rows(ui, 56., rows.len(), |ui, range| {
            for i in range {
                let row = &rows[i];
                let title = format!(
                    "{}   ·   {}   ·   {}",
                    text(&row["slug"]),
                    strings(&row["sources"]),
                    short(&row["version"])
                );
                let diff = format!("{}  →  {}", labels(&row["before"]), labels(&row["after"]));
                let (r, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 56.), Sense::hover());
                let p = ui.painter();
                p.rect_filled(r, 7, pal().soft);
                draw_text(
                    p,
                    r.left_top() + vec2(10., 14.),
                    r.width() - 20.,
                    &title,
                    FontId::new(14., medium()),
                    pal().text,
                );
                draw_text(
                    p,
                    r.left_top() + vec2(10., 37.),
                    r.width() - 20.,
                    &diff,
                    FontId::proportional(13.),
                    pal().accent,
                );
                response.on_hover_text(msg!(
                    "{title}\n{diff}\n来源编号 {}",
                    title,
                    diff,
                    text(&row["id"])
                ));
            }
        });
}

impl App {
    pub(in crate::ui) fn start_rules(&mut self) {
        self.lib.governance = State {
            present: self.org.summary.tags.iter().cloned().collect(),
            ..Default::default()
        };
        self.open(Dialog::Organize(Panel::Rules));
    }
    pub(in crate::ui::library) fn start_tags(&mut self, ids: Vec<String>) {
        if ids.is_empty() {
            return;
        }
        let selected = ids.iter().map(String::as_str).collect::<HashSet<_>>();
        let present = self
            .data
            .skills
            .iter()
            .filter(|s| selected.contains(text(&s["id"])))
            .flat_map(|s| list(&s["tags"]))
            .map(|v| text(v).to_owned())
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        self.lib.governance = State {
            rule: Rule {
                ids,
                ..Default::default()
            },
            present,
            ..Default::default()
        };
        self.open(Dialog::Organize(Panel::Tags));
    }

    pub(in crate::ui) fn rule_dialog(&mut self, ui: &mut Ui, tags: bool) -> bool {
        let top = ui.cursor().min.y;
        let state = &mut self.lib.governance;
        let rule = &mut state.rule;
        // A selection may contain thousands of source ids. Compare only the
        // editable predicates when invalidating an existing preview.
        let mut changed = false;
        if tags {
            heading(ui, &msg!("编辑标签 · {} 份来源", rule.ids.len()), 20.);
            muted(
                ui,
                tr("保留主分类和未勾选的标签。标签只存放在本机，不修改技能文件。"),
            );
        } else {
            heading(ui, tr("整理规则"), 20.);
            muted(
                ui,
                tr("在已盘点、未归档的来源中同时匹配下列条件。只有确认时才会应用一次。"),
            );
            changed |= ui
                .add(
                    TextEdit::singleline(&mut rule.contains)
                        .hint_text(tr("名称、别名或说明中包含…"))
                        .desired_width(f32::INFINITY),
                )
                .changed();
            let previous = (rule.agent.clone(), rule.scope.clone());
            ui.horizontal_wrapped(|ui| {
                selector(
                    ui,
                    "rule-agent",
                    &mut rule.agent,
                    tr("全部 Agent"),
                    self.agents.clone(),
                );
                selector(
                    ui,
                    "rule-scope",
                    &mut rule.scope,
                    tr("全部来源"),
                    self.org.summary.scopes.iter().cloned(),
                );
                changed |= ui.checkbox(&mut rule.ungrouped, tr("仅未分类")).changed();
            });
            changed |= previous.0 != rule.agent || previous.1 != rule.scope;
            ui.horizontal_wrapped(|ui| {
                let mut move_group = rule.category.is_some();
                if ui.checkbox(&mut move_group, tr("设置主分类")).changed() {
                    rule.category = move_group.then(String::new);
                    changed = true;
                }
                if let Some(name) = &mut rule.category {
                    changed |= ui
                        .add(
                            TextEdit::singleline(name)
                                .desired_width(204.)
                                .hint_text(tr("新分类名，留空移到未分类")),
                        )
                        .changed();
                    bounded_combo(ui, "rule-category", tr("已有分类"), 130., |ui| {
                        for label in self.data.categories.values() {
                            changed |= ui.selectable_value(name, label.clone(), label).changed();
                        }
                    });
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("添加标签"));
            changed |= ui
                .add(
                    TextEdit::singleline(&mut state.add)
                        .desired_width(294.)
                        .hint_text(tr("用逗号分隔，如 设计、待复核")),
                )
                .changed();
            if !self.org.summary.tags.is_empty() {
                bounded_combo(ui, "add-existing", tr("已有标签"), 144., |ui| {
                    for label in &self.org.summary.tags {
                        if ui.selectable_label(false, label).clicked() {
                            if !state.add.is_empty() {
                                state.add.push('，');
                            }
                            state.add.push_str(label);
                            changed = true;
                        }
                    }
                });
            }
        });
        if !state.present.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.label(tr("移除标签"));
                let hint = if rule.remove.is_empty() {
                    tr("选择要移除的标签").to_owned()
                } else {
                    msg!("已选 {} 个", rule.remove.len())
                };
                bounded_combo(ui, "remove-existing", &hint, 176., |ui| {
                    for tag in &state.present {
                        let mut checked = rule.remove.contains(tag);
                        if ui.checkbox(&mut checked, tag).changed() {
                            if checked {
                                rule.remove.push(tag.clone())
                            } else {
                                rule.remove.retain(|s| s != tag);
                            }
                            changed = true;
                        }
                    }
                });
                let details = if rule.remove.is_empty() {
                    msg!("已有 · {}", state.present.join("、"))
                } else {
                    msg!("将移除 · {}", rule.remove.join("、"))
                };
                ui.label(
                    RichText::new(truncate(&details, 26))
                        .small()
                        .color(pal().muted),
                )
                .on_hover_text(details);
            });
        }
        if changed {
            state.preview = None;
            self.notice = None;
        }
        ui.add_space(4.);
        if state.preview.is_none() {
            if primary(ui, tr("预览更改")) {
                rule.add = state
                    .add
                    .split([',', '，', '、'])
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
                    .collect();
                match self.db.preview_rule(rule) {
                    Ok(p) => {
                        state.preview = Some(p);
                        self.notice = None;
                    }
                    Err(e) => self.note(e.to_string()),
                }
            }
            return false;
        }
        let preview = state.preview.as_ref().unwrap();
        let n = preview.rows().len();
        if n == 0 {
            muted(ui, tr("没有需要更改的来源，请调整条件或标签。"));
            return false;
        }
        ui.horizontal_wrapped(|ui| {
            sub(ui, &msg!("将更改 {n} 份来源", n));
            muted(ui, tr("悬停查看完整内容 · 应用后可撤销"));
        });
        preview_rows(ui, preview.rows(), top);
        if primary(ui, &msg!("确认应用到 {n} 份来源", n)) {
            let result = self.db.apply_rule(preview);
            state.preview = None;
            match result {
                Ok(undo) => {
                    self.accept_labels(undo, &msg!("已更新 {n} 份来源的分类或标签", n));
                    self.lib.clear_selection();
                    self.reveal = true;
                    return true;
                }
                Err(e) => self.note(e.to_string()),
            }
        }
        false
    }
}
