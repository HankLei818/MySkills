//! Shared native visual tokens. Chosen once at the beginning of each UI pass.
use eframe::egui::Color32 as C;
use std::cell::Cell;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: C,
    pub panel: C,
    pub side: C,
    pub soft: C,
    pub hover: C,
    pub line: C,
    pub stroke: C,
    pub text: C,
    pub muted: C,
    pub accent: C,
    pub tint: C,
    pub on: C,
    pub warn: C,
    pub bad: C,
    pub blue: C,
    pub violet: C,
    pub sea: C,
    pub coral: C,
    pub sky: C,
    pub nav: C,
}
const fn rgb(hex: u32) -> C {
    C::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}
pub const LIGHT: Palette = Palette {
    bg: rgb(0xffffff),
    panel: rgb(0xffffff),
    side: rgb(0xf5f7f6),
    soft: rgb(0xf4f6f5),
    hover: rgb(0xebefec),
    line: rgb(0xe3e8e5),
    stroke: rgb(0xd6deda),
    text: rgb(0x1c2724),
    muted: rgb(0x596961),
    accent: rgb(0x11664e),
    tint: rgb(0xdff0e8),
    on: rgb(0xffffff),
    warn: rgb(0xa45a10),
    bad: rgb(0xbd3c37),
    blue: rgb(0x3866a9),
    violet: rgb(0x7657a6),
    sea: rgb(0x158063),
    coral: rgb(0xb96646),
    sky: rgb(0x287e93),
    nav: rgb(0x414f4b),
};
pub const DARK: Palette = Palette {
    bg: rgb(0x171c1b),
    panel: rgb(0x1d2322),
    side: rgb(0x111615),
    soft: rgb(0x242b29),
    hover: rgb(0x29332f),
    line: rgb(0x303936),
    stroke: rgb(0x424d48),
    text: rgb(0xecf1ef),
    muted: rgb(0xa1afa9),
    accent: rgb(0x77d6b3),
    tint: rgb(0x1e3e33),
    on: rgb(0x103125),
    warn: rgb(0xedb572),
    bad: rgb(0xfc9288),
    blue: rgb(0x95bbf3),
    violet: rgb(0xc0a4ef),
    sea: rgb(0x60c6a2),
    coral: rgb(0xeea887),
    sky: rgb(0x7fcbd9),
    nav: rgb(0xc5d0ca),
};
thread_local! { static ACTIVE:Cell<&'static Palette>=const { Cell::new(&LIGHT) }; }
pub fn activate(dark: bool) {
    ACTIVE.set(if dark { &DARK } else { &LIGHT })
}
pub fn pal() -> &'static Palette {
    ACTIVE.get()
}
impl Palette {
    pub fn blend(&self, ink: C, amount: f32) -> C {
        self.panel.lerp_to_gamma(ink, amount)
    }
}
