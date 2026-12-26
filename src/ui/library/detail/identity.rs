use super::*;
use myskills::i18n::{msg, tr};

fn identifier(ui: &mut Ui, label: &str, id: &V) {
    ui.horizontal_wrapped(|ui| {
        muted(ui, label);
        ui.add(
            Label::new(RichText::new(text(id)).monospace().size(12.))
                .selectable(true)
                .wrap(),
        );
    });
}

impl App {
    pub(super) fn asset_identity(&mut self, ui: &mut Ui, skill: &V) {
        if text(&skill["instanceId"]).is_empty() {
            return;
        }
        ui.collapsing(tr("技能身份与来源"), |ui| {
            identifier(ui, tr("长期标识"), &skill["assetId"]);
            identifier(ui, tr("安装实例"), &skill["instanceId"]);
            identifier(ui, tr("当前位置标识"), &skill["id"]);
            for id in list(&skill["legacyIds"]) {
                identifier(ui, tr("旧位置标识"), id);
            }
            let origin = &skill["origin"];
            if text(&origin["name"]).is_empty() {
                muted(ui, tr("尚未关联来源仓库"));
            } else {
                muted(
                    ui,
                    msg!(
                        "来源仓库  {}/{}",
                        text(&origin["host"]),
                        text(&origin["name"])
                    ),
                );
                for (label, field) in [(tr("分支"), "branch"), (tr("仓库路径"), "path")] {
                    if let Some(v) = origin[field].as_str().filter(|s| !s.is_empty()) {
                        muted(ui, format!("{label}  {v}"));
                    }
                }
            }
        });
        let candidates = list(&skill["moveCandidates"]);
        if candidates.is_empty() {
            return;
        }
        let state = ui.make_persistent_id(("move-choice", text(&skill["instanceId"])));
        let selected = ui.data(|d| d.get_temp::<V>(state));
        ui.colored_label(
            pal().warn,
            msg!("有 {} 个旧位置的完整包指纹相同", candidates.len()),
        );
        muted(
            ui,
            tr("如果你移动过这个技能，请核对原位置。用途不同的副本可保持独立。"),
        );
        for candidate in candidates {
            ui.push_id(text(&candidate["id"]), |ui| {
                let path = display_path(&self.db, text(&candidate["path"]));
                ui.add(Label::new(path).selectable(true).wrap());
                let mut notes = ["slug", "agent", "group", "alias"]
                    .map(|key| text(&candidate[key]))
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>();
                for (key, note) in [("starred", tr("已收藏")), ("pinned", tr("已置顶")), ("archived", tr("已归档"))] {
                    if candidate[key] == true {
                        notes.push(note);
                    }
                }
                muted(ui, notes.join(" · "));
                if selected.as_ref() == Some(candidate) {
                    let target = display_path(&self.db, text(&candidate["currentPath"]));
                    ui.add(Label::new(msg!("关联到  {target}", target)).wrap());
                    muted(ui, tr("将沿用旧位置的身份、标记、来源、版本和实验记录。文件、权限与历史回执保持原样。"));
                    ui.horizontal_wrapped(|ui| {
                        if primary(ui, tr("确认是同一次安装")) {
                            ui.data_mut(|d| d.remove::<V>(state));
                            let choice = candidate.clone();
                            self.task(tr("关联旧位置"), move |db, _| {
                                db.confirm_move(&choice)?;
                                Ok(tr("已关联原有身份和历史记录").into())
                            });
                        }
                        if outline(ui, tr("取消")) {
                            ui.data_mut(|d| d.remove::<V>(state));
                        }
                    });
                } else if outline(ui, tr("核对这个位置")) {
                    ui.data_mut(|d| d.insert_temp(state, candidate.clone()));
                }
            });
        }
        if link(ui, tr("保留为独立副本")) {
            ui.data_mut(|d| d.remove::<V>(state));
            let current = skill.clone();
            self.task(tr("保留独立副本"), move |db, _| {
                db.keep_separate(&current)?;
                Ok(tr("已保留独立身份，旧位置的记录仍在本机").into())
            });
        }
    }
}
