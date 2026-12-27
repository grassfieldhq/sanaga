//! Features found in Chrome that complete Sanaga: memory saver (sleeping
//! tabs), tab search, site permissions, clearing browsing data, saving a page,
//! the page's QR code, address-bar shortcuts and calculator.

use super::chrome::site_badge;
use super::chrome::Fit as _;
use super::question::{self, Question};
use super::*;
use crate::icons::Icon;
use eframe::egui::{Align, Align2, Color32, Layout, Margin, RichText, Sense, TextEdit};
use gtk::glib::prelude::*;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::rc::Rc;
use webkit6::prelude::*;

/// A site asking for the camera, microphone, location or notifications.
pub(super) struct PermAsk {
    pub tab: u64,
    pub site: String,
    pub kind: &'static str,
    pub req: webkit6::PermissionRequest,
    /// For "storage": the site asking to use its cookies inside this page.
    pub asking: String,
    /// The page that asks, and the one its view shows now (each page a view
    /// opens has the next number): another page, even of the same site, did
    /// not ask.
    pub page: u32,
    pub shown: Rc<Cell<u32>>,
}

/// A site that wants to start downloads by itself, waiting for the answer.
pub(super) struct DownloadAsk {
    /// The tab it asks in: the question is shown there only (0: a view that
    /// is no tab, asked wherever the person is).
    pub tab: u64,
    pub site: String,
    /// The downloads waiting (see `page::answer_downloads`; none for the
    /// light engine's, which wait in `light_download_pending`).
    pub asks: Vec<u64>,
}

/// The page of tab `tab` is no longer there — the tab closed (`now` is None)
/// or shows the page `now` of another site: the questions it asked are over,
/// answered no. (Another page of the same site ends a permission's question
/// too: `PermAsk::is_over`.)
pub(super) fn leave_questions(perms: &mut Vec<PermAsk>, downloads: &mut Vec<DownloadAsk>, tab: u64, now: Option<&str>) {
    let host = now.map(crate::guard::host_of);
    perms.retain(|a| {
        let over = a.tab == tab && host.as_ref().is_none_or(|h| *h != crate::guard::host_of(&a.site));
        if over {
            a.req.deny();
        }
        !over
    });
    downloads.retain(|q| {
        let over = q.tab == tab && host.as_ref().is_none_or(|h| *h != q.site);
        if over {
            crate::page::answer_downloads(&q.asks, false);
        }
        !over
    });
}

pub(super) type PermQueue = Rc<RefCell<VecDeque<PermAsk>>>;

impl PermAsk {
    /// The page that asked is no longer the one shown.
    fn is_over(&self) -> bool {
        self.page != self.shown.get()
    }

    /// The name the answer is remembered under. A site's cookies inside
    /// another page ("storage") are remembered for that site only: one
    /// "always allow" for a comment box did not let every other site
    /// embedded in the same page use its cookies there.
    fn remembered_kind(&self) -> String {
        if self.kind == "storage" {
            let asking: String = self.asking.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '.' || *c == '-').collect();
            format!("storage:{}", asking.to_ascii_lowercase())
        } else {
            self.kind.to_string()
        }
    }
}

pub(super) fn kind_label(kind: &str) -> &'static str {
    // ("storage:site": the cookies of one site embedded in the page)
    let kind = if kind.starts_with("storage:") { "storage" } else { kind };
    match kind {
        "camera" => tr("votre caméra"),
        "micro" => tr("votre micro"),
        "camera+micro" => tr("votre caméra et votre micro"),
        "location" => tr("votre position"),
        "screen" => tr("votre écran (partage d’écran)"),
        "notifications" => tr("vous envoyer des notifications"),
        "storage" => tr("ses cookies sur ce site (connexion)"),
        _ => tr("un accès"),
    }
}

use crate::guard::sign_in_provider;

/// Listen to WebKit's permission requests for one tab.
pub(super) fn watch_permissions(w: &crate::page::PageView, tab: u64, queue: PermQueue, ctx: egui::Context) {
    let shown = Rc::new(Cell::new(0u32));
    let page = shown.clone();
    w.webview().connect_load_changed(move |_, ev| {
        if ev == webkit6::LoadEvent::Committed {
            page.set(page.get().wrapping_add(1));
        }
    });
    w.webview().connect_permission_request(move |wv, req| {
        let kind: &'static str = if let Some(m) = req.downcast_ref::<webkit6::UserMediaPermissionRequest>() {
            // (sharing the screen in a call: asked each time, never
            // remembered — it used to be refused without a word)
            if webkit6::functions::user_media_permission_is_for_display_device(m) {
                "screen"
            } else {
                match (m.is_for_video_device(), m.is_for_audio_device()) {
                    (true, true) => "camera+micro",
                    (true, false) => "camera",
                    (false, true) => "micro",
                    _ => return false,
                }
            }
        } else if req.is::<webkit6::GeolocationPermissionRequest>() {
            "location"
        } else if req.is::<webkit6::NotificationPermissionRequest>() {
            "notifications"
        } else if req.is::<webkit6::PointerLockPermissionRequest>() {
            // games (Krunker, 3D viewers): the mouse turns the view, as in
            // Chrome
            req.allow();
            return true;
        } else if let Some(s) = req.downcast_ref::<webkit6::WebsiteDataAccessPermissionRequest>() {
            // a frame of another site (a sign-in button) asks for its cookies
            // (Storage Access, after a click): sign-in services get them,
            // other sites are asked about, as in Safari
            let asking = s.requesting_domain().map(|d| d.to_string()).unwrap_or_default();
            if sign_in_provider(&asking) {
                req.allow();
                return true;
            }
            let site = crate::guard::origin_of(&crate::page::shown_uri(wv));
            queue.borrow_mut().push_back(PermAsk { tab, site, kind: "storage", req: req.clone(), asking, page: shown.get(), shown: shown.clone() });
            ctx.request_repaint();
            return true;
        } else {
            return false; // anything else: WebKit's default (refused)
        };
        // (the page that asks is the one shown: while another page is on
        // its way, the view's address is already that one's, and its
        // "always allow" would answer for the page being left)
        let site = crate::guard::origin_of(&crate::page::shown_uri(wv));
        queue.borrow_mut().push_back(PermAsk { tab, site, kind, req: req.clone(), asking: String::new(), page: shown.get(), shown: shown.clone() });
        ctx.request_repaint();
        true
    });
}

/// Address-bar shortcuts: "w sanaga", "yt musique", "m Douala"...
pub fn keyword_search(q: &str) -> Option<(String, String)> {
    let (k, rest) = q.trim().split_once(' ')?;
    let rest = rest.trim();
    if rest.is_empty() {
        return None;
    }
    let enc: String = url::form_urlencoded::byte_serialize(rest.as_bytes()).collect();
    let (base, name) = match k.to_lowercase().as_str() {
        "w" | "wiki" => (wiki_search(), "Wikipédia"),
        "yt" => ("https://www.youtube.com/results?search_query=", "YouTube"),
        "g" => ("https://www.google.com/search?q=", "Google"),
        "b" => ("https://www.bing.com/search?q=", "Bing"),
        "dd" => ("https://html.duckduckgo.com/html/?q=", "DuckDuckGo"),
        "m" | "carte" => ("https://www.openstreetmap.org/search?query=", "OpenStreetMap"),
        "tr" => (translate_text(), tr("Traduction")),
        "gh" => ("https://github.com/search?q=", "GitHub"),
        _ => return None,
    };
    Some((format!("{base}{enc}"), name.to_string()))
}

fn wiki_search() -> &'static str {
    match crate::i18n::language() {
        "en" => "https://en.wikipedia.org/w/index.php?search=",
        "es" => "https://es.wikipedia.org/w/index.php?search=",
        "pt" => "https://pt.wikipedia.org/w/index.php?search=",
        "de" => "https://de.wikipedia.org/w/index.php?search=",
        _ => "https://fr.wikipedia.org/w/index.php?search=",
    }
}

fn translate_text() -> &'static str {
    match crate::i18n::language() {
        "en" => "https://translate.google.com/?sl=auto&tl=en&text=",
        "es" => "https://translate.google.com/?sl=auto&tl=es&text=",
        "pt" => "https://translate.google.com/?sl=auto&tl=pt&text=",
        "de" => "https://translate.google.com/?sl=auto&tl=de&text=",
        _ => "https://translate.google.com/?sl=auto&tl=fr&text=",
    }
}

/// The longest text the address bar's calculator reads.
const MAX_SUM: usize = 256;

/// A small calculator for the address bar: "12*(3+4)", "2^10", "15% * 80".
pub fn calculate(q: &str) -> Option<f64> {
    let s: String = q.trim().trim_start_matches('=').replace(',', ".").replace('×', "*").replace('÷', "/").chars().filter(|c| !c.is_whitespace()).collect();
    // (a sum someone types is short; brackets and minus signs are read one
    // inside the other, so a pasted text of thousands of them would use up
    // the stack and end Sanaga)
    if s.is_empty() || s.len() > MAX_SUM || !s.chars().any(|c| "+-*/^%".contains(c)) || !s.chars().all(|c| c.is_ascii_digit() || "+-*/^%.()".contains(c)) {
        return None;
    }
    let b = s.as_bytes();
    let mut i = 0;
    let v = expr(b, &mut i)?;
    (i == b.len() && v.is_finite()).then_some(v)
}

fn expr(b: &[u8], i: &mut usize) -> Option<f64> {
    let mut v = term(b, i)?;
    while *i < b.len() && (b[*i] == b'+' || b[*i] == b'-') {
        let op = b[*i];
        *i += 1;
        let r = term(b, i)?;
        v = if op == b'+' { v + r } else { v - r };
    }
    Some(v)
}

fn term(b: &[u8], i: &mut usize) -> Option<f64> {
    let mut v = power(b, i)?;
    while *i < b.len() && (b[*i] == b'*' || b[*i] == b'/') {
        let op = b[*i];
        *i += 1;
        let r = power(b, i)?;
        v = if op == b'*' { v * r } else { v / r };
    }
    Some(v)
}

fn power(b: &[u8], i: &mut usize) -> Option<f64> {
    let base = factor(b, i)?;
    if *i < b.len() && b[*i] == b'^' {
        *i += 1;
        let e = power(b, i)?;
        return Some(base.powf(e));
    }
    Some(base)
}

fn factor(b: &[u8], i: &mut usize) -> Option<f64> {
    if *i >= b.len() {
        return None;
    }
    if b[*i] == b'-' {
        *i += 1;
        return factor(b, i).map(|v| -v);
    }
    let mut v = if b[*i] == b'(' {
        *i += 1;
        let v = expr(b, i)?;
        if *i >= b.len() || b[*i] != b')' {
            return None;
        }
        *i += 1;
        v
    } else {
        let start = *i;
        while *i < b.len() && (b[*i].is_ascii_digit() || b[*i] == b'.') {
            *i += 1;
        }
        std::str::from_utf8(&b[start..*i]).ok()?.parse::<f64>().ok()?
    };
    if *i < b.len() && b[*i] == b'%' {
        *i += 1;
        v /= 100.0;
    }
    Some(v)
}

pub fn format_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.10}");
        s.trim_end_matches('0').trim_end_matches('.').replace('.', ",")
    }
}

/// A site's line in a list: its name (with its icon when it is known by its
/// address), what is kept of it, and a button at its end. A long name takes a
/// little less than half of the line and keeps its end; the rest goes on
/// under itself before it reaches the button. True when it is pressed.
fn site_line(ui: &mut Ui, th: &Theme, address: Option<&str>, site: &str, kept: &str, button: &str) -> bool {
    let mut pressed = false;
    ui.horizontal(|ui| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        let taken = ui.painter().layout_no_wrap(button.to_string(), font, th.text).size().x + 2.0 * ui.spacing().button_padding.x;
        let room = (ui.available_width() - taken - 2.0 * ui.spacing().item_spacing.x - 8.0).max(0.0);
        ui.allocate_ui_with_layout(vec2(room, ui.spacing().interact_size.y), Layout::left_to_right(Align::Center), |ui| {
            if let Some(address) = address {
                let (badge, _) = ui.allocate_exact_size(vec2(18.0, 22.0), Sense::hover());
                site_badge(ui.painter(), badge.center(), 8.0, address, site);
            }
            let font = egui::TextStyle::Body.resolve(ui.style());
            let name = question::site_in(ui.painter(), site, &font, ui.available_width() * 0.45);
            ui.label(RichText::new(name).color(th.text));
            ui.add(egui::Label::new(RichText::new(kept).color(th.sub)).wrap());
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| pressed = ui.button(button).clicked());
    });
    pressed
}

impl Sanaga {
    /// Memory saver: tabs left alone for a while are put to sleep (their page
    /// is closed and reloaded when you come back), like Chrome's.
    pub(super) fn memory_saver_step(&mut self, now: f64) {
        let active = self.active;
        let split = self.split;
        if let Some(req) = self.tabs.get_mut(active).and_then(|t| t.lite_pending.take()) {
            let private = self.tabs[active].private;
            self.tabs[active].loading = true;
            let agent = if private { &self.private_agent } else { &self.agent }.for_address(&req.url);
            net::fetch_page(agent, req, self.tx.clone(), self.ctx.clone());
        }
        let mut source_again = None;
        if let Some(t) = self.tabs.get_mut(active) {
            // a tab shown again counts as a revisit (a tab often come back
            // to is kept awake)
            if t.id != self.saver_last_tab {
                if t.last_active > 0.0 {
                    t.revisits = t.revisits.saturating_add(1);
                }
                self.saver_last_tab = t.id;
            }
            t.last_active = now;
            if t.sleeping && matches!(t.view, View::Web) && t.web.is_none() && t.web_pending.is_none() {
                t.sleeping = false;
                if t.url().starts_with("view-source:") {
                    // (a page's source is made by Sanaga: asked for again
                    // below, the engine cannot open that address itself)
                    source_again = Some(t.url().to_string());
                } else {
                    t.loading = true;
                    t.web_pending = Some(t.url().to_string());
                    // (woken from sleep: not a new request of the person's)
                    t.web_by_person = false;
                }
            }
        }
        if let Some(url) = source_again {
            self.navigate(active, url, None, false);
        }
        // (minutes before an inactive tab sleeps, most pages kept running at
        // once, revisits above which the timer leaves a tab awake). Three
        // levels: 6 h, 4 h and 2 h, revisits 5 / 15 / 15. The energy saver
        // mode: 5 min.
        let (minutes, cap, max_revisits) = if self.low_power_active() {
            (5.0, 3, u32::MAX)
        } else {
            match self.store.settings.memory_saver {
                1 => (360.0, 12, 5),
                2 => (240.0, 6, 15),
                3 => (120.0, 3, 15),
                _ => return,
            }
        };
        let mut running: Vec<(f64, usize)> = Vec::new();
        for (i, t) in self.tabs.iter_mut().enumerate() {
            // never asleep: the tab shown, a page playing sound, a call (camera
            // or micro on), a pinned tab (mail, chat…), a form being filled in
            let calling = t.web.as_ref().is_some_and(|w| {
                let v = w.webview();
                v.camera_capture_state() != webkit6::MediaCaptureState::None || v.microphone_capture_state() != webkit6::MediaCaptureState::None
            });
            // (nor the two tabs of a split view)
            if i == active || t.web.is_none() || t.audio || calling || t.pinned || t.form_dirty || split.is_some_and(|(a, b)| t.id == a || t.id == b) {
                continue;
            }
            if t.last_active > 0.0 && now - t.last_active > minutes * 60.0 && t.revisits <= max_revisits {
                put_to_sleep(t);
            } else {
                running.push((t.last_active, i));
            }
        }
        // too many pages running: the ones seen longest ago go to sleep now
        if running.len() + 1 > cap {
            running.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let extra = running.len() + 1 - cap;
            for &(_, i) in running.iter().take(extra) {
                put_to_sleep(&mut self.tabs[i]);
            }
        }
    }

    /// Answer queued permission requests from remembered choices; the others
    /// wait for the person, each in its own tab.
    pub(super) fn permission_step(&mut self) {
        loop {
            let Some(ask) = self.perm_queue.borrow_mut().pop_front() else { break };
            let Some(private) = self.tabs.iter().find(|t| t.id == ask.tab && !ask.is_over()).map(|t| t.private) else {
                ask.req.deny();
                continue;
            };
            // (sharing the screen is never answered from memory, nor a page
            // of no site: another one of them is not the same)
            let remembered = if ask.kind == "screen" || ask.site.is_empty() { None } else { self.store.permission(&ask.site, &ask.remembered_kind()) };
            match remembered {
                Some(true) => ask.req.allow(),
                Some(false) => ask.req.deny(),
                // notification requests: refused quietly unless the person
                // lets sites ask (Settings › Privacy)
                None if ask.kind == "notifications" && !self.store.settings.notif_prompts => {
                    ask.req.deny();
                    // (a private tab's site is not named over another tab)
                    if !private || self.tabs[self.active].id == ask.tab {
                        self.notice = Some((tf("Notifications de {} bloquées (Réglages › Confidentialité).", &[&site_said(&ask.site)]), self.ctx.input(|i| i.time)));
                    }
                }
                None => self.perm_asks.push(ask),
            }
        }
        // (a page that ended — its tab asleep, or showing something else or
        // the next page — no longer waits for an answer)
        let tabs = &self.tabs;
        self.perm_asks.retain(|a| {
            let there = !a.is_over() && tabs.iter().any(|t| t.id == a.tab && t.web.is_some());
            if !there {
                a.req.deny();
            }
            there
        });
    }

    /// The question of the page in front, when it asks one: a question is
    /// shown on its own tab only, never over another site's page.
    fn permission_shown(&self) -> Option<usize> {
        let t = self.tabs.get(self.active).filter(|t| matches!(t.view, View::Web))?;
        self.perm_asks.iter().position(|a| a.tab == t.id)
    }

    pub(super) fn permission_bar_visible(&self) -> bool {
        self.permission_shown().is_some()
    }

    pub(super) fn permission_bar(&mut self, ui: &mut Ui, th: &Theme) {
        let Some(at) = self.permission_shown() else { return };
        let ask = &self.perm_asks[at];
        // (a private tab's answers are for this time only — the site's name
        // would stay on the disk —, and those to a page of no site: no other
        // answer is offered)
        let private = self.tabs.get(self.active).is_some_and(|t| t.private) || ask.site.is_empty();
        let names = if ask.kind == "storage" { vec![ask.asking.clone(), site_said(&ask.site)] } else { vec![site_said(&ask.site)] };
        let sentence = |names: &[String]| match ask.kind {
            "storage" => tf("{} souhaite utiliser ses cookies sur {} (souvent pour vous connecter).", &[&names[0], &names[1]]),
            "notifications" => tf("{} souhaite vous envoyer des notifications.", &[&names[0]]),
            kind => tf("{} souhaite accéder à {}.", &[&names[0], &kind_label(kind)]),
        };
        let mut answers = vec![(tr("Bloquer").to_string(), false), (tr("Autoriser cette fois").to_string(), false)];
        if ask.kind != "screen" && !private {
            answers.push((tr("Toujours autoriser").to_string(), true));
        }
        // (allow, remember)
        let answer = question::bar(ui, th, "permbar", &Question { icon: Icon::Shield, names: &names, sentence: &sentence, answers: &answers }).map(|k| [(false, true), (true, false), (true, true)][k]);
        if let Some((allow, remember)) = answer {
            let ask = self.perm_asks.remove(at);
            if allow {
                ask.req.allow();
            } else {
                ask.req.deny();
            }
            if remember && !private && ask.kind != "screen" {
                self.store.set_permission(&ask.site, &ask.remembered_kind(), Some(allow));
            }
        }
    }

    /// The question about downloads to show now: the page's in front.
    pub(super) fn download_ask_shown(&self) -> Option<usize> {
        let shown = self.tabs.get(self.active).map(|t| t.id)?;
        self.download_asks.iter().position(|q| q.tab == shown || q.tab == 0)
    }

    /// The question when a site starts a download by itself, or
    /// several at once: allowed, its downloads go on (and the site may
    /// download until Sanaga quits); refused, they are cancelled.
    pub(super) fn download_ask_bar(&mut self, ui: &mut Ui, th: &Theme) {
        let Some(at) = self.download_ask_shown() else { return };
        let site = self.download_asks[at].site.clone();
        let sentence = |names: &[String]| tf("Voulez-vous autoriser les téléchargements sur « {} » ?", &[&names[0]]);
        let answers = [(tr("Ne pas autoriser").to_string(), false), (tr("Autoriser").to_string(), true)];
        let answer = question::bar(ui, th, "downloadaskbar", &Question { icon: Icon::Shield, names: std::slice::from_ref(&site), sentence: &sentence, answers: &answers }).map(|k| k == 1);
        if let Some(allow) = answer {
            let asked = self.download_asks.remove(at);
            crate::page::answer_downloads(&asked.asks, allow);
            // the light engine's: fetched again, now allowed (or dropped)
            let (mine, rest): (Vec<_>, Vec<_>) = std::mem::take(&mut self.light_download_pending).into_iter().partition(|(s, _, req)| *s == site && req.tab == asked.tab);
            self.light_download_pending = rest;
            for (site, private, req) in mine {
                if allow {
                    if !self.light_download_sites.iter().any(|(p, s)| *p == private && *s == site) {
                        self.light_download_sites.push((private, site));
                    }
                    let agent = if private { &self.private_agent } else { &self.agent }.for_address(&req.url);
                    net::fetch_page(agent, req, self.tx.clone(), self.ctx.clone());
                }
            }
        }
    }

    /// Ctrl+S: keep a copy of the page (one .mhtml file) in Téléchargements.
    pub(super) fn save_page(&mut self) {
        let t = &self.tabs[self.active];
        let Some(w) = t.web.as_ref().filter(|_| matches!(t.view, View::Web)) else {
            self.notice = Some((tr("Enregistrer la page fonctionne avec le moteur WebKit.").into(), self.ctx.input(|i| i.time)));
            return;
        };
        let name: String = t.title().chars().map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' { c } else { '_' }).collect();
        let name = if name.trim().is_empty() { "page".to_string() } else { name.trim().chars().take(80).collect() };
        let path = net::download_path_named(&format!("{name}.mhtml"));
        let tx = self.web_tx.clone();
        let (p2, private) = (path.clone(), t.private);
        w.webview().save_to_file(&webkit6::gio::File::for_path(&path), webkit6::SaveMode::Mhtml, None::<&webkit6::gio::Cancellable>, move |res| {
            let _ = tx.send(web::WebEvent::DownloadDone { url: String::new(), path: Some(p2), ok: res.is_ok(), private });
        });
        self.notice = Some((tf("Page enregistrée dans {}", &[&path.display()]), self.ctx.input(|i| i.time)));
    }

    /// Erase history and site data for a period (seconds; 0 = all time).
    pub(super) fn clear_browsing_data(&mut self, period: u64, history: bool, cookies: bool, cache: bool) {
        let since = if period == 0 { 0 } else { crate::store::now().saturating_sub(period) };
        if history {
            // (the assistant's conversations of the period go with the
            // history — their file opened on the thread when the window
            // has not opened it yet: it waits for the disk)
            let (chats, dir) = (self.chats.clone(), self.store.data_dir().cloned());
            self.off_thread(move || crate::chats::clear_period(chats, dir.as_deref(), since), |_, ()| {});
            if let Some(a) = self.assistant.as_mut() {
                a.id = None;
            }
            // (the links coloured as visited follow the history: see `follow_visited`)
            self.visited.clear();
            self.store.forget_downloads(since);
        }
        // The sites visited in that period are asked of the history before
        // their visits are forgotten: their cookies are the ones to remove
        // (see `clear_site_data`). Asked, and the visits forgotten, off the
        // window's thread; the rest follows when the answer is there.
        let hist = self.store.history.clone();
        let by_site = period != 0 && cookies;
        self.off_thread(
            move || {
                let visited = if by_site { hist.sites_since(since) } else { Default::default() };
                if history {
                    hist.clear_since(since);
                }
                visited
            },
            move |app, visited| app.clear_site_data(period, cookies, cache, visited),
        );
    }

    /// The second half of `clear_browsing_data`: cookies, site data and
    /// cache. `visited`: the sites visited in the period.
    fn clear_site_data(&mut self, period: u64, cookies: bool, cache: bool, visited: HashSet<String>) {
        let mut types = webkit6::WebsiteDataTypes::empty();
        if cookies {
            types |= webkit6::WebsiteDataTypes::COOKIES
                | webkit6::WebsiteDataTypes::LOCAL_STORAGE
                | webkit6::WebsiteDataTypes::SESSION_STORAGE
                | webkit6::WebsiteDataTypes::INDEXEDDB_DATABASES
                | webkit6::WebsiteDataTypes::SERVICE_WORKER_REGISTRATIONS
                | webkit6::WebsiteDataTypes::DOM_CACHE;
        }
        if cache {
            types |= webkit6::WebsiteDataTypes::MEMORY_CACHE | webkit6::WebsiteDataTypes::DISK_CACHE;
        }
        if !types.is_empty() {
            // This window's own data (the profile's, or a guest window's),
            // and each container's. It used to be whatever the first tab
            // with a page happened to use: with a private or a container
            // tab first, the profile kept its cookies and cache while the
            // message said they were gone; containers were never cleared.
            self.ensure_engine();
            let mut sessions: Vec<webkit6::NetworkSession> = self.web_context.iter().map(|e| e.session.clone()).collect();
            if let Some(base) = &self.web_dir {
                for c in &self.store.containers {
                    let dir = base.join("containers").join(super::containers::folder_name(&c.name));
                    // (a container never used has nothing, and no folder yet)
                    if dir.is_dir() {
                        sessions.push(crate::page::profile_context(&dir).session);
                    }
                }
            }
            let span = glib_timespan(period);
            for dm in sessions.iter().filter_map(|s| s.website_data_manager()) {
                if period == 0 || !cookies {
                    dm.clear(types, span, None::<&webkit6::gio::Cancellable>, |_| {});
                    continue;
                }
                // The engine cannot remove cookies "since a time" (it says
                // so, and removes none): for a period, the cookies and site
                // data of the sites visited in it are removed, site by
                // site. They used to stay, under "Browsing data cleared".
                let cache = types & (webkit6::WebsiteDataTypes::MEMORY_CACHE | webkit6::WebsiteDataTypes::DISK_CACHE);
                if !cache.is_empty() {
                    dm.clear(cache, span, None::<&webkit6::gio::Cancellable>, |_| {});
                }
                let of_sites = types & !cache;
                let (dm2, visited) = (dm.clone(), visited.clone());
                dm.fetch(of_sites, None::<&webkit6::gio::Cancellable>, move |found| {
                    let Ok(found) = found else { return };
                    // (a record is named after its site: "example.org" for
                    // www.example.org and accounts.example.org alike)
                    let theirs: Vec<webkit6::WebsiteData> =
                        found.into_iter().filter(|d| d.name().is_some_and(|n| visited.iter().any(|h| h == n.as_str() || h.ends_with(&format!(".{n}")) || n.ends_with(&format!(".{h}"))))).collect();
                    if !theirs.is_empty() {
                        let list: Vec<&webkit6::WebsiteData> = theirs.iter().collect();
                        dm2.remove(of_sites, &list, None::<&webkit6::gio::Cancellable>, |_| {});
                    }
                });
            }
        }
        self.notice = Some((tr("Données de navigation effacées.").into(), self.ctx.input(|i| i.time)));
    }

    pub(super) fn page_clear_data(&mut self, ui: &mut Ui, th: &Theme) {
        let mut go = false;
        let periods = [
            (3600u64, tr("La dernière heure")),
            (86_400, tr("Les dernières 24 heures")),
            (7 * 86_400, tr("Les 7 derniers jours")),
            (28 * 86_400, tr("Les 4 dernières semaines")),
            (0, tr("Depuis toujours")),
        ];
        super::pages::centered_column(ui, |ui| {
            super::pages::page_title(ui, th, tr("Effacer les données de navigation"));
            Frame::new().fill(th.card).corner_radius(CornerRadius::same(12)).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(tr("Période"));
                    let current = periods.iter().find(|p| p.0 == self.clear_period).map(|p| p.1).unwrap_or(tr("La dernière heure"));
                    egui::ComboBox::from_id_salt("clear-period").selected_text(current).width(230.0).show_ui(ui, |ui| {
                        for (v, l) in periods {
                            ui.selectable_value(&mut self.clear_period, v, l);
                        }
                    });
                });
                ui.add_space(8.0);
                ui.checkbox(&mut self.clear_history, tr("Historique de navigation et téléchargements"));
                ui.checkbox(&mut self.clear_cookies, tr("Cookies et données des sites (vous serez déconnecté de la plupart des sites)"));
                ui.checkbox(&mut self.clear_cache, tr("Images et fichiers en cache"));
                ui.add_space(10.0);
                let b = egui::Button::new(RichText::new(tr("Effacer les données")).color(Color32::WHITE)).fill(Color32::from_rgb(0xD0, 0x40, 0x30));
                if ui.add(b).clicked() {
                    go = true;
                }
            });
            ui.add_space(8.0);
            ui.label(RichText::new(tr("Les mots de passe, favoris et la liste de lecture ne sont pas touchés.")).size(12.0).color(th.sub));
        });
        if go {
            let (p, h, c, k) = (self.clear_period, self.clear_history, self.clear_cookies, self.clear_cache);
            self.clear_browsing_data(p, h, c, k);
        }
    }

    /// Site settings: permissions given or refused, and remembered zoom.
    pub(super) fn page_sites(&mut self, ui: &mut Ui, th: &Theme) {
        let mut forget_perm: Option<(String, String)> = None;
        let mut forget_zoom: Option<String> = None;
        let perms = self.store.permissions.clone();
        let mut zooms: Vec<(String, f32)> = self.store.site_zoom.iter().map(|(h, z)| (h.clone(), *z)).collect();
        zooms.sort_by(|a, b| a.0.cmp(&b.0));
        let site_prefs = crate::site_prefs::all();
        let mut reset_site: Option<String> = None;
        super::pages::centered_column(ui, |ui| {
            super::pages::page_title(ui, th, tr("Réglages des sites"));
            // JavaScript, fonts, blocker, look… site by site
            ui.label(RichText::new(tr("Réglages par site")).size(15.0).family(bold()).color(th.text));
            ui.add_space(6.0);
            if site_prefs.is_empty() {
                ui.label(
                    RichText::new(tr("JavaScript, polices, bloqueur, mode sombre, police, éléments retirés : site par site. Clic droit dans une page › Réglages de ce site…")).size(12.5).color(th.sub),
                );
            }
            for (host, p) in &site_prefs {
                if site_line(ui, th, None, host, &super::sitepanel::summary(p), tr("Réinitialiser")) {
                    reset_site = Some(host.clone());
                }
            }
            ui.add_space(18.0);
            ui.label(RichText::new(tr("Autorisations")).size(15.0).family(bold()).color(th.text));
            ui.add_space(6.0);
            if perms.is_empty() {
                ui.label(RichText::new(tr("Quand un site demande votre caméra, votre micro, votre position ou des notifications, votre choix apparaît ici.")).size(12.5).color(th.sub));
            }
            for (site, kind, allow) in &perms {
                let kept = format!("— {} : {}", kind_label(kind), if *allow { tr("autorisé") } else { tr("bloqué") });
                if site_line(ui, th, Some(site), &named(site), &kept, tr("Oublier")) {
                    forget_perm = Some((site.clone(), kind.to_string()));
                }
            }
            ui.add_space(18.0);
            ui.label(RichText::new(tr("Zoom par site")).size(15.0).family(bold()).color(th.text));
            ui.add_space(6.0);
            if zooms.is_empty() {
                ui.label(RichText::new(tr("Le zoom choisi sur un site (Ctrl + / Ctrl -) est retenu et apparaît ici.")).size(12.5).color(th.sub));
            }
            for (host, z) in &zooms {
                if site_line(ui, th, None, host, &format!("{:.0} %", z * 100.0), tr("Réinitialiser")) {
                    forget_zoom = Some(host.clone());
                }
            }
        });
        if let Some((s, k)) = forget_perm {
            self.store.set_permission(&s, &k, None);
        }
        if let Some(h) = reset_site {
            self.save_site(&h, crate::site_prefs::SitePrefs::default(), true);
        }
        if let Some(h) = forget_zoom {
            let z = self.store.settings.zoom;
            self.store.set_site_zoom(&h, z);
        }
    }

    /// Ctrl+K (or Ctrl+Shift+A): the command palette. One field for the
    /// open tabs (all groups), Sanaga's commands, favourites, history, and
    /// the web: type, pick with the arrows, Enter.
    pub(super) fn tab_search(&mut self, ctx: &egui::Context, th: &Theme) {
        if !self.tab_search_open {
            return;
        }
        self.ensure_skills();
        enum Pick {
            Tab(usize),
            Command(&'static str),
            /// One of the assistant's saved requests, on the page shown.
            Skill(String),
            Go(String),
        }
        let w = 560.0;
        let screen = ctx.content_rect();
        let pos = pos2(screen.center().x - w / 2.0, screen.top() + 60.0);
        let q = self.tab_search_q.trim().to_lowercase();
        // (the visited pages that answer the text: asked of the history
        // when the text changes or the history does, on a thread of their
        // own — it was a walk through 6,000 visits at every frame)
        if !q.is_empty() {
            let typed = q.clone();
            self.history_ask(|app| &mut app.hist.palette, (self.store.history.version(), q.clone()), move |h| h.suggest(&typed, 12));
        }
        // the lines: (what it does, icon address or "", title, small text)
        let mut lines: Vec<(Pick, String, String, String)> = Vec::new();
        for (i, t) in self.tabs.iter().enumerate() {
            let title = t.title();
            if !q.is_empty() && !title.to_lowercase().contains(&q) && !t.url().to_lowercase().contains(&q) {
                continue;
            }
            let mut sub = site_label(t.url());
            if self.groups.len() > 1 {
                sub = format!("{sub} · {}", self.groups.get(t.group).cloned().unwrap_or_default());
            }
            if t.sleeping {
                sub = format!("{sub} · {}", tr("en veille"));
            }
            lines.push((Pick::Tab(i), t.url().to_string(), title, format!("{} · {sub}", tr("Onglet"))));
        }
        if !q.is_empty() {
            for (name, label) in super::buttons::commands() {
                if label.to_lowercase().contains(&q) {
                    lines.push((Pick::Command(name), String::new(), label.to_string(), tr("Commande").to_string()));
                }
            }
            for s in self.skills.iter().filter(|s| s.name.contains(q.trim_start_matches('/')) || s.description.to_lowercase().contains(&q)).take(4) {
                lines.push((Pick::Skill(s.name.clone()), String::new(), format!("/{} — {}", s.name, s.description), tr("Assistant").to_string()));
            }
            let mut seen: HashSet<String> = self.tabs.iter().map(|t| super::chrome::same_page_key(t.url())).collect();
            let bm = self.store.bookmarks.iter().filter(|b| b.url.to_lowercase().contains(&q) || b.title.to_lowercase().contains(&q)).map(|b| (&b.url, &b.title, true));
            // (the visited pages that answer the text — the best first, as
            // under the address bar — were asked of the history when the
            // text changed: see below; those of the answer before stay
            // while they still answer it)
            let words = crate::history::words_of(&q);
            let hist = self.hist.palette.got.iter().filter(|h| crate::history::matches(&words, &h.url, &h.title)).map(|h| (&h.url, &h.title, false));
            let mut pages = 0;
            for (u, t, fav) in bm.chain(hist) {
                if pages >= 7 {
                    break;
                }
                if seen.insert(super::chrome::same_page_key(u)) {
                    let (site, rest) = super::toolbar::display_url(u, false);
                    let kind = if fav { tr("Favori") } else { tr("Historique") };
                    lines.push((Pick::Go(u.clone()), u.clone(), if t.is_empty() { u.clone() } else { t.clone() }, format!("{kind} · {site}{rest}")));
                    pages += 1;
                }
            }
            let typed = self.tab_search_q.trim().to_string();
            let engine = self.store.settings.engine;
            let direct = input_to_url(&typed, engine, "");
            if direct != engine.search_url(&typed) {
                lines.push((Pick::Go(direct.clone()), direct.clone(), direct, tr("Ouvrir cette adresse").to_string()));
            }
            lines.push((Pick::Go(engine.search_url(&typed)), String::new(), tf("Rechercher « {} »", &[&typed]), short_engine(engine).to_string()));
        }
        // arrows pick a line; the field keeps the keyboard
        let (down, up, enter) = ctx.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Key::ArrowDown), i.consume_key(egui::Modifiers::NONE, Key::ArrowUp), i.key_pressed(Key::Enter)));
        if !lines.is_empty() {
            if down {
                self.palette_sel = (self.palette_sel + 1) % lines.len();
            }
            if up {
                self.palette_sel = (self.palette_sel + lines.len() - 1) % lines.len();
            }
            self.palette_sel = self.palette_sel.min(lines.len() - 1);
        }
        let sel = self.palette_sel;
        let mut pick: Option<usize> = None;
        let area = egui::Area::new(egui::Id::new("tab-search")).order(egui::Order::Foreground).fixed_pos(pos).show(ctx, |ui| {
            Frame::new()
                .fill(th.page)
                .stroke(Stroke::new(1.0, th.border))
                .corner_radius(CornerRadius::same(12))
                .shadow(egui::Shadow { offset: [0, 6], blur: 24, spread: 0, color: Color32::from_black_alpha(60) })
                .inner_margin(Margin::same(10))
                .show(ui, |ui| {
                    ui.set_width(w - 20.0);
                    let id = egui::Id::new("tab-search-input");
                    let resp = ui.add(TextEdit::singleline(&mut self.tab_search_q).id(id).hint_text(tr("Onglets, commandes, favoris, historique, Web…")).desired_width(w - 20.0));
                    if !resp.has_focus() {
                        resp.request_focus();
                    }
                    if resp.changed() {
                        self.palette_sel = 0;
                    }
                    ui.add_space(6.0);
                    // (the list takes the room its lines need, up to 400 points,
                    // also when lines are added after it was shorter — the
                    // visited pages come a moment after the text: it stayed
                    // cut at the height of before, to be scrolled)
                    egui::ScrollArea::vertical().max_height(400.0).min_scrolled_height(400.0).show(ui, |ui| {
                        for (k, (what, icon, title, sub)) in lines.iter().enumerate() {
                            let (r, rr) = ui.allocate_exact_size(vec2(w - 20.0, 38.0), Sense::click());
                            // (for screen readers: a line of the list, with its
                            // words, and whether it is the one Enter would take)
                            super::toolbar::named(&rr, egui::accesskit::Role::ListBoxOption, &if sub.is_empty() { title.clone() } else { format!("{title} — {sub}") });
                            ui.ctx().accesskit_node_builder(rr.id, |node| node.set_selected(k == sel));
                            if k == sel {
                                ui.painter().rect_filled(r, CornerRadius::same(6), th.accent.gamma_multiply(0.16));
                                if down || up {
                                    ui.scroll_to_rect(r, None);
                                }
                            } else if rr.hovered() {
                                ui.painter().rect_filled(r, CornerRadius::same(6), th.omnibox_hover);
                            }
                            let ic = Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(15.0, 15.0));
                            match what {
                                Pick::Command(_) => crate::icons::paint(ui.painter(), ic, crate::icons::Icon::Grid, th.accent),
                                _ if icon.is_empty() => crate::icons::paint(ui.painter(), ic, crate::icons::Icon::Search, th.sub),
                                _ => site_badge(ui.painter(), ic.center(), 8.0, icon, title),
                            }
                            let clip = Rect::from_min_max(pos2(r.left() + 32.0, r.top()), pos2(r.right() - 8.0, r.bottom()));
                            let p = ui.painter().with_clip_rect(clip);
                            p.fit(pos2(clip.left(), r.center().y - 7.0), Align2::LEFT_CENTER, title, FontId::proportional(13.0), th.text);
                            p.fit(pos2(clip.left(), r.center().y + 9.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.5), th.sub);
                            if rr.clicked() {
                                pick = Some(k);
                            }
                        }
                    });
                });
        });
        if enter && !lines.is_empty() {
            pick = pick.or(Some(sel));
        }
        if ctx.input(|i| i.pointer.any_pressed()) && !ctx.pointer_interact_pos().map(|p| area.response.rect.contains(p)).unwrap_or(false) {
            self.tab_search_open = false;
        }
        if let Some((what, ..)) = pick.and_then(|k| lines.into_iter().nth(k)) {
            self.tab_search_open = false;
            self.tab_search_q.clear();
            self.palette_sel = 0;
            match what {
                Pick::Tab(i) => {
                    self.current_group = self.tabs[i].group;
                    self.active = i;
                    self.overview_open = false;
                }
                Pick::Command(name) => self.run_shortcut(name),
                Pick::Skill(name) => self.run_skill(&name),
                Pick::Go(url) => {
                    let a = self.active;
                    self.navigate(a, url, None, true);
                }
            }
        }
    }

    /// The page's address as a QR code (to open it on a phone).
    pub(super) fn qr_texture(&mut self, url: &str) -> Option<TextureHandle> {
        if let Some((u, t)) = &self.qr {
            if u == url {
                return Some(t.clone());
            }
        }
        let code = qrcode::QrCode::new(url.as_bytes()).ok()?;
        let n = code.width();
        let colors = code.to_colors();
        let (scale, margin) = (6usize, 4usize);
        let size = (n + margin * 2) * scale;
        let mut px = vec![Color32::WHITE; size * size];
        for y in 0..n {
            for x in 0..n {
                if colors[y * n + x] == qrcode::Color::Dark {
                    for dy in 0..scale {
                        for dx in 0..scale {
                            px[((y + margin) * scale + dy) * size + (x + margin) * scale + dx] = Color32::BLACK;
                        }
                    }
                }
            }
        }
        let img = egui::ColorImage { size: [size, size], pixels: px, source_size: vec2(size as f32, size as f32) };
        let tex = self.ctx.load_texture("page-qr", img, egui::TextureOptions::NEAREST);
        self.qr = Some((url.to_string(), tex.clone()));
        Some(tex)
    }
}

pub(super) fn put_to_sleep(t: &mut Tab) {
    // WebKit keeps a closed page's process around: end it explicitly so the
    // memory really comes back (each tab's page runs in its own process).
    // (dropping the page ends its process, unless another page lives in it)
    if let Some(w) = t.web.take() {
        drop(w);
    }
    t.sleeping = true;
    t.web_shown = false;
    // (a page that was still loading will never say it finished: without
    // this the tab kept its spinner, and the whole interface kept
    // redrawing for it, until the tab was shown again)
    t.loading = false;
}

fn glib_timespan(period_secs: u64) -> webkit6::glib::TimeSpan {
    webkit6::glib::TimeSpan::from_seconds(period_secs as i64)
}

#[cfg(test)]
mod sign_in_tests {
    #[test]
    fn sign_in_services() {
        assert!(super::sign_in_provider("google.com"));
        assert!(super::sign_in_provider("accounts.google.com"));
        assert!(!super::sign_in_provider("notgoogle.com"));
        assert!(!super::sign_in_provider("disqus.com"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calculator() {
        assert_eq!(calculate("12*(3+4)"), Some(84.0));
        assert_eq!(calculate("2^10"), Some(1024.0));
        assert_eq!(calculate("15% * 80"), Some(12.0));
        assert_eq!(calculate("1,5 + 1"), Some(2.5));
        assert_eq!(calculate("wikipedia.org"), None);
        assert_eq!(calculate("2024"), None);
        // a pasted text of thousands of brackets or minus signs is not a sum
        // (read one inside the other, they used up the stack)
        assert_eq!(calculate(&format!("{}1+1", "(".repeat(60_000))), None);
        assert_eq!(calculate(&format!("{}1", "-".repeat(400_000))), None);
        assert_eq!(calculate(&format!("{}1+1{}", "(".repeat(100), ")".repeat(100))), Some(2.0));
        assert_eq!(format_number(2.5), "2,5");
    }

    #[test]
    fn shortcuts() {
        assert!(keyword_search("w Sanaga").unwrap().0.contains("wikipedia.org"));
        assert!(keyword_search("bonjour le monde").is_none());
    }

    /// A line of the site settings, in a page this wide: what is written on
    /// it and where, with its button's words last.
    fn line_of(width: f32, address: Option<&str>, site: &str, kept: &str, button: &str) -> Vec<(String, Rect)> {
        let ctx = egui::Context::default();
        let th = theme(false, false);
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 300.0))), ..Default::default() };
        let mut out = ctx.run_ui(input, |ui| {
            site_line(ui, &th, address, site, kept, button);
        });
        out.textures_delta.clear();
        let texts = out.shapes.into_iter().filter_map(|s| match s.shape {
            egui::Shape::Text(t) => Some((t.galley.job.text.clone(), t.visual_bounding_rect())),
            _ => None,
        });
        texts.collect()
    }

    #[test]
    fn a_line_of_the_site_settings_leaves_its_button_alone() {
        let long = "accounts.google.com.signin.v2.identifier.session.evil.example";
        // (the page's sides taken away: windows 480, 560, 700 and 1280 wide)
        for width in [416.0, 496.0, 636.0, 760.0] {
            for site in ["a.example", "maps.example.org", long] {
                for address in [None, Some("https://site.example")] {
                    for kept in ["— un accès : autorisé", "— votre caméra et votre micro : autorisé", "— ses cookies sur ce site (connexion) : bloqué", "80 %"] {
                        for button in ["Oublier", "Réinitialiser"] {
                            let texts = line_of(width, address, site, kept, button);
                            let place = |what: &str| texts.iter().find(|t| t.0 == what).unwrap_or_else(|| panic!("{what}: {texts:?}")).1;
                            // (nothing of it is cut)
                            let (kept, button) = (place(kept), place(button));
                            assert!(kept.right() + 16.0 <= button.left() && button.right() <= width, "{width}: {kept:?} and {button:?}");
                            let name = texts.iter().find(|t| t.0.trim_start_matches('…').len() > 3 && site.ends_with(t.0.trim_start_matches('…'))).unwrap_or_else(|| panic!("{texts:?}"));
                            assert!(name.1.right() <= kept.left() && name.1.height() < 24.0, "{width}: {name:?} and {kept:?}");
                        }
                    }
                }
            }
        }
    }
}
