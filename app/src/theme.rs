//! Colours, light and dark, following the Mac's appearance. They are the relay's web page's.

use gpui::{BoxShadow, Hsla, WindowAppearance, point, px, rgb, rgba};

#[derive(Clone, Copy)]
pub struct Theme {
    /// The window.
    pub paper: Hsla,
    /// A card, and an open file.
    pub page: Hsla,
    pub ink: Hsla,
    /// Names under cards, and what is known about a file.
    pub text: Hsla,
    pub dim: Hsla,
    pub faint: Hsla,
    pub line: Hsla,
    pub accent: Hsla,
    pub bad: Hsla,
    /// A folder, and whatever the pointer is over.
    pub tint: Hsla,
    pub tint2: Hsla,
    /// What floats over the canvas: the path, the field, a note.
    pub float: Hsla,
    /// Behind an open file.
    pub veil: Hsla,
    /// Behind the field.
    pub dimmed: Hsla,
    /// The lines that stand for text on a small picture of a document.
    pub bar: Hsla,
    /// Strings, numbers and names in source.
    pub hl_s: Hsla,
    pub hl_n: Hsla,
    pub hl_k: Hsla,
    pub dark: bool,
}

impl Theme {
    pub fn of(appearance: WindowAppearance) -> Theme {
        match appearance {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Theme {
                paper: rgb(0x151516).into(),
                page: rgb(0x232325).into(),
                ink: rgb(0xededee).into(),
                text: rgb(0xb9b9be).into(),
                dim: rgb(0x8b8b91).into(),
                faint: rgb(0x55555a).into(),
                line: rgb(0x303033).into(),
                accent: rgb(0x4b9bff).into(),
                bad: rgb(0xff8073).into(),
                tint: rgba(0xffffff0e).into(),
                tint2: rgba(0xffffff16).into(),
                float: rgb(0x2a2a2d).into(),
                veil: rgba(0x151516fb).into(),
                dimmed: rgba(0x15151699).into(),
                bar: rgba(0xffffff29).into(),
                hl_s: rgb(0xe0a57e).into(),
                hl_n: rgb(0x8fc1ea).into(),
                hl_k: rgb(0x86cfc6).into(),
                dark: true,
            },
            WindowAppearance::Light | WindowAppearance::VibrantLight => Theme {
                paper: rgb(0xf1f1ee).into(),
                page: rgb(0xffffff).into(),
                ink: rgb(0x1b1b1d).into(),
                text: rgb(0x4b4b50).into(),
                dim: rgb(0x85858a).into(),
                faint: rgb(0xb9b9bd).into(),
                line: rgb(0xe4e4e0).into(),
                accent: rgb(0x0a6cff).into(),
                bad: rgb(0xc9342a).into(),
                tint: rgba(0x0000000d).into(),
                tint2: rgba(0x00000013).into(),
                float: rgb(0xffffff).into(),
                veil: rgba(0xf1f1eefb).into(),
                dimmed: rgba(0xf1f1ee9e).into(),
                bar: rgba(0x00000021).into(),
                hl_s: rgb(0xa04f24).into(),
                hl_n: rgb(0x2f6a9e).into(),
                hl_k: rgb(0x2c7069).into(),
                dark: false,
            },
        }
    }

    fn shade(&self, alpha: f32) -> Hsla {
        gpui::black().opacity(alpha)
    }

    fn shadows(&self, k: f32, parts: &[(f32, f32, f32, f32)]) -> Vec<BoxShadow> {
        parts.iter().map(|(alpha, y, blur, spread)| BoxShadow { color: self.shade(*alpha), offset: point(px(0.), px(y * k)), blur_radius: px(blur * k), spread_radius: px(spread * k) }).collect()
    }

    /// Under a card that is drawn `k` times its size: a hairline, a little near it and more below.
    pub fn card(&self, k: f32, up: bool) -> Vec<BoxShadow> {
        let d = if self.dark { 2.4 } else { 1. };
        match up {
            false => self.shadows(k, &[(0.08 * d * 2., 0., 0., 1.), (0.06 * d * 2., 1., 3., 0.), (0.28 * d, 14., 28., -18.)]),
            true => self.shadows(k, &[(0.09 * d * 2., 0., 0., 1.), (0.07 * d * 2., 2., 5., 0.), (0.36 * d, 22., 36., -18.)]),
        }
    }

    /// Under what floats over the canvas.
    pub fn pop(&self) -> Vec<BoxShadow> {
        let d = if self.dark { 3. } else { 1. };
        self.shadows(1., &[(0.09, 0., 0., 1.), (0.2 * d, 4., 12., -6.)])
    }

    /// Under the field and an open file.
    pub fn deep(&self) -> Vec<BoxShadow> {
        self.shadows(1., &[(0.1, 0., 0., 1.), (0.5, 30., 70., -30.)])
    }

    /// Around a name that is being typed.
    pub fn ring(&self) -> Vec<BoxShadow> {
        vec![BoxShadow { color: self.accent, offset: point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(2.) }]
    }

    /// A hairline around something small.
    pub fn hair(&self) -> Vec<BoxShadow> {
        self.shadows(1., &[(0.12, 0., 0., 1.)])
    }

    /// Under a card that is being carried.
    pub fn carried(&self, k: f32) -> Vec<BoxShadow> {
        self.shadows(k, &[(0.1, 0., 0., 1.), (0.5, 30., 50., -22.)])
    }
}
