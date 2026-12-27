//! Reporting a manual repair only saves its old location. A separate action
//! verifies that exact location before the issue can be marked resolved.
use super::*;
use myskills::recovery::recheck;

pub(super) fn actionable(item: &V) -> bool {
    item["historical"] != true && !matches!(text(&item["check"]["after"]), "changed" | "occupied")
}

pub(super) fn can_run(item: &V) -> bool {
    (actionable(item) || (item["state"] == "saved" && item["historical"] != true))
        && matches!(text(&item["check"]["state"]), "pending" | "unresolved")
}

fn state(item: &V) -> &'static str {
    match text(&item["check"]["state"]) {
        "resolved" if actionable(item) => tr("已解决"),
        "pending" if actionable(item) => tr("待复查"),
        _ => tr("仍需处理"),
    }
}

pub(super) fn status(ui: &mut Ui, item: &V) {
    let color = if item["check"]["state"] == "resolved" && actionable(item) {
        pal().accent
    } else {
        pal().warn
    };
    ui.colored_label(color, state(item));
}

fn before(item: &V) -> &str {
    if let Some(kind) = item["kind"].as_u64().filter(|n| *n <= 2) {
        tr(NAMES[kind as usize])
    } else if item["broken"] == true {
        tr("断链")
    } else if item["redundant"] == true {
        tr("相同副本")
    } else {
        tr(text(&item["action"]))
    }
}

fn after(item: &V) -> &'static str {
    match text(&item["check"]["after"]) {
        "missing" => tr("原位置已空"),
        "repaired" => tr("链接已修复"),
        "broken" => tr("链接仍失效"),
        "unchanged" => tr("与处理前相同"),
        "occupied" => tr("原位置已占用"),
        "changed" => tr("原位置已变化"),
        _ => tr("待复查"),
    }
}

pub(super) struct Picker {
    kind: usize,
    choices: Vec<(usize, usize)>,
    selected: Option<(usize, usize)>,
}

impl Picker {
    pub(super) fn show(&mut self, ui: &mut Ui, db: &Store, ds: &Dataset) -> (bool, bool) {
        heading(ui, tr("选择原位置"), 19.);
        muted(ui, tr("只登记所选位置，不移动文件。"));
        ScrollArea::vertical()
            .id_salt("repair-location")
            .max_height(ui.ctx().screen_rect().height() * 0.48)
            .show(ui, |ui| {
                for &(i, j) in &self.choices {
                    let skill = &ds.skills[i];
                    let loc = &skill["locations"][j];
                    let path = display_path(db, text(&loc["path"]));
                    let agent = tr(text(&loc["agent"]));
                    ui.radio_value(
                        &mut self.selected,
                        Some((i, j)),
                        format!("{agent}  ·  {}\n{path}", text(&skill["slug"])),
                    );
                }
            });
        ui.horizontal_wrapped(|ui| {
            let cancel = link(ui, tr("取消"));
            let save = ui
                .add_enabled_ui(self.selected.is_some(), |ui| {
                    primary(ui, tr("标记为待复查"))
                })
                .inner;
            (save, cancel)
        })
        .inner
    }
}

impl App {
    pub(super) fn choose_original(&mut self, kind: usize, group: &[usize], exact: Option<usize>) {
        let mut choices = vec![];
        for &index in group {
            for (position, loc) in list(&self.data.skills[index]["locations"])
                .iter()
                .enumerate()
            {
                if exact.is_none_or(|j| j == position)
                    && (loc["broken"] == true) == (kind == 0)
                    && loc["blocked"] != true
                    && recheck::supported(&self.db, loc)
                {
                    choices.push((index, position));
                }
            }
        }
        let selected = if choices.len() == 1 {
            choices.first().copied()
        } else {
            None
        };
        if choices.is_empty() {
            self.note(tr("未找到安装位置"));
            return;
        }
        let picker = Picker {
            kind,
            choices,
            selected,
        };
        if selected.is_some() {
            self.register_original(picker);
        } else {
            self.cleanup.modal = Some(Overlay::Register(picker));
        }
    }

    pub(super) fn register_original(&mut self, picker: Picker) {
        let Some((index, position)) = picker.selected else {
            return;
        };
        let ds = self.data.clone();
        let path = &ds.skills[index]["locations"][position]["path"];
        let known = self.cleanup.reviews.iter().any(|item| {
            item["path"] == *path
                && item["manual"] == true
                && item["kind"] == picker.kind
                && actionable(item)
                && item["check"]["state"] != "resolved"
        });
        self.cleanup.results = None;
        self.show_cleanup(5);
        if known {
            return;
        }
        self.task(tr("标记为待复查"), move |db, _| {
            recheck::remember(&db, &ds, index, position, picker.kind)?;
            Ok(tr("待复查").into())
        });
    }

    pub(super) fn run_recheck(&mut self, item: V) {
        if !can_run(&item) {
            return;
        }
        self.task(tr("复查原位置"), move |db, progress| {
            let result = recheck::run(&db, &item, &progress)?;
            Ok(state(&result).to_owned())
        });
    }

    pub(super) fn recheck_rows(&mut self, ui: &mut Ui) {
        if self.cleanup.reviews.is_empty() {
            if self.task.is_some() {
                ui.spinner();
            } else {
                muted(ui, tr("暂无复查记录"));
            }
            return;
        }
        if manage_search(ui, &mut self.cleanup.query) {
            self.cleanup.page = 0;
        }
        let query = self.cleanup.query.trim().to_lowercase();
        let rows = self
            .cleanup
            .reviews
            .iter()
            .filter(|r| {
                query.is_empty()
                    || [
                        text(&r["agent"]),
                        text(&r["slug"]),
                        text(&r["path"]),
                        state(r),
                        before(r),
                        after(r),
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&query))
            })
            .collect::<Vec<_>>();
        if rows.is_empty() {
            muted(ui, tr("没有匹配的建议"));
            return;
        }
        self.cleanup.page = self.cleanup.page.min((rows.len() - 1) / 12);
        let start = self.cleanup.page * 12;
        let mut check = None;
        let mut scan = false;
        ScrollArea::vertical()
            .id_salt(("recheck-rows", start, &query))
            .auto_shrink([false; 2])
            .max_height((ui.available_height() - 42.).max(72.))
            .show(ui, |ui| {
                for item in rows.iter().skip(start).take(12).copied() {
                    ui.push_id(text(&item["op"]), |ui| {
                        ui.horizontal_wrapped(|ui| {
                            status(ui, item);
                            if can_run(item)
                                && ui
                                    .add_enabled_ui(self.task.is_none(), |ui| {
                                        outline(ui, tr("复查原位置"))
                                    })
                                    .inner
                            {
                                check = Some(item.clone());
                            }
                            ui.add(Label::new(em(text(&item["slug"]), 15.)).wrap());
                            muted(ui, tr(text(&item["agent"])));
                        });
                        let path = display_path(&self.db, text(&item["path"]));
                        ui.add(Label::new(path).wrap().selectable(true));
                        muted(
                            ui,
                            format!(
                                "{}  ·  {}  ·  {}",
                                tr("复查前"),
                                before(item),
                                shown(&item["time"])
                            ),
                        );
                        if item["check"]["at"].is_number() {
                            muted(
                                ui,
                                format!(
                                    "{}  ·  {}  ·  {}",
                                    tr("复查后"),
                                    after(item),
                                    shown(&item["check"]["at"])
                                ),
                            );
                        }
                        if !actionable(item) && item["historical"] != true {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(pal().warn, tr("安装位置已变化，请重新扫描"));
                                scan |= ui
                                    .add_enabled_ui(self.task.is_none(), |ui| {
                                        link(ui, tr("重新扫描"))
                                    })
                                    .inner;
                            });
                        }
                        ui.separator();
                    });
                }
            });
        manage_pages(ui, &mut self.cleanup.page, rows.len());
        if let Some(item) = check {
            self.run_recheck(item);
        } else if scan {
            self.scan();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_or_occupied_paths_cannot_be_operated_on_from_old_receipts() {
        for after in ["changed", "occupied"] {
            let item = json!({"check":{"state":"unresolved","after":after}});
            assert!(!can_run(&item));
            assert!(!actionable(&item));
        }
        assert!(!actionable(&json!({"historical":true})));
        assert!(actionable(&json!({"op":"legacy"})));
        assert!(!can_run(&json!({"op":"legacy"})));
    }
}
