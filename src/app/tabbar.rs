//! The tab bar, as in macOS 27 (Safari's and the Finder's): a rounded track
//! holding equal-width tabs, the tab shown as a lighter pill inside it, the
//! title centred, the close button on the left of a hovered tab, and a round
//! plus button after the track. Pinned tabs are small icon pills at the start. A tab of
//! a group carries the group's colour in a small dot. Tabs drag to reorder and
//! have a right-click menu; very many tabs scroll with the wheel.

use super::chrome::focus_ring;
use super::chrome::site_badge;
use super::toolbar::{click_area, named_tab, spinner, window_drag};
use super::*;
use crate::icons::{self, Icon};
use eframe::egui::{Align2, Color32, Sense};

/// Height of the track and of the + button (macOS 27: 28).
const TRACK_H: f32 = 28.0;
/// The pill sits 2 inside the track.
const PILL_INSET: f32 = 2.0;
/// Width of a pinned tab.
const PIN_W: f32 = 40.0;
/// Tabs never get narrower than this (their title stays readable): more
/// tabs scroll, with arrows and the list of all tabs.
const MIN_W: f32 = 120.0;

impl Sanaga {
    pub(super) fn tab_strip(&mut self, ui: &mut Ui, th: &Theme) {
        let full = ui.max_rect();
        self.sync_group_meta();
        let time = ui.input(|i| i.time);
        let bg = ui.interact(full, egui::Id::new("tabbar-bg"), super::toolbar::bar_sense());
        window_drag(ui, &bg);
        bg.menu_on_press(|ui| {
            use super::chrome::menu_item_keys;
            if menu_item_keys(ui, Icon::Plus, tr("Nouvel onglet"), tr("Ctrl+T")) {
                self.open_tab("sanaga://newtab", false);
            }
            if menu_item_keys(ui, Icon::Grid, tr("Nouveau groupe d’onglets"), "") {
                self.group_shown_tab();
            }
            if !self.closed.is_empty() && menu_item_keys(ui, Icon::Rotate, tr("Rouvrir l’onglet fermé"), tr("Ctrl+Maj+T")) {
                self.run_shortcut("reopen");
            }
        });

        let cy = full.center().y;
        let (mut left, mut right_edge) = (full.left() + 8.0, full.right());
        if self.window_buttons_in() == super::layout::WindowButtonsIn::TabRow {
            let (l, r) = self.window_controls(ui, full, th);
            left = l.max(left);
            right_edge = r;
        }
        let plus_d = TRACK_H;
        // the tabs shown: pinned first, then tabs and group labels (Chrome)
        let items = self.strip_items();
        let order: Vec<usize> = items.iter().filter_map(|it| if let super::groups::StripItem::Tab(i) = it { Some(*i) } else { None }).collect();
        let labels_w: f32 = items.iter().map(|it| if let super::groups::StripItem::Label(g) = it { self.label_width(ui, *g) } else { 0.0 }).sum();
        self.group_label_rects.clear();
        let pinned_n = order.iter().filter(|&&i| self.tabs[i].pinned).count();
        let normal_n = (order.len() - pinned_n).max(1) as f32;
        let right_full = right_edge - 8.0 - plus_d - 6.0;
        // too many tabs to show their titles: arrows at both ends of the track
        // and a button with their number (it opens the list of all tabs)
        let fits = |right: f32| (right - left - pinned_n as f32 * PIN_W - labels_w) / normal_n >= MIN_W;
        let overflow = !fits(right_full);
        let count_w = if overflow { 52.0 } else { 0.0 };
        let right = right_full - if overflow { count_w + 6.0 } else { 0.0 };
        let track = Rect::from_min_max(pos2(left, cy - TRACK_H / 2.0), pos2(right.max(left + 60.0), cy + TRACK_H / 2.0));
        let round = CornerRadius::same((TRACK_H / 2.0) as u8);
        ui.painter().rect_filled(track, round, th.track);
        let arrow = TRACK_H;
        let area = if overflow { track.shrink2(vec2(arrow, 0.0)) } else { track };
        let room = area.width() - pinned_n as f32 * PIN_W - labels_w;
        // equal widths, never so narrow that the titles go (then it scrolls)
        let w = (room / normal_n).max(MIN_W);
        // the tabs take their new width smoothly when one opens or closes
        // (at once when the system asks for no animations)
        let still = self.reduce_motion();
        let w = if still { w } else { ui.ctx().animate_value_with_time(egui::Id::new("tabbar-width"), w, 0.14) };
        let total = pinned_n as f32 * PIN_W + labels_w + normal_n * w;
        let max_scroll = (total - area.width()).max(0.0);
        if max_scroll > 0.0 && ui.rect_contains_pointer(full) {
            let d = ui.input(|i| i.smooth_scroll_delta);
            self.tab_scroll -= if d.x.abs() > d.y.abs() { d.x } else { d.y };
        }
        if overflow {
            for (k, dir) in [(0, -1.0f32), (1, 1.0)] {
                let r = Rect::from_min_size(pos2(if k == 0 { track.left() } else { track.right() - arrow }, track.top()), vec2(arrow, TRACK_H));
                let can = if dir < 0.0 { self.tab_scroll > 0.5 } else { self.tab_scroll < max_scroll - 0.5 };
                let resp = ui.interact(r, egui::Id::new(("tabbar-arrow", k)), if can { Sense::click() } else { Sense::hover() });
                if can && resp.hovered() {
                    ui.painter().circle_filled(r.center(), TRACK_H / 2.0 - 2.0, th.pill);
                }
                focus_ring(ui, &resp, r.shrink(2.0), TRACK_H / 2.0, th);
                icons::paint(
                    ui.painter(),
                    Rect::from_center_size(r.center(), vec2(12.0, 12.0)),
                    if dir < 0.0 { Icon::Back } else { Icon::Forward },
                    if can { th.text } else { th.sub.gamma_multiply(0.4) },
                );
                let tip = if dir < 0.0 { tr("Onglets précédents") } else { tr("Onglets suivants") };
                if resp.tip(tip).clicked() {
                    self.tab_scroll += dir * area.width() * 0.8;
                }
            }
            // the number of tabs: opens the list of all tabs, to search and pick
            let cr = Rect::from_min_size(pos2(track.right() + 6.0, track.top()), vec2(count_w, TRACK_H));
            let cresp = ui.interact(cr, egui::Id::new("tabbar-count"), Sense::click());
            ui.painter().rect_filled(cr, round, if cresp.hovered() || self.tab_search_open { th.track.gamma_multiply(1.6) } else { th.track });
            focus_ring(ui, &cresp, cr.shrink(2.0), TRACK_H / 2.0, th);
            ui.painter().text(pos2(cr.center().x - 6.0, cr.center().y), Align2::CENTER_CENTER, self.tabs.len().to_string(), FontId::new(12.0, bold()), th.text);
            icons::paint(ui.painter(), Rect::from_center_size(pos2(cr.right() - 13.0, cr.center().y), vec2(9.0, 9.0)), Icon::Down, th.sub);
            if cresp.tip(tr("Tous les onglets — rechercher et choisir (Ctrl+Maj+A)")).clicked() {
                self.tab_search_open = !self.tab_search_open;
            }
        }
        let mut x = area.left() - self.tab_scroll;
        let now = ui.input(|i| i.time);
        let mut rects: Vec<Rect> = Vec::new();
        let mut labels: Vec<(usize, Rect)> = Vec::new();
        for it in &items {
            match *it {
                super::groups::StripItem::Label(g) => {
                    let lw = self.label_width(ui, g);
                    labels.push((g, Rect::from_min_size(pos2(x, track.top()), vec2(lw, TRACK_H))));
                    x += lw;
                }
                super::groups::StripItem::Tab(i) => {
                    // a tab just opened grows into its place
                    let grow = if still { 1.0 } else { (((now - self.tabs[i].born) / 0.16).clamp(0.0, 1.0)) as f32 };
                    if grow < 1.0 {
                        ui.ctx().request_repaint();
                    }
                    let grow = grow * grow * (3.0 - 2.0 * grow);
                    let tw = (if self.tabs[i].pinned { PIN_W } else { w }) * grow;
                    rects.push(Rect::from_min_size(pos2(x, track.top()), vec2(tw, TRACK_H)));
                    x += tw;
                }
            }
        }
        // keep the shown tab in view when it changes
        if let Some(p) = order.iter().position(|&i| i == self.active) {
            if p != self.tab_scroll_seen.0 || self.tabs.len() != self.tab_scroll_seen.1 {
                let ax = rects[p].left() - (area.left() - self.tab_scroll);
                if ax < self.tab_scroll {
                    self.tab_scroll = ax;
                } else if ax + rects[p].width() > self.tab_scroll + area.width() {
                    self.tab_scroll = ax + rects[p].width() - area.width();
                }
                self.tab_scroll_seen = (p, self.tabs.len());
            }
        }
        self.tab_scroll = self.tab_scroll.clamp(0.0, max_scroll);

        let saved_clip = ui.clip_rect();
        ui.set_clip_rect(area.intersect(saved_clip));
        let mut close: Option<usize> = None;
        let mut select: Option<usize> = None;
        let mut mute: Option<usize> = None;
        let mut stop_capture: Option<usize> = None;
        let mut drop_at: Option<(usize, usize)> = None;
        let mut tear_off: Option<usize> = None;
        let mut menu_done = false;
        let active_pos = order.iter().position(|&i| i == self.active);
        let hovered_pos = rects.iter().position(|r| ui.rect_contains_pointer(*r));

        // thin separators between tabs that are neither shown nor hovered
        for k in 0..rects.len().saturating_sub(1) {
            let near = |p: Option<usize>| p == Some(k) || p == Some(k + 1);
            if !near(active_pos) && !near(hovered_pos) {
                let xr = rects[k].right();
                ui.painter().line_segment([pos2(xr, track.top() + 8.0), pos2(xr, track.bottom() - 8.0)], Stroke::new(1.0, th.hairline));
            }
        }

        // the groups: their labels, and a line of their colour under their tabs
        for &(g, r) in &labels {
            if area.intersects(r) {
                self.draw_label(ui, g, r);
            }
            let end = order.iter().zip(&rects).filter(|(i, _)| self.tabs[**i].group == g && !self.tabs[**i].pinned).map(|(_, rr)| rr.right()).fold(r.right(), f32::max);
            let y = track.bottom() - 1.5;
            ui.painter().line_segment([pos2(r.left() + 6.0, y), pos2(end - 6.0, y)], Stroke::new(2.0, self.group_color(g)));
        }
        for (k, &i) in order.iter().enumerate() {
            let rect = rects[k];
            if !area.intersects(rect) {
                continue;
            }
            let tab = &self.tabs[i];
            let resp = ui.interact(rect, ui.id().with(("tab", tab.id)), Sense::click_and_drag());
            let active = i == self.active;
            // (by position: the close button over the tab must not hide itself
            // by taking the hover from the tab)
            let hovered = ui.rect_contains_pointer(rect) && !ui.ctx().is_being_dragged(resp.id) && ui.ctx().dragged_id().is_none();
            let tth = theme(self.store.settings.dark, tab.private);
            let pill = rect.shrink(PILL_INSET);
            let p = ui.painter();
            if active {
                // the shown tab: a light pill, lifted by a faint shadow
                p.add(
                    egui::Shadow { offset: [0, 1], blur: 4, spread: 0, color: Color32::from_black_alpha(if self.store.settings.dark { 60 } else { 22 }) }
                        .as_shape(pill, CornerRadius::same((pill.height() / 2.0) as u8)),
                );
                p.rect_filled(pill, CornerRadius::same((pill.height() / 2.0) as u8), if tab.private { tth.tab_active } else { th.pill });
            } else if hovered {
                p.rect_filled(pill, CornerRadius::same((pill.height() / 2.0) as u8), th.pill.gamma_multiply(0.45));
            }
            // (the keyboard is on this tab: Enter or Space shows it)
            focus_ring(ui, &resp, pill.shrink(1.0), pill.height() / 2.0, th);
            if let Some(col) = self.container_color(&tab.container) {
                let y = pill.bottom() - 1.5;
                ui.painter().line_segment([pos2(pill.left() + 12.0, y), pos2(pill.right() - 12.0, y)], Stroke::new(2.5, col));
            }
            let title = tab.title();
            let text_col = if active { tth.text } else { th.tab_text };
            let icon_only = tab.pinned || rect.width() < MIN_W - 0.5;
            // favicon + title, centred together (Safari); the icon alone when narrow
            let font = FontId::proportional(12.0);
            let max_text = (rect.width() - 2.0 * (16.0 + 10.0) - 20.0).max(0.0);
            // (a right-to-left title: in the order it is seen, and cut at
            // the end of what is read rather than faded on the right, where
            // its beginning is)
            let drawn =
                if crate::bidi::has_rtl(&title) { super::chrome::fitted(ui.painter(), &title, &font, max_text) } else { super::chrome::name_in(ui.painter(), tab.url(), &title, &font, max_text) };
            let g = ui.painter().layout_no_wrap(drawn, font.clone(), text_col);
            let tw = g.size().x.min(max_text);
            // (a group's colour runs under its tabs; no dot needed)
            let group_dot: Option<Color32> = None;
            let lead = 16.0 + 6.0 + if group_dot.is_some() { 10.0 } else { 0.0 };
            let block = if icon_only { 16.0 } else { lead + tw };
            let x0 = rect.center().x - block / 2.0;
            let ic = pos2(x0 + 8.0, rect.center().y);
            let p = ui.painter();
            if tab.loading {
                spinner(p, ic, 6.0, time, th.accent);
            } else if tab.private {
                icons::paint(p, Rect::from_center_size(ic, vec2(14.0, 14.0)), Icon::Private, tth.accent);
            } else {
                site_badge(p, ic, 7.5, tab.url(), &title);
            }
            if !icon_only {
                let mut tx = x0 + 22.0;
                if let Some(col) = group_dot {
                    p.circle_filled(pos2(tx + 3.0, rect.center().y), 3.5, col);
                    tx += 10.0;
                }
                let clip = Rect::from_min_max(pos2(tx, rect.top()), pos2(tx + tw, rect.bottom()));
                p.with_clip_rect(clip.intersect(area)).galley(pos2(tx, rect.center().y - g.size().y / 2.0), g.clone(), text_col);
                if g.size().x > max_text {
                    // fade a long title out instead of cutting it
                    let fade_bg = if active { th.pill } else { Color32::TRANSPARENT };
                    if fade_bg != Color32::TRANSPARENT {
                        let fr = Rect::from_min_max(pos2(clip.right() - 14.0, rect.top() + 6.0), pos2(clip.right(), rect.bottom() - 6.0));
                        let mut mesh = egui::Mesh::default();
                        mesh.colored_vertex(fr.left_top(), Color32::TRANSPARENT);
                        mesh.colored_vertex(fr.right_top(), fade_bg);
                        mesh.colored_vertex(fr.right_bottom(), fade_bg);
                        mesh.colored_vertex(fr.left_bottom(), Color32::TRANSPARENT);
                        mesh.add_triangle(0, 1, 2);
                        mesh.add_triangle(0, 2, 3);
                        p.add(egui::Shape::mesh(mesh));
                    }
                }
            }
            // the close button's side (Settings › Appearance); the speaker takes the other
            let close_right = self.store.settings.close_right;
            // sound: a small speaker, click to mute
            // camera, microphone or screen in use: a red camera in the
            // speaker's place — a click stops it
            if tab.capturing {
                let sx = if close_right { pill.left() + 14.0 } else { pill.right() - 14.0 };
                let sr = Rect::from_center_size(pos2(sx, rect.center().y), vec2(18.0, 18.0));
                let sresp = ui.interact(click_area(sr.center()), ui.id().with(("capture", tab.id)), Sense::click());
                if sresp.hovered() {
                    ui.painter().circle_filled(sr.center(), 9.0, th.track);
                }
                focus_ring(ui, &sresp, sr, 9.0, th);
                icons::paint(ui.painter(), sr.shrink(3.0), Icon::Camera, Color32::from_rgb(0xD9, 0x30, 0x25));
                if sresp.tip(tr("Ce site utilise la caméra, le micro ou l’écran — cliquer pour arrêter")).clicked() {
                    stop_capture = Some(i);
                }
            } else if (tab.audio || tab.muted) && !tab.pinned {
                let sx = if close_right { pill.left() + 14.0 } else { pill.right() - 14.0 };
                let sr = Rect::from_center_size(pos2(sx, rect.center().y), vec2(18.0, 18.0));
                let sresp = ui.interact(click_area(sr.center()), ui.id().with(("sound", tab.id)), Sense::click());
                if sresp.hovered() {
                    ui.painter().circle_filled(sr.center(), 9.0, th.track);
                }
                focus_ring(ui, &sresp, sr, 9.0, th);
                icons::paint(ui.painter(), sr.shrink(4.0), if tab.muted { Icon::SpeakerMuted } else { Icon::Speaker }, if tab.muted { th.sub } else { th.accent });
                if sresp.tip(if tab.muted { tr("Rétablir le son") } else { tr("Couper le son") }).clicked() {
                    mute = Some(i);
                }
            }
            // close button of a hovered tab: on the left (macOS) or the right (Chrome)
            if hovered && !tab.pinned {
                let cx = if close_right { pill.right() - 13.0 } else { pill.left() + 13.0 };
                let cr = Rect::from_center_size(pos2(cx, rect.center().y), vec2(18.0, 18.0));
                // (the cross is 18 across; the place that takes the click, 24)
                let cresp = ui.interact(click_area(cr.center()), ui.id().with(("close", tab.id)), Sense::click());
                ui.painter().circle_filled(cr.center(), 9.0, if cresp.hovered() { th.track } else { Color32::TRANSPARENT });
                icons::paint(ui.painter(), cr.shrink(5.0), Icon::Close, th.sub);
                if cresp.tip(tr("Fermer l’onglet (Ctrl+W)")).clicked() {
                    close = Some(i);
                }
            }
            // dragged well out of the tab bar and let go there: the tab
            // leaves for a window of its own
            let far = |p: egui::Pos2| p.y < full.top() - Self::TEAR_OFF || p.y > full.bottom() + Self::TEAR_OFF;
            if resp.drag_stopped() && ui.ctx().pointer_interact_pos().is_some_and(far) && !self.tabs[i].pinned && self.can_move_to_window(i) {
                tear_off = Some(i);
            }
            // drag a tab to another place (pinned and normal tabs stay apart)
            if resp.dragged_by(egui::PointerButton::Primary) {
                if let Some(px) = ui.ctx().pointer_interact_pos().filter(|p| !far(*p)) {
                    if let Some(t) = rects.iter().position(|r| px.x >= r.left() && px.x < r.right()) {
                        if t != k && self.tabs[order[t]].pinned == self.tabs[i].pinned {
                            drop_at = Some((i, order[t]));
                        }
                    }
                }
            }
            let resp = resp.tip(&title);
            named_tab(&resp, &title, active);
            resp.menu_on_press(|ui| {
                if self.tab_menu(ui, i) {
                    menu_done = true;
                    ui.close();
                }
            });
            if menu_done {
                ui.set_clip_rect(saved_clip);
                return;
            }
            if resp.middle_clicked() && !self.tabs[i].pinned {
                close = Some(i);
            } else if resp.clicked() && close.is_none() && mute.is_none() {
                select = Some(i);
            }
        }
        ui.set_clip_rect(saved_clip);

        // the round + after the track
        let pr = Rect::from_center_size(pos2(right_edge - 8.0 - plus_d / 2.0, cy), vec2(plus_d, plus_d));
        let presp = ui.interact(pr, egui::Id::new("tabbar-plus"), Sense::click());
        ui.painter().circle_filled(pr.center(), plus_d / 2.0, if presp.hovered() { th.track.gamma_multiply(1.6) } else { th.track });
        focus_ring(ui, &presp, pr.shrink(2.0), plus_d / 2.0, th);
        icons::paint(ui.painter(), pr.shrink(8.0), Icon::Plus, th.text);
        if presp.tip(tr("Nouvel onglet (Ctrl+T)")).clicked() {
            self.overview_open = false;
            self.open_tab("sanaga://newtab", false);
        }

        if let Some(w) = stop_capture.and_then(|i| self.tabs.get(i)).and_then(|t| t.web.as_ref()) {
            use webkit6::prelude::*;
            let v = w.webview();
            v.set_camera_capture_state(webkit6::MediaCaptureState::None);
            v.set_microphone_capture_state(webkit6::MediaCaptureState::None);
            v.set_display_capture_state(webkit6::MediaCaptureState::None);
        }
        if let Some(i) = mute {
            self.toggle_mute(i);
        } else if let Some(i) = select {
            self.active = i;
            self.current_group = self.tabs[i].group;
            self.suggest_open = false;
        }
        if let Some(i) = tear_off {
            self.move_tab_to_window(i);
            return;
        }
        if let Some((from, to)) = drop_at {
            if !self.tabs[from].pinned {
                let g = self.tabs[to].group;
                if self.tabs[from].group != g {
                    self.tabs[from].group = g;
                }
            }
            self.move_tab(from, to);
            self.save_session();
        }
        if let Some(i) = close {
            self.ask_close_tab(i);
        }
    }
}
