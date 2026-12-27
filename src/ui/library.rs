use super::*;
use myskills::evidence::{events, model};
use myskills::i18n::{msg, tr};

fn manual(row: &V) -> impl Iterator<Item = &str> {
    row["stats"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, stat)| stat["manual"] == true)
        .map(|(slug, _)| slug.as_str())
}

// Match the same fields as the unrestricted sidebar. A model- or
// skill-scoped search must still be evaluated on a single matching event.
pub(super) fn search_terms(row: &V) -> String {
    let mut fields = String::with_capacity(96);
    let mut push = |s: &str| {
        fields.push_str(s);
        fields.push('\n');
    };
    for key in ["project", "agent"] {
        push(text(&row[key]));
    }
    push(&format!("#{}", text(&row["id"])));
    push(&replay_search::time_terms(&row["time"]));
    for e in events(row) {
        push(text(&e["skill"]));
        push(model(row, e));
    }
    for key in manual(row) {
        push(key);
    }
    if list(&row["events"]).is_empty() {
        push(text(&row["model"]));
    }
    fields.to_lowercase()
}
fn scoped_events<'a>(row: &'a V, nav: &'a Nav) -> impl Iterator<Item = (usize, &'a V)> {
    events(row).enumerate().filter(move |(_, e)| {
        (nav.model.is_empty() || model(row, e) == nav.model)
            && (nav.mode != 1 || nav.focus.is_empty() || e["skill"] == nav.focus)
    })
}

fn matching_events<'a>(row: &'a V, nav: &'a Nav) -> impl Iterator<Item = (usize, &'a V)> {
    scoped_events(row, nav).filter(|(_, e)| match nav.filter.as_str() {
        "有失败回执" => e["failed"] == true,
        "待核验" => grade(row, text(&e["skill"])) == 0,
        _ => true,
    })
}

fn selected_event(row: &V, nav: &Nav) -> Option<usize> {
    matching_events(row, nav)
        .max_by_key(|(_, e)| e["time"].as_f64().filter(|t| *t > 0.).map(f64::to_bits))
        .map(|(i, _)| i)
}

pub(super) fn matching_skill<'a>(row: &'a V, nav: &Nav) -> Option<&'a str> {
    if event_scoped(nav) || matches!(nav.filter.as_str(), "有失败回执" | "待核验") {
        return selected_event(row, nav).map(|i| text(&row["events"][i]["skill"]));
    }
    if nav.filter == "补录预期" {
        return manual(row).next();
    }
    None
}

fn event_scoped(nav: &Nav) -> bool {
    !nav.model.is_empty() || (nav.mode == 1 && !nav.focus.is_empty())
}

fn sidebar_time<'a>(row: &'a V, nav: &Nav) -> &'a V {
    if event_scoped(nav) {
        selected_event(row, nav).map_or(&V::Null, |i| &row["events"][i]["time"])
    } else {
        &row["time"]
    }
}

fn sidebar_counts(row: &V, nav: &Nav) -> (usize, usize) {
    let mut failures = 0;
    let mut skills = HashSet::new();
    for (_, e) in scoped_events(row, nav) {
        skills.insert(text(&e["skill"]));
        failures += usize::from(e["failed"] == true);
    }
    (skills.len(), failures)
}

pub(super) fn location_summary(s: &V) -> String {
    let locations = list(&s["locations"]);
    if locations.len() > 1 {
        return msg!("{} 个位置", locations.len());
    }
    let loc = &s["locations"][0];
    if loc["scope"] == "共享" {
        tr("共享目录").into()
    } else {
        format!("{} · {}", text(&loc["agent"]), tr(text(&loc["scope"])))
    }
}

pub(super) fn signal(v: &V) -> &'static str {
    if v["recovered"] == true {
        tr("入口失败后恢复")
    } else if !v["failureTurn"].is_null() {
        tr("请求失败")
    } else if v["loaded"] == true {
        tr("明确加载")
    } else if v["read"] == true {
        tr("读取入口")
    } else if v["inferred"] == true {
        tr("推断读取")
    } else if v["manual"] == true {
        tr("人工补录")
    } else {
        tr("仅有请求")
    }
}
impl App {
    pub(super) fn ids(&self, slug: &str) -> &[usize] {
        self.lookup.get(slug).map(Vec::as_slice).unwrap_or_default()
    }
    pub(super) fn matches_session(&self, r: &V, q: &str) -> bool {
        if !self.nav.agent.is_empty() && r["agent"] != self.nav.agent {
            return false;
        }
        if !self.nav.project.is_empty() && r["project"] != self.nav.project {
            return false;
        }
        let nav = &self.nav;
        if (nav.filter == "主会话" && !text(&r["parent"]).is_empty())
            || (nav.filter == "子线程" && text(&r["parent"]).is_empty())
        {
            return false;
        }
        if nav.filter == "补录预期" && manual(r).next().is_none() {
            return false;
        }
        if (event_scoped(nav)
            || matches!(nav.filter.as_str(), "有技能事件" | "待核验" | "有失败回执"))
            && matching_events(r, nav).next().is_none()
        {
            return false;
        }
        q.is_empty() || self.session_hit(r, q).is_some()
    }

    pub(super) fn folded_summary(&self) -> Option<String> {
        let scheduled = self.lib.sessions.scheduled;
        (self.nav.fold_scheduled && scheduled.total != 0).then(|| scheduled.summary())
    }

    pub(super) fn expand_scheduled(&mut self) {
        let scheduled = self.lib.sessions.scheduled;
        self.nav.fold_scheduled = false;
        self.nav.session_scroll = None;
        self.reveal = true;
        let ds = self.data.clone();
        let Some(i) = scheduled.first else { return };
        let row = &ds.sessions[i];
        self.pick_sidebar(row);
        self.nav.open_thread = text(&ds.sessions[self.threads.root(i)]["id"]).into();
        if let Some(j) = scheduled.failed_event {
            self.replay.focus_index(text(&row["id"]), j);
            self.replay.read_selected(text(&row["id"]));
        }
    }
}

mod detail;
mod governance;
pub(super) mod history;
mod replay_search;
mod rows;
mod sessions;
use myskills::organize::Change;
use rows::Group;
const STAR: usize = 2;
const DRAFT: usize = 3;

#[derive(Default)]
pub(super) struct LibraryUi {
    index: rows::Index,
    governance: governance::State,
    sessions: rows::SessionIndex,
    session_view: sessions::View,
    pub(super) history: history::Index,
    filters_open: bool,
    sort: usize,
    expanded: HashSet<String>,
    batch: bool,
    selected: HashSet<String>,
    anchor: String,
    more: String,
    reports: detail::Reports,
}
struct Drag(Vec<String>);

fn is_draft(s: &V) -> bool {
    s["locations"][0]["scope"] == "草稿"
}

fn draw_text(p: &Painter, origin: Pos2, width: f32, value: &str, face: FontId, ink: C) {
    let g = clipped(p, value, face, ink, width.max(1.));
    p.galley(origin - vec2(0., g.size().y / 2.), g, ink);
}
fn chev(p: &Painter, at: Pos2, open: bool) {
    let (x, y) = if open {
        (vec2(4., 0.), vec2(0., 2.))
    } else {
        (vec2(0., 4.), vec2(2., 0.))
    };
    p.add(Shape::line(
        vec![at - x - y, at + y, at + x - y],
        Stroke::new(1.4_f32, pal().muted),
    ));
}
fn hover(ui: &Ui, r: &Response, icon: Glyph) {
    if r.hovered() {
        ui.painter().rect_filled(r.rect, 7, pal().soft);
    }
    glyph(ui.painter(), r.rect.center(), icon, pal().muted)
}
fn search(
    ui: &mut Ui,
    q: &mut String,
    width: f32,
    hints: (&str, &str),
    focus: &mut bool,
) -> Response {
    let padding = Margin {
        left: 31,
        right: 8,
        top: 6,
        bottom: 6,
    };
    let font = FontId::proportional(13.);
    let hint = [hints.0, hints.1]
        .into_iter()
        .find(|s| {
            ui.painter()
                .layout_no_wrap((*s).into(), font.clone(), pal().muted)
                .size()
                .x
                <= width - padding.sum().x - 2.
        })
        .unwrap_or(tr("搜索"));
    let resp = ui.add_sized(
        [width, 34.],
        TextEdit::singleline(q)
            .background_color(pal().soft)
            .text_color(pal().text)
            .vertical_align(Align::Center)
            .font(font)
            .margin(padding)
            .hint_text(hint),
    );
    // egui 0.31 gives TextEdit's inner text rect. Anchor to the padded
    // frame so the icon never paints over the placeholder or a query.
    glyph(
        ui.painter(),
        (resp.rect + padding).left_center() + vec2(16., 0.),
        Glyph::Search,
        pal().muted,
    );
    if *focus {
        resp.request_focus();
        *focus = false
    }
    if hint != hints.0 {
        resp.on_hover_text(hints.0)
    } else {
        resp
    }
}
fn marker(p: &Painter, c: Pos2, on: bool, size: f32) {
    let pts = (0..10)
        .map(|j| {
            let a = j as f32 * std::f32::consts::PI / 5. - std::f32::consts::FRAC_PI_2;
            c + Vec2::angled(a) * if j % 2 == 0 { size } else { size * 0.51 }
        })
        .collect::<Vec<_>>();
    if on {
        for j in 0..10 {
            p.add(Shape::convex_polygon(
                vec![c, pts[j], pts[(j + 1) % 10]],
                pal().accent,
                Stroke::NONE,
            ));
        }
    }
    p.add(Shape::closed_line(
        pts,
        Stroke::new(1.25_f32, if on { pal().accent } else { pal().muted }),
    ));
}
fn move_by(ctx: &Context, search: &Response, app: &App) -> i32 {
    if matches!(app.dialog, Dialog::None)
        && !app.advice.busy_dialog()
        && !app.cleanup.modal_open()
        && (search.has_focus() || !ctx.wants_keyboard_input())
    {
        ctx.input(|i| i.key_pressed(Key::ArrowDown) as i32 - i.key_pressed(Key::ArrowUp) as i32)
    } else {
        0
    }
}
impl LibraryUi {
    pub(super) fn invalidate_labels(&mut self) {
        self.index = Default::default();
    }
    pub(super) fn resume_session(&mut self) {
        self.session_view = Default::default();
    }
    pub(super) fn invalidate_sessions(&mut self) {
        self.sessions = Default::default();
    }
    pub(super) fn clear_selection(&mut self) {
        self.batch = false;
        self.selected.clear();
        self.anchor.clear();
    }
    fn toggle(&mut self, groups: &[Group], i: usize, shift: bool) {
        if !self.batch {
            self.batch = true
        }
        let slug = &groups[i].slug;
        if shift && let Some(from) = groups.iter().position(|g| g.slug == self.anchor) {
            self.selected.extend(
                groups[from.min(i)..=from.max(i)]
                    .iter()
                    .map(|g| g.slug.clone()),
            );
        } else if !self.selected.remove(slug) {
            self.selected.insert(slug.clone());
        }
        self.anchor = slug.clone()
    }
    fn picked_ids(&self, groups: &[Group], ds: &Dataset) -> Vec<String> {
        groups
            .iter()
            .filter(|g| self.selected.contains(&g.slug))
            .flat_map(|g| g.ids(ds))
            .collect()
    }
}
impl App {
    pub(super) fn new_skill_draft(&mut self) {
        self.open(Dialog::Edit(false));
        self.form.text = "---\nname: \ndescription: \n---\n\n".into();
    }

    pub(super) fn library_section(&mut self, section: &str) {
        self.go(Page::Library);
        self.lib.clear_selection();
        self.lib.filters_open = false;
        self.nav.personal = false;
        match section {
            "all" => {}
            "star" => self.nav.mode = STAR,
            "draft" => self.nav.mode = DRAFT,
            "archive" => self.nav.filter = "已归档".into(),
            other => self.nav.category = Some(other.into()),
        }
    }
    pub(super) fn category_drop(&mut self, r: &Response, cat: &str) {
        if r.dnd_hover_payload::<Drag>().is_some() {
            r.ctx.layer_painter(r.layer_id).rect_stroke(
                r.rect,
                7,
                Stroke::new(1.5_f32, pal().accent),
                StrokeKind::Inside,
            );
        }
        if let Some(ids) = r.dnd_release_payload::<Drag>() {
            let dest = self
                .data
                .categories
                .get(cat)
                .map_or(tr("未分类"), String::as_str);
            if self.edit_categories(
                Change::Assign(&ids.0, cat),
                &msg!("已将 {} 份来源移到「{dest}」", ids.0.len(), dest),
            ) {
                self.lib.clear_selection();
            }
        }
    }

    pub(super) fn side(&mut self, ctx: &Context) {
        let library = self.nav.page == Page::Library;
        let w = ctx.screen_rect().width();
        let width = if !library {
            (w * 0.232).clamp(245., 326.)
        } else {
            (w * 0.26).clamp(285., 348.)
        };
        SidePanel::left("index")
            .exact_width(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(pal().panel).inner_margin(Margin {
                left: 9,
                right: 9,
                top: 17,
                bottom: 9,
            }))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                let x = r.right() + 8.5;
                ui.painter().vline(
                    x,
                    r.top() - 17. ..=r.bottom() + 9.,
                    Stroke::new(1_f32, pal().line),
                );
                ui.spacing_mut().item_spacing = vec2(5., 9.);
                if library {
                    self.skill_sidebar(ui)
                } else {
                    self.session_sidebar(ui)
                }
            });
    }
    pub(super) fn search_reason(&self, row: &V, scope: &Nav) -> Option<String> {
        let labels = myskills::replay_ui::SessionLabels {
            titles: &self.names.titles,
            widths: &self.threads.widths,
            skill: None,
        };
        self.session_hit_in(row, &scope.query, scope)
            .map(|hit| hit.explanation(row, labels, scope))
    }

    pub(super) fn global_match(&self, row: &V, scope: &Nav) -> bool {
        scope.query.is_empty() || self.session_hit_in(row, &scope.query, scope).is_some()
    }

    pub(super) fn open_search_hit(&mut self, row: &V, scope: Nav) {
        if self.nav.page == Page::Replay {
            self.back.push(self.nav_entry());
            self.forward.clear();
        }
        self.go(Page::Replay);
        self.nav.query = scope.query;
        self.nav.filter.clear();
        self.pick_sidebar(row);
        self.replay.read_selected(text(&row["id"]));
    }

    fn pick_sidebar(&mut self, row: &V) {
        let sid = text(&row["id"]);
        let hit = self.session_hit(row, &self.nav.query.trim().to_lowercase());
        self.nav.sid = sid.into();
        if self.nav.mode != 1 {
            self.nav.focus.clear();
        }
        if let Some(replay_search::Hit::Manual(slug)) = hit {
            self.nav.focus = slug.into();
        } else if let Some(i) = hit.and_then(|h| h.event()) {
            self.replay.focus_index(sid, i);
        } else if self.nav.filter == "补录预期" && !event_scoped(&self.nav) {
            self.nav.focus = manual(row).next().unwrap_or_default().into();
        } else if (event_scoped(&self.nav)
            || matches!(self.nav.filter.as_str(), "有失败回执" | "待核验"))
            && let Some(i) = selected_event(row, &self.nav)
        {
            self.replay.focus_index(sid, i);
        }
    }

    fn skill_sidebar(&mut self, ui: &mut Ui) {
        let ds = self.data.clone();
        let name = if self.nav.filter == "已归档" {
            tr("已归档")
        } else if let Some(id) = &self.nav.category {
            ds.categories.get(id).map_or(tr("未分类"), String::as_str)
        } else {
            match self.nav.mode {
                STAR => tr("我的收藏"),
                DRAFT => tr("草稿"),
                _ => tr("全部技能"),
            }
        };
        let count = self.groups().len();
        ui.horizontal(|ui| {
            ui.add_space(7.);
            let (r, resp) =
                ui.allocate_exact_size(vec2(ui.available_width() - 98., 34.), Sense::hover());
            let gal = clipped(
                ui.painter(),
                name,
                FontId::new(17., medium()),
                pal().text,
                r.width() - 45.,
            );
            let width = gal.size().x;
            ui.painter().galley(
                r.left_center() - vec2(0., gal.size().y / 2.),
                gal,
                pal().text,
            );
            ui.painter().text(
                r.left_center() + vec2(width + 7., 1.),
                Align2::LEFT_CENTER,
                count,
                FontId::proportional(12.),
                pal().muted,
            );
            resp.on_hover_text(name);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Glyph::Plus, "", 34., false, tr("新建技能草稿")) {
                    self.new_skill_draft();
                }
                let toggle = ui.add(
                    Button::new(
                        RichText::new(if self.lib.batch {
                            tr("完成")
                        } else {
                            tr("选择")
                        })
                        .size(12.)
                        .color(if self.lib.batch {
                            pal().accent
                        } else {
                            pal().muted
                        }),
                    )
                    .frame(false),
                );
                if toggle.clicked() {
                    if self.lib.batch {
                        self.lib.clear_selection()
                    } else {
                        self.lib.batch = true
                    }
                }
            });
        });
        let filtered = !self.nav.tags.is_empty()
            || !self.nav.agent.is_empty()
            || !self.nav.model.is_empty()
            || self.nav.personal
            || self.lib.sort != 0
            || !matches!(self.nav.filter.as_str(), "" | "已归档");
        let search = ui
            .horizontal(|ui| {
                ui.add_space(9.);
                let r = search(
                    ui,
                    &mut self.nav.query,
                    ui.available_width() - 80.,
                    (tr("搜索技能或版本"), tr("搜索技能")),
                    &mut self.search_next,
                );
                let (_, res) = ui.allocate_exact_size(vec2(30., 33.), Sense::click());
                if res.clicked() {
                    self.lib.filters_open = !self.lib.filters_open;
                }
                if filtered || self.lib.filters_open {
                    ui.painter().rect_filled(res.rect, 7, pal().tint);
                }
                hover(ui, &res, Glyph::Filter);
                let res = res.on_hover_text(tr("筛选与排序"));
                if self.lib.filters_open {
                    // ComboBox reserves egui's single popup slot for its own
                    // choices. Keep this parent open while a child is active.
                    let combo = ui.memory(|m| m.any_popup_open());
                    let frame = Area::new(ui.make_persistent_id("library-filters"))
                        .fixed_pos(res.rect.left_bottom() + vec2(-185., 5.))
                        .order(Order::Foreground)
                        .show(ui.ctx(), |ui| {
                            Frame::popup(ui.style()).show(ui, |ui| self.filters(ui))
                        });
                    if !res.clicked()
                        && !combo
                        && !ui.memory(|m| m.any_popup_open())
                        && (frame.response.clicked_elsewhere()
                            || ui.input(|i| i.key_pressed(Key::Escape)))
                    {
                        self.lib.filters_open = false;
                    }
                }
                if tool(
                    ui,
                    Glyph::Folder,
                    "",
                    30.,
                    false,
                    tr("管理分类、整理规则和常用筛选"),
                ) {
                    self.open(Dialog::Organize(organizer::Action::Manage))
                }
                r
            })
            .inner;
        if search.changed() {
            self.reveal = true
        }
        let groups = self.groups();
        let has_filter = filtered || !self.nav.query.is_empty();
        let safe = self.navigation_available(ui.ctx()) && !ui.memory(|m| m.any_popup_open());
        if safe
            && !ui.ctx().wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::A))
        {
            self.lib.batch = true;
            self.lib.selected = groups.iter().map(|g| g.slug.clone()).collect()
        }
        if self.lib.batch {
            let visible = groups
                .iter()
                .map(|g| g.slug.as_str())
                .collect::<HashSet<_>>();
            self.lib.selected.retain(|k| visible.contains(k.as_str()));
            ui.horizontal(|ui| {
                let all = self.lib.selected.len() == groups.len();
                if link(
                    ui,
                    if all {
                        tr("清空选择")
                    } else {
                        tr("全选当前列表")
                    },
                ) {
                    if all {
                        self.lib.selected.clear()
                    } else {
                        self.lib.selected = groups.iter().map(|g| g.slug.clone()).collect()
                    }
                }
                muted(ui, msg!("已选 {} 项", self.lib.selected.len()));
            });
        } else if filtered {
            ui.horizontal(|ui| {
                if link(ui, tr("清除筛选")) {
                    self.clear_library_filters()
                }
                muted(ui, msg!("{} 项匹配", groups.len()));
            });
        }
        ui.separator();
        if groups.is_empty() {
            // Keep the undo action reachable if the edit removed the last match.
            self.no_match = has_filter && !self.org.can_undo();
            return;
        }
        let active = groups.iter().position(|g| g.single(&ds, &self.nav.id));
        let by = move_by(ui.ctx(), &search, self);
        let current = (active.unwrap_or(0) as i32 + by).clamp(0, groups.len() as i32 - 1) as usize;
        let query = self.nav.query.trim();
        let matched_version = (search.changed() || active.is_none() || self.reveal)
            && query.len() >= 8
            && query.bytes().all(|v| v.is_ascii_hexdigit());
        if matched_version
            && let Some(&i) = groups[current].sources.iter().find(|&&i| {
                text(&ds.skills[i]["version"])
                    .get(..query.len())
                    .is_some_and(|v| v.eq_ignore_ascii_case(query))
            })
        {
            self.pick_source(&ds.skills[i], true, 0);
        } else if by != 0 || active.is_none() {
            self.pick_source(&ds.skills[groups[current].sources[0]], false, 0);
            self.reveal = true;
        }
        let compact = ui.spacing().button_padding.y <= 5. || ui.ctx().screen_rect().height() < 715.;
        if !compact {
            ui.add_space(11.);
        }
        let mut items = Vec::with_capacity(groups.len());
        let mut y = 0.;
        let mut selected_y = 0.;
        for (i, g) in groups.iter().enumerate() {
            let height = if compact { 50. } else { 61. };
            if current == i {
                selected_y = y
            }
            items.push((y, i, None, height));
            y += height + 2.;
            if !self.lib.batch && g.sources.len() > 1 && self.lib.expanded.contains(&g.slug) {
                for &j in &g.sources {
                    if ds.skills[j]["id"] == self.nav.focus {
                        selected_y = y
                    }
                    items.push((y, i, Some(j), 36.));
                    y += 37.;
                }
            }
        }
        let mut scroll = ScrollArea::vertical()
            .id_salt("skill-rows")
            .auto_shrink([false; 2]);
        if self.reveal {
            let target = (selected_y - ui.available_height() * 0.48).max(0.);
            let row = items
                .partition_point(|(y, _, _, _)| *y <= target)
                .saturating_sub(1);
            scroll = scroll.vertical_scroll_offset(items[row].0);
            self.reveal = false;
        }
        scroll.show_viewport(ui, |ui, viewport| {
            let start = ui.min_rect().min;
            ui.set_min_height(y);
            let first = items.partition_point(|(y, _, _, h)| *y + *h < viewport.top());
            for &(y, i, src, h) in &items[first..] {
                if y > viewport.bottom() {
                    break;
                }
                let r =
                    Rect::from_min_size(start + vec2(0., y), vec2(ui.available_width() - 2., h));
                let g = &groups[i];
                let s = &ds.skills[src.unwrap_or(g.sources[0])];
                let id = ui.make_persistent_id(("skill-row", &g.slug, src));
                let response = ui
                    .interact(r, id, Sense::click_and_drag())
                    .on_hover_cursor(CursorIcon::PointingHand);
                let selected = if self.lib.batch {
                    self.lib.selected.contains(&g.slug)
                } else {
                    current == i && (src.is_none() || s["id"] == self.nav.focus)
                };
                let p = ui.painter().with_clip_rect(r.intersect(ui.clip_rect()));
                let ink = if selected { pal().accent } else { pal().text };
                if src.is_some() {
                    let body = r.shrink2(vec2(5., 1.));
                    if selected || response.hovered() {
                        p.rect_filled(body, 7, if selected { pal().tint } else { pal().soft });
                    }
                    p.vline(r.left() + 23., r.y_range(), Stroke::new(1_f32, pal().line));
                    agent_badge(
                        &p,
                        r.left_center() + vec2(43., 0.),
                        text(&s["locations"][0]["agent"]),
                    );
                    draw_text(
                        &p,
                        r.left_center() + vec2(61., 0.),
                        r.width() - 139.,
                        &location_summary(s),
                        FontId::proportional(12.),
                        ink,
                    );
                    p.text(
                        r.right_center() - vec2(11., 0.),
                        Align2::RIGHT_CENTER,
                        short(&s["version"]),
                        FontId::monospace(12.),
                        pal().muted,
                    );
                } else {
                    if selected || response.hovered() || response.context_menu_opened() {
                        p.rect_filled(r, 9, if selected { pal().tint } else { pal().soft });
                    }
                    let x = if self.lib.batch { 40. } else { 11. };
                    if self.lib.batch {
                        let check =
                            Rect::from_center_size(r.left_center() + vec2(19., 0.), vec2(16., 16.));
                        if selected {
                            p.rect_filled(check, 4, pal().accent);
                            let c = check.center();
                            p.add(Shape::line(
                                vec![c - vec2(4., 0.), c + vec2(-1., 3.), c + vec2(4., -3.)],
                                Stroke::new(1.5_f32, pal().on),
                            ));
                        } else {
                            p.rect_stroke(
                                check,
                                4,
                                Stroke::new(1_f32, pal().muted),
                                StrokeKind::Inside,
                            );
                        }
                    }
                    tile(
                        &p,
                        Rect::from_center_size(r.left_center() + vec2(x + 16., 0.), vec2(32., 32.)),
                        &g.slug,
                    );
                    let x = x + 43.;
                    let end = if !self.lib.batch && g.sources.len() > 1 {
                        34.
                    } else {
                        9.
                    };
                    let avail = r.width() - x - end;
                    let flags = f32::from(g.starred as u8 + g.pinned as u8) * 17.;
                    let name = clipped(
                        &p,
                        title(s),
                        FontId::new(14., medium()),
                        ink,
                        (avail - flags).max(1.),
                    );
                    let c = r.left_center() + vec2(x, -10.);
                    let mut icon_x = c.x + name.size().x + 10.;
                    p.galley(c - vec2(0., name.size().y / 2.), name, ink);
                    if g.starred {
                        marker(&p, pos2(icon_x, c.y), true, 6.);
                        icon_x += 16.
                    }
                    if g.pinned {
                        p.text(
                            pos2(icon_x, c.y),
                            Align2::CENTER_CENTER,
                            "↑",
                            FontId::proportional(15.),
                            pal().accent,
                        );
                    }
                    draw_text(
                        &p,
                        r.left_center() + vec2(x, 11.),
                        avail,
                        &g.label,
                        FontId::proportional(12.),
                        if selected { pal().accent } else { pal().muted },
                    );
                    if g.sources.len() > 1 && !self.lib.batch {
                        chev(
                            &p,
                            r.right_center() - vec2(18., 0.),
                            self.lib.expanded.contains(&g.slug),
                        );
                    }
                }
                let picked = self.lib.batch && self.lib.selected.contains(&g.slug);
                if response.drag_started() {
                    let ids = if picked {
                        self.lib.picked_ids(&groups, &ds)
                    } else if src.is_some() {
                        vec![text(&s["id"]).to_owned()]
                    } else {
                        g.ids(&ds)
                    };
                    response.dnd_set_drag_payload(Drag(ids))
                }
                if response.dragged() {
                    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
                    if let Some(pos) = ui.ctx().pointer_hover_pos() {
                        let label = if picked {
                            msg!("移动 {} 个技能", self.lib.selected.len())
                        } else {
                            truncate(&g.slug, 23)
                        };
                        Area::new("library-drag".into())
                            .fixed_pos(pos + vec2(10., 12.))
                            .order(Order::Tooltip)
                            .interactable(false)
                            .show(ui.ctx(), |ui| {
                                Frame::popup(ui.style()).show(ui, |ui| {
                                    ui.label(label);
                                })
                            });
                    }
                }
                if response.clicked() {
                    let modifiers = ui.input(|i| i.modifiers);
                    if self.lib.batch || modifiers.command || modifiers.shift {
                        if !self.lib.batch && modifiers.shift {
                            self.lib.anchor = groups[current].slug.clone()
                        }
                        self.lib.toggle(&groups, i, modifiers.shift);
                    } else if src.is_none()
                        && g.sources.len() > 1
                        && response
                            .interact_pointer_pos()
                            .is_some_and(|v| v.x > r.right() - 34.)
                    {
                        if !self.lib.expanded.remove(&g.slug) {
                            self.lib.expanded.insert(g.slug.clone());
                        }
                    } else {
                        self.pick_source(s, src.is_some(), 0);
                    }
                }
                response.context_menu(|ui| {
                    if picked {
                        let ids = self.lib.picked_ids(&groups, &ds);
                        self.batch_commands(ui, &groups, &ids, true)
                    } else {
                        self.skill_menu(ui, s, g, src.is_some())
                    }
                });
                if response.hovered() && !response.context_menu_opened() {
                    response.on_hover_text(if src.is_none() && g.sources.len() > 1 {
                        msg!("{}\n{}，展开以选择来源", title(s), g.source_summary())
                    } else {
                        format!(
                            "{}\n{}",
                            title(s),
                            display_path(&self.db, text(&s["locations"][0]["path"]))
                        )
                    });
                }
            }
        });
    }
    fn pick_source(&mut self, s: &V, explicit: bool, tab: usize) {
        self.nav.id = text(&s["id"]).into();
        self.nav.focus = if explicit {
            self.nav.id.clone()
        } else {
            String::new()
        };
        self.nav.tab = tab;
        self.lib.more.clear();
    }
    fn clear_library_filters(&mut self) {
        self.nav.agent.clear();
        self.nav.tags.clear();
        self.nav.query.clear();
        self.nav.model.clear();
        self.nav.personal = false;
        if self.nav.filter != "已归档" {
            self.nav.filter.clear()
        }
        self.lib.sort = 0;
        self.reveal = true;
    }
    fn filters(&mut self, ui: &mut Ui) {
        ui.set_min_width(225.);
        ui.spacing_mut().item_spacing = vec2(8., 7.);
        sub(ui, tr("筛选与排序"));
        selector(
            ui,
            "lib-agent",
            &mut self.nav.agent,
            tr("全部 Agent"),
            self.agents.clone(),
        );
        selector(
            ui,
            "lib-source",
            &mut self.nav.model,
            tr("全部来源"),
            self.org.summary.scopes.iter().cloned(),
        );
        self.tag_filter(ui);
        if self.nav.filter != "已归档" {
            selector(
                ui,
                "lib-status",
                &mut self.nav.filter,
                tr("全部状态"),
                myskills::organize::STATUSES
                    .iter()
                    .copied()
                    .map(str::to_owned),
            );
        }
        let labels = [
            tr("关联会话最多"),
            tr("最近使用"),
            tr("名称 A–Z"),
            tr("来源最多"),
        ];
        bounded_combo(ui, "lib-sort", labels[self.lib.sort], 174., |ui| {
            for (i, l) in labels.iter().enumerate() {
                ui.selectable_value(&mut self.lib.sort, i, *l);
            }
        });
        ui.checkbox(&mut self.nav.personal, tr("仅个人、共享与草稿"));
        if link(ui, tr("保存或使用常用筛选")) {
            self.manage_filters();
        }
        ui.horizontal(|ui| {
            if outline(ui, tr("重置")) {
                self.clear_library_filters()
            }
            if primary(ui, tr("完成")) {
                self.reveal = true;
                self.lib.filters_open = false
            }
        });
    }
}
#[cfg(test)]
mod tests;
