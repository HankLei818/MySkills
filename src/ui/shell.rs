use super::*;
use myskills::i18n::{self, Locale, tr};
use myskills::palette::{self, DARK, LIGHT};
use organizer::Action as Category;
const PRIMARY: [(Page, &str, Glyph); 6] = [
    (Page::Home, "工作台", Glyph::Home),
    (Page::Library, "技能库", Glyph::Layers),
    (Page::Replay, "会话复盘", Glyph::Rewind),
    (Page::Compare, "跨端对比", Glyph::Chart),
    (Page::Organize, "智能优化", Glyph::Spark),
    (Page::Labs, "对照实验", Glyph::Flask),
];
const MANAGE: [(Page, &str, Glyph); 4] = [
    (Page::Matrix, "安装与分发", Glyph::Deploy),
    (Page::Clean, "清理建议", Glyph::Clean),
    (Page::Backup, "备份同步", Glyph::Backup),
    (Page::Bin, "恢复区", Glyph::Archive),
];
pub(super) fn commands() -> impl Iterator<Item = (Page, &'static str, Glyph)> {
    PRIMARY
        .into_iter()
        .chain(MANAGE)
        .map(|(p, t, g)| (p, tr(t), g))
        .chain([(Page::Settings, tr("设置"), Glyph::Settings)])
}
pub(super) struct Shell {
    theme: String,
    pub(super) language: Locale,
    applied: Option<(bool, bool)>,
    pub compact: bool,
    pub(super) mini: bool,
    fold: [bool; 2],
    pub help: bool,
}
impl Shell {
    pub fn new(db: &Store) -> Self {
        let x = db.appearance().unwrap_or_default();
        let theme = match text(&x["theme"]) {
            "light" => "light",
            "dark" => "dark",
            _ => "system",
        };
        let mut out = Self {
            theme: theme.into(),
            language: Locale::from_code(text(&x["language"])),
            compact: x["compact"] == true,
            mini: x["mini"] == true,
            applied: None,
            fold: [false; 2],
            help: false,
        };
        if std::env::var_os("MYSKILLS_CAPTURE").is_some()
            && let Ok(t) = std::env::var("MYSKILLS_THEME")
        {
            out.theme = t;
        }
        out
    }
    pub(super) fn dark(&self, ctx: &Context) -> bool {
        self.theme == "dark" || self.theme == "system" && ctx.system_theme() == Some(Theme::Dark)
    }
    pub fn activate(&mut self, ctx: &Context) {
        i18n::activate(self.language);
        let dark = self.dark(ctx);
        palette::activate(dark);
        if self.applied != Some((dark, self.compact)) {
            style::apply(ctx, dark, self.compact);
            self.applied = Some((dark, self.compact));
        }
    }
    pub fn page_margin(&self, ctx: &Context, page: Page) -> Margin {
        if page == Page::Home {
            return Margin::ZERO;
        }
        Margin::symmetric(
            if self.compact || ctx.screen_rect().width() <= 980. {
                20
            } else if ctx.screen_rect().width() <= 1140. {
                23
            } else {
                32
            },
            if self.compact { 18 } else { 24 },
        )
    }
    fn row_height(&self, ctx: &Context) -> f32 {
        if self.compact || ctx.screen_rect().height() <= 740. {
            34.
        } else if ctx.screen_rect().height() <= 820. {
            36.
        } else {
            39.
        }
    }
}
pub(super) fn icon_button(ui: &mut Ui, g: Glyph, desc: &str, enabled: bool, w: f32) -> bool {
    let (r, x) = ui.allocate_exact_size(
        vec2(w, w),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    if enabled && (x.hovered() || x.has_focus()) {
        ui.painter().rect_filled(r, 7, pal().hover);
    }
    glyph(
        ui.painter(),
        r.center(),
        g,
        if enabled { pal().muted } else { pal().stroke },
    );
    x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, desc));
    x.on_hover_text(desc)
        .on_hover_cursor(if enabled {
            CursorIcon::PointingHand
        } else {
            CursorIcon::Default
        })
        .clicked()
        && enabled
}
pub(super) fn navrow(
    ui: &mut Ui,
    mini: bool,
    h: f32,
    ic: Glyph,
    name: &str,
    count: usize,
    active: bool,
) -> Response {
    let (r, x) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let p = ui.painter();
    if active || x.hovered() || x.has_focus() {
        p.rect_filled(
            r.shrink2(vec2(0., 1.)),
            8,
            if active { pal().tint } else { pal().hover },
        );
    }
    let center = if mini {
        r.center()
    } else {
        r.left_center() + vec2(20., 0.)
    };
    glyph(
        p,
        center,
        ic,
        if active { pal().accent } else { pal().muted },
    );
    let mut elided = false;
    if !mini {
        let color = if active { pal().accent } else { pal().nav };
        let font = if active {
            FontId::new(14., medium())
        } else {
            FontId::proportional(14.)
        };
        let right = if count > 0 {
            p.text(
                r.right_center() - vec2(11., 0.),
                Align2::RIGHT_CENTER,
                count,
                FontId::proportional(12.),
                if active { color } else { pal().muted },
            )
            .left()
                - 7.
        } else {
            r.right() - 8.
        };
        let width = (right - r.left() - 41.).max(1.);
        let mut g = clipped(p, name, font.clone(), color, width);
        if g.elided && name.len() <= 96 {
            // Keep a final CJK character on the same line if a small size
            // adjustment is enough. Longer labels still wrap.
            for size in [13., 12., 11.5] {
                let fit = clipped(
                    p,
                    name,
                    FontId::new(size, font.family.clone()),
                    color,
                    width,
                );
                if !fit.elided {
                    g = fit;
                    break;
                }
            }
        }
        if g.elided && name.len() <= 96 {
            let wrapped = p.layout(name.into(), FontId::new(12.5, font.family), color, width);
            if wrapped.size().y <= h - 2. {
                g = wrapped;
            }
        }
        elided = g.elided;
        p.galley(r.left_center() + vec2(41., -g.size().y / 2.), g, color);
    }
    x.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    let x = x.on_hover_cursor(CursorIcon::PointingHand);
    if mini || elided {
        x.on_hover_text(name)
    } else {
        x
    }
}
pub(super) fn select_language(ui: &mut Ui, mut language: Locale) -> Locale {
    ComboBox::from_id_salt("interface-language")
        .selected_text(language.name())
        .width(184.)
        .height(280.)
        .show_ui(ui, |ui| {
            for option in Locale::ALL {
                ui.selectable_value(&mut language, option, option.name());
            }
        })
        .response
        .on_hover_text(tr("语言"));
    language
}

pub(super) fn change_language(ctx: &Context, current: &mut Locale, next: Locale) {
    let change_font = (next == Locale::Ja) != (*current == Locale::Ja);
    *current = next;
    i18n::activate(next);
    if change_font {
        ctx.set_fonts(style::app_fonts());
    }
    ctx.request_discard("Applied new interface language");
}

impl App {
    pub(super) fn next(&mut self) {
        if self.guard_settings(setup::Destination::Forward) {
            return;
        }
        if let Some(n) = self.forward.pop() {
            let current = self.revisit(n);
            self.back.push(current);
            if matches!(self.nav.page, Page::Home | Page::Organize) {
                self.home.read_lab(&self.db, &self.data);
            }
            self.org.picked.clear();
            self.dialog = Dialog::None;
            self.reveal = true
        }
    }
    // Preferences belong to the entire workspace. A window changing its theme
    // should not re-save an old language or discard other keys it doesn't own.
    fn save_look(&mut self, ctx: &Context, key: &str, value: V) -> bool {
        ctx.request_repaint();
        let saved = self.db.appearance().and_then(|mut look| {
            anyhow::ensure!(look.is_object(), "{}", tr("偏好设置无效"));
            look[key] = value;
            self.db.set_appearance(&look)
        });
        if let Err(e) = saved {
            self.note(e.to_string());
            return false;
        }
        true
    }
    pub(super) fn language_picker(&mut self, ui: &mut Ui) {
        let language = select_language(ui, self.shell.language);
        if language != self.shell.language
            && self.save_look(ui.ctx(), "language", json!(language.code()))
        {
            self.cleanup.invalidate();
            self.lib.invalidate_labels();
            change_language(ui.ctx(), &mut self.shell.language, language);
        }
    }
    pub(super) fn switch_theme(&mut self, ctx: &Context) {
        self.shell.theme = if self.shell.dark(ctx) {
            "light"
        } else {
            "dark"
        }
        .into();
        self.save_look(ctx, "theme", json!(self.shell.theme));
    }
    pub(super) fn open_page(&mut self, page: Page) {
        if page == Page::Library {
            self.library_section("all")
        } else {
            self.go(page)
        }
    }
    pub(super) fn toggle_sidebar(&mut self, ctx: &Context) {
        let mini = !self.shell.mini;
        if self.save_look(ctx, "mini", json!(mini)) {
            self.shell.mini = mini;
        }
    }

    fn sidebar_button(&mut self, ui: &mut Ui) {
        if icon_button(ui, Glyph::Side, tr("展开或收起侧栏"), true, 30.) {
            self.toggle_sidebar(ui.ctx());
        }
    }

    pub(super) fn sidebar_brand(&mut self, ui: &mut Ui, height: f32, mini: bool) {
        let settings = self.nav.page == Page::Settings;
        let (r, res) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let center = if mini {
            r.center()
        } else {
            r.left_center() + vec2(24., if settings { -7. } else { 0. })
        };
        let p = ui.painter();
        p.image(
            self.brand.id(),
            Rect::from_center_size(center, vec2(31., 31.)),
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            C::WHITE,
        );
        if !mini {
            let title = p.layout_no_wrap(
                "MySkills".into(),
                FontId::new(if settings { 18. } else { 19. }, medium()),
                pal().text,
            );
            let version = p.layout_no_wrap(
                env!("CARGO_PKG_VERSION").into(),
                FontId::proportional(12.),
                pal().muted,
            );
            let x = center.x + if settings { 24. } else { 25. };
            let next = x + title.size().x + 7.;
            let stacked = next + version.size().x > r.right();
            let top =
                center.y - (title.size().y + if stacked { version.size().y } else { 0. }) / 2.;
            let at = if stacked {
                pos2(x, top + title.size().y)
            } else {
                pos2(
                    next,
                    center.y + if settings { 1. } else { 2. } - version.size().y / 2.,
                )
            };
            p.galley(pos2(x, top), title, pal().text);
            p.galley(at, version, pal().muted);
        }
        if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
            self.go(Page::Home)
        }
    }

    pub(super) fn navigation(&mut self, ctx: &Context, titlebar: Option<Vec2>) {
        let mini = self.shell.mini;
        let w = if mini {
            titlebar.map_or(64., |bar| bar.x)
        } else if ctx.screen_rect().width() <= 980. {
            180.
        } else if ctx.screen_rect().width() <= 1140. {
            194.
        } else {
            216.
        };
        let pad = if w < 210. { 10 } else { 13 };
        let h = self.shell.row_height(ctx);
        let short = ctx.screen_rect().height() < 750.;
        SidePanel::left("rail")
            .exact_width(w)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(pal().side)
                    .inner_margin(Margin::symmetric(pad, 0)),
            )
            .show(ctx, |ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                let bounds = ui.max_rect();
                ui.painter().vline(
                    bounds.right() + pad as f32 - 0.5,
                    bounds.y_range(),
                    Stroke::new(1_f32, pal().line),
                );
                if let Some(bar) = titlebar {
                    if mini {
                        ui.add_space(bar.y);
                    } else {
                        ui.allocate_ui_with_layout(
                            vec2(ui.available_width(), bar.y),
                            Layout::right_to_left(Align::Center),
                            |ui| {
                                self.sidebar_button(ui);
                                #[cfg(target_os = "macos")]
                                mac_menu::titlebar_space(ui, bar.y);
                            },
                        );
                    }
                } else {
                    let height = if short {
                        54.
                    } else if h < 37. {
                        60.
                    } else {
                        69.
                    };
                    self.sidebar_brand(ui, height, mini);
                }
                let (r, x) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
                let p = ui.painter();
                p.rect(
                    r,
                    8,
                    if x.hovered() { pal().hover } else { pal().bg },
                    Stroke::new(1_f32, pal().line),
                    StrokeKind::Inside,
                );
                glyph(
                    p,
                    if mini {
                        r.center()
                    } else {
                        r.left_center() + vec2(19., 0.)
                    },
                    Glyph::Search,
                    pal().muted,
                );
                if !mini {
                    p.text(
                        r.left_center() + vec2(36., 0.),
                        Align2::LEFT_CENTER,
                        tr("搜索"),
                        FontId::proportional(13.),
                        pal().muted,
                    );
                    p.text(
                        r.right_center() - vec2(10., 0.),
                        Align2::RIGHT_CENTER,
                        if cfg!(target_os = "macos") {
                            "⌘ K"
                        } else {
                            "Ctrl K"
                        },
                        FontId::proportional(12.),
                        pal().muted,
                    );
                }
                if x.on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tr("搜索技能、会话和操作"))
                    .clicked()
                {
                    self.open(Dialog::Search)
                }
                ui.add_space(if short { 8. } else { 22. });
                let height = ui.available_height() - h - if short { 12. } else { 28. };
                ScrollArea::vertical()
                    .id_salt("rail-scroll")
                    .max_height(height)
                    .auto_shrink([false, false])
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .show(ui, |ui| {
                        for (page, name, ic) in PRIMARY {
                            let name = tr(name);
                            let selected = self.nav.page == page
                                && (page != Page::Library
                                    || (self.nav.category.is_none()
                                        && self.nav.mode < 2
                                        && self.nav.filter != "已归档"));
                            let n = if page == Page::Library {
                                self.home.visible
                            } else {
                                0
                            };
                            if navrow(ui, mini, h, ic, name, n, selected).clicked() {
                                self.open_page(page)
                            }
                        }
                        for (group, label) in [tr("管理"), tr("我的分类")].into_iter().enumerate()
                        {
                            if mini && group == 1 {
                                break;
                            }
                            ui.add_space(if short { 7. } else { 17. });
                            if mini {
                                ui.separator();
                            } else {
                                ui.allocate_ui_with_layout(
                                    vec2(ui.available_width(), 28.),
                                    Layout::left_to_right(Align::Center),
                                    |ui| {
                                        ui.add_space(11.);
                                        let (rr, resp) = ui.allocate_exact_size(
                                            vec2(
                                                (ui.available_width()
                                                    - if group == 1 { 64. } else { 0. })
                                                .clamp(70., 134.),
                                                26.,
                                            ),
                                            Sense::click(),
                                        );
                                        let show_arrow = resp.hovered() || self.shell.fold[group];
                                        let g = clipped(
                                            ui.painter(),
                                            label,
                                            FontId::new(12., medium()),
                                            pal().muted,
                                            rr.width() - if show_arrow { 20. } else { 0. },
                                        );
                                        ui.painter().galley(
                                            rr.left_center() - vec2(0., g.size().y / 2.),
                                            g,
                                            pal().muted,
                                        );
                                        if show_arrow {
                                            glyph(
                                                ui.painter(),
                                                rr.right_center() - vec2(9., 0.),
                                                Glyph::Next,
                                                pal().muted,
                                            );
                                        }
                                        if resp.on_hover_cursor(CursorIcon::PointingHand).clicked()
                                        {
                                            self.shell.fold[group] = !self.shell.fold[group]
                                        }
                                        if group == 1 {
                                            ui.with_layout(
                                                Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    if icon_button(
                                                        ui,
                                                        Glyph::Plus,
                                                        tr("新建分类"),
                                                        true,
                                                        26.,
                                                    ) {
                                                        self.open(Dialog::Organize(
                                                            Category::Create,
                                                        ));
                                                    }
                                                    if icon_button(
                                                        ui,
                                                        Glyph::More,
                                                        tr("管理分类"),
                                                        true,
                                                        26.,
                                                    ) {
                                                        self.open(Dialog::Organize(
                                                            Category::Manage,
                                                        ));
                                                    }
                                                },
                                            );
                                        }
                                    },
                                );
                                if !mini && self.shell.fold[group] {
                                    continue;
                                }
                            }
                            if group == 0 {
                                for (page, t, g) in MANAGE {
                                    let t = tr(t);
                                    if navrow(
                                        ui,
                                        mini,
                                        h,
                                        g,
                                        t,
                                        if page == Page::Clean {
                                            self.org.summary.broken
                                        } else {
                                            0
                                        },
                                        self.nav.page == page,
                                    )
                                    .clicked()
                                    {
                                        self.go(page);
                                    }
                                }
                            } else {
                                let library = self.nav.page == Page::Library;
                                for (key, name, ic, total, active) in [
                                    (
                                        "star",
                                        tr("我的收藏"),
                                        Glyph::Star,
                                        self.home.starred,
                                        self.nav.mode == 2,
                                    ),
                                    (
                                        "draft",
                                        tr("草稿"),
                                        Glyph::Edit,
                                        self.home.drafts,
                                        self.nav.mode == 3,
                                    ),
                                    (
                                        "archive",
                                        tr("已归档"),
                                        Glyph::Archive,
                                        self.home.archived,
                                        self.nav.filter == "已归档",
                                    ),
                                ] {
                                    if navrow(ui, false, h, ic, name, total, library && active)
                                        .clicked()
                                    {
                                        self.library_section(key)
                                    }
                                }
                                let ds = self.data.clone();
                                let mut cats = ds.categories.iter().collect::<Vec<_>>();
                                cats.sort_by_key(|(_, v)| *v);
                                for (id, name) in cats {
                                    let n = self.home.groups.get(id).copied().unwrap_or(0);
                                    let resp = navrow(
                                        ui,
                                        false,
                                        h,
                                        Glyph::Folder,
                                        name,
                                        n,
                                        library && self.nav.category.as_ref() == Some(id),
                                    );
                                    self.category_drop(&resp, id);
                                    if resp.clicked() {
                                        self.library_section(id);
                                    }
                                    resp.context_menu(|ui| {
                                        for (label, action) in [
                                            (tr("重命名"), Category::Rename(id.clone())),
                                            (tr("合并到"), Category::Merge(id.clone())),
                                            (tr("删除分类"), Category::Delete(id.clone())),
                                        ] {
                                            if ui.button(label).clicked() {
                                                self.open(Dialog::Organize(action));
                                                self.form.name = name.clone();
                                                ui.close_menu();
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                ui.separator();
                ui.add_space(if short { 3. } else { 8. });
                if navrow(
                    ui,
                    mini,
                    h,
                    Glyph::Settings,
                    tr("设置"),
                    0,
                    self.nav.page == Page::Settings,
                )
                .clicked()
                {
                    self.go(Page::Settings)
                }
            });
        self.toolbar(
            ctx,
            titlebar.map_or(58., |bar| bar.y),
            titlebar.is_none() || mini,
        );
    }

    fn toolbar(&mut self, ctx: &Context, height: f32, show_toggle: bool) {
        TopBottomPanel::top("workspace-bar")
            .exact_height(height)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(pal().bg)
                    .inner_margin(Margin::symmetric(20, 0)),
            )
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                ui.painter().hline(
                    rect.expand(20.).x_range(),
                    rect.bottom() - 0.5,
                    Stroke::new(1_f32, pal().line),
                );
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.;
                    if show_toggle {
                        self.sidebar_button(ui);
                        ui.add_space(7.);
                    }
                    if icon_button(ui, Glyph::Back, tr("后退"), !self.back.is_empty(), 30.) {
                        self.prev()
                    }
                    if icon_button(ui, Glyph::Next, tr("前进"), !self.forward.is_empty(), 30.) {
                        self.next()
                    }
                    ui.add_space(5.);
                    let label = commands()
                        .find(|x| x.0 == self.nav.page)
                        .map_or(tr("技能库"), |x| x.1);
                    muted(
                        ui,
                        if MANAGE.iter().any(|x| x.0 == self.nav.page) {
                            tr("管理")
                        } else if self.nav.page == Page::Settings {
                            tr("偏好")
                        } else {
                            tr("工作区")
                        },
                    );
                    ui.label(RichText::new("›").size(15.).color(pal().muted));
                    ui.label(RichText::new(label).size(13.));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if icon_button(ui, Glyph::Help, tr("快捷键与使用说明"), true, 30.) {
                            self.shell.help = true
                        }
                        if icon_button(
                            ui,
                            if self.shell.dark(ctx) {
                                Glyph::Sun
                            } else {
                                Glyph::Moon
                            },
                            tr("切换深浅主题"),
                            true,
                            30.,
                        ) {
                            self.switch_theme(ctx);
                        }
                        ui.add_space(11.);
                        let status = if self.task.is_some() {
                            tr("更新中")
                        } else {
                            tr("本机数据")
                        };
                        let label = ui.painter().layout_no_wrap(
                            status.into(),
                            FontId::proportional(12.),
                            pal().muted,
                        );
                        let width = (label.size().x + 22.).max(78.);
                        let (r, x) = ui.allocate_exact_size(vec2(width, 30.), Sense::click());
                        ui.painter().circle_filled(
                            r.left_center() + vec2(8., 0.),
                            3.5,
                            if self.task.is_some() {
                                pal().warn
                            } else {
                                pal().sea
                            },
                        );
                        ui.painter().galley(
                            r.left_center() + vec2(18., -label.size().y / 2.),
                            label,
                            pal().muted,
                        );
                        if x.on_hover_cursor(CursorIcon::PointingHand)
                            .on_hover_text(tr("查看索引和扫描选项"))
                            .clicked()
                        {
                            self.open(Dialog::Index)
                        }
                        #[cfg(target_os = "macos")]
                        mac_menu::titlebar_space(ui, height);
                    });
                });
            });
    }
    pub(super) fn status_area(&mut self, ctx: &Context) {
        if self.shell.help {
            let mut close = false;
            let m = Modal::new(Id::new("help")).show(ctx, |ui| {
                ui.set_width(395.);
                heading(ui, tr("使用说明"), 20.);
                ScrollArea::vertical()
                    .max_height(ctx.screen_rect().height() * 0.65)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        paragraph(ui,tr("在技能库用右键打开操作菜单，按住 Shift 连选，或将技能拖到左侧分类。复盘时点开会话，在「逐轮对话」查看提问、技能记录和最终回答。若正文已收起，点「显示问答」。左右键切换有技能证据的回合。"),14.,23.);
                        let modifier = if cfg!(target_os = "macos") { "Cmd" } else { "Ctrl" };
                        let mut shortcut = |title: &str, key: &str| {
                            ui.horizontal(|ui| {
                                ui.label(title);
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.monospace(format!("{modifier} + {key}"));
                                });
                            });
                        };
                        shortcut(tr("全局搜索"), "K");
                        shortcut(tr("技能库"), "1");
                        shortcut(tr("会话复盘"), "2");
                        #[cfg(target_os = "macos")]
                        {
                            shortcut(tr("跨端对比"), "3");
                            shortcut(tr("查找…"), "F");
                            shortcut(tr("新建技能草稿"), "N");
                            shortcut(tr("重新扫描"), "R");
                        }
                        shortcut(tr("设置"), ",");
                        muted(ui, tr("Alt + ← / →   后退与前进     Esc   关闭弹窗"));
                    });
                ui.horizontal_wrapped(|ui| {
                    close = primary(ui, tr("知道了"));
                    if outline(ui,tr("先体验示例")) {
                        self.open_sample();
                        close=true;
                    }
                });
            });
            self.shell.help = !(m.should_close() || close);
        }
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(7))
        {
            self.notice = None
        }
        if self.task.is_none() && self.notice.is_none() {
            return;
        }
        let mut close = false;
        Area::new(Id::new("task-indicator"))
            .anchor(Align2::CENTER_BOTTOM, vec2(0., -18.))
            .order(Order::Foreground)
            .show(ctx, |ui| {
                Frame::popup(ui.style())
                    .corner_radius(11)
                    .inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_max_width((ctx.screen_rect().width() - 120.).min(720.));
                        ui.horizontal(|ui| {
                            if let Some(task) = &self.task {
                                let n = task.progress.total.load(Ordering::Relaxed);
                                let i = task.progress.done.load(Ordering::Relaxed);
                                ui.spinner();
                                ui.label(tr(&task.title));
                                if n > 0 {
                                    ui.add(
                                        ProgressBar::new(i as f32 / n as f32).desired_width(112.),
                                    );
                                    ui.label(format!("{i} / {n}"));
                                    if task.progress.committing.load(Ordering::Acquire) {
                                        ui.label(tr("正在写入"));
                                        return;
                                    }
                                    let paused = task.progress.paused.load(Ordering::Acquire);
                                    if link(ui, if paused { tr("继续") } else { tr("暂停") }) {
                                        task.progress.paused.store(!paused, Ordering::Release)
                                    }
                                    if link(ui, tr("取消")) {
                                        task.progress.stop.store(true, Ordering::Release)
                                    }
                                }
                            } else if let Some((msg, _)) = &self.notice {
                                ui.add(Label::new(msg).truncate()).on_hover_text(msg);
                                close = icon_button(ui, Glyph::More, tr("关闭通知"), true, 22.);
                                ctx.request_repaint_after(Duration::from_secs(1));
                            }
                        });
                    });
            });
        if close {
            self.notice = None
        }
    }
    pub(super) fn appearance_ui(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            heading(ui, tr("语言"), 18.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                self.language_picker(ui);
            });
        });
        section(ui);
        heading(ui, tr("主题"), 18.);
        ui.add_space(7.);
        let width = ((ui.available_width() - 36.) / 3.).min(225.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.;
            for (key, t, ic) in [
                ("light", tr("浅色"), Glyph::Sun),
                ("dark", tr("深色"), Glyph::Moon),
                ("system", tr("跟随系统"), Glyph::Side),
            ] {
                let active = self.shell.theme == key;
                let (r, res) = ui.allocate_exact_size(vec2(width, 163.), Sense::click());
                let p = ui.painter();
                p.rect_stroke(
                    r,
                    12,
                    Stroke::new(
                        if active { 2. } else { 1_f32 },
                        if active {
                            pal().accent
                        } else if res.hovered() {
                            pal().muted
                        } else {
                            pal().line
                        },
                    ),
                    StrokeKind::Inside,
                );
                let frame = r.shrink(9.).with_max_y(r.top() + 120.);
                for dark in [false, true] {
                    if key != "system" && dark != (key == "dark") {
                        continue;
                    }
                    let c = if dark { DARK } else { LIGHT };
                    let part = if key != "system" {
                        frame
                    } else if dark {
                        frame.with_min_x(frame.center().x)
                    } else {
                        frame.with_max_x(frame.center().x)
                    };
                    let p = p.with_clip_rect(part.intersect(p.clip_rect()));
                    p.rect_filled(frame, 7, c.panel);
                    p.rect_filled(frame.with_max_x(frame.left() + width * 0.25), 7, c.soft);
                    for j in 0..3 {
                        let at = frame.left_top() + vec2(7., 18. + j as f32 * 20.);
                        p.rect_filled(
                            Rect::from_min_size(at, vec2(width * 0.25 - 14., 10.)),
                            3,
                            if j == 0 { c.sea } else { c.stroke },
                        );
                    }
                    for j in 0..4 {
                        let at = frame.left_top() + vec2(width * 0.25 + 12., 20. + j as f32 * 16.);
                        p.rect_filled(
                            Rect::from_min_size(
                                at,
                                vec2(
                                    width * [0.26, 0.51, 0.43, 0.36][j],
                                    if j == 0 { 10. } else { 6. },
                                ),
                            ),
                            3,
                            if j == 0 { c.accent } else { c.stroke },
                        );
                    }
                    p.rect_stroke(frame, 7, Stroke::new(1_f32, c.line), StrokeKind::Inside);
                }
                let color = if active { pal().accent } else { pal().text };
                glyph(p, r.left_bottom() + vec2(22., -21.), ic, color);
                p.text(
                    r.left_bottom() + vec2(39., -21.),
                    Align2::LEFT_CENTER,
                    t,
                    FontId::proportional(14.),
                    color,
                );
                if active {
                    p.circle_filled(r.right_bottom() - vec2(19., 21.), 4., color);
                }
                if res.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    self.shell.theme = key.into();
                    self.save_look(ui.ctx(), "theme", json!(self.shell.theme));
                }
            }
        });
        ui.add_space(20.);
        for (idx, t, hint) in [
            (0, tr("信息密度"), tr("调整列表行距和页面边距。")),
            (1, tr("侧栏"), tr("收起后保留图标，给内容留出更多空间。")),
            (2, tr("键盘快捷键"), tr("搜索、前进、后退和关闭弹窗。")),
        ] {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    heading(ui, t, 15.);
                    muted(ui, hint);
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if idx == 2 {
                        if outline(ui, tr("查看快捷键")) {
                            self.shell.help = true
                        }
                    } else {
                        let v = if idx == 0 {
                            self.shell.compact
                        } else {
                            self.shell.mini
                        };
                        ui.spacing_mut().item_spacing.x = 1.;
                        for active in [true, false] {
                            if tab(
                                ui,
                                match (idx, active) {
                                    (0, false) => tr("舒适"),
                                    (0, true) => tr("紧凑"),
                                    (_, false) => tr("展开"),
                                    _ => tr("收起"),
                                },
                                v == active,
                            ) {
                                if idx == 0 {
                                    self.shell.compact = active
                                } else {
                                    self.shell.mini = active
                                };
                                let key = if idx == 0 { "compact" } else { "mini" };
                                self.save_look(ui.ctx(), key, json!(active));
                            }
                        }
                    }
                });
            });
            section(ui);
        }
    }
}
