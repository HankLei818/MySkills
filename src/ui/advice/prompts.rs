use super::*;
use myskills::advisor::rewrite::Prompt;
use myskills::i18n::{msg, tr};

#[derive(Default)]
pub(super) struct Versions {
    pub(super) purpose: String,
    pub(super) entries: Vec<Prompt>,
    confirm: Option<i64>,
    skill: String,
}
impl App {
    pub(super) fn prompt_archive(&mut self, ui: &mut Ui, ready: bool) {
        ui.add_space(7.);
        ui.horizontal_wrapped(|ui| {
            ui.label(tr("适用任务"));
            let hint = tr("例如，更新文档后回读确认");
            ui.add(
                TextEdit::singleline(&mut self.advice.versions.purpose)
                    .char_limit(160)
                    .desired_width(240.)
                    .hint_text(hint),
            )
            .on_hover_text(hint);
            ui.add_enabled_ui(ready, |ui| {
                if outline(ui, tr("存为本机版本")) {
                    match Prompt::save(
                        &self.db,
                        &self.nav.id,
                        &self.advice.versions.purpose,
                        &self.advice.task,
                        &self.advice.prompt,
                    ) {
                        Ok(_) => self.note(tr(
                            "已保存适用任务、原稿和候选 Prompt。可在「本机版本」继续。",
                        )),
                        Err(e) => self.note(e.to_string()),
                    }
                }
                if link(ui, tr("本机版本")) {
                    match Prompt::list(&self.db, &self.nav.id) {
                        Ok(entries) => {
                            self.advice.versions.entries = entries;
                            self.advice.versions.skill.clone_from(&self.nav.id);
                            self.advice.versions.confirm = None;
                            self.advice.open(Panel::Prompts);
                        }
                        Err(e) => self.note(e.to_string()),
                    }
                }
            });
        });
        muted(
            ui,
            tr("仅在保存时将这三项关联到当前技能，保留在本机。请先移除敏感内容。"),
        );
    }
    pub(super) fn prompt_versions(&mut self, ui: &mut Ui) -> bool {
        let v = &mut self.advice.versions;
        if v.skill != self.nav.id || !self.data.skills.iter().any(|s| s["id"] == v.skill) {
            ui.colored_label(pal().bad, tr("关联技能已变化，请重新打开版本列表。"));
            return false;
        }
        if v.entries.is_empty() {
            muted(
                ui,
                tr("还没有本机版本。填写适用任务和两份 Prompt 后，可在编辑页保存。"),
            );
            return false;
        }
        muted(
            ui,
            tr("载入会替换编辑区内容。直接对照会将两份 Prompt 带到同一用例中，仍需补齐验收条件。"),
        );
        let mut load = None;
        let mut discard = None;
        for (index, pair) in v.entries.iter().enumerate() {
            section(ui);
            ui.push_id(pair.id, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(em(&pair.purpose, 16.));
                    muted(
                        ui,
                        msg!("版本 {}   ·   {}", pair.id, shown(&json!(pair.created))),
                    );
                });
                ui.collapsing(tr("原稿与候选"), |ui| {
                    muted(ui, tr("原稿"));
                    ui.add(Label::new(&pair.original).selectable(true).wrap());
                    muted(ui, tr("候选"));
                    ui.add(Label::new(&pair.candidate).selectable(true).wrap());
                });
                ui.horizontal_wrapped(|ui| {
                    if v.confirm == Some(pair.id) {
                        ui.colored_label(
                            pal().warn,
                            tr("移除本机保存的这组 Prompt？已有实验不受影响。"),
                        );
                        if outline(ui, tr("确认移除")) {
                            discard = Some(pair.id);
                        }
                        if link(ui, tr("取消")) {
                            v.confirm = None;
                        }
                    } else {
                        if outline(ui, tr("载入并编辑")) {
                            load = Some((index, false));
                        }
                        if primary(ui, tr("直接对照")) {
                            load = Some((index, true));
                        }
                        if link(ui, tr("移除版本")) {
                            v.confirm = Some(pair.id);
                        }
                    }
                });
            });
        }
        if let Some((index, compare)) = load {
            let pair = &v.entries[index];
            if compare {
                self.lab
                    .compare_prompt(&self.nav.id, &pair.original, &pair.candidate);
                self.go(Page::Labs);
            } else {
                v.purpose.clone_from(&pair.purpose);
                self.advice.task.clone_from(&pair.original);
                self.advice.prompt.clone_from(&pair.candidate);
                self.advice.prior_prompt = None;
                self.advice.results = None;
            }
            return true;
        }
        if let Some(id) = discard {
            match Prompt::discard(&self.db, &v.skill, id) {
                Ok(()) => {
                    v.confirm = None;
                    v.entries.retain(|p| p.id != id);
                    self.advice.error.clear();
                }
                Err(e) => self.advice.error = e.to_string(),
            }
        }
        false
    }
}
