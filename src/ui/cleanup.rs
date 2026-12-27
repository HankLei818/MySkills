//! The same location preview is used by library, matrix and cleanup suggestions.
use super::*;
use myskills::i18n::{self, Locale, msg, tr};
use myskills::{
    organize::{
        Change,
        idle::{self, Assessment, Decision},
        workbench::{self, Kind},
    },
    recovery::{self, Batch, Target},
};
use std::sync::mpsc::TryRecvError;

#[cfg(test)]
use myskills::store::now;
mod coverage;
mod matrix;
mod rechecks;
const NAMES: [&str; 4] = ["断链", "相同副本", "同名异版", "长期未见"];
const HINTS: [&str; 5] = [
    "只解除失效链接，保留目标文件和其他正常位置。",
    "内容相同，核对各端需要的副本，至少保留一份。",
    "先比较入口和版本，避免丢失项目专用的改动。",
    "建议先归档，原文件不变。可从「已归档」随时恢复。",
    "取消保留后，建议会回到原分类。",
];
type History = Result<(Vec<V>, HashSet<String>, Result<Vec<V>>)>;

#[derive(Default)]
pub(super) struct CleanupUi {
    matrix: matrix::Matrix,
    impact: recovery::impact::Index,
    page: usize,
    query: String,
    loaded: bool,
    history: Option<Receiver<History>>,
    groups: [Vec<Group>; 4],
    days: i64,
    unknown: usize,
    show_unknown: bool,
    assessments: Vec<Assessment>,
    kept: HashSet<String>,
    selected: HashSet<String>,
    bin: Vec<V>,
    reviews: Vec<V>,
    modal: Option<Overlay>,
    pending: Option<Receiver<Batch>>,
    results: Option<Batch>,
    error: String,
}

struct Group {
    id: String,
    items: Vec<usize>,
    detail: String,
    alternative: bool,
    position: Option<usize>,
}
enum Overlay {
    Coverage(usize),
    Register(rechecks::Picker),
    Preparing(Receiver<Vec<Target>>, Option<HashSet<PathBuf>>),
    Positions(Vec<Target>, HashSet<PathBuf>),
    Confirm {
        item: V,
        operation: Operation,
        accepted: bool,
    },
}
#[derive(Clone, Copy, PartialEq)]
enum Operation {
    Restore,
    Draft,
    Purge,
}

impl CleanupUi {
    pub(super) fn modal_open(&self) -> bool {
        self.modal.is_some() || self.matrix.modal_open()
    }

    pub(super) fn invalidate(&mut self) {
        self.loaded = false;
        self.assessments.clear();
        if matches!(
            self.modal,
            Some(Overlay::Coverage(_) | Overlay::Register(_))
        ) {
            self.modal = None;
        }
        self.matrix.invalidate();
    }

    fn refresh(&mut self, ds: &Dataset, db: &Store, ctx: &Context) {
        if !self.loaded {
            self.loaded = true;
            self.error.clear();
            self.selected.clear();
            self.rebuild(ds);
            let (tx, rx) = channel();
            let db = db.clone();
            self.history = Some(rx);
            std::thread::spawn(move || {
                let _ = tx.send(recovery::entries(&db).and_then(|bin| {
                    let reviews = recovery::recheck::with_entries(&db, &bin);
                    Ok((bin, recovery::kept(&db)?, reviews))
                }));
            });
        }
        let Some(rx) = &self.history else { return };
        match rx.try_recv() {
            Ok(Ok((bin, kept, reviews))) => {
                self.bin = bin;
                self.kept = kept;
                self.reviews = reviews.unwrap_or_else(|e| {
                    self.error = e.to_string();
                    vec![]
                });
            }
            Ok(Err(e)) => {
                self.bin.clear();
                self.reviews.clear();
                self.error = e.to_string();
            }
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => self.error = tr("未能载入恢复区，请重新扫描").into(),
        }
        self.history = None;
    }

    fn rebuild(&mut self, ds: &Dataset) {
        self.days = if self.days == 0 { 90 } else { self.days };
        self.groups = Default::default();
        // Build package suggestions from the same filtered snapshot as Home.
        // Hidden sources and old multi-link rows must retain the same keys.
        let names = ds
            .skills
            .iter()
            .filter(|s| s["blocked"] != true && !text(&s["version"]).is_empty())
            .map(|s| text(&s["slug"]))
            .collect::<HashSet<_>>();
        for entry in workbench::packages(ds) {
            let items = entry.skills;
            let mut alternative = false;
            let (tab, detail) = match entry.kind {
                Kind::Broken => {
                    let Some((i, j)) = entry.location else {
                        continue;
                    };
                    let loc = &ds.skills[i]["locations"][j];
                    alternative = names.contains(entry.slug.as_str());
                    let alt = if alternative {
                        tr("有同名来源")
                    } else {
                        tr("未见其他来源")
                    };
                    (
                        0,
                        format!(
                            "{} · {} · {alt}",
                            tr(text(&loc["agent"])),
                            tr(text(&loc["scope"]))
                        ),
                    )
                }
                Kind::Identical => {
                    let ver = text(&ds.skills[items[0]]["version"]);
                    let personal = items
                        .iter()
                        .filter(|&&i| {
                            list(&ds.skills[i]["locations"])
                                .iter()
                                .any(|l| l["scope"] == "个人" && l["link"] != true)
                        })
                        .count();
                    let scope = if personal == 0 {
                        tr("仅受保护来源").to_owned()
                    } else {
                        msg!("{personal} 个个人副本", personal)
                    };
                    (
                        1,
                        msg!("{} 份 · {scope} · {}", items.len(), scope, truncate(ver, 9)),
                    )
                }
                Kind::Divergent => {
                    let versions = items
                        .iter()
                        .map(|&i| text(&ds.skills[i]["version"]))
                        .collect::<HashSet<_>>();
                    (2, msg!("{} 个版本 · 按位置查看差异", versions.len()))
                }
                Kind::Failure => continue,
            };
            self.groups[tab].push(Group {
                id: entry.id,
                items,
                detail,
                alternative,
                position: entry.location.map(|(_, j)| j),
            });
        }
        self.assessments = idle::inspect(ds, self.days);
        self.unknown = 0;
        for a in &self.assessments {
            match a.decision {
                Decision::Used => continue,
                Decision::Unknown => {
                    self.unknown += 1;
                    continue;
                }
                Decision::Idle => {}
            }
            let i = a.index;
            let loc = &ds.skills[i]["locations"][0];
            let agent = text(&loc["agent"]);
            // This description contributes to the existing keep key. Keep its
            // wording stable when the coverage explanation or locale changes.
            let describe = || {
                let when = if let Some(seen) = a.last {
                    msg!("上次记录 {}", shown(&json!(seen)))
                } else {
                    tr("没有已知调用记录").into()
                };
                msg!(
                    "{agent} · {} 天内未见 · {when} · {}",
                    agent,
                    self.days,
                    when,
                    text(&loc["path"])
                )
            };
            let source = i18n::in_locale(Locale::Zh, describe);
            self.groups[3].push(Group {
                id: workbench::cleanup_key(ds, 3, &[i], &source),
                items: vec![i],
                detail: if i18n::current() == Locale::Zh {
                    source
                } else {
                    describe()
                },
                alternative: false,
                position: None,
            });
        }
        if self.unknown == 0 {
            self.show_unknown = false;
        }
        self.groups[1].sort_by_key(|g| {
            !g.items.iter().any(|i| {
                list(&ds.skills[*i]["locations"])
                    .iter()
                    .any(|l| l["scope"] == "个人" && l["link"] != true)
            })
        });
    }
}

fn manage_search(ui: &mut Ui, query: &mut String) -> bool {
    let width = (ui.ctx().screen_rect().width() * 0.19).clamp(168., 232.);
    let edit = ui.add(
        TextEdit::singleline(query)
            .margin(Margin {
                left: 32,
                right: 10,
                top: 10,
                bottom: 10,
            })
            .desired_width(width - 42.)
            .hint_text(tr("搜索技能"))
            .font(FontId::proportional(13.)),
    );
    glyph(
        ui.painter(),
        // TextEdit reports the inner text bounds. Paint inside its left padding.
        edit.rect.left_center() - vec2(15., 0.),
        Glyph::Search,
        pal().muted,
    );
    edit.changed()
}

pub(super) fn manage_pages(ui: &mut Ui, page: &mut usize, n: usize) {
    let pages = n.div_ceil(12).max(1);
    *page = (*page).min(pages - 1);
    ui.horizontal(|ui| {
        muted(ui, msg!("共 {n} 项", n));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled_ui(*page + 1 < pages, |ui| link(ui, tr("下一页")))
                .inner
            {
                *page += 1
            }
            muted(ui, format!("{} / {pages}", *page + 1));
            if ui
                .add_enabled_ui(*page > 0, |ui| link(ui, tr("上一页")))
                .inner
            {
                *page -= 1
            }
        });
    });
}

impl App {
    pub(super) fn show_cleanup(&mut self, tab: usize) {
        self.go(Page::Clean);
        self.nav.tab = tab.min(5);
        self.nav.focus.clear();
        self.cleanup.show_unknown = false;
        self.cleanup.query.clear();
        self.cleanup.selected.clear();
        self.cleanup.page = 0;
    }
    pub(super) fn cleanup_locations(&mut self, ids: Vec<String>) {
        self.preview_locations(ids, HashSet::new());
    }
    fn preview_locations(&mut self, ids: Vec<String>, paths: HashSet<PathBuf>) {
        if self.task.is_some() {
            self.note(tr("请等当前任务完成，再核对安装位置"));
            return;
        }
        if self.nav.page != Page::Clean {
            self.open_organizer(Page::Clean)
        }
        let db = self.db.clone();
        let ds = self.data.clone();
        self.cleanup.impact = recovery::impact::Index::read(&ds);
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            let mut targets = recovery::preview(&db, &ds.skills, &ids);
            if !paths.is_empty() {
                targets.retain(|t| t.broken && paths.contains(&t.path));
            }
            let _ = tx.send(targets);
        });
        self.cleanup.modal = Some(Overlay::Preparing(rx, None));
    }

    pub(super) fn cleanup_page(&mut self, ui: &mut Ui, bin: bool) {
        self.cleanup.refresh(&self.data, &self.db, ui.ctx());
        if self.task.is_none()
            && let Some(rx) = self.cleanup.pending.take()
        {
            self.cleanup.results = rx.try_recv().ok().filter(|r| !r.cancelled);
            if !bin
                && self
                    .cleanup
                    .results
                    .as_ref()
                    .is_some_and(|r| !r.receipts.is_empty())
            {
                self.go(Page::Bin);
                return;
            }
        }
        page_header(ui, |ui| {
            heading(
                ui,
                if bin {
                    tr("恢复区")
                } else {
                    tr("清理建议")
                },
                26.,
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if bin {
                    if self.cleanup.bin.iter().any(rechecks::actionable)
                        && self.cleanup.history.is_none()
                    {
                        ui.add_enabled_ui(self.task.is_none(), |ui| {
                            let operation = if link(ui, tr("清空恢复区")) {
                                Operation::Purge
                            } else if outline(ui, tr("全部还原")) {
                                Operation::Restore
                            } else {
                                return;
                            };
                            self.cleanup.modal = Some(Overlay::Confirm {
                                item: V::Array(
                                    self.cleanup
                                        .bin
                                        .iter()
                                        .filter(|item| rechecks::actionable(item))
                                        .cloned()
                                        .collect(),
                                ),
                                operation,
                                accepted: false,
                            });
                        });
                    }
                } else {
                    let title = tr("恢复区");
                    let width = ui
                        .painter()
                        .layout_no_wrap(title.into(), FontId::new(14., medium()), pal().text)
                        .size()
                        .x
                        + 46.;
                    if tool(
                        ui,
                        Glyph::Archive,
                        title,
                        width.max(90.),
                        false,
                        tr("查看已移除的位置"),
                    ) {
                        self.go(Page::Bin)
                    }
                }
            });
        });
        muted(
            ui,
            if bin
                && self
                    .cleanup
                    .bin
                    .iter()
                    .any(|item| item["historical"] == true)
            {
                tr("恢复前的记录只供查阅。批量操作仅处理当前工作台移入的项目。")
            } else if bin {
                tr("恢复到原位置。如果同名位置已被占用，会保留双方内容。")
            } else {
                tr("每项建议都可以先核对影响范围，再决定是否移除。")
            },
        );
        ui.add_space(17.);
        if !self.cleanup.error.is_empty() {
            ui.colored_label(pal().bad, tr(&self.cleanup.error));
        }
        self.feedback(ui);
        if let Some(outcome) = &self.cleanup.results {
            let mut dismiss = false;
            let mut review = false;
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    if outcome.skipped.is_empty() {
                        pal().accent
                    } else {
                        pal().warn
                    },
                    msg!(
                        "成功 {} 项    跳过 {} 项",
                        outcome.done,
                        outcome.skipped.len()
                    ),
                );
                if !outcome.skipped.is_empty() && link(ui, tr("复制原因")) {
                    ui.ctx().copy_text(outcome.skipped.join("\n"))
                }
                review = !outcome.receipts.is_empty() && link(ui, tr("查看复查记录"));
                dismiss = link(ui, tr("收起"))
            });
            if let Some(error) = outcome.skipped.first() {
                ui.add(Label::new(RichText::new(error).size(13.).color(pal().warn)).truncate())
                    .on_hover_text(outcome.skipped.join("\n"));
            }
            if dismiss || review {
                self.cleanup.results = None;
            }
            if review {
                self.show_cleanup(5);
                return;
            }
        }
        if self.cleanup.history.is_some() {
            ui.spinner();
        } else if bin {
            self.bin_rows(ui)
        } else {
            self.cleanup_groups(ui)
        }
        self.cleanup_overlay(ui.ctx());
    }

    fn cleanup_groups(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            let mut retained = 0;
            for (i, name) in NAMES.map(tr).iter().enumerate() {
                let groups = &self.cleanup.groups[i];
                let n = groups
                    .iter()
                    .filter(|g| !self.cleanup.kept.contains(&g.id))
                    .count();
                retained += groups.len() - n;
                if tab(ui, &format!("{name}  {n}"), self.nav.tab == i) {
                    self.nav.tab = i;
                    self.nav.focus.clear();
                    self.cleanup.show_unknown = false;
                    self.cleanup.selected.clear();
                    self.cleanup.page = 0;
                }
            }
            if tab(ui, &msg!("已保留  {retained}", retained), self.nav.tab == 4) {
                self.nav.tab = 4;
                self.nav.focus.clear();
                self.cleanup.selected.clear();
                self.cleanup.page = 0;
            }
            if tab(
                ui,
                &msg!("复查记录  {}", self.cleanup.reviews.len()),
                self.nav.tab == 5,
            ) {
                self.nav.tab = 5;
                self.nav.focus.clear();
                self.cleanup.selected.clear();
                self.cleanup.page = 0;
                self.cleanup.query.clear();
            }
        });
        ui.add_space(9.);
        if self.nav.tab == 5 {
            self.recheck_rows(ui);
            return;
        }
        if !self.nav.focus.is_empty() && link(ui, tr("显示全部建议")) {
            self.nav.focus.clear();
            self.cleanup.selected.clear();
            self.cleanup.page = 0;
        }
        let current = self.nav.tab.min(4);
        if current == 3 {
            if let Some(task) = &self.task {
                let paused = task.progress.paused.load(Ordering::Acquire);
                if paused || task.title == "扫描本机" {
                    if matches!(self.cleanup.modal, Some(Overlay::Coverage(_))) {
                        self.cleanup.modal = None;
                    }
                    if paused {
                        muted(ui, tr("扫描已暂停，恢复并完成扫描后再核对。"));
                    } else {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            muted(ui, tr("扫描本机"));
                        });
                    }
                    return;
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                for days in [30, 90, 180, 365] {
                    if small_btn(ui, &msg!("近 {days} 天", days), self.cleanup.days == days) {
                        self.cleanup.days = days;
                        self.cleanup.page = 0;
                        self.cleanup.rebuild(&self.data);
                    }
                }
                let range = match self.data.config["days"].as_i64().unwrap_or(0) {
                    -1 => tr("全部历史").into(),
                    0 => tr("仅目录").into(),
                    n => msg!("近 {n} 天", n),
                };
                muted(ui, msg!("会话范围 · {range}", range));
                if link(ui, tr("数据源")) {
                    self.go(Page::Settings);
                    self.nav.tab = 0;
                }
            });
            if self.coverage_notice(ui) {
                return;
            }
        }
        let ds = self.data.clone();
        let needle = self.cleanup.query.trim().to_lowercase();
        let rows = self
            .cleanup
            .groups
            .iter()
            .enumerate()
            .filter(|(kind, _)| current == 4 || *kind == current)
            .flat_map(|(kind, groups)| groups.iter().map(move |g| (kind, g)))
            .filter(|(_, g)| self.cleanup.kept.contains(&g.id) == (current == 4))
            .filter(|(_, g)| self.nav.focus.is_empty() || g.id == self.nav.focus)
            .filter(|(_, g)| {
                needle.is_empty()
                    || g.detail.to_lowercase().contains(&needle)
                    || g.items.iter().any(|i| {
                        let s = &ds.skills[*i];
                        title(s).to_lowercase().contains(&needle)
                            || text(&s["slug"]).to_lowercase().contains(&needle)
                            || list(&s["locations"])
                                .iter()
                                .any(|l| text(&l["path"]).to_lowercase().contains(&needle))
                    })
            })
            .collect::<Vec<_>>();
        // A toolbar navigation can change the active category without clicking its tab.
        self.cleanup
            .selected
            .retain(|id| rows.iter().any(|(_, g)| *id == g.id));
        let mut keep: Option<Vec<String>> = None;
        let mut unkeep = None;
        let mut preview = None;
        let mut paths = HashSet::new();
        let mut restrict_broken = |g: &Group| {
            if let Some(j) = g.position {
                paths.insert(PathBuf::from(text(
                    &ds.skills[g.items[0]]["locations"][j]["path"],
                )));
            }
        };
        let mut register = None;
        let mut compare = None;
        let mut coverage = None;
        let mut open = None;
        let mut archive = None;
        let allow = self.task.is_none() && self.cleanup.history.is_none();
        self.cleanup.page = self.cleanup.page.min(rows.len().saturating_sub(1) / 12);
        let start = self.cleanup.page * 12;
        let page = &rows[start..(start + 12).min(rows.len())];
        // Reserve the search box first so a long hint wraps in the space to its left.
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 36.),
            Layout::right_to_left(Align::Center),
            |ui| {
                if manage_search(ui, &mut self.cleanup.query) {
                    self.nav.focus.clear();
                    self.cleanup.page = 0;
                    self.cleanup.selected.clear();
                }
                ui.with_layout(
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| {
                        if current <= 1 && !page.is_empty() {
                            let mut all = page
                                .iter()
                                .all(|(_, g)| self.cleanup.selected.contains(&g.id));
                            if ui.checkbox(&mut all, tr("选择本页")).changed() {
                                for (_, g) in page {
                                    if all {
                                        self.cleanup.selected.insert(g.id.clone());
                                    } else {
                                        self.cleanup.selected.remove(&g.id);
                                    }
                                }
                            }
                        }
                        if self.cleanup.selected.is_empty() {
                            if current != 3 || !rows.is_empty() {
                                muted(ui, tr(HINTS[current]));
                            }
                        } else {
                            ui.add_enabled_ui(allow, |ui| {
                                if link(ui, tr("取消选择")) {
                                    self.cleanup.selected.clear();
                                } else if link(ui, tr("保留所选")) {
                                    keep = Some(self.cleanup.selected.iter().cloned().collect());
                                } else if primary(
                                    ui,
                                    &msg!("查看范围  {}", self.cleanup.selected.len()),
                                ) {
                                    preview = Some(
                                        rows.iter()
                                            .filter(|(_, g)| self.cleanup.selected.contains(&g.id))
                                            .flat_map(|(_, g)| {
                                                restrict_broken(g);
                                                g.items
                                                    .iter()
                                                    .map(|i| text(&ds.skills[*i]["id"]).to_owned())
                                            })
                                            .collect(),
                                    );
                                }
                            });
                        }
                    },
                );
            },
        );
        ui.add_space(3.);
        if rows.is_empty() {
            ui.add_space(50.);
            ui.vertical_centered(|ui| {
                let (title, desc) = if !needle.is_empty() {
                    (tr("没有匹配的建议"), tr("换个关键词，或检查其他分类。"))
                } else if current == 3 {
                    (
                        tr("暂没有可判断的候选项"),
                        tr("需要足够的观测时间，且对应 Agent 的会话覆盖所选窗口。"),
                    )
                } else if current == 4 {
                    (
                        tr("还没有保留的建议"),
                        tr("选择保留后，该项建议会出现在这里。"),
                    )
                } else {
                    (tr("没有待处理项"), tr("其他分类仍可查看。"))
                };
                sub(ui, title);
                muted(ui, desc);
            });
            return;
        }
        let row_height = if current <= 2 { 82. } else { 56. };
        ScrollArea::vertical()
            .id_salt(("clean", current, start, &needle))
            .max_height((ui.available_height() - 42.).max(72.))
            .auto_shrink([false; 2])
            .show_rows(ui, row_height, page.len(), |ui, range| {
                for row in range {
                    let (kind, g) = page[row];
                    let s = &ds.skills[g.items[0]];
                    let id = text(&s["id"]);
                    ui.push_id(&g.id, |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), row_height),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                if current <= 1 {
                                    let val = self.cleanup.selected.contains(&g.id);
                                    let (r, response) =
                                        ui.allocate_exact_size(vec2(22., 25.), Sense::hover());
                                    if matrix::check_cell(
                                        ui,
                                        response.id.with("check"),
                                        r.left_center() + vec2(8., 0.),
                                        val,
                                        tr("选择此项"),
                                    ) {
                                        if !val {
                                            self.cleanup.selected.insert(g.id.clone());
                                        } else {
                                            self.cleanup.selected.remove(&g.id);
                                        }
                                    }
                                }
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(30., 30.), Sense::hover());
                                tile(ui.painter(), rect, text(&s["slug"]));
                                let alt = g.alternative;
                                let actions = if matches!(current, 1..=3) {
                                    let labels: &[&str] = match current {
                                        1 => &[tr("查看范围"), tr("比较整包"), tr("保留")],
                                        2 => &[tr("比较版本"), tr("查看"), tr("保留")],
                                        _ => &[tr("归档"), tr("查看"), tr("覆盖详情"), tr("保留")],
                                    };
                                    labels
                                        .iter()
                                        .map(|label| {
                                            ui.painter()
                                                .layout_no_wrap(
                                                    (*label).to_owned(),
                                                    FontId::proportional(14.),
                                                    pal().text,
                                                )
                                                .size()
                                                .x
                                        })
                                        .sum::<f32>()
                                        + if current == 3 { 120. } else { 91. }
                                } else if alt {
                                    292.
                                } else {
                                    212.
                                };
                                let width = (ui.available_width() - actions).max(100.);
                                ui.allocate_ui_with_layout(
                                    vec2(width, row_height - 14.),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.;
                                        ui.add(Label::new(em(title(s), 14.)).truncate())
                                            .on_hover_text(text(&s["slug"]));
                                        let detail = if let Some(j) = g.position {
                                            list(&s["locations"])
                                                .get(j)
                                                .map(|l| display_path(&self.db, text(&l["path"])))
                                                .unwrap_or_else(|| g.detail.clone())
                                        } else {
                                            g.detail.clone()
                                        };
                                        ui.add(
                                            Label::new(
                                                RichText::new(&detail).color(pal().muted).size(13.),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(format!("{}\n{detail}", g.detail));
                                        if current <= 2
                                            && g.items.iter().any(|&i| {
                                                list(&self.data.skills[i]["locations"])
                                                    .iter()
                                                    .enumerate()
                                                    .any(|(position, loc)| {
                                                        g.position.is_none_or(|j| j == position)
                                                            && recovery::recheck::supported(
                                                                &self.db, loc,
                                                            )
                                                            && loc["blocked"] != true
                                                            && (loc["broken"] == true)
                                                                == (kind == 0)
                                                    })
                                            })
                                            && ui
                                                .add_enabled(
                                                    allow,
                                                    Button::new(
                                                        RichText::new(tr("标记为待复查"))
                                                            .size(13.)
                                                            .color(pal().accent),
                                                    )
                                                    .frame(false)
                                                    .truncate(),
                                                )
                                                .on_hover_text(tr("只登记所选位置，不移动文件。"))
                                                .clicked()
                                        {
                                            register = Some((kind, g.items.clone(), g.position));
                                        }
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if current == 4 {
                                        if ui
                                            .add_enabled_ui(allow, |ui| outline(ui, tr("取消保留")))
                                            .inner
                                        {
                                            unkeep = Some(g.id.clone())
                                        }
                                        muted(ui, tr(NAMES[kind]));
                                        return;
                                    }
                                    match kind {
                                        2 => {
                                            if outline(ui, tr("比较版本")) {
                                                compare = Some(g.items.clone());
                                            }
                                            if link(ui, tr("查看")) {
                                                open = Some((id.to_owned(), 2))
                                            }
                                        }
                                        3 => {
                                            if link(ui, tr("覆盖详情")) {
                                                coverage = Some(g.items[0]);
                                            }
                                            if ui
                                                .add_enabled_ui(allow, |ui| outline(ui, tr("归档")))
                                                .inner
                                            {
                                                archive = Some(id.to_owned())
                                            }
                                            if link(ui, tr("查看")) {
                                                open = Some((id.to_owned(), 0))
                                            }
                                        }
                                        _ => {
                                            if ui
                                                .add_enabled_ui(allow, |ui| {
                                                    outline(ui, tr("查看范围"))
                                                })
                                                .inner
                                            {
                                                restrict_broken(g);
                                                preview = Some(
                                                    g.items
                                                        .iter()
                                                        .map(|i| {
                                                            text(&ds.skills[*i]["id"]).to_owned()
                                                        })
                                                        .collect(),
                                                );
                                            }
                                        }
                                    }
                                    if kind == 1 && link(ui, tr("比较整包")) {
                                        compare = Some(g.items.clone());
                                    }
                                    if ui.add_enabled_ui(allow, |ui| link(ui, tr("保留"))).inner {
                                        keep = Some(vec![g.id.clone()])
                                    }
                                    if alt {
                                        muted(ui, tr("另有同名来源"))
                                    }
                                });
                            },
                        );
                    });
                    ui.painter().hline(
                        ui.min_rect().x_range(),
                        ui.cursor().top() - 3.,
                        Stroke::new(1_f32, pal().line),
                    );
                }
            });
        manage_pages(ui, &mut self.cleanup.page, rows.len());
        if let Some(keys) = keep {
            match recovery::keep(&self.db, &keys) {
                Ok(()) => {
                    self.cleanup.selected.clear();
                    self.cleanup.kept.extend(keys);
                    self.nav.focus.clear();
                    self.home.sync_kept(&self.cleanup.kept);
                }
                Err(e) => self.note(e.to_string()),
            }
        }
        if let Some(key) = unkeep {
            match recovery::unkeep(&self.db, &key) {
                Ok(()) => {
                    self.cleanup.kept.remove(&key);
                    self.home.sync_kept(&self.cleanup.kept);
                }
                Err(e) => self.note(e.to_string()),
            }
        }
        if let Some(id) = archive {
            self.edit_categories(Change::Archive(&[id], true), tr("已归档，保留原位置"));
        }
        if let Some((id, tab)) = open {
            self.go(Page::Library);
            if self
                .data
                .skills
                .iter()
                .any(|s| s["id"] == id && s["archived"] == true)
            {
                self.nav.filter = "已归档".into()
            }
            self.nav.id = id;
            self.nav.tab = tab;
        }
        if let Some((kind, items, position)) = register {
            self.choose_original(kind, &items, position);
        }
        if let Some(i) = coverage {
            self.cleanup.modal = Some(Overlay::Coverage(i));
        }
        if let Some(ids) = compare {
            self.compare_installs(&ids, None)
        }
        if let Some(ids) = preview {
            self.preview_locations(ids, paths)
        }
    }

    fn bin_rows(&mut self, ui: &mut Ui) {
        if self.cleanup.bin.is_empty() {
            ui.add_space((ui.available_height() * 0.29).min(212.));
            ui.vertical_centered(|ui| {
                let (rect, _) = ui.allocate_exact_size(vec2(46., 46.), Sense::hover());
                ui.painter().rect_filled(rect, 13., pal().soft);
                glyph(ui.painter(), rect.center(), Glyph::Archive, pal().muted);
                ui.add_space(6.);
                sub(ui, tr("恢复区是空的"));
                muted(ui, tr("从清理建议或技能库移除的副本和链接会暂存在这里。"));
                ui.add_space(8.);
                if outline(ui, tr("查看清理建议")) {
                    self.show_cleanup(0)
                }
            });
            return;
        }
        muted(
            ui,
            msg!("{} 项 · 仅本机保留，不自动清空", self.cleanup.bin.len()),
        );
        ui.add_space(8.);
        let mut choice = None;
        let mut review = None;
        let mut rescan = false;
        ScrollArea::vertical()
            .id_salt("recovery-items")
            .auto_shrink([false; 2])
            .show_rows(ui, 110., self.cleanup.bin.len(), |ui, range| {
                for i in range {
                    let item = &self.cleanup.bin[i];
                    let slug = text(&item["slug"]);
                    ui.push_id(text(&item["op"]), |ui| {
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), 109.),
                            Layout::left_to_right(Align::Center),
                            |ui| {
                                let (rect, _) =
                                    ui.allocate_exact_size(vec2(34., 34.), Sense::hover());
                                tile(ui.painter(), rect, slug);
                                let path = display_path(&self.db, text(&item["path"]));
                                let w = (ui.available_width() - 278.).max(160.);
                                ui.allocate_ui_with_layout(
                                    vec2(w, 100.),
                                    Layout::top_down(Align::Min),
                                    |ui| {
                                        ui.spacing_mut().item_spacing.y = 3.;
                                        ui.add(Label::new(em(slug, 16.)).truncate())
                                            .on_hover_text(slug);
                                        ui.add(
                                            Label::new(
                                                RichText::new(&path).size(13.).color(pal().muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(path);
                                        let meta = format!(
                                            "{}  ·  {}  ·  {}",
                                            tr(text(&item["agent"])),
                                            tr(text(&item["action"])),
                                            shown(&item["time"])
                                        );
                                        ui.add(
                                            Label::new(
                                                RichText::new(&meta).size(13.).color(pal().muted),
                                            )
                                            .truncate(),
                                        )
                                        .on_hover_text(meta);
                                        if item["historical"] != true && item["check"].is_object() {
                                            ui.horizontal(|ui| {
                                                rechecks::status(ui, item);
                                                if rechecks::can_run(item)
                                                    && ui
                                                        .add_enabled_ui(self.task.is_none(), |ui| {
                                                            link(ui, tr("复查原位置"))
                                                        })
                                                        .inner
                                                {
                                                    review = Some(item.clone());
                                                }
                                            });
                                        }
                                    },
                                );
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    if item["historical"] == true {
                                        muted(ui, tr("恢复前记录 · 只读"));
                                        return;
                                    }
                                    if !rechecks::actionable(item) {
                                        if item["stamp"]["raw"].is_null()
                                            && ui
                                                .add_enabled_ui(self.task.is_none(), |ui| {
                                                    outline(ui, tr("恢复到草稿"))
                                                })
                                                .inner
                                        {
                                            choice = Some((item.clone(), Operation::Draft));
                                        }
                                        rescan |= ui
                                            .add_enabled_ui(self.task.is_none(), |ui| {
                                                link(ui, tr("重新扫描"))
                                            })
                                            .inner;
                                        return;
                                    }
                                    ui.add_enabled_ui(self.task.is_none(), |ui| {
                                        if ui
                                            .add(
                                                Button::new(
                                                    RichText::new(tr("永久删除"))
                                                        .size(14.)
                                                        .color(pal().bad),
                                                )
                                                .frame(false),
                                            )
                                            .clicked()
                                        {
                                            choice = Some((item.clone(), Operation::Purge))
                                        }
                                        if outline(ui, tr("还原")) {
                                            choice = Some((item.clone(), Operation::Restore))
                                        }
                                    });
                                });
                            },
                        );
                    });
                    ui.painter().hline(
                        ui.min_rect().x_range(),
                        ui.cursor().top() - 3.,
                        Stroke::new(1_f32, pal().line),
                    );
                }
            });
        if let Some(item) = review {
            self.run_recheck(item);
        } else if rescan {
            self.scan();
        }
        if let Some((item, operation)) = choice {
            self.cleanup.modal = Some(Overlay::Confirm {
                item,
                operation,
                accepted: false,
            });
        }
    }

    fn cleanup_overlay(&mut self, ctx: &Context) {
        let Some(mut overlay) = self.cleanup.modal.take() else {
            return;
        };
        if let Overlay::Preparing(rx, previous) = &overlay {
            match rx.try_recv() {
                Ok(rows) => {
                    let chosen = rows
                        .iter()
                        .filter(|r| {
                            r.allowed()
                                && previous
                                    .as_ref()
                                    .map_or(rows.len() == 1 || r.broken, |selection| {
                                        selection.contains(&r.path)
                                    })
                        })
                        .map(|r| r.path.clone())
                        .collect();
                    overlay = Overlay::Positions(rows, chosen);
                }
                Err(TryRecvError::Empty) => ctx.request_repaint_after(Duration::from_millis(60)),
                Err(_) => {
                    self.note(tr("预览已中断，请重新核对位置"));
                    return;
                }
            }
        }
        let mut cancel = false;
        let mut execute = false;
        let mut check = None;
        let drawer = matches!(overlay, Overlay::Positions(..));
        let id = Id::new(("cleanup-preview", drawer));
        let modal = if drawer {
            Modal::new(id).area(Modal::default_area(id).anchor(Align2::RIGHT_CENTER, Vec2::ZERO))
        } else {
            Modal::new(id)
        };
        let modal = modal
            .backdrop_color(C::from_rgba_unmultiplied(12, 32, 25, 72))
            .frame(
                Frame::window(&ctx.style())
                    .inner_margin(23)
                    .corner_radius(if drawer { 0 } else { 15 }),
            )
            .show(ctx, |ui| {
                ui.set_width(565.);
                if drawer {
                    ui.set_height(ctx.screen_rect().height() - 46.);
                } else {
                    ui.set_max_height(ctx.screen_rect().height() - 46.);
                }
                match &mut overlay {
                    Overlay::Register(picker) => {
                        (execute, cancel) = picker.show(ui, &self.db, &self.data);
                    }
                    Overlay::Coverage(index) => {
                        cancel = self.coverage_details(ui, *index);
                    }
                    Overlay::Preparing(..) => {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            sub(ui, tr("正在核对位置与内容…"));
                        });
                        muted(ui, tr("检查期间可以取消，不会改动任何文件。"));
                        cancel = link(ui, tr("取消"));
                    }
                    Overlay::Positions(rows, selected) => {
                        (execute, cancel) = self.show_positions(ui, rows, selected, &mut check);
                    }
                    Overlay::Confirm {
                        item,
                        operation,
                        accepted,
                    } => {
                        (execute, cancel) = self.show_confirmation(ui, item, operation, accepted);
                    }
                }
            });
        if cancel || modal.should_close() {
            return;
        }
        if let Some((index, source)) = check
            && let Overlay::Positions(mut rows, selected) = overlay
        {
            let db = self.db.clone();
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                rows[index].check_once(&db, &source);
                let _ = tx.send(rows);
            });
            self.cleanup.modal = Some(Overlay::Preparing(rx, Some(selected)));
            return;
        }
        if !execute {
            self.cleanup.modal = Some(overlay);
            return;
        }
        match overlay {
            Overlay::Preparing(..) | Overlay::Coverage(_) => (),
            Overlay::Register(picker) => {
                self.register_original(picker);
            }
            Overlay::Positions(rows, selected) => {
                let targets = rows
                    .into_iter()
                    .filter(|r| selected.contains(&r.path))
                    .collect::<Vec<_>>();
                let (tx, rx) = channel();
                self.cleanup.pending = Some(rx);
                self.cleanup.results = None;
                self.cleanup.selected.clear();
                self.task(tr("移入恢复区"), move |db, p| {
                    let result = recovery::remove_with_progress(&db, &targets, &p)?;
                    if result.cancelled {
                        let _ = tx.send(result);
                        return Ok(tr("操作已取消").into());
                    }
                    let msg = msg!(
                        "已移入恢复区 {} 项，跳过 {} 项",
                        result.done,
                        result.skipped.len()
                    );
                    let moved = result.done > 0;
                    let _ = tx.send(result);
                    if moved && db.inventory().is_err() {
                        return Ok(tr("操作已完成，索引刷新失败，请重新扫描").into());
                    }
                    Ok(msg)
                });
            }
            Overlay::Confirm {
                item,
                operation,
                accepted,
            } => {
                let (tx, rx) = channel();
                self.cleanup.pending = Some(rx);
                self.cleanup.results = None;
                self.task(tr("核实恢复区内容"), move |db, p| {
                    if let Some(items) = item.as_array() {
                        let purge = operation == Operation::Purge;
                        anyhow::ensure!(!purge || accepted, "{}", tr("未确认永久删除"));
                        let mut failed = Vec::new();
                        p.total.store(items.len(), Ordering::Release);
                        for (index, entry) in items.iter().enumerate() {
                            let result = if purge {
                                recovery::purge_with_progress(&db, entry, &p)
                            } else {
                                recovery::restore_with_progress(&db, entry, false, &p)
                            };
                            if p.stop.load(Ordering::Acquire)
                                && !p.committing.load(Ordering::Acquire)
                            {
                                return Ok(tr("操作已取消").into());
                            }
                            p.done.store(index + 1, Ordering::Release);
                            if let Err(error) = result {
                                failed.push(format!(
                                    "{} · {} · {}",
                                    text(&entry["slug"]),
                                    display_path(&db, text(&entry["path"])),
                                    tr(&error.to_string())
                                ))
                            }
                        }
                        let mut msg = msg!(
                            "已{} {} 项",
                            if purge {
                                tr("永久删除")
                            } else {
                                tr("还原")
                            },
                            items.len() - failed.len()
                        );
                        if let Some(first) = failed.first() {
                            msg.push_str(&msg!("，跳过 {} 项 · {first}", failed.len(), first));
                        }
                        let count = items.len() - failed.len();
                        let _ = tx.send(Batch {
                            done: count,
                            skipped: failed,
                            ..Default::default()
                        });
                        if !purge && count > 0 && db.inventory().is_err() {
                            return Ok(tr("操作已完成，索引刷新失败，请重新扫描").into());
                        }
                        return Ok(msg);
                    }
                    if operation == Operation::Purge {
                        anyhow::ensure!(accepted, "{}", tr("未确认永久删除"));
                        recovery::purge_with_progress(&db, &item, &p)?;
                        Ok(tr("已从恢复区永久删除").into())
                    } else {
                        recovery::restore_with_progress(
                            &db,
                            &item,
                            operation == Operation::Draft,
                            &p,
                        )?;
                        if db.inventory().is_err() {
                            return Ok(tr("操作已完成，索引刷新失败，请重新扫描").into());
                        }
                        Ok(if operation == Operation::Draft {
                            tr("已恢复到独立草稿")
                        } else {
                            tr("已还原到原位置")
                        }
                        .into())
                    }
                });
            }
        }
    }

    fn show_confirmation(
        &self,
        ui: &mut Ui,
        item: &V,
        operation: &mut Operation,
        accepted: &mut bool,
    ) -> (bool, bool) {
        let mut execute = false;
        let mut cancel = false;
        let link_item = item["stamp"]["raw"].is_string();
        let purge = *operation == Operation::Purge;
        let batch = item.is_array();
        sub(
            ui,
            if batch && purge {
                tr("永久删除以下所有项目？")
            } else if batch {
                tr("还原以下所有项目？")
            } else if purge {
                tr("永久删除这一项？")
            } else {
                tr("还原到哪里？")
            },
        );
        ui.add_space(10.);
        ScrollArea::vertical()
            .id_salt(("confirm-path", text(&item["path"])))
            .max_height((ui.ctx().screen_rect().height() - 340.).max(150.))
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if let Some(items) = item.as_array() {
                    for entry in items {
                        ui.add(Label::new(em(text(&entry["slug"]), 14.)).truncate());
                        let path = display_path(&self.db, text(&entry["path"]));
                        ui.add(
                            Label::new(RichText::new(&path).color(pal().muted).size(13.))
                                .truncate(),
                        )
                        .on_hover_text(path);
                        ui.separator();
                    }
                    return;
                }
                panel().show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(em(text(&item["slug"]), 16.));
                    paragraph(ui, &display_path(&self.db, text(&item["path"])), 14., 21.);
                    if link_item {
                        muted(
                            ui,
                            format!("→ {}", display_path(&self.db, text(&item["stamp"]["raw"]))),
                        );
                    }
                });
            });
        ui.add_space(9.);
        if purge {
            ui.colored_label(
                pal().bad,
                if batch {
                    tr("仅删除清单中的恢复区内容，保留其他位置与远端备份。")
                } else if link_item {
                    tr("只清除恢复区的链接，不触碰目标。")
                } else {
                    tr("将清除恢复区的这份文件。保留其他位置与远端备份。")
                },
            );
            ui.checkbox(accepted, tr("我了解此操作无法撤销"));
        } else if batch {
            muted(ui, tr("原位置占用或内容有变时，保留在恢复区供逐项核对。"));
        } else if link_item {
            muted(ui, tr("只还原原始链接。若目标缺失，恢复后仍会显示断链。"));
        } else {
            if rechecks::actionable(item) {
                ui.radio_value(
                    operation,
                    Operation::Restore,
                    tr("原安装位置　若已占用则停止"),
                );
            }
            ui.radio_value(
                operation,
                Operation::Draft,
                tr("另存为独立草稿　保留现有安装"),
            );
        }
        ui.add_space(12.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            execute = ui
                .add_enabled_ui(self.task.is_none() && (!purge || *accepted), |ui| {
                    if purge {
                        ui.add(
                            Button::new(RichText::new(tr("永久删除")).color(pal().on))
                                .fill(pal().bad)
                                .min_size(vec2(96., 36.)),
                        )
                        .clicked()
                    } else {
                        primary(
                            ui,
                            if *operation == Operation::Draft {
                                tr("恢复到草稿")
                            } else {
                                tr("确认还原")
                            },
                        )
                    }
                })
                .inner;
            cancel = outline(ui, tr("取消"));
        });

        (execute, cancel)
    }
    fn reference_menu(&self, ui: &mut Ui, row: &Target) -> Option<PathBuf> {
        let refs = &row.references;
        if refs.confirmed.is_empty() && refs.pending.is_empty() {
            return None;
        }
        let mut selected = None;
        let label = msg!(
            "查看引用 · 已确认 {} · 待核实 {}",
            refs.confirmed.len(),
            refs.pending.len()
        );
        ui.menu_button(label, |ui| {
            ui.set_width(412.);
            muted(
                ui,
                tr("仅核对所选链接的属性和指向，移动前再次核对。不会开启来源。"),
            );
            ScrollArea::vertical().max_height(182.).show(ui, |ui| {
                for (paths, pending) in [(&refs.pending, true), (&refs.confirmed, false)] {
                    for path in paths {
                        let short = display_path(&self.db, &path.to_string_lossy());
                        ui.add(Label::new(RichText::new(short).size(13.)).wrap());
                        if pending {
                            if link(ui, tr("单次补查此处")) {
                                selected = Some(path.clone());
                                ui.close_menu();
                            }
                        } else {
                            muted(ui, tr("仍指向此实体"));
                        }
                        ui.separator();
                    }
                }
            });
        });
        selected
    }

    fn show_positions(
        &self,
        ui: &mut Ui,
        rows: &mut [Target],
        selected: &mut HashSet<PathBuf>,
        check: &mut Option<(usize, PathBuf)>,
    ) -> (bool, bool) {
        sub(ui, tr("核对安装位置"));
        let config = &self.data.config;
        let project = if myskills::access::enabled(config, "project") {
            tr("含项目目录")
        } else {
            tr("项目已关闭")
        };
        let disabled = list(&config["noDirs"]).len() + list(&config["disabledRoots"]).len();
        muted(
            ui,
            msg!(
                "核对已启用的目录 · {project} · 另有 {disabled} 个停用来源",
                project,
                disabled
            ),
        );
        muted(
            ui,
            tr("只移动勾选的位置。同名观测按端汇总，无法定位到具体副本。"),
        );
        let eligible = rows.iter().filter(|r| r.allowed()).count();
        if eligible > 1 {
            let mut all = selected.len() == eligible;
            if ui
                .checkbox(&mut all, msg!("按位置全选 {eligible} 项", eligible))
                .changed()
            {
                selected.clear();
                if all {
                    selected.extend(rows.iter().filter(|r| r.allowed()).map(|r| r.path.clone()))
                }
            }
        }
        ui.add_space(6.);
        let max = (ui.ctx().screen_rect().height() - 355.).max(158.);
        ScrollArea::vertical()
            .id_salt("preview-locations")
            .max_height(max)
            .auto_shrink([false, true])
            .show_rows(ui, 161., rows.len(), |ui, range| {
                for index in range {
                    let row = &mut rows[index];
                    ui.push_id(index, |ui| {
                        let mut on = selected.contains(&row.path);
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), 161.),
                            Layout::top_down(Align::Min),
                            |ui| {
                                ui.spacing_mut().item_spacing.y = 2.;
                                let mut label = |ui: &mut Ui| {
                                    let select = ui
                                        .add_enabled(
                                            row.allowed(),
                                            Checkbox::new(
                                                &mut on,
                                                em(truncate(&row.slug, 22), 15.),
                                            ),
                                        )
                                        .on_hover_text(&row.slug);
                                    if select.changed() {
                                        if on {
                                            selected.insert(row.path.clone());
                                        } else {
                                            selected.remove(&row.path);
                                        }
                                    }
                                    muted(ui, &row.agent);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        ui.colored_label(
                                            if row.allowed() {
                                                pal().accent
                                            } else {
                                                pal().muted
                                            },
                                            if row.allowed() {
                                                row.action
                                            } else {
                                                tr("保留")
                                            },
                                        );
                                    });
                                };
                                ui.horizontal(&mut label);
                                let line = |ui: &mut Ui, t: String, c: C| {
                                    ui.add(
                                        Label::new(RichText::new(&t).size(13.).color(c))
                                            .truncate()
                                            .selectable(true),
                                    )
                                    .on_hover_text(t);
                                };
                                line(
                                    ui,
                                    display_path(&self.db, &row.path.to_string_lossy()),
                                    pal().muted,
                                );
                                let info = self.cleanup.impact.get(&row.agent, &row.slug);
                                let projects = info
                                    .map(|r| {
                                        r.projects.iter().cloned().collect::<Vec<_>>().join("、")
                                    })
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or_else(|| tr("项目未知").into());
                                let last = match info {
                                    Some(r) if r.last.is_some() => {
                                        let ver = match row.version() {
                                            Some(v) if !r.version.is_empty() && v == r.version => {
                                                tr("同版")
                                            }
                                            Some(_) if !r.version.is_empty() => tr("其他版本"),
                                            _ => tr("版本未知"),
                                        };
                                        msg!(
                                            "同名观测 · {} {} · {ver}",
                                            shown(&json!(r.last)),
                                            r.kind,
                                            ver
                                        )
                                    }
                                    Some(_) => tr("同名观测 · 时间未知").into(),
                                    _ => tr("本端没有可核验的加载或读取记录").into(),
                                };
                                line(ui, format!("{last} · {projects}"), pal().muted);
                                let recovery = if !row.allowed() {
                                    msg!(
                                        "受影响入口 · {} 个已确认，{} 个待核实",
                                        row.references.confirmed.len(),
                                        row.references.pending.len()
                                    )
                                } else if row.is_link() {
                                    tr("仅移走此链接，可还原原指向。不会修复已失效的目标。")
                                        .to_owned()
                                } else {
                                    tr("移入恢复区后可还原到空位置，也可另存草稿。").to_owned()
                                };
                                line(ui, recovery, pal().muted);
                                if !row.allowed() {
                                    line(ui, row.problem.clone(), pal().warn);
                                    if let Some(source) = self.reference_menu(ui, row) {
                                        *check = Some((index, source));
                                    }
                                } else if let Some(raw) = row.link_destination() {
                                    line(
                                        ui,
                                        format!("→ {}", display_path(&self.db, raw)),
                                        if row.broken { pal().warn } else { pal().muted },
                                    );
                                    if let Some(alt) = &row.alternative {
                                        line(
                                            ui,
                                            msg!(
                                                "同名来源 · {}（保留）",
                                                display_path(&self.db, alt)
                                            ),
                                            pal().accent,
                                        );
                                    }
                                } else if let Some(version) = row.version() {
                                    line(
                                        ui,
                                        msg!(
                                            "包指纹　{} · 已排除 {} 项历史引用",
                                            truncate(version, 14),
                                            row.references.cleared
                                        ),
                                        pal().muted,
                                    );
                                }
                                if row.allowed() && !row.is_link() && row.other_copies() > 0 {
                                    let label = msg!(
                                        "另有 {} 份同版副本 · 我确认此处多余",
                                        row.other_copies()
                                    );
                                    ui.add_enabled(
                                        on,
                                        Checkbox::new(
                                            &mut row.confirmed_redundant,
                                            RichText::new(label).size(13.),
                                        ),
                                    )
                                    .on_hover_text(tr(
                                        "可选。只记录这次判断，同名观测无法证明使用的是哪一份。",
                                    ));
                                }
                            },
                        );
                    });
                    ui.painter().hline(
                        ui.min_rect().x_range(),
                        ui.cursor().top() - 2.,
                        Stroke::new(1_f32, pal().line),
                    );
                }
            });
        let duplicate = rows.iter().any(|r| recovery::removes_group(r, selected));
        let files = rows
            .iter()
            .filter(|r| selected.contains(&r.path) && !r.is_link())
            .count();
        if duplicate {
            ui.colored_label(pal().warn, tr("同一内容的副本已全部勾选，请至少保留一份。"));
        } else if files > 0 {
            ui.colored_label(
                pal().warn,
                msg!(
                    "包含 {files} 份实体文件。尚未确认备份，移除后该端可能无法继续调用。",
                    files
                ),
            );
        } else if !selected.is_empty() {
            muted(
                ui,
                tr("只移动所选链接本身。原目标、其他入口和同名来源均保留。"),
            );
        } else if eligible == 0 {
            muted(
                ui,
                tr("没有可直接操作的位置。可保留原状或在对应来源端管理。"),
            );
        }
        ui.add_space(8.);
        ui.horizontal(|ui| {
            muted(ui, msg!("已选 {} / {} 个位置", selected.len(), rows.len()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let ready = self.task.is_none() && !selected.is_empty() && !duplicate;
                let run = ui
                    .add_enabled_ui(ready, |ui| {
                        primary(ui, &msg!("移入恢复区  {}", selected.len()))
                    })
                    .inner;
                (run, outline(ui, tr("取消")))
            })
            .inner
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_icon_stays_clear_of_the_text_in_both_toolbars() {
        let ctx = Context::default();
        for layout in [
            Layout::left_to_right(Align::Center),
            Layout::right_to_left(Align::Center),
        ] {
            let mut query = String::from("search");
            let output = ctx.run(RawInput::default(), |ctx| {
                CentralPanel::default().show(ctx, |ui| {
                    ui.with_layout(layout, |ui| manage_search(ui, &mut query));
                });
            });
            let mut icon = None;
            let mut text = None;
            for shape in output.shapes {
                match shape.shape {
                    Shape::Circle(c) => icon = Some(c.center.x + c.radius),
                    Shape::Text(t) if t.galley.text() == "search" => text = Some(t.pos.x),
                    _ => {}
                }
            }
            let gap = text.expect("query") - icon.expect("search icon");
            assert!((5.0..15.0).contains(&gap), "unexpected spacing {gap}");
        }
    }

    #[test]
    fn older_activity_requires_a_full_and_unambiguous_window() {
        let day = 86400;
        let item = json!({"slug":"alpha","id":"single","version":"a","observedSince":now()-100*day,"locations":[{"scope":"个人","agent":"Codex"}]});
        let mut ds = Dataset {
            skills: vec![item.clone()],
            sessions: vec![json!({"agent":"Codex","time":now()-120*day,"activitySource":"event"})],
            status: json!({"finished":now(),"paused":false,"scanDays":-1,"coverage":{"Codex":{"indexed":1}},"readable":{"logs|Codex":["logs"],"skills|Codex":["skills"]}}),
            config: json!({"days":-1}),
            ..Default::default()
        };
        ds.versions.insert(
            "single".to_string(),
            vec![("a".to_string(), now() - 100 * day)],
        );
        let mut ui = CleanupUi::default();
        ui.rebuild(&ds);
        assert_eq!(ui.groups[3].len(), 1);
        ds.config["days"] = json!(30);
        ui.rebuild(&ds);
        assert!(ui.groups[3].is_empty());
        ds.config["days"] = json!(-1);
        ds.sessions
            .push(json!({"agent":"Codex","time":now(),"events":[{"time":now(),"skill":"alpha","kind":"read"}],"stats":{"alpha":{"read":true}}}));
        ui.rebuild(&ds);
        assert!(ui.groups[3].is_empty());
        ds.sessions.pop();
        let mut copy = item;
        copy["id"] = json!("copy");
        ds.skills.push(copy);
        ui.rebuild(&ds);
        assert!(ui.groups[3].is_empty());
        assert_eq!(ui.groups[1].len(), 1);
        ds.skills[1]["version"] = json!("b");
        ui.rebuild(&ds);
        assert!(ui.groups[1].is_empty());
        assert_eq!(ui.groups[2].len(), 1);
        assert!(ui.groups[3].is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn supplement_checks_only_the_clicked_alias_without_preselecting_the_entity() -> Result<()> {
        use std::{fs, os::unix::fs::symlink};
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let entity = home.join(".codex/skills/summarize");
        let alias = home.join("Projects/中文目录/.claude/skills/alias");
        fs::create_dir_all(&entity)?;
        fs::create_dir_all(alias.parent().unwrap())?;
        fs::write(entity.join("SKILL.md"), "Check")?;
        symlink(&entity, &alias)?;
        let db = Store::new(home, tmp.path().join("data"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        let id = text(&db.inventory()?[0]["id"]).to_owned();
        db.configure(&json!({"days":0,"project":false}))?;
        db.inventory()?;
        fs::remove_file(&alias)?;
        let ctx = Context::default();
        let data = db.load()?;
        let mut app = App::new(&ctx, db, data, false);
        app.cleanup_locations(vec![id]);
        let draw = |app: &mut App, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.render(ctx),
            )
        };
        for label in ["查看引用 · 已确认 0 · 待核实 1", "单次补查此处"] {
            let start = Instant::now();
            let pos = loop {
                draw(&mut app, vec![]);
                let output = draw(&mut app, vec![]);
                if let Some(pos) = output.shapes.iter().find_map(|s| match &s.shape {
                    Shape::Text(t) if t.galley.job.text == label => {
                        Some(t.pos + t.galley.size() * 0.5)
                    }
                    _ => None,
                }) {
                    break pos;
                }
                anyhow::ensure!(start.elapsed() < Duration::from_secs(4), "未找到 {label}");
                std::thread::yield_now();
            };
            assert!(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.)).contains(pos));
            draw(&mut app, vec![Event::PointerMoved(pos)]);
            for pressed in [true, false] {
                draw(
                    &mut app,
                    vec![Event::PointerButton {
                        pos,
                        pressed,
                        button: PointerButton::Primary,
                        modifiers: Modifiers::NONE,
                    }],
                );
            }
        }
        let start = Instant::now();
        loop {
            draw(&mut app, vec![]);
            if let Some(Overlay::Positions(rows, selected)) = &app.cleanup.modal
                && rows[0].allowed()
            {
                assert_eq!(rows[0].references.cleared, 1);
                assert!(selected.is_empty());
                break;
            }
            anyhow::ensure!(start.elapsed() < Duration::from_secs(4), "补查未生效");
            std::thread::yield_now();
        }
        assert!(entity.is_dir());
        assert_eq!(app.db.config()?["project"], false);
        Ok(())
    }

    #[test]
    fn compact_preview_and_cancel_leave_real_paths_unchanged() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let home = tmp.path().join("home");
        let folder = home.join(".codex/skills/summarize");
        std::fs::create_dir_all(&folder)?;
        std::fs::write(folder.join("SKILL.md"), "Check")?;
        let db = Store::new(home, tmp.path().join("data"))?;
        db.set_appearance(&json!({"language":"zh-CN"}))?;
        let id = text(&db.inventory()?[0]["id"]).to_owned();
        let data = db.load()?;
        let ctx = Context::default();
        let mut app = App::new(&ctx, db, data, false);
        app.cleanup_locations(vec![id]);
        let draw = |app: &mut App, events| {
            ctx.run(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(960., 660.))),
                    events,
                    ..Default::default()
                },
                |ctx| app.render(ctx),
            )
        };
        let start = Instant::now();
        loop {
            let out = draw(&mut app, vec![]);
            if out
                .shapes
                .iter()
                .any(|s| matches!(&s.shape,Shape::Text(t) if t.galley.job.text=="核对安装位置"))
            {
                break;
            }
            anyhow::ensure!(start.elapsed() < Duration::from_secs(4), "预览未出现");
            std::thread::yield_now();
        }
        let _ = draw(
            &mut app,
            vec![Event::Key {
                key: Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }],
        );
        assert!(!app.cleanup.modal_open());
        assert_eq!(app.nav.page, Page::Clean);
        assert!(folder.join("SKILL.md").is_file());
        assert!(recovery::entries(&app.db)?.is_empty());
        Ok(())
    }
}

#[cfg(test)]
mod coverage_tests {
    use super::*;

    #[test]
    fn idle_requires_current_uninterrupted_evidence_for_this_location() {
        let old = now() - 100 * 86400;
        let mut d = Dataset {
            config: json!({"days":365}),
            skills: vec![
                json!({"id":"a","slug":"alpha","version":"v","observedSince":old,"locations":[{"scope":"个人","agent":"Codex","path":"~/alpha"}]}),
            ],
            sessions: vec![
                json!({"agent":"Codex","time":old,"activitySource":"event","events":[]}),
            ],
            status: json!({"finished":now(),"paused":false,"scanDays":365,"readable":{"logs|Codex":["root"],"skills|Codex":["skills"]},"coverage":{"Codex":{"indexed":1}}}),
            ..Default::default()
        };
        d.versions
            .insert("a".to_owned(), vec![("v".to_owned(), old)]);
        let mut cleanup = CleanupUi::default();
        cleanup.rebuild(&d);
        assert_eq!(cleanup.groups[3].len(), 1);
        let original = cleanup.groups[3][0].id.clone();
        for locale in Locale::ALL {
            i18n::in_locale(locale, || cleanup.rebuild(&d));
            assert_eq!(cleanup.groups[3][0].id, original);
        }
        let valid = d.status.clone();
        for patch in [
            json!({"restricted":["logs|Codex"]}),
            json!({"restricted":["skills|Codex"]}),
            json!({"readable":{}}),
            json!({"coverage":{"Codex":{"damaged":1,"indexed":1}}}),
            json!({"gaps":{"Codex":now()}}),
            json!({"failures":{"Codex":1}}),
        ] {
            d.status = valid.clone();
            d.status
                .as_object_mut()
                .unwrap()
                .extend(patch.as_object().unwrap().clone());
            cleanup.rebuild(&d);
            assert!(cleanup.groups[3].is_empty(), "{patch}");
            assert_eq!(cleanup.unknown, 1);
        }
        d.status = valid;
        d.sessions[0]["events"] = json!([{"skill":"alpha","time":null,"kind":"read"}]);
        cleanup.rebuild(&d);
        assert_eq!(cleanup.unknown, 1);
    }
}
