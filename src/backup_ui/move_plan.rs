//! A checklist can only request another preview. Nothing here creates a
//! snapshot, edits the connection or pushes files.
use super::*;

#[derive(Debug, PartialEq, Eq)]
pub enum MigrationAction {
    Snapshot,
    Sources,
    Undo {
        receipt: String,
        op: String,
    },
    Deploy {
        draft_ids: Vec<String>,
        agent: String,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Next {
    Scope,
    Preview(Vec<String>),
    Snapshot,
}

pub(super) type Reading = Receiver<Result<Value, String>>;

pub(super) fn read(task: impl FnOnce() -> anyhow::Result<Value> + Send + 'static) -> Reading {
    let (tx, rx) = mpsc::channel();
    // A failed spawn closes the sender. Poll reports it like an interrupted read.
    let _ = std::thread::Builder::new()
        .name("migration-check".into())
        .spawn(move || {
            let _ = tx.send(task().map_err(|e| e.to_string()));
        });
    rx
}

pub(super) fn poll(ui: &mut egui::Ui, slot: &mut Option<Reading>) -> Option<Result<Value, String>> {
    let answer = match slot.as_ref()?.try_recv() {
        Ok(answer) => answer,
        Err(mpsc::TryRecvError::Disconnected) => Err(tr("核对中断，请重试").into()),
        Err(mpsc::TryRecvError::Empty) => {
            ui.spinner();
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
            return None;
        }
    };
    *slot = None;
    Some(answer)
}

pub(super) struct Planner {
    skills: bool,
    reviews: bool,
    experiments: bool,
    selected: BTreeSet<String>,
    page: usize,
    reading: Option<Reading>,
    result: Option<Result<Value, String>>,
}

impl BackupUi {
    pub(super) fn plan_preview(&mut self, ids: Vec<String>) -> Value {
        self.tab = 0;
        self.planner = None;
        self.planned = Some(ids.into_iter().collect());
        self.preview_request(&[])
    }

    pub(super) fn preview_request(&self, items: &[&Value]) -> Value {
        // Rechecking a failed or expired preview must not widen a checklist to
        // the entire repository. The saved connection remains unchanged.
        if let Some(ids) = &self.planned {
            return json!({"repo": self.repo, "ids": ids});
        }
        json!({"repo": self.repo,"ids":items.iter().map(|s|&s["id"]).collect::<Vec<_>>()})
    }
}

impl Planner {
    pub(super) fn new(
        repo: &Value,
        focused: Option<&str>,
        planned: Option<&BTreeSet<String>>,
    ) -> Self {
        let selected = list(&repo["scope"])
            .iter()
            .map(|s| field(s, "id"))
            .filter(|id| {
                planned.map_or_else(
                    || focused.is_none_or(|focus| *id == focus),
                    |ids| ids.contains(*id),
                )
            })
            .map(str::to_owned)
            .collect();
        Self {
            skills: !list(&repo["scope"]).is_empty(),
            reviews: false,
            experiments: false,
            selected,
            page: 0,
            reading: None,
            result: None,
        }
    }

    fn ids(&self) -> Vec<String> {
        if self.skills {
            self.selected.iter().cloned().collect()
        } else {
            vec![]
        }
    }

    fn inspect(&mut self, data: &Path, repo: &Value) {
        let (data, ids) = (data.to_owned(), self.ids());
        let repo = if ids.is_empty() {
            Value::Null
        } else {
            repo.clone()
        };
        let (reviews, experiments) = (self.reviews, self.experiments);
        self.result = None;
        self.reading = Some(read(move || {
            repository::migration::scope(&data, &repo, &ids, reviews, experiments)
        }));
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, data: &Path, repo: &Value) -> Option<Next> {
        ui.strong(tr("换机清单"));
        hint(ui, tr("在本机核对要带走的内容。不会上传文件或创建快照。"));
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            changed |= ui.checkbox(&mut self.skills, tr("技能包")).changed();
            changed |= ui.checkbox(&mut self.reviews, tr("任务复核")).changed();
            changed |= ui
                .checkbox(&mut self.experiments, tr("实验和用例"))
                .changed();
        });
        let mut next = None;
        let pool = list(&repo["scope"]);
        if self.skills {
            if !pool.is_empty() {
                ui.label(msg!(
                    "{} · 已选 {} / {} 项",
                    field(repo, "name"),
                    self.selected.len(),
                    pool.len()
                ));
                ui.collapsing(tr("调整本次选择"), |ui| {
                    changed |= self.select(ui, pool);
                });
            } else {
                hint(
                    ui,
                    tr("先为技能选择备份范围。单独带走工作区记录无需连接仓库。"),
                );
            }
            if ui.link(tr("设置备份范围")).clicked() {
                next = Some(Next::Scope);
            }
        }
        if changed {
            self.result = None;
            self.reading = None;
        }
        let ready = if self.skills {
            !self.selected.is_empty()
        } else {
            self.reviews || self.experiments
        };
        if ui
            .add_enabled(
                ready && self.reading.is_none(),
                egui::Button::new(tr("核对换机清单")),
            )
            .clicked()
        {
            self.inspect(data, repo);
        }
        if let Some(response) = poll(ui, &mut self.reading) {
            self.result = Some(response);
        }
        match &self.result {
            Some(Ok(report)) => {
                ui.add_space(8.);
                let mut draw = |ui: &mut egui::Ui, git: bool| {
                    egui::Frame::new()
                        .fill(pal().soft)
                        .corner_radius(10)
                        .inner_margin(12)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            if git {
                                if git_plan(ui, &report["git"], repo) {
                                    next = Some(Next::Preview(self.ids()));
                                }
                            } else if private_plan(ui, &report["snapshot"]) {
                                next = Some(Next::Snapshot);
                            }
                        });
                };
                if ui.available_width() >= 720. {
                    ui.columns(2, |cols| {
                        draw(&mut cols[0], true);
                        draw(&mut cols[1], false);
                    });
                } else {
                    draw(ui, true);
                    ui.add_space(8.);
                    draw(ui, false);
                }
            }
            Some(Err(error)) => {
                ui.colored_label(pal().bad, tr(error));
            }
            None => {}
        }
        next
    }

    fn select(&mut self, ui: &mut egui::Ui, pool: &[Value]) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            if ui.button(tr("全选")).clicked() {
                self.selected = pool.iter().map(|r| field(r, "id").to_owned()).collect();
                changed = true;
            }
            if ui.button(tr("清空选择")).clicked() {
                self.selected.clear();
                changed = true;
            }
        });
        for row in page(ui, pool, &mut self.page) {
            let id = field(row, "id");
            let mut selected = self.selected.contains(id);
            if ui
                .checkbox(
                    &mut selected,
                    format!("{}  ·  {}", field(row, "key"), field(row, "agent")),
                )
                .changed()
            {
                if selected {
                    self.selected.insert(id.to_owned());
                } else {
                    self.selected.remove(id);
                }
                changed = true;
            }
        }
        changed
    }
}

fn page<'a>(ui: &mut egui::Ui, rows: &'a [Value], index: &mut usize) -> &'a [Value] {
    &rows[page_range(ui, rows.len(), index)]
}

pub(super) fn page_range(
    ui: &mut egui::Ui,
    len: usize,
    index: &mut usize,
) -> std::ops::Range<usize> {
    const SIZE: usize = 8;
    let pages = len.div_ceil(SIZE).max(1);
    *index = (*index).min(pages - 1);
    if pages > 1 {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*index > 0, egui::Button::new(tr("上一页")))
                .clicked()
            {
                *index -= 1;
            }
            ui.label(format!("{} / {}", *index + 1, pages));
            if ui
                .add_enabled(*index + 1 < pages, egui::Button::new(tr("下一页")))
                .clicked()
            {
                *index += 1;
            }
        });
    }
    (*index * SIZE)..len.min((*index + 1) * SIZE)
}

fn git_plan(ui: &mut egui::Ui, git: &Value, repo: &Value) -> bool {
    ui.strong(tr("Git 技能包"));
    if git["count"] == 0 {
        hint(ui, tr("本次不带技能包。"));
        return false;
    }
    ui.label(msg!(
        "本次待核对 {} 项 · 上次排除 {} 项",
        git["unknown"],
        git["excluded"]
    ));
    hint(
        ui,
        if git["labels"] == true {
            tr("包含已授权的标签。复核和实验记录留在本机。")
        } else {
            tr("仅含所选技能包。标签、复核和实验记录留在本机。")
        },
    );
    let allowed = git["oidSupported"] != false && repo["mode"] != "pull";
    if git["oidSupported"] == false {
        ui.colored_label(
            pal().bad,
            tr("不支持此 Git 对象 ID，仅支持 40 位十六进制。"),
        );
    } else if repo["mode"] == "pull" {
        ui.colored_label(pal().bad, tr("此连接仅供取回，请先调整备份范围。"));
    } else if git["oidSupported"].is_null() {
        hint(ui, tr("尚未核对 Git 对象 ID，当前支持 40 位十六进制。"));
    }
    let open = ui
        .add_enabled(allowed, egui::Button::new(tr("预览 Git 变更")))
        .clicked();
    ui.collapsing(tr("上次核验详情"), |ui| {
        let key = ui.id().with("previous-coverage");
        let mut i = ui.data(|s| s.get_temp::<usize>(key)).unwrap_or(0);
        for row in page(ui, list(&git["rows"]), &mut i) {
            let coverage =
                coverage_label(&json!({"status":row["lastStatus"],"excluded":row["lastExcluded"]}));
            ui.label(format!(
                "{}  ·  {}  ·  {}",
                field(row, "key"),
                field(row, "agent"),
                coverage
            ));
        }
        ui.data_mut(|s| s.insert_temp(key, i));
    });
    open
}

fn private_plan(ui: &mut egui::Ui, snapshot: &Value) -> bool {
    ui.strong(tr("私有工作区快照"));
    if snapshot["required"] != true {
        hint(ui, tr("本次无需工作区快照。"));
        return false;
    }
    ui.colored_label(
        pal().bad,
        tr("快照包含下列全部本机资料，可能含敏感信息。请单独保管。"),
    );
    let names = |field: &Value| {
        list(field)
            .iter()
            .filter_map(Value::as_str)
            .map(|name| match name {
                "index" => tr("会话索引、设置和任务复核"),
                "lab" => tr("实验和用例"),
                "lab-evidence" => tr("实验附件"),
                "drafts" => tr("草稿"),
                "recovery" => tr("恢复区"),
                "upgrades" => tr("版本副本"),
                ".adoptions" => tr("接管记录"),
                ".sandboxes" => tr("沙盒记录"),
                _ => name,
            })
            .collect::<Vec<_>>()
            .join(" · ")
    };
    if !list(&snapshot["includes"]).is_empty() {
        ui.label(msg!(
            "本机已找到 {}，内容尚未校验。",
            names(&snapshot["includes"])
        ));
    }
    if !list(&snapshot["missing"]).is_empty() {
        ui.colored_label(pal().bad, msg!("缺少 {}", names(&snapshot["missing"])));
        return false;
    }
    ui.button(tr("前往工作区快照")).clicked()
}

#[cfg(test)]
pub(super) mod tests;
