use super::*;
use myskills::i18n::tr;
use std::sync::LazyLock;
use std::sync::atomic::AtomicU32;

pub(super) fn app_fonts() -> FontDefinitions {
    static DEFINITIONS: LazyLock<FontDefinitions> = LazyLock::new(build_fonts);
    let mut definitions = DEFINITIONS.clone();
    // Japanese and Chinese share many Unicode codepoints, with different glyphs.
    if myskills::i18n::current() == myskills::i18n::Locale::Ja {
        for family in definitions.families.values_mut() {
            if let Some(from) = family.iter().position(|key| key == "japanese")
                && let Some(to) = family
                    .iter()
                    .position(|key| key == "chinese" || key == "heading-cjk")
                && from > to
            {
                family[to..=from].rotate_right(1);
            }
        }
    }
    definitions
}

// A TTC can supply several weights and writing systems. Keep its bytes once
// for the lifetime of the process, shared by every face and egui context.
#[derive(Default)]
struct SystemFonts {
    files: BTreeMap<PathBuf, Vec<u8>>,
    faces: BTreeMap<&'static str, (PathBuf, u32)>,
}

impl SystemFonts {
    fn first(
        &mut self,
        key: &'static str,
        choices: impl IntoIterator<Item = (PathBuf, u32)>,
    ) -> bool {
        for (path, index) in choices {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                self.files.entry(path.clone())
            {
                let Ok(bytes) = std::fs::read(&path) else {
                    continue;
                };
                entry.insert(bytes);
            }
            self.faces.insert(key, (path, index));
            return true;
        }
        false
    }

    fn discover() -> Self {
        let mut out = Self::default();
        let win = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
            .join("Fonts");
        let mac = PathBuf::from("/System/Library/Fonts");
        let noto = PathBuf::from("/usr/share/fonts/opentype/noto");
        let fedora = PathBuf::from("/usr/share/fonts/google-noto-sans-cjk-fonts");
        let regular = |index| {
            [
                (noto.join("NotoSansCJK-Regular.ttc"), index),
                (fedora.join("NotoSansCJK-Regular.ttc"), index),
            ]
        };
        out.first(
            "chinese",
            [
                (mac.join("Hiragino Sans GB.ttc"), 1),
                (mac.join("STHeiti Light.ttc"), 0),
                (win.join("msyh.ttc"), 0),
                (win.join("simhei.ttf"), 0),
            ]
            .into_iter()
            .chain(regular(2))
            .chain([(
                PathBuf::from("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc"),
                0,
            )]),
        );
        out.first(
            "heading-cjk",
            [
                (mac.join("Hiragino Sans GB.ttc"), 3),
                (win.join("msyhbd.ttc"), 0),
                (noto.join("NotoSansCJK-Bold.ttc"), 2),
                (fedora.join("NotoSansCJK-Bold.ttc"), 2),
            ],
        );
        out.first(
            "japanese",
            [
                (mac.join("ヒラギノ角ゴシック W3.ttc"), 0),
                (win.join("YuGothM.ttc"), 0),
                (win.join("meiryo.ttc"), 0),
                (win.join("msgothic.ttc"), 0),
            ]
            .into_iter()
            .chain(regular(0)),
        );
        out.first(
            "korean",
            [
                (mac.join("Supplemental/AppleGothic.ttf"), 0),
                (mac.join("AppleSDGothicNeo.ttc"), 0),
                (win.join("malgun.ttf"), 0),
                (win.join("gulim.ttc"), 0),
                (
                    PathBuf::from("/usr/share/fonts/truetype/nanum/NanumGothic.ttf"),
                    0,
                ),
            ]
            .into_iter()
            .chain(regular(1)),
        );
        #[cfg(target_os = "linux")]
        for (key, lang) in [("chinese", "zh-cn"), ("japanese", "ja"), ("korean", "ko")] {
            if !out.faces.contains_key(key)
                && let Ok(face) = std::process::Command::new("fc-match")
                    .args(["-f", "%{file}\n%{index}", &format!("sans:lang={lang}")])
                    .output()
                && face.status.success()
                && let Ok(info) = std::str::from_utf8(&face.stdout)
                && let Some((path, index)) = info.split_once('\n')
                && let Ok(index) = index.trim().parse::<u32>()
            {
                out.first(key, [(PathBuf::from(path), index & 0xffff)]);
            }
        }
        for (body, bold, weight) in [
            (
                mac.join("HelveticaNeue.ttc"),
                mac.join("HelveticaNeue.ttc"),
                10,
            ),
            (win.join("segoeui.ttf"), win.join("seguisb.ttf"), 0),
            (
                PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"),
                0,
            ),
            (
                PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf"),
                PathBuf::from("/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf"),
                0,
            ),
        ] {
            if out.first("body", [(body, 0)]) {
                out.first("label", [(bold, weight)]);
                break;
            }
        }
        out
    }
}

fn build_fonts() -> FontDefinitions {
    static SYSTEM: LazyLock<SystemFonts> = LazyLock::new(SystemFonts::discover);
    let mut f = FontDefinitions::default();
    for (&key, (path, index)) in &SYSTEM.faces {
        let mut face = FontData::from_static(&SYSTEM.files[path]);
        face.index = *index;
        if path.ends_with("Hiragino Sans GB.ttc") {
            face.tweak.y_offset_factor = if key == "chinese" { 0.22 } else { 0.24 };
        }
        f.font_data.insert(key.to_owned(), face.into());
    }
    if f.font_data.contains_key("body") {
        f.families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "body".into());
    }
    for key in ["chinese", "japanese", "korean"] {
        if f.font_data.contains_key(key) {
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                f.families.entry(family).or_default().push(key.into());
            }
        }
    }
    let mut strong: Vec<_> = ["label", "heading-cjk"]
        .into_iter()
        .filter(|key| f.font_data.contains_key(*key))
        .map(str::to_owned)
        .collect();
    strong.extend(f.families[&FontFamily::Proportional].clone());
    f.families.insert(medium(), strong);
    align_system_fallbacks(&mut f);
    f
}

// Match visible glyph centres to Latin text once, including system fallbacks
// whose metrics differ between desktop distributions.
fn align_system_fallbacks(definitions: &mut FontDefinitions) {
    let mut probes = definitions.clone();
    let samples = [
        ("chinese", "用分析"),
        ("heading-cjk", "用分析"),
        ("japanese", "かなた"),
        ("korean", "한국어"),
    ];
    let mut active = Vec::new();
    for (key, sample) in samples {
        if definitions
            .font_data
            .get(key)
            .is_none_or(|face| face.tweak.y_offset_factor != 0.)
        {
            continue;
        }
        let family = FontFamily::Name(key.into());
        let base = if key == "heading-cjk" {
            medium()
        } else {
            FontFamily::Proportional
        };
        let mut fonts = definitions.families[&base].clone();
        fonts.retain(|key| {
            !matches!(
                key.as_str(),
                "chinese" | "heading-cjk" | "japanese" | "korean"
            )
        });
        fonts.push(key.into());
        probes.families.insert(family.clone(), fonts);
        active.push((key, family, sample));
    }
    if active.is_empty() {
        return;
    }
    let fonts = egui::epaint::text::Fonts::new(2., 2048, probes);
    let mut adjustments = Vec::new();
    for (key, family, sample) in active {
        let face = FontId::new(32., family);
        if !fonts.has_glyphs(&face, sample) {
            continue;
        }
        let galley = fonts.layout_no_wrap(format!("{sample}AI8"), face, C::WHITE);
        let row = &galley.rows[0];
        let mut delta = 0.;
        for glyph in &row.glyphs {
            let y = glyph.pos.y + glyph.uv_rect.offset.y + glyph.uv_rect.size.y * 0.5;
            delta += if glyph.chr.is_ascii() { y } else { -y };
        }
        let offset = delta / (3. * row.glyphs[0].font_impl_height);
        adjustments.push((key, offset.clamp(-0.3, 0.3)));
    }
    drop(fonts);
    for (key, offset) in adjustments {
        if let Some(face) = definitions.font_data.get_mut(key).and_then(Arc::get_mut) {
            face.tweak.y_offset_factor = offset;
        }
    }
}

pub fn setup(ctx: &Context) {
    ctx.set_fonts(app_fonts());
    apply(ctx, false, false);
}
pub(super) fn apply(ctx: &Context, dark: bool, compact: bool) {
    myskills::palette::activate(dark);
    ctx.set_theme(if dark { Theme::Dark } else { Theme::Light });
    ctx.set_visuals(if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    });
    ctx.style_mut(|style| {
        style.spacing.item_spacing = vec2(10., if compact { 5. } else { 9. });
        style.spacing.button_padding = vec2(12., if compact { 5. } else { 7. });
        style.animation_time = 0.13;
        style.interaction.selectable_labels = true;
        style.visuals.interact_cursor = Some(CursorIcon::PointingHand);
        style.visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, pal().line);
        style.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, pal().accent);
        style.visuals.widgets.active.bg_stroke = Stroke::new(1_f32, pal().accent);
        style.visuals.widgets.open.bg_stroke = Stroke::new(1_f32, pal().line);
        style.visuals.widgets.open.weak_bg_fill = pal().tint;
        style.visuals.widgets.open.fg_stroke.color = pal().accent;
        style.visuals.widgets.inactive.bg_fill = pal().soft;
        style.visuals.widgets.inactive.fg_stroke.width = 1.5;

        style.spacing.interact_size.y = 30.;
        style.spacing.icon_width = 17.;
        style.spacing.icon_spacing = 6.;
        style.visuals.widgets.noninteractive.corner_radius = CornerRadius::same(7);
        style.visuals.widgets.inactive.corner_radius = CornerRadius::same(7);
        style.visuals.widgets.hovered.expansion = 0.5;
        style.visuals.panel_fill = pal().bg;
        style.visuals.window_fill = pal().panel;
        style.visuals.hyperlink_color = pal().accent;
        style.visuals.selection.bg_fill = pal().tint;
        style.visuals.selection.stroke = Stroke::new(1_f32, pal().accent);
        style.visuals.widgets.inactive.weak_bg_fill = pal().soft;
        style.visuals.widgets.hovered.weak_bg_fill = pal().tint;
        style.visuals.widgets.active.weak_bg_fill = pal().tint;
        style.visuals.widgets.inactive.fg_stroke.color = pal().text;
        style.visuals.widgets.noninteractive.fg_stroke.color = pal().text;
        style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, pal().line);
        style.visuals.widgets.hovered.fg_stroke.color = pal().accent;
        style.visuals.widgets.active.fg_stroke.color = pal().accent;
        style.visuals.extreme_bg_color = pal().bg;
        style.visuals.faint_bg_color = pal().soft;
        for ws in [
            &mut style.visuals.widgets.inactive,
            &mut style.visuals.widgets.hovered,
            &mut style.visuals.widgets.active,
        ] {
            ws.corner_radius = CornerRadius::same(7)
        }
        for (kind, size) in [
            (TextStyle::Body, 14.),
            (TextStyle::Button, 13.),
            (TextStyle::Small, 12.),
            (TextStyle::Heading, 23.),
        ] {
            let face = if kind == TextStyle::Heading {
                FontId::new(size, medium())
            } else {
                FontId::proportional(size)
            };
            style.text_styles.insert(kind, face);
        }
    });
}
pub fn icon() -> IconData {
    // eframe replaces the bundle icon in the Dock after launch. Match the ICNS padding.
    #[cfg(target_os = "macos")]
    let png = include_bytes!("../../assets/MySkills-Dock.png");
    #[cfg(not(target_os = "macos"))]
    let png = include_bytes!("../../assets/MySkills-256.png");
    eframe::icon_data::from_png_bytes(png).expect("bundled MySkills window icon")
}

pub fn brand_texture(ctx: &Context) -> TextureHandle {
    let logo = eframe::icon_data::from_png_bytes(include_bytes!("../../assets/MySkills-256.png"))
        .expect("bundled MySkills toolbar icon");
    ctx.load_texture(
        "myskills-logo",
        ColorImage::from_rgba_unmultiplied([logo.width as usize, logo.height as usize], &logo.rgba),
        TextureOptions::LINEAR,
    )
}

pub use myskills::marks::{agent_badge, tile};
pub fn medium() -> FontFamily {
    FontFamily::Name("medium".into())
}
pub fn em(t: impl Into<String>, size: f32) -> RichText {
    RichText::new(t)
        .font(FontId::new(size, medium()))
        .color(pal().text)
}
pub fn paragraph(ui: &mut Ui, t: &str, size: f32, height: f32) {
    ui.add(
        Label::new(
            RichText::new(t)
                .size(size)
                .line_height(Some(height))
                .color(pal().muted),
        )
        .wrap(),
    );
}
pub fn heading(ui: &mut Ui, label: &str, size: f32) {
    ui.label(em(label, size));
}
pub fn page_header(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(
        vec2(ui.available_width(), 36.),
        Layout::left_to_right(Align::Center),
        content,
    );
}
pub fn muted(ui: &mut Ui, label: impl Into<String>) {
    ui.label(RichText::new(label).size(13.).color(pal().muted));
}
pub fn link(ui: &mut Ui, name: &str) -> bool {
    ui.add(Button::new(RichText::new(name).color(pal().accent).size(14.)).frame(false))
        .clicked()
}
pub fn primary(ui: &mut Ui, name: &str) -> bool {
    if name == tr("用 AI 分析") || name == tr("AI 分析") {
        let (r, res) = ui.allocate_exact_size(
            vec2(
                ui.painter()
                    .layout_no_wrap(name.to_owned(), FontId::new(14., medium()), pal().on)
                    .size()
                    .x
                    + 52.,
                37.,
            ),
            Sense::click(),
        );
        let p = ui.painter();
        p.rect_filled(
            r,
            9,
            if res.hovered() {
                pal().sea
            } else {
                pal().accent
            },
        );
        glyph(p, r.left_center() + vec2(22., 0.), Glyph::Spark, pal().on);
        p.text(
            r.center() + vec2(11., 0.),
            Align2::CENTER_CENTER,
            name,
            FontId::new(14., medium()),
            pal().on,
        );
        res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        res.on_hover_cursor(CursorIcon::PointingHand).clicked()
    } else {
        ui.add(
            Button::new(RichText::new(name).size(13.).color(pal().on))
                .fill(pal().accent)
                .stroke(Stroke::NONE)
                .min_size(vec2(70., 35.)),
        )
        .clicked()
    }
}
pub fn outline(ui: &mut Ui, name: &str) -> bool {
    ui.add(
        Button::new(RichText::new(name).size(14.).color(pal().text))
            .fill(pal().panel)
            .stroke(Stroke::new(1_f32, pal().line))
            .min_size(vec2(66., 36.)),
    )
    .clicked()
}
pub fn small_btn(ui: &mut Ui, name: &str, active: bool) -> bool {
    ui.add(
        Button::new(RichText::new(name).size(13.).color(if active {
            pal().accent
        } else {
            pal().muted
        }))
        .fill(if active { pal().tint } else { pal().soft }),
    )
    .clicked()
}
pub fn tab(ui: &mut Ui, name: &str, active: bool) -> bool {
    let face = if active {
        FontId::new(14., medium())
    } else {
        FontId::proportional(14.)
    };
    let col = if active { pal().text } else { pal().muted };
    let gal = ui.painter().layout_no_wrap(name.to_owned(), face, col);
    let (r, res) = ui.allocate_exact_size(vec2(gal.size().x + 30., 38.), Sense::click());
    let p = ui.painter();
    p.rect_filled(r.expand2(vec2(1., 0.)), 7, pal().soft);
    if active || res.hovered() {
        p.rect(
            r.shrink(3.),
            6,
            if active { pal().panel } else { pal().hover },
            Stroke::new(1_f32, pal().line),
            StrokeKind::Inside,
        );
    }
    p.galley(r.center() - gal.size() * 0.5, gal, col);
    res.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    res.on_hover_cursor(CursorIcon::PointingHand).clicked()
}
pub fn section(ui: &mut Ui) {
    ui.add_space(7.);
    ui.separator();
    ui.add_space(7.);
}
pub fn sub(ui: &mut Ui, t: &str) {
    heading(ui, t, 18.)
}
pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() > n {
        format!(
            "{}…",
            s.chars().take(n.saturating_sub(1)).collect::<String>()
        )
    } else {
        s.to_string()
    }
}
pub fn selector(
    ui: &mut Ui,
    key: &str,
    current: &mut String,
    placeholder: &str,
    items: impl IntoIterator<Item = String>,
) {
    let label_for: fn(&str) -> &str = if matches!(key, "lib-source" | "lib-status" | "filter") {
        tr
    } else {
        |value| value
    };
    let label = if current.is_empty() {
        placeholder
    } else {
        label_for(current)
    }
    .to_owned();
    bounded_combo(ui, key, &label, 152., |ui| {
        ui.selectable_value(current, String::new(), placeholder);
        for s in items {
            ui.selectable_value(current, s.clone(), label_for(&s));
        }
    });
}

// ComboBox::width is a minimum. Bound the available space too, so filenames
// and project names cannot push the next button outside the window.
pub fn bounded_combo(ui: &mut Ui, key: &str, label: &str, width: f32, menu: impl FnOnce(&mut Ui)) {
    ui.allocate_ui(vec2(width, ui.spacing().interact_size.y), |ui| {
        let out = ComboBox::from_id_salt(key)
            .width(width)
            .truncate()
            .selected_text(label)
            .show_ui(ui, |ui| {
                ui.set_max_width(430.);
                ui.style_mut().wrap_mode = Some(TextWrapMode::Wrap);
                menu(ui);
            });
        if ui
            .painter()
            .layout_no_wrap(label.into(), FontId::proportional(14.), pal().text)
            .size()
            .x
            > width - 47.
        {
            out.response.on_hover_text(label);
        }
    });
}
pub fn panel() -> Frame {
    Frame::new()
        .fill(pal().soft)
        .corner_radius(12)
        .inner_margin(17)
}
pub fn capture(ctx: &Context) {
    // Optional QA capture is of our own framebuffer only, never the desktop.
    static FRAMES: AtomicU32 = AtomicU32::new(0);
    let Some(dest) = std::env::var_os("MYSKILLS_CAPTURE") else {
        return;
    };
    let n = FRAMES.fetch_add(1, Ordering::Relaxed);
    // Wait for modal fade-in, asynchronous summaries and the next layout pass.
    if n < 20 {
        ctx.request_repaint();
    }
    if n == 18 {
        ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()))
    }
    let image = ctx.input(|i| {
        i.events.iter().find_map(|e| match e {
            egui::Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    if let Some(image) = image {
        let mut bytes = format!("P6\n{} {}\n255\n", image.width(), image.height()).into_bytes();
        for c in &image.pixels {
            bytes.extend_from_slice(&c.to_array()[..3]);
        }
        if let Ok(mut f) = std::fs::File::create_new(&dest) {
            let _ = std::io::Write::write_all(&mut f, &bytes);
        }
        ctx.send_viewport_cmd(ViewportCommand::Close)
    }
}

#[derive(Clone, Copy)]
pub enum Glyph {
    Search,
    Backup,
    Settings,
    Filter,
    Grid,
    Plus,
    Folder,
    Spark,
    Archive,
    Rewind,
    Layers,
    Home,
    Chart,
    Flask,
    Deploy,
    Clean,
    Star,
    Edit,
    Side,
    Back,
    Next,
    Sun,
    Moon,
    Help,
    Clock,
    Link,
    Copy,
    Chat,
    Wave,
    More,
    Arrow,
}
pub fn glyph(p: &Painter, center: Pos2, kind: Glyph, color: C) {
    let line = Stroke::new(1.55_f32, color);
    let pt = |x: f32, y: f32| center + vec2(x, y);
    let seg = |x, y, a, b| {
        p.line_segment([pt(x, y), pt(a, b)], line);
    };
    let path = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| pt(x, y)).collect(),
            line,
        ));
    };
    match kind {
        Glyph::Home => path(&[
            (-6.5, 6.5),
            (-6.5, -1.5),
            (0., -7.),
            (6.5, -1.5),
            (6.5, 6.5),
            (1.8, 6.5),
            (1.8, 1.),
            (-1.8, 1.),
            (-1.8, 6.5),
            (-6.5, 6.5),
        ]),
        Glyph::Chart => {
            for (x, y) in [(-6., 2.), (-2., -3.), (2., -7.), (6., -1.)] {
                seg(x, y, x, 6.)
            }
        }
        Glyph::Flask => {
            seg(-3., -7., 3., -7.);
            path(&[
                (-1.6, -7.),
                (-1.6, -2.),
                (-6., 5.),
                (-5.5, 6.5),
                (5.5, 6.5),
                (6., 5.),
                (1.6, -2.),
                (1.6, -7.),
            ]);
            seg(-3.2, 1.7, 3.2, 1.7)
        }
        Glyph::Clean => {
            path(&[
                (-7., 4.),
                (3., -6.),
                (6., -3.),
                (-3., 6.),
                (-5., 6.),
                (-7., 4.),
            ]);
            seg(-2., -1., 1., 2.);
            seg(-4., 6., 7., 6.)
        }
        Glyph::Deploy | Glyph::Copy => {
            for d in [-1., 1.] {
                p.rect_stroke(
                    Rect::from_center_size(pt(3.7 * d, 3.7 * d), vec2(6., 5.)),
                    1,
                    line,
                    StrokeKind::Middle,
                );
            }
            path(&[(-4., 1.), (-4., 4.), (-1., 4.)]);
            path(&[(4., -1.), (4., -4.), (1., -4.)]);
        }
        Glyph::Star => {
            let pts = (0..10)
                .map(|i| {
                    center
                        + Vec2::angled((i as f32 - 2.5) * std::f32::consts::PI / 5.)
                            * if i % 2 == 0 { 7.5 } else { 3.8 }
                })
                .collect();
            p.add(Shape::closed_line(pts, line));
        }
        Glyph::Edit => {
            path(&[
                (-6., 6.),
                (-5., 2.),
                (4., -7.),
                (7., -4.),
                (-2., 5.),
                (-6., 6.),
            ]);
            seg(2., -5., 5., -2.)
        }
        Glyph::Side => {
            p.rect_stroke(
                Rect::from_center_size(center, vec2(14., 12.)),
                2,
                line,
                StrokeKind::Middle,
            );
            seg(-2., -6., -2., 6.)
        }
        Glyph::Back => path(&[(2., -5.), (-3., 0.), (2., 5.)]),
        Glyph::Next => path(&[(-2., -5.), (3., 0.), (-2., 5.)]),
        Glyph::Arrow => {
            seg(-6., 0., 6., 0.);
            path(&[(1., -5.), (6., 0.), (1., 5.)])
        }
        Glyph::Sun => {
            p.circle_stroke(center, 3.7, line);
            for i in 0..8 {
                let u = Vec2::angled(i as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([center + u * 6., center + u * 7.5], line);
            }
        }
        Glyph::Moon => {
            path(&[
                (-1., -7.),
                (-4., -5.6),
                (-6., -3.),
                (-6.5, 0.),
                (-5.6, 3.),
                (-3., 5.7),
                (0., 6.6),
                (3., 6.),
                (5.5, 4.),
                (7., 1.),
                (4., 1.8),
                (1., 1.),
                (-1., -1.),
                (-2., -4.),
                (-1., -7.),
            ]);
        }
        Glyph::Help => {
            p.circle_stroke(center, 6.8, line);
            path(&[
                (-2., -2.),
                (-1., -3.4),
                (1., -3.4),
                (2., -2.),
                (1.8, -1.),
                (0., 0.5),
                (0., 1.),
            ]);
            p.circle_filled(pt(0., 3.4), 0.86, color);
        }
        Glyph::Clock => {
            p.circle_stroke(center, 6.4, line);
            path(&[(0., -3.7), (0., 0.), (2.6, 1.5)])
        }
        Glyph::Link => {
            seg(-2.7, 2.7, 2.7, -2.7);
            path(&[
                (-4., 0.),
                (-6., 2.),
                (-6., 4.5),
                (-4.5, 6.),
                (-2., 6.),
                (0., 4.),
            ]);
            path(&[
                (4., 0.),
                (6., -2.),
                (6., -4.5),
                (4.5, -6.),
                (2., -6.),
                (0., -4.),
            ])
        }
        Glyph::Wave => path(&[
            (-7., 0.),
            (-4., 0.),
            (-2., -6.),
            (1., 6.),
            (3., 0.),
            (7., 0.),
        ]),
        Glyph::Chat => {
            path(&[
                (-6., 6.5),
                (-6., -5.5),
                (6., -5.5),
                (6., 4.),
                (-2., 4.),
                (-6., 6.5),
            ]);
            seg(-3., -2., 3., -2.);
            seg(-3., 1., 1., 1.)
        }
        Glyph::More => {
            for x in [-5., 0., 5.] {
                p.circle_filled(pt(x, 0.), 1.3, color);
            }
        }
        Glyph::Folder => {
            p.add(Shape::line(
                [
                    (-7., -5.),
                    (-2., -5.),
                    (0., -3.),
                    (7., -3.),
                    (7., 5.),
                    (-7., 5.),
                    (-7., -5.),
                ]
                .into_iter()
                .map(|(x, y)| pt(x, y))
                .collect(),
                line,
            ));
        }
        Glyph::Spark => {
            p.add(Shape::line(
                [
                    (0., -7.),
                    (1.8, -2.),
                    (7., 0.),
                    (1.8, 2.),
                    (0., 7.),
                    (-1.8, 2.),
                    (-7., 0.),
                    (-1.8, -2.),
                    (0., -7.),
                ]
                .into_iter()
                .map(|(x, y)| pt(x, y))
                .collect(),
                line,
            ));
            seg(4.5, -6., 8., -6.);
            seg(6.2, -7.8, 6.2, -4.2);
        }
        Glyph::Archive => {
            p.rect_stroke(
                Rect::from_min_max(pt(-7., -6.), pt(7., -2.)),
                1,
                line,
                StrokeKind::Middle,
            );
            p.rect_stroke(
                Rect::from_min_max(pt(-6., -2.), pt(6., 6.)),
                1,
                line,
                StrokeKind::Middle,
            );
            seg(-2., 1., 2., 1.);
        }
        Glyph::Rewind => {
            p.add(Shape::line(
                (0..26)
                    .map(|i| {
                        let a = (i as f32 * 11. - 140.).to_radians();
                        pt(a.cos() * 6.5, a.sin() * 6.5)
                    })
                    .collect(),
                line,
            ));
            seg(-5., -7.5, -5., -3.);
            seg(-5., -3., -1., -3.);
            seg(0., -3., 0., 0.);
            seg(0., 0., 2.5, 2.);
        }
        Glyph::Layers => {
            p.add(Shape::line(
                vec![
                    pt(-7., -3.),
                    pt(0., -7.),
                    pt(7., -3.),
                    pt(0., 1.),
                    pt(-7., -3.),
                ],
                line,
            ));
            for y in [0., 3.4] {
                seg(-7., y, 0., y + 4.);
                seg(0., y + 4., 7., y);
            }
        }
        Glyph::Search => {
            p.circle_stroke(pt(-1.6, -1.6), 5.8, line);
            seg(2.6, 2.6, 7., 7.);
        }
        Glyph::Backup => {
            let mut points = Vec::new();
            for (x, y, r, from, to) in [
                (-5., 0.2, 3.8, 90., 253.),
                (0., -1., 5.9, 204., 343.),
                (5., 0.4, 3.6, -69., 90.),
            ] {
                for j in 0..=10 {
                    let a: f32 =
                        (from + (to - from) * (j as f32 / 10.)) * std::f32::consts::PI / 180.;
                    points.push(pt(x + r * a.cos(), y + r * a.sin()));
                }
            }
            p.add(Shape::line(points, line));
            seg(0., 7., 0., -2.);
            p.add(Shape::line(
                vec![pt(-3., 1.), pt(0., -2.), pt(3., 1.)],
                line,
            ));
        }
        Glyph::Settings => {
            for (y, x) in [(-4., -2.5), (4., 2.5)] {
                seg(-7., y, x - 2.5, y);
                seg(x + 2.5, y, 7., y);
                p.circle_stroke(pt(x, y), 2.35, line);
            }
        }
        Glyph::Filter => {
            for (i, w) in [6.8, 4.7, 2.].iter().enumerate() {
                let y = i as f32 * 4. - 4.;
                seg(-w, y, *w, y);
            }
        }
        Glyph::Grid => {
            for x in [-4.1, 4.1] {
                for y in [-4.1, 4.1] {
                    p.rect_stroke(
                        Rect::from_center_size(pt(x, y), vec2(5.2, 5.2)),
                        1,
                        Stroke::new(1.3_f32, color),
                        StrokeKind::Middle,
                    );
                }
            }
        }
        Glyph::Plus => {
            seg(-6., 0., 6., 0.);
            seg(0., -6., 0., 6.);
        }
    }
}
pub fn tool(ui: &mut Ui, kind: Glyph, title: &str, width: f32, active: bool, tip: &str) -> bool {
    let (rect, resp) = ui.allocate_exact_size(vec2(width, 34.), Sense::click());
    let hover = ui
        .ctx()
        .animate_bool_responsive(resp.id, resp.hovered() || resp.has_focus());
    let p = ui.painter();
    let color = if active || resp.hovered() {
        pal().accent
    } else {
        pal().text
    };
    if active || hover > 0. {
        p.rect_filled(
            rect,
            7,
            if active {
                pal().tint
            } else {
                pal().accent.gamma_multiply(0.075 * hover)
            },
        );
    }
    if !title.is_empty() && !active {
        p.rect_stroke(
            rect,
            8,
            Stroke::new(1_f32, pal().stroke),
            StrokeKind::Inside,
        );
    }
    let center = if title.is_empty() {
        rect.center()
    } else {
        rect.left_center() + vec2(18., 0.)
    };
    glyph(p, center, kind, color);
    if !title.is_empty() {
        p.text(
            center + vec2(17., 0.),
            Align2::LEFT_CENTER,
            title,
            FontId::new(14., medium()),
            color,
        );
    }
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip));
    resp.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip)
        .clicked()
}
pub fn clipped(p: &Painter, text: &str, face: FontId, color: C, width: f32) -> Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), face, color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    p.layout_job(job)
}
