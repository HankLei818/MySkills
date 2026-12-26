use super::*;
use myskills::i18n::{msg, tr};

fn names(items: &V) -> String {
    list(items)
        .iter()
        .filter_map(V::as_str)
        .take(6)
        .collect::<Vec<_>>()
        .join("、")
}
fn metadata(ui: &mut Ui, d: &V) {
    let folder = if text(&d["path"]).is_empty() {
        tr("仓库根目录")
    } else {
        text(&d["path"])
    };
    ui.add(
        Label::new(format!(
            "{}　·　{}　·　{folder}",
            text(&d["url"]),
            text(&d["branch"])
        ))
        .wrap(),
    );
    ui.label(msg!(
        "提交 {}   ·   整包摘要 {}",
        short(&d["commit"]),
        short(&d["digest"])
    ))
    .on_hover_text(format!("{}\n{}", text(&d["commit"]), text(&d["digest"])));
    if !text(&d["description"]).is_empty() {
        ui.label(text(&d["description"]));
    }
    let updated = d["updated"]
        .as_i64()
        .and_then(|v| chrono::DateTime::from_timestamp(v, 0))
        .map(|t| t.format("%Y-%m-%d").to_string())
        .unwrap_or_else(|| tr("未知").into());
    muted(
        ui,
        msg!(
            "维护情况 · 分支最近提交 {updated}，此技能的维护频率与作者身份未核实。",
            updated
        ),
    );
    let license = &d["license"];
    let declared = text(&license["declared"]);
    let marker = text(&license["marker"]);
    let path = text(&license["path"]);
    let evidence = if !marker.is_empty() {
        msg!("{path} 含 {marker} 许可文字", path, marker)
    } else if !path.is_empty() {
        msg!("{path}，条款待核实", path)
    } else {
        tr("未找到许可文件").to_owned()
    };
    ui.label(msg!(
        "许可 · {evidence} · 技能声明 {}",
        evidence,
        if declared.is_empty() {
            tr("未知")
        } else {
            declared
        }
    ));
    if !text(&license["excerpt"]).is_empty() {
        ui.collapsing(tr("核对许可原文片段"), |ui| {
            ScrollArea::vertical()
                .id_salt("community-license")
                .max_height(130.)
                .show(ui, |ui| {
                    ui.add(
                        Label::new(text(&license["excerpt"]))
                            .wrap()
                            .selectable(true),
                    );
                });
        });
    }
    let matches = list(&d["overlap"]);
    if matches.is_empty() {
        muted(
            ui,
            tr("与本机重合 · 未发现同名或明显的描述重合，实际能力仍需验证。"),
        );
    } else {
        for m in matches {
            let why = if m["sameName"] == true {
                tr("同名").to_string()
            } else {
                msg!("共同词 {}", names(&m["terms"]))
            };
            ui.label(msg!("与本机重合 · {}　{why}", text(&m["slug"]), why));
        }
        muted(ui, tr("仅根据名称和说明比较，不能确认两者可互相替代。"));
    }
    let tools = text(&d["declaredTools"]);
    ui.label(msg!(
        "声明权限 · {}",
        if tools.is_empty() {
            tr("未知，未见明确的工具列表")
        } else {
            tools
        }
    ));
    let perms = names(&d["permissions"]);
    muted(
        ui,
        msg!(
            "静态线索 · {}",
            if perms.is_empty() {
                tr("未识别，实际权限未知")
            } else {
                &perms
            }
        ),
    );
    let deps = names(&d["dependencies"]);
    ui.label(msg!(
        "依赖声明 · {}",
        if deps.is_empty() {
            tr("未找到常见依赖清单，运行环境未知")
        } else {
            &deps
        }
    ));
    ui.label(msg!(
        "共 {} 个文件 · 脚本 {} 个 · 可执行 {} 个",
        list(&d["files"]).len(),
        list(&d["scripts"]).len(),
        list(&d["executable"]).len()
    ));
    if d["skipped"].as_u64().is_some_and(|n| n > 0) {
        muted(ui, msg!("不取回 {} 项 Git 或工作流配置。", d["skipped"]));
    }
    for line in list(&d["risks"]).iter().chain(list(&d["missing"])) {
        ui.colored_label(pal().warn, text(line));
    }
    muted(
        ui,
        tr("外部说明和脚本可能含不安全操作。以上为静态检查，未执行代码，无法保证安全。"),
    );
}

pub(super) fn show(ui: &mut Ui, plan: &Inspection, file: &mut String, excerpt: &mut String) {
    let d = plan.details();
    metadata(ui, d);
    ui.collapsing(tr("检视文件与权限"), |ui| {
        let old = file.clone();
        ComboBox::from_id_salt("community-file")
            .width((ui.available_width() - 12.).max(120.))
            .selected_text(truncate(file, 52))
            .show_ui(ui, |ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Truncate);
                for f in list(&d["files"]) {
                    let name = text(&f["path"]);
                    let label = if f["executable"] == true {
                        tr("可执行")
                    } else {
                        tr("普通文件")
                    };
                    ui.selectable_value(file, name.into(), format!("{label} · {name}"))
                        .on_hover_text(name);
                }
            });
        if *file != old {
            *excerpt = plan.excerpt(file).unwrap_or_default();
        }
        if let Some(entry) = list(&d["files"]).iter().find(|f| f["path"] == *file) {
            muted(
                ui,
                msg!(
                    "{} 字节 · 摘要 {} · 最多显示前 8000 字",
                    entry["bytes"],
                    short(&entry["hash"])
                ),
            );
        }
        ScrollArea::vertical()
            .id_salt(("community-file-text", &*file))
            .max_height(170.)
            .show(ui, |ui| {
                ui.add(
                    Label::new(RichText::new(excerpt.as_str()).monospace())
                        .wrap()
                        .selectable(true),
                );
            });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn community_review_wraps_provenance_and_unknowns_on_narrow_screens() {
        let ctx = Context::default();
        let data = json!({"url":format!("https://gitlab.com/{}/tools.git","a".repeat(98)),
            "branch":"main","path":"技能/草稿演示","commit":"a".repeat(40),"digest":"b".repeat(64),
            "description":"测试说明","license":{},"risks":["权限未核实"],"scripts":["run.sh"]});
        for (width, zoom, dark) in [(620., 1., false), (565., 1.25, true), (480., 1.5, false)] {
            myskills::palette::activate(dark);
            ctx.set_zoom_factor(zoom);
            let out = ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, 830.))),
                    ..Default::default()
                },
                |ctx| {
                    CentralPanel::default().show(ctx, |ui| metadata(ui, &data));
                },
            );
            let mut labels = String::new();
            for shape in out.shapes {
                if let Shape::Text(t) = shape.shape {
                    assert!(
                        t.pos.x + t.galley.size().x <= width + 2.,
                        "overflow at {width} for {}",
                        t.galley.text()
                    );
                    labels.push_str(t.galley.text());
                }
            }
            for expected in [
                "许可",
                "维护情况",
                "声明权限",
                "依赖声明",
                "与本机重合",
                "未知",
                "权限未核实",
            ] {
                assert!(labels.contains(expected), "missing {expected}: {labels}");
            }
        }
    }
}
