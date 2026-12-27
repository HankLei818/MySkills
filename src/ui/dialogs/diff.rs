use super::*;
use manage::{FileChange, FileSignature, PackageDiff};
use myskills::i18n::{msg, tr};

#[derive(Default)]
pub(super) struct Comparison {
    key: String,
    expanded: bool,
    reveal: bool,
    result: Check<PackageDiff>,
}

impl Comparison {
    pub(super) fn inline(&mut self, ui: &mut Ui, db: &Store, before: &V, after: &V) -> bool {
        let start = ui.next_widget_position();
        if link(
            ui,
            if self.expanded {
                tr("收起整包差异")
            } else {
                tr("比较整包差异")
            },
        ) {
            self.expanded = !self.expanded;
            self.reveal = self.expanded;
        }
        if self.expanded {
            if self.reveal && matches!(self.result, Check::Checked(_)) {
                // Only the completed result creates enough scroll range in short dialogs.
                ui.scroll_to_rect(
                    Rect::from_min_size(start, Vec2::splat(1.)),
                    Some(Align::Min),
                );
                self.reveal = false;
            }
            self.show(ui, db, before, after);
            if self.reveal && matches!(self.result, Check::Checked(_)) {
                ui.ctx().request_repaint();
            }
        } else if matches!(self.result, Check::Checking(_)) {
            self.result.poll(ui.ctx());
        }
        if !self.expanded && matches!(self.result, Check::Checked(Err(_))) {
            ui.colored_label(pal().warn, tr("整包核验未通过，请展开差异重新核对。"));
        }
        matches!(self.result, Check::Checked(Ok(_)))
            || (!self.expanded && matches!(self.result, Check::Idle))
    }

    pub(super) fn show(&mut self, ui: &mut Ui, db: &Store, before: &V, after: &V) {
        let key = format!(
            "{}:{}:{}:{}",
            before["id"], before["version"], after["id"], after["version"]
        );
        if key != self.key || matches!(self.result, Check::Idle) {
            self.key = key;
            let (db, before, after) = (db.clone(), before.clone(), after.clone());
            self.result
                .start(move || manage::compare_packages(&db, &before, &after));
        }
        ui.columns(2, |cols| {
            for (col, (skill, label, color)) in cols.iter_mut().zip([
                (before, tr("原包"), pal().bad),
                (after, tr("对照包"), pal().accent),
            ]) {
                col.colored_label(
                    color,
                    format!(
                        "{label}   {}  ·  {}",
                        text(&skill["locations"][0]["agent"]),
                        short(&skill["version"])
                    ),
                );
                let path = display_path(db, text(&skill["locations"][0]["path"]));
                col.add(Label::new(&path).truncate()).on_hover_text(path);
            }
        });
        match self.result.poll(ui.ctx()) {
            None => muted(ui, tr("正在核对整包文件与执行位…")),
            Some(Err(e)) => {
                ui.colored_label(pal().warn, msg!("无法完成整包比较 · {e}", e));
                if link(ui, tr("重新核对差异")) {
                    self.result = Check::Idle;
                    ui.ctx().request_repaint();
                }
            }
            Some(Ok(diff)) => {
                ui.push_id(&self.key, |ui| render(ui, diff));
            }
        }
    }
}

pub(super) fn kind(file: &FileChange) -> &'static str {
    if file.before.is_none() {
        tr("新增")
    } else if file.after.is_none() {
        tr("移除")
    } else if !file.content_changed() {
        tr("仅执行位")
    } else if file.permission_changed() {
        tr("修改及执行位")
    } else {
        tr("修改")
    }
}

pub(super) fn summary(ui: &mut Ui, diff: &PackageDiff) {
    let files = &diff.files;
    let added = files.iter().filter(|f| f.before.is_none()).count();
    let removed = files.iter().filter(|f| f.after.is_none()).count();
    let chmod = files.iter().filter(|f| f.permission_changed()).count();
    ui.add_space(6.);
    ui.strong(if files.is_empty() {
        msg!("整包一致，已核对 {} 个文件。", diff.unchanged)
    } else {
        msg!("新增 {added}   ·   移除 {removed}   ·   修改 {}   ·   执行位变化 {chmod}   ·   未变 {}", added, removed, files.len()-added-removed, chmod, diff.unchanged)
    });
}

fn render(ui: &mut Ui, diff: &PackageDiff) {
    let files = &diff.files;
    summary(ui, diff);
    muted(
        ui,
        tr("仅比较可分发文件，忽略版本库与本机缓存。文本已遮蔽已识别的敏感字段。"),
    );
    if !files.is_empty() && !files.iter().any(|f| f.path == "SKILL.md") {
        muted(ui, tr("SKILL.md 一致，其他文件或执行位有变化。"));
    }
    for file in page(ui, "files", files, 24) {
        let kind = kind(file);
        let mode = if file.binary {
            tr("二进制")
        } else {
            tr("文本")
        };
        let path = catalog::redact(&file.path).replace(['\r', '\n', '\t'], " ");
        let shown = if path.chars().count() > 54 {
            format!("{}…", path.chars().take(53).collect::<String>())
        } else {
            path
        };
        CollapsingHeader::new(format!("{kind}  ·  {mode}    {shown}"))
            .id_salt(&file.path)
            .default_open(file.path == "SKILL.md")
            .show(ui, |ui| details(ui, file));
    }
}

fn signature(file: Option<&FileSignature>) -> String {
    file.map_or_else(
        || tr("无").to_string(),
        |s| {
            format!(
                "{} B · {} · {}",
                s.bytes,
                if s.executable {
                    tr("可执行")
                } else {
                    tr("不可执行")
                },
                &s.hash[..12]
            )
        },
    )
}

fn details(ui: &mut Ui, file: &FileChange) {
    if file.path.chars().count() > 54 {
        muted(ui, catalog::redact(&file.path));
    }
    for (label, signature_value) in [
        (tr("原包"), file.before.as_ref()),
        (tr("对照"), file.after.as_ref()),
    ] {
        let response = ui.label(
            RichText::new(format!("{label}    {}", signature(signature_value)))
                .size(13.)
                .color(pal().muted),
        );
        if let Some(s) = signature_value {
            response.on_hover_text(&s.hash);
        }
    }
    if file.binary && file.content_changed() {
        muted(ui, tr("二进制文件仅核对摘要，不读取为文本。"));
    }
    if !file.notice.is_empty() {
        muted(ui, file.notice.clone());
    }
    for line in page(ui, "lines", &file.lines, 32) {
        let (sign, color) = if line.added {
            ("+", pal().accent)
        } else {
            ("−", pal().bad)
        };
        ui.add(
            Label::new(
                RichText::new(format!("{sign} {:>4}   {}", line.number, line.text)).color(color),
            )
            .wrap(),
        );
    }
}
