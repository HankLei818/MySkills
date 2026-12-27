//! Roles are the author's intent for this particular comparison. A role
//! neither edits the frozen case nor substitutes for an observed outcome.
use super::*;
use crate::lab::cases::{self, Coverage};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct Grouping {
    pub(super) roles: BTreeMap<String, String>,
    pub(super) explore: bool,
    pub(super) creating: Option<&'static str>,
    cache: Option<Selection>,
}

struct Selection {
    ids: Vec<String>,
    roles: BTreeMap<String, String>,
    labels: Vec<String>,
    report: Coverage,
}

pub(super) fn duplicate(ui: &mut Ui, pool: &[V], editor: &Editor) {
    if let Some(i) = cases::duplicate(pool, text(&editor.base["uid"]), &editor.task, &editor.rule) {
        ui.colored_label(
            pal().warn,
            msg!("与「{}」的任务和验收条件相同。", text(&pool[i]["name"])),
        );
    }
}

impl Grouping {
    pub(super) fn from_plan(plan: &V) -> Self {
        let roles = list(&plan["cases"])
            .iter()
            .filter_map(|case| {
                let role = case["role"].as_str()?;
                matches!(role, "fix" | "guard")
                    .then(|| (text(&case["uid"]).to_owned(), role.to_owned()))
            })
            .collect::<BTreeMap<_, _>>();
        Self {
            explore: !plan.is_null() && lab::comparison(plan) == lab::VERSION && roles.is_empty(),
            roles,
            ..Default::default()
        }
    }

    pub(super) fn mode(&mut self, ui: &mut Ui, workflow: bool) {
        if !workflow {
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.explore, false, tr("验证改动"));
                ui.selectable_value(&mut self.explore, true, tr("探索实验"));
            });
        }
        if workflow || self.explore {
            caption(
                ui,
                tr("支持单题探索。只有一道题时，无法同时验证修复和保护效果。"),
            );
        }
    }

    pub(super) fn choice(&mut self, ui: &mut Ui, uid: &str) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(6., 3.);
            for (value, label) in [
                ("fix", tr("修复题")),
                ("guard", tr("保护题")),
                ("", tr("未分类")),
            ] {
                let active = self.roles.get(uid).map_or("", String::as_str) == value;
                if ui.selectable_label(active, label).clicked() {
                    if value.is_empty() {
                        self.roles.remove(uid);
                    } else {
                        self.roles.insert(uid.into(), value.into());
                    }
                }
            }
        });
    }

    // Up to forty selected cases, but the library itself can be much larger.
    // Do not normalize the text of every frozen case on each repaint.
    fn refresh(&mut self, pool: &[V], selected: &[String]) {
        if self
            .cache
            .as_ref()
            .is_some_and(|c| c.ids == selected && c.roles == self.roles)
        {
            return;
        }
        self.roles.retain(|id, _| selected.contains(id));
        let labels = selected
            .iter()
            .enumerate()
            .map(|(index, id)| {
                let name = pool
                    .iter()
                    .find(|c| c["uid"] == *id)
                    .map_or("—", |c| text(&c["name"]));
                format!("#{} {name}", index + 1)
            })
            .collect();
        self.cache = Some(Selection {
            ids: selected.to_vec(),
            roles: self.roles.clone(),
            labels,
            report: cases::coverage(pool, selected, &self.roles),
        });
    }

    pub(super) fn summary(&mut self, ui: &mut Ui, pool: &[V], selected: &[String]) -> bool {
        self.refresh(pool, selected);
        let snapshot = self.cache.as_ref().unwrap();
        let report = &snapshot.report;
        let mut add = None;
        ui.columns(2, |cols| {
            for (col, (role, count, title, hint, create)) in cols.iter_mut().zip([
                (
                    "fix",
                    report.fixes,
                    tr("修复题"),
                    tr("核对旧版未通过的场景。"),
                    tr("新建修复题"),
                ),
                (
                    "guard",
                    report.guards,
                    tr("保护题"),
                    tr("检查旧版通过的场景有没有退步。"),
                    tr("新建保护题"),
                ),
            ]) {
                col.spacing_mut().item_spacing = egui::vec2(9., 4.);
                col.horizontal_wrapped(|ui| {
                    ui.label(heading(ui, format!("{title}  {count}"), 15.));
                    if selected.len() < 40 && link(ui, create) {
                        add = Some(role);
                    }
                });
                caption(col, hint);
                let names = selected
                    .iter()
                    .enumerate()
                    .filter(|(i, id)| {
                        self.roles.get(*id).is_some_and(|value| value == role)
                            && !report.duplicates.iter().any(|(_, j)| j == i)
                    })
                    .map(|(i, _)| snapshot.labels[i].as_str())
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                if !names.is_empty() {
                    col.add(
                        egui::Label::new(RichText::new(&names).size(13.).color(pal().accent))
                            .truncate(),
                    )
                    .on_hover_text(names);
                }
            }
        });
        self.creating = add;
        if report.missing > 0 {
            ui.colored_label(pal().warn, tr("部分用例已失效，请重新选择。"));
        }
        if report.unassigned > 0 {
            ui.colored_label(pal().warn, msg!("还有 {} 道题未分类。", report.unassigned));
        }
        if !report.duplicates.is_empty() {
            egui::ScrollArea::vertical()
                .id_salt("duplicate-cases")
                .max_height(82.)
                .show(ui, |ui| {
                    for &(first, second) in &report.duplicates {
                        ui.colored_label(
                            pal().warn,
                            msg!(
                                "「{}」和「{}」的任务与验收条件相同。",
                                snapshot.labels[first],
                                snapshot.labels[second]
                            ),
                        );
                    }
                });
        }
        if report.fixes == 0 || report.guards == 0 {
            caption(ui, tr("修复题和保护题各需一题，内容不能重复。"));
        } else {
            caption(ui, tr("角色只表示测试目的，须按实际结果判断能否试用。"));
        }
        report.ready()
    }
}

impl LabUi {
    pub(super) fn adding_case(&self) -> bool {
        self.setup
            .as_ref()
            .is_some_and(|s| s.grouping.creating.is_some())
    }

    pub(super) fn finish_adding(&mut self, uid: Option<String>) {
        if let Some(plan) = self.setup.as_mut() {
            let role = plan.grouping.creating.take();
            if let (Some(role), Some(id)) = (role, uid) {
                plan.grouping.roles.insert(id.clone(), role.into());
                plan.cases.push(id);
            }
            plan.grouping.cache = None;
        }
        self.editor = None;
        self.approved = false;
        self.review.clear();
        self.message.clear();
        self.error.clear();
    }
}
