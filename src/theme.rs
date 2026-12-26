//! Sanaga's colours are Grassfield's (`ui/tokens/tokens.json` of the desktop):
//! quiet greens and one accent colour (Grassfield's by default, or the one
//! chosen in Settings).

use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub struct Theme {
    /// Tab bar background (and inactive tabs).
    pub strip: Color32,
    pub tab_active: Color32,
    pub toolbar: Color32,
    /// Address field.
    pub omnibox: Color32,
    pub omnibox_hover: Color32,
    pub text: Color32,
    pub sub: Color32,
    /// The title of a tab that is not the one shown, on the tab bar's
    /// track: `sub` was too pale there (3.9:1 — under the 4.5:1 a text
    /// needs to be read comfortably; see tools/contrast.py).
    pub tab_text: Color32,
    pub accent: Color32,
    /// Words and symbols on the accent (a main button, a line pointed at).
    pub on_accent: Color32,
    pub link: Color32,
    pub visited: Color32,
    pub page: Color32,
    pub border: Color32,
    pub highlight: Color32,
    pub card: Color32,
    pub code_bg: Color32,
    /// Start page background.
    pub ntp_bg: Color32,
    /// Sidebar background.
    pub sidebar: Color32,
    /// The tab bar's track (the rounded band holding the tabs).
    pub track: Color32,
    /// The pill of the tab shown, inside the track.
    pub pill: Color32,
    /// The toolbar's button capsules (back / forward, the right-hand group).
    pub capsule: Color32,
    /// The soft shadow under a capsule.
    pub capsule_shadow: Color32,
    /// Hairlines (between back and forward, under the bars).
    pub hairline: Color32,
}

const fn c(r: u8, g: u8, b: u8) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// Accent colours offered in Settings: (name, light, dark, swatch). The same
/// palette as the Grassfield system (Settings › Appearance › Accent colour),
/// so Sanaga matches the other apps. Index 0 "System" follows the system's
/// choice; its colours here are only a stand-in.
pub const ACCENTS: [(&str, Color32, Color32, Color32); 10] = [
    ("Système", c(0x27, 0x72, 0x3F), c(0x52, 0xAE, 0x71), c(0x2E, 0x80, 0x49)),
    ("Grassfield", c(0x27, 0x72, 0x3F), c(0x52, 0xAE, 0x71), c(0x2E, 0x80, 0x49)),
    ("Bleu", c(0x1F, 0x5F, 0xCC), c(0x70, 0x9F, 0xFD), c(0x01, 0x67, 0xFD)),
    ("Violet", c(0x7A, 0x3F, 0xC4), c(0xB4, 0x8C, 0xF2), c(0x78, 0x3B, 0x93)),
    ("Rose", c(0xC2, 0x30, 0x6F), c(0xF4, 0x79, 0xA7), c(0xF5, 0x4C, 0x85)),
    ("Rouge", c(0xC0, 0x30, 0x2A), c(0xF2, 0x76, 0x6E), c(0xDE, 0x36, 0x51)),
    ("Orange", c(0x96, 0x4D, 0x08), c(0xFE, 0xA2, 0x42), c(0xF5, 0x6A, 0x16)),
    ("Jaune", c(0xDC, 0xAE, 0x16), c(0xF2, 0xD1, 0x4B), c(0xFC, 0xEA, 0x21)),
    ("Vert", c(0x77, 0xB3, 0x35), c(0x8B, 0xD3, 0x4E), c(0x7F, 0xB8, 0x44)),
    ("Graphite", c(0x5C, 0x61, 0x6B), c(0xA0, 0xA4, 0xAE), c(0x8F, 0x8D, 0x88)),
];

/// The index in `ACCENTS` of a Grassfield accent name ("multicolor", "orange"…).
pub fn accent_index(system_name: &str) -> usize {
    match system_name {
        "blue" => 2,
        "purple" => 3,
        "pink" => 4,
        "red" => 5,
        "orange" => 6,
        "yellow" => 7,
        "green" => 8,
        "graphite" => 9,
        _ => 1,
    }
}

static ACCENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// The system's accent, used while the setting is "System".
static SYSTEM_ACCENT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);

/// Choose the accent colour (index in `ACCENTS`; 0 = the system's).
pub fn set_accent(i: usize) {
    ACCENT.store(i.min(ACCENTS.len() - 1), std::sync::atomic::Ordering::Relaxed);
}

/// The system's accent (index in `ACCENTS`), for the "System" choice.
pub fn set_system_accent(i: usize) {
    SYSTEM_ACCENT.store(i.clamp(1, ACCENTS.len() - 1), std::sync::atomic::Ordering::Relaxed);
}

/// The accent in use (never 0: "System" gives the system's one).
pub fn accent_in_use() -> usize {
    match ACCENT.load(std::sync::atomic::Ordering::Relaxed) {
        0 => SYSTEM_ACCENT.load(std::sync::atomic::Ordering::Relaxed),
        i => i,
    }
}

/// The system's accent (index in `ACCENTS`).
pub fn accent_in_use_of_system() -> usize {
    SYSTEM_ACCENT.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn accent(dark: bool) -> Color32 {
    let a = ACCENTS[accent_in_use().min(ACCENTS.len() - 1)];
    if dark {
        a.2
    } else {
        a.1
    }
}

pub fn theme(dark: bool, private: bool) -> Theme {
    let mut t = base_theme(dark, private);
    if !private {
        t.accent = accent(dark);
    }
    t.on_accent = ink_on(t.accent);
    t
}

/// The ink that reads on this colour: white, or Grassfield's dark ink
/// (`color.dark.accentText`).
pub fn ink_on(fill: Color32) -> Color32 {
    let dark = c(0x06, 0x24, 0x0F);
    if contrast(Color32::WHITE, fill) >= contrast(dark, fill) {
        Color32::WHITE
    } else {
        dark
    }
}

/// Grassfield's window colours (`color.light` and `color.dark` of its tokens:
/// windowBackground, sidebarFill, groupFill, windowTextSecondary…), so Sanaga
/// sits with the other apps of the system.
fn base_theme(dark: bool, private: bool) -> Theme {
    let w = |a: u8| Color32::from_white_alpha(a);
    let k = |a: u8| Color32::from_black_alpha(a);
    if dark || private {
        let mut t = Theme {
            strip: c(0x1F, 0x27, 0x22),
            tab_active: c(0x28, 0x32, 0x2C),
            toolbar: c(0x1F, 0x27, 0x22),
            omnibox: c(0x2B, 0x35, 0x2F),
            omnibox_hover: c(0x34, 0x40, 0x3A),
            text: c(0xF8, 0xF5, 0xF0),
            sub: c(0xA3, 0xB0, 0xA7),
            tab_text: c(0xC6, 0xD0, 0xC9),
            accent: c(0x52, 0xAE, 0x71),
            on_accent: Color32::WHITE,
            link: c(0x70, 0x9F, 0xFD),
            visited: c(0xC4, 0x9B, 0xFF),
            page: c(0x1F, 0x27, 0x22),
            border: c(0x36, 0x41, 0x3B),
            highlight: c(0x8A, 0x6D, 0x10),
            card: c(0x28, 0x32, 0x2C),
            code_bg: c(0x28, 0x32, 0x2C),
            ntp_bg: c(0x1F, 0x27, 0x22),
            sidebar: c(0x1A, 0x22, 0x1E),
            track: w(30),
            pill: w(36),
            capsule: w(16),
            capsule_shadow: k(80),
            hairline: w(26),
        };
        if private {
            // Private tabs: a deeper night tone and a lighter field, like a lit-up search box.
            t.toolbar = c(0x22, 0x21, 0x2A);
            t.tab_active = c(0x22, 0x21, 0x2A);
            t.strip = c(0x22, 0x21, 0x2A);
            t.omnibox = c(0x3A, 0x38, 0x47);
            t.omnibox_hover = c(0x44, 0x42, 0x52);
            t.ntp_bg = c(0x1A, 0x19, 0x21);
            t.page = c(0x1A, 0x19, 0x21);
            t.card = c(0x2A, 0x29, 0x34);
            t.accent = c(0x9D, 0x8C, 0xFF);
        }
        t
    } else {
        Theme {
            strip: c(0xFB, 0xFC, 0xFA),
            tab_active: c(0xFF, 0xFF, 0xFF),
            toolbar: c(0xFB, 0xFC, 0xFA),
            omnibox: c(0xEC, 0xF1, 0xEB),
            omnibox_hover: c(0xE3, 0xE9, 0xE2),
            text: c(0x1D, 0x1B, 0x18),
            sub: c(0x55, 0x64, 0x5B),
            tab_text: c(0x4C, 0x5A, 0x52),
            accent: c(0x27, 0x72, 0x3F),
            on_accent: Color32::WHITE,
            link: c(0x1F, 0x5F, 0xCC),
            visited: c(0x7D, 0x3C, 0xB5),
            page: c(0xFF, 0xFF, 0xFF),
            border: c(0xDD, 0xE3, 0xDC),
            highlight: c(0xFF, 0xE0, 0x66),
            card: c(0xF3, 0xF6, 0xF2),
            code_bg: c(0xF3, 0xF6, 0xF2),
            ntp_bg: c(0xFB, 0xFC, 0xFA),
            sidebar: c(0xEE, 0xF3, 0xED),
            track: k(26),
            pill: Color32::from_rgba_unmultiplied(0xFD, 0xFC, 0xF9, 205),
            capsule: Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 190),
            capsule_shadow: k(28),
            hairline: k(40),
        }
    }
}

/// The colours of profiles, groups and badges.
pub const PALETTE: [Color32; 8] =
    [c(0x0E, 0x7C, 0x66), c(0x1A, 0x5F, 0xD0), c(0xD9, 0x5B, 0x1F), c(0x7B, 0x3F, 0xC4), c(0xC2, 0x2E, 0x5E), c(0x0F, 0x86, 0xA8), c(0x4F, 0x8A, 0x10), c(0xB0, 0x7A, 0x00)];

pub fn badge_color(seed: &str) -> Color32 {
    const P: [Color32; 8] = PALETTE;
    let h = seed.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    P[(h % 8) as usize]
}

/// How much two colours stand out from each other, from 1 (the same) to 21
/// (black on white), as WCAG 2 measures it. A text needs 4.5 against what
/// is behind it. Both colours opaque.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    fn luminance(c: Color32) -> f32 {
        let lin = |v: u8| {
            let v = v as f32 / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
    }
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A translucent colour (as egui keeps it: already multiplied by its
    /// opacity) drawn over an opaque one.
    fn over(top: Color32, under: Color32) -> Color32 {
        let keep = 1.0 - top.a() as f32 / 255.0;
        let mix = |t: u8, u: u8| (t as f32 + u as f32 * keep).round().min(255.0) as u8;
        Color32::from_rgb(mix(top.r(), under.r()), mix(top.g(), under.g()), mix(top.b(), under.b()))
    }

    #[test]
    fn contrast_is_measured_as_wcag_does() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 0.01);
        // (a pair with a published value: #767676 on white is 4.54)
        assert!((contrast(c(0x76, 0x76, 0x76), Color32::WHITE) - 4.54).abs() < 0.01);
    }

    /// Words on the accent can be read, in every accent and look.
    #[test]
    fn words_on_the_accent_can_be_read() {
        for (name, light, dark, _) in ACCENTS {
            for fill in [light, dark] {
                assert!(contrast(ink_on(fill), fill) >= 4.5, "{name}: {:.2}", contrast(ink_on(fill), fill));
            }
        }
        let t = theme(true, true);
        assert!(contrast(t.on_accent, t.accent) >= 4.5);
    }

    /// The titles of the tabs, shown or not, hovered or not, can be read in
    /// the three looks (light, dark, private window): 4.5:1 at least
    /// against the bar, the track and the pill put on one another.
    #[test]
    fn tab_titles_stand_out_from_the_tab_bar() {
        for (look, t) in [("light", base_theme(false, false)), ("dark", base_theme(true, false)), ("private", base_theme(true, true))] {
            let track = over(t.track, t.toolbar);
            let hovered = over(t.pill.gamma_multiply(0.45), track);
            let shown = over(t.pill, track);
            assert!(contrast(t.tab_text, track) >= 4.5, "{look}: a tab not shown, {:.2}", contrast(t.tab_text, track));
            assert!(contrast(t.tab_text, hovered) >= 4.5, "{look}: a tab not shown under the pointer, {:.2}", contrast(t.tab_text, hovered));
            assert!(contrast(t.text, shown) >= 4.5, "{look}: the tab shown, {:.2}", contrast(t.text, shown));
            // (the vertical tab list: titles and group names on the list's own colour)
            assert!(contrast(t.text, t.strip) >= 4.5 && contrast(t.sub, t.strip) >= 4.5, "{look}: the vertical tab list");
        }
    }
}
