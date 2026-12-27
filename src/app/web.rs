//! The full web engine: WebKit (the engine behind Safari and GNOME Web), shown
//! inside Sanaga's window. Each tab with a web page owns one WebKit view.

use super::*;
use crate::page::{PageSignal, PageView};
use crate::store;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use webkit6::prelude::*;

pub(super) enum WebEvent {
    Load {
        tab: u64,
        finished: bool,
        url: String,
    },
    Title {
        tab: u64,
        title: String,
    },
    /// The page moved without another one being loaded (pushState, #anchor).
    Uri {
        tab: u64,
        url: String,
    },
    /// What was on its way there will not come (see `PageSignal::Stays`).
    Stays {
        tab: u64,
    },
    NewTab {
        tab: u64,
        url: String,
    },
    Shortcut(String),
    /// A page closed itself (a sign-in window when done): its tab closes.
    CloseTab {
        tab: u64,
    },
    /// Texts of a page to translate (or "done").
    Translate {
        tab: u64,
        msg: String,
    },
    /// Text typed in a form and not sent yet (true), or sent / page left.
    FormDirty {
        tab: u64,
        dirty: bool,
    },
    /// The page stopped working (true: it used too much memory).
    Crashed {
        tab: u64,
        memory: bool,
    },
    /// A message for the person (e.g. a screenshot was saved).
    Notice(String),
    /// A link clicked in a source page: show that file's source.
    ViewSource {
        tab: u64,
        url: String,
    },
    /// Login seen / login form found by the page script.
    Password {
        tab: u64,
        msg: String,
    },
    DownloadDone {
        url: String,
        path: Option<std::path::PathBuf>,
        ok: bool,
        /// From a private tab: listed while one is open, written nowhere.
        private: bool,
    },
    /// A site started a download by itself, or several at once: ask first.
    /// (`tab`: 0 for a view that is no tab, a link preview.)
    DownloadAsk {
        tab: u64,
        site: String,
        ask: u64,
    },
    /// A download of this tab is on its way.
    DownloadStarted {
        tab: u64,
    },
    /// Privacy report: trackers kept from following the person.
    Privacy(Vec<(String, usize)>),
    /// A page tool (right-click menu, or an answer of a tool's script).
    Tool {
        tab: u64,
        what: String,
        arg: String,
    },
    /// A link Ctrl+clicked / middle-clicked / Shift+clicked (see PageSignal::OpenLink).
    OpenLink {
        tab: u64,
        url: String,
        how: u8,
    },
    /// The page did not load.
    LoadFailed {
        tab: u64,
        url: String,
        kind: crate::page::LoadError,
        detail: String,
    },
    /// The page asks something (alert, confirm, prompt, login…).
    Dialog {
        tab: u64,
        key: u64,
    },
    /// A link to a protected site (Netflix…), stopped before loading.
    Protected {
        tab: u64,
        url: String,
    },
    /// A click inside a page (split view: that page becomes the tab in use).
    PageClicked {
        tab: u64,
    },
    /// How far a page is scrolled, as a share of its height (mobile preview side by side).
    Scrolled {
        tab: u64,
        share: f32,
    },
    /// The language a page says it is written in ("en", "pt-br"…).
    PageLanguage {
        tab: u64,
        lang: String,
    },
    /// The link under the mouse in this tab's page.
    Hover {
        tab: u64,
        url: Option<String>,
    },
    /// This tab's page fills the screen (a video), or no longer does.
    PageFullscreen {
        tab: u64,
        on: bool,
    },
    /// Find in page: how many matches the engine found in this tab.
    Found {
        tab: u64,
        count: u32,
    },
    /// Find in page: the place of the match shown, and Sanaga's own count
    /// of them for a new search.
    FoundAt {
        tab: u64,
        at: u32,
        of: Option<u32>,
    },
    /// Find in a PDF: which match is shown, and how many were found so far.
    FoundInPdf {
        tab: u64,
        at: u32,
        of: u32,
    },
}

/// Forwards Sanaga's keyboard shortcuts while the page has the keyboard.
/// A video or sound the engine can't decode (missing codecs): Sanaga offers them.
const MEDIA_JS: &str = r#"window.addEventListener('error', function (e) {
  if (!e.isTrusted) return;
  var t = e.target;
  if (t && (t.tagName === 'VIDEO' || t.tagName === 'AUDIO' || t.tagName === 'SOURCE') && window.ipc) {
    var m = t.tagName === 'SOURCE' ? t.parentNode : t;
    if (!m || !m.error || m.error.code === 4) window.ipc.postMessage('tool:media-unsupported:');
  }
}, true);
// video calls need WebRTC; some systems' WebKitGTK is built without it
if (typeof RTCPeerConnection === 'undefined' && window.ipc && /^https?:$/.test(location.protocol)) window.ipc.postMessage('tool:no-webrtc:');"#;

/// The language a page says it is written in (its `lang`), told once the
/// page is there: Sanaga may then offer to translate it (see translate.rs).
/// Nothing of the page's text is read for this.
const LANG_JS: &str = r#"(function () {
  function tell() {
    var l = ((document.documentElement && document.documentElement.getAttribute('lang')) || '').trim().toLowerCase();
    if (l && window.ipc && /^(https?|file):$/.test(location.protocol)) window.ipc.postMessage('lang:' + l.slice(0, 16));
  }
  if (document.readyState === 'loading') document.addEventListener('DOMContentLoaded', tell); else tell();
})();"#;

/// Escape ends a tool of Sanaga's that is at work in the page (removing an
/// element…). Every other shortcut is read by Sanaga from the keyboard
/// itself (page.rs): this script used to cancel Ctrl+A, B, I, Y… for the
/// page — select all, bold, italic, redo — although Sanaga has no use for
/// them, and took Ctrl+S, K, F… from web applications that have their own.
const SHORTCUT_JS: &str = r#"
window.addEventListener('keydown', function (e) {
  if (!e.isTrusted || (e.key || '').toLowerCase() !== 'escape' || !window.__sanagaTool || !window.ipc) return;
  e.preventDefault();
  e.stopPropagation();
  window.ipc.postMessage(':escape');
}, true);
"#;

/// Links of Sanaga's own source page (Ctrl+U): a real click shows the
/// source of the linked file.
const SOURCE_LINKS_JS: &str = r#"
document.addEventListener('click', function (e) {
  // (a hint only: Sanaga checks on its side that the tab shows its own source page)
  if (!e.isTrusted || !window.ipc || location.href !== 'about:blank' || !document.documentElement.hasAttribute('data-sanaga-source')) return;
  var a = e.target && e.target.closest && e.target.closest('a[data-u]');
  if (!a) return;
  e.preventDefault();
  window.ipc.postMessage('vs:' + a.getAttribute('data-u'));
}, true);
"#;

/// The buttons of Sanaga's own error page (back to safety, go on despite the
/// certificate): a real click sends the action; Sanaga checks on its side
/// that the tab shows that error page (see `page_tool`).
/// (Nothing a page can set counts: the secret is given by Sanaga to its own
/// world in that error page only, and checked in Rust with the failed
/// address.)
const ERROR_ACTIONS_JS: &str = r#"
document.addEventListener('click', function (e) {
  if (!e.isTrusted || !window.ipc || !window.__sanagaErrorToken) return;
  var b = e.target && e.target.closest && e.target.closest('[data-sanaga-action]');
  if (!b) return;
  e.preventDefault();
  window.ipc.postMessage('tool:' + b.getAttribute('data-sanaga-action') + ':' + window.__sanagaErrorToken + '|' + (b.getAttribute('data-sanaga-arg') || ''));
}, true);
"#;

/// The page tools whose answer may come from Sanaga's page scripts (the
/// others are only asked from Sanaga's menus). Each one is still checked
/// against what the person started (see `page_tool`).
fn page_may_answer(what: &str) -> bool {
    // ("no-webrtc": the engine has no video calls — it was filtered out
    // here, so call sites were never handed to a browser that has them)
    matches!(what, "pip-info" | "zap-done" | "media-unsupported" | "safe" | "set-clock" | "tls-allow" | "danger-allow" | "no-webrtc") || (cfg!(debug_assertions) && what == "probe")
}

use crate::page::shortcut_name;

static PAGE_INPUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Note mouse, wheel and keyboard use inside a page: Sanaga then ticks fast
/// for a moment, and slowly the rest of the time (saves CPU when idle).
pub(super) fn watch_page_input(w: &PageView, tab: u64, tx: std::sync::mpsc::Sender<WebEvent>, ctx: egui::Context) {
    use gtk::prelude::*;
    let watch = gtk::EventControllerLegacy::new();
    watch.set_propagation_phase(gtk::PropagationPhase::Capture);
    watch.connect_event(move |_, ev| {
        use gtk::gdk::EventType as E;
        if ev.event_type() == E::ButtonPress {
            let _ = tx.send(WebEvent::PageClicked { tab });
            ctx.request_repaint();
        }
        if matches!(ev.event_type(), E::MotionNotify | E::ButtonPress | E::ButtonRelease | E::Scroll | E::KeyPress | E::KeyRelease | E::TouchBegin | E::TouchUpdate | E::TouchEnd | E::EnterNotify) {
            PAGE_INPUT.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        gtk::glib::Propagation::Proceed
    });
    w.webview().add_controller(watch);
}

/// Load an address (asked for now by the person, or not: a restored or
/// woken tab), or HTML made by Sanaga (e.g. a page's source).
fn load_into(w: &PageView, url: &str, by_person: bool) {
    match url.strip_prefix(super::source::HTML_MARK) {
        Some(html) => w.load_own(html),
        None => {
            let _ = w.load_url(url, by_person);
        }
    }
}

/// Makes Sanaga's pages, and the pages they open themselves (window.open):
/// those are linked to their opener and become new tabs (see adopt_popups).
#[derive(Clone)]
pub(super) struct PageMaker {
    ctx: Option<crate::page::Engine>,
    /// The profile's web data folder (containers keep theirs inside it).
    base: Option<std::path::PathBuf>,
    /// Sanaga's own scripts: they run in Sanaga's world, out of the page's reach.
    scripts: Rc<Vec<String>>,
    tx: std::sync::mpsc::Sender<WebEvent>,
    repaint: egui::Context,
    popups: Rc<RefCell<Vec<(u64, u64, PageView)>>>,
    ids: Rc<Cell<u64>>,
    /// The person's extensions: they act on the page itself (its world).
    page_scripts: Rc<Vec<String>>,
    /// The window is driven by test software (`--automation`): its pages say so to the engine.
    automation: bool,
}

/// The PDF reader's answer to a search, "3/97/1": which one is shown, how
/// many there are, and whether it has read the whole document. Nothing while
/// it is still looking for a first one.
fn pdf_found(said: &str) -> Option<(u32, u32)> {
    let mut n = said.split('/').map(|x| x.parse::<u32>().ok());
    let (at, of, over) = (n.next()??, n.next()??, n.next()??);
    (of > 0 || over == 1).then_some((at.min(of), of))
}

impl PageMaker {
    /// The engine of a container: its own cookies, logins and site data.
    pub(super) fn container_engine(&self, name: &str) -> Option<crate::page::Engine> {
        let base = self.base.as_ref()?;
        let safe = super::containers::folder_name(name);
        let e = crate::page::profile_context(&base.join("containers").join(safe));
        Some(e)
    }

    pub(super) fn make(&self, id: u64, private: bool, opener: Option<&webkit6::WebView>, container: &str) -> PageView {
        let me = self.clone();
        let cont = container.to_string();
        let popup: crate::page::PopupMaker = Rc::new(move |op: &webkit6::WebView| {
            let nid = me.ids.get();
            me.ids.set(nid + 1);
            let pv = me.make(nid, private, Some(op), &cont);
            let w = pv.webview();
            me.popups.borrow_mut().push((id, nid, pv));
            me.repaint.request_repaint();
            Some(w)
        });
        let (tx, repaint) = (self.tx.clone(), self.repaint.clone());
        let scripts: Vec<&str> = self.scripts.iter().map(|s| s.as_str()).collect();
        let page_scripts: Vec<&str> = self.page_scripts.iter().map(|s| s.as_str()).collect();
        let engine = if container.is_empty() || private { self.ctx.clone() } else { self.container_engine(container).or_else(|| self.ctx.clone()) };
        PageView::new(engine.as_ref(), private, &scripts, &page_scripts, opener, Some(popup), self.automation, move |sig| {
            let ev = match sig {
                PageSignal::Started(url) => WebEvent::Load { tab: id, finished: false, url },
                PageSignal::Finished(url) => WebEvent::Load { tab: id, finished: true, url },
                PageSignal::Title(title) => WebEvent::Title { tab: id, title },
                PageSignal::Uri(url) => WebEvent::Uri { tab: id, url },
                PageSignal::Stays => WebEvent::Stays { tab: id },
                PageSignal::NewWindow(url) => WebEvent::NewTab { tab: id, url },
                PageSignal::Close => WebEvent::CloseTab { tab: id },
                PageSignal::Crashed(memory) => WebEvent::Crashed { tab: id, memory },
                PageSignal::Tool(what, arg) => WebEvent::Tool { tab: id, what: what.to_string(), arg },
                PageSignal::Favicon(url, png) => {
                    // kept on disk for normal tabs only
                    crate::favicon::learn(&url, png, private);
                    repaint.request_repaint();
                    return;
                }
                PageSignal::OpenLink(url, how) => WebEvent::OpenLink { tab: id, url, how },
                PageSignal::LoadFailed(url, kind, detail) => WebEvent::LoadFailed { tab: id, url, kind, detail },
                PageSignal::Dialog(key) => WebEvent::Dialog { tab: id, key },
                PageSignal::Protected(url) => WebEvent::Protected { tab: id, url },
                PageSignal::Hover(url) => WebEvent::Hover { tab: id, url },
                PageSignal::Fullscreen(on) => WebEvent::PageFullscreen { tab: id, on },
                PageSignal::DownloadAsk(ask, site) => WebEvent::DownloadAsk { tab: id, site, ask },
                PageSignal::DownloadStarted => WebEvent::DownloadStarted { tab: id },
                PageSignal::Found(count) => WebEvent::Found { tab: id, count },
                PageSignal::FoundAt(at, of) => WebEvent::FoundAt { tab: id, at, of },
                PageSignal::Message(body) => {
                    if let Some((what, arg)) = body.strip_prefix("tool:").and_then(|r| r.split_once(':')) {
                        if !page_may_answer(what) {
                            return;
                        }
                        WebEvent::Tool { tab: id, what: what.to_string(), arg: arg.to_string() }
                    } else if let Some(rest) = body.strip_prefix("tr:") {
                        WebEvent::Translate { tab: id, msg: rest.to_string() }
                    } else if let Some((at, of)) = body.strip_prefix("pdf:").and_then(pdf_found) {
                        WebEvent::FoundInPdf { tab: id, at, of }
                    } else if body == "form:dirty" || body == "form:clean" {
                        WebEvent::FormDirty { tab: id, dirty: body == "form:dirty" }
                    } else if let Some(share) = body.strip_prefix("scr:").and_then(|s| s.parse::<f32>().ok()) {
                        WebEvent::Scrolled { tab: id, share }
                    } else if body.starts_with("pw:") {
                        WebEvent::Password { tab: id, msg: body }
                    } else if let Some(u) = body.strip_prefix("vs:") {
                        WebEvent::ViewSource { tab: id, url: u.to_string() }
                    } else if let Some(lang) = body.strip_prefix("lang:") {
                        WebEvent::PageLanguage { tab: id, lang: lang.to_string() }
                    } else {
                        WebEvent::Shortcut(body)
                    }
                }
            };
            let _ = tx.send(ev);
            repaint.request_repaint();
        })
    }
}

/// Can WebKit be shown? Only inside Sanaga's GTK window (see shell.rs).
pub fn web_engine_available() -> bool {
    crate::shell::active()
}

impl Sanaga {
    /// Let WebKit do its work (it runs inside the same loop as the window).
    pub(super) fn pump_web(&mut self, ctx: &egui::Context) {
        if !self.web_ok {
            return;
        }
        if self.frame >= 2 {
            self.ensure_engine();
        }
        let n = 0;
        // pages opened by sites (sign-in windows…) become tabs
        if !self.popups.borrow().is_empty() {
            self.adopt_popups();
        }
        let mut got_event = false;
        while let Ok(ev) = self.web_rx.try_recv() {
            self.on_web_event(ev);
            got_event = true;
        }
        if self.tabs.iter().any(|t| t.web.is_some()) {
            // WebKit runs inside our loop: tick often while something happens
            // (page loading, mouse or keys in the page), rarely when idle.
            let now = ctx.input(|i| i.time);
            let activity = PAGE_INPUT.swap(false, std::sync::atomic::Ordering::Relaxed);
            // (a page playing sound needs no fast ticks: its icon is refreshed
            // every second)
            if activity || got_event || self.tabs.iter().any(|t| t.loading) {
                self.web_busy_until = now + 1.5;
            }
            // (GTK runs WebKit on its own: these ticks only refresh Sanaga's
            // own state, e.g. the loading bar and the sound icon)
            let idle = if self.low_power_active() { 3000 } else { 1000 };
            let wait = if self.tabs.iter().any(|t| t.loading) {
                100
            } else if now < self.web_busy_until {
                250
            } else {
                idle
            };
            if std::env::var_os("SANAGA_DEBUG_TICK").is_some() {
                eprintln!("tick t={now:.2} gtk_events={n} x={activity} web_event={got_event} loading={}", self.tabs.iter().any(|t| t.loading));
            }
            ctx.request_repaint_after(std::time::Duration::from_millis(wait));
        }
    }

    fn on_web_event(&mut self, ev: WebEvent) {
        let addr_focused = self.ctx.memory(|m| m.has_focus(egui::Id::new("address-bar")));
        match ev {
            WebEvent::Load { tab, finished, url } => {
                let active_id = self.tabs.get(self.active).map(|t| t.id);
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else { return };
                if !matches!(t.view, View::Web) {
                    return;
                }
                // (the one that ends may have made room for another)
                t.loading = !finished || t.web.as_ref().is_some_and(|w| w.awaits());
                // A load that ends with no address showed no page (it
                // failed, or became a download): the tab keeps its address
                // and its error page's mark, and nothing is a visit.
                if finished && url.is_empty() {
                    self.shown_tabs.remove(&tab);
                    return;
                }
                if !finished {
                    self.shown_tabs.insert(tab);
                    super::plus::leave_questions(&mut self.perm_asks, &mut self.download_asks, tab, Some(&url));
                    // another page: the title of the one before is not its
                    // title (a picture, a PDF or a text file has none, and
                    // was listed in the history under the last page's)
                    let (shown, new) = (super::chrome::same_page_key(&t.entries[t.idx].url), super::chrome::same_page_key(&url));
                    if shown != new {
                        t.entries[t.idx].title.clear();
                    }
                    // a new page: nothing typed in it yet
                    t.form_dirty = false;
                    // its saved accounts may be offered again
                    if self.pw_fill_dismissed.as_ref().is_some_and(|(id, _)| *id == tab) {
                        self.pw_fill_dismissed = None;
                    }
                    // a translation belongs to the page it started on
                    if self.translating == Some(tab) {
                        self.translating = None;
                        self.translate_batches = 0;
                        self.translate_gen += 1;
                    }
                    if self.translation.as_ref().is_some_and(|t| t.tab == tab) {
                        self.translation = None;
                    }
                    if self.translate_offered.as_ref().is_some_and(|(t, _)| *t == tab) {
                        self.translate_offered = None;
                    }
                    // an error page's buttons belong to that page only: it is
                    // armed when it is committed itself (its secret goes to
                    // Sanaga's world there), and forgotten at the next commit
                    match self.error_pages.get_mut(&tab) {
                        Some(e) if !e.shown && e.url == url => {
                            e.shown = true;
                            e.token = super::errors::new_token();
                            if let Some(w) = &t.web {
                                let _ = w.evaluate_own(&format!("window.__sanagaErrorToken = '{}';", e.token));
                            }
                        }
                        Some(_) => {
                            self.error_pages.remove(&tab);
                        }
                        None => {}
                    }
                }
                if t.entries[t.idx].url.starts_with("view-source:") && url == "about:blank" {
                    return; // Sanaga's own source page: the address stays
                }
                if !(addr_focused && active_id == Some(tab)) {
                    t.address = url.clone();
                }
                let new_host = host_of(&url) != host_of(&t.entries[t.idx].url);
                t.entries[t.idx].url = url.clone();
                if new_host && !finished {
                    let ti = self.tabs.iter().position(|x| x.id == tab).unwrap_or(0);
                    self.apply_site_zoom(ti);
                    return;
                }
                if finished {
                    // mobile preview side by side: the phone goes where the
                    // page went, and hears about its scrolling again
                    if let Some(c) = self.companion_of(tab) {
                        self.sync_companion_scroll(tab);
                        if super::chrome::same_page_key(self.tabs[c].url()) != super::chrome::same_page_key(&url) && url.starts_with("http") {
                            self.navigate(c, url.clone(), None, true);
                            // (the page beside it asked, not the person)
                            self.tabs[c].web_by_person = false;
                        }
                    }
                    let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else { return };
                    self.pages_loaded += 1;
                    let private = t.private;
                    let title = t.entries[t.idx].title.clone();
                    let error_page = self.error_tabs.remove(&tab);
                    // (a page was really shown by this load: a download
                    // started from a page ends a load of its own, under the
                    // page's address, and is no second visit)
                    let shown = self.shown_tabs.remove(&tab);
                    if !private && !url.starts_with("about:") && !error_page && shown {
                        self.store.add_visit(&url, &title);
                        self.visited.insert(url);
                    }
                    self.save_session();
                }
            }
            WebEvent::Uri { tab, url } => {
                let active_id = self.tabs.get(self.active).map(|t| t.id);
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else { return };
                if !matches!(t.view, View::Web) || url.is_empty() || url == "about:blank" || t.entries.is_empty() {
                    return;
                }
                let e = &mut t.entries[t.idx];
                if e.url == url || e.url.starts_with("view-source:") {
                    return;
                }
                let new_host = host_of(&url) != host_of(&e.url);
                e.url = url.clone();
                let title = e.title.clone();
                if !(addr_focused && active_id == Some(tab)) {
                    t.address = url.clone();
                }
                // a move inside a single-page site is a visit too (as in
                // Chrome); a real load records its own when it finishes
                let loading = t.loading || t.web.as_ref().is_some_and(|w| w.webview().is_loading());
                let private = t.private;
                if !loading && !private && !url.starts_with("about:") {
                    self.store.add_visit(&url, &title);
                }
                // another site: its own zoom
                if new_host {
                    if let Some(ti) = self.tabs.iter().position(|x| x.id == tab) {
                        self.apply_site_zoom(ti);
                    }
                }
                self.save_session();
            }
            WebEvent::Stays { tab } => {
                let active_id = self.tabs.get(self.active).map(|t| t.id);
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else { return };
                if !matches!(t.view, View::Web) || t.web_pending.is_some() || t.asked().is_some() {
                    return;
                }
                // (an address being typed is the person's: it stays)
                if !(addr_focused && active_id == Some(tab)) {
                    t.address = t.url().to_string();
                }
                t.loading = t.web.as_ref().is_some_and(|w| w.awaits());
            }
            WebEvent::Title { tab, title } => {
                let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) else { return };
                if title.trim().is_empty() {
                    return;
                }
                t.entries[t.idx].title = title.clone();
                let url = t.entries[t.idx].url.clone();
                if !t.private && !url.is_empty() {
                    // the visit of this page takes its title (and no visit
                    // is added: a title is not a visit)
                    self.store.title_visit(&url, &title);
                }
            }
            WebEvent::NewTab { tab, url } => {
                let (private, container) = self.tabs.iter().find(|t| t.id == tab).map(|t| (t.private, t.container.clone())).unwrap_or_default();
                let i = self.open_tab(&url, private);
                // a tab opened from a page goes under it (tree tabs), in its container
                self.tabs[i].parent = Some(tab);
                self.tabs[i].container = container;
                self.tabs[i].group = self.tabs.iter().find(|t| t.id == tab).map(|t| t.group).unwrap_or(0);
            }
            WebEvent::Tool { tab, what, arg } => self.page_tool(tab, &what, &arg),
            WebEvent::OpenLink { tab, url, how } => self.open_link_from(tab, &url, how),
            WebEvent::LoadFailed { tab, url, kind, detail } => self.show_load_error(tab, &url, kind, &detail),
            WebEvent::Dialog { tab, key } => self.page_dialog(tab, key),
            WebEvent::Protected { tab, url } => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    self.protected_site(i, &url);
                }
            }
            WebEvent::Password { tab, msg } => self.on_password_msg(tab, &msg),
            WebEvent::Crashed { tab, memory } => {
                self.report_page_crash(memory);
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    t.loading = false;
                    let why = if memory {
                        tr("Elle utilisait trop de mémoire. Les autres onglets ne sont pas touchés.")
                    } else {
                        tr("Le moteur de la page s’est arrêté. Les autres onglets ne sont pas touchés.")
                    };
                    t.view = View::Error(format!("{CRASH_MARK}{why}"));
                }
            }
            WebEvent::PageLanguage { tab, lang } => self.page_language(tab, &lang),
            WebEvent::Hover { tab, url } => {
                if self.tabs.get(self.active).is_some_and(|t| t.id == tab) {
                    self.web_hover = url;
                }
            }
            WebEvent::PageFullscreen { tab, on } => {
                if on {
                    // Sanaga's bars go while the page fills the screen
                    // (what they were is remembered for the way back)
                    if self.page_fullscreen.is_none() {
                        self.page_fullscreen = Some((tab, self.focus_mode));
                        self.focus_mode = true;
                        self.menu_open = false;
                    }
                } else if let Some((_, before)) = self.page_fullscreen.take_if(|(t, _)| *t == tab) {
                    self.focus_mode = before;
                }
            }
            WebEvent::Found { tab, count } => {
                // (only a new search counts the matches: going to the next
                // one, the engine answers "1" — the one it went to)
                if count == 0 || self.find_fresh || self.find_web.is_none_or(|(t, _)| t != tab) {
                    self.find_web = Some((tab, count));
                    self.find_at = None;
                    self.find_counted = false;
                }
                self.find_fresh = false;
            }
            // (the reader counts as it reads: each answer replaces the last)
            WebEvent::FoundInPdf { tab, at, of } => {
                self.find_web = Some((tab, of));
                self.find_at = (at > 0).then_some((tab, at));
                self.find_counted = true;
                self.find_fresh = false;
            }
            WebEvent::FoundAt { tab, at, of } => {
                let Some((_, total)) = self.find_web.filter(|(t, _)| *t == tab) else { return };
                // (a new search: is Sanaga's count the engine's? If not —
                // matches in a frame, text it reads otherwise — the place
                // would be a guess, and only the number of matches is shown)
                if let Some(of) = of {
                    self.find_counted = of == total && total < 999;
                }
                self.find_at = (self.find_counted && (1..=total).contains(&at)).then_some((tab, at));
            }
            WebEvent::Scrolled { tab, share } => {
                // mobile preview side by side: the phone follows the page
                if let Some(c) = self.companion_of(tab) {
                    if let Some(w) = &self.tabs[c].web {
                        let _ = w
                            .evaluate_own(&format!("(function(){{var d=document.documentElement;window.scrollTo(0,{:.4}*Math.max(0,d.scrollHeight-window.innerHeight));}})();", share.clamp(0.0, 1.0)));
                    }
                }
            }
            WebEvent::PageClicked { tab } => {
                // split view: the page clicked becomes the tab in use
                if self.split.is_some_and(|(a, b)| tab == a || tab == b) {
                    if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                        if i != self.active {
                            self.current_group = self.tabs[i].group;
                            self.active = i;
                        }
                    }
                }
            }
            WebEvent::FormDirty { tab, dirty } => {
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    t.form_dirty = dirty;
                }
            }
            WebEvent::Translate { tab, msg } => self.translation_batch(tab, &msg),
            WebEvent::CloseTab { tab } => {
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    self.close_tab(i);
                }
            }
            WebEvent::Notice(msg) => self.notice = Some((msg, self.ctx.input(|i| i.time))),
            WebEvent::ViewSource { tab, url } => {
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return;
                }
                // only from Sanaga's own source page (Ctrl+U), never from web
                // content: the tab must show a view-source address, and its
                // view the page Sanaga made for it (about:blank, no site)
                let own_source_page =
                    self.tabs.iter().find(|t| t.id == tab).is_some_and(|t| t.url().starts_with("view-source:") && t.web.as_ref().and_then(|w| w.uri()).as_deref() == Some("about:blank"));
                if !own_source_page {
                    return;
                }
                if let Some(i) = self.tabs.iter().position(|t| t.id == tab) {
                    self.navigate(i, format!("view-source:{url}"), None, true);
                }
            }
            WebEvent::Shortcut(msg) => {
                if std::env::var_os("SANAGA_DEBUG_MENU").is_some() {
                    eprintln!("page shortcut {msg:?} -> {:?}", shortcut_name(&msg));
                }
                if let Some(name) = shortcut_name(&msg) {
                    if name == "quit" {
                        self.quit_app();
                    } else {
                        self.run_shortcut(name);
                    }
                }
            }
            WebEvent::Privacy(list) => self.privacy = list,
            WebEvent::DownloadAsk { tab, site, ask } => {
                if tab != 0 && !self.tabs.iter().any(|t| t.id == tab) {
                    // (its tab closed meanwhile: nobody to ask)
                    crate::page::answer_downloads(&[ask], false);
                } else if let Some(q) = self.download_asks.iter_mut().find(|q| q.tab == tab && q.site == site) {
                    q.asks.push(ask);
                } else {
                    self.download_asks.push(plus::DownloadAsk { tab, site, asks: vec![ask] });
                }
            }
            WebEvent::DownloadStarted { tab } => {
                // seen from its start: the bar says how far it is
                self.downloads_bar = true;
                // (a tab opened for the file alone has no page to show: it
                // shows the downloads, not an empty page)
                if let Some(t) = self.tabs.iter_mut().find(|t| t.id == tab) {
                    if t.web.as_ref().is_some_and(|w| w.shows_nothing()) {
                        t.loading = false;
                        t.view = View::Internal(Internal::Downloads);
                    }
                }
            }
            WebEvent::DownloadDone { url, path, ok, private } => {
                // (a download that never got a place: only its address is known)
                let path = path.unwrap_or_else(|| net::download_dir().join(net::safe_download_name(url.split(['?', '#']).next().and_then(|u| u.rsplit('/').next()).unwrap_or(""))));
                let bytes = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| tr("téléchargement").into());
                let error = if ok { String::new() } else { tr("le téléchargement n’a pas abouti").into() };
                self.store.add_download(store::Download { name, path, bytes, ok, time: store::now(), error, private });
                self.downloads_bar = true;
            }
        }
    }

    /// Create, place, show or hide the WebKit views to match the tabs.
    pub(super) fn sync_web(&mut self, content: Rect) {
        if !self.web_ok {
            return;
        }
        // the window's first picture comes before the web engine starts
        if self.web_context.is_none() {
            if self.frame < 2 {
                self.ctx.request_repaint();
                return;
            }
            self.ensure_engine();
        }
        let mut overlay = self.menu_open
            || self.suggest_open
            || self.share_open
            || self.overview_open
            || self.tab_search_open
            || self.bm_popover
            || self.bm_undo.is_some()
            || self.translate_ask
            || self.identity_ask
            || self.site_panel
            || self.container_ask.is_some()
            || self.overflow_open
            || self.switcher.is_some()
            || self.ai_menu_open
            || self.profile_open
            || self.group_editor.is_some()
            || self.shown_dialog().is_some()
            || egui::Popup::is_any_open(&self.ctx);
        // A menu or a panel over a page: the interface is drawn again in a
        // see-through layer above the page, which stays alive under it
        // (shell.rs). One frame after the menu opens: by then the interface
        // leaves the page area clear. The keyboard goes to the interface
        // meanwhile, and back to the page afterwards.
        let tab_live = self.tabs.get(self.active).is_some_and(|t| matches!(t.view, View::Web) && t.web.is_some() && t.web_shown);
        let live = overlay && !self.overview_open && self.device.is_none() && tab_live && crate::shell::live_overlay_available();
        let ready = live && self.live_overlay;
        if live != self.live_overlay {
            self.live_overlay = live;
            self.ctx.request_repaint();
        }
        crate::shell::set_live_overlay(ready);
        if ready != self.live_shown {
            self.live_shown = ready;
            if ready {
                crate::shell::focus_interface();
            } else if !self.ctx.memory(|m| m.focused().is_some()) {
                if let Some(w) = self.tabs.get(self.active).and_then(|t| t.web.as_ref()).filter(|_| tab_live) {
                    use gtk::prelude::WidgetExt;
                    w.webview().grab_focus();
                }
            }
        }
        if live {
            overlay = false;
        }
        // Where that layer can't be used (the mobile simulator, a system
        // without it): the page sits above Sanaga's drawing, so take a
        // picture of it first and show that picture while the menu is open
        // (instead of a blank page).
        let active_id = self.tabs.get(self.active).map(|t| t.id).unwrap_or(0);
        while let Ok((id, img)) = self.freeze_rx.try_recv() {
            if overlay && id == active_id && self.freeze_asked.is_some() {
                self.freeze = Some((id, self.ctx.load_texture("page-freeze", img, egui::TextureOptions::LINEAR)));
            }
        }
        if overlay && !self.overview_open {
            let tab = &self.tabs[self.active];
            let has_freeze = self.freeze.as_ref().is_some_and(|f| f.0 == active_id);
            if !has_freeze && matches!(tab.view, View::Web) && tab.web_shown {
                let now = self.ctx.input(|i| i.time);
                match self.freeze_asked {
                    None => {
                        // first the picture GTK already has (instant)
                        let quick = tab.web.as_ref().and_then(|w| crate::shell::widget_texture(&w.webview())).and_then(super::tabs::surface_to_full_image);
                        if let Some(img) = quick {
                            self.freeze = Some((active_id, self.ctx.load_texture("page-freeze", img, egui::TextureOptions::LINEAR)));
                            self.freeze_asked = Some(now);
                        } else if let Some(w) = &tab.web {
                            let (tx, ctx) = (self.freeze_tx.clone(), self.ctx.clone());
                            w.webview().snapshot(webkit6::SnapshotRegion::Visible, webkit6::SnapshotOptions::NONE, None::<&webkit6::gio::Cancellable>, move |res| {
                                if let Some(img) = res.ok().and_then(super::tabs::surface_to_full_image) {
                                    let _ = tx.send((active_id, img));
                                }
                                ctx.request_repaint();
                            });
                            self.freeze_asked = Some(now);
                            overlay = false;
                        }
                    }
                    // keep the page for a moment while its picture is being taken
                    Some(t) if now - t < 0.25 => {
                        overlay = false;
                        self.ctx.request_repaint_after(std::time::Duration::from_millis(16));
                    }
                    _ => {}
                }
            }
        } else if !overlay {
            self.freeze = None;
            self.freeze_asked = None;
        }
        // The page area, as distances from the window's edges: GTK keeps the
        // page there by itself while the window is resized (same frame).
        // mobile simulator: the page takes the device's screen size (scaled to
        // fit), with a mobile identity for phones and tablets
        if self.device_identity_stale() {
            self.apply_device_identity();
        }
        let dev_scale = self.device_scale(content);
        // (typing an address in the device: its frame steps aside for the field)
        self.device_overlay(content, overlay || self.device_url_edit.is_some());
        let content = match self.device_viewport(content) {
            Some(r) => r.translate(vec2(0.0, -1.0)),
            None => content,
        };
        let zf = self.ctx.zoom_factor();
        let win = self.ctx.content_rect();
        // (a page that fills the screen starts at the very top: no line
        // of the interface is left above it)
        let line = if self.page_fullscreen.is_some() { 0.0 } else { 1.0 };
        let insets = [(content.left() - win.left()) * zf, (content.top() + line - win.top()) * zf, (win.right() - content.right()) * zf, (win.bottom() - content.bottom()) * zf]
            .map(|v| v.round().max(0.0) as i32);
        crate::shell::set_page_area(insets);
        let active = self.active;
        // Split view: the tab in use and its companion side by side, each in
        // its half of the page area (the first of the pair on the left),
        // under a thin bar that says which one is in use.
        let partner = self.split_partner();
        self.split_shown = None;
        let mut halves: Option<([i32; 4], [i32; 4], usize)> = None;
        if let (Some(p), Some((left_id, _))) = (partner, self.split) {
            let (bar, gap) = (3.0, 2.0);
            // (a mobile preview: a phone's width on the right, the page keeps the rest)
            let phone = self.tabs[p].companion || self.tabs[active].companion;
            let mid = if phone { (content.right() - 393.0 - gap).max(content.left() + 320.0).round() } else { content.center().x.round() };
            let left = Rect::from_min_max(pos2(content.left(), content.top() + bar), pos2(mid - gap / 2.0, content.bottom()));
            let right = Rect::from_min_max(pos2(mid + gap / 2.0, content.top() + bar), content.right_bottom());
            let place = |r: Rect| [(r.left() - win.left()) * zf, (r.top() + 1.0 - win.top()) * zf, (win.right() - r.right()) * zf, (win.bottom() - r.bottom()) * zf].map(|v| v.round().max(0.0) as i32);
            let left_index = if self.tabs[active].id == left_id { active } else { p };
            halves = Some((place(left), place(right), left_index));
            self.split_shown = Some((left, right, left_index == active));
            // the companion's page starts if it was asleep
            let t = &mut self.tabs[p];
            if t.web.is_none() && t.web_pending.is_none() {
                t.sleeping = false;
                t.loading = true;
                t.web_pending = Some(t.url().to_string());
            }
        }
        // (addresses on a port browsers refuse: the engine shows a blank
        // page and says nothing, so Sanaga says it — see below)
        let mut blocked: Vec<(u64, String)> = Vec::new();
        for i in 0..self.tabs.len() {
            let show = (i == active || Some(i) == partner) && matches!(self.tabs[i].view, View::Web) && !overlay;
            if self.tabs[i].web.is_none() {
                // A tab's page only starts when the tab is shown (100 open tabs
                // don't mean 100 running pages).
                if i != active && Some(i) != partner && !std::mem::take(&mut self.tabs[i].load_behind) {
                    if self.tabs[i].web_pending.is_some() {
                        self.tabs[i].loading = false;
                    }
                    continue;
                }
                let Some(url) = self.tabs[i].web_pending.take() else { continue };
                let by_person = std::mem::take(&mut self.tabs[i].web_by_person);
                let w = self.build_webview(i);
                // a mobile preview's page introduces itself as a phone, with touch
                if self.tabs[i].companion {
                    use webkit6::prelude::*;
                    let wk = w.webview();
                    if let Some(st) = WebViewExt::settings(&wk) {
                        st.set_user_agent(Some(super::devices::IOS_PHONE_UA));
                    }
                    if let Some(ucm) = wk.user_content_manager() {
                        ucm.add_script(&webkit6::UserScript::new(super::devices::TOUCH_JS, webkit6::UserContentInjectedFrames::AllFrames, webkit6::UserScriptInjectionTime::Start, &[], &[]));
                    }
                }
                self.prepare_view(i, &w, show);
                if crate::guard::restricted_port(&url) {
                    blocked.push((self.tabs[i].id, url.clone()));
                } else {
                    // (a tab brought back or reopened: its page comes with
                    // the pages it had before and after it)
                    let restored = self.tabs[i].saved_state.take().is_some_and(|state| !url.starts_with(super::source::HTML_MARK) && w.restore_state(&state));
                    if !restored {
                        load_into(&w, &url, by_person);
                    }
                }
                self.tabs[i].web = Some(w);
                self.tabs[i].web_shown = show;
                self.tabs[i].web_zoom = 1.0;
                continue;
            }
            let tab = &mut self.tabs[i];
            // A tab that now shows something else than its web page (one of
            // Sanaga's own pages, the Reader, a protected site's notice):
            // the page ends. Only hidden, it went on running under what is
            // shown — its sound, its camera and microphone, its messages —
            // with nothing on screen to stop it. Going back loads it again.
            if tab.web.is_some() && tab.web_pending.is_none() && !matches!(tab.view, View::Web) {
                tab.web = None;
                tab.web_shown = false;
                tab.audio = false;
                continue;
            }
            let Some(w) = &tab.web else { continue };
            if let Some(url) = tab.web_pending.take() {
                if crate::guard::restricted_port(&url) {
                    blocked.push((tab.id, url));
                } else {
                    load_into(w, &url, std::mem::take(&mut tab.web_by_person));
                }
            }
            if show != tab.web_shown {
                let _ = w.set_visible(show);
                tab.web_shown = show;
            }
            if show {
                let place = match halves {
                    Some((left, right, left_index)) => {
                        if i == left_index {
                            left
                        } else {
                            right
                        }
                    }
                    None => insets,
                };
                crate::shell::place_view(&w.webview(), place);
            }
            // in the simulator the page is scaled with the drawn device
            // (there the tab's own zoom is left out: at 125 % a phone 393
            // points wide was given 314 to the page, under a bar that
            // still said 393)
            let simulated = i == active && self.device.is_some();
            let want = if simulated { dev_scale } else { tab.zoom };
            if (want - tab.web_zoom).abs() > 0.001 {
                let _ = w.zoom(want as f64);
                tab.web_zoom = want;
            }
        }
        for (tab, url) in blocked {
            self.show_load_error(tab, &url, crate::page::LoadError::BlockedPort, "");
        }
    }

    /// A new page joins the window: placed, set up (privacy, sound, cache,
    /// permissions, input) and shown if its tab is.
    fn prepare_view(&mut self, i: usize, w: &PageView, show: bool) {
        let wk = w.webview();
        crate::shell::attach(&wk);
        let _ = w.set_visible(show);
        // Safari's "Prevent cross-site tracking"
        if let Some(s) = wk.network_session() {
            s.set_itp_enabled(self.store.settings.itp);
        }
        wk.set_is_muted(self.tabs[i].muted);
        // test aid (debug builds only): SANAGA_HWACCEL=never|always
        #[cfg(debug_assertions)]
        {
            if let Some(st) = WebViewExt::settings(&wk) {
                use webkit6::HardwareAccelerationPolicy as H;
                match std::env::var("SANAGA_HWACCEL").as_deref() {
                    Ok("never") => st.set_hardware_acceleration_policy(H::Never),
                    Ok("always") => st.set_hardware_acceleration_policy(H::Always),
                    _ => {}
                }
            }
        }
        // smaller caches: less memory per page
        if let Some(c) = wk.web_context() {
            c.set_cache_model(webkit6::CacheModel::DocumentBrowser);
        }
        super::plus::watch_permissions(w, self.tabs[i].id, self.perm_queue.clone(), self.ctx.clone());
        watch_page_input(w, self.tabs[i].id, self.web_tx.clone(), self.ctx.clone());
        // (the keyboard goes to the tab in use, not to its companion in a split view)
        if show && i == self.active {
            use gtk::prelude::WidgetExt;
            wk.grab_focus();
        }
    }

    /// Pages that sites opened with window.open (sign-in, payment…): each
    /// becomes a new tab next to its opener, already loading.
    pub(super) fn adopt_popups(&mut self) {
        let list: Vec<(u64, u64, PageView)> = self.popups.borrow_mut().drain(..).collect();
        for (opener, id, pv) in list {
            let (private, group, container) = self.tabs.iter().find(|t| t.id == opener).map(|t| (t.private, t.group, t.container.clone())).unwrap_or((false, 0, String::new()));
            let has_opener = self.tabs.iter().any(|t| t.id == opener);
            let i = self.open_tab("sanaga://newtab", private);
            self.focus_address = false;
            let t = &mut self.tabs[i];
            t.id = id;
            t.group = group;
            // (a page opened by test software has no opener)
            t.parent = has_opener.then_some(opener);
            t.container = container;
            t.view = View::Web;
            t.loading = true;
            t.web_pending = None;
            t.address.clear();
            if let Some(e) = t.entries.get_mut(t.idx) {
                e.url = "about:blank".into();
            }
            self.prepare_view(i, &pv, true);
            let t = &mut self.tabs[i];
            t.web = Some(pv);
            t.web_shown = true;
            t.web_zoom = 1.0;
            // right after its opener in the tab row
            if let Some(o) = self.tabs.iter().position(|t| t.id == opener) {
                let to = (o + 1).min(self.tabs.len() - 1);
                self.move_tab(i, to);
            }
        }
    }

    /// Extensions switched on or off, or removed: every open page gets the
    /// new set at once (it reloads), not only the tabs opened afterwards.
    pub(super) fn refresh_extensions(&mut self) {
        let maker = self.page_maker();
        let own: Vec<&str> = maker.scripts.iter().map(|s| s.as_str()).collect();
        let page: Vec<&str> = maker.page_scripts.iter().map(|s| s.as_str()).collect();
        for t in &self.tabs {
            if let Some(w) = &t.web {
                w.set_scripts(&own, &page);
            }
        }
    }

    /// Try an extension that is not switched on, in one tab only: that
    /// page is loaded again with it, shown, and a bar there says so — to
    /// see what it does on a real page before it is allowed everywhere.
    pub(super) fn try_extension(&mut self, tab: u64, id: &str, name: &str) {
        let maker = self.page_maker();
        let own: Vec<&str> = maker.scripts.iter().map(|s| s.as_str()).collect();
        let mut on = self.store.extensions_on.clone();
        on.push(id.to_string());
        let with_it = crate::extensions::init_script(&on);
        let Some(i) = self.tabs.iter().position(|t| t.id == tab) else { return };
        let Some(w) = &self.tabs[i].web else { return };
        w.set_scripts(&own, &[&with_it]);
        self.ext_trial = Some((tab, id.to_string(), name.to_string()));
        self.current_group = self.tabs[i].group;
        self.active = i;
    }

    /// End the trial: the page goes back to the extensions switched on
    /// (with this one among them when `keep`).
    pub(super) fn end_extension_trial(&mut self, keep: bool) {
        let Some((tab, id, name)) = self.ext_trial.take() else { return };
        if keep {
            if !self.store.extensions_on.contains(&id) {
                // (every open page gets it, this one included)
                self.toggle_extension(&id);
            }
            if self.ext_review.as_deref() == Some(id.as_str()) {
                self.ext_review = None;
            }
            self.extension_tried_and_kept(&id);
            self.say(&tf("« {} » est activée : elle s’applique aux pages ouvertes.", &[&name]));
            return;
        }
        let maker = self.page_maker();
        let own: Vec<&str> = maker.scripts.iter().map(|s| s.as_str()).collect();
        let page: Vec<&str> = maker.page_scripts.iter().map(|s| s.as_str()).collect();
        if let Some(w) = self.tabs.iter().find(|t| t.id == tab).and_then(|t| t.web.as_ref()) {
            w.set_scripts(&own, &page);
        }
    }

    pub(super) fn extension_trial_visible(&self) -> bool {
        !self.focus_mode && self.ext_trial.as_ref().is_some_and(|(tab, _, _)| self.tabs.get(self.active).is_some_and(|t| t.id == *tab))
    }

    /// In the tab where an extension is being tried.
    pub(super) fn extension_trial_bar(&mut self, ui: &mut Ui, th: &Theme) {
        let Some((_, _, name)) = self.ext_trial.clone() else { return };
        let mut act: Option<bool> = None;
        ui.horizontal_centered(|ui| {
            ui.add_space(14.0);
            let (r, _) = ui.allocate_exact_size(vec2(16.0, 16.0), egui::Sense::hover());
            crate::icons::paint(ui.painter(), r, crate::icons::Icon::Puzzle, th.accent);
            ui.add_space(6.0);
            ui.add(egui::Label::new(egui::RichText::new(tf("Essai de « {} » sur cette page seulement : elle n’est pas encore activée.", &[&name])).size(13.0).color(th.text)).truncate());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.add_space(12.0);
                if ui.button(tr("Arrêter l’essai")).clicked() {
                    act = Some(false);
                }
                if ui.add(egui::Button::new(egui::RichText::new(tr("Activer l’extension")).color(th.on_accent)).fill(th.accent).corner_radius(CornerRadius::same(8))).clicked() {
                    act = Some(true);
                }
            });
        });
        if let Some(keep) = act {
            self.end_extension_trial(keep);
        }
    }

    /// Switch an extension on or off.
    pub(super) fn toggle_extension(&mut self, id: &str) {
        if let Some(p) = self.store.extensions_on.iter().position(|x| x == id) {
            self.store.extensions_on.remove(p);
        } else {
            self.store.extensions_on.push(id.to_string());
        }
        self.store.save_extensions();
        self.refresh_extensions();
    }

    /// Remove one of the person's extensions (its file goes too).
    pub(super) fn delete_extension(&mut self, id: &str) {
        if let Some(name) = id.strip_prefix("fichier:") {
            let path = crate::extensions::folder().join(name);
            if path.parent() == Some(crate::extensions::folder().as_path()) {
                let _ = std::fs::remove_file(path);
                super::settings::extensions_changed();
            }
        }
        self.store.extensions_on.retain(|x| x != id);
        self.store.save_extensions();
        self.refresh_extensions();
        self.notice = Some((tr("Extension supprimée.").into(), self.ctx.input(|i| i.time)));
    }

    /// `sanaga --automation`: test software speaking WebDriver (through
    /// WebKit's own driver, see docs/AUTOMATION.md) may start a session.
    /// Each page it asks for is a new tab of this window, which keeps
    /// nothing and shares nothing with the person's profile.
    pub(super) fn allow_automation(&self) {
        let Some(engine) = &self.web_context else { return };
        let maker = self.page_maker();
        engine.ctx.set_automation_allowed(true);
        engine.ctx.connect_automation_started(move |_, session| {
            let info = webkit6::ApplicationInfo::new();
            info.set_name("Sanaga");
            let mut v = env!("CARGO_PKG_VERSION").split('.').map(|n| n.parse::<u64>().unwrap_or(0));
            info.set_version(v.next().unwrap_or(0), v.next().unwrap_or(0), v.next().unwrap_or(0));
            session.set_application_info(&info);
            let maker = maker.clone();
            session.connect_create_web_view(None, move |_| {
                let id = maker.ids.get();
                maker.ids.set(id + 1);
                let page = maker.make(id, false, None, "");
                let view = page.webview();
                // (it becomes a tab at the next frame: see adopt_popups)
                maker.popups.borrow_mut().push((0, id, page));
                maker.repaint.request_repaint();
                view
            });
        });
    }

    pub(super) fn page_maker(&self) -> PageMaker {
        let extensions = crate::extensions::init_script(&self.store.extensions_on);
        PageMaker {
            ctx: self.web_context.clone(),
            base: self.web_dir.clone(),
            scripts: Rc::new(vec![
                SHORTCUT_JS.to_string(),
                MEDIA_JS.to_string(),
                LANG_JS.to_string(),
                SOURCE_LINKS_JS.to_string(),
                ERROR_ACTIONS_JS.to_string(),
                super::accounts::PASSWORD_JS.to_string(),
            ]),
            tx: self.web_tx.clone(),
            repaint: self.ctx.clone(),
            popups: self.popups.clone(),
            ids: self.popup_ids.clone(),
            page_scripts: Rc::new(vec![extensions]),
            automation: self.automation,
        }
    }

    fn build_webview(&self, i: usize) -> PageView {
        let tab = &self.tabs[i];
        self.page_maker().make(tab.id, tab.private, None, &tab.container)
    }

    /// Find in a WebKit page (uses the page's own search).
    /// Find in a web page: the engine's own search (all matches marked,
    /// and their number told — `window.find` gave neither). `fresh`: the
    /// words changed.
    pub(super) fn web_find(&mut self, backwards: bool, fresh: bool) {
        if fresh {
            self.find_web = None;
            self.find_at = None;
            self.find_counted = false;
            self.find_fresh = true;
        }
        if let Some(w) = self.tabs.get(self.active).and_then(|t| t.web.as_ref()) {
            if self.find_query.is_empty() {
                w.find_done();
            } else {
                w.find(&self.find_query, backwards, fresh);
            }
        }
    }

    /// The find bar closes: the marks leave the pages (the words are kept
    /// for the next time, as in other browsers).
    pub(super) fn close_find(&mut self) {
        self.find_open = false;
        self.find_web = None;
        self.find_at = None;
        for t in &self.tabs {
            if let Some(w) = &t.web {
                w.find_done();
            }
        }
    }
}
