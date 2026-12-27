//! Read one explicitly chosen target on a worker. Retrieving a draft and
//! checking a destination grant no installation permission.
use super::*;
use crate::store::Store;

pub(super) struct Retrieved {
    pub(super) repo: String,
    pub(super) rows: Vec<Value>,
}

impl Retrieved {
    pub(super) fn new(repo: String, mut receipt: Value) -> Option<Self> {
        let Value::Array(rows) = receipt["items"].take() else {
            return None;
        };
        (!rows.is_empty()).then_some(Self { repo, rows })
    }
}

// A later retrieval can have exactly the same name and public key. A check
// belongs to its own receipt, even before the worker sends its reply.
const RECEIPT_FIELDS: [&str; 7] = [
    "id",
    "batch",
    "digest",
    "targetIdentity",
    "path",
    "missingScripts",
    "coverage",
];

#[derive(Default)]
pub(super) struct Inspector {
    receipt: Option<[Value; RECEIPT_FIELDS.len()]>,
    pub(super) store: Option<Store>,
    row: usize,
    agent: String,
    slug: String,
    reading: Option<move_plan::Reading>,
    result: Option<Result<Value, String>>,
}

impl Inspector {
    pub(super) fn bind(&mut self, store: &Store) -> bool {
        if self
            .store
            .as_ref()
            .is_some_and(|s| s.home == store.home && s.data == store.data)
        {
            return false;
        }
        *self = Self {
            store: Some(store.clone()),
            ..Self::default()
        };
        true
    }

    pub(super) fn clear(&mut self) {
        self.row = 0;
        self.slug.clear();
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.receipt = None;
        self.reading = None;
        self.result = None;
    }

    fn start(&mut self, row: &Value) {
        let Some(store) = self.store.clone() else {
            return;
        };
        self.receipt = Some(RECEIPT_FIELDS.map(|key| row[key].clone()));
        let (agent, slug, row) = (self.agent.clone(), self.slug.clone(), row.clone());
        self.result = None;
        self.reading = Some(move_plan::read(move || {
            repository::migration::targets(&store, &row, &agent, &slug)
        }));
    }

    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        rows: &[Value],
        mapping: Option<&BTreeMap<String, String>>,
    ) -> Option<MigrationAction> {
        if self.store.is_none() || rows.is_empty() {
            return None;
        }
        let retrieved = mapping.is_none();
        ui.strong(if retrieved {
            tr("核对草稿，部署需另行确认")
        } else {
            tr("部署前核对")
        });
        hint(ui, tr("选择一处安装位置，只检查同名占位、脚本和执行权限。"));
        let mut changed = false;
        if self.row >= rows.len() {
            self.clear();
        }
        if rows.len() > 1 {
            let label = |n: usize| format!("{}  ·  {}", n + 1, field(&rows[n], "key"));
            egui::ComboBox::from_id_salt("target-row")
                .width(ui.available_width().clamp(90., 300.))
                .selected_text(label(self.row))
                .show_ui(ui, |ui| {
                    for n in 0..rows.len() {
                        changed |= ui.selectable_value(&mut self.row, n, label(n)).changed();
                    }
                });
        }
        let row = &rows[self.row];
        let key = field(row, "key");
        let slug = if !retrieved && row["legacy"] == true {
            mapping.and_then(|m| m.get(key)).map_or("", String::as_str)
        } else {
            field(row, "slug")
        };
        let replaced = self
            .receipt
            .as_ref()
            .is_some_and(|saved| !saved.iter().eq(RECEIPT_FIELDS.iter().map(|&key| &row[key])));
        if changed || slug != self.slug || replaced {
            self.slug = slug.into();
            self.invalidate();
        }
        if !repository::valid_draft_name(slug) {
            hint(ui, tr("请确认每个旧版技能的安全目录名"));
            return None;
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong(slug);
            let selected = if self.agent.is_empty() {
                tr("选择目标客户端")
            } else {
                &self.agent
            };
            let mut changed = false;
            egui::ComboBox::from_id_salt("target-agent")
                .width(164.)
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for &(name, _) in crate::catalog::ROOTS {
                        if !matches!(name, "Dia" | "DeepSeek Harness")
                            && ui.selectable_label(self.agent == name, name).clicked()
                        {
                            self.agent = name.into();
                            changed = true;
                        }
                    }
                });
            if changed {
                self.invalidate();
            }
            if ui
                .add_enabled(
                    !self.agent.is_empty() && self.reading.is_none(),
                    egui::Button::new(tr("核对目标位置")),
                )
                .clicked()
            {
                self.start(row);
            }
        });
        if let Some(reply) = move_plan::poll(ui, &mut self.reading) {
            self.result = Some(reply);
        }
        let result = match self.result.as_ref()? {
            Err(e) => {
                ui.colored_label(pal().bad, tr(e));
                return None;
            }
            Ok(v) => v,
        };
        if result["key"] != row["key"]
            || result["slug"] != self.slug
            || result["agent"] != self.agent
        {
            self.invalidate();
            return None;
        }
        show_check(ui, result, retrieved);
        let draft_id = field(row, "id");
        if retrieved && can_preview(result, draft_id) && ui.button(tr("预览部署到此位置")).clicked()
        {
            self.invalidate();
            return Some(MigrationAction::Deploy {
                draft_ids: vec![draft_id.to_owned()],
                agent: self.agent.clone(),
            });
        }
        None
    }
}

fn can_preview(check: &Value, id: &str) -> bool {
    !id.is_empty()
        && check["state"] == "free"
        && check["occupied"] == false
        && check["draft"] == "verified"
        && check["scriptRisk"] == false
        && check["missingScripts"] == 0
}

fn show_check(ui: &mut egui::Ui, result: &Value, retrieved: bool) {
    let status = match field(result, "state") {
        "free" => tr("目标位置空闲"),
        "occupied" => tr("同名位置已占用，保留原有文件"),
        "blocked" => tr("该位置不可用，请检查链接和读取范围。"),
        _ => tr("未找到目标 Agent 目录，请检查安装与读取范围"),
    };
    ui.colored_label(
        if result["state"] == "free" {
            pal().accent
        } else {
            pal().warn
        },
        status,
    );
    if result["occupied"] == true {
        let label = |key| match field(result, key) {
            "same" => tr("相同"),
            "different" => tr("不同"),
            _ => tr("无法比较"),
        };
        ui.label(msg!(
            "文件内容 {} · 执行权限 {}",
            label("content"),
            label("permissions")
        ));
    }
    if result["missingScripts"].as_u64().unwrap_or(0) > 0 {
        ui.colored_label(
            pal().bad,
            msg!("缺少 {} 个引用脚本", result["missingScripts"]),
        );
    } else if result["scriptRisk"] == true {
        ui.colored_label(pal().warn, tr("备份排除了脚本，部署前需核对。"));
    }
    if result["executable"].as_u64().unwrap_or(0) > 0 {
        hint(
            ui,
            &msg!("Git 清单标记了 {} 个可执行文件。", result["executable"]),
        );
        if cfg!(windows) {
            hint(
                ui,
                tr("Windows 无法直接保存 Unix 执行位。请在目标系统核对脚本权限。"),
            );
        }
    }
    if retrieved {
        match field(result, "draft") {
            "verified" => {
                ui.label(tr("草稿内容与取回清单一致。"));
            }
            "changed" => {
                ui.colored_label(pal().bad, tr("草稿已变化，请重新取回并核对。"));
            }
            _ => {
                ui.colored_label(pal().warn, tr("无法确认草稿，请检查读取范围。"));
            }
        }
    }
}

#[cfg(test)]
mod tests;
