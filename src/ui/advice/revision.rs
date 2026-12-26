use super::*;
use anyhow::{Context as _, ensure};
use myskills::advisor::rewrite::{Diff, Document};
use myskills::i18n::{msg, tr};

pub(super) struct Editor {
    source: Document,
    edits: BTreeMap<usize, Edit>,
    search: String,
    page: usize,
    from_preview: bool,
    pub(super) diff: Option<Diff>,
}
struct Edit {
    draft: String,
    accepted: bool,
}

impl Editor {
    fn new(skill: &V, from_preview: bool) -> Result<Self> {
        Ok(Self {
            source: Document::read(skill)?,
            edits: BTreeMap::new(),
            search: String::new(),
            page: 0,
            from_preview,
            diff: None,
        })
    }
    pub(super) fn dirty(&self) -> bool {
        self.edits.iter().any(|(i, edit)| {
            self.source
                .paragraph(*i)
                .is_ok_and(|original| original != edit.draft)
        })
    }
    pub(super) fn attach(&self, packet: &mut Packet) -> Result<()> {
        self.source
            .attach(packet, &self.edits.keys().copied().collect::<Vec<_>>())
    }
    fn chosen(&self) -> Vec<(usize, &str)> {
        self.edits
            .iter()
            .filter(|(_, e)| e.accepted)
            .map(|(i, e)| (*i, e.draft.as_str()))
            .collect()
    }
    fn select(&mut self, ui: &mut Ui) {
        const PER_PAGE: usize = 10;
        if ui
            .add(
                TextEdit::singleline(&mut self.search)
                    .desired_width(f32::INFINITY)
                    .hint_text(tr("查找正文 · 文件头与代码块会保留")),
            )
            .changed()
        {
            self.page = 0;
        }
        let filter = self.search.trim();
        let mut rows = self
            .source
            .paragraphs()
            .enumerate()
            .filter(|(_, s)| filter.is_empty() || s.contains(filter))
            .skip(self.page * PER_PAGE)
            .peekable();
        if rows.peek().is_none() {
            muted(ui, tr("没有匹配段落，试试其他词。"));
        }
        for (i, paragraph) in rows.by_ref().take(PER_PAGE) {
            let mut selected = self.edits.contains_key(&i);
            ui.horizontal_top(|ui| {
                ui.add_enabled_ui(selected || self.edits.len() < 3, |ui| {
                    if ui
                        .checkbox(&mut selected, msg!("第 {} 段", i + 1))
                        .changed()
                    {
                        if selected {
                            self.edits.insert(
                                i,
                                Edit {
                                    draft: paragraph.to_owned(),
                                    accepted: false,
                                },
                            );
                        } else {
                            self.edits.remove(&i);
                        }
                    }
                });
                ui.add(Label::new(truncate(paragraph, 110)).wrap())
                    .on_hover_text(truncate(paragraph, 1000));
            });
        }
        if self.page > 0 || rows.peek().is_some() {
            ui.horizontal(|ui| {
                if self.page > 0 && link(ui, tr("上一页")) {
                    self.page -= 1;
                }
                muted(ui, msg!("第 {} 页", self.page + 1));
                if rows.peek().is_some() && link(ui, tr("下一页")) {
                    self.page += 1;
                }
            });
        }
    }

    fn edit(&mut self, ui: &mut Ui) {
        for (&i, edit) in &mut self.edits {
            let Ok(original) = self.source.paragraph(i) else {
                continue;
            };
            ui.push_id(i, |ui| {
                section(ui);
                ui.horizontal_wrapped(|ui| {
                    sub(ui, &msg!("第 {} 段", i + 1));
                    let changed = !edit.draft.trim().is_empty() && edit.draft != original;
                    ui.add_enabled_ui(changed, |ui| {
                        ui.checkbox(&mut edit.accepted, tr("采纳此修改"));
                        if link(ui, tr("还原本段")) {
                            edit.draft = original.to_owned();
                            edit.accepted = false;
                        }
                    });
                });
                muted(ui, tr("原文"));
                ui.add(Label::new(original).wrap().selectable(true));
                muted(ui, tr("替换稿"));
                if ui
                    .add(
                        TextEdit::multiline(&mut edit.draft)
                            .desired_width(f32::INFINITY)
                            .desired_rows(3),
                    )
                    .changed()
                {
                    edit.accepted = false;
                }
            });
        }
    }

    fn diff(&self, ui: &mut Ui) {
        let Some(diff) = self.diff.as_ref() else {
            return;
        };
        let height = ui.text_style_height(&TextStyle::Monospace);
        let changed = diff
            .lines
            .iter()
            .position(|(sign, _)| *sign == '-')
            .unwrap_or_default();
        let id = ui.make_persistent_id("revision-scroll");
        let jump = ui
            .horizontal_wrapped(|ui| {
                ui.colored_label(pal().bad, tr("− 原文"));
                ui.colored_label(pal().accent, tr("+ 候选"));
                link(ui, tr("定位首处修改"))
            })
            .inner;
        let mut scroll = ScrollArea::both()
            .id_salt(id)
            .max_height(ui.ctx().screen_rect().height() * 0.52)
            .auto_shrink([false, true]);
        if jump {
            scroll = scroll.vertical_scroll_offset(
                changed.saturating_sub(2) as f32 * (height + ui.spacing().item_spacing.y),
            );
        }
        scroll.show_rows(ui, height, diff.lines.len(), |ui, rows| {
            for (sign, line) in &diff.lines[rows] {
                let color = match sign {
                    '-' => pal().bad,
                    '+' => pal().accent,
                    _ => pal().text,
                };
                ui.add(
                    Label::new(
                        RichText::new(format!("{sign}  {line}"))
                            .monospace()
                            .color(color),
                    )
                    .extend()
                    .selectable(true),
                );
            }
        });
    }
}

impl AdviceUi {
    pub(super) fn choose_sections(&mut self, skill: &V, from_preview: bool) -> Result<()> {
        if !(from_preview
            && self.instructions
            && self
                .editor
                .as_ref()
                .is_some_and(|e| e.source.matches(skill)))
        {
            self.editor = Some(Editor::new(skill, from_preview)?);
        }
        if !from_preview {
            self.excerpt = self
                .issue
                .as_ref()
                .filter(|(id, _)| skill["id"] == *id)
                .map(|(_, summary)| summary.clone())
                .unwrap_or_default();
        }
        self.open(Panel::Sections);
        Ok(())
    }
    pub(super) fn load_proposals(&mut self, skill: &V) -> Result<()> {
        let report = self
            .reports
            .get(self.report_index)
            .context(tr("分析记录已移除。"))?;
        let mut editor = Editor::new(skill, false)?;
        for finding in &report.findings {
            if let Some(i) = finding.section {
                editor.source.paragraph(i)?;
                editor.edits.insert(
                    i,
                    Edit {
                        draft: finding.draft.clone(),
                        accepted: false,
                    },
                );
            }
        }
        ensure!(!editor.edits.is_empty(), "{}", tr("未找到可核对的段落。"));
        self.excerpt = text(&report.input.snapshot["selectedInstructions"]).to_owned();
        self.editor = Some(editor);
        self.open(Panel::Edit);
        Ok(())
    }
}

impl App {
    pub(super) fn start_sections(&mut self, skill: &V) {
        if self.advice.resume_running() {
            return;
        }
        if let Err(e) = self.advice.choose_sections(skill, false) {
            self.note(e.to_string());
        }
    }
    pub(super) fn revision_panel(&mut self, ui: &mut Ui, view: Panel) -> bool {
        let Some(editor) = self.advice.editor.as_mut() else {
            return true;
        };
        let Some(skill) = self
            .data
            .skills
            .iter()
            .find(|s| s["id"] == self.nav.id && editor.source.matches(s))
        else {
            ui.colored_label(pal().bad, tr("来源或版本已变化，请关闭并重新核对。"));
            return false;
        };
        let count = editor.edits.len();
        muted(
            ui,
            msg!(
                "{}  ·  {}  ·  已选 {} 段",
                title(skill),
                short(&skill["version"]),
                count
            ),
        );
        match view {
            Panel::Sections => {
                if !self.advice.excerpt.is_empty() {
                    ui.label(msg!("改进目标　{}", truncate(&self.advice.excerpt, 160)));
                }
                muted(
                    ui,
                    tr("每次选择 1 至 3 段。可直接在本机编辑，交给助手前先核对脱敏摘要。"),
                );
                let mut preview = false;
                let mut edit = false;
                let from_preview = editor.from_preview;
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(count > 0, |ui| {
                        edit = primary(ui, tr("在本机改写"));
                        preview = outline(ui, tr("预览所选段落"));
                    });
                    if from_preview && link(ui, tr("返回分析范围")) {
                        self.advice.mode = Some(Panel::Preview);
                        self.advice.instructions = false;
                        self.advice.prepare(&self.data, &self.nav);
                    }
                });
                section(ui);
                if let Some(editor) = self.advice.editor.as_mut() {
                    editor.select(ui);
                }
                if edit {
                    self.advice.open(Panel::Edit);
                }
                if preview {
                    if !from_preview {
                        let goal = std::mem::take(&mut self.advice.excerpt);
                        self.begin_preview(false);
                        self.advice.excerpt = goal;
                    }
                    self.advice.scope = Scope::Revise;
                    self.advice.instructions = true;
                    self.advice.open(Panel::Preview);
                    self.advice.prepare(&self.data, &self.nav);
                }
            }
            Panel::Edit => {
                muted(
                    ui,
                    tr("只替换勾选的段落。再次编辑后需要重新确认，未勾选的部分保留原文。"),
                );
                let accepted = editor.chosen().len();
                ui.horizontal_wrapped(|ui| {
                    ui.add_enabled_ui(accepted > 0, |ui| {
                        if primary(ui, tr("查看全文差异")) {
                            match editor.source.preview(&editor.chosen()) {
                                Ok(diff) => {
                                    editor.diff = Some(diff);
                                    self.advice.mode = Some(Panel::Diff);
                                    self.advice.error.clear();
                                }
                                Err(e) => self.advice.error = e.to_string(),
                            }
                        }
                    });
                    muted(ui, msg!("采纳 {accepted} / {count}", accepted, count));
                    if link(ui, tr("重新选段")) {
                        self.advice.mode = Some(Panel::Sections);
                        self.advice.error.clear();
                    }
                });
                editor.edit(ui);
            }
            Panel::Diff => {
                muted(
                    ui,
                    tr("保存时会再次核对整个来源包，保留附属文件和执行权限。原安装位置保持不变。"),
                );
                let save = ui
                    .horizontal_wrapped(|ui| {
                        let save = ui
                            .add_enabled_ui(self.task.is_none(), |ui| {
                                primary(ui, tr("保存独立草稿"))
                            })
                            .inner;
                        if outline(ui, tr("返回逐段核对")) {
                            self.advice.mode = Some(Panel::Edit);
                        }
                        save
                    })
                    .inner;
                editor.diff(ui);
                if save {
                    let skill = skill.clone();
                    let editor = self.advice.editor.take().unwrap();
                    self.task(tr("保存改写草稿"), move |db, _| {
                        editor.source.save(&db, &skill, &editor.chosen())?;
                        db.inventory()?;
                        Ok(tr("独立草稿已保存。可在「改进跟踪」选择这份草稿，或开始对照。").into())
                    });
                    return true;
                }
            }
            _ => {}
        }
        false
    }
}
