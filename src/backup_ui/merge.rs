//! Review only immutable metadata. Choosing a side can also mean omitting
//! a deleted file; the entry file must always remain present.
use super::*;

pub(super) fn preview(repo: &str, plan: &Value, row: &Value) -> Value {
    json!({"repo":repo,"id":row["id"],"expectedHead":plan["head"],"local":row["local"],"remote":row["remote"]})
}

pub(super) struct Review {
    info: Value,
    choices: BTreeMap<String, &'static str>,
    order: Vec<usize>,
    different: usize,
    pending: usize,
    omitted: usize,
    page: usize,
    show_same: bool,
}

impl Review {
    pub(super) fn new(info: Value) -> Self {
        let rows = list(&info["files"]);
        let mut order = (0..rows.len()).collect::<Vec<_>>();
        order.sort_by_key(|&i| match field(&rows[i], "state") {
            "conflict" => 0,
            "same" => 2,
            _ => 1,
        });
        let different = rows.iter().filter(|r| r["state"] != "same").count();
        let mut review = Self {
            info,
            order,
            different,
            pending: 0,
            omitted: 0,
            choices: BTreeMap::new(),
            page: 0,
            show_same: different == 0,
        };
        review.recount();
        review
    }

    fn enabled(&self) -> bool {
        !field(&self.info, "token").is_empty()
            && !field(&self.info, "baseOid").is_empty()
            && self.info["complete"] == true
            && !self.order.is_empty()
    }

    fn side<'a>(&'a self, row: &'a Value) -> &'a str {
        match self.choices.get(field(row, "path")) {
            Some(side) => side,
            None => field(row, "default"),
        }
    }

    // The preview is immutable. Only recount when a side changes, never
    // traverse the entire package for each frame of a single page.
    fn recount(&mut self) {
        let (mut pending, mut omitted) = (0, 0);
        for row in list(&self.info["files"]) {
            let side = self.side(row);
            if !matches!(side, "local" | "remote")
                || (row["path"] == "SKILL.md" && row[side].is_null())
            {
                pending += 1;
            } else if row[side].is_null() {
                omitted += 1;
            }
        }
        self.pending = pending;
        self.omitted = omitted;
    }

    fn choose(&mut self, i: usize, side: &'static str) {
        let row = &self.info["files"][i];
        let path = field(row, "path");
        if !self.enabled()
            || !matches!(side, "local" | "remote")
            || (path == "SKILL.md" && row[side].is_null())
        {
            return;
        }
        if row["default"] == side {
            self.choices.remove(path);
        } else {
            self.choices.insert(path.to_owned(), side);
        }
        self.recount();
    }

    fn draft(&self, repo: &str) -> Option<Value> {
        (self.enabled() && self.pending == 0).then(|| {
            json!({
                "repo":repo,"token":self.info["token"],"confirm":true,"choices":self.choices
            })
        })
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        repo: &str,
        request: &mut Option<(&'static str, Value)>,
    ) -> bool {
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.label(title(ui, tr("逐文件合并"), 18.));
            ui.strong(field(&self.info, "slug"));
            close = ui.button(tr("返回同步预览")).clicked();
        });
        hint(
            ui,
            tr("只另存一份本机草稿。原安装和仓库不变，不会执行脚本。"),
        );
        if field(&self.info, "baseOid").is_empty() {
            ui.colored_label(pal().warn, tr("无法核实共同版本，仅可查看两份差异"));
        } else {
            ui.label(msg!(
                "共同版本 {} · 当前仓库 {}",
                short(&self.info["baseOid"]),
                short(&self.info["head"])
            ));
            if self.info["complete"] != true {
                ui.colored_label(pal().warn, tr("文件缺失或受限，请核对后再合并"));
            }
        }
        if self.info["permissionsKnown"] != true {
            hint(ui, tr("本机执行权限无法比较，请在目标系统核对。"));
        }
        let editable = self.enabled();
        if editable {
            let count = self.pending;
            if count > 0 {
                ui.colored_label(pal().warn, msg!("还有 {} 个文件需要选择。", count));
            }
            hint(
                ui,
                tr("已选中单边改动。两边改动不同时，请逐个选择。预览有效期为 10 分钟。"),
            );
        }
        if self.different < self.order.len()
            && ui
                .checkbox(&mut self.show_same, tr("显示未改动的文件"))
                .changed()
        {
            self.page = 0;
        }
        let n = if self.show_same {
            self.order.len()
        } else {
            self.different
        };
        for at in move_plan::page_range(ui, n, &mut self.page) {
            let i = self.order[at];
            let row = &self.info["files"][i];
            let choice = ui
                .push_id(i, |ui| {
                    file(
                        ui,
                        row,
                        self.side(row),
                        editable,
                        self.info["permissionsKnown"] == true,
                    )
                })
                .inner;
            if let Some(side) = choice {
                self.choose(i, side);
            }
        }
        if editable {
            ui.separator();
            let missing = self.omitted;
            if missing > 0 {
                ui.colored_label(pal().warn, msg!("新草稿将不含 {} 个文件。", missing));
            }
            if ui
                .add_enabled(self.pending == 0, egui::Button::new(tr("确认另存合并草稿")))
                .clicked()
                && let Some(body) = self.draft(repo)
            {
                *request = Some(("mergeDraft", body));
            }
        }
        close
    }
}

fn file(
    ui: &mut egui::Ui,
    row: &Value,
    chosen: &str,
    editable: bool,
    permissions: bool,
) -> Option<&'static str> {
    ui.separator();
    ui.strong(field(row, "path"));
    let state = field(row, "state");
    let label = match state {
        "conflict" => tr("两端改动不同"),
        "same" => tr("未改动"),
        "both" => tr("两端改动一致"),
        "local" => tr("只有本机改动"),
        "remote" => tr("只有仓库改动"),
        _ => tr("共同版本未知"),
    };
    if state == "conflict" && chosen.is_empty() {
        ui.colored_label(pal().warn, label);
    } else {
        ui.label(label);
    }
    let mut choice = None;
    for (key, label) in [
        ("base", tr("共同版本")),
        ("local", tr("本机")),
        ("remote", tr("仓库")),
    ] {
        if key == "base" && state == "unknown" {
            continue;
        }
        let item = &row[key];
        let missing = item.is_null();
        let suffix = if missing {
            tr("无此文件")
        } else if key == "local" && !permissions {
            tr("执行权限未知")
        } else if item["executable"] == true {
            tr("可执行")
        } else {
            tr("普通文件")
        };
        let text = if missing {
            format!("{label} · {suffix}")
        } else {
            format!("{label} · {} · {suffix}", short(&item["hash"]))
        };
        let select = editable && key != "base" && !matches!(state, "same" | "both");
        let response = if select {
            let text = if missing {
                msg!("{} · 不保留此文件", label)
            } else {
                text
            };
            ui.add_enabled(
                !(missing && row["path"] == "SKILL.md"),
                egui::RadioButton::new(chosen == key, text),
            )
        } else {
            ui.weak(text)
        };
        if select && response.clicked() {
            choice = Some(key);
        }
        if !missing {
            response.on_hover_text(field(item, "hash"));
        }
    }
    choice
}

#[cfg(test)]
mod tests;
