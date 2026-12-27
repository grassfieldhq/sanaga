//! The bars in which a site asks something (the camera, downloads, a
//! password to keep): its sentence, then the answers against the right edge.
//! The site's name in it says who asks: it is never cut at its end, which
//! says whose site it is.

use super::*;
use crate::icons::{self, Icon};
use eframe::egui::{Align, Color32, Label, Layout, RichText, Sense};

/// What a bar asks.
pub(super) struct Question<'a> {
    pub icon: Icon,
    /// The sites named in the sentence.
    pub names: &'a [String],
    /// The sentence, with these names.
    pub sentence: &'a dyn Fn(&[String]) -> String,
    /// The answers, from the right edge; `true` for the one that says yes.
    pub answers: &'a [(String, bool)],
}

pub(super) const SIZE: f32 = 13.0;
/// The bar's symbol, its margins and the space before the sentence.
const BEFORE: f32 = 46.0;
const EDGE: f32 = 12.0;
/// Between the sentence and the answers, and the least width a sentence has
/// beside them.
const APART: f32 = 16.0;
const LEAST: f32 = 160.0;

/// Sites' names in a line with little room: whole when they fit (as `fits`
/// says), else the longest ones without their beginning ("….site.example").
pub(super) fn names_that_fit(names: &[String], fits: impl Fn(&[String]) -> bool) -> Vec<String> {
    let cut = |letters: usize| -> Vec<String> {
        let end = |name: &String| {
            let n = name.chars().count();
            if n <= letters {
                name.clone()
            } else {
                std::iter::once('…').chain(name.chars().skip(n - letters)).collect()
            }
        };
        names.iter().map(end).collect()
    };
    if fits(names) {
        return names.to_vec();
    }
    // (the most letters that fit; a few stay, whatever the room)
    let (mut low, mut high) = (12, names.iter().map(|n| n.chars().count()).max().unwrap_or(0));
    while low + 1 < high {
        let middle = (low + high) / 2;
        if fits(&cut(middle)) {
            low = middle;
        } else {
            high = middle;
        }
    }
    cut(low)
}

/// A site's name alone in a line with `room` for it (its port with it, or
/// its scheme before it): whole when it fits, else without its beginning,
/// down to its last letters.
pub(super) fn site_in(painter: &egui::Painter, site: &str, font: &FontId, room: f32) -> String {
    let width = |t: &str| painter.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    let mut cut = names_that_fit(&[site.to_string()], |n| width(&n[0]) <= room).remove(0);
    while width(&cut) > room && cut.chars().count() > 2 {
        cut = std::iter::once('…').chain(cut.chars().skip(2)).collect();
    }
    cut
}

/// Show the question in a bar over the page, on one line when the window is
/// wide enough, else with the answers under the sentence. Gives the answer
/// chosen (its place in `answers`).
pub(super) fn bar(ui: &mut Ui, th: &Theme, id: &'static str, q: &Question) -> Option<usize> {
    let font = FontId::proportional(SIZE);
    let painter = ui.painter().clone();
    let rows = |text: String, w: f32| painter.layout(text, font.clone(), Color32::WHITE, w).size().y / painter.layout_no_wrap("X".into(), font.clone(), Color32::WHITE).size().y;
    let full = ui.available_width();
    let gap = ui.spacing().item_spacing.x;
    let button = egui::TextStyle::Button.resolve(ui.style());
    let (pad, tall) = (ui.spacing().button_padding.x * 2.0, ui.spacing().interact_size.y);
    let width = |label: &String| (painter.layout_no_wrap(label.clone(), button.clone(), Color32::WHITE).size().x + pad).min(full - 2.0 * EDGE);
    let widths: Vec<f32> = q.answers.iter().map(|(label, _)| width(label)).collect();
    // beside its answers, on two lines at the most: the bar is as it was
    let beside = full - BEFORE - APART - EDGE - widths.iter().map(|w| w + gap).sum::<f32>();
    let one = beside >= LEAST && rows((q.sentence)(q.names), beside) < 2.5;
    let room = if one { beside } else { (full - BEFORE - EDGE).max(LEAST) };
    let text = (q.sentence)(&names_that_fit(q.names, |names| rows((q.sentence)(names), room) < 2.5));
    let said = painter.layout(text.clone(), font.clone(), Color32::WHITE, room).size().y;
    // the answers under it: as many lines of them as the width asks
    let mut lines: Vec<Vec<usize>> = vec![Vec::new()];
    let mut used = 0.0;
    for (k, w) in widths.iter().enumerate() {
        if used + w > full - 2.0 * EDGE && used > 0.0 {
            lines.push(Vec::new());
            used = 0.0;
        }
        used += w + gap;
        if let Some(line) = lines.last_mut() {
            line.push(k);
        }
    }
    let height = if one { 40.0 } else { 8.0 + said + lines.len() as f32 * (6.0 + tall) + 8.0 };
    let mut chosen = None;
    let mut answer = |ui: &mut Ui, k: usize| {
        let (label, yes) = &q.answers[k];
        let b = if *yes { egui::Button::new(RichText::new(label).color(th.on_accent)).fill(th.accent) } else { egui::Button::new(label.as_str()) };
        if ui.add(b.truncate()).clicked() {
            chosen = Some(k);
        }
    };
    let frame = Frame::NONE.fill(th.card).stroke(Stroke::new(1.0, th.border));
    egui::Panel::top(id).exact_size(height).show_separator_line(false).frame(frame).show(ui, |ui| {
        let area = ui.max_rect();
        let top = if one { area.center().y - said / 2.0 } else { area.top() + 8.0 };
        let symbol = Rect::from_center_size(pos2(area.left() + 23.0, if one { area.center().y } else { top + SIZE * 0.6 }), vec2(18.0, 18.0));
        ui.allocate_rect(symbol, Sense::hover());
        icons::paint(ui.painter(), symbol, q.icon, th.accent);
        let words = Rect::from_min_size(pos2(area.left() + BEFORE, top), vec2(room, said));
        ui.new_child(egui::UiBuilder::new().max_rect(words).layout(Layout::top_down(Align::Min))).add(Label::new(RichText::new(text).size(SIZE).color(th.text)).wrap());
        let mut line_at = |y: f32, line: &[usize]| {
            let line_rect = Rect::from_min_max(pos2(area.left() + EDGE, y), pos2(area.right() - EDGE, y + tall));
            let mut line_ui = ui.new_child(egui::UiBuilder::new().max_rect(line_rect).layout(Layout::right_to_left(Align::Center)));
            line.iter().for_each(|k| answer(&mut line_ui, *k));
        };
        if one {
            let all: Vec<usize> = (0..q.answers.len()).collect();
            line_at(area.center().y - tall / 2.0, &all);
        } else {
            lines.iter().enumerate().for_each(|(n, line)| line_at(top + said + 6.0 + n as f32 * (tall + 6.0), line));
        }
    });
    chosen
}

/// The texts of a bar as drawn in a window of this width: what each says and
/// where.
#[cfg(test)]
pub(super) fn texts_drawn(width: f32, show: impl FnMut(&mut Ui)) -> Vec<(String, Rect)> {
    let ctx = egui::Context::default();
    let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 600.0));
    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, show);
    out.textures_delta.clear();
    let mut texts = Vec::new();
    for s in out.shapes {
        if let egui::Shape::Text(t) = s.shape {
            // (all of it inside the bar)
            let r = t.visual_bounding_rect();
            assert!(s.clip_rect.expand(0.5).contains_rect(r) && screen.contains_rect(r), "{width}: {:?} at {r:?} in {:?}", t.galley.text(), s.clip_rect);
            assert!(!t.galley.elided, "{:?}", t.galley.text());
            texts.push((t.galley.text().to_string(), r));
        }
    }
    texts
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: &str = "accounts.google.com.signin.v2.identifier.session-7f3a9c21e5.continue.to.your.account.evil.example";

    #[test]
    fn a_name_too_long_keeps_its_end() {
        let names = ["short.example".to_string(), LONG.to_string()];
        let fits = |room: usize| move |n: &[String]| n.iter().map(|s| s.chars().count()).sum::<usize>() <= room;
        assert_eq!(names_that_fit(&names, fits(500)), names);
        let cut = names_that_fit(&names, fits(60));
        assert_eq!(cut[0], "short.example");
        assert!(cut[1].starts_with('…') && cut[1].ends_with(".evil.example") && fits(60)(&cut), "{cut:?}");
        // (no more is taken out than needed)
        assert_eq!(cut.iter().map(|s| s.chars().count()).sum::<usize>(), 60);
        // no room at all: the end is still there
        assert!(names_that_fit(&names, |_| false)[1].ends_with("evil.example"));
    }

    fn drawn(width: f32, names: &[String], answers: &[(String, bool)]) -> Vec<(String, Rect)> {
        let sentence = |n: &[String]| format!("{} souhaite accéder à votre position.", n[0]);
        let th = theme(false, false);
        texts_drawn(width, |ui| {
            bar(ui, &th, "test", &Question { icon: Icon::Shield, names, sentence: &sentence, answers });
        })
    }

    #[test]
    fn the_end_of_the_sites_name_is_read_at_any_width() {
        let answers: Vec<(String, bool)> = [("Bloquer", false), ("Autoriser cette fois", false), ("Toujours autoriser", true)].map(|(l, y)| (l.to_string(), y)).to_vec();
        for name in ["exemple.fr", "accounts.evil.example", LONG] {
            for width in [320.0, 400.0, 560.0, 700.0, 1280.0] {
                let texts = drawn(width, &[name.to_string()], &answers);
                assert_eq!(texts.len(), 4, "{texts:?}");
                let end = name.rsplitn(3, '.').take(2).collect::<Vec<_>>();
                let end = format!("{}.{} souhaite accéder à votre position.", end[1], end[0]);
                let said = texts.iter().find(|t| t.0.contains(&end)).unwrap_or_else(|| panic!("{width}: {texts:?}"));
                // it begins at the left, as written (not spread out)
                assert!((said.1.left() - BEFORE).abs() < 3.0, "{width}: {texts:?}");
                // no answer lies over it
                assert!(texts.iter().filter(|t| t.0 != said.0).all(|t| !t.1.intersects(said.1)), "{width}: {texts:?}");
            }
        }
        // a wide window: one line, the name whole
        assert!(drawn(1280.0, &["exemple.fr".to_string()], &answers).iter().all(|t| t.1.bottom() < 40.0));
        assert!(drawn(1280.0, &[LONG.to_string()], &answers).iter().any(|t| t.0.contains(LONG)));
    }
}
