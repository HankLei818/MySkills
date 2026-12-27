//! The read-only comparison keeps location identity separate from package
//! identity. Two locations can resolve to one indexed package.
use super::*;
use myskills::organize::diff::{Relation, Report, compare};
use std::sync::Weak;

pub(super) struct Compare {
    snapshot: Weak<Dataset>,
    choices: Vec<(usize, usize)>,
    left: usize,
    right: usize,
    result: Check<Report>,
}

impl App {
    pub(in crate::ui) fn compare_installs(
        &mut self,
        group: &[usize],
        pair: Option<(usize, usize)>,
    ) {
        let Some(&first) = group.first() else { return };
        let skills = &self.data.skills;
        let (before, after) = pair.unwrap_or_else(|| {
            // A group can have several identical copies before its first different version.
            let other = group
                .iter()
                .copied()
                .find(|&i| skills[i]["version"] != skills[first]["version"])
                .or_else(|| group.get(1).copied())
                .unwrap_or(first);
            (first, other)
        });
        let choices = group
            .iter()
            .copied()
            .flat_map(|i| (0..list(&skills[i]["locations"]).len()).map(move |j| (i, j)))
            .collect::<Vec<_>>();
        let Some(left) = choices.iter().position(|&(i, _)| i == before) else {
            self.note(tr("未找到安装位置"));
            return;
        };
        let Some(right) = choices
            .iter()
            .enumerate()
            .position(|(j, &(i, _))| i == after && j != left)
        else {
            self.note(tr("未找到安装位置"));
            return;
        };
        self.open(Dialog::Diff(after));
        self.form.deployment.packages = Some(Compare {
            snapshot: Arc::downgrade(&self.data),
            choices,
            left,
            right,
            result: Check::Idle,
        });
    }
}

fn source_picker(
    ui: &mut Ui,
    db: &Store,
    ds: &Dataset,
    choices: &[(usize, usize)],
    selected: &mut usize,
    label: &str,
) {
    let describe = |index: usize| {
        let (i, j) = choices[index];
        let skill = &ds.skills[i];
        let location = &skill["locations"][j];
        let agent = tr(text(&location["agent"]));
        let link = if location["link"] == true {
            tr(" · 链接")
        } else {
            ""
        };
        let path = display_path(db, text(&location["path"]));
        (
            format!("{agent}{link} · {}", short(&skill["version"])),
            path,
        )
    };
    let (name, path) = describe(*selected);
    heading(ui, label, 14.);
    let width = ui.available_width().max(85.);
    bounded_combo(ui, label, &name, width, |ui| {
        for index in 0..choices.len() {
            let (name, path) = describe(index);
            ui.selectable_value(selected, index, format!("{name}\n{path}"));
        }
    });
    ui.add(Label::new(RichText::new(&path).size(13.).color(pal().muted)).truncate())
        .on_hover_text(path);
}

impl Compare {
    pub(super) fn show(&mut self, ui: &mut Ui, db: &Store, data: &Arc<Dataset>) {
        if !self.snapshot.ptr_eq(&Arc::downgrade(data)) {
            self.result = Check::Idle;
            muted(ui, tr("技能库已刷新，请重新打开以核对最新证据。"));
            return;
        }
        ui.add(
            Label::new(em(
                text(&data.skills[self.choices[self.left].0]["slug"]),
                16.,
            ))
            .wrap(),
        );
        let old = (self.left, self.right);
        ui.add_enabled_ui(!matches!(self.result, Check::Checking(_)), |ui| {
            ui.columns(2, |c| {
                source_picker(
                    &mut c[0],
                    db,
                    data,
                    &self.choices,
                    &mut self.left,
                    tr("原包"),
                );
                source_picker(
                    &mut c[1],
                    db,
                    data,
                    &self.choices,
                    &mut self.right,
                    tr("对照包"),
                );
            });
        });
        if self.left == self.right {
            (self.left, self.right) = (old.1, old.0);
        }
        if old != (self.left, self.right) {
            self.result = Check::Idle;
            ui.ctx().request_repaint();
        }
        muted(ui, tr("只核对可分发文件的内容、大小和执行位，不展示正文。"));
        let left = self.choices[self.left].0;
        let right = self.choices[self.right].0;
        if matches!(self.result, Check::Idle) {
            let db = db.clone();
            let ds = data.clone();
            let locale = myskills::i18n::current();
            self.result.start(move || {
                myskills::i18n::in_locale(locale, || {
                    let report = compare(
                        &db,
                        &ds,
                        text(&ds.skills[left]["id"]),
                        text(&ds.skills[right]["id"]),
                    )?;
                    db.check_sources(&ds)?;
                    Ok(report)
                })
            });
        }
        match self.result.poll(ui.ctx()) {
            None => {
                muted(ui, tr("正在核对整包文件与执行位…"));
                return;
            }
            Some(Err(error)) => {
                ui.colored_label(
                    pal().warn,
                    msg!(
                        "无法完成整包比较 · {e}",
                        catalog::redact(&error.to_string())
                    ),
                );
            }
            Some(Ok(report)) => {
                ui.push_id((left, right), |ui| show_report(ui, report));
            }
        }
        if link(ui, tr("重新核对差异")) {
            self.result = Check::Idle;
            ui.ctx().request_repaint();
        }
    }
}

fn show_report(ui: &mut Ui, report: &Report) {
    ui.add_space(6.);
    match report.relation {
        Relation::SameTarget => {
            heading(ui, tr("多个位置指向同一份安装"), 16.);
            muted(
                ui,
                msg!(
                    "{} 个位置",
                    report.left_locations.max(report.right_locations)
                ),
            );
            return;
        }
        Relation::Identical => heading(ui, tr("内容相同的独立副本"), 16.),
        Relation::Different => heading(ui, tr("同名异版"), 16.),
    }
    diff::summary(ui, &report.diff);
    let files = &report.diff.files;
    if !files.is_empty()
        && !files
            .iter()
            .any(|f| f.path.eq_ignore_ascii_case("SKILL.md"))
    {
        muted(ui, tr("SKILL.md 一致，其他文件或执行位有变化。"));
    }
    for file in page(ui, "files", files, 18) {
        let path = catalog::redact(&file.path).replace(['\r', '\n', '\t'], " ");
        let size = |value: &Option<manage::FileSignature>| {
            value
                .as_ref()
                .map_or_else(|| "—".into(), |s| format!("{} B", s.bytes))
        };
        ui.separator();
        ui.add(Label::new(em(path, 14.)).wrap());
        muted(
            ui,
            format!(
                "{}  ·  {} → {}",
                diff::kind(file),
                size(&file.before),
                size(&file.after)
            ),
        );
    }
}
