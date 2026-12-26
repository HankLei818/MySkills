//! Read frozen case names only on request. Read one case's body only after
//! selection, bound to the same skill, revision and frozen status.
use super::*;
use myskills::i18n::{msg, tr};
use rusqlite::{Connection, params};

#[derive(Default)]
pub(super) struct Examples {
    pub(super) rows: Vec<String>,
    input: String,
    notice: String,
    picker: Check<Vec<Case>>,
    page: usize,
}

struct Case {
    id: String,
    revision: i64,
    skill: String,
    label: String,
}

fn open(db: &Store) -> Result<Connection> {
    myskills::lab::database::read(&db.data, Duration::from_millis(80))?
        .ok_or_else(|| anyhow::anyhow!("{}", tr("暂无可选的冻结用例")))
}

fn choices(db: &Store, ds: &Dataset) -> Result<Vec<Case>> {
    let ids = ds
        .skills
        .iter()
        .filter(|s| s["archived"] != true)
        .map(|s| (text(&s["id"]), title(s)))
        .collect::<BTreeMap<_, _>>();
    let conn = open(db)?;
    let mut sql = conn.prepare(
        "SELECT uid,skill,json_extract(value,'$.rev'),json_extract(value,'$.name')
        FROM lab WHERE kind='case' AND json_extract(value,'$.frozen')=1
        AND json_extract(value,'$.uid')=uid ORDER BY rowid DESC",
    )?;
    let mut rows = sql.query([])?;
    let mut out = Vec::new();
    while let Some(row) = rows.next()? {
        let skill: String = row.get(1)?;
        if let Some(title) = ids.get(skill.as_str()) {
            let name: String = row.get(3)?;
            out.push(Case {
                id: row.get(0)?,
                skill,
                revision: row.get(2)?,
                label: format!("{} · {}", truncate(title, 24), advisor::clean(&name, 80)),
            });
        }
    }
    Ok(out)
}
fn selected(db: &Store, case: &Case) -> Result<String> {
    let sql = "SELECT json_extract(value,'$.task') FROM lab
        WHERE uid=? AND skill=? AND kind='case'
        AND json_extract(value,'$.rev')=? AND json_extract(value,'$.frozen')=1
        AND json_extract(value,'$.uid')=uid";
    let args = params![case.id, case.skill, case.revision];
    Ok(open(db)?.query_row(sql, args, |r| r.get(0))?)
}

impl Examples {
    fn add(&mut self, raw: &str) -> bool {
        let mut next = self.rows.clone();
        for value in raw.lines() {
            let line = value.split_whitespace().collect::<Vec<_>>().join(" ");
            if line.is_empty() {
                continue;
            }
            if line.chars().count() > 2000
                || line.contains("[已遮蔽]")
                || advisor::clean(&line, 2000) != line
            {
                self.notice =
                    tr("请移除路径、网址、敏感字段或遮蔽标记，每条不超过 2,000 字。本次未添加。")
                        .into();
                return false;
            }
            if !next.iter().any(|s| s.to_lowercase() == line.to_lowercase()) {
                next.push(line);
            }
        }
        if next.len() > 24 {
            self.notice = tr("一次最多对照 24 条补充任务，请移除部分任务。").into();
            return false;
        }
        if next.len() == self.rows.len() {
            self.notice = tr("没有新增任务，请检查空行或重复内容。").into();
            return false;
        }
        self.notice.clear();
        self.rows = next;
        true
    }
    pub(super) fn draw(&mut self, ui: &mut Ui, db: &Store, ds: &Arc<Dataset>) -> bool {
        ui.add_space(8.);
        paragraph(
            ui,
            tr(
                "每行一条脱敏任务，或选择已确认脱敏的冻结用例。只在本机识别重复步骤，不计入真实验收。重新扫描、关闭建议或退出后清空。",
            ),
            14.,
            21.,
        );
        let response = ui.add(
            TextEdit::multiline(&mut self.input)
                .id_salt("health-extra")
                .desired_rows(2)
                .char_limit(6000)
                .desired_width(f32::INFINITY)
                .margin(9.)
                .hint_text(tr("例如，日报汇总前按主键去重")),
        );
        let shortcut =
            response.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if primary(ui, tr("加入本次体检")) || shortcut {
                let raw = std::mem::take(&mut self.input);
                if self.add(&raw) {
                    changed = true;
                } else {
                    self.input = raw;
                }
            }
            if matches!(self.picker, Check::Idle) {
                if outline(ui, tr("选择冻结用例")) {
                    let (store, data) = (db.clone(), ds.clone());
                    self.picker.start(move || choices(&store, &data));
                    self.page = 0;
                    self.notice.clear();
                }
            } else if link(ui, tr("收起用例")) {
                self.picker = Check::Idle;
            }
            if !self.rows.is_empty() && link(ui, tr("清空补充")) {
                self.rows.clear();
                self.notice.clear();
                changed = true;
            }
        });
        if !matches!(self.picker, Check::Idle) {
            let mut chosen = None;
            match self.picker.poll(ui.ctx()) {
                None => muted(ui, tr("正在列出本机冻结用例…")),
                Some(Err(e)) => muted(ui, msg!("无法列出用例 · {e}", e)),
                Some(Ok(items)) if items.is_empty() => muted(ui, tr("已登记技能中暂无冻结用例。")),
                Some(Ok(items)) => {
                    let range = page(ui, &mut self.page, items.len());
                    for case in &items[range] {
                        ui.horizontal_wrapped(|ui| {
                            if link(ui, tr("选入")) {
                                chosen = Some(selected(db, case));
                            }
                            ui.label(truncate(&case.label, 46))
                                .on_hover_text(&case.label);
                        });
                    }
                }
            }
            if let Some(result) = chosen {
                match result {
                    Ok(task) => {
                        changed |= self.add(&task.split_whitespace().collect::<Vec<_>>().join(" "))
                    }
                    Err(_) => self.notice = tr("用例已变化或暂时不可读，请重新选择。").into(),
                }
            }
        }
        if !self.notice.is_empty() {
            ui.colored_label(pal().warn, tr(&self.notice));
        }
        let mut remove = None;
        ScrollArea::vertical()
            .id_salt("health-extra-rows")
            .max_height(156.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                for (i, s) in self.rows.iter().enumerate() {
                    ui.horizontal_wrapped(|ui| {
                        if link(ui, tr("移除")) {
                            remove = Some(i);
                        }
                        ui.label(truncate(s, 56)).on_hover_text(s);
                    });
                }
            });
        if let Some(i) = remove {
            self.rows.remove(i);
            self.notice.clear();
            changed = true;
        }
        changed
    }
}
