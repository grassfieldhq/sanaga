//! Safari-style top of the window: window buttons, sidebar toggle, back/forward,
//! a centred address field, the tab bar below, and the sidebar.

use super::chrome::select_all;
use super::*;
use crate::icons::{self, Icon};
use eframe::egui::{Align, Align2, Color32, Response, RichText, Sense, TextEdit};

/// A toolbar button inside a capsule: a soft round highlight on
/// hover, the accent colour when switched on.
pub(super) fn tool_button(ui: &mut Ui, r: Rect, icon: Icon, enabled: bool, on: bool, th: &Theme) -> Response {
    let resp = ui.interact(r, egui::Id::new(("tool", r.min.x as i32, r.min.y as i32)), if enabled { Sense::click() } else { Sense::hover() });
    let spot = Rect::from_center_size(r.center(), vec2(r.width().min(32.0), 28.0));
    super::chrome::focus_ring(ui, &resp, spot, 14.0, th);
    if on {
        ui.painter().rect_filled(spot, CornerRadius::same(14), th.accent.gamma_multiply(0.14));
    } else if enabled && resp.hovered() {
        ui.painter().rect_filled(spot, CornerRadius::same(14), th.track);
    }
    let col = if on {
        th.accent
    } else if enabled {
        th.text.gamma_multiply(0.82)
    } else {
        th.sub.gamma_multiply(0.4)
    };
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(17.0, 17.0)), icon, col);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A toolbar button with its hover text. For screen readers it is a button
/// even while it cannot be pressed ("unavailable"): Back and Forward with
/// nowhere to go were read out as plain text.
pub(super) fn tool(ui: &mut Ui, r: Rect, icon: Icon, enabled: bool, on: bool, th: &Theme, tip: &str) -> Response {
    let resp = tool_button(ui, r, icon, enabled, on, th).tip(tip);
    if !enabled {
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, false, tip));
    }
    resp
}

/// For screen readers: what a control drawn by Sanaga is (a tab, a link,
/// a line of a list) and its name. The hover text already names a control
/// as a button (see `Tip`); this is for the controls that are not buttons,
/// or whose hover text is not their name — a site's tile whose hover text
/// is its address was read out as an address, letter by letter.
pub(super) fn named(resp: &Response, role: egui::accesskit::Role, name: &str) {
    resp.widget_info(|| egui::WidgetInfo::labeled(role, true, name));
}

/// A tab, for screen readers: its title, and whether it is the one shown
/// ("selected"). A tab was a button like the others: nothing said which
/// tab was open, nor that these were tabs.
pub(super) fn named_tab(resp: &Response, title: &str, shown: bool) {
    named(resp, egui::accesskit::Role::Tab, title);
    resp.ctx.accesskit_node_builder(resp.id, |node| node.set_selected(shown));
}

/// What the empty part of a bar senses: the pointer (drag to move the
/// window, double-click, right-click menu) — never the keyboard. Able to
/// take the focus, each bar was a stop of the Tab key with nothing to show
/// for it: the keyboard seemed lost between the address field and the
/// favourites, and again before the tabs.
pub(super) fn bar_sense() -> Sense {
    Sense::CLICK | Sense::DRAG
}

/// The place that takes the click for a small symbol (a tab's close cross,
/// its speaker): 24 by 24 around the symbol's centre, the least a pointer
/// or a finger aims at without effort (WCAG 2.5.8). The symbol itself is
/// drawn as small as before, in the middle.
pub(super) fn click_area(centre: egui::Pos2) -> Rect {
    Rect::from_center_size(centre, vec2(24.0, 24.0))
}

/// Test aid (debug builds): with `SANAGA_DEBUG_A11Y=1`, what Sanaga hands
/// to screen readers is printed each time it changes — one line per named
/// control: `a11y <role> "<name>"` and its states (selected, expanded,
/// live…). There is no screen reader on a test machine: this shows what
/// one would be told.
#[cfg(debug_assertions)]
pub(super) fn debug_a11y(ctx: &egui::Context) {
    struct Printer {
        last: Vec<String>,
    }
    impl egui::Plugin for Printer {
        fn debug_name(&self) -> &'static str {
            "sanaga-a11y-printer"
        }
        fn output_hook(&mut self, _ctx: &egui::Context, output: &mut egui::FullOutput) {
            let Some(update) = &output.platform_output.accesskit_update else { return };
            let mut lines: Vec<String> = Vec::new();
            for (id, node) in &update.nodes {
                let name = node.label().or_else(|| node.value()).unwrap_or_default();
                // (a control with no name is left out — but said when the
                // keyboard is on it: that is a defect to see)
                let focused = update.focus == *id && node.role() != egui::accesskit::Role::Window;
                if name.is_empty() && !focused {
                    continue;
                }
                let mut line = if name.is_empty() { format!("{:?} (no name)", node.role()) } else { format!("{:?} {name:?}", node.role()) };
                if let Some(selected) = node.is_selected() {
                    line.push_str(if selected { " selected" } else { " not-selected" });
                }
                if let Some(toggled) = node.toggled() {
                    line.push_str(&format!(" toggled={toggled:?}"));
                }
                if let Some(expanded) = node.is_expanded() {
                    line.push_str(if expanded { " expanded" } else { " folded" });
                }
                if let Some(live) = node.live() {
                    line.push_str(&format!(" live={live:?}"));
                }
                if node.is_disabled() {
                    line.push_str(" disabled");
                }
                if focused {
                    line.push_str(" FOCUS");
                }
                lines.push(line);
            }
            if lines != self.last {
                eprintln!("a11y --- {} named controls", lines.len());
                for line in &lines {
                    eprintln!("a11y {line}");
                }
                self.last = lines;
            }
        }
    }
    let on_id = egui::Id::new("sanaga-a11y-printer");
    if std::env::var_os("SANAGA_DEBUG_A11Y").is_none() || ctx.data(|d| d.get_temp::<bool>(on_id)).is_some() {
        return;
    }
    ctx.data_mut(|d| d.insert_temp(on_id, true));
    ctx.enable_accesskit();
    ctx.add_plugin(Printer { last: Vec::new() });
}

/// The capsules behind groups of toolbar buttons that touch each other, with
/// a hairline between back and forward.
fn capsules(groups: &[Rect], cy: f32, th: &Theme, dividers: bool) -> Vec<egui::Shape> {
    let mut runs: Vec<Vec<Rect>> = Vec::new();
    let mut sorted = groups.to_vec();
    sorted.sort_by(|a, b| a.left().total_cmp(&b.left()));
    for r in sorted {
        match runs.last_mut() {
            Some(run) if (r.left() - run.last().map(|l| l.right()).unwrap_or(f32::MIN)).abs() < 1.5 => run.push(r),
            _ => runs.push(vec![r]),
        }
    }
    let mut out = Vec::new();
    for run in runs {
        let (l, rgt) = (run[0].left(), run[run.len() - 1].right());
        let cap = Rect::from_min_max(pos2(l, cy - 18.0), pos2(rgt, cy + 18.0));
        let round = CornerRadius::same(18);
        out.push(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: th.capsule_shadow }.as_shape(cap, round).into());
        out.push(egui::Shape::rect_filled(cap, round, th.capsule));
        if dividers {
            for pair in run.windows(2) {
                let x = pair[0].right();
                out.push(egui::Shape::line_segment([pos2(x, cy - 10.0), pos2(x, cy + 10.0)], Stroke::new(1.0, th.hairline)));
            }
        }
    }
    out
}

/// Dragging an empty bar moves the window; double-click maximises it.
pub(super) fn window_drag(ui: &Ui, resp: &Response) {
    if resp.drag_started_by(egui::PointerButton::Primary) && !crate::desktop::begin_move() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }
    if resp.drag_stopped() {
        crate::desktop::end_move();
    }
    if resp.double_clicked() {
        crate::desktop::toggle_maximize(ui.ctx());
    }
}

pub(super) fn spinner(p: &egui::Painter, c: egui::Pos2, r: f32, time: f64, col: Color32) {
    let a0 = (time * 6.0) as f32;
    let pts: Vec<egui::Pos2> = (0..=16)
        .map(|k| {
            let a = a0 + k as f32 / 16.0 * 4.5;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect();
    p.add(egui::Shape::line(pts, Stroke::new(1.8, col)));
}

/// The name of a toolbar button, as shown in the settings and menus.
pub(super) fn toolbar_button_label(key: &str) -> &str {
    match key {
        "sidebar" => tr("Barre latérale"),
        "back" => tr("Précédent"),
        "forward" => tr("Suivant"),
        "reload_left" => tr("Actualiser, à côté de Suivant (comme Chrome)"),
        "home" => tr("Accueil"),
        "star" => tr("Étoile des favoris, dans la barre d’adresse"),
        "reader" => tr("Lecteur, dans la barre d’adresse"),
        "reload" => tr("Actualiser, dans la barre d’adresse"),
        "newtab" => tr("Nouvel onglet"),
        "bookmarks" => tr("Favoris"),
        "reading" => tr("Liste de lecture"),
        "print" => tr("Imprimer"),
        "downloads" => tr("Téléchargements"),
        "memory" => tr("Mémoire utilisée"),
        "share" => tr("Partager"),
        "overview" => tr("Aperçu des onglets"),
        "mobile" => tr("Simulateur mobile"),
        "summary" => tr("Résumer la page"),
        _ => key,
    }
}

/// A toolbar button's place: 0 shown, 1 in the » menu, 2 hidden.
pub(super) fn toolbar_state(toolbar: &str, key: &str) -> usize {
    for k in toolbar.split(',') {
        if k == key {
            return 0;
        }
        if k.strip_prefix('~') == Some(key) {
            return 1;
        }
        if k.strip_prefix('-') == Some(key) {
            return 2;
        }
    }
    2
}

pub(super) fn set_toolbar_state(toolbar: &mut String, key: &str, state: usize) {
    let (off, over) = (format!("-{key}"), format!("~{key}"));
    let mut keys: Vec<String> = toolbar.split(',').filter(|k| !k.is_empty() && *k != key && *k != off && *k != over).map(|k| k.to_string()).collect();
    keys.push(match state {
        0 => key.to_string(),
        1 => over,
        _ => off,
    });
    *toolbar = keys.join(",");
}

/// Tick boxes choosing the toolbar buttons; true when something changed.
pub(super) fn toolbar_checkboxes(ui: &mut Ui, toolbar: &mut String) -> bool {
    let mut changed = false;
    for (key, _) in crate::store::TOOLBAR_BUTTONS {
        let label = toolbar_button_label(key);
        let mut on = toolbar.split(',').any(|k| k == key);
        if ui.checkbox(&mut on, label).changed() {
            set_toolbar_state(toolbar, key, if on { 0 } else { 2 });
            changed = true;
        }
    }
    ui.separator();
    if ui.button(tr("Rétablir les boutons d’origine")).clicked() {
        *toolbar = crate::store::default_toolbar();
        changed = true;
    }
    changed
}

impl Sanaga {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, th: &Theme) {
        #[cfg(debug_assertions)]
        debug_a11y(ui.ctx());
        let a = self.active;
        let full = ui.max_rect();
        let cy = full.center().y;
        let web = self.tabs[a].web.as_ref().filter(|_| matches!(self.tabs[a].view, View::Web));
        let can_back = self.tabs[a].idx > 0 || web.map(|w| w.can_go_back().unwrap_or(false)).unwrap_or(false);
        let can_fwd = self.tabs[a].idx + 1 < self.tabs[a].entries.len() || web.map(|w| w.can_go_forward().unwrap_or(false)).unwrap_or(false);
        let loading = self.tabs[a].loading;

        let bg = ui.interact(full, egui::Id::new("toolbar-bg"), bar_sense());
        window_drag(ui, &bg);

        // window buttons: in the tab row above (like Chrome), or here when
        // the tabs are elsewhere
        let (mut x, mut right_edge) = (full.left() + 12.0, full.right());
        if self.window_buttons_in() == super::layout::WindowButtonsIn::Toolbar && self.bar_at() == super::layout::BarAt::Top {
            let (left, right) = self.window_controls(ui, full, th);
            x = left.max(x);
            right_edge = right;
        }
        let mut rx = (right_edge - if right_edge < full.right() { 4.0 } else { 12.0 }).min(full.right() - 12.0);
        // in a narrow window, the buttons that leave their place to the address
        let downloads = self.tb("downloads") && (!self.store.downloads.is_empty() || crate::page::downloads_under_way() > 0);
        let memory = |ui: &Ui, used: u64| ui.painter().layout_no_wrap(net::human_bytes(used), FontId::proportional(11.5), th.sub);
        let width = |key: &str| match key {
            "memory" => memory(ui, self.mem.1).size().x + 30.0,
            "sidebar" => 46.0,
            // (in the field)
            "star" => 0.0,
            _ => 36.0,
        };
        let mut buttons: Vec<(&str, f32)> = crate::store::TOOLBAR_BUTTONS.iter().map(|b| b.0).filter(|k| self.tb(k) && (*k != "downloads" || downloads)).map(|k| (k, width(k))).collect();
        // (these two are in the field at all widths)
        buttons.retain(|b| !matches!(b.0, "reader" | "reload"));
        let tucked = self.store.settings.toolbar.split(',').any(|k| k.starts_with('~'));
        let fixed = 40.0 + self.profile_width(ui, th) + 36.0 * self.store.buttons.len() as f32 + if tucked { 30.0 } else { 0.0 };
        self.folded = folded(&buttons, rx - x - 16.0 - fixed, tucked);
        // buttons side by side share a capsule (their rects are kept for it)
        let capsule_layer = ui.painter().add(egui::Shape::Noop);
        let left_slots: std::cell::RefCell<Vec<Rect>> = Default::default();
        let right_slots: std::cell::RefCell<Vec<Rect>> = Default::default();
        let slot = |x: &mut f32, w: f32| {
            let r = Rect::from_min_size(pos2(*x, cy - 16.0), vec2(w, 32.0));
            *x += w;
            left_slots.borrow_mut().push(r);
            r
        };
        // right-click on the toolbar: choose its buttons (Chrome / Firefox)
        bg.menu_on_press(|ui| {
            ui.label(RichText::new(tr("Boutons de la barre d’outils")).strong());
            self.toolbar_menu(ui);
        });
        if self.tb_here("sidebar") {
            let sb = slot(&mut x, 36.0);
            if tool(ui, sb, Icon::Sidebar, true, self.sidebar_open, th, tr("Barre latérale")).clicked() {
                self.sidebar_open = !self.sidebar_open;
            }
            x += 10.0;
        }
        if self.tb("back") {
            let back = slot(&mut x, 36.0);
            if tool(ui, back, Icon::Back, can_back, false, th, tr("Page précédente (Alt+←)")).clicked() {
                self.go_history(a, -1);
            }
        }
        if self.tb_here("forward") {
            let fwd = slot(&mut x, 36.0);
            if tool(ui, fwd, Icon::Forward, can_fwd, false, th, tr("Page suivante (Alt+→)")).clicked() {
                self.go_history(a, 1);
            }
        }
        if self.tb("reload_left") {
            let rl = slot(&mut x, 36.0);
            let tip = if loading { tr("Arrêter (Échap)") } else { tr("Actualiser (Ctrl+R)") };
            if tool_button(ui, rl, if loading { Icon::Stop } else { Icon::Reload }, true, false, th).tip(tip).clicked() {
                if loading {
                    self.stop(a);
                } else {
                    self.reload(a);
                }
            }
        }
        if self.tb_here("home") {
            let hm = slot(&mut x, 36.0);
            if tool(ui, hm, Icon::Home, true, false, th, tr("Page d’accueil")).clicked() {
                self.go_home(a);
            }
        }
        let left_end = x + 8.0;

        // right side, from the edge inwards
        let slot_r = |rx: &mut f32, w: f32| {
            let r = Rect::from_min_size(pos2(*rx - w, cy - 16.0), vec2(w, 32.0));
            *rx -= w;
            right_slots.borrow_mut().push(r);
            r
        };
        let menu_r = slot_r(&mut rx, 36.0);
        let mresp = tool(ui, menu_r, Icon::Menu, true, self.menu_open, th, tr("Menu de Sanaga"));
        if mresp.clicked() {
            self.menu_open = !self.menu_open;
            self.overflow_open = false;
        }
        self.menu_rect = mresp.rect;
        // the profile's picture (Chrome): its menu
        let pr = self.profile_button(ui, rx - 2.0, cy, th);
        rx = pr.left() - 2.0;
        right_slots.borrow_mut().push(pr);
        // the buttons tucked away (»)
        if self.has_overflow() {
            let r = slot_r(&mut rx, 30.0);
            let resp = ui.interact(r, egui::Id::new("tb-overflow"), Sense::click());
            if resp.hovered() || self.overflow_open {
                ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(8), th.omnibox_hover);
            }
            super::chrome::focus_ring(ui, &resp, r.shrink(2.0), 8.0, th);
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, "»", FontId::proportional(17.0), th.text);
            if resp.tip(tr("Autres boutons")).clicked() {
                self.overflow_open = !self.overflow_open;
                self.menu_open = false;
            }
            self.overflow_rect = r;
        }
        // the person's own buttons
        for k in (0..self.store.buttons.len()).rev() {
            let r = slot_r(&mut rx, 36.0);
            let resp = ui.interact(r, egui::Id::new(("tb-custom", k)), Sense::click());
            if resp.hovered() {
                ui.painter().rect_filled(r.shrink(2.0), CornerRadius::same(8), th.omnibox_hover);
            }
            super::chrome::focus_ring(ui, &resp, r.shrink(2.0), 8.0, th);
            super::buttons::paint_symbol(ui.painter(), r, &self.store.buttons[k], th.text);
            let tip = super::buttons::button_tip(&self.store.buttons[k]);
            if resp.tip(tip).clicked() {
                self.run_button(k);
            }
        }
        // (a button of the person's may have closed the tab in use — the
        // mobile preview beside the page does: the rest of the bar is
        // drawn for the tab in use now)
        let a = self.active.min(self.tabs.len().saturating_sub(1));
        if self.tb_here("overview") {
            let ov_r = slot_r(&mut rx, 36.0);
            if tool(ui, ov_r, Icon::Grid, true, self.overview_open, th, tr("Aperçu des onglets (Ctrl+Maj+O)")).clicked() {
                self.toggle_overview();
            }
        }
        let has_page = !self.tabs[a].url().starts_with("sanaga://");
        if self.tb_here("share") {
            let share_r = slot_r(&mut rx, 36.0);
            let sresp = tool(ui, share_r, Icon::Share, has_page, self.share_open, th, tr("Partager"));
            if sresp.clicked() {
                self.share_open = !self.share_open;
                self.menu_open = false;
            }
            self.share_rect = sresp.rect;
        } else {
            self.share_rect = self.menu_rect;
        }
        if self.tb_here("summary") {
            let r = slot_r(&mut rx, 36.0);
            let on = self.assistant.is_some();
            let can = matches!(self.tabs[a].view, View::Web);
            let resp = tool(ui, r, Icon::Sparkle, can, on || self.ai_menu_open, th, tr("Assistant : questions, résumé, traduction"));
            self.ai_menu_rect = resp.rect;
            if resp.clicked() {
                if on && self.assistant.as_ref().is_some_and(|s| s.is_for(self.tabs[a].id)) {
                    self.close_assistant();
                } else {
                    self.ai_menu_open = !self.ai_menu_open;
                    self.menu_open = false;
                }
            }
        }
        if self.tb_here("mobile") {
            let r = slot_r(&mut rx, 36.0);
            let on = self.device.is_some();
            if tool(ui, r, Icon::Phone, true, on, th, tr("Simulateur mobile (Ctrl+Maj+M)")).clicked() {
                self.toggle_devices();
            }
        }
        if self.tb_here("print") {
            let r = slot_r(&mut rx, 36.0);
            if tool(ui, r, Icon::Print, has_page, false, th, tr("Imprimer… (Ctrl+P)")).clicked() {
                self.print_page();
            }
        }
        if self.tb_here("reading") {
            let r = slot_r(&mut rx, 36.0);
            if tool(ui, r, Icon::Glasses, true, false, th, tr("Liste de lecture")).clicked() {
                self.sidebar_open = !self.sidebar_open;
            }
        }
        if self.tb_here("bookmarks") {
            let r = slot_r(&mut rx, 36.0);
            if tool(ui, r, Icon::StarFilled, true, false, th, tr("Favoris")).clicked() {
                self.open_tab("sanaga://bookmarks", false);
            }
        }
        if self.tb_here("newtab") {
            let r = slot_r(&mut rx, 36.0);
            if tool(ui, r, Icon::Plus, true, false, th, tr("Nouvel onglet (Ctrl+T)")).clicked() {
                self.open_tab("sanaga://newtab", false);
            }
        }
        if downloads && self.tb_here("downloads") {
            let dl = slot_r(&mut rx, 36.0);
            if tool(ui, dl, Icon::Download, true, false, th, tr("Téléchargements (Ctrl+J)")).clicked() {
                self.open_tab("sanaga://downloads", false);
            }
        }
        let now = ui.input(|i| i.time);
        if self.tb_here("memory") {
            if now - self.mem.0 > 2.0 {
                self.mem = (now, net::memory_used_cached());
            }
            let mg = memory(ui, self.mem.1);
            let mr = slot_r(&mut rx, mg.size().x + 30.0);
            let mresp = ui.interact(mr, egui::Id::new("memchip"), Sense::hover());
            if mresp.hovered() {
                ui.painter().rect_filled(mr, CornerRadius::same(7), th.omnibox_hover);
            }
            icons::paint(ui.painter(), Rect::from_center_size(pos2(mr.left() + 12.0, cy), vec2(12.0, 12.0)), Icon::Leaf, Color32::from_rgb(0x34, 0xC7, 0x59));
            ui.painter().galley(pos2(mr.left() + 22.0, cy - mg.size().y / 2.0), mg, th.sub);
            mresp.tip(tr("Mémoire utilisée par Sanaga et son moteur, en ce moment"));
        }
        let right_start = rx - 8.0;

        let rect = field_between(full, cy, left_end, right_start);
        // the capsules, drawn under the buttons (not in the floating bar, a
        // capsule itself)
        if self.bar_at() != super::layout::BarAt::Floating {
            let mut shapes = capsules(&left_slots.borrow(), cy, th, true);
            shapes.extend(capsules(&right_slots.borrow(), cy, th, false));
            ui.painter().set(capsule_layer, egui::Shape::Vec(shapes));
        }
        self.address_field(ui, rect, loading, th);
    }

    fn address_field(&mut self, ui: &mut Ui, rect: Rect, loading: bool, th: &Theme) {
        let a = self.active;
        let id = egui::Id::new("address-bar");
        let focused = ui.memory(|m| m.has_focus(id));
        let hovered = ui.rect_contains_pointer(rect);
        if focused {
            ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(19), Stroke::new(3.5, th.accent.gamma_multiply(0.35)), egui::StrokeKind::Outside);
            ui.painter().rect_filled(rect, CornerRadius::same(18), th.page);
        } else {
            // a capsule like the buttons' (macOS 27), a plain field in the floating bar
            if self.bar_at() == super::layout::BarAt::Floating {
                ui.painter().rect_filled(rect, CornerRadius::same(18), if hovered { th.omnibox_hover } else { th.omnibox });
            } else {
                ui.painter().add(egui::Shadow { offset: [0, 2], blur: 8, spread: 0, color: th.capsule_shadow }.as_shape(rect, CornerRadius::same(18)));
                ui.painter().rect_filled(rect, CornerRadius::same(18), if hovered { th.capsule.gamma_multiply(0.85) } else { th.capsule });
            }
        }
        let url = self.tabs[a].url().to_string();
        let is_ntp = url.starts_with("sanaga://newtab");

        // bookmark star on the left, reload / stop on the right
        let star_r = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(24.0, 24.0));
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("star-rect"), star_r));
        let mut text_left = star_r.right();
        if is_ntp {
            icons::paint(ui.painter(), star_r.shrink(6.0), Icon::Search, th.sub);
        } else if (url.starts_with("sanaga://") && url != "sanaga://welcome") || !self.tb("star") {
            // Sanaga's own pages: nothing to bookmark
        } else if !self.tb_here("star") {
            // (a narrow field is the address's: the star is in the » menu)
            text_left = rect.left() + 6.0;
        } else {
            let bookmarked = self.store.is_bookmarked(&url);
            let sresp = ui.interact(star_r, egui::Id::new("star"), Sense::click()).tip(if bookmarked { tr("Retirer des favoris (Ctrl+D)") } else { tr("Ajouter aux favoris (Ctrl+D)") });
            let (icon, col) = if bookmarked { (Icon::StarFilled, th.accent) } else { (Icon::Star, th.sub) };
            icons::paint(ui.painter(), star_r.shrink(5.0), icon, if sresp.hovered() && !bookmarked { th.text } else { col });
            super::chrome::focus_ring(ui, &sresp, star_r.shrink(2.0), 6.0, th);
            if sresp.clicked() {
                self.star_clicked(star_r);
            }
        }
        let mut text_right = rect.right() - 6.0;
        if !is_ntp && self.tb("reload") && !self.tb("reload_left") {
            let rr = Rect::from_center_size(pos2(rect.right() - 18.0, rect.center().y), vec2(24.0, 24.0));
            let rresp = ui.interact(rr, egui::Id::new("reload"), Sense::click());
            if rresp.hovered() {
                ui.painter().rect_filled(rr, CornerRadius::same(6), th.border);
            }
            super::chrome::focus_ring(ui, &rresp, rr.shrink(2.0), 6.0, th);
            icons::paint(ui.painter(), rr.shrink(6.0), if loading { Icon::Stop } else { Icon::Reload }, th.sub);
            if rresp.tip(if loading { tr("Arrêter (Échap)") } else { tr("Actualiser (Ctrl+R)") }).clicked() {
                if loading {
                    self.stop(a);
                } else {
                    self.reload(a);
                }
            }
            text_right = rr.left() - 2.0;
        }
        // Reader button, as in Safari's address field
        let can_read = (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("file://")) && self.tb("reader");
        let reading = self.tabs[a].reader;
        // (nor there: Sanaga's menu has the Reader too)
        if can_read && (reading || rect.width() >= FIELD_LEAST) {
            let rd = Rect::from_center_size(pos2(text_right - 12.0, rect.center().y), vec2(24.0, 24.0));
            let resp = ui.interact(rd, egui::Id::new("reader-btn"), Sense::click());
            super::chrome::focus_ring(ui, &resp, rd.shrink(2.0), 6.0, th);
            if reading {
                ui.painter().rect_filled(rd, CornerRadius::same(6), th.accent);
            } else if resp.hovered() {
                ui.painter().rect_filled(rd, CornerRadius::same(6), th.border);
            }
            icons::paint(ui.painter(), rd.shrink(6.0), Icon::Reader, if reading { Color32::WHITE } else { th.sub });
            let tip = if reading { tr("Quitter le Lecteur (Ctrl+Maj+R)") } else { tr("Afficher dans le Lecteur : la page seule, facile à lire (Ctrl+Maj+R)") };
            if resp.tip(tip).clicked() {
                self.toggle_reader(a);
            }
            text_right = rd.left() - 2.0;
        }
        let zoom = self.tabs[a].zoom;
        if (zoom - 1.0).abs() > 0.01 {
            let zr = Rect::from_min_max(pos2(text_right - 46.0, rect.top() + 8.0), pos2(text_right - 2.0, rect.bottom() - 8.0));
            let zresp = ui.interact(zr, egui::Id::new("zoomchip"), Sense::click()).tip(tr("Réinitialiser le zoom"));
            ui.painter().rect_filled(zr, CornerRadius::same(5), th.border);
            super::chrome::focus_ring(ui, &zresp, zr, 5.0, th);
            ui.painter().text(zr.center(), Align2::CENTER_CENTER, format!("{:.0} %", zoom * 100.0), FontId::proportional(11.0), th.text);
            if zresp.clicked() {
                self.tabs[a].zoom = 1.0;
            }
            text_right = zr.left() - 4.0;
        }

        let mut sign_at = None;
        // when not editing: the address as Chrome shows it (the site in full
        // colour, the rest dimmed, https:// and www. left out unless the
        // person wants it whole), centred, with a padlock
        if !focused {
            let font = FontId::proportional(14.0);
            let span = egui::Rangef::new(text_left, text_right);
            // The address is the one of the page on the screen, with its
            // padlock: what the engine knows of it (see `Tab::secure`). An
            // address the person asked for is said while it is on its way,
            // and says nothing of how it will come.
            let asked = self.tabs[a].asked();
            let sign = if asked.is_some() { Sign::None } else { Sign::of(self.tabs[a].secure()) };
            let said = asked.unwrap_or_else(|| url.clone());
            let (job, col, sign) = if is_ntp || said.is_empty() {
                (egui::text::LayoutJob::simple_singleline(tr("Rechercher ou saisir le nom d’un site").to_string(), font, th.sub), th.sub, Sign::None)
            } else if said.starts_with("sanaga://") {
                (egui::text::LayoutJob::simple_singleline(self.tabs[a].title(), font, th.text), th.text, Sign::None)
            } else {
                let (job, sign) = address_line(ui.painter(), &said, self.store.settings.full_urls, font, span, sign, th);
                (job, th.text, sign)
            };
            sign_at = paint_line(ui.painter(), rect, span, job, col, sign, th).map(|r| (r, sign));
        }
        let te_rect = Rect::from_min_max(pos2(text_left + 4.0, rect.top()), pos2(text_right, rect.bottom()));
        let engine = self.store.settings.engine;
        let home = self.store.settings.home.clone();
        // arrows move through the suggestions (the field shows the one picked),
        // Escape goes back to what was typed
        let n = self.suggest_items.len();
        if focused && self.suggest_open && n > 0 {
            let (down, up) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp)));
            let esc = self.suggest_sel.is_some() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
            if down || up || esc {
                if self.suggest_sel.is_none() {
                    self.suggest_typed = self.tabs[a].address.clone();
                }
                self.inline_done = false;
                self.suggest_sel = if esc {
                    None
                } else {
                    match (self.suggest_sel, down) {
                        (None, true) => Some(0),
                        (None, false) => Some(n - 1),
                        (Some(k), true) => (k + 1 < n).then_some(k + 1),
                        (Some(k), false) => k.checked_sub(1),
                    }
                };
                let text = match self.suggest_sel {
                    Some(k) => self.suggestion_text(k),
                    None => self.suggest_typed.clone(),
                };
                self.tabs[a].address = text;
                // caret at the end
                if let Some(mut state) = TextEdit::load_state(ui.ctx(), id) {
                    let end = egui::text::CCursor::new(self.tabs[a].address.chars().count());
                    state.cursor.set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ui.ctx(), id);
                }
            }
        }
        let picked = self.suggest_sel.and_then(|k| self.suggest_items.get(k).map(|x| x.0.clone()));
        let tab = &mut self.tabs[a];
        let before = tab.address.clone();
        let mut te = TextEdit::singleline(&mut tab.address).id(id).frame(Frame::NONE).font(FontId::proportional(14.0)).vertical_align(Align::Center).desired_width(te_rect.width());
        te = if focused {
            te.text_color(th.text).hint_text(RichText::new(tf("Rechercher avec {} ou saisir une adresse", &[&short_engine(engine)])).color(th.sub))
        } else {
            te.text_color(Color32::TRANSPARENT)
        };
        let resp = ui.new_child(egui::UiBuilder::new().max_rect(te_rect).layout(egui::Layout::left_to_right(Align::Center))).add(te);
        // (its name for screen readers: a text field with nothing saying what it is for)
        let resp = resp.accessible_name(tr("Rechercher ou saisir le nom d’un site"));
        // (over the field, which takes the clicks)
        if let Some((r, sign)) = sign_at {
            let (name, more) = sign.said();
            let resp = ui.interact(r.expand(4.0), egui::Id::new("address-sign"), Sense::hover()).tip(more);
            named(&resp, egui::accesskit::Role::Image, name);
            resp.ctx.accesskit_node_builder(resp.id, |node| node.set_description(more));
        }
        if self.focus_address {
            resp.request_focus();
            self.focus_address = false;
            select_all(ui.ctx(), id, tab.address.chars().count());
        }
        if resp.gained_focus() {
            select_all(ui.ctx(), id, tab.address.chars().count());
        }
        if tab.address != before {
            self.suggest_open = true;
            self.suggest_sel = None;
            // Typing forward at the end of the field completes the site's
            // name ("wiki" → "wikipedia.org", the added part selected: the
            // next letter replaces it, Enter goes there). Erasing never does.
            let typed = tab.address.clone();
            let forward = typed.len() > self.inline_typed.len() && typed.starts_with(&self.inline_typed);
            let at_end = TextEdit::load_state(ui.ctx(), id)
                .and_then(|s| s.cursor.char_range())
                .is_some_and(|r| r.primary.index == egui::text::CharIndex(typed.chars().count()) && r.secondary.index == r.primary.index);
            self.inline_typed = typed.clone();
            self.inline_done = false;
            if forward && at_end {
                // (asked of the history off the window's thread; the field
                // is completed when the answer comes: `complete_address`)
                self.ask_completion(&typed);
            }
        }
        if !focused {
            self.inline_done = false;
            self.inline_typed.clear();
        }
        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            // Shift+Enter: what is typed is asked of the assistant, not searched
            let ask = ui.input(|i| i.modifiers.shift) && !self.store.settings.ai.is_empty() && !self.tabs[a].address.trim().is_empty();
            match picked {
                _ if ask => {
                    let question = if self.suggest_sel.is_some() { self.suggest_typed.clone() } else { self.tabs[a].address.clone() };
                    self.suggest_open = false;
                    self.suggest_sel = None;
                    self.ask_assistant(&question);
                }
                Some(u) => self.activate_suggestion(&u),
                None => {
                    // (a site's name completed while typing leads where the site
                    // was really visited: http://nas.lan:8080, not https://nas.lan)
                    let u = self.completed_address(a).unwrap_or_else(|| input_to_url(&self.tabs[a].address, engine, &home));
                    self.navigate(a, u, None, true);
                }
            }
        }
        // progress along the bottom of the field
        if loading {
            // (how far the engine says the page has come; a moving bar for
            // a page it has not started on yet, and for the Light engine,
            // which gives no measure)
            let progress = self.tabs[a].web.as_ref().filter(|_| matches!(self.tabs[a].view, View::Web)).map(|w| w.load_progress()).filter(|p| *p > 0.0 && *p < 1.0);
            let bar = match progress {
                Some(p) => Rect::from_min_max(pos2(rect.left() + 8.0, rect.bottom() - 2.5), pos2(rect.left() + 8.0 + (rect.width() - 16.0) * p.max(0.06), rect.bottom() - 0.5)),
                None => {
                    let t = ui.input(|i| i.time) as f32;
                    let w = rect.width() * 0.3;
                    let x = rect.left() + (t * 0.8).fract() * (rect.width() + w) - w;
                    Rect::from_min_max(pos2(x.max(rect.left() + 8.0), rect.bottom() - 2.5), pos2((x + w).min(rect.right() - 8.0), rect.bottom() - 0.5))
                }
            };
            if bar.width() > 0.0 {
                ui.painter().rect_filled(bar, 1.0, th.accent);
            }
        }
        self.address_suggestions(ui, rect, th);
    }

    /// Is this toolbar button shown?
    pub(super) fn tb(&self, key: &str) -> bool {
        self.store.settings.toolbar.split(',').any(|k| k == key)
    }

    /// Is it shown, and has it its place at this window's width?
    fn tb_here(&self, key: &str) -> bool {
        self.tb(key) && !self.folded.contains(&key)
    }

    /// Tick boxes for the toolbar buttons (toolbar right-click).
    pub(super) fn toolbar_menu(&mut self, ui: &mut Ui) {
        if toolbar_checkboxes(ui, &mut self.store.settings.toolbar) {
            self.store.save_settings();
        }
    }
}

/// The address in the field, `room` wide, when it is not being edited: the
/// two parts of `display_url`. When both do not fit, the path goes first (the
/// field ends it with "…", or leaves it out), then the scheme (a sign says
/// that it was http: `address_line`), then the beginning of the site's name:
/// its end, which says whose site it is, is always read. A port that would
/// leave little of the name leaves "…" in its place. A file's name and an
/// address without a site stay as they are.
fn address_in(painter: &egui::Painter, url: &str, full: bool, font: &FontId, room: f32) -> (String, String) {
    let width = |t: &str| painter.layout_no_wrap(t.to_string(), font.clone(), Color32::WHITE).size().x;
    let whole = display_url(url, full);
    // (a page made by a site, "blob:https://…", is of that site)
    let page = url.trim_start_matches("blob:");
    if page.len() < url.len() && width(&whole.0) <= room {
        return whole;
    }
    let (site, rest) = display_url(page, full);
    let Some(address) = crate::guard::parts_of(page).filter(|at| at.scheme != "file") else { return (site, rest) };
    // (with the "…" of a path cut short, which must not take the name's place)
    if width(&format!("{site}{rest}")) <= room || (!rest.is_empty() && width(&format!("{site}…")) + 1.0 <= room) {
        return (site, rest);
    }
    if width(&site) <= room {
        return (site, String::new());
    }
    let name = site.split_once("://").map_or(site.as_str(), |(_, name)| name);
    let cut = super::question::site_in(painter, name, font, room);
    // (a port does not take the place of the last letters of the name)
    let port = address.port.map(|p| format!(":{p}")).unwrap_or_default();
    if !port.is_empty() && cut.starts_with('…') && cut.chars().count() < NAME_READ + port.len() {
        let name = name.strip_suffix(&port).unwrap_or(name);
        return (super::question::site_in(painter, name, font, (room - width("…")).max(0.0)) + "…", String::new());
    }
    (cut, String::new())
}

/// How much of a name cut short is read, at least, before its port is.
const NAME_READ: usize = 30;

/// What stands before the address: how the page came.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Sign {
    None,
    /// A closed padlock: a certificate the system trusts.
    Trusted,
    /// A struck-out red one: the person went on despite an invalid
    /// certificate.
    NotTrusted,
    /// A struck-out grey one: over http, when the field has no room for the
    /// "http://" that says it.
    NotSecure,
}

impl Sign {
    fn of(secure: Option<bool>) -> Self {
        match secure {
            Some(true) => Sign::Trusted,
            Some(false) => Sign::NotTrusted,
            None => Sign::None,
        }
    }

    /// Its name, and the sentence the mouse shows over it.
    fn said(self) -> (&'static str, &'static str) {
        match self {
            Sign::None => ("", ""),
            Sign::Trusted => (tr("Connexion chiffrée"), tr("La connexion à ce site est chiffrée.")),
            Sign::NotTrusted => (tr("Certificat non valide"), tr("Le certificat de ce site n’est pas valide : vous avez choisi de continuer.")),
            Sign::NotSecure => (tr("Non sécurisé"), tr("La connexion à ce site n’est pas chiffrée (http) : ce que vous y écrivez peut être lu en chemin.")),
        }
    }

    /// The width it takes, with the space after it.
    fn width(self) -> f32 {
        if self == Sign::None {
            0.0
        } else {
            17.0
        }
    }
}

/// The room a line of the field has between its buttons, after its sign.
fn line_room(span: egui::Rangef, sign: Sign) -> f32 {
    (span.span() - 12.0 - sign.width()).max(0.0)
}

/// The address as the field says it in this room: the site in full colour,
/// the rest dimmed.
fn address_job(painter: &egui::Painter, url: &str, full: bool, font: FontId, room: f32, th: &Theme) -> egui::text::LayoutJob {
    let (site, rest) = address_in(painter, url, full, &font, room);
    let mut job = egui::text::LayoutJob::default();
    job.append(&site, 0.0, egui::TextFormat::simple(font.clone(), th.text));
    job.append(&rest, 0.0, egui::TextFormat::simple(font, th.sub));
    job
}

/// The address between the field's buttons, and the sign before it: `sign`,
/// or the one that says "http" when the address has lost its "http://".
fn address_line(painter: &egui::Painter, url: &str, full: bool, font: FontId, span: egui::Rangef, sign: Sign, th: &Theme) -> (egui::text::LayoutJob, Sign) {
    let job = address_job(painter, url, full, font.clone(), line_room(span, sign), th);
    let http = crate::guard::parts_of(url).is_some_and(|at| at.scheme == "http");
    if sign != Sign::None || !http || job.text.contains("http://") {
        return (job, sign);
    }
    (address_job(painter, url, full, font, line_room(span, Sign::NotSecure), th), Sign::NotSecure)
}

/// What the field says when it is not being edited, after its sign (its place
/// is given back): centred in the field, or beside it when its buttons
/// (outside `span`) are in the way.
fn paint_line(painter: &egui::Painter, field: Rect, span: egui::Rangef, mut job: egui::text::LayoutJob, col: Color32, sign: Sign, th: &Theme) -> Option<Rect> {
    // (a path too long for the pill ends with "…" instead of being cut in
    // the middle of a letter; a site's name keeps its end)
    let room = line_room(span, sign);
    job.wrap = egui::text::TextWrapping { max_width: room, max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    let g = painter.layout_job(job);
    let gw = g.size().x.min(room);
    let sign_w = sign.width();
    let x0 = (field.center().x - (gw + sign_w) / 2.0).min(span.max - 6.0 - gw - sign_w).max(span.min + 4.0);
    let r = Rect::from_center_size(pos2(x0 + 5.0, field.center().y), vec2(11.0, 11.0));
    let red = Color32::from_rgb(0xD9, 0x30, 0x25);
    if sign != Sign::None {
        icons::paint(painter, r, Icon::Lock, if sign == Sign::NotTrusted { red } else { th.sub });
    }
    if matches!(sign, Sign::NotTrusted | Sign::NotSecure) {
        painter.line_segment([r.left_bottom() + vec2(-1.0, 1.0), r.right_top() + vec2(1.0, -1.0)], Stroke::new(1.6, red));
    }
    let clip = Rect::from_min_max(pos2(x0 + sign_w, field.top()), pos2(x0 + sign_w + gw, field.bottom()));
    painter.with_clip_rect(clip).galley(pos2(clip.left(), field.center().y - g.size().y / 2.0), g, col);
    (sign != Sign::None).then_some(r)
}

/// The width the address field keeps in a narrow window: with less, the
/// buttons beside it leave it their place, then its own star and Reader's
/// button; and with less than `FIELD_NARROW`, those at the left of the bar.
const FIELD_LEAST: f32 = 260.0;
const FIELD_NARROW: f32 = 190.0;

/// The buttons that leave their place to the address, the first first, and
/// the width of the field under which they do.
const GIVE_PLACE: [(&str, f32); 14] = [
    ("memory", FIELD_LEAST),
    ("mobile", FIELD_LEAST),
    ("print", FIELD_LEAST),
    ("reading", FIELD_LEAST),
    ("bookmarks", FIELD_LEAST),
    ("newtab", FIELD_LEAST),
    ("summary", FIELD_LEAST),
    ("share", FIELD_LEAST),
    ("overview", FIELD_LEAST),
    ("downloads", FIELD_LEAST),
    ("star", FIELD_LEAST),
    ("forward", FIELD_NARROW),
    ("home", FIELD_NARROW),
    ("sidebar", FIELD_NARROW),
];

/// Which of these buttons (their name and width) go to the » menu when they
/// and the field have this much room; `tucked`: the menu is there already.
fn folded(buttons: &[(&'static str, f32)], room: f32, tucked: bool) -> Vec<&'static str> {
    let mut field = room - buttons.iter().map(|b| b.1).sum::<f32>();
    let mut gone = Vec::new();
    let mut menu = tucked;
    for (key, least) in GIVE_PLACE {
        let Some((_, width)) = buttons.iter().find(|b| b.0 == key) else { continue };
        // (the star gives no place to a field that would lose more to the menu)
        if field >= least || (key == "star" && !menu) {
            continue;
        }
        // (the memory in use is only told: it is not in the menu)
        if key != "memory" && !menu {
            menu = true;
            field -= 30.0;
        }
        field += width;
        gone.push(key);
    }
    gone
}

/// The address field's place, centred in the bar when the buttons on both
/// sides leave it there.
fn field_between(full: Rect, cy: f32, left_end: f32, right_start: f32) -> Rect {
    let want = (full.width() * 0.46).clamp(340.0, 760.0);
    let mut fl = full.center().x - want / 2.0;
    let mut fr = full.center().x + want / 2.0;
    if fl < left_end {
        fr += left_end - fl;
        fl = left_end;
    }
    fr = fr.min(right_start).max(fl + 120.0);
    Rect::from_min_max(pos2(fl, cy - 18.0), pos2(fr, cy + 18.0))
}

/// The address as the address bar shows it when not editing: the site part
/// and the rest. As other browsers show it: unless `full`, `https://`,
/// `www.` and a lone `/` are left out; the path is shown decoded
/// (`/wiki/Yaoundé`, not `/wiki/Yaound%C3%A9`). `http://` stays, as there
/// is no padlock to tell it.
pub(super) fn display_url(url: &str, full: bool) -> (String, String) {
    // A file of this computer: its name first, then the folder it is in —
    // the whole path, read from the left, showed only folders and lost the
    // name off the end of the bar.
    if let Some(u) = url::Url::parse(url).ok().filter(|u| u.scheme() == "file" && !full) {
        let path = percent_encoding::percent_decode_str(u.path()).decode_utf8().ok().filter(|d| !d.chars().any(|c| c.is_control())).map(|d| d.to_string()).unwrap_or_else(|| u.path().to_string());
        return match path.trim_end_matches('/').rsplit_once('/') {
            Some((folder, name)) if !name.is_empty() && !path.ends_with('/') => (name.to_string(), format!(" — {}", if folder.is_empty() { "/" } else { folder })),
            _ => (path, String::new()),
        };
    }
    let Some(at) = crate::guard::parts_of(url).filter(|_| !url.starts_with("blob:")) else { return (url.to_string(), String::new()) };
    let host = if full { &at.host } else { at.host.strip_prefix("www.").unwrap_or(&at.host) };
    let prefix = if full || at.scheme != "https" { format!("{}://", at.scheme) } else { String::new() };
    let port = at.port.map(|p| format!(":{p}")).unwrap_or_default();
    let mut rest = at.rest.clone();
    if !full && rest == "/" {
        rest.clear();
    }
    // decoded, unless that gives invisible characters (kept encoded then)
    let decoded = percent_encoding::percent_decode_str(&rest).decode_utf8().ok().filter(|d| !d.chars().any(|c| c.is_control())).map(|d| d.to_string());
    (format!("{prefix}{host}{port}"), decoded.unwrap_or(rest))
}

#[cfg(test)]
mod display_tests {
    use super::display_url;

    #[test]
    fn addresses_as_chrome_shows_them() {
        assert_eq!(display_url("https://www.example.com/", false), ("example.com".into(), "".into()));
        assert_eq!(display_url("https://fr.wikipedia.org/wiki/Yaound%C3%A9", false), ("fr.wikipedia.org".into(), "/wiki/Yaoundé".into()));
        assert_eq!(display_url("http://site.test:8080/a?b=1#c", false), ("http://site.test:8080".into(), "/a?b=1#c".into()));
        assert_eq!(display_url("https://www.example.com/", true), ("https://www.example.com".into(), "/".into()));
        assert_eq!(display_url("https://x.test/a%0Ab", false), ("x.test".into(), "/a%0Ab".into()));
        // a file: its name, then its folder
        assert_eq!(display_url("file:///home/ada/Documents/Re%C3%A7u.pdf", false), ("Reçu.pdf".into(), " — /home/ada/Documents".into()));
        assert_eq!(display_url("file:///notes.txt", false), ("notes.txt".into(), " — /".into()));
        assert_eq!(display_url("file:///home/ada/", false), ("/home/ada/".into(), "".into()));
        assert_eq!(display_url("file:///home/ada/a.txt", true), ("file:///home/ada/a.txt".into(), "".into()));
        // a name the `url` crate does not read is taken apart like the others
        assert_eq!(display_url("https://a@xn--0.evil.test:81/b%20c", false), ("xn--0.evil.test:81".into(), "/b c".into()));
    }
}

#[cfg(test)]
mod address_tests {
    use super::*;

    const LONG: &str = "accounts.google.com.signin.v2.identifier.session-7f3a9c21e5.continue.to.your.account.evil.example";
    /// Windows narrow and wide.
    const WIDTHS: [f32; 4] = [480.0, 560.0, 700.0, 1280.0];

    /// The address field in a window of this width, and what is free in it,
    /// with a new profile's buttons (some downloads done) and this much more
    /// (a profile's name, the person's own buttons).
    fn field(window: f32, more: f32) -> (Rect, egui::Rangef) {
        let full = Rect::from_min_size(pos2(0.0, 0.0), vec2(window, 52.0));
        // (between the window's buttons, and the profile and the menu)
        let (left, right) = (13.0 + super::super::capsule::WIDTH + 13.0, window - 12.0 - 40.0 - 32.0 - more);
        let width = |k: &str| match k {
            "memory" => 78.0,
            "sidebar" => 46.0,
            "star" => 0.0,
            _ => 36.0,
        };
        let buttons: Vec<_> = crate::store::TOOLBAR_BUTTONS.iter().filter(|(k, on)| *on && !matches!(*k, "reader" | "reload")).map(|(k, _)| (*k, width(k))).collect();
        let gone = folded(&buttons, right - left - 16.0, false);
        let taken = |at_left: bool| buttons.iter().filter(|(k, _)| !gone.contains(k) && matches!(*k, "sidebar" | "back" | "forward") == at_left).map(|b| b.1).sum::<f32>();
        let menu = if gone.iter().any(|k| *k != "memory") { 30.0 } else { 0.0 };
        let (left_end, right_start) = (left + taken(true) + 8.0, right - menu - taken(false) - 8.0);
        let r = field_between(full, 26.0, left_end, right_start);
        assert!(r.left() >= left_end && r.right() <= right_start + 0.1, "{window}: under the buttons");
        // (the star; reload, and the Reader's button)
        let star = !gone.contains(&"star");
        (r, egui::Rangef::new(r.left() + if star { 30.0 } else { 6.0 }, r.right() - if r.width() >= FIELD_LEAST { 58.0 } else { 32.0 }))
    }

    /// The letters seen in the field.
    fn read(window: f32, job: impl Fn(&egui::Painter, f32, &Theme) -> egui::text::LayoutJob) -> String {
        line(window, |p, span, th| (job(p, line_room(span, Sign::Trusted), th), Sign::Trusted)).0
    }

    /// The letters seen in the field, and the sign before them.
    fn line(window: f32, job: impl Fn(&egui::Painter, egui::Rangef, &Theme) -> (egui::text::LayoutJob, Sign)) -> (String, Sign) {
        let ctx = egui::Context::default();
        let th = theme(false, false);
        let (rect, span) = field(window, 0.0);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(window, 600.0))), ..Default::default() };
        let mut sign = (Sign::None, None);
        let mut out = ctx.run_ui(input, |ui| {
            let (job, before) = job(ui.painter(), span, &th);
            sign = (before, paint_line(ui.painter(), rect, span, job, th.text, before, &th));
        });
        out.textures_delta.clear();
        let mut seen = String::new();
        for s in out.shapes {
            if let egui::Shape::Text(t) = s.shape {
                let r = t.visual_bounding_rect();
                assert!(s.clip_rect.expand(1.0).contains_rect(r), "{window}: {r:?} cut by {:?}", s.clip_rect);
                assert!(span.min <= r.left() && r.right() <= span.max, "{window}: {r:?} over the buttons, outside {span:?}");
                // (the sign has its own place, inside the field)
                if let Some(sign) = sign.1 {
                    assert!(span.min <= sign.left() - 1.0 && sign.right() + 1.0 <= r.left(), "{window}: {sign:?} and {r:?}");
                }
                seen.extend(t.galley.rows.iter().flat_map(|row| row.glyphs.iter().map(|g| g.chr)));
            }
        }
        assert_eq!(sign.1.is_some(), sign.0 != Sign::None);
        (seen, sign.0)
    }

    /// The line of a page that came in this way.
    fn page_line(window: f32, url: &str, full: bool, secure: Option<bool>) -> (String, Sign) {
        line(window, |p, span, th| address_line(p, url, full, FontId::proportional(14.0), span, Sign::of(secure), th))
    }

    fn address(window: f32, url: &str, full: bool) -> String {
        read(window, |p, room, th| address_job(p, url, full, FontId::proportional(14.0), room, th))
    }

    #[test]
    fn the_end_of_a_long_name_is_in_the_field() {
        for w in WIDTHS {
            for full in [false, true] {
                for (url, end) in [
                    (format!("https://{LONG}/"), ".evil.example"),
                    (format!("https://{LONG}/accounts.google.com/a/long/way?continue=https://accounts.google.com/"), ".evil.example"),
                    (format!("http://{LONG}/"), ".evil.example"),
                    // (a port without its place leaves its sign)
                    (format!("https://{LONG}:60000/accounts.google.com"), if w > 700.0 { ".evil.example:60000" } else { ".evil.example…" }),
                    ("https://xn--accounts-google-com-signin-v2-identifier-session-nie.xn--compte--vrifier-maintenant-jec8w.xn--80ak6aa92e.com/a".to_string(), ".xn--80ak6aa92e.com"),
                    (format!("blob:https://{LONG}/0d0f7a5c-6d7d-4c1a-9a53-3a1b1f6a2c11"), ".evil.example"),
                    // names the `url` crate does not read
                    (format!("https://{LONG}.xn--0.evil.test/accounts.google.com/a/long/way"), ".xn--0.evil.test"),
                    (format!("https://accounts.google.com@{LONG}.xn--0.evil.test?accounts.google.com"), ".xn--0.evil.test"),
                    (format!("http://{LONG}.xn--0.evil.test"), ".xn--0.evil.test"),
                ] {
                    let seen = address(w, &url, full);
                    assert!(seen.starts_with('…') && seen.ends_with(end), "{w}: {seen:?} for {url}");
                }
            }
        }
        // whatever the window's width
        for w in (480..1600).step_by(7).map(|w| w as f32) {
            let seen = address(w, &format!("https://{LONG}/"), false);
            assert!(seen.ends_with(".evil.example"), "{w}: {seen:?}");
            // (a port is there whole, or its sign is)
            for site in [LONG, "accounts.google.com", "a.bank.example", "192.168.100.200"] {
                let seen = address(w, &format!("https://{site}:60000/"), false);
                assert!(seen.ends_with(":60000") || seen.ends_with('…'), "{w}: {seen:?}");
                assert!(seen.contains(&site[site.len() - 13..]), "{w}: {seen:?}");
            }
        }
    }

    #[test]
    fn a_page_over_http_says_so_when_its_scheme_has_no_room() {
        let path = "a/rather/long/way/to/a/page/of/this/site/which/fits/in/no/window/".repeat(3);
        for w in WIDTHS {
            for full in [false, true] {
                for url in [format!("http://{LONG}/"), format!("http://{LONG}:8080/{path}"), format!("http://xn--0.{LONG}/")] {
                    let (seen, sign) = page_line(w, &url, full, None);
                    assert_eq!(sign, Sign::NotSecure, "{w}: {seen:?}");
                    assert!(seen.starts_with('…'), "{w}: {seen:?}");
                }
                // (it is read there, whatever goes with it)
                for url in ["http://10.0.0.1/".to_string(), format!("http://site.test/{path}")] {
                    let (seen, sign) = page_line(w, &url, full, None);
                    assert!(seen.starts_with("http://") && sign == Sign::None, "{w}: {seen:?} {sign:?}");
                }
                // the others keep the sign of how they came, or none
                for (secure, sign) in [(Some(true), Sign::Trusted), (Some(false), Sign::NotTrusted), (None, Sign::None)] {
                    assert_eq!(page_line(w, &format!("https://{LONG}/"), full, secure).1, sign);
                }
            }
        }
        // one or the other, whatever the window's width
        for w in (480..1600).step_by(3).map(|w| w as f32) {
            for site in [LONG, "nas-of-the-house.home.arpa:8080", "accounts.google.com:60000"] {
                let (seen, sign) = page_line(w, &format!("http://{site}/"), false, None);
                assert_eq!(sign == Sign::None, seen.starts_with("http://"), "{w}: {seen:?} {sign:?}");
            }
        }
    }

    #[test]
    fn a_path_is_cut_before_the_name() {
        let path = "a/rather/long/way/to/a/page/of/this/site/which/fits/in/no/window/".repeat(3);
        for w in WIDTHS {
            for (url, site) in [
                (format!("https://www.example.com/{path}"), "example.com"),
                (format!("https://site.example:8443/{path}"), "site.example:8443"),
                (format!("https://192.168.100.200:8080/{path}"), "192.168.100.200:8080"),
                (format!("https://xn--caf-dma.example/{path}"), "xn--caf-dma.example"),
            ] {
                let seen = address(w, &url, false);
                assert!(seen.starts_with(site) && (seen.ends_with('…') || seen == site), "{w}: {seen:?} for {url}");
            }
        }
        // (nothing is lost of an address that has its place)
        assert_eq!(address(1280.0, "https://www.example.com/a?b=1", false), "example.com/a?b=1");
        assert_eq!(address(1280.0, "https://www.example.com/a?b=1", true), "https://www.example.com/a?b=1");
        assert_eq!(address(480.0, "http://10.0.0.1/", false), "http://10.0.0.1");
    }

    #[test]
    fn a_file_and_an_address_without_a_site_stay_as_they_were() {
        for w in WIDTHS {
            for url in [
                "file:///home/ada/Documents/a-rather-long-folder/another-one/and-yet-another/A letter to somebody.pdf",
                "about:blank",
                "about:srcdoc",
                "data:text/plain,accounts.google.com.signin.v2.identifier.session.continue.to.your.account",
            ] {
                let before = read(w, |_, _, th| {
                    let (site, rest) = display_url(url, false);
                    let mut job = egui::text::LayoutJob::default();
                    job.append(&site, 0.0, egui::TextFormat::simple(FontId::proportional(14.0), th.text));
                    job.append(&rest, 0.0, egui::TextFormat::simple(FontId::proportional(14.0), th.sub));
                    job
                });
                assert_eq!(address(w, url, false), before, "{w}");
            }
        }
    }

    #[test]
    fn buttons_leave_their_place_to_the_address_in_a_narrow_window() {
        for w in WIDTHS {
            // (with a profile's name, or two buttons of the person's own;
            // Sanaga's window is not narrower than 560)
            for more in [0.0, 72.0].into_iter().filter(|more| w >= 560.0 || *more == 0.0) {
                let (field, span) = field(w, more);
                assert!(field.width() >= if w < 700.0 { 170.0 } else { FIELD_LEAST }, "{w}, {more}: {}", field.width());
                assert!(line_room(span, Sign::Trusted) >= 100.0, "{w}, {more}: {}", line_room(span, Sign::Trusted));
            }
        }
        let buttons = [("sidebar", 46.0), ("back", 36.0), ("forward", 36.0), ("star", 0.0), ("memory", 78.0), ("mobile", 36.0), ("share", 36.0)];
        let with = |field: f32| field + buttons.iter().map(|b| b.1).sum::<f32>();
        assert!(folded(&buttons, with(260.0), false).is_empty());
        // (what is only told goes first, without a menu for it)
        assert_eq!(folded(&buttons, with(259.0), false), ["memory"]);
        assert_eq!(folded(&buttons, with(175.0), false), ["memory", "mobile", "share"]);
        assert_eq!(folded(&buttons, with(100.0), true), ["memory", "mobile", "share", "star"]);
        assert_eq!(folded(&buttons, with(20.0), true), ["memory", "mobile", "share", "star", "forward"]);
        assert_eq!(folded(&buttons, 0.0, true), ["memory", "mobile", "share", "star", "forward", "sidebar"]);
        // (the star alone is not worth a menu)
        assert!(folded(&[("star", 0.0)], 200.0, false).is_empty());
    }
}
