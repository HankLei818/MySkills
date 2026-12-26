//! Group the catalog for browsing, but keep each physical package selectable at deployment.
use super::*;
use myskills::evidence::{last, observed};
use myskills::i18n::{msg, tr};
type SourceChoice = (String, Vec<(String, usize)>);

#[derive(Default)]
pub(super) struct Matrix {
    index: Option<Arc<Index>>,
    page: usize,
    first_col: usize,
    wheel: f32,
    selected: HashSet<String>,
    inspector: Option<(String, String)>,
    choose: Option<SourceChoice>,
}

impl Matrix {
    pub(super) fn modal_open(&self) -> bool {
        self.inspector.is_some() || self.choose.is_some()
    }
    pub(super) fn invalidate(&mut self) {
        self.index = None;
        self.choose = None;
        self.inspector = None;
        self.selected.clear();
    }
}

struct Index {
    groups: Vec<Row>,
    agents: Vec<String>,
    logs: Vec<String>,
    targets: Vec<&'static str>,
    count: usize,
}

#[derive(Default)]
struct Performance {
    scores: [usize; 3],
    failures: usize,
    recovered: usize,
    unknown_time: usize,
}

#[derive(Default)]
struct Row {
    slug: String,
    copies: Vec<usize>,
    locations: BTreeMap<String, Vec<(usize, usize)>>,
    performance: BTreeMap<String, Performance>,
    deployable: bool,
    divergent: bool,
    latest: Option<u64>,
    threads: usize,
}
fn deployable(s: &V) -> bool {
    !text(&s["version"]).is_empty()
        && list(&s["locations"])
            .iter()
            .any(|l| l["broken"] != true && l["blocked"] != true)
}

impl Index {
    fn build(
        ds: &Dataset,
        lookup: &BTreeMap<String, Vec<usize>>,
        targets: Vec<&'static str>,
    ) -> Self {
        let mut groups = BTreeMap::<String, Row>::new();
        let mut agents = vec![];
        let mut count = 0;
        for (si, s) in ds.skills.iter().enumerate() {
            let key = text(&s["slug"]);
            let r = groups.entry(key.into()).or_insert_with(|| Row {
                slug: key.into(),
                ..Default::default()
            });
            r.copies.push(si);
            for (li, l) in list(&s["locations"]).iter().enumerate() {
                let agent = text(&l["agent"]);
                r.locations
                    .entry(agent.to_owned())
                    .or_default()
                    .push((si, li));
                if !agents.iter().any(|a| a == agent) {
                    agents.push(agent.to_owned())
                }
                count += 1;
            }
        }
        let mut logs = Vec::new();
        for s in &ds.sessions {
            let agent = text(&s["agent"]);
            if !agent.is_empty() && !logs.iter().any(|a| a == agent) {
                logs.push(agent.to_string())
            }
        }
        for a in targets
            .iter()
            .copied()
            .chain(logs.iter().map(String::as_str))
        {
            if !agents.iter().any(|x| x == a) {
                agents.push(a.to_owned())
            }
        }
        let preferred = [
            "共享目录",
            "Codex",
            "FreeHand",
            "Claude Code",
            "Hanako",
            "草稿",
            "Pi",
            "DeepSeek Harness",
        ];
        let rank = |a: &String| preferred.iter().position(|k| a == k).unwrap_or(usize::MAX);
        logs.sort_by_key(rank);
        agents.sort_by_key(rank);
        let mut groups = groups.into_values().collect::<Vec<_>>();
        for r in &mut groups {
            if let Some(ids) = lookup.get(&r.slug) {
                for &id in ids {
                    let record = &ds.sessions[id];
                    let stat = &record["stats"][&r.slug];
                    if !observed(stat) {
                        continue;
                    }
                    let time = last(record, &r.slug).map(f64::to_bits);
                    r.latest = r.latest.max(time);
                    r.threads += 1;
                    let stats = r
                        .performance
                        .entry(text(&record["agent"]).into())
                        .or_default();
                    stats.scores[grade(record, &r.slug)] += 1;
                    stats.failures += usize::from(!stat["failureTurn"].is_null());
                    stats.recovered += usize::from(stat["recovered"] == true);
                    stats.unknown_time += usize::from(time.is_none());
                }
            }
            r.deployable = r.copies.iter().any(|&i| deployable(&ds.skills[i]));
            r.copies.sort_by_key(|&i| {
                let s = &ds.skills[i];
                (
                    !deployable(s),
                    s["archived"] == true,
                    s["locations"][0]["scope"] == "草稿",
                )
            });
            let mut versions = r.copies.iter().filter_map(|&i| {
                let v = text(&ds.skills[i]["version"]);
                (!v.is_empty()).then_some(v)
            });
            r.divergent = versions
                .next()
                .is_some_and(|first| versions.any(|v| v != first));
        }
        groups.sort_by_key(|r| std::cmp::Reverse((r.threads, r.latest)));
        Self {
            groups,
            agents,
            logs,
            targets,
            count,
        }
    }
}

enum Click {
    Skill(usize),
    Compare(usize, String),
    Inspect(String, String),
    Deploy(Vec<String>, String),
}

fn arrow(ui: &mut Ui, right: bool, enabled: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(
        vec2(22., 30.),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && response.hovered() {
        ui.painter().rect_filled(r, 6, pal().soft);
    }
    let dx = if right { 3. } else { -3. };
    ui.painter().add(Shape::line(
        vec![
            r.center() + vec2(-dx, -5.),
            r.center() + vec2(dx, 0.),
            r.center() + vec2(-dx, 5.),
        ],
        Stroke::new(1.5_f32, if enabled { pal().muted } else { pal().line }),
    ));
    response
        .on_hover_text(if right {
            tr("向右查看更多列")
        } else {
            tr("向左查看更多列")
        })
        .clicked()
}

pub(super) fn check_cell(ui: &mut Ui, id: Id, center: Pos2, on: bool, label: &str) -> bool {
    let rect = Rect::from_center_size(center, vec2(16., 16.));
    let resp = ui.interact(rect.expand(5.), id, Sense::click());
    let fill = if on { pal().accent } else { pal().panel };
    ui.painter().rect(
        rect,
        4,
        fill,
        Stroke::new(
            1_f32,
            if on || resp.hovered() || resp.has_focus() {
                pal().accent
            } else {
                pal().muted
            },
        ),
        StrokeKind::Inside,
    );
    if on {
        ui.painter().add(Shape::line(
            vec![
                center + vec2(-4., 0.),
                center + vec2(-1., 3.),
                center + vec2(5., -3.),
            ],
            Stroke::new(1.7_f32, pal().on),
        ));
    }
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, label));
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(label)
        .clicked()
}

impl App {
    pub(in crate::ui) fn install_matrix(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let index = self
            .cleanup
            .matrix
            .index
            .get_or_insert_with(|| {
                Arc::new(Index::build(
                    &ds,
                    &self.lookup,
                    manage::destinations(&self.db),
                ))
            })
            .clone();
        let history = self.nav.tab == 1;
        let mut action = None;
        page_header(ui, |ui| {
            heading(ui, tr("安装与分发"), 26.);
            let picked = &mut self.cleanup.matrix.selected;
            if !history && self.nav.tab == 0 && !picked.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if primary(ui, &msg!("分发 {} 项", picked.len())) {
                        action = Some(Click::Deploy(
                            picked.iter().cloned().collect(),
                            self.nav.agent.clone(),
                        ));
                    }
                    if link(ui, tr("清空选择")) {
                        picked.clear();
                    }
                });
            }
        });
        muted(
            ui,
            match self.nav.tab {
                1 => tr("仅统计人工复核后的通过率。点击单元格可查看会话证据。").into(),
                2 => tr("按位置核验已有安装与升级记录。仅当前版本仍匹配时可回退。").into(),
                _ => msg!(
                    "盘点 {} 个位置。点选已有位置查看来源，点空位预览部署。",
                    index.count
                ),
            },
        );
        ui.add_space(17.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.;
            for (i, name) in [tr("安装矩阵"), tr("会话表现"), tr("变更与回退")]
                .iter()
                .enumerate()
            {
                if tab(ui, name, self.nav.tab == i) && self.nav.tab != i {
                    self.nav.tab = i;
                    self.nav.mode = 0;
                    self.nav.agent.clear();
                    self.cleanup.matrix.first_col = 0;
                    self.cleanup.matrix.page = 0;
                    self.history = Default::default();
                }
            }
        });
        ui.add_space(10.);
        if self.nav.tab == 2 {
            ScrollArea::vertical()
                .id_salt("managed-history")
                .show(ui, |ui| self.change_history(ui));
            return;
        }
        let history = self.nav.tab == 1;
        let columns = if history { &index.logs } else { &index.agents };
        let pinned = (ui.ctx().screen_rect().width() * 0.22).clamp(215., 305.);
        let capacity = ((ui.available_width() - pinned) / 110.).floor().max(1.) as usize;
        let max_col = columns.len().saturating_sub(capacity);
        let old = (
            self.nav.query.clone(),
            self.nav.mode,
            self.nav.agent.clone(),
        );
        ui.horizontal(|ui| {
            manage_search(ui, &mut self.nav.query);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let labels: &[&str] = if history {
                    &[tr("全部技能"), tr("有会话记录")]
                } else {
                    &[
                        tr("全部状态"),
                        tr("有安装记录"),
                        tr("有空位"),
                        tr("存在断链"),
                        tr("同名异版"),
                    ]
                };
                if self.nav.mode >= labels.len() {
                    self.nav.mode = 0;
                }
                bounded_combo(ui, "matrix-filter", labels[self.nav.mode], 120., |ui| {
                    for (i, t) in labels.iter().enumerate() {
                        ui.selectable_value(&mut self.nav.mode, i, *t);
                    }
                });
                let label = if self.nav.agent.is_empty() {
                    tr("所有 Agent").to_string()
                } else {
                    self.nav.agent.clone()
                };
                bounded_combo(ui, "matrix-column", &label, 161., |ui| {
                    ui.selectable_value(&mut self.nav.agent, String::new(), tr("所有 Agent"));
                    for a in columns {
                        ui.selectable_value(&mut self.nav.agent, a.clone(), a);
                    }
                });
                let first = &mut self.cleanup.matrix.first_col;
                *first = (*first).min(max_col);
                if self.nav.agent.is_empty() && max_col > 0 {
                    ui.spacing_mut().item_spacing.x = 4.;
                    if arrow(ui, true, *first < max_col) {
                        *first = (*first + 2).min(max_col)
                    }
                    if arrow(ui, false, *first > 0) {
                        *first = first.saturating_sub(2)
                    }
                    muted(ui, tr("更多列"));
                }
            });
        });
        if old
            != (
                self.nav.query.clone(),
                self.nav.mode,
                self.nav.agent.clone(),
            )
        {
            self.cleanup.matrix.page = 0;
        }
        if self.nav.category.is_some() || self.nav.personal {
            ui.horizontal(|ui| {
                if self.nav.category.is_some() && link(ui, tr("清除分类限制")) {
                    self.nav.category = None;
                }
                if self.nav.personal && link(ui, tr("显示全部来源")) {
                    self.nav.personal = false
                }
            });
        }
        let matched = columns
            .iter()
            .filter(|a| self.nav.agent.is_empty() || self.nav.agent == **a)
            .collect::<Vec<_>>();
        let start = if self.nav.agent.is_empty() {
            self.cleanup.matrix.first_col
        } else {
            0
        };
        let visible = matched
            .iter()
            .skip(start)
            .take(capacity)
            .copied()
            .collect::<Vec<_>>();
        let q = self.nav.query.trim().to_lowercase();
        let rows = index
            .groups
            .iter()
            .filter(|r| {
                if !r.copies.iter().any(|&i| {
                    let s = &ds.skills[i];
                    (!self.nav.personal || myskills::organize::personal(s))
                        && self
                            .nav
                            .category
                            .as_deref()
                            .is_none_or(|c| s["category"] == c)
                        && (q.is_empty()
                            || r.slug.to_lowercase().contains(&q)
                            || title(s).to_lowercase().contains(&q))
                }) {
                    return false;
                }
                if history {
                    return self.nav.mode == 0
                        || matched.iter().any(|a| r.performance.contains_key(*a));
                }
                match self.nav.mode {
                    1 => matched.iter().any(|a| r.locations.contains_key(*a)),
                    2 => {
                        r.deployable
                            && matched.iter().any(|a| {
                                index.targets.contains(&a.as_str()) && !r.locations.contains_key(*a)
                            })
                    }
                    3 => matched.iter().any(|a| {
                        r.locations.get(*a).is_some_and(|locs| {
                            locs.iter()
                                .any(|&(i, j)| ds.skills[i]["locations"][j]["broken"] == true)
                        })
                    }),
                    4 => r.divergent,
                    _ => true,
                }
            })
            .collect::<Vec<_>>();
        let n = rows.len();
        let page = self.cleanup.matrix.page.min(n.saturating_sub(1) / 12);
        self.cleanup.matrix.page = page;
        let batch = &rows[page * 12..n.min((page + 1) * 12)];
        ui.add_space(4.);
        let col = (ui.available_width() - pinned - 12.) / visible.len().max(1) as f32;
        let mut marker = None;
        let h = if ui.spacing().item_spacing.y < 8. {
            41.
        } else {
            47.
        };
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            let (head, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 47.), Sense::hover());
            let p = ui.painter().clone();
            p.rect_filled(
                head,
                CornerRadius {
                    nw: 11,
                    ne: 11,
                    sw: 0,
                    se: 0,
                },
                pal().soft,
            );
            let divider = head.left() + pinned;
            let at = |i: usize| divider + col * (i as f32 + 0.5);
            if !history {
                let ready = batch.iter().filter(|r| r.deployable).collect::<Vec<_>>();
                let all = !ready.is_empty()
                    && ready
                        .iter()
                        .all(|r| self.cleanup.matrix.selected.contains(&r.slug));
                if check_cell(
                    ui,
                    resp.id.with("all"),
                    head.left_center() + vec2(21., 0.),
                    all,
                    tr("选择本页可分发的技能"),
                ) {
                    for r in ready {
                        if all {
                            self.cleanup.matrix.selected.remove(&r.slug);
                        } else {
                            self.cleanup.matrix.selected.insert(r.slug.clone());
                        }
                    }
                }
            }
            p.text(
                head.left_center() + vec2(if history { 16. } else { 39. }, 0.),
                Align2::LEFT_CENTER,
                msg!("技能   {n}", n),
                FontId::new(14., medium()),
                pal().text,
            );
            for (i, a) in visible.iter().enumerate() {
                let label = clipped(
                    &p,
                    tr(a),
                    FontId::new(12.5, medium()),
                    pal().text,
                    col - 30.,
                );
                let x = at(i) - (label.size().x + 28.) * 0.5;
                agent_badge(&p, pos2(x + 11., head.center().y), a);
                p.galley(
                    pos2(x + 28., head.center().y - label.size().y * 0.5),
                    label,
                    pal().text,
                );
                ui.interact(
                    Rect::from_center_size(pos2(at(i), head.center().y), vec2(col, 44.)),
                    resp.id.with(i),
                    Sense::hover(),
                )
                .on_hover_text(tr(a));
            }
            let height = (ui.available_height() - 49.)
                .max(140.)
                .min((ui.ctx().screen_rect().height() - 442.).max(194.));
            let body = ScrollArea::vertical()
                .id_salt((
                    "installs",
                    history,
                    page,
                    &q,
                    self.nav.mode,
                    &self.nav.agent,
                ))
                .max_height(height)
                .auto_shrink([false, true])
                .show_rows(ui, h, batch.len(), |ui, range| {
                    for k in range {
                        let r = batch[k];
                        let chosen = self.cleanup.matrix.selected.contains(&r.slug);
                        let (rect, row) =
                            ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
                        let p = ui.painter().with_clip_rect(ui.clip_rect().intersect(rect));
                        if !history && chosen || row.contains_pointer() {
                            p.rect_filled(rect, 0, if chosen { pal().tint } else { pal().soft });
                        }
                        p.hline(rect.x_range(), rect.top(), Stroke::new(1_f32, pal().line));
                        let y = rect.center().y;
                        let x = if history { 16. } else { 39. };
                        let s = &ds.skills[r.copies[0]];
                        if !history
                            && r.deployable
                            && check_cell(
                                ui,
                                row.id.with("check"),
                                rect.left_center() + vec2(21., 0.),
                                chosen,
                                tr("选择分发"),
                            )
                        {
                            if chosen {
                                self.cleanup.matrix.selected.remove(&r.slug);
                            } else {
                                self.cleanup.matrix.selected.insert(r.slug.clone());
                            }
                        }
                        tile(
                            &p,
                            Rect::from_center_size(
                                rect.left_center() + vec2(x + 15., 0.),
                                vec2(30., 30.),
                            ),
                            &r.slug,
                        );
                        let galley = clipped(
                            &p,
                            title(s),
                            FontId::new(14., medium()),
                            pal().text,
                            pinned - x - 52.,
                        );
                        p.galley(
                            pos2(rect.left() + x + 40., y - galley.size().y * 0.5),
                            galley,
                            pal().text,
                        );
                        if ui
                            .interact(
                                Rect::from_min_max(
                                    rect.min + vec2(x, 0.),
                                    pos2(divider, rect.bottom()),
                                ),
                                row.id.with("open"),
                                Sense::click(),
                            )
                            .on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(&r.slug)
                            .clicked()
                        {
                            action = Some(Click::Skill(r.copies[0]));
                        }
                        for (j, a) in visible.iter().enumerate() {
                            let cell =
                                Rect::from_center_size(pos2(at(j), y), vec2(col - 9., h - 12.));
                            let target = index.targets.contains(&a.as_str());
                            if let Some(click) =
                                self.matrix_cell(ui, cell, row.id.with(j), r, a, target)
                            {
                                action = Some(click)
                            }
                        }
                    }
                });
            let outer = Rect::from_min_max(head.min, pos2(head.right(), body.inner_rect.bottom()));
            p.vline(divider, outer.y_range(), Stroke::new(1_f32, pal().line));
            p.rect_stroke(
                outer,
                11,
                Stroke::new(1_f32, pal().line),
                StrokeKind::Inside,
            );
            if let Some(pos) = ui.input(|i| i.pointer.hover_pos())
                && outer.contains(pos)
                && max_col > 0
                && self.nav.agent.is_empty()
            {
                let dx = ui.input(|i| i.smooth_scroll_delta.x);
                if dx.abs() > 1. {
                    marker = Some(dx);
                }
            }
        });
        if let Some(dx) = marker {
            let matrix = &mut self.cleanup.matrix;
            matrix.wheel -= dx;
            let delta = (matrix.wheel / 85.).trunc() as isize;
            if delta != 0 {
                matrix.first_col = matrix.first_col.saturating_add_signed(delta).min(max_col);
                matrix.wheel -= delta as f32 * 85.;
            }
        }
        if rows.is_empty() {
            muted(ui, tr("没有匹配的技能，请调整搜索词或筛选条件。"));
        }
        ui.add_space(5.);
        manage_pages(ui, &mut self.cleanup.matrix.page, n);
        if let Some(a) = action {
            self.matrix_action(a, &index)
        }
        self.matrix_dialog(ui.ctx(), &index);
    }
    fn matrix_cell(
        &self,
        ui: &mut Ui,
        cell: Rect,
        id: Id,
        row: &Row,
        agent: &str,
        target: bool,
    ) -> Option<Click> {
        let ds = &self.data;
        let history = self.nav.tab == 1;
        let locs = row
            .locations
            .get(agent)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let scores = row.performance.get(agent);
        let enabled = if history {
            scores.is_some()
        } else {
            !locs.is_empty() || target && row.deployable
        };
        let resp = ui.interact(
            cell,
            id,
            if enabled {
                Sense::click()
            } else {
                Sense::hover()
            },
        );
        let active = enabled && (resp.hovered() || resp.has_focus());
        let (body, tip, color) = if history && let Some(stats) = scores {
            let [unknown, pass, fail] = stats.scores;
            let result = if pass + fail > 0 {
                msg!(
                    "{:.0}% 通过",
                    format_args!("{:.0}", 100. * pass as f64 / (pass + fail) as f64)
                )
            } else {
                msg!("{unknown} 待核验", unknown)
            };
            let tip = msg!(
                "同名事件共 {} 场会话，{} 场缺少事件时间\n通过 {pass}，未通过 {fail}，待核验 {unknown}\n{} 场有失败信号，其中 {} 场随后恢复",
                pass + fail + unknown,
                stats.unknown_time,
                pass,
                fail,
                unknown,
                stats.failures,
                stats.recovered
            );
            let color = if fail > 0 {
                pal().bad
            } else if stats.failures > 0 {
                pal().warn
            } else if pass > 0 {
                pal().accent
            } else {
                pal().muted
            };
            (result, tip, color)
        } else if !history && !locs.is_empty() {
            let (i, l) = locs[0];
            let first = &ds.skills[i]["locations"][l];
            let broken = locs
                .iter()
                .any(|&(i, j)| ds.skills[i]["locations"][j]["broken"] == true);
            let blocked = locs
                .iter()
                .any(|&(i, j)| ds.skills[i]["locations"][j]["blocked"] == true);
            let scope = if broken {
                tr("断链")
            } else if blocked {
                tr("受限")
            } else {
                tr(text(&first["scope"]))
            };
            let label = if locs.len() > 1 {
                format!("{scope} ×{}", locs.len())
            } else if broken || blocked {
                scope.to_owned()
            } else {
                let version = text(&ds.skills[i]["version"])
                    .chars()
                    .take(5)
                    .collect::<String>();
                format!("{scope}  {version}")
            };
            let tip = locs
                .iter()
                .map(|&(i, j)| display_path(&self.db, text(&ds.skills[i]["locations"][j]["path"])))
                .collect::<Vec<_>>()
                .join("\n");
            let color = if broken {
                pal().bad
            } else if blocked {
                pal().warn
            } else {
                pal().accent
            };
            (label, tip, color)
        } else if enabled {
            (
                if active { tr("+ 预览部署") } else { "—" }.into(),
                msg!("预览部署到 {agent}", agent),
                if active { pal().accent } else { pal().muted },
            )
        } else {
            (
                "—".into(),
                if history {
                    tr("没有同名会话")
                } else {
                    tr("未发现位置或不可分发")
                }
                .into(),
                pal().muted,
            )
        };
        let p = ui.painter();
        if color != pal().muted || active {
            p.rect_filled(
                cell,
                7,
                if active {
                    pal().tint
                } else {
                    color.gamma_multiply(0.09)
                },
            );
        }
        let label = clipped(
            p,
            &body,
            FontId::proportional(12.),
            color,
            cell.width() - 5.,
        );
        p.galley(cell.center() - label.size() * 0.5, label, color);
        let resp = if enabled {
            resp.on_hover_cursor(CursorIcon::PointingHand)
        } else {
            resp
        };
        resp.on_hover_text(tip).clicked().then(|| {
            if history {
                Click::Compare(row.copies[0], agent.into())
            } else if !locs.is_empty() {
                Click::Inspect(row.slug.clone(), agent.into())
            } else {
                Click::Deploy(vec![row.slug.clone()], agent.into())
            }
        })
    }
    fn matrix_action(&mut self, action: Click, index: &Index) {
        match action {
            Click::Skill(i) => {
                self.go(Page::Library);
                self.nav.id = text(&self.data.skills[i]["id"]).to_string();
                self.nav.tab = 3;
                if self.data.skills[i]["archived"] == true {
                    self.nav.filter = "已归档".into()
                }
            }
            Click::Compare(i, agent) => {
                self.comparison.days = 0;
                self.go(Page::Compare);
                self.nav.id = text(&self.data.skills[i]["id"]).into();
                self.nav.agent = agent;
            }
            Click::Inspect(slug, agent) => self.cleanup.matrix.inspector = Some((slug, agent)),
            Click::Deploy(slugs, agent) => {
                let sources = index
                    .groups
                    .iter()
                    .filter(|r| slugs.contains(&r.slug))
                    .filter_map(|r| {
                        r.copies
                            .iter()
                            .copied()
                            .find(|&i| deployable(&self.data.skills[i]))
                            .map(|i| (r.slug.clone(), i))
                    })
                    .collect::<Vec<_>>();
                if sources.is_empty() {
                    self.note(tr("未找到可用于部署的来源"));
                    return;
                }
                self.cleanup.matrix.choose = Some((agent, sources));
            }
        }
    }
    fn matrix_dialog(&mut self, ctx: &Context, index: &Index) {
        let ds = self.data.clone();
        let mut action = None;
        let mut cleanup = None;
        let mut deploy = None;
        if let Some((slug, agent)) = self.cleanup.matrix.inspector.take() {
            let Some(r) = index.groups.iter().find(|r| r.slug == slug) else {
                return;
            };
            let mut cancel = false;
            let response = Modal::new(Id::new("cell-inspect")).show(ctx, |ui| {
                ui.set_max_height(ctx.screen_rect().height() - 48.);
                ui.set_width(490.);
                ui.horizontal(|ui| {
                    agent_badge(
                        ui.painter(),
                        ui.next_widget_position() + vec2(12., 12.),
                        &agent,
                    );
                    ui.add_space(34.);
                    heading(ui, tr(&agent), 19.);
                });
                sub(ui, &slug);
                ScrollArea::vertical()
                    .max_height(ctx.screen_rect().height() - 250.)
                    .show(ui, |ui| {
                        for &(i, j) in &r.locations[&agent] {
                            let s = &ds.skills[i];
                            let l = &s["locations"][j];
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(em(tr(text(&l["scope"])), 14.));
                                muted(ui, short(&s["version"]));
                                ui.colored_label(
                                    if l["broken"] == true {
                                        pal().bad
                                    } else {
                                        pal().muted
                                    },
                                    status(s),
                                );
                            });
                            muted(ui, display_path(&self.db, text(&l["path"])));
                            ui.horizontal_wrapped(|ui| {
                                if outline(ui, tr("查看位置")) {
                                    action = Some(Click::Skill(i));
                                }
                                if deployable(s) && outline(ui, tr("分发到其他端")) {
                                    deploy = Some((vec![i], String::new()));
                                }
                                if link(ui, tr("查看移除范围")) {
                                    cleanup = Some(text(&s["id"]).to_string());
                                }
                            });
                        }
                        for &i in &r.copies {
                            let draft = &ds.skills[i];
                            if manage::Upgrade::preview(&ds.skills, &ds.changes, draft, &agent)
                                .is_some()
                                && outline(ui, &msg!("预览升级至草稿 {}", short(&draft["version"])))
                            {
                                deploy = Some((vec![i], agent.clone()));
                            }
                        }
                    });
                ui.horizontal(|ui| {
                    if link(ui, tr("跨端对比")) {
                        action = Some(Click::Compare(r.copies[0], agent.clone()));
                    }
                    if outline(ui, tr("关闭")) {
                        cancel = true
                    }
                });
            });
            if !cancel
                && !response.should_close()
                && action.is_none()
                && cleanup.is_none()
                && deploy.is_none()
            {
                self.cleanup.matrix.inspector = Some((slug, agent));
            }
        }
        if let Some((agent, mut choices)) = self.cleanup.matrix.choose.take() {
            let mut cancel = false;
            let mut ready = false;
            let response = Modal::new(Id::new("deploy-sources")).show(ctx, |ui| {
                ui.set_max_height(ctx.screen_rect().height() - 48.);
                ui.set_width(526.);
                heading(ui, tr("核对分发来源"), 20.);
                muted(
                    ui,
                    tr("同名技能仅分发一份。请核对版本，下一步选择目标并预览实际写入。"),
                );
                ScrollArea::vertical()
                    .max_height(ctx.screen_rect().height() - 235.)
                    .show(ui, |ui| {
                        for (slug, choice) in &mut choices {
                            let Some(r) = index.groups.iter().find(|r| r.slug == *slug) else {
                                continue;
                            };
                            ui.push_id(slug.as_str(), |ui| {
                                ui.separator();
                                ui.label(em(slug.as_str(), 14.));
                                let label = |i: usize| {
                                    let s = &ds.skills[i];
                                    format!(
                                        "{} · {} · {}",
                                        text(&s["locations"][0]["agent"]),
                                        tr(text(&s["locations"][0]["scope"])),
                                        short(&s["version"])
                                    )
                                };
                                bounded_combo(ui, "source", &label(*choice), 475., |ui| {
                                    for &i in &r.copies {
                                        if deployable(&ds.skills[i]) {
                                            ui.selectable_value(choice, i, label(i));
                                        }
                                    }
                                });
                                muted(
                                    ui,
                                    display_path(
                                        &self.db,
                                        text(&ds.skills[*choice]["locations"][0]["path"]),
                                    ),
                                );
                            });
                        }
                    });
                ui.horizontal(|ui| {
                    cancel = outline(ui, tr("取消"));
                    ready = primary(ui, tr("预览分发"));
                });
            });
            if ready {
                deploy = Some((choices.iter().map(|(_, i)| *i).collect(), agent));
            } else if !cancel && !response.should_close() {
                self.cleanup.matrix.choose = Some((agent, choices))
            }
        }
        if let Some(a) = action {
            self.matrix_action(a, index);
        }
        if let Some(id) = cleanup {
            self.cleanup_locations(vec![id]);
        }
        if let Some((ids, agent)) = deploy {
            self.selected = ids
                .iter()
                .map(|&i| text(&ds.skills[i]["id"]).into())
                .collect();
            self.install_dialog();
            if index.targets.contains(&agent.as_str()) {
                self.form.name = agent;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn performance_counts_reviewed_and_pending_separately_by_agent() {
        let ds = Dataset {
            skills: vec![json!({"slug":"alpha"})],
            sessions: vec![
                json!({"agent":"Codex","stats":{"alpha":{"count":1}},"events":[{"skill":"alpha","time":15}], "reviews":{"alpha":{"result":"pass"}}}),
                json!({"agent":"FreeHand","stats":{"alpha":{"count":1}},"events":[{"skill":"alpha","time":1}], "reviews":{"alpha":{"result":"fail"}}}),
                json!({"agent":"Codex","stats":{"alpha":{"count":2,"failureTurn":4,"recovered":true}},"events":[{"skill":"alpha","failed":true},{"skill":"alpha","kind":"read"}]}),
                json!({"agent":"Codex","stats":{"alpha":{"count":0,"manual":true}},"reviews":{"alpha":{"result":"pass"}}}),
            ],
            ..Default::default()
        };
        let index = Index::build(
            &ds,
            &BTreeMap::from([("alpha".into(), vec![0, 1, 2, 3])]),
            vec![],
        );
        let performance = &index.groups[0].performance;
        assert_eq!(performance["Codex"].scores, [1, 1, 0]);
        assert_eq!(performance["Codex"].failures, 1);
        assert_eq!(performance["Codex"].recovered, 1);
        assert_eq!(performance["Codex"].unknown_time, 1);
        assert_eq!(index.groups[0].threads, 3);
        assert_eq!(index.groups[0].latest, Some(15_f64.to_bits()));
        assert_eq!(performance["FreeHand"].scores, [0, 0, 1]);
    }
    #[test]
    fn same_name_has_one_row_but_distinct_install_and_draft_sources() {
        let mut ds = Dataset::default();
        for (agent, scope, version) in [
            ("草稿", "草稿", "b"),
            ("Codex", "个人", "a"),
            ("Codex", "项目", "a"),
            ("Pi", "个人", ""),
        ] {
            ds.skills.push(json!({"slug":"demo","version":version,"locations":[{"agent":agent,"scope":scope,"broken":version.is_empty()}]}))
        }
        let result = Index::build(&ds, &Default::default(), vec!["Codex", "Pi"]);
        assert_eq!(result.groups.len(), 1);
        assert_eq!(result.groups[0].locations["Codex"].len(), 2);
        assert_eq!(result.count, 4);
        assert_eq!(result.groups[0].copies[0], 1);
        assert!(result.groups[0].divergent);
    }
}
