//! Recovery always goes through an explicit inspection. An older key may be
//! accepted as a standalone draft name, never as evidence of installation.
use super::*;
use crate::i18n::{msg, tr};

fn labels(package: &Value) -> String {
    let mut names = Vec::new();
    if !field(package, "group").is_empty() {
        names.push(msg!("分类 {}", field(package, "group")));
    }
    let tags = list(&package["tags"])
        .iter()
        .filter_map(Value::as_str)
        .collect::<Vec<_>>();
    if !tags.is_empty() {
        names.push(msg!("标签 {}", tags.join("、")));
    }
    names.join("　")
}
pub(super) fn summary(package: &Value, key: &str) -> String {
    let slug = field(package, "slug");
    if package["legacy"] == true {
        msg!("{key} · 旧清单，原名待确认", key)
    } else if slug.is_empty() {
        key.to_owned()
    } else {
        format!("{slug} · {}", short(&package["portableId"]))
    }
}
#[derive(Default)]
pub(super) struct Review {
    info: Value,
    mapping: BTreeMap<String, String>,
    metadata: bool,
}
impl Review {
    pub(super) fn new(info: Value) -> Self {
        Self {
            info,
            ..Default::default()
        }
    }
    pub(super) fn active(&self) -> bool {
        !self.info.is_null()
    }
    pub(super) fn show(
        &mut self,
        ui: &mut egui::Ui,
        repo: &str,
        request: &mut Option<(&'static str, Value)>,
        inspector: &mut targets::Inspector,
    ) {
        let rows = list(&self.info["rows"]);
        ui.label(title(ui, tr("确认取回到独立草稿"), 18.));
        hint(
            ui,
            &msg!(
                "提交 {} · {} 项 · {}。重名版本各存一份，不覆盖已安装技能，也不执行脚本。",
                short(&self.info["oid"]),
                rows.len(),
                coverage_summary(&self.info["coverage"])
            ),
        );
        let mut has_labels = false;
        let mut ready = !rows.is_empty();
        for row in rows {
            let key = field(row, "key");
            ui.push_id(key, |ui| {
                ui.separator();
                ui.strong(summary(row, key));
                show_coverage(ui, tr("恢复范围"), &row["coverage"]);
                if row["legacy"] == true {
                    ui.colored_label(
                        pal().warn,
                        tr("旧清单没有原始目录名。核对后填写，或用旧标识另存一份。"),
                    );
                    let target = self.mapping.entry(key.to_string()).or_default();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(tr("草稿目录名"));
                        ui.add(
                            egui::TextEdit::singleline(target)
                                .desired_width(190.)
                                .hint_text(tr("输入单个安全目录名")),
                        );
                        if ui.button(tr("沿用旧标识")).clicked() {
                            *target = key.to_owned();
                        }
                    });
                    if !repository::valid_draft_name(target) {
                        ready = false;
                        if !target.is_empty() {
                            ui.colored_label(pal().bad, tr("请去掉路径、保留字符或敏感信息。"));
                        }
                    }
                }
                let label = labels(row);
                if !label.is_empty() {
                    has_labels = true;
                    hint(ui, &label);
                }
                let exec = list(&row["executable"]);
                let deps = list(&row["dependencies"]);
                ui.collapsing(
                    msg!(
                        "查看入口与 {} 个随包文件 · 可执行 {} 项 · 摘要 {}",
                        deps.len(),
                        exec.len(),
                        short(&row["digest"])
                    ),
                    |ui| {
                        ui.label(msg!("整包 SHA-256　{}", field(row, "digest")));
                        if let Some(files) = row["files"].as_object() {
                            for (path, file) in files {
                                ui.label(format!(
                                    "{}  ·  {}  ·  {path}",
                                    short(&file[1]),
                                    if file[0] == "100755" {
                                        tr("可执行")
                                    } else {
                                        tr("普通文件")
                                    }
                                ))
                                .on_hover_text(file[1].as_str().unwrap_or_default());
                            }
                        }
                    },
                );
                if cfg!(windows) && !exec.is_empty() {
                    hint(
                        ui,
                        tr("Windows 无法直接保存 Unix 执行位。请在目标系统核对脚本权限。"),
                    );
                }
            });
        }
        ui.separator();
        let proposal = inspector.show(ui, rows, Some(&self.mapping));
        debug_assert!(proposal.is_none(), "draft retrieval cannot deploy");
        if has_labels {
            ui.checkbox(&mut self.metadata, tr("同时给新草稿写入以上分类和标签"));
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled_ui(ready, |ui| button(ui, tr("确认取回独立草稿")))
                .inner
            {
                *request = Some((
                    "restore",
                    json!({"repo":repo,"token":self.info["token"],"confirm":true,
                    "mapping":self.mapping,"metadata":self.metadata}),
                ));
            }
            if ui.button(tr("返回")).clicked() {
                inspector.clear();
                *self = Self::default();
            }
        });
    }
}

pub(super) fn differences(ui: &mut egui::Ui, row: &Value) {
    let local = &row["package"];
    let remote = &row["remotePackage"];
    if !local.is_null() {
        let labels = labels(local);
        if !labels.is_empty() {
            hint(ui, &msg!("上传后 · {labels}", labels));
        }
    }
    if !remote.is_null() {
        if remote["slug"] != local["slug"] || remote["legacy"] == true {
            hint(ui, &msg!("远端 · {}", summary(remote, field(row, "key"))));
        }
        if labels(remote) != labels(local) {
            let label = labels(remote);
            hint(
                ui,
                &msg!(
                    "当前仓库 · {}",
                    if label.is_empty() {
                        tr("没有分类或标签")
                    } else {
                        &label
                    }
                ),
            );
        }
    }
    let diffs = list(&row["differences"]);
    if diffs.is_empty() || remote.is_null() {
        return;
    }
    ui.collapsing(msg!("两端文件差异 · {} 项", diffs.len()), |ui| {
        hint(
            ui,
            tr("按本机相对仓库的变化显示。展开文件可核对两端权限、摘要和首处差异。"),
        );
        for d in diffs {
            let kind = match field(d, "kind") {
                "added" => tr("仅本机"),
                "removed" => tr("仅仓库"),
                "chmod" => tr("执行位变化"),
                _ if d["permissionChanged"] == true => tr("内容和执行位变化"),
                _ => tr("内容变化"),
            };
            ui.collapsing(format!("{kind}　{}", field(d, "path")), |ui| {
                for (label, side) in [(tr("本机"), "local"), (tr("仓库"), "remote")] {
                    let hash = &d[format!("{side}Hash")];
                    let mode = match d[format!("{side}Executable")].as_bool() {
                        Some(true) => tr("可执行"),
                        Some(false) => tr("普通文件"),
                        None => tr("缺失"),
                    };
                    ui.label(format!("{label} · {mode} · {}", short(hash)))
                        .on_hover_text(hash.as_str().unwrap_or_default());
                    if let Some(snippet) = d[format!("{side}Text")].as_str() {
                        ui.weak(msg!("从第 {} 行起的片段", d["line"]));
                        ui.monospace(if snippet.is_empty() {
                            tr("（文件结束）")
                        } else {
                            snippet
                        });
                    }
                }
            });
        }
    });
}

pub(super) fn choice(repo: &str, preview: &Value, selected: &Value, both: bool) -> Value {
    let rows = list(&preview["rows"]);
    let mut out = toggle_choice(repo, rows, selected);
    let mut keep = BTreeMap::new();
    let id = field(selected, "id");
    if both || selected["state"] == "已选保留两份" {
        out["preferLocal"].as_object_mut().unwrap().remove(id);
    }
    for row in rows {
        let keep_this = if row["id"] == selected["id"] {
            both && row["state"] != "已选保留两份"
        } else {
            row["state"] == "已选保留两份"
        };
        if keep_this {
            keep.insert(
                field(row, "id"),
                [field(row, "local"), field(row, "remote")],
            );
        }
    }
    out["keepBoth"] = json!(keep);
    out["expectedHead"] = preview["head"].clone();
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn keep_and_prefer_choices_do_not_replace_each_other_or_change_the_head() {
        let p = json!({"head":"old","rows":[{"id":"a","state":"已选本机版本","local":"a1","remote":"a2"},
            {"id":"b","state":"已选保留两份","local":"b1","remote":"b2"},
            {"id":"c","state":"双方差异","local":"c1","remote":"c2"}]});
        let fork = choice("repo", &p, &p["rows"][2], true);
        assert_eq!(fork["expectedHead"], "old");
        assert_eq!(fork["preferLocal"], json!({"a":["a1","a2"]}));
        assert_eq!(fork["keepBoth"], json!({"b":["b1","b2"],"c":["c1","c2"]}));
        let cancel = choice("repo", &p, &p["rows"][1], true);
        assert_eq!(cancel["keepBoth"], json!({}));
        assert_eq!(cancel["preferLocal"], fork["preferLocal"]);
    }
    #[test]
    fn draft_review_requires_a_legacy_name_and_defaults_to_no_metadata() {
        let ctx = egui::Context::default();
        let data = json!({"oid":"abc1234567","token":"preview","coverage":{"key":{"status":"unknown"}},
            "rows":[{"slug":"key","legacy":true,"key":"key","group":"工具","tags":["记录"],
            "coverage":{"status":"unknown"},"files":{"SKILL.md":["100644","abcdef12345"]}}]});
        for (width, dark) in [(660., false), (960., true)] {
            crate::palette::activate(dark);
            let mut state = Review::new(data.clone());
            let mut request = None;
            let out = ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        vec2(width, 660.),
                    )),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        state.show(ui, "id", &mut request, &mut targets::Inspector::default())
                    });
                },
            );
            let mut text = String::new();
            for shape in out.shapes {
                if let Shape::Text(t) = shape.shape {
                    assert!(
                        t.pos.x + t.galley.size().x <= width + 1.,
                        "overflow at {width}"
                    );
                    text.push_str(t.galley.text());
                }
            }
            assert!(
                text.contains("原名待确认")
                    && text.contains("沿用旧标识")
                    && text.contains("确认取回独立草稿"),
                "{text}"
            );
            assert!(!state.metadata && request.is_none() && state.mapping["key"].is_empty());
        }
    }
}
