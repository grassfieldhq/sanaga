//! The window buttons: Grassfield's capsule. One neutral capsule holds close
//! (a cross), minimise (a bar) and zoom (a rounded square), their symbols
//! always there: a button is known by its symbol, never by a colour. The
//! sizes and opacities are those of Grassfield's design tokens
//! (`ui/tokens/tokens.json`; `ui/Grassfield/Ui/WindowControls.qml` draws the
//! same in the apps of the system, and the desktop in its title bars), so the
//! three cannot be told apart. The capsule needs nothing from the desktop: it
//! looks the same on another one.

use super::*;
use eframe::egui::{Color32, Sense};
use std::f32::consts::PI;

/// `window.capsuleHeight`, `window.capsuleRadius` (half of it).
const HEIGHT: f32 = 26.0;
/// `window.capsuleButtonSize`
const BUTTON: f32 = 22.0;
/// `window.capsulePadding`
const PADDING: f32 = 2.0;
/// `window.capsuleGap`
const GAP: f32 = 1.0;
/// `window.capsuleInsetUnified`: from the window's side, in a 52-point bar.
const INSET_UNIFIED: f32 = 13.0;
/// `window.capsuleInsetTitlebar`: the same in a low bar.
const INSET_TITLEBAR: f32 = 4.0;
/// `window.titleGap`: the least room between the capsule and what follows.
pub(super) const TITLE_GAP: f32 = 8.0;
/// `window.capsuleGlyphSize`: the box each symbol is centred in.
const GLYPH: f32 = 10.0;
/// `window.capsuleGlyphStroke`
const STROKE: f32 = 1.4;
/// `window.capsuleCloseSpan`
const CLOSE_SPAN: f32 = 7.0;
/// `window.capsuleMinimizeSpan`
const MINIMIZE_SPAN: f32 = 8.0;
/// `window.capsuleZoomSpan`, `window.capsuleZoomRadius`
const ZOOM_SPAN: f32 = 7.0;
const ZOOM_RADIUS: f32 = 1.25;
/// `window.capsuleFillOpacityLight`, `window.capsuleFillOpacityDark`
const FILL_LIGHT: f32 = 0.06;
const FILL_DARK: f32 = 0.10;
/// `window.capsuleOutlineOpacity` (twice that with Increase Contrast)
const OUTLINE: f32 = 0.10;
/// `window.capsuleHoverTintOpacity`, `window.capsuleHoverOutlineOpacity`
const HOVER_TINT: f32 = 0.14;
const HOVER_OUTLINE: f32 = 0.35;
/// `window.capsulePressedOpacity`, `window.capsulePressedShade`
const PRESSED_TINT: f32 = 0.28;
const PRESSED_SHADE: f32 = 0.12;
/// `window.capsuleInactiveGlyphOpacity`
const INACTIVE_GLYPH: f32 = 0.38;
/// `window.closeColor` (Terre) and `window.capsuleCloseGlyph`
const CLOSE: Color32 = Color32::from_rgb(0x9B, 0x4A, 0x35);
const CLOSE_GLYPH: Color32 = Color32::WHITE;
/// `control.borderWidth`
const BORDER: f32 = 1.0;
/// `motion.fast`, in seconds
const FADE: f32 = 0.12;

/// The capsule's width.
pub(super) const WIDTH: f32 = 2.0 * PADDING + 3.0 * BUTTON + 2.0 * GAP;

/// One of the three buttons.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Button {
    Close,
    Minimize,
    Zoom,
}

/// How the capsule looks now.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// The window in use.
    Rest,
    /// A window behind the others: an outline, pale symbols.
    Inactive,
    Hover,
    Pressed,
}

/// The device's pixel grid: `ratio` device pixels for a point (1.25 on a
/// screen at 125 %). A line is sharp only when it covers whole pixels and
/// starts on one.
#[derive(Clone, Copy)]
struct Grid(f32);

impl Grid {
    fn snap(self, v: f32) -> f32 {
        (v * self.0).round() / self.0
    }
    /// The number of whole pixels a stroke of this width takes, one at least.
    fn pixels(self, width: f32) -> f32 {
        (width * self.0).round().max(1.0)
    }
    fn stroke(self, width: f32) -> f32 {
        self.pixels(width) / self.0
    }
    /// Where a straight stroke's centre goes, near `v`, so that it covers
    /// whole pixels: a pixel's centre for an odd width, an edge for an even one.
    fn centre(self, v: f32, width: f32) -> f32 {
        let d = v * self.0;
        (if self.pixels(width) as i32 % 2 == 1 { d.floor() + 0.5 } else { d.round() }) / self.0
    }
}

/// How far the capsule is from the window's side, in a bar of this height:
/// as far as from the top, `window.capsuleInsetTitlebar` at least.
fn inset(bar: f32) -> f32 {
    ((bar - HEIGHT) / 2.0).clamp(INSET_TITLEBAR, INSET_UNIFIED)
}

/// Where the capsule goes in a bar.
fn place(bar: Rect, right: bool, grid: Grid) -> Rect {
    let inset = inset(bar.height());
    let x = if right { bar.right() - inset - WIDTH } else { bar.left() + inset };
    let min = pos2(grid.snap(x), grid.snap(bar.center().y - HEIGHT / 2.0));
    Rect::from_min_size(min, vec2(grid.snap(WIDTH), grid.snap(HEIGHT)))
}

/// Where one of its buttons goes.
fn button_rect(capsule: Rect, k: usize, grid: Grid) -> Rect {
    let min = pos2(grid.snap(capsule.left() + PADDING + k as f32 * (BUTTON + GAP)), grid.snap(capsule.top() + PADDING));
    Rect::from_min_size(min, vec2(grid.snap(BUTTON), grid.snap(BUTTON)))
}

/// A stroke with round ends.
fn round_line(p: &egui::Painter, a: egui::Pos2, b: egui::Pos2, width: f32, ink: Color32) {
    let half = width / 2.0;
    let along = (b - a).normalized();
    let across = along.rot90() * half;
    // (one shape, ends included: a translucent ink would show a line and
    // its two round ends laid over each other)
    let arc = |c: egui::Pos2, from: f32| (0..=8).map(move |k| c + egui::Vec2::angled(from + k as f32 / 8.0 * PI) * half);
    let start = across.angle();
    let points: Vec<egui::Pos2> = arc(a, start + PI).chain(arc(b, start)).collect();
    p.add(egui::Shape::convex_polygon(points, ink, Stroke::NONE));
}

/// The symbol of a button. `arrows`: Alt is held, zoom means full screen.
fn paint_symbol(p: &egui::Painter, button: Rect, which: Button, arrows: bool, ink: Color32, grid: Grid) {
    let size = grid.snap(GLYPH);
    let min = pos2(grid.snap(button.center().x - size / 2.0), grid.snap(button.center().y - size / 2.0));
    let b = Rect::from_min_size(min, vec2(size, size));
    let mid = b.center();
    let width = grid.stroke(STROKE);
    match which {
        Button::Close => {
            let h = CLOSE_SPAN / 2.0;
            round_line(p, mid + vec2(-h, -h), mid + vec2(h, h), width, ink);
            // (the second stroke in two halves, each stopping at the first:
            // a pale ink stays even where they cross)
            let gap = width / 2.0 / std::f32::consts::SQRT_2;
            if ink.a() == 255 {
                round_line(p, mid + vec2(h, -h), mid + vec2(-h, h), width, ink);
            } else {
                round_line(p, mid + vec2(h, -h), mid + vec2(gap * 2.0, -gap * 2.0), width, ink);
                round_line(p, mid + vec2(-gap * 2.0, gap * 2.0), mid + vec2(-h, h), width, ink);
            }
        }
        Button::Minimize => {
            let y = b.top() + grid.centre(size / 2.0, STROKE);
            let h = MINIMIZE_SPAN / 2.0;
            round_line(p, pos2(mid.x - h, y), pos2(mid.x + h, y), width, ink);
        }
        Button::Zoom if arrows => {
            // two corners, pointing away from each other
            let s = size / 2.0;
            for (corner, dx, dy) in [(b.left_bottom(), 1.0, -1.0), (b.right_top(), -1.0, 1.0)] {
                p.add(egui::Shape::convex_polygon(vec![corner, corner + vec2(dx * s, 0.0), corner + vec2(0.0, dy * s)], ink, Stroke::NONE));
            }
        }
        Button::Zoom => {
            let low = grid.centre(size / 2.0 - ZOOM_SPAN / 2.0, STROKE);
            let square = Rect::from_min_max(b.min + vec2(low, low), b.max - vec2(low, low));
            // (egui rounds a corner by whole points; the outline follows points)
            let r = ZOOM_RADIUS;
            let corner = |c: egui::Pos2, from: f32| (0..=4).map(move |k| c + egui::Vec2::angled(from + k as f32 / 4.0 * PI / 2.0) * r);
            let points: Vec<egui::Pos2> = corner(square.left_top() + vec2(r, r), PI)
                .chain(corner(square.right_top() + vec2(-r, r), 1.5 * PI))
                .chain(corner(square.right_bottom() + vec2(-r, -r), 0.0))
                .chain(corner(square.left_bottom() + vec2(r, -r), 0.5 * PI))
                .collect();
            p.add(egui::Shape::closed_line(points, Stroke::new(width, ink)));
        }
    }
}

impl Sanaga {
    /// The capsule, in this bar of the window. Gives what is left of the bar
    /// for the rest of it: where it may start on the left, and end on the right.
    pub(super) fn window_controls(&mut self, ui: &mut Ui, bar: Rect, th: &Theme) -> (f32, f32) {
        if self.fullscreen {
            return (bar.left(), bar.right());
        }
        let look = crate::system_look::current();
        let right = look.as_ref().is_some_and(|l| l.controls_right);
        let strong = look.as_ref().is_some_and(|l| l.increase_contrast) || crate::system_look::high_contrast_theme();
        let grid = Grid(crate::shell::pixel_grid().unwrap_or_else(|| ui.ctx().pixels_per_point()));
        let capsule = place(bar, right, grid);

        // (the pointer only: as in the other apps of Grassfield, the Tab key
        // doesn't stop on the window's buttons; the desktop has keys for
        // them. A screen reader finds them by name and can press them.)
        let buttons = [(Button::Close, tr("Fermer")), (Button::Minimize, tr("Réduire")), (Button::Zoom, tr("Agrandir"))];
        let mut answers = Vec::with_capacity(3);
        // (a press beside the buttons, on the capsule, is not the bar's: it
        // must not move the window)
        let whole = ui.interact(capsule, egui::Id::new("window-capsule"), Sense::CLICK | Sense::DRAG);
        for (k, (which, name)) in buttons.into_iter().enumerate() {
            let r = button_rect(capsule, k, grid);
            let resp = ui.interact(r.expand2(vec2(GAP / 2.0, PADDING)), egui::Id::new(("winbtn", k)), Sense::CLICK);
            answers.push((which, r, resp.tip(name)));
        }
        let over = whole.contains_pointer() || answers.iter().any(|(_, _, a)| a.contains_pointer());
        let down = answers.iter().any(|(_, _, a)| a.is_pointer_button_down_on());
        let state = match (down, over, ui.input(|i| i.focused)) {
            (true, _, _) => State::Pressed,
            (_, true, _) => State::Hover,
            (_, _, true) => State::Rest,
            _ => State::Inactive,
        };
        let arrows = over && ui.input(|i| i.modifiers.alt);
        let dark = crate::theme::contrast(th.text, Color32::BLACK) > crate::theme::contrast(th.text, Color32::WHITE);

        // The colour comes at once under the pointer, and goes in a fade.
        let still = self.reduce_motion();
        let fade = |id: egui::Id, on: bool| ui.ctx().animate_value_with_time(id, if on { 1.0 } else { 0.0 }, if on || still { 0.0 } else { FADE });
        let tinted = fade(egui::Id::new("window-capsule-tint"), matches!(state, State::Hover | State::Pressed));
        let outline = OUTLINE * if strong { 2.0 } else { 1.0 };
        let rest_fill = match state {
            State::Inactive => 0.0,
            _ if dark => FILL_DARK,
            _ => FILL_LIGHT,
        };
        let tint = if state == State::Pressed { PRESSED_TINT } else { HOVER_TINT };
        let hover_outline = (HOVER_OUTLINE * if strong { 2.0 } else { 1.0 }).min(1.0);
        let round = CornerRadius::same((HEIGHT / 2.0) as u8);
        let p = ui.painter();
        if tinted < 1.0 {
            let keep = 1.0 - tinted;
            p.rect(capsule, round, th.text.gamma_multiply(rest_fill * keep), Stroke::new(grid.stroke(BORDER), th.text.gamma_multiply(outline * keep)), egui::StrokeKind::Inside);
        }
        if tinted > 0.0 {
            p.rect(capsule, round, th.accent.gamma_multiply(tint * tinted), Stroke::new(grid.stroke(BORDER), th.accent.gamma_multiply(hover_outline * tinted)), egui::StrokeKind::Inside);
        }
        for (k, (which, r, resp)) in answers.iter().enumerate() {
            let on = resp.contains_pointer();
            let shown = fade(egui::Id::new(("winbtn-disc", k)), on);
            let disc = if *which == Button::Close { CLOSE } else { th.accent };
            if shown > 0.0 {
                p.circle_filled(r.center(), r.width() / 2.0, disc.gamma_multiply(shown));
                if resp.is_pointer_button_down_on() {
                    p.circle_filled(r.center(), r.width() / 2.0, Color32::BLACK.gamma_multiply(PRESSED_SHADE));
                }
            }
            let ink = match (on, *which) {
                (true, Button::Close) => CLOSE_GLYPH,
                (true, _) => th.on_accent,
                _ if state == State::Inactive => th.text.gamma_multiply(INACTIVE_GLYPH),
                _ => th.text,
            };
            paint_symbol(p, *r, *which, arrows, ink, grid);
        }

        for (which, _, resp) in answers {
            if !resp.clicked() {
                continue;
            }
            match which {
                Button::Close => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
                Button::Minimize => crate::desktop::minimize(ui.ctx()),
                Button::Zoom if arrows => self.toggle_fullscreen(),
                Button::Zoom => crate::desktop::toggle_maximize(ui.ctx()),
            }
        }
        if right {
            (bar.left(), capsule.left() - TITLE_GAP)
        } else {
            (capsule.right() + TITLE_GAP, bar.right())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn whole(v: f32, ratio: f32) -> bool {
        (v * ratio - (v * ratio).round()).abs() < 0.01
    }

    /// The capsule and its buttons start and end on whole pixels of the
    /// screen, at 100, 125, 150 and 200 %.
    #[test]
    fn the_capsule_is_on_the_pixel_grid() {
        for ratio in [1.0, 1.25, 1.5, 2.0] {
            for height in [34.0, 38.0, 42.0, 46.0, 52.0] {
                let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, height));
                for right in [false, true] {
                    let c = place(bar, right, Grid(ratio));
                    assert!([c.left(), c.top(), c.right(), c.bottom()].iter().all(|v| whole(*v, ratio)), "{ratio} {height}: {c:?}");
                    assert!(bar.contains_rect(c));
                    for k in 0..3 {
                        let b = button_rect(c, k, Grid(ratio));
                        assert!([b.left(), b.top(), b.right(), b.bottom()].iter().all(|v| whole(*v, ratio)), "{ratio}: {b:?}");
                        assert!(c.contains_rect(b), "{ratio}: {b:?} in {c:?}");
                    }
                }
            }
        }
    }

    /// As far from the side as from the top: 13 points in the 52-point bar.
    #[test]
    fn the_capsule_keeps_even_margins() {
        let bar = Rect::from_min_size(pos2(0.0, 0.0), vec2(1280.0, 52.0));
        assert_eq!(place(bar, false, Grid(1.0)), Rect::from_min_size(pos2(13.0, 13.0), vec2(WIDTH, HEIGHT)));
        assert_eq!(place(bar, true, Grid(1.0)).right(), 1280.0 - 13.0);
        assert_eq!(inset(34.0), 4.0);
    }

    /// A straight stroke covers whole pixels: one at 100 %, two at 125 %.
    #[test]
    fn strokes_cover_whole_pixels() {
        for (ratio, pixels) in [(1.0, 1.0), (1.25, 2.0), (2.0, 3.0)] {
            let g = Grid(ratio);
            assert_eq!(g.pixels(STROKE), pixels);
            let edge = (g.centre(5.0, STROKE) - g.stroke(STROKE) / 2.0) * ratio;
            assert!((edge - edge.round()).abs() < 0.01, "{ratio}: {edge}");
        }
    }

    /// The symbols can be made out on what is behind them: 3:1 at least on
    /// the bar, and on the disc under the pointer, in every accent colour.
    #[test]
    fn symbols_stand_out() {
        for (_, light, dark, _) in crate::theme::ACCENTS {
            for fill in [light, dark] {
                assert!(crate::theme::contrast(crate::theme::ink_on(fill), fill) >= 4.5, "{fill:?}");
            }
        }
        assert!(crate::theme::contrast(CLOSE_GLYPH, CLOSE) >= 4.5);
    }
}
