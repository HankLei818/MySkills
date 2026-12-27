use super::*;
use myskills::i18n::{msg, tr};
use myskills::lab::database;
use std::sync::Weak;

mod identity;

fn right_label(p: &Painter, at: Pos2, label: Arc<Galley>) {
    let rect = Align2::RIGHT_CENTER.anchor_size(at, label.size());
    p.galley(rect.min, label, pal().text);
}

/// Read existing laboratory plans without opening the write path. A dataset
/// change or external experiment completion invalidates the summary.
#[derive(Default)]
pub(super) struct Reports {
    dataset: Weak<Dataset>,
    read_at: Option<Instant>,
    rows: Arc<Vec<(String, V)>>,
    error: Option<String>,
}
impl Reports {
    fn load(db: &Store) -> Result<Vec<(String, V)>> {
        let Some(conn) = database::read(&db.data, Duration::from_millis(30))? else {
            return Ok(vec![]);
        };
        let mut stmt=conn.prepare("SELECT skill,value,uid,kind FROM lab WHERE kind='case' OR (kind='plan' AND trials IS NOT NULL) ORDER BY rowid DESC")?;
        let mut rows = stmt.query([])?;
        let mut out = vec![];
        while let Some(row) = rows.next()? {
            let value: String = row.get(1)?;
            let plan =
                database::record(&value, &row.get::<_, String>(2)?, &row.get::<_, String>(3)?)?;
            out.push((row.get(0)?, plan));
        }
        Ok(out)
    }
    fn refresh(&mut self, db: &Store, ds: &Arc<Dataset>) {
        if self
            .read_at
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
            && Weak::ptr_eq(&self.dataset, &Arc::downgrade(ds))
        {
            return;
        }
        self.dataset = Arc::downgrade(ds);
        self.read_at = Some(Instant::now());
        match Self::load(db) {
            Ok(rows) => {
                self.rows = Arc::new(rows);
                self.error = None;
            }
            Err(e) => {
                self.rows = Default::default();
                self.error = Some(e.to_string());
            }
        }
    }
}
fn for_source(plan: &V, s: &V) -> bool {
    let version = if is_draft(s) {
        "candidateVersion"
    } else {
        "version"
    };
    plan["skill"] == s["slug"] && !text(&s["version"]).is_empty() && plan[version] == s["version"]
}
fn lab_baselines<'a>(ds: &'a Dataset, draft: &'a V) -> impl Iterator<Item = &'a V> {
    ds.skills.iter().filter(|s| {
        s["slug"] == draft["slug"]
            && !is_draft(s)
            && s["archived"] != true
            && !text(&s["version"]).is_empty()
            && s["version"] != draft["version"]
    })
}
fn source_ids(g: &Group, ds: &Dataset, s: &V, explicit: bool) -> Vec<String> {
    if explicit {
        vec![text(&s["id"]).to_owned()]
    } else {
        g.ids(ds)
    }
}
fn command(ui: &mut Ui, label: &str) -> bool {
    if ui.button(label).clicked() {
        ui.close_menu();
        true
    } else {
        false
    }
}
impl App {
    fn deploy(&mut self, ids: impl IntoIterator<Item = String>) {
        self.selected = ids.into_iter().collect();
        self.install_dialog();
    }
    pub(super) fn batch_commands(
        &mut self,
        ui: &mut Ui,
        groups: &[Group],
        ids: &[String],
        menu: bool,
    ) {
        let archived = self.nav.filter == "已归档";
        let button = |ui: &mut Ui, label: &str, fav: bool| {
            if menu {
                command(ui, label)
            } else if fav {
                primary(ui, label)
            } else {
                outline(ui, label)
            }
        };
        if button(ui, tr("移到分类"), true) {
            self.assign_items(ids.to_vec())
        }
        if button(ui, tr("编辑标签"), false) {
            self.start_tags(ids.to_vec());
        }
        if button(ui, tr("预览分发"), false) {
            // A deployment destination accepts one source per name. The
            // preview lists the exact installed source or the selected draft.
            let ds = self.data.clone();
            let chosen = groups
                .iter()
                .filter(|g| self.lib.selected.contains(&g.slug))
                .map(|g| text(&ds.skills[g.sources[0]]["id"]).to_owned())
                .collect::<Vec<_>>();
            self.deploy(chosen)
        }
        if button(
            ui,
            if archived {
                tr("取消归档")
            } else {
                tr("归档")
            },
            false,
        ) && self.edit_categories(
            Change::Archive(ids, !archived),
            if archived {
                tr("已取消归档")
            } else {
                tr("已归档，文件和会话均保留")
            },
        ) {
            self.lib.clear_selection();
        }
        if button(ui, tr("移除预览"), false) {
            self.cleanup_locations(ids.to_vec())
        }
    }
    fn batch_view(&mut self, ui: &mut Ui, groups: &[Group]) {
        let n = self.lib.selected.len();
        if n == 0 {
            heading(ui, tr("选择要整理的技能"), 20.);
            muted(
                ui,
                tr("按住 Shift 连选，或点列表上方全选。也可以直接拖入左侧分类。"),
            );
            if outline(ui, tr("退出多选")) {
                self.lib.clear_selection()
            }
            return;
        }
        ui.horizontal(|ui| {
            heading(ui, &msg!("已选择 {n} 项技能", n), 20.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if link(ui, tr("退出多选")) {
                    self.lib.clear_selection()
                }
            });
        });
        let ids = self.lib.picked_ids(groups, &self.data);
        ui.horizontal_wrapped(|ui| self.batch_commands(ui, groups, &ids, false));
        if ids.len() != n {
            muted(
                ui,
                msg!(
                    "共 {} 份来源。分发每项只选一份，优先原件，请在预览中核对路径。",
                    ids.len()
                ),
            );
        }
        ui.add_space(10.);
        let picked = groups
            .iter()
            .filter(|g| self.lib.selected.contains(&g.slug))
            .collect::<Vec<_>>();
        ScrollArea::vertical()
            .id_salt("picked")
            .show_rows(ui, 50., picked.len(), |ui, range| {
                for i in range {
                    let g = picked[i];
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 50.), Sense::click());
                    let p = ui.painter();
                    if res.hovered() {
                        p.rect_filled(r, 8, pal().soft);
                    }
                    tile(
                        p,
                        Rect::from_center_size(r.left_center() + vec2(18., 0.), vec2(30., 30.)),
                        &g.slug,
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(45., -10.),
                        r.width() - 85.,
                        &g.slug,
                        FontId::new(14., medium()),
                        pal().text,
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(45., 11.),
                        r.width() - 85.,
                        &g.label,
                        FontId::proportional(12.),
                        pal().muted,
                    );
                    p.text(
                        r.right_center() - vec2(16., 0.),
                        Align2::CENTER_CENTER,
                        "×",
                        FontId::proportional(19.),
                        pal().muted,
                    );
                    if res.on_hover_text(tr("取消选择")).clicked() {
                        self.lib.selected.remove(&g.slug);
                    }
                }
            });
    }
    pub(super) fn skill_menu(&mut self, ui: &mut Ui, s: &V, g: &Group, explicit: bool) {
        ui.set_min_width(158.);
        let ids = source_ids(g, &self.data, s, explicit);
        let archived = s["archived"] == true;
        let starred = if explicit {
            s["starred"] == true
        } else {
            g.starred
        };
        let pinned = if explicit {
            s["pinned"] == true
        } else {
            g.pinned
        };
        if command(
            ui,
            if starred {
                tr("取消收藏")
            } else {
                tr("收藏")
            },
        ) {
            self.edit_categories(
                Change::Star(&ids, !starred),
                if starred {
                    tr("已取消收藏")
                } else {
                    tr("已收藏")
                },
            );
        }
        if command(
            ui,
            if pinned {
                tr("取消置顶")
            } else {
                tr("置顶")
            },
        ) {
            self.edit_categories(
                Change::Pin(&ids, !pinned),
                if pinned {
                    tr("已取消置顶")
                } else {
                    tr("已置顶")
                },
            );
        }
        if command(ui, tr("移到分类")) {
            self.assign_items(ids.clone())
        }
        if command(ui, tr("编辑标签")) {
            self.start_tags(ids.clone());
        }
        if command(
            ui,
            if archived {
                tr("取消归档")
            } else {
                tr("归档")
            },
        ) {
            self.edit_categories(
                Change::Archive(&ids, !archived),
                if archived {
                    tr("已取消归档")
                } else {
                    tr("已归档，文件和会话均保留")
                },
            );
        }
        ui.separator();
        if command(ui, tr("更改别名")) {
            self.pick_source(s, explicit, 0);
            self.label_dialog(s)
        }
        if command(ui, tr("编辑为草稿")) {
            self.pick_source(s, explicit, 1);
            self.edit(s)
        }
        if command(ui, tr("对照实验")) {
            self.open_lab(s)
        }
        if command(ui, tr("查看优化建议")) {
            self.pick_source(s, explicit, 0);
            self.go(Page::Organize);
            self.nav.tab = 2
        }
        ui.separator();
        if command(ui, tr("预览分发")) {
            self.deploy([text(&s["id"]).into()])
        }
        if command(ui, tr("备份与恢复")) {
            self.pick_source(s, explicit, 0);
            self.go(Page::Backup);
            self.nav.mode = 1
        }
        if command(ui, tr("变更与回退")) {
            self.open(Dialog::History)
        }
        if command(ui, tr("移除预览")) {
            self.cleanup_locations(ids)
        }
    }
    pub(in crate::ui) fn library(&mut self, ui: &mut Ui) {
        self.feedback(ui);
        let ds = self.data.clone();
        let groups = self.groups();
        let Some(g) = groups
            .iter()
            .find(|g| g.single(&ds, &self.nav.id))
            .or_else(|| groups.first())
        else {
            ui.add_space(ui.available_height() * 0.3);
            ui.vertical_centered(|ui| {
                heading(
                    ui,
                    match self.nav.mode {
                        STAR => tr("还没有收藏的技能"),
                        DRAFT => tr("还没有草稿"),
                        _ if self.nav.filter == "已归档" => tr("还没有归档的技能"),
                        _ if self.nav.category.is_some() => tr("这个分类还是空的"),
                        _ => tr("没有匹配的技能"),
                    },
                    18.,
                );
                match self.nav.mode {
                    STAR => muted(ui, tr("点技能名称旁的星标，常用技能就会出现在这里。")),
                    DRAFT => muted(ui, tr("点击列表上方的加号，或将现有技能编辑为草稿。")),
                    _ if self.nav.category.is_some() => {
                        muted(ui, tr("从技能列表拖到左侧分类即可添加，原文件保持不变。"))
                    }
                    _ => muted(ui, tr("可在设置中检查本机技能来源，或清除筛选。")),
                }
                if outline(ui, tr("查看全部技能")) {
                    self.library_section("all")
                }
            });
            return;
        };
        if self.lib.batch {
            return self.batch_view(ui, &groups);
        }
        let i = g
            .sources
            .iter()
            .copied()
            .find(|&i| ds.skills[i]["id"] == self.nav.id)
            .unwrap_or(g.sources[0]);
        let s = &ds.skills[i];
        if self.nav.id != s["id"] {
            self.pick_source(s, false, 0)
        }
        let explicit = self.nav.focus == self.nav.id;
        let compact = ui.spacing().button_padding.y <= 5. || ui.available_width() < 500.;
        self.library_hero(ui, g, s, explicit);
        ui.add_space(if compact { 10. } else { 20. });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 0.;
            let versions = if g.sources.len() > 1 {
                msg!("版本 {}", g.sources.len())
            } else {
                tr("版本").into()
            };
            for (i, name) in [
                tr("概览"),
                tr("文件"),
                &versions,
                tr("位置"),
                tr("验收规则"),
            ]
            .into_iter()
            .enumerate()
            {
                if tab(ui, name, self.nav.tab == i) {
                    self.nav.tab = i;
                }
            }
        });
        ui.add_space(if compact { 10. } else { 16. });
        ScrollArea::vertical()
            .id_salt(("library-detail", text(&s["id"]), explicit, self.nav.tab))
            .auto_shrink([false; 2])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.;
                match self.nav.tab {
                    0 => self.overview_tab(ui, g, s, explicit),
                    1 => self.files_tab(ui, s),
                    2 => self.versions_tab(ui, g, s),
                    3 => self.locations_tab(ui, g, s, explicit),
                    _ => self.rules_tab(ui, s),
                }
            });
    }
    fn library_hero(&mut self, ui: &mut Ui, g: &Group, s: &V, explicit: bool) {
        let narrow = ui.available_width() < 500.;
        let width = if narrow {
            ui.available_width()
        } else {
            ui.available_width() - 198.
        };
        ui.horizontal(|ui| {
            let (r, res) = ui.allocate_exact_size(vec2(width, 54.), Sense::hover());
            let p = ui.painter().clone();
            let r = r.translate(vec2(0., if narrow { 0. } else { 5. }));
            tile(
                &p,
                Rect::from_center_size(r.left_center() + vec2(22., 0.), vec2(44., 44.)),
                &g.slug,
            );
            draw_text(
                &p,
                r.left_top() + vec2(58., 15.),
                r.width() - 58.,
                title(s),
                FontId::new(20., medium()),
                pal().text,
            );
            res.on_hover_text(format!("{}\n{}", title(s), g.slug));
            let cat = text(&s["group"]);
            let mixed = !explicit
                && g.sources
                    .iter()
                    .any(|&i| self.data.skills[i]["category"] != s["category"]);
            let category = if mixed {
                tr("多个分类").into()
            } else if cat.is_empty() {
                myskills::organize::suggestion(&g.slug)
                    .map(|c| msg!("建议 · {c}", c))
                    .unwrap_or_else(|| tr("未分类").into())
            } else {
                cat.to_owned()
            };
            let w = (p
                .layout_no_wrap(category.clone(), FontId::proportional(12.), pal().muted)
                .size()
                .x
                + 30.)
                .min((r.width() - 58.) * 0.45);
            let at = r.left_top() + vec2(58., 42.);
            let button = Rect::from_min_size(at - vec2(0., 12.), vec2(w, 24.));
            let rr = ui
                .interact(button, ui.id().with("set-group"), Sense::click())
                .on_hover_cursor(CursorIcon::PointingHand);
            if rr.hovered() {
                p.rect_filled(button, 5, pal().soft);
            }
            glyph(&p, at + vec2(8., 0.), Glyph::Folder, pal().muted);
            draw_text(
                &p,
                at + vec2(21., 0.),
                w - 22.,
                &category,
                FontId::proportional(12.),
                pal().muted,
            );
            if rr
                .on_hover_text(msg!("移到分类 · {category}", category))
                .clicked()
            {
                self.assign_items(source_ids(g, &self.data, s, explicit))
            }
            let label = if explicit {
                format!("{} · {}", location_summary(s), short(&s["version"]))
            } else {
                g.source_summary()
            };
            let at = at + vec2(w + 3., 0.);
            let w = (p
                .layout_no_wrap(label.clone(), FontId::proportional(12.), pal().muted)
                .size()
                .x
                + 24.)
                .min(r.right() - at.x);
            let rr = ui
                .interact(
                    Rect::from_min_size(at - vec2(0., 12.), vec2(w, 24.)),
                    ui.id().with("source-menu"),
                    Sense::click(),
                )
                .on_hover_cursor(CursorIcon::PointingHand);
            if rr.hovered() {
                p.rect_filled(rr.rect, 5, pal().soft);
            }
            draw_text(
                &p,
                at,
                w - 17.,
                &label,
                FontId::proportional(12.),
                if explicit { pal().accent } else { pal().muted },
            );
            chev(&p, at + vec2(w - 10., 0.), true);
            let pop = ui.make_persistent_id("sources");
            if rr.clicked() {
                ui.memory_mut(|m| m.toggle_popup(pop))
            }
            popup_below_widget(ui, pop, &rr, PopupCloseBehavior::CloseOnClick, |ui| {
                ui.set_width(320.);
                let ds = self.data.clone();
                if ui
                    .selectable_label(!explicit, tr("全部来源  ·  同名历史"))
                    .clicked()
                {
                    self.pick_source(&ds.skills[g.sources[0]], false, self.nav.tab)
                }
                ui.separator();
                ScrollArea::vertical().max_height(320.).show(ui, |ui| {
                    for &i in &g.sources {
                        let source = &ds.skills[i];
                        let label = format!(
                            "{}    {}",
                            location_summary(source),
                            short(&source["version"])
                        );
                        if ui
                            .selectable_label(explicit && self.nav.id == source["id"], label)
                            .on_hover_text(display_path(
                                &self.db,
                                text(&source["locations"][0]["path"]),
                            ))
                            .clicked()
                        {
                            self.pick_source(source, true, self.nav.tab);
                            self.lib.expanded.insert(g.slug.clone());
                        }
                    }
                });
            });
            if !narrow {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.hero_buttons(ui, s, g, explicit)
                });
            }
        });
        if narrow {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    self.hero_buttons(ui, s, g, explicit)
                });
            });
        }
    }
    fn hero_buttons(&mut self, ui: &mut Ui, s: &V, g: &Group, explicit: bool) {
        ui.spacing_mut().item_spacing.x = 7.;
        if primary(ui, tr("AI 分析")) {
            self.run_advisor()
        }
        let (_, rr) = ui.allocate_exact_size(vec2(29., 32.), Sense::click());
        hover(ui, &rr, Glyph::More);
        let pop = ui.make_persistent_id("skill-actions");
        if rr.clicked() {
            ui.memory_mut(|m| m.toggle_popup(pop))
        }
        let rr = rr.on_hover_text(tr("更多操作"));
        popup_below_widget(ui, pop, &rr, PopupCloseBehavior::CloseOnClick, |ui| {
            self.skill_menu(ui, s, g, explicit)
        });
        let star = if explicit {
            s["starred"] == true
        } else {
            g.starred
        };
        let (r, rr) = ui.allocate_exact_size(vec2(29., 32.), Sense::click());
        if rr.hovered() {
            ui.painter().rect_filled(r, 7, pal().soft);
        }
        marker(ui.painter(), r.center(), star, 8.);
        if rr
            .on_hover_text(if star {
                tr("取消收藏")
            } else {
                tr("收藏")
            })
            .clicked()
        {
            let ids = source_ids(g, &self.data, s, explicit);
            self.edit_categories(
                Change::Star(&ids, !star),
                if star {
                    tr("已取消收藏")
                } else {
                    tr("已收藏")
                },
            );
        }
    }

    fn overview_tab(&mut self, ui: &mut Ui, g: &Group, s: &V, explicit: bool) {
        self.governance_actions(ui, g, s, explicit);
        if g.sources.iter().any(|&i| {
            let source = &self.data.skills[i];
            (!explicit || source["id"] == s["id"]) && !list(&source["moveCandidates"]).is_empty()
        }) {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(pal().warn, tr("发现内容相同的旧位置，尚未关联历史。"));
                if link(ui, tr("核对位置")) {
                    self.nav.tab = 3;
                }
            });
        }
        let desc = text(&s["desc"]);
        if desc.is_empty() {
            muted(ui, tr("入口不可读，请核对安装位置。"))
        } else if desc.chars().count() > 260 {
            let expanded = ui.id().with(("description", &g.slug));
            let on = ui.data(|d| d.get_temp::<bool>(expanded).unwrap_or(false));
            let preview = truncate(desc, 260);
            paragraph(ui, if on { desc } else { &preview }, 14., 25.);
            if link(
                ui,
                if on {
                    tr("收起说明")
                } else {
                    tr("查看全文")
                },
            ) {
                ui.data_mut(|d| d.insert_temp(expanded, !on))
            }
        } else {
            paragraph(ui, desc, 14., 25.)
        }
        section(ui);
        if !explicit {
            self.history_rows(ui, g, s);
        }
        self.lib.reports.refresh(&self.db, &self.data);
        if let Some(err) = &self.lib.reports.error {
            ui.colored_label(pal().warn, msg!("实验记录暂不可用 · {err}", err));
            return;
        }
        let rows = self.lib.reports.rows.clone();
        let reports = rows
            .iter()
            .filter(|(_, p)| p["skill"] == g.slug && (!explicit || for_source(p, s)))
            .collect::<Vec<_>>();
        if !reports.is_empty() || explicit {
            if !explicit {
                section(ui);
            }
            ui.horizontal(|ui| {
                heading(
                    ui,
                    if !explicit {
                        tr("对照实验")
                    } else if is_draft(s) {
                        tr("草稿验证")
                    } else {
                        tr("版本验证")
                    },
                    15.,
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if link(ui, tr("新建实验")) {
                        self.open_lab(s)
                    }
                });
            });
            if reports.is_empty() {
                muted(
                    ui,
                    tr("还没有匹配此版本的实验。先选择验收用例，再与其他版本做对照。"),
                );
            }
            for (owner, plan) in reports {
                let name = text(&plan["name"]);
                let ver = if explicit && is_draft(s) {
                    &plan["candidateVersion"]
                } else {
                    &plan["version"]
                };
                let label = format!(
                    "{}  ·  {}  ·  {}",
                    text(&plan["agents"][0]),
                    short(ver),
                    shown(&plan["created"])
                );
                ui.horizontal(|ui| {
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 53.), Sense::click());
                    let p = ui.painter();
                    if res.hovered() {
                        p.rect_filled(r, 7, pal().soft);
                    }
                    glyph(
                        p,
                        r.left_center() + vec2(15., 0.),
                        Glyph::Flask,
                        pal().accent,
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(35., -10.),
                        r.width() - 70.,
                        name,
                        FontId::new(14., medium()),
                        pal().text,
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(35., 11.),
                        r.width() - 70.,
                        &label,
                        FontId::proportional(12.),
                        pal().muted,
                    );
                    chev(p, r.right_center() - vec2(13., 0.), false);
                    if res.on_hover_text(tr("查看实验报告")).clicked() {
                        if self.data.skills.iter().any(|x| x["id"] == *owner) {
                            self.go(Page::Labs);
                            self.nav.id = owner.clone();
                            self.lab.open_report(owner, text(&plan["uid"]));
                        } else {
                            self.note(tr("实验的原始技能不在当前索引中，请恢复来源后查看。"))
                        }
                    }
                });
            }
            if explicit {
                muted(
                    ui,
                    msg!(
                        "只列出指纹匹配的实验。另有 {} 场同名会话，未归入此版本。",
                        g.sessions
                    ),
                );
                ui.horizontal_wrapped(|ui| {
                    if outline(ui, tr("查看同名历史")) {
                        self.nav.focus.clear();
                        self.nav.id = text(&self.data.skills[g.sources[0]]["id"]).into()
                    }
                    if !text(&s["version"]).is_empty() && outline(ui, tr("预览分发")) {
                        self.deploy([text(&s["id"]).into()])
                    }
                });
            }
        }
    }
    fn open_lab(&mut self, s: &V) {
        let id = text(&s["id"]);
        let ds = self.data.clone();
        if is_draft(s) && s["archived"] != true && !text(&s["version"]).is_empty() {
            let mut choices = lab_baselines(&ds, s);
            if self.nav.focus == self.nav.id
                && self
                    .skill()
                    .is_some_and(|v| !is_draft(v) && v["slug"] == s["slug"])
            {
                if let Some(origin) = choices.find(|v| v["id"] == self.nav.id) {
                    self.compare_draft(origin, id);
                } else {
                    self.note(tr(
                        "所选原件与草稿相同，或原件版本不可用。请核对后选择其他原件。",
                    ));
                }
                return;
            }
            if let Some(origin) = choices.next() {
                if choices.next().is_some() {
                    self.open(Dialog::LabBaseline(id.into(), Arc::downgrade(&ds)));
                } else {
                    self.compare_draft(origin, id);
                }
                return;
            }
        }
        self.go(Page::Labs);
        self.nav.id = id.into();
    }
    fn compare_draft(&mut self, origin: &V, draft: &str) {
        self.go(Page::Labs);
        self.nav.id = text(&origin["id"]).into();
        self.lab.compare_version(&self.nav.id, draft);
    }
    pub(in crate::ui) fn choose_lab_baseline(
        &mut self,
        ui: &mut Ui,
        id: &str,
        index: &Weak<Dataset>,
    ) {
        heading(ui, tr("选择实验基线"), 20.);
        let ds = self.data.clone();
        let Some(draft) = ds
            .skills
            .iter()
            .find(|s| s["id"] == id)
            .filter(|_| Weak::ptr_eq(index, &Arc::downgrade(&ds)))
        else {
            muted(ui, tr("索引已变化，请关闭后重新核对原件和草稿。"));
            return;
        };
        muted(
            ui,
            msg!(
                "{} · 草稿 {}。实验将保存在所选原件的记录中。",
                text(&draft["slug"]),
                short(&draft["version"])
            ),
        );
        for origin in lab_baselines(&ds, draft) {
            ui.separator();
            let selected = ui
                .horizontal_wrapped(|ui| {
                    ui.strong(location_summary(origin));
                    ui.monospace(short(&origin["version"]));
                    outline(ui, tr("选作基线"))
                })
                .inner;
            let path = display_path(&self.db, text(&origin["locations"][0]["path"]));
            ui.add(Label::new(path).wrap().selectable(true));
            if selected {
                self.compare_draft(origin, id);
                return;
            }
        }
    }
    fn history_rows(&mut self, ui: &mut Ui, g: &Group, s: &V) {
        if g.sessions == 0 {
            heading(ui, tr("暂无同名会话"), 16.);
            muted(
                ui,
                tr("当前快照没有这个名称的调用记录。可以先定义验收标准。"),
            );
            if outline(ui, tr("添加验收规则")) {
                self.open(Dialog::Rule);
                self.form.text = text(&s["rule"]).into();
            }
            return;
        }
        let ds = self.data.clone();
        let slug = g.slug.as_str();
        ui.horizontal(|ui| {
            heading(ui, tr("同名历史"), 15.);
            muted(ui, msg!("{} 场会话", g.sessions));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if link(ui, tr("跨端对比  →")) {
                    self.comparison.days = 0;
                    self.go(Page::Compare)
                }
            });
        });
        let mut totals = BTreeMap::<&str, (usize, usize)>::new();
        let (mut pass, mut checked) = (0, 0);
        for &i in self.ids(slug) {
            let r = &ds.sessions[i];
            let reviews = grade(r, slug);
            pass += (reviews == 1) as usize;
            checked += (reviews != 0) as usize;
            let stat = totals.entry(text(&r["agent"])).or_default();
            stat.0 += 1;
            stat.1 += (!r["stats"][slug]["failureTurn"].is_null()) as usize;
        }
        let mut totals = totals.into_iter().collect::<Vec<_>>();
        totals.sort_by_key(|(_, stat)| std::cmp::Reverse(stat.0));
        // The bars share a scale. Reserve the widest label in each column,
        // even when the longest failure message belongs to a different agent.
        let mut widths = [0_f32; 3];
        let rows = totals
            .into_iter()
            .map(|(agent, (n, f))| {
                let status = if f > 0 {
                    msg!("失败信号 {f} 场", f)
                } else {
                    tr("未见失败信号").into()
                };
                let p = ui.painter();
                let labels = [
                    p.layout_no_wrap(agent.into(), FontId::new(14., medium()), pal().text),
                    p.layout_no_wrap(msg!("{n} 场", n), FontId::proportional(14.), pal().text),
                    p.layout_no_wrap(
                        status,
                        FontId::proportional(12.),
                        if f > 0 { pal().warn } else { pal().muted },
                    ),
                ];
                for (width, label) in widths.iter_mut().zip(&labels) {
                    *width = width.max(label.size().x);
                }
                (agent, n, labels)
            })
            .collect::<Vec<_>>();
        let [name_w, count_w, status_w] = widths;
        let bar_start = 29. + name_w + 12.;
        let tail = count_w + status_w + 24.;
        let stacked = ui.available_width() < bar_start + 40. + tail;
        for (agent, n, [name, count, status]) in rows {
            let height = if stacked { 50. } else { 28. };
            let (r, res) =
                ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
            let p = ui.painter();
            if res.hovered() {
                p.rect_filled(r, 6, pal().soft);
            }
            let y = r.top() + 14.;
            agent_badge(p, pos2(r.left() + 11., y), agent);
            p.galley(
                pos2(r.left() + 29., y - name.size().y / 2.),
                name,
                pal().text,
            );
            let end = if stacked { r.right() } else { r.right() - tail };
            let rect = Rect::from_min_max(pos2(r.left() + bar_start, y - 4.), pos2(end, y + 4.));
            p.rect_filled(rect, 4, pal().soft);
            p.rect_filled(
                Rect::from_min_size(
                    rect.min,
                    vec2((rect.width() * n as f32 / g.sessions as f32).max(4.), 8.),
                ),
                4,
                pal().sea,
            );
            let right = pos2(r.right(), r.bottom() - 14.);
            right_label(p, right - vec2(status_w + 12., 0.), count);
            right_label(p, right, status);
            if res
                .on_hover_text(msg!("{agent} · 查看跨端对比", agent))
                .clicked()
            {
                self.comparison.days = 0;
                self.go(Page::Compare);
                self.nav.agent = agent.into();
            }
        }
        ui.add_space(3.);
        let line = if checked > 0 {
            msg!("已核验 {checked} 场，{pass} 场通过。", checked, pass)
        } else {
            tr("暂无人工核验。").into()
        };
        muted(
            ui,
            msg!("按同名事件归入会话，无法确认当时版本。{line}", line),
        );
        section(ui);
        ui.horizontal(|ui| {
            heading(ui, tr("最近会话"), 15.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if g.sessions > 4 {
                    let more = self.lib.more == slug;
                    let label = if more {
                        tr("收起").to_owned()
                    } else {
                        msg!("查看全部 {} 场", g.sessions)
                    };
                    if link(ui, &label) {
                        self.lib.more = if more { String::new() } else { slug.to_owned() };
                    }
                }
            });
        });
        let limit = if self.lib.more == slug {
            g.sessions
        } else {
            g.sessions.min(4)
        };
        let ids = &self.ids(slug)[..limit];
        let window = myskills::evidence::Window::new(&ds, 0);
        let mut jump = None;
        ui.spacing_mut().item_spacing.y = 0.;
        for &i in ids {
            let row = &ds.sessions[i];
            let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), 69.), Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            let p = ui.painter();
            if res.hovered() {
                p.rect_filled(r.shrink2(vec2(0., 2.)), 7, pal().soft);
            }
            p.hline(r.x_range(), r.bottom(), Stroke::new(1_f32, pal().line));
            let agent = text(&row["agent"]);
            let project = myskills::i18n::project(text(&row["project"]));
            let Some(sample) = history::Sample::collect(row, i, slug, window, false, "") else {
                continue;
            };
            let latest = &row["events"][sample.latest];
            let meta = format!("{agent} · {}", model(row, latest));
            let stat = &row["stats"][slug];
            let failed = !stat["failureTurn"].is_null();
            let evidence = if sample.recovered.is_some() {
                tr("失败后恢复")
            } else if failed {
                tr("有失败信号")
            } else {
                tr(history::LABELS[sample.level])
            };
            let font = FontId::proportional(12.);
            let proof = p.layout_no_wrap(
                evidence.into(),
                font.clone(),
                if failed { pal().warn } else { pal().muted },
            );
            let rating = grade(row, slug);
            let review = p.layout_no_wrap(
                [tr("待核验"), tr("通过"), tr("未通过")][rating].into(),
                font.clone(),
                [pal().muted, pal().accent, pal().bad][rating],
            );
            let stamp = p.text(
                r.right_center() - vec2(29., 0.),
                Align2::RIGHT_CENTER,
                history::timestamp(&latest["time"]),
                font,
                pal().muted,
            );
            let end = stamp.left_center() - vec2(12., 0.);
            let available = end.x - r.left() - 40. - 12.;
            let inline = proof.size().x + 12. + review.size().x;
            let w = if available - inline >= 160. {
                right_label(p, end - vec2(review.size().x + 12., 0.), proof);
                right_label(p, end, review);
                available - inline
            } else {
                let column = proof.size().x.max(review.size().x);
                right_label(p, end - vec2(0., 11.), proof);
                right_label(p, end + vec2(0., 11.), review);
                available - column
            };
            agent_badge(p, r.left_center() + vec2(14., 0.), agent);
            draw_text(
                p,
                r.left_center() + vec2(40., -11.),
                w,
                if project.is_empty() { agent } else { project },
                FontId::new(14., medium()),
                pal().text,
            );
            draw_text(
                p,
                r.left_center() + vec2(40., 11.),
                w,
                &meta,
                FontId::proportional(12.),
                pal().muted,
            );
            chev(p, r.right_center() - vec2(8., 0.), false);
            if res
                .on_hover_text(msg!(
                    "{project}\n最近事件 · {meta}\n{} 条事件 · 最高证据 {} · {}",
                    project,
                    meta,
                    sample.count,
                    tr(history::LABELS[sample.level]),
                    signal(stat)
                ))
                .clicked()
            {
                jump = Some((text(&row["id"]), sample.latest))
            }
        }
        ui.spacing_mut().item_spacing.y = 8.;
        if let Some((sid, index)) = jump {
            self.open_replay_event(sid, slug, Some(index));
        }
    }

    fn files_tab(&mut self, ui: &mut Ui, s: &V) {
        if self.file_id != self.nav.id {
            self.file_id = self.nav.id.clone();
            self.file = "SKILL.md".into();
            self.files = catalog::source(s)
                .and_then(|src| catalog::bundle(&src))
                .map(|f| f.into_iter().map(|(n, _)| n).collect())
                .unwrap_or_else(|_| vec![self.file.clone()]);
            self.preview = catalog::preview(s, &self.file).unwrap_or_else(|e| e.to_string());
        }
        ui.horizontal_wrapped(|ui| {
            bounded_combo(
                ui,
                "file",
                &self.file.clone(),
                (ui.available_width() - 190.).clamp(80., 310.),
                |ui| {
                    for file in &self.files {
                        if ui
                            .selectable_value(&mut self.file, file.clone(), file)
                            .changed()
                        {
                            self.preview =
                                catalog::preview(s, file).unwrap_or_else(|e| e.to_string())
                        }
                    }
                },
            );
            if tool(ui, Glyph::Copy, "", 32., false, tr("复制脱敏内容")) {
                ui.ctx().copy_text(self.preview.clone());
                self.note(tr("已复制脱敏内容"))
            }
            if outline(ui, tr("编辑为草稿")) {
                self.edit(s)
            }
        });
        muted(
            ui,
            format!(
                "{}   ·   {}   ·   {}",
                location_summary(s),
                short(&s["version"]),
                display_path(&self.db, text(&s["locations"][0]["path"]))
            ),
        );
        muted(ui, tr("只读预览 · 已过滤常见凭据"));
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(
                Label::new(
                    RichText::new(&self.preview)
                        .monospace()
                        .size(13.)
                        .line_height(Some(22.)),
                )
                .wrap()
                .selectable(true),
            );
        });
    }
    fn versions_tab(&mut self, ui: &mut Ui, g: &Group, s: &V) {
        let ds = self.data.clone();
        for drafts in [false, true] {
            let count = if drafts {
                g.drafts
            } else {
                g.sources.len() - g.drafts
            };
            if count == 0 {
                continue;
            }
            heading(
                ui,
                &format!(
                    "{}    {count}",
                    if drafts { tr("草稿") } else { tr("原件") }
                ),
                15.,
            );
            for &i in g
                .sources
                .iter()
                .filter(|&&i| is_draft(&ds.skills[i]) == drafts)
            {
                let x = &ds.skills[i];
                let active = self.nav.id == x["id"];
                ui.push_id(i, |ui| {
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 60.), Sense::click());
                    let p = ui.painter();
                    if res.hovered() {
                        p.rect_filled(r, 7, pal().soft);
                    }
                    if drafts {
                        glyph(
                            p,
                            r.left_center() + vec2(15., 0.),
                            Glyph::Edit,
                            pal().accent,
                        )
                    } else {
                        agent_badge(
                            p,
                            r.left_center() + vec2(15., 0.),
                            text(&x["locations"][0]["agent"]),
                        );
                    }
                    let path = display_path(&self.db, text(&x["locations"][0]["path"]));
                    draw_text(
                        p,
                        r.left_center() + vec2(38., -11.),
                        r.width() - 145.,
                        &location_summary(x),
                        FontId::new(14., medium()),
                        if active { pal().accent } else { pal().text },
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(38., 11.),
                        r.width() - 145.,
                        &path,
                        FontId::proportional(12.),
                        pal().muted,
                    );
                    p.text(
                        r.right_center() - vec2(32., 0.),
                        Align2::RIGHT_CENTER,
                        short(&x["version"]),
                        FontId::monospace(12.),
                        pal().muted,
                    );
                    chev(p, r.right_center() - vec2(10., 0.), false);
                    if res.on_hover_text(path).clicked() {
                        self.pick_source(x, true, 0);
                        self.lib.expanded.insert(g.slug.clone());
                    }
                    ui.horizontal_wrapped(|ui| {
                        let shared = !drafts && list(&x["locations"]).len() > 1;
                        if (!active || shared) && link(ui, tr("比较整包")) {
                            if drafts || is_draft(s) {
                                self.open(Dialog::Diff(i));
                            } else if let Some(&left) =
                                g.sources.iter().find(|&&j| ds.skills[j]["id"] == s["id"])
                            {
                                self.compare_installs(&g.sources, Some((left, i)));
                            }
                        }
                        if link(ui, tr("查看文件")) {
                            self.pick_source(x, true, 1)
                        }
                        if drafts && link(ui, tr("对照实验")) {
                            self.open_lab(x)
                        }
                    });
                    ui.separator();
                });
            }
        }
        heading(ui, tr("完整包指纹"), 15.);
        for (ver, t) in ds.versions.get(&self.nav.id).into_iter().flatten() {
            muted(
                ui,
                msg!(
                    "首次观测于 {}  {}",
                    shown(&json!(t)),
                    if ver == text(&s["version"]) {
                        tr("当前版本")
                    } else {
                        ""
                    }
                ),
            );
            ui.add(
                Label::new(RichText::new(ver).monospace().size(12.))
                    .wrap()
                    .selectable(true),
            );
        }
        if text(&s["version"]).is_empty() {
            muted(ui, tr("未取得完整指纹，请核对链接和文件大小。"))
        }
        if outline(ui, tr("检查上游更新")) {
            self.open_upstream()
        }
    }
    fn locations_tab(&mut self, ui: &mut Ui, g: &Group, s: &V, explicit: bool) {
        let ds = self.data.clone();
        let places = g
            .sources
            .iter()
            .copied()
            .filter(|&i| !explicit || ds.skills[i]["id"] == s["id"])
            .collect::<Vec<_>>();
        let total = places
            .iter()
            .map(|&i| list(&ds.skills[i]["locations"]).len())
            .sum::<usize>();
        ui.horizontal_wrapped(|ui| {
            heading(ui, &msg!("安装位置    {total}", total), 15.);
            if primary(ui, tr("预览分发")) {
                self.deploy([text(&s["id"]).into()])
            }
            if outline(ui, tr("变更与回退")) {
                self.open(Dialog::History)
            }
        });
        muted(
            ui,
            tr("安装位置来自本机扫描。实际是否加载，请到会话复盘核对。"),
        );
        for i in places {
            let x = &ds.skills[i];
            ui.push_id(i, |ui| {
                for l in list(&x["locations"]) {
                    let (r, res) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 55.), Sense::click());
                    let p = ui.painter();
                    if res.hovered() {
                        p.rect_filled(r, 7, pal().soft);
                    }
                    agent_badge(p, r.left_center() + vec2(15., 0.), text(&l["agent"]));
                    let state = if l["broken"] == true {
                        tr(" · 断链")
                    } else if l["blocked"] == true {
                        tr(" · 受限")
                    } else if l["link"] == true {
                        tr(" · 链接")
                    } else {
                        ""
                    };
                    let location =
                        format!("{} · {}{state}", text(&l["agent"]), tr(text(&l["scope"])));
                    let path = display_path(&self.db, text(&l["path"]));
                    draw_text(
                        p,
                        r.left_center() + vec2(38., -11.),
                        r.width() - 131.,
                        &location,
                        FontId::new(14., medium()),
                        if l["broken"] == true || l["blocked"] == true {
                            pal().warn
                        } else {
                            pal().text
                        },
                    );
                    draw_text(
                        p,
                        r.left_center() + vec2(38., 11.),
                        r.width() - 131.,
                        &path,
                        FontId::proportional(12.),
                        pal().muted,
                    );
                    p.text(
                        r.right_center() - vec2(10., 0.),
                        Align2::RIGHT_CENTER,
                        short(&x["version"]),
                        FontId::monospace(12.),
                        pal().muted,
                    );
                    if res
                        .on_hover_text(msg!("{path}\n点击复制完整路径", path))
                        .clicked()
                    {
                        ui.ctx().copy_text(text(&l["path"]).to_owned());
                        self.note(tr("已复制位置路径"))
                    }
                    if l["link"] == true {
                        muted(
                            ui,
                            format!("→  {}", display_path(&self.db, text(&l["target"]))),
                        )
                    }
                }
                self.asset_identity(ui, x);
                ui.horizontal_wrapped(|ui| {
                    if link(ui, tr("查看文件")) {
                        self.pick_source(x, true, 1)
                    }
                    if !explicit && g.sources.len() > 1 && link(ui, tr("分发此版本")) {
                        self.deploy([text(&x["id"]).into()])
                    }
                    if link(ui, tr("移除预览")) {
                        self.cleanup_locations(vec![text(&x["id"]).into()])
                    }
                });
                ui.separator();
            });
        }
    }
    fn rules_tab(&mut self, ui: &mut Ui, s: &V) {
        ui.horizontal_wrapped(|ui| {
            heading(ui, tr("验收规则"), 15.);
            if outline(ui, tr("添加规则")) {
                let id = self.nav.id.clone();
                self.go(Page::Labs);
                self.lab.new_rule(&id);
            }
        });
        muted(
            ui,
            tr("用例可在对照实验中复用。人工复核依据随当前来源保存在本机。"),
        );
        self.lib.reports.refresh(&self.db, &self.data);
        let rows = self.lib.reports.rows.clone();
        let ds = self.data.clone();
        let ids = ds
            .skills
            .iter()
            .filter(|x| x["slug"] == s["slug"])
            .map(|x| text(&x["id"]))
            .collect::<HashSet<_>>();
        for (owner, case) in rows
            .iter()
            .filter(|(id, c)| ids.contains(id.as_str()) && c["rule"].is_string())
        {
            panel().show(ui, |ui| {
                ui.set_width(ui.available_width());
                heading(ui, text(&case["name"]), 15.);
                paragraph(ui, text(&case["task"]), 14., 22.);
                paragraph(ui, text(&case["rule"]), 14., 22.);
                if link(ui, tr("查看用例")) {
                    self.go(Page::Labs);
                    self.lab.open_case(owner, text(&case["uid"]));
                    self.nav.id = owner.clone();
                }
            });
        }
        if let Some(err) = &self.lib.reports.error {
            ui.colored_label(pal().warn, msg!("验收用例暂不可用 · {err}", err));
        }
        section(ui);
        heading(ui, tr("人工复核依据"), 15.);
        panel().show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(
                s["rule"]
                    .as_str()
                    .filter(|x| !x.is_empty())
                    .unwrap_or(tr("尚未填写验收规则。")),
            );
        });
        if primary(ui, tr("编辑规则")) {
            self.open(Dialog::Rule);
            self.form.text = text(&s["rule"]).into()
        }
    }
}

#[cfg(test)]
#[test]
fn experimental_history_uses_name_and_matching_fingerprint() {
    let plan = json!({"skill":"tool","version":"abc","candidateVersion":"def"});
    let mut source = json!({"slug":"tool","version":"abc","locations":[{"scope":"个人"}]});
    assert!(for_source(&plan, &source));
    source["locations"][0]["scope"] = json!("草稿");
    assert!(!for_source(&plan, &source));
    source["version"] = json!("def");
    assert!(for_source(&plan, &source));
    source["slug"] = json!("other");
    assert!(!for_source(&plan, &source));
    assert!(!for_source(
        &json!({"skill":"other"}),
        &json!({"slug":"other"})
    ));
}

#[cfg(test)]
#[test]
fn library_history_and_search_fit_localized_labels() -> Result<()> {
    let root = tempfile::tempdir()?;
    let db = Store::new(root.path().into(), root.path().join("state"))?;
    let mut ds = db.load()?;
    ds.skills = vec![json!({"id":"a","slug":"alpha","locations":[{"scope":"个人"}]})];
    ds.sessions = vec![json!({
        "id":"s", "project":"demo", "agent":"DeepSeek Harness",
        "events":[{"skill":"alpha","kind":"inferred","time":1700000000}],
        "stats":{"alpha":{"count":1,"inferred":true}}
    })];
    let ctx = Context::default();
    let mut app = App::new(&ctx, db, ds, false);
    let groups = app.groups();
    let skill = app.data.skills[0].clone();
    for locale in myskills::i18n::Locale::ALL {
        myskills::i18n::in_locale(locale, || {
            ctx.set_fonts(app_fonts());
            for (width, search_width) in [(360., 140.), (520., 180.), (790., 310.)] {
                style::apply(&ctx, width < 600., width < 400.);
                let hints = (tr("搜索技能或版本"), tr("搜索技能"));
                let frame = ctx.run(
                    RawInput {
                        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width + 16., 600.))),
                        ..Default::default()
                    },
                    |ctx| {
                        CentralPanel::default().show(ctx, |ui| {
                            search(ui, &mut String::new(), search_width, hints, &mut false);
                            app.history_rows(ui, &groups[0], &skill);
                        });
                    },
                );
                let rect = |label: &str| {
                    frame.shapes.iter().rev().find_map(|s| match &s.shape {
                        Shape::Text(t) if t.galley.text() == label => {
                            let r = Rect::from_min_size(t.pos, t.galley.size());
                            assert!(
                                s.clip_rect.contains_rect(r),
                                "{label} clipped at {width}: {r:?} / {:?}",
                                s.clip_rect
                            );
                            Some(r)
                        }
                        _ => None,
                    })
                };
                let hint = rect(hints.0)
                    .or_else(|| rect(hints.1))
                    .or_else(|| rect(tr("搜索")));
                assert!(hint.is_some(), "missing search hint at {width}");
                if search_width > 300. {
                    assert!(rect(hints.0).is_some());
                }
                let count = rect(&msg!("{n} 场", 1)).unwrap();
                let status = rect(tr("未见失败信号")).unwrap();
                assert!(
                    count.right() + 8. <= status.left(),
                    "{count:?} / {status:?}"
                );
                let evidence = rect(tr("推断读取")).unwrap();
                let review = rect(tr("待核验")).unwrap();
                let date = rect(&history::timestamp(&json!(1700000000))).unwrap();
                assert!(!evidence.intersects(review), "{evidence:?} / {review:?}");
                assert!(evidence.right().max(review.right()) + 8. <= date.left());
            }
        });
    }
    Ok(())
}
