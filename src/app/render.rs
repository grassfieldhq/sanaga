//! Draws a web page. Only the blocks near the visible part are laid out each
//! frame, so even very long pages stay smooth.

use super::chrome::site_badge;
use super::*;
use crate::html::{Block, FieldKind, Span};
use crate::icons::{self, Icon};
use eframe::egui::{Align, Align2, Color32, CursorIcon, Label, Layout, Margin, Response, RichText, ScrollArea, Sense, TextEdit, UiBuilder};

const CONTENT_MAX_W: f32 = 820.0;
const READER_W: f32 = 680.0;

/// Reader colours: white, sepia or night, like Safari's Reader.
fn reader_theme(base: &Theme, which: u8) -> Theme {
    let c = Color32::from_rgb;
    let mut t = *base;
    let (page, text, sub, link, visited, card, border) = match which {
        1 => (c(0xF8, 0xF1, 0xE3), c(0x4B, 0x3A, 0x26), c(0x8A, 0x75, 0x56), c(0x9C, 0x5B, 0x1E), c(0x7A, 0x4A, 0x1E), c(0xEF, 0xE5, 0xD0), c(0xE2, 0xD5, 0xBA)),
        2 => (c(0x1E, 0x1E, 0x20), c(0xDA, 0xDA, 0xDD), c(0x98, 0x98, 0x9F), c(0x6F, 0xB0, 0xFF), c(0xC4, 0x9B, 0xFF), c(0x2C, 0x2C, 0x2F), c(0x3A, 0x3A, 0x3D)),
        _ => (c(0xFF, 0xFF, 0xFF), c(0x1D, 0x1D, 0x1F), c(0x6E, 0x6E, 0x73), c(0x00, 0x66, 0xCC), c(0x7D, 0x3C, 0xB5), c(0xF2, 0xF2, 0xF5), c(0xE0, 0xE0, 0xE5)),
    };
    t.page = page;
    t.text = text;
    t.sub = sub;
    t.link = link;
    t.visited = visited;
    t.card = card;
    t.code_bg = card;
    t.border = border;
    t
}

struct RenderCtx<'a> {
    th: &'a Theme,
    base: f32,
    images_on: bool,
    images: &'a mut HashMap<String, ImgSlot>,
    forced: &'a mut HashSet<String>,
    visited: &'a HashSet<String>,
    actions: &'a mut Vec<Action>,
    hover: &'a mut Option<String>,
    find: &'a str,
    frame: u64,
    doc: &'a Document,
    private: bool,
    /// Reader mode: serif text.
    serif: bool,
}

impl Sanaga {
    pub(super) fn page_area(&mut self, ui: &mut Ui, th: &Theme) {
        let a = self.active;
        // (followed every frame, so that it starts from nothing each time the overview opens)
        self.overview_rise = ui.ctx().animate_bool_with_time(egui::Id::new("overview-rise"), self.overview_open, if ui.style().animation_time == 0.0 { 0.0 } else { 0.18 });
        if self.overview_open {
            self.hover_url = None;
            self.tab_overview(ui, th);
            return;
        }
        // Where Tab starts in one of Sanaga's own pages (see `frame_body`):
        // an unseen stop just before the page's first control.
        if matches!(self.tabs[a].view, View::Internal(_)) {
            let start = ui.interact(Rect::from_min_size(ui.max_rect().min, vec2(1.0, 1.0)), egui::Id::new("page-start"), Sense::focusable_noninteractive());
            // (for a screen reader it has a name: it was a stop of the
            // keyboard with nothing said)
            let title = self.tabs[a].title();
            start.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &title));
        }
        if let View::Internal(Internal::Onboarding) = self.tabs[a].view {
            self.page_onboarding(ui, th);
            self.hover_url = None;
            return;
        }
        if let View::Internal(Internal::Settings) = self.tabs[a].view {
            // Settings has its own sidebar and scrolling (macOS System Settings)
            self.page_settings(ui, th);
            self.hover_url = None;
            return;
        }
        if let View::Internal(i) = self.tabs[a].view {
            let tab_id = self.tabs[a].id;
            ScrollArea::vertical().id_salt(("internal", tab_id, i as u8)).auto_shrink(false).show(ui, |ui| match i {
                Internal::NewTab => self.page_newtab(ui, th),
                Internal::History => self.page_history(ui, th),
                Internal::Bookmarks => self.page_bookmarks(ui, th),
                Internal::Downloads => self.page_downloads(ui, th),
                Internal::Settings => self.page_settings(ui, th),
                Internal::About => self.page_about(ui, th),
                Internal::Activity => self.page_activity(ui, th),
                Internal::Crashes => self.page_crashes(ui, th),
                Internal::Passwords => self.page_passwords(ui, th),
                Internal::Extensions => self.page_extensions(ui, th),
                Internal::Profiles => self.page_profiles(ui, th),
                Internal::Protected => self.page_protected(ui, th),
                Internal::ClearData => self.page_clear_data(ui, th),
                Internal::Sites => self.page_sites(ui, th),
                Internal::Import => self.page_import(ui, th),
                Internal::CreateExtension => self.page_create_extension(ui, th),
                Internal::Skills => self.page_skills(ui, th),
                Internal::Tools => self.page_mcp(ui, th),
                Internal::Notes => self.page_notes(ui, th),
                Internal::Onboarding => self.page_onboarding(ui, th),
            });
            self.hover_url = None;
            return;
        }
        match &self.tabs[a].view {
            View::Loading => {
                self.hover_url = None;
                ui.centered_and_justified(|ui| {
                    ui.add(egui::Spinner::new().size(28.0).color(th.accent));
                });
            }
            View::Error(msg) => {
                self.hover_url = None;
                let msg = msg.clone();
                self.page_error(ui, th, &msg);
            }
            View::Doc(doc) => {
                let doc = doc.clone();
                self.render_doc(ui, th, &doc);
            }
            View::Web => {
                // WebKit draws the page itself on top of this area.
                self.hover_url = None;
                let area = ui.max_rect();
                let device = self.device_viewport(area);
                if device.is_some() {
                    self.paint_scene_background(ui.painter(), area);
                }
                // split view: the bar over the two pages (the one in use in
                // the accent colour) and the line between them
                if let Some((left, right, left_active)) = self.split_shown {
                    let p = ui.painter();
                    for (half, on) in [(left, left_active), (right, !left_active)] {
                        p.rect_filled(Rect::from_min_max(pos2(half.left(), area.top()), pos2(half.right(), half.top() + 1.0)), 0.0, if on { th.accent } else { th.border });
                    }
                    p.rect_filled(Rect::from_min_max(pos2(left.right(), area.top()), pos2(right.left(), area.bottom())), 0.0, th.border);
                }
                if let Some((id, tex)) = &self.freeze {
                    if *id == self.tabs[a].id {
                        // (in a split view, the half of the tab in use)
                        let r = match (device, self.split_shown) {
                            (Some(d), _) => d.translate(vec2(0.0, -1.0)),
                            (None, Some((left, right, left_active))) => {
                                if left_active {
                                    left
                                } else {
                                    right
                                }
                            }
                            (None, None) => area,
                        };
                        // the picture keeps its real size (the docked inspector, if
                        // open, is not in it: it is not stretched over it)
                        let size = tex.size_vec2() / ui.ctx().pixels_per_point();
                        let pic = Rect::from_min_size(pos2(r.left(), r.top() + 1.0), size);
                        egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), size)).paint_at(&ui.new_child(egui::UiBuilder::new().max_rect(r)), pic);
                    }
                }
                // the drawn device over it (its screen is see-through)
                if device.is_some() {
                    self.paint_device_frame(ui, area, th);
                    // the studio's controls: tool bar, name bar, device list
                    self.device_scene(ui, area);
                }
                if self.tabs[a].loading && self.tabs[a].web.is_none() {
                    ui.centered_and_justified(|ui| {
                        ui.add(egui::Spinner::new().size(28.0).color(th.accent));
                    });
                }
            }
            View::Internal(_) => {}
        }
    }

    fn render_doc(&mut self, ui: &mut Ui, th: &Theme, doc: &Arc<Document>) {
        let a = self.active;
        let reader = self.tabs[a].reader;
        let reader_size = self.store.settings.reader_size;
        let reader_which = self.store.settings.reader_theme;
        let rth = reader_theme(th, reader_which);
        let th = if reader { &rth } else { th };
        if reader {
            ui.painter().rect_filled(ui.max_rect(), 0.0, th.page);
        }
        let images_on = self.store.settings.images;
        let find_q = if self.find_open { self.find_query.to_lowercase() } else { String::new() };
        let current_hit = if self.find_open { self.find_hits.get(self.find_pos).copied() } else { None };
        let frame_no = self.frame;
        let mut actions: Vec<Action> = Vec::new();
        let mut hover: Option<String> = None;
        let private;
        {
            let Sanaga { tabs, images, forced_images, visited, .. } = self;
            let tab = &mut tabs[a];
            private = tab.private;
            let full_w = ui.available_width();
            let max_w = if reader { READER_W * (reader_size / 19.0).max(1.0) } else { CONTENT_MAX_W };
            let content_w = (full_w - 64.0).min(max_w * tab.zoom.max(1.0)).max(200.0);
            let x0 = ((full_w - content_w) / 2.0).max(16.0);
            let base = if reader { reader_size * tab.zoom } else { 15.5 * tab.zoom };
            let key = (content_w as u32, (base * 10.0) as u32 + if reader { 1 } else { 0 });
            let top_pad = if reader {
                150.0
            } else if doc.trimmed {
                70.0
            } else {
                24.0
            };
            if tab.heights.len() != doc.blocks.len() || tab.layout_key != key {
                tab.heights = doc.blocks.iter().map(|b| estimate_height(b, content_w, base)).collect();
                tab.layout_key = key;
                tab.reader_skip = if reader { reader_skip(doc) } else { Vec::new() };
                for (h, skip) in tab.heights.iter_mut().zip(&tab.reader_skip) {
                    if *skip {
                        *h = 0.0;
                    }
                }
            }
            // Jump to a block (anchor / find result), repeated a few frames while heights settle.
            if let Some((b, left)) = tab.target_block {
                let y: f32 = tab.heights.iter().take(b).sum::<f32>() + top_pad;
                tab.scroll_to = Some((y - 60.0).max(0.0));
                tab.target_block = if left > 1 { Some((b, left - 1)) } else { None };
                ui.ctx().request_repaint();
            }
            let mut sa = ScrollArea::vertical().id_salt(("doc", tab.id, tab.nav)).auto_shrink(false);
            if let Some(y) = tab.scroll_to.take() {
                sa = sa.vertical_scroll_offset(y);
            }
            let heights = &mut tab.heights;
            let forms = &mut tab.forms;
            let skip = &tab.reader_skip;
            let out = sa.show_viewport(ui, |ui, viewport| {
                let origin = ui.max_rect().min;
                let mut y = top_pad;
                if reader {
                    y = reader_header(ui, th, doc, origin, x0, content_w, base, reader_which, &mut actions);
                }
                if doc.trimmed && !reader {
                    let r = Rect::from_min_size(pos2(origin.x + x0, origin.y + 14.0), vec2(content_w, 36.0));
                    let mut child = ui.new_child(UiBuilder::new().max_rect(r).layout(Layout::left_to_right(Align::Center)).id_salt("trim-banner"));
                    Frame::new().fill(th.card).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 6)).show(&mut child, |ui| {
                        ui.set_width(content_w - 24.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr("Vue allégée : seul le contenu principal de la page est affiché.")).size(13.0).color(th.sub));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if ui.link(RichText::new(tr("Afficher toute la page")).size(13.0)).clicked() {
                                    actions.push(Action::ShowFullPage);
                                }
                            });
                        });
                    });
                }
                let mut rc =
                    RenderCtx { th, base, images_on, images, forced: forced_images, visited, actions: &mut actions, hover: &mut hover, find: &find_q, frame: frame_no, doc, private, serif: reader };
                for i in 0..doc.blocks.len() {
                    if skip.get(i).copied().unwrap_or(false) {
                        continue;
                    }
                    let h = heights[i];
                    if y + h >= viewport.min.y - 300.0 && y <= viewport.max.y + 300.0 {
                        let rect = Rect::from_min_size(pos2(origin.x + x0, origin.y + y), vec2(content_w, h.max(1.0)));
                        let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Min)).id_salt(("blk", i)));
                        if current_hit == Some(i) {
                            child.painter().rect_filled(Rect::from_min_size(pos2(rect.left() - 12.0, rect.top()), vec2(4.0, h)), 2.0, th.accent);
                        }
                        render_block(&mut child, &doc.blocks[i], i, forms, content_w, &mut rc);
                        let real = child.min_rect().height() + block_gap(&doc.blocks[i], base);
                        heights[i] = real;
                        y += real;
                    } else {
                        y += h;
                    }
                }
                if doc.blocks.is_empty() {
                    let r = Rect::from_min_size(pos2(origin.x + x0, origin.y + y), vec2(content_w, 60.0));
                    ui.painter().text(r.left_top(), Align2::LEFT_TOP, tr("Cette page n’a pas de contenu lisible sans JavaScript."), FontId::proportional(base), th.sub);
                    y += 60.0;
                }
                ui.set_min_size(vec2(full_w, y + 60.0));
            });
            tab.scroll_y = out.state.clamped_offset().y;
        }
        self.hover_url = hover;
        for act in actions {
            match act {
                Action::Navigate(u) => self.navigate(a, u, None, true),
                Action::OpenTab { url, private, focus } => {
                    if focus {
                        self.open_tab(&url, private);
                    } else {
                        self.open_background(&url, private);
                    }
                }
                Action::Submit { form, button } => self.submit(a, form, button),
                Action::LoadImage(u) => self.request_image(u, private),
                Action::ReaderSize(d) => {
                    let s = &mut self.store.settings;
                    s.reader_size = (s.reader_size + d).clamp(14.0, 30.0);
                    self.store.save_settings();
                }
                Action::ReaderTheme(t) => {
                    self.store.settings.reader_theme = t;
                    self.store.save_settings();
                }
                Action::ExitReader => self.toggle_reader(a),
                Action::ShowFullPage => {
                    self.tabs[a].full = true;
                    self.reload(a);
                }
            }
        }
    }
}

/// Reader controls (text size, theme, quit) and the article title.
/// Returns where the article text starts.
#[allow(clippy::too_many_arguments)]
fn reader_header(ui: &mut Ui, th: &Theme, doc: &Document, origin: egui::Pos2, x0: f32, w: f32, base: f32, which: u8, actions: &mut Vec<Action>) -> f32 {
    let row = Rect::from_min_size(pos2(origin.x + x0, origin.y + 14.0), vec2(w, 32.0));
    let cy = row.center().y;
    icons::paint(ui.painter(), Rect::from_center_size(pos2(row.left() + 9.0, cy), vec2(16.0, 16.0)), Icon::Reader, th.sub);
    ui.painter().text(pos2(row.left() + 24.0, cy), Align2::LEFT_CENTER, tr("Lecteur"), FontId::new(13.0, bold()), th.sub);
    let mut rx = row.right();
    // quit
    let qg = ui.painter().layout_no_wrap(tr("Quitter le Lecteur").into(), FontId::proportional(13.0), th.text);
    let qr = Rect::from_min_max(pos2(rx - qg.size().x - 22.0, cy - 14.0), pos2(rx, cy + 14.0));
    let qresp = ui.interact(qr, egui::Id::new("reader-quit"), Sense::click());
    ui.painter().rect_filled(qr, CornerRadius::same(8), if qresp.hovered() { th.border } else { th.card });
    ui.painter().galley(pos2(qr.left() + 11.0, cy - qg.size().y / 2.0), qg, th.text);
    if qresp.tip(tr("Revenir à la page normale (Ctrl+Maj+R)")).clicked() {
        actions.push(Action::ExitReader);
    }
    rx = qr.left() - 14.0;
    // themes: white, sepia, night
    let swatches = [(2u8, Color32::from_rgb(0x1E, 0x1E, 0x20), tr("Nuit")), (1, Color32::from_rgb(0xF8, 0xF1, 0xE3), tr("Sépia")), (0, Color32::WHITE, tr("Blanc"))];
    for (t, col, name) in swatches {
        let c = pos2(rx - 11.0, cy);
        let resp = ui.interact(Rect::from_center_size(c, vec2(24.0, 24.0)), egui::Id::new(("reader-theme", t)), Sense::click());
        ui.painter().circle_filled(c, 10.0, col);
        let ring = if which == t { Stroke::new(2.0, th.accent) } else { Stroke::new(1.0, th.border) };
        ui.painter().circle_stroke(c, if which == t { 12.0 } else { 10.0 }, ring);
        if resp.tip(tf("Thème {}", &[&name])).clicked() {
            actions.push(Action::ReaderTheme(t));
        }
        rx -= 30.0;
    }
    rx -= 8.0;
    // text size
    for (delta, size, tip) in [(1.0, 17.0, tr("Texte plus grand")), (-1.0, 12.0, tr("Texte plus petit"))] {
        let r = Rect::from_min_max(pos2(rx - 30.0, cy - 14.0), pos2(rx, cy + 14.0));
        let resp = ui.interact(r, egui::Id::new(("reader-size", size as i32)), Sense::click());
        ui.painter().rect_filled(r, CornerRadius::same(8), if resp.hovered() { th.border } else { th.card });
        ui.painter().text(r.center(), Align2::CENTER_CENTER, "A", FontId::new(size, FontFamily::Name("serif".into())), th.text);
        if resp.tip(tip).clicked() {
            actions.push(Action::ReaderSize(delta));
        }
        rx -= 34.0;
    }
    // title and site
    let title_rect = Rect::from_min_size(pos2(origin.x + x0, row.bottom() + 26.0), vec2(w, 600.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(title_rect).layout(Layout::top_down(Align::Min)).id_salt("reader-title"));
    let title = if doc.title.is_empty() { page_name(&doc.url) } else { reader_title(&doc.title) };
    if crate::bidi::has_rtl(&title) {
        wrapped_bidi(&mut child, &title, FontId::new(base * 1.6, FontFamily::Name("serif-bold".into())), th.text);
    } else {
        child.add(Label::new(RichText::new(title).family(FontFamily::Name("serif-bold".into())).size(base * 1.6).color(th.text)).wrap());
    }
    child.add_space(6.0);
    child.label(RichText::new(site_label(&doc.url)).size(base * 0.72).color(th.sub));
    let bottom = child.min_rect().bottom() + 14.0;
    ui.painter().line_segment([pos2(origin.x + x0, bottom), pos2(origin.x + x0 + w, bottom)], Stroke::new(1.0, th.border));
    bottom - origin.y + 24.0
}

/// What the Reader leaves out, like Safari's: form controls, menus made of
/// short links, and everything before the article really starts.
fn reader_skip(doc: &Document) -> Vec<bool> {
    let text_of = |b: &Block| -> Option<(String, bool)> {
        let spans = match b {
            Block::Para(s) | Block::Quote(s) | Block::ListItem { spans: s, .. } | Block::Heading(_, s) => s,
            _ => return None,
        };
        let all_links = spans.iter().all(|s| s.link.is_some() || s.text.trim().chars().all(|c| !c.is_alphanumeric()));
        Some((Document::plain_text(spans), all_links))
    };
    // the article starts at the first real paragraph
    let start = doc.blocks.iter().position(|b| matches!(b, Block::Para(_)) && text_of(b).map(|(t, links)| t.chars().count() >= 80 && !links).unwrap_or(false)).unwrap_or(0);
    let mut lead_image = false;
    doc.blocks
        .iter()
        .enumerate()
        .map(|(i, b)| {
            if matches!(b, Block::Input { .. } | Block::Button { .. }) {
                return true;
            }
            if i < start {
                // keep one lead picture from before the article, nothing else
                if let Block::Image { width, .. } = b {
                    if !lead_image && width.map(|w| w >= 150.0).unwrap_or(true) {
                        lead_image = true;
                        return false;
                    }
                }
                return true;
            }
            match text_of(b) {
                Some((t, true)) => t.chars().count() < 60, // a menu entry
                _ => false,
            }
        })
        .collect()
}

/// "Sanaga — Wikipédia" → "Sanaga": the site name is shown on its own line.
fn reader_title(title: &str) -> String {
    for sep in [" — ", " – ", " | ", " - ", " · "] {
        if let Some((head, _)) = title.rsplit_once(sep) {
            if head.chars().count() >= 4 {
                return head.trim().to_string();
            }
        }
    }
    title.trim().to_string()
}

fn block_gap(b: &Block, base: f32) -> f32 {
    match b {
        Block::ListItem { .. } => base * 0.3,
        Block::Heading(..) => base * 0.5,
        _ => base * 0.75,
    }
}

fn estimate_height(b: &Block, w: f32, base: f32) -> f32 {
    block_gap(b, base) + estimate_body(b, w, base)
}

fn estimate_body(b: &Block, w: f32, base: f32) -> f32 {
    let lines = |chars: usize, size: f32| -> f32 {
        let per_line = (w / (size * 0.5)).max(8.0);
        (chars as f32 / per_line).ceil().max(1.0) * size * 1.4
    };
    match b {
        Block::Heading(l, s) => lines(Document::plain_text(s).chars().count(), heading_size(*l, base)) + 8.0,
        Block::Para(s) | Block::Quote(s) | Block::ListItem { spans: s, .. } => lines(Document::plain_text(s).chars().count(), base),
        Block::Pre(t) => t.lines().count().max(1) as f32 * base * 1.3 + 20.0,
        Block::Rule => 12.0,
        Block::Image { width, .. } => width.map(|x| (x * 0.6).min(260.0)).unwrap_or(140.0),
        Block::Input { .. } | Block::Button { .. } => 32.0,
    }
}

fn heading_size(level: u8, base: f32) -> f32 {
    base * match level {
        1 => 1.9,
        2 => 1.5,
        3 => 1.25,
        4 => 1.1,
        _ => 1.0,
    }
}

pub(super) fn split_find<'t>(text: &'t str, q: &str) -> Vec<(&'t str, bool)> {
    if q.is_empty() {
        return vec![(text, false)];
    }
    // The text in small letters, and for each of its bytes where the letter
    // it comes from starts in `text`: a small letter does not always take
    // as many bytes as its capital (İ, ẞ, the Kelvin sign), so a place
    // found in one is not the same place in the other.
    let mut lower = String::with_capacity(text.len());
    let mut from: Vec<usize> = Vec::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        for small in c.to_lowercase() {
            lower.push(small);
            from.extend(std::iter::repeat_n(i, small.len_utf8()));
        }
    }
    let letter_end = |start: usize| start + text[start..].chars().next().map_or(0, |c| c.len_utf8());
    let mut out = Vec::new();
    let (mut pos, mut done) = (0, 0); // where the search is in `lower`, what is already given of `text`
    while let Some(i) = lower[pos..].find(q) {
        let (s, e) = (pos + i, pos + i + q.len());
        pos = e;
        // whole letters of `text`: from the one the find starts in to the
        // end of the one it ends in
        let (start, end) = (from[s], letter_end(from[e - 1]));
        if start < done {
            continue; // (inside the letter just shown)
        }
        if start > done {
            out.push((&text[done..start], false));
        }
        out.push((&text[start..end], true));
        done = end;
    }
    if done < text.len() {
        out.push((&text[done..], false));
    }
    out
}

/// A text of one font with right-to-left words in it, on as many lines as
/// it needs: lines filled in reading order, each drawn in the order it is
/// seen, set against the right when the text is read from right to left.
fn wrapped_bidi(ui: &mut Ui, text: &str, font: FontId, color: Color32) {
    let room = ui.available_width();
    let width = |t: &str| ui.painter().layout_no_wrap(crate::bidi::visual(t).into_owned(), font.clone(), color).size().x;
    let mut lines: Vec<String> = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let longer = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && width(&longer) > room {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = longer;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    let (_, rtl) = crate::bidi::seen(text);
    for line in lines {
        let g = ui.painter().layout_no_wrap(crate::bidi::visual(&line).into_owned(), font.clone(), color);
        let (row, _) = ui.allocate_exact_size(vec2(room, g.size().y), Sense::hover());
        let x = if rtl { row.right() - g.size().x } else { row.left() };
        ui.painter().galley(pos2(x, row.top()), g, color);
    }
}

/// How one span of a paragraph is written: its font, and the colour behind it.
fn span_font(span: &Span, size: f32, rc: &RenderCtx) -> FontId {
    if span.code {
        FontId::new(size * 0.9, FontFamily::Monospace)
    } else if span.bold {
        FontId::new(size, if rc.serif { FontFamily::Name("serif-bold".into()) } else { bold() })
    } else if span.italic {
        FontId::new(size, FontFamily::Name(if rc.serif { "serif-italic" } else { "italic" }.into()))
    } else if rc.serif {
        FontId::new(size, FontFamily::Name("serif".into()))
    } else {
        FontId::proportional(size)
    }
}

/// One piece of a line of a right-to-left paragraph, as it is drawn: its
/// text (as the text engine wants it, see bidi.rs), the span it comes from,
/// and whether the search found it.
#[derive(Clone)]
struct BidiPiece {
    text: String,
    span: usize,
    found: bool,
}

/// The lines of a paragraph with right-to-left text in it, each as its
/// pieces from left to right; and whether the paragraph is set against the
/// right. Lines are filled in the order the text is read (words are
/// measured in the order they are written), then each line is put in the
/// order it is seen.
fn bidi_lines(ui: &Ui, spans: &[Span], size: f32, room: f32, rc: &RenderCtx) -> (Vec<Vec<BidiPiece>>, bool) {
    // the paragraph as one text; for each of its parts, the span it comes
    // from and whether the search found it
    let mut text = String::new();
    let mut parts: Vec<(usize, usize, bool)> = Vec::new(); // (start byte, span, found)
    for (k, span) in spans.iter().enumerate() {
        for (seg, found) in split_find(&span.text, rc.find) {
            parts.push((text.len(), k, found));
            text.push_str(seg);
        }
    }
    let part_at = |byte: usize| parts[parts.partition_point(|p| p.0 <= byte).saturating_sub(1)];
    let width = |from: usize, to: usize| -> f32 {
        // (a word may be written in two ways: each part in its own font)
        let mut w = 0.0;
        let mut at = from;
        while at < to {
            let (_, k, _) = part_at(at);
            let next = parts.iter().map(|p| p.0).find(|s| *s > at).unwrap_or(text.len()).min(to);
            w += ui.painter().layout_no_wrap(crate::bidi::visual(&text[at..next]).into_owned(), span_font(&spans[k], size, rc), Color32::WHITE).size().x;
            at = next;
        }
        w
    };
    // words, each with the spaces after it; lines filled in reading order
    let mut lines: Vec<(usize, usize)> = Vec::new();
    let (mut line_start, mut line_w, mut word_start) = (0usize, 0.0f32, 0usize);
    let mut ends: Vec<usize> = Vec::new();
    let mut in_space = false;
    for (i, c) in text.char_indices() {
        if in_space && !c.is_whitespace() {
            ends.push(i);
        }
        in_space = c.is_whitespace();
    }
    ends.push(text.len());
    for end in ends {
        let w = width(word_start, end);
        if line_w > 0.0 && line_w + width(word_start, text[..end].trim_end().len().max(word_start)) > room {
            lines.push((line_start, word_start));
            line_start = word_start;
            line_w = 0.0;
        }
        line_w += w;
        word_start = end;
    }
    if line_start < text.len() {
        lines.push((line_start, text.len()));
    }
    let (_, rtl) = crate::bidi::seen(&text);
    let made = lines
        .into_iter()
        .map(|(from, to)| {
            let line = text[from..to].trim_end();
            let (chars, _) = crate::bidi::seen(line);
            // consecutive characters, as seen, of the same part: one piece
            let mut pieces: Vec<BidiPiece> = Vec::new();
            let mut k = 0;
            while k < chars.len() {
                let (_, span, found) = part_at(from + chars[k].1);
                let mut end = k + 1;
                while end < chars.len() && {
                    let (_, s2, f2) = part_at(from + chars[end].1);
                    s2 == span && f2 == found
                } {
                    end += 1;
                }
                pieces.push(BidiPiece { text: crate::bidi::piece(chars[k..end].iter().map(|(c, _)| *c)), span, found });
                k = end;
            }
            pieces
        })
        .collect();
    (made, rtl)
}

/// A paragraph with right-to-left text in it (Arabic, Hebrew): its lines
/// are made here — the widgets' own wrapping puts the pieces one after the
/// other from the left, in the order they are written — and set against
/// the right when the paragraph is read from right to left.
fn render_spans_bidi(ui: &mut Ui, spans: &[Span], size: f32, color: Color32, rc: &mut RenderCtx) {
    use std::hash::{Hash, Hasher};
    thread_local! {
        /// (kept from one frame to the next: a paragraph is drawn at every frame, laid out once)
        static KEPT: std::cell::RefCell<HashMap<u64, std::rc::Rc<(Vec<Vec<BidiPiece>>, bool)>>> = std::cell::RefCell::new(HashMap::new());
    }
    let room = ui.available_width();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for s in spans {
        (&s.text, s.bold, s.italic, s.code).hash(&mut h);
    }
    (size.to_bits(), room.round() as i32, rc.find, rc.serif, ui.ctx().pixels_per_point().to_bits()).hash(&mut h);
    let key = h.finish();
    let lines = match KEPT.with(|k| k.borrow().get(&key).cloned()) {
        Some(l) => l,
        None => {
            let made = std::rc::Rc::new(bidi_lines(ui, spans, size, room, rc));
            KEPT.with(|k| {
                let mut k = k.borrow_mut();
                if k.len() >= 512 {
                    k.clear();
                }
                k.insert(key, made.clone());
            });
            made
        }
    };
    let (lines, rtl) = (&lines.0, lines.1);
    let gap = size * 0.32;
    for (n, line) in lines.iter().enumerate() {
        let galleys: Vec<_> = line
            .iter()
            .map(|p| {
                let span = &spans[p.span];
                let link = span.link.and_then(|l| rc.doc.links.get(l as usize));
                let col = match link {
                    _ if p.found => Color32::BLACK,
                    Some(u) if rc.visited.contains(u) => rc.th.visited,
                    Some(_) => rc.th.link,
                    None => color,
                };
                ui.painter().layout_no_wrap(p.text.clone(), span_font(span, size, rc), col)
            })
            .collect();
        let w: f32 = galleys.iter().map(|g| g.size().x).sum();
        let h = galleys.iter().map(|g| g.size().y).fold(size * 1.2, f32::max);
        let (row, _) = ui.allocate_exact_size(vec2(room, h + if n + 1 < lines.len() { gap } else { 0.0 }), Sense::hover());
        let mut x = if rtl { row.right() - w } else { row.left() };
        for (p, g) in line.iter().zip(galleys) {
            let span = &spans[p.span];
            let r = Rect::from_min_size(pos2(x, row.top() + (h - g.size().y) / 2.0), g.size());
            if p.found {
                ui.painter().rect_filled(r, 0.0, rc.th.highlight);
            } else if span.code {
                ui.painter().rect_filled(r, 0.0, rc.th.code_bg);
            }
            x += g.size().x;
            ui.painter().galley(r.min, g, color);
            if let Some(u) = span.link.and_then(|l| rc.doc.links.get(l as usize)).cloned() {
                let resp = ui.interact(r, ui.id().with(("bidi-link", key, n, p.span, r.left() as i32)), Sense::click());
                link_behaviour(ui, &resp, &u, rc);
            }
        }
    }
}

fn render_spans(ui: &mut Ui, spans: &[Span], size: f32, color: Color32, rc: &mut RenderCtx) {
    if spans.iter().any(|s| crate::bidi::has_rtl(&s.text)) {
        return render_spans_bidi(ui, spans, size, color, rc);
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, size * 0.32);
        for span in spans {
            let link_url = span.link.and_then(|l| rc.doc.links.get(l as usize)).cloned();
            for (seg, hl) in split_find(&span.text, rc.find) {
                let mut rt = RichText::new(seg).size(if span.code { size * 0.9 } else { size });
                rt = if span.code {
                    rt.family(FontFamily::Monospace).background_color(rc.th.code_bg)
                } else if span.bold {
                    rt.family(if rc.serif { FontFamily::Name("serif-bold".into()) } else { bold() })
                } else if span.italic {
                    rt.family(FontFamily::Name(if rc.serif { "serif-italic" } else { "italic" }.into()))
                } else if rc.serif {
                    rt.family(FontFamily::Name("serif".into()))
                } else {
                    rt
                };
                let col = match &link_url {
                    Some(u) if rc.visited.contains(u) => rc.th.visited,
                    Some(_) => rc.th.link,
                    None => color,
                };
                rt = rt.color(col);
                if hl {
                    rt = rt.background_color(rc.th.highlight).color(Color32::BLACK);
                }
                match &link_url {
                    Some(u) => {
                        let resp = ui.add(Label::new(rt).sense(Sense::click()));
                        link_behaviour(ui, &resp, u, rc);
                    }
                    None => {
                        ui.add(Label::new(rt));
                    }
                }
            }
        }
    });
}

fn link_behaviour(ui: &Ui, resp: &Response, url: &str, rc: &mut RenderCtx) {
    if resp.hovered() {
        *rc.hover = Some(url.to_string());
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let cmd = ui.input(|i| i.modifiers.command);
    if resp.middle_clicked() || (resp.clicked() && cmd) {
        rc.actions.push(Action::OpenTab { url: url.to_string(), private: rc.private, focus: false });
    } else if resp.clicked() {
        rc.actions.push(Action::Navigate(url.to_string()));
    }
    let private = rc.private;
    let mut act: Option<Action> = None;
    resp.menu_on_press(|ui| {
        use super::chrome::menu_item;
        if menu_item(ui, Icon::Plus, tr("Ouvrir dans un nouvel onglet")) {
            act = Some(Action::OpenTab { url: url.to_string(), private, focus: false });
        }
        if menu_item(ui, Icon::Private, tr("Ouvrir dans un onglet privé")) {
            act = Some(Action::OpenTab { url: url.to_string(), private: true, focus: true });
        }
        if menu_item(ui, Icon::Copy, tr("Copier l’adresse du lien")) {
            ui.ctx().copy_text(url.to_string());
        }
    });
    if let Some(a) = act {
        rc.actions.push(a);
    }
}

fn render_block(ui: &mut Ui, b: &Block, idx: usize, forms: &mut [crate::html::Form], w: f32, rc: &mut RenderCtx) {
    let th = rc.th;
    let base = rc.base;
    match b {
        Block::Heading(l, spans) => {
            if *l <= 2 {
                ui.add_space(base * 0.4);
            }
            let spans: Vec<Span> = spans.iter().map(|s| Span { bold: true, ..s.clone() }).collect();
            render_spans(ui, &spans, heading_size(*l, base), th.text, rc);
            if *l <= 2 {
                let left = ui.min_rect().left();
                let (sep, _) = ui.allocate_exact_size(vec2(w, 6.0), Sense::hover());
                ui.painter().line_segment([pos2(left, sep.center().y), pos2(left + w, sep.center().y)], Stroke::new(1.0, th.border));
            }
        }
        Block::Para(spans) => render_spans(ui, spans, base, th.text, rc),
        Block::Quote(spans) => {
            Frame::new().inner_margin(Margin { left: 14, right: 0, top: 2, bottom: 2 }).show(ui, |ui| {
                render_spans(ui, spans, base, th.sub, rc);
            });
            let r = ui.min_rect();
            ui.painter().rect_filled(Rect::from_min_max(r.left_top(), pos2(r.left() + 3.0, r.bottom())), 1.5, th.accent.gamma_multiply(0.6));
        }
        Block::ListItem { depth, marker, spans } => {
            let indent = 8.0 + (*depth as f32 - 1.0) * 22.0;
            ui.horizontal_top(|ui| {
                ui.add_space(indent);
                let (r, _) = ui.allocate_exact_size(vec2(22.0, base * 1.45), Sense::hover());
                if !marker.is_empty() {
                    ui.painter().text(pos2(r.right() - 6.0, r.center().y + 1.5), Align2::RIGHT_CENTER, marker, FontId::proportional(base), th.sub);
                }
                ui.vertical(|ui| {
                    ui.set_width(w - indent - 26.0);
                    render_spans(ui, spans, base, th.text, rc);
                });
            });
        }
        Block::Pre(text) => {
            let hl = !rc.find.is_empty() && text.to_lowercase().contains(rc.find);
            let fill = if hl { th.highlight.gamma_multiply(0.4) } else { th.code_bg };
            Frame::new().fill(fill).corner_radius(CornerRadius::same(8)).inner_margin(Margin::same(10)).show(ui, |ui| {
                ui.set_width(w - 20.0);
                ScrollArea::horizontal().id_salt(("pre", idx)).show(ui, |ui| {
                    ui.add(Label::new(RichText::new(text).family(FontFamily::Monospace).size(base * 0.85).color(th.text)).extend());
                });
            });
        }
        Block::Rule => {
            let (r, _) = ui.allocate_exact_size(vec2(w, 12.0), Sense::hover());
            ui.painter().line_segment([pos2(r.left(), r.center().y), pos2(r.right(), r.center().y)], Stroke::new(1.0, th.border));
        }
        Block::Image { src, alt, link, width } => render_image(ui, src, alt, *link, *width, w, rc),
        Block::Input { form, field } => {
            let Some(f) = forms.get_mut(*form).and_then(|f| f.fields.get_mut(*field)) else { return };
            let mut submit = false;
            match f.kind.clone() {
                FieldKind::Text | FieldKind::Password => {
                    let resp = ui.add(
                        TextEdit::singleline(&mut f.value)
                            .hint_text(f.placeholder.clone())
                            .password(f.kind == FieldKind::Password)
                            .font(FontId::proportional(base * 0.95))
                            .desired_width((w * 0.7).min(460.0)),
                    );
                    submit = resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                }
                FieldKind::TextArea => {
                    ui.add(TextEdit::multiline(&mut f.value).hint_text(f.placeholder.clone()).desired_rows(4).desired_width(w.min(600.0)));
                }
                FieldKind::Checkbox => {
                    let label = if f.placeholder.is_empty() { f.name.clone() } else { f.placeholder.clone() };
                    ui.checkbox(&mut f.checked, label);
                }
                FieldKind::Select(opts) => {
                    let sel = opts.iter().find(|o| o.0 == f.value).map(|o| o.1.clone()).unwrap_or_default();
                    egui::ComboBox::from_id_salt(("sel", *form, *field)).selected_text(sel).show_ui(ui, |ui| {
                        for (v, l) in &opts {
                            ui.selectable_value(&mut f.value, v.clone(), l);
                        }
                    });
                }
                FieldKind::Hidden => {}
            }
            if submit {
                rc.actions.push(Action::Submit { form: *form, button: None });
            }
        }
        Block::Button { form, label, name, value } => {
            let b = egui::Button::new(RichText::new(label).size(base * 0.9).color(th.on_accent)).fill(th.accent).corner_radius(CornerRadius::same(14));
            if ui.add(b).clicked() {
                rc.actions.push(Action::Submit { form: *form, button: Some((name.clone(), value.clone())) });
            }
        }
    }
}

fn render_image(ui: &mut Ui, src: &str, alt: &str, link: Option<u32>, width: Option<f32>, w: f32, rc: &mut RenderCtx) {
    let th = rc.th;
    let base = rc.base;
    let link_url = link.and_then(|l| rc.doc.links.get(l as usize)).cloned();
    if !(rc.images_on || rc.forced.contains(src)) {
        let label = if alt.is_empty() { tr("Image").to_string() } else { tf("Image : {}", &[&alt]) };
        let b = egui::Button::new(RichText::new(label).size(base * 0.85).color(th.sub)).fill(th.card).corner_radius(CornerRadius::same(6));
        if ui.add(b).tip(tr("Cliquer pour charger cette image")).clicked() {
            rc.forced.insert(src.to_string());
            rc.actions.push(Action::LoadImage(src.to_string()));
        }
        return;
    }
    let mut request = false;
    match rc.images.get_mut(src) {
        Some(ImgSlot::Ready(tex, size, last)) => {
            *last = rc.frame;
            let zoom = base / 15.5;
            let disp_w = (width.unwrap_or(size.x) * zoom).min(w);
            let disp = vec2(disp_w, disp_w * size.y / size.x.max(1.0));
            let img = egui::Image::from_texture(egui::load::SizedTexture::new(tex.id(), disp)).corner_radius(CornerRadius::same(4));
            let resp = ui.add(img.sense(if link_url.is_some() { Sense::click() } else { Sense::hover() }));
            let resp = if alt.is_empty() { resp } else { resp.tip(alt) };
            if let Some(u) = &link_url {
                link_behaviour(ui, &resp, u, rc);
            }
        }
        Some(ImgSlot::Failed) => {
            if !alt.is_empty() {
                ui.label(RichText::new(format!("[{alt}]")).size(base * 0.85).color(th.sub));
            }
        }
        other => {
            request = other.is_none();
            let pw = width.unwrap_or(w * 0.5).clamp(40.0, w);
            let (r, _) = ui.allocate_exact_size(vec2(pw, (pw * 0.5).clamp(24.0, 200.0)), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(6), th.card);
            if alt.is_empty() {
                site_badge(ui.painter(), r.center(), 6.0, "sanaga://", "");
            } else {
                ui.painter().with_clip_rect(r).text(r.center(), Align2::CENTER_CENTER, alt, FontId::proportional(12.0), th.sub);
            }
        }
    }
    if request {
        rc.actions.push(Action::LoadImage(src.to_string()));
    }
}
