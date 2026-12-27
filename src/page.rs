//! One web page shown by WebKit (WebKitGTK 6, GTK 4), as a normal part of
//! Sanaga's window: GTK composes the page and the rest of the window together
//! on the graphics card, in the same frame.

use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use webkit6::prelude::*;
use webkit6::{CookiePersistentStorage, LoadEvent, NetworkSession, UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebContext, WebView};

pub type R<T> = Result<T, ()>;

/// What a page tells Sanaga.
pub enum PageSignal {
    Started(String),
    Finished(String),
    Title(String),
    NewWindow(String),
    Message(String),
    /// The page closed itself (`window.close()`, e.g. a sign-in window when done).
    Close,
    /// The page's engine process stopped (a crash, or too much memory: true).
    Crashed(bool),
    /// A page tool asked from the page's right-click menu: what, and the
    /// address it is about (a link…).
    Tool(&'static str, String),
    /// WebKit loaded the page's icon (the page's address, the icon as PNG).
    Favicon(String, Vec<u8>),
    /// A link opened elsewhere, as browsers do: Ctrl+click or middle click
    /// (0, a tab behind), Ctrl+Shift+click (1, a tab in front), Shift+click
    /// (2, a new window).
    OpenLink(String, u8),
    /// The page could not be loaded: its address, what went wrong (see
    /// `LoadError`) and the engine's own words.
    LoadFailed(String, LoadError, String),
    /// The page asks something (alert, confirm, prompt, leave the page, a
    /// login): Sanaga shows it in its own design (see `dialog`).
    Dialog(u64),
    /// The address shown changed (also without a load: pushState, #anchor).
    Uri(String),
    /// What was on its way will not come, or is not what the person asked
    /// for any more: the address bar says the page shown again.
    Stays,
    /// A link to a site whose videos need a DRM WebKit doesn't have
    /// (Netflix…): not loaded here; Sanaga opens it where it plays.
    Protected(String),
    /// The link under the mouse (None: none any more).
    Hover(Option<String>),
    /// The page asked to fill the screen (a video's full-screen button),
    /// or left it.
    Fullscreen(bool),
    /// A site starts a download by itself: the question's number, the site.
    DownloadAsk(u64, String),
    /// A download of this page has its place and is on its way.
    DownloadStarted,
    /// Find in page: how many times the words are in the page (0: nowhere).
    Found(u32),
    /// Find in page: which match is shown (1 is the first of the page), and
    /// for a new search how many Sanaga counted itself — the place is told
    /// only when that agrees with the engine's count.
    FoundAt(u32, Option<u32>),
}

/// Which match of a search is the one selected: "3/8", or "3/" when the
/// whole page is not counted again (going to the next match). The page's
/// shown text is read in order — hidden parts and scripts left out, as the
/// engine does — accents and capitals ignored, spaces taken as one.
const FIND_PLACE_JS: &str = r#"function (q, whole) {
  var sel = window.getSelection();
  if (!sel || !sel.rangeCount || !document.body) return '';
  var norm = function (t) { return t.normalize('NFD').replace(/[\u0300-\u036f]/g, '').toLowerCase().replace(/\s+/g, ' '); };
  q = norm(q);
  if (!q) return '';
  var count = function (parts) {
    var t = norm(parts.join('')), n = 0, i = 0;
    while ((i = t.indexOf(q, i)) >= 0) { n++; i += q.length; }
    return n;
  };
  var r = sel.getRangeAt(0), start = r.startContainer;
  // the block a piece of text is in: the nearest parent that is not inline
  var blocks = new Map();
  var block = function (el) {
    var b = blocks.get(el);
    if (b === undefined) {
      b = getComputedStyle(el).display.indexOf('inline') === 0 && el.parentElement ? block(el.parentElement) : el;
      blocks.set(el, b);
    }
    return b;
  };
  var walk = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT | NodeFilter.SHOW_ELEMENT, {
    acceptNode: function (n) {
      if (n.nodeType === 3) return NodeFilter.FILTER_ACCEPT;
      var tag = n.tagName;
      if (tag === 'BR') return NodeFilter.FILTER_ACCEPT;
      // (what is not shown is not searched, nor anything inside it)
      if (tag === 'SCRIPT' || tag === 'STYLE' || tag === 'NOSCRIPT' || tag === 'TEMPLATE') return NodeFilter.FILTER_REJECT;
      var shown = n.checkVisibility ? n.checkVisibility({ visibilityProperty: true }) : n.getClientRects().length > 0;
      return shown ? NodeFilter.FILTER_SKIP : NodeFilter.FILTER_REJECT;
    }
  });
  var before = [], all = [], at = 0, last = null, n;
  while ((n = walk.nextNode())) {
    if (at === 0 && (n === start || (start.nodeType !== 3 && r.comparePoint(n, 0) >= 0))) {
      if (n === start) before.push(n.data.slice(0, r.startOffset));
      at = count(before) + 1;
      if (!whole) return at + '/';
    }
    // (a line break, and the passage from a block to the next, end a line:
    // no word runs across them)
    var piece = n.nodeType === 3 ? n.data : '\n';
    var home = n.nodeType === 3 && n.parentElement ? block(n.parentElement) : last;
    if (last && home !== last) piece = '\n' + piece;
    last = home;
    if (at === 0) before.push(piece);
    if (whole) all.push(piece);
  }
  if (at === 0) return '';
  return at + '/' + count(all);
}"#;

/// The address of the page with the selected words as a text fragment
/// (`#:~:text=`): opened, the page scrolls to them and marks them.
const LINK_TO_SELECTION_JS: &str = r#"(function () {
  var s = String(window.getSelection()).replace(/\s+/g, ' ').trim();
  if (!s) return '';
  var enc = function (t) { return encodeURIComponent(t).replace(/-/g, '%2D'); };
  var w = s.split(' ');
  var frag = w.length > 12 ? enc(w.slice(0, 5).join(' ')) + ',' + enc(w.slice(-5).join(' ')) : enc(s);
  return location.href.split('#')[0] + '#:~:text=' + frag;
})()"#;

/// The engine's own menu lines, in Sanaga's language. WebKit names them in
/// the system's language — in English when it has no translation — and
/// Sanaga has its own: the menu spoke two languages at once.
fn stock_label(action: webkit6::ContextMenuAction) -> Option<&'static str> {
    use crate::i18n::tr;
    use webkit6::ContextMenuAction as A;
    Some(match action {
        A::OpenLink => tr("Ouvrir le lien"),
        // (a "new window" of the engine is a tab in Sanaga)
        A::OpenLinkInNewWindow => tr("Ouvrir le lien dans un nouvel onglet"),
        A::DownloadLinkToDisk => tr("Télécharger le fichier lié"),
        A::CopyLinkToClipboard => tr("Copier l’adresse du lien"),
        A::OpenImageInNewWindow => tr("Ouvrir l’image dans un nouvel onglet"),
        A::DownloadImageToDisk => tr("Enregistrer l’image sous…"),
        A::CopyImageToClipboard => tr("Copier l’image"),
        A::CopyImageUrlToClipboard => tr("Copier l’adresse de l’image"),
        A::OpenFrameInNewWindow => tr("Ouvrir le cadre dans un nouvel onglet"),
        A::GoBack => tr("Précédent"),
        A::GoForward => tr("Suivant"),
        A::Stop => tr("Arrêter"),
        A::Reload => tr("Actualiser"),
        A::Copy => tr("Copier"),
        A::Cut => tr("Couper"),
        A::Paste => tr("Coller"),
        A::PasteAsPlainText => tr("Coller sans mise en forme"),
        A::Delete => tr("Supprimer"),
        A::SelectAll => tr("Tout sélectionner"),
        A::InsertEmoji => tr("Insérer un émoji"),
        A::InputMethods => tr("Méthodes de saisie"),
        A::Unicode => tr("Insérer un caractère de contrôle Unicode"),
        A::NoGuessesFound => tr("Aucune suggestion"),
        A::IgnoreSpelling => tr("Ignorer ce mot"),
        A::LearnSpelling => tr("Ajouter au dictionnaire"),
        A::IgnoreGrammar => tr("Ignorer la grammaire"),
        A::FontMenu => tr("Police"),
        A::Bold => tr("Gras"),
        A::Italic => tr("Italique"),
        A::Underline => tr("Souligné"),
        A::Outline => tr("Contour"),
        A::InspectElement => tr("Inspecter l’élément"),
        A::OpenVideoInNewWindow => tr("Ouvrir la vidéo dans un nouvel onglet"),
        A::OpenAudioInNewWindow => tr("Ouvrir l’audio dans un nouvel onglet"),
        A::CopyVideoLinkToClipboard => tr("Copier l’adresse de la vidéo"),
        A::CopyAudioLinkToClipboard => tr("Copier l’adresse de l’audio"),
        A::ToggleMediaControls => tr("Afficher ou masquer les commandes"),
        A::ToggleMediaLoop => tr("Lire en boucle"),
        A::EnterVideoFullscreen => tr("Plein écran"),
        A::MediaPlay => tr("Lecture"),
        A::MediaPause => tr("Pause"),
        A::MediaMute => tr("Couper ou rétablir le son"),
        A::DownloadVideoToDisk => tr("Enregistrer la vidéo sous…"),
        A::DownloadAudioToDisk => tr("Enregistrer l’audio sous…"),
        // (a spelling suggestion is the word itself; the rest is not the engine's)
        _ => return None,
    })
}

/// The engine's menu, put in order before Sanaga adds its lines: each line
/// renamed (greyed or ticked as the engine had it), "Stop" left out when
/// nothing loads, no rule at the top, the bottom or twice in a row. The
/// inspector's line is taken out and handed back: it goes last.
fn tidy_menu(menu: &webkit6::ContextMenu, loading: bool, no_unnamed: bool) -> Option<webkit6::ContextMenuItem> {
    use gtk::glib::translate::IntoGlib;
    use webkit6::{ContextMenuAction as A, ContextMenuItem};
    let mut inspect = None;
    let lines = menu.items();
    menu.remove_all();
    for line in lines {
        if line.is_separator() {
            if !menu.last().is_none_or(|l| l.is_separator()) {
                menu.append(&line);
            }
            continue;
        }
        let action = line.stock_action();
        if (action == A::Stop && !loading) || (action == A::Custom && no_unnamed) {
            continue;
        }
        let renamed = match (stock_label(action), line.submenu()) {
            (None, _) => line,
            (Some(label), Some(inner)) => {
                tidy_menu(&inner, loading, false);
                // (a menu belongs to one line at a time)
                line.set_submenu(None::<&webkit6::ContextMenu>);
                ContextMenuItem::with_submenu(label, &inner)
            }
            (Some(label), None) => {
                let was = line.gaction();
                let ticked = was.as_ref().and_then(|a| a.state()).and_then(|s| s.get::<bool>()) == Some(true);
                if ticked {
                    // (a renamed line can't carry a tick: this one keeps the engine's words)
                    line
                } else if was.is_some_and(|a| !a.is_enabled()) {
                    // greyed, as the engine had it: a renamed line of the
                    // engine comes back usable, so this is a line of
                    // Sanaga's that does nothing and says so
                    let grey = gtk::gio::SimpleAction::new(&format!("sanaga-unavailable-{}", action.into_glib()), None);
                    grey.set_enabled(false);
                    ContextMenuItem::from_gaction(&grey, label, None)
                } else {
                    ContextMenuItem::from_stock_action_with_label(action, label)
                }
            }
        };
        if action == A::InspectElement {
            inspect = Some(renamed);
        } else {
            menu.append(&renamed);
        }
    }
    if let Some(last) = menu.last().filter(|l| l.is_separator()) {
        menu.remove(&last);
    }
    inspect
}

/// Why a page did not load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadError {
    /// The site's name does not exist (DNS).
    NotFound,
    /// No internet connection.
    Offline,
    /// The server refused the connection.
    Refused,
    /// The server or the network did not answer in time.
    Timeout,
    /// The site's certificate is not valid (the connection is not private).
    Certificate,
    /// A local file that is not there.
    NoFile,
    /// A port browsers never open (it belongs to other services: mail, FTP…).
    BlockedPort,
    /// A site reported as phishing or as spreading malware (see danger.rs).
    Dangerous,
    Other,
}

/// What a page asks, for Sanaga's own dialog.
#[derive(Clone, Debug, PartialEq)]
pub enum DialogKind {
    Alert,
    Confirm,
    Prompt(String),
    /// "Leave this page?" (unsaved changes)
    Leave,
    /// A login asked by the site (HTTP authentication): the realm.
    Login(String),
}

#[derive(Clone, Debug)]
pub struct DialogInfo {
    pub kind: DialogKind,
    pub message: String,
    /// Where it comes from (the page's site).
    pub host: String,
}

enum Pending {
    /// (with the page that asks)
    Script(webkit6::ScriptDialog, gtk::glib::WeakRef<WebView>),
    Auth(webkit6::AuthenticationRequest),
}

thread_local! {
    static DIALOGS: RefCell<Vec<(u64, Pending, DialogInfo)>> = const { RefCell::new(Vec::new()) };
    static NEXT_DIALOG: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
    /// Certificates the person accepted to go on with, per host (this run only).
    static TLS_SEEN: RefCell<Vec<(String, gtk::gio::TlsCertificate)>> = const { RefCell::new(Vec::new()) };
}

fn keep_dialog(p: Pending, info: DialogInfo) -> u64 {
    let key = NEXT_DIALOG.with(|n| {
        let k = n.get();
        n.set(k + 1);
        k
    });
    DIALOGS.with(|d| d.borrow_mut().push((key, p, info)));
    key
}

/// What dialog `key` asks (None once answered).
pub fn dialog(key: u64) -> Option<DialogInfo> {
    DIALOGS.with(|d| d.borrow().iter().find(|x| x.0 == key).map(|x| x.2.clone()))
}

/// Answer dialog `key`: OK / Cancel, the text typed (prompt), or the user
/// name and password (login).
/// Sanaga quits: every question still waiting gets "no". A page waiting for
/// its answer holds its engine process, and the engine in turn waited for
/// that process when the window closed — Sanaga stayed there, window gone,
/// for more than half a minute.
pub fn dismiss_dialogs() {
    let keys: Vec<u64> = DIALOGS.with(|d| d.borrow().iter().map(|x| x.0).collect());
    for key in keys {
        answer_dialog(key, false, "", "");
    }
}

pub fn answer_dialog(key: u64, ok: bool, text: &str, password: &str) {
    let Some((_, p, _)) = DIALOGS.with(|d| {
        let mut d = d.borrow_mut();
        d.iter().position(|x| x.0 == key).map(|i| d.remove(i))
    }) else {
        return;
    };
    match p {
        Pending::Script(s, page) => {
            // "Leave this page?" No: what was asked for is given up
            if !ok && s.dialog_type() == webkit6::ScriptDialogType::BeforeUnloadConfirm {
                if let Some(st) = page.upgrade().and_then(|v| view_state(&v)) {
                    *st.https_try.borrow_mut() = None;
                    st.shown.borrow_mut().stays();
                    tell(&st, PageSignal::Stays);
                }
            }
            match s.dialog_type() {
                webkit6::ScriptDialogType::Confirm | webkit6::ScriptDialogType::BeforeUnloadConfirm => s.confirm_set_confirmed(ok),
                webkit6::ScriptDialogType::Prompt => {
                    if ok {
                        s.prompt_set_text(text);
                    } else {
                        s.confirm_set_confirmed(false);
                    }
                }
                _ => {}
            }
            s.close();
        }
        Pending::Auth(r) => {
            if ok {
                r.authenticate(Some(&webkit6::Credential::new(text, password, webkit6::CredentialPersistence::ForSession)));
            } else {
                r.cancel();
            }
        }
    }
}

/// Go on to `host` despite its certificate (the person said so), and reload.
pub fn accept_certificate(view: &WebView, host: &str) {
    let cert = TLS_SEEN.with(|t| t.borrow().iter().find(|(h, _)| h == host).map(|(_, c)| c.clone()));
    if let (Some(c), Some(s)) = (cert, view.network_session()) {
        s.allow_tls_certificate_for_host(&c, host);
        if let Some(st) = view_state(view) {
            asks_itself(&st);
        }
        view.reload();
    }
}

/// What kind of failure an engine error is.
fn classify(e: &gtk::glib::Error) -> Option<LoadError> {
    use gtk::gio;
    // a load replaced by another, a download, a stop: not an error to show
    if e.matches(webkit6::NetworkError::Cancelled) || e.matches(webkit6::PolicyError::FrameLoadInterruptedByPolicyChange) || e.matches(webkit6::PolicyError::CannotShowMimeType) {
        return None;
    }
    if e.matches(webkit6::NetworkError::FileDoesNotExist) {
        return Some(LoadError::NoFile);
    }
    if e.matches(webkit6::PolicyError::CannotUseRestrictedPort) {
        return Some(LoadError::BlockedPort);
    }
    // "Offline" only when the error itself says the network can't be
    // reached (or a name can't be resolved with no network at all): the
    // system's network monitor alone is sometimes wrong while the connection
    // works, and every failure then looked like "no Internet"
    let offline = !gio::NetworkMonitor::default().is_network_available();
    let msg = e.message().to_lowercase();
    // (encrypted DNS: Sanaga's relay says "no such host" when the resolver
    // knows no such name — the engine only sees its proxy's answer)
    if e.matches(gio::IOErrorEnum::HostUnreachable) && DNS_RELAY.with(|r| r.borrow().is_some()) {
        return Some(if offline && !crate::doh::answers() { LoadError::Offline } else { LoadError::NotFound });
    }
    if e.matches(gio::ResolverError::NotFound) || e.matches(gio::ResolverError::TemporaryFailure) || msg.contains("resolv") || msg.contains("name or service not known") {
        return Some(if offline { LoadError::Offline } else { LoadError::NotFound });
    }
    if e.matches(gio::IOErrorEnum::ConnectionRefused) || msg.contains("refused") {
        return Some(LoadError::Refused);
    }
    if e.matches(gio::IOErrorEnum::TimedOut) || msg.contains("timed out") || msg.contains("timeout") {
        return Some(LoadError::Timeout);
    }
    if e.matches(gio::IOErrorEnum::NetworkUnreachable) || e.matches(gio::IOErrorEnum::HostUnreachable) {
        return Some(LoadError::Offline);
    }
    if msg.contains("certificate") || msg.contains("tls") {
        return Some(LoadError::Certificate);
    }
    Some(LoadError::Other)
}

/// Makes the page a site opens with `window.open` (sign-in, payment windows):
/// it gets the opener's page as its related view, so the two can talk to each
/// other as on any browser. Returns the new page.
pub type PopupMaker = Rc<dyn Fn(&WebView) -> Option<WebView>>;

/// The web engine of one profile: its processes (context) and its network
/// session (cookies, cache, site data, downloads).
#[derive(Clone, PartialEq)]
pub struct Engine {
    pub ctx: WebContext,
    pub session: NetworkSession,
}

thread_local! {
    /// One web engine per profile folder, shared by all of Sanaga's windows
    /// (two engines must never write the same cookies and site data).
    static ENGINES: RefCell<Vec<(PathBuf, Engine)>> = const { RefCell::new(Vec::new()) };
    /// The session of private tabs: nothing kept on disk.
    static PRIVATE: RefCell<Option<NetworkSession>> = const { RefCell::new(None) };
    /// Where finished downloads are reported: one receiver per window.
    static DOWNLOAD_SINKS: RefCell<Vec<(usize, DownloadSink)>> = const { RefCell::new(Vec::new()) };
    /// The ad and tracker blocker, and the rule that stops web fonts, once
    /// WebKit has compiled them.
    static BLOCKER: RefCell<Option<webkit6::UserContentFilter>> = const { RefCell::new(None) };
    static NO_FONTS: RefCell<Option<webkit6::UserContentFilter>> = const { RefCell::new(None) };
    /// The big block lists (EasyList, EasyPrivacy), compiled by WebKit (see blocklist.rs).
    static LISTS: RefCell<Vec<webkit6::UserContentFilter>> = const { RefCell::new(Vec::new()) };
    static FILTERS_DIR: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    /// The open pages (to give them the blocker once it is ready).
    static VIEWS: RefCell<Vec<gtk::glib::WeakRef<WebView>>> = const { RefCell::new(Vec::new()) };
    /// Download names picked whose files are not created yet.
    static RESERVED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
    /// What Sanaga follows for each open page.
    static VIEW_STATES: RefCell<Vec<(gtk::glib::WeakRef<WebView>, Rc<ViewState>)>> = const { RefCell::new(Vec::new()) };
    /// Downloads waiting for the person's answer, sites allowed to download
    /// (until Sanaga quits), and the windows that ask.
    static PENDING_DOWNLOADS: RefCell<Vec<PendingDownload>> = const { RefCell::new(Vec::new()) };
    /// (kept per network session: a profile, a container, the private
    /// tabs; in memory only)
    static DOWNLOAD_SITES: RefCell<Vec<(Option<NetworkSession>, String)>> = const { RefCell::new(Vec::new()) };
    static DOWNLOAD_ASK_SINKS: RefCell<Vec<(usize, AskSink)>> = const { RefCell::new(Vec::new()) };
    /// The proxy of the settings, and the sessions it is given to (a
    /// profile's, its containers', the private tabs').
    static PROXY: RefCell<String> = const { RefCell::new(String::new()) };
    /// Encrypted DNS: Sanaga's own relay (see doh.rs), given to the
    /// sessions as their proxy while no other proxy is in use.
    static DNS_RELAY: RefCell<Option<String>> = const { RefCell::new(None) };
    static SESSIONS: RefCell<Vec<gtk::glib::WeakRef<NetworkSession>>> = const { RefCell::new(Vec::new()) };
    /// "HTTPS first" (the setting); the sites that did not answer over
    /// https since Sanaga started (asked over http straight away); and the
    /// last https addresses Sanaga made itself from a name typed without
    /// `http://` or `https://` (they may fall back to http too).
    static HTTPS_FIRST: Cell<bool> = const { Cell::new(false) };
    static HTTP_ONLY: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static SCHEMELESS: RefCell<std::collections::VecDeque<String>> = const { RefCell::new(std::collections::VecDeque::new()) };
    /// Sites reported as dangerous that the person chose to see anyway
    /// (until Sanaga quits).
    static DANGER_ALLOWED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// Should Sanaga warn before showing this address (a site reported as
/// phishing or malware, which the person has not chosen to see anyway)?
pub fn dangerous(address: &str) -> bool {
    let host = host_of_uri(address);
    crate::danger::listed(&host) && !DANGER_ALLOWED.with(|a| a.borrow().contains(&host))
}

/// The person chose to see this reported site anyway: no warning for it
/// until Sanaga quits.
pub fn allow_dangerous(host: &str) {
    DANGER_ALLOWED.with(|a| {
        let mut a = a.borrow_mut();
        if !a.iter().any(|h| h == host) {
            a.push(host.to_string());
        }
    });
}

/// The proxy pages go through (the settings' text: see `guard::proxy_choice`),
/// given to every session, now and when one is made.
pub fn set_proxy(setting: &str) {
    if PROXY.with(|p| p.replace(setting.trim().to_string())) == setting.trim() {
        return;
    }
    let sessions: Vec<NetworkSession> = SESSIONS.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|w| w.upgrade().is_some());
        s.iter().filter_map(|w| w.upgrade()).collect()
    });
    for session in sessions {
        apply_proxy(&session);
    }
}

/// Encrypted DNS: the relay the pages go through (`None`: the usual way).
/// Given only while pages go straight to the sites: a proxy resolves the
/// names itself.
pub fn set_dns_relay(relay: Option<String>) {
    if DNS_RELAY.with(|r| r.replace(relay.clone())) == relay {
        return;
    }
    let sessions: Vec<NetworkSession> = SESSIONS.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|w| w.upgrade().is_some());
        s.iter().filter_map(|w| w.upgrade()).collect()
    });
    for session in sessions {
        apply_proxy(&session);
    }
}

fn apply_proxy(session: &NetworkSession) {
    use crate::guard::ProxyChoice;
    use webkit6::{NetworkProxyMode, NetworkProxySettings};
    // (this computer itself is always reached directly)
    let custom = |address: &str| NetworkProxySettings::new(Some(address), &["localhost", "127.0.0.1", "::1"]);
    let relay = DNS_RELAY.with(|r| r.borrow().clone());
    match crate::guard::proxy_choice(&PROXY.with(|p| p.borrow().clone())) {
        // (no proxy in use: the names go through the encrypted DNS's relay)
        Some(ProxyChoice::System | ProxyChoice::Direct) if relay.is_some() => session.set_proxy_settings(NetworkProxyMode::Custom, Some(&custom(relay.as_deref().unwrap_or_default()))),
        Some(ProxyChoice::System) => session.set_proxy_settings(NetworkProxyMode::Default, None),
        Some(ProxyChoice::Direct) => session.set_proxy_settings(NetworkProxyMode::NoProxy, None),
        Some(ProxyChoice::Custom(address)) => session.set_proxy_settings(NetworkProxyMode::Custom, Some(&custom(&address))),
        // not an address a proxy can have: nothing leaves by another way
        // (a proxy nothing answers at)
        None => session.set_proxy_settings(NetworkProxyMode::Custom, Some(&custom("http://127.0.0.1:1"))),
    }
}

/// A session Sanaga has just made: it follows the settings' proxy, and its
/// downloads go by Sanaga's rules (a safe and free name, a question when a
/// site starts one by itself). Done here, for every session there is — a
/// profile's, a container's, a guest window's, each new private one: a
/// session left out would be under WebKit's own rules.
fn new_session(session: &NetworkSession) {
    SESSIONS.with(|s| s.borrow_mut().push(session.downgrade()));
    watch_downloads(session, report_download);
    if !PROXY.with(|p| p.borrow().is_empty()) || DNS_RELAY.with(|r| r.borrow().is_some()) {
        apply_proxy(session);
    }
}

/// "HTTPS first": on or off (the settings).
pub fn set_https_first(on: bool) {
    HTTPS_FIRST.with(|h| h.set(on));
}

/// An https address Sanaga made itself from a name typed without its
/// `https://` ("exemple.org"): if the site has no https, http is tried.
pub fn note_schemeless(address: &str) {
    SCHEMELESS.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|a| a != address);
        s.push_back(address.to_string());
        while s.len() > 16 {
            s.pop_front();
        }
    });
}

/// How long a site may take to start answering over https before http is
/// tried (a site without https often does not refuse: it says nothing).
const HTTPS_PATIENCE: Duration = Duration::from_secs(5);

/// The address to ask for when the person opens `address` in this view:
/// the https one first when the setting says so, with the http one kept to
/// fall back on (`ViewState::https_try`).
fn https_first(v: &WebView, st: &ViewState, address: &str) -> String {
    *st.https_try.borrow_mut() = None;
    if !HTTPS_FIRST.with(|h| h.get()) {
        return address.to_string();
    }
    let known_http = |a: &str| HTTP_ONLY.with(|h| h.borrow().iter().any(|x| *x == host_of_uri(a)));
    let (https, http) = match crate::guard::https_first(address) {
        Some(https) if !known_http(address) => (https, address.to_string()),
        Some(_) => return address.to_string(),
        // a name typed without its scheme, which Sanaga wrote with https
        None => match crate::guard::http_instead(address).filter(|http| SCHEMELESS.with(|s| s.borrow().iter().any(|a| a == address)) && crate::guard::https_first(http).is_some()) {
            Some(http) if known_http(address) => return http,
            Some(http) => (address.to_string(), http),
            None => return address.to_string(),
        },
    };
    *st.https_try.borrow_mut() = Some((https.clone(), http));
    // (nothing after a while: http, as when the site refuses)
    let (weak, tried) = (v.downgrade(), https.clone());
    gtk::glib::timeout_add_local_once(HTTPS_PATIENCE, move || {
        let Some(v) = weak.upgrade() else { return };
        let Some(st) = view_state(&v) else { return };
        if st.https_try.borrow().as_ref().is_some_and(|(h, _)| *h == tried) {
            http_instead(&v, &st, &tried);
        }
    });
    https
}

/// The https address tried first did not answer (refused, a certificate
/// that is not the site's, nothing at all): its http address is asked for,
/// and the site is asked over http until Sanaga quits. False when `failed`
/// is not an address being tried.
fn http_instead(v: &WebView, st: &ViewState, failed: &str) -> bool {
    let tried = st.https_try.borrow().as_ref().is_some_and(|(https, _)| https == failed || host_of_uri(https) == host_of_uri(failed));
    if !tried {
        return false;
    }
    let Some((_, http)) = st.https_try.take() else { return false };
    http_only(&host_of_uri(&http));
    st.asked.borrow_mut().sent_on(&http);
    st.shown.borrow_mut().again();
    ask_engine(v, st, &http);
    true
}

/// The page itself is about to be asked for again, or one of its history.
fn asks_itself(st: &ViewState) {
    let mut shown = st.shown.borrow_mut();
    shown.asks("", false);
    shown.sends("");
}

/// Ask again for a page whose load Sanaga itself just ended (over https,
/// with its site's settings).
fn ask_again(v: &WebView, address: &str) {
    match view_state(v) {
        Some(st) => {
            st.shown.borrow_mut().again();
            ask_engine(v, &st, address);
        }
        None => v.load_uri(address),
    }
}

/// Give the engine an address to load.
fn ask_engine(v: &WebView, st: &ViewState, address: &str) {
    st.shown.borrow_mut().sends(address);
    v.load_uri(address);
}

/// This site has no https (or its https sends back to http): it is asked
/// over http until Sanaga quits.
fn http_only(host: &str) {
    HTTP_ONLY.with(|h| {
        let mut h = h.borrow_mut();
        if !h.iter().any(|x| x == host) {
            h.push(host.to_string());
        }
    });
}

/// What Sanaga follows for one open page.
#[derive(Default)]
struct ViewState {
    /// The address of the page shown, and the one the person asked for
    /// while it is on its way (see `guard::Shown`, `follow_address`).
    shown: RefCell<crate::guard::Shown>,
    /// The address of the page that opened this one (window.open): until a
    /// page of its own is shown, what is on its screen comes from there.
    opener: RefCell<String>,
    /// When the person last acted in the page itself (a click or key that
    /// navigates: WebKit's user gesture), and whether a download has already
    /// used that action. Forgotten when a new page is shown.
    gesture: Cell<Option<Instant>>,
    gesture_used: Cell<bool>,
    /// When the person asked Sanaga to open an address in this view (typed,
    /// a favourite…; never a restored tab): only a download that this very
    /// navigation turns into may use it (it ends when a page is shown).
    typed: Cell<Option<Instant>>,
    /// The address the person asked this view for (typed, or a link they
    /// clicked), until a page answers: when a file does, however long the
    /// site takes, it is the file they asked for (see `guard::Asked`).
    asked: RefCell<crate::guard::Asked>,
    /// The download about to start is that file.
    asked_file: Cell<bool>,
    /// When a key was last pressed in the page (seen by GTK).
    key_at: Cell<Option<Instant>>,
    /// This page was opened by another one, or opened one itself: they
    /// share an engine process.
    related: Cell<bool>,
    /// How this page speaks to the interface (for a key the page left
    /// unused, which comes back through the window).
    tell: RefCell<Option<Rc<dyn Fn(PageSignal)>>>,
    /// The page shown is Sanaga's own error page (set when it is shown,
    /// from `error_next` set when it is asked for).
    error_shown: Cell<bool>,
    error_next: Cell<bool>,
    /// The site whose settings the view has now (see `apply_site`).
    site: RefCell<String>,
    /// How the page shown was received: 0 not known or not over HTTPS,
    /// 1 with a certificate the system trusts, 2 with one it does not
    /// (the person chose to go on).
    tls: Cell<u8>,
    /// The address asked for again so that its site's settings count from
    /// the start of its page (never twice for the same address).
    asked_again: RefCell<String>,
    /// "HTTPS first": the https address being tried in place of the http
    /// one asked for, and that http one (until a page is shown or it fails).
    https_try: RefCell<Option<(String, String)>>,
    /// The engine process the page runs in, as it told Sanaga (see
    /// page-helper/): when it started, and its number as it sees it.
    process: Cell<Option<(u64, u32)>>,
}

/// The person acted in this page (a click or key that navigates): it may
/// start one download.
fn mark_gesture(v: &WebView) {
    if let Some(s) = view_state(v) {
        s.gesture.set(Some(Instant::now()));
        s.gesture_used.set(false);
    }
}

/// This view, or a frame of its page, is about to go somewhere (see
/// `guard::Asked`; where a site sends on comes with `follow_loads`).
fn about_to_go(v: &WebView, action: &webkit6::NavigationAction) {
    if let (false, Some(st), Some(uri)) = (action.is_redirect(), view_state(v), action.request().and_then(|r| r.uri())) {
        st.asked.borrow_mut().goes_to(&uri, action.is_user_gesture(), Instant::now());
    }
}

/// Whose address the view says, told by the engine as it goes: a page on its
/// way, one that answers, one that never will, a page that moves by itself
/// (history.pushState, an #anchor). (First of its listeners: what the others
/// read is up to date.)
fn follow_address(view: &WebView) {
    view.connect_load_changed(|v, ev| {
        let Some(st) = view_state(v) else { return };
        let uri = v.uri().map(|u| u.to_string()).unwrap_or_default();
        match ev {
            LoadEvent::Started => {
                let asked = st.shown.borrow().asked().is_some();
                st.shown.borrow_mut().starts(&uri);
                if asked && st.shown.borrow().asked().is_none() {
                    tell(&st, PageSignal::Stays);
                }
            }
            LoadEvent::Committed => {
                let made_of = v.main_resource().and_then(|r| r.uri());
                st.shown.borrow_mut().answers(&uri, made_of.as_deref());
            }
            LoadEvent::Finished => settle(v, &st),
            _ => {}
        }
    });
    // (when its state changes, the engine tells one part after the other:
    // read once it has said them all)
    view.connect_is_loading_notify(settle_soon);
    view.connect_uri_notify(settle_soon);
}

fn settle_soon(v: &WebView) {
    let weak = v.downgrade();
    gtk::glib::idle_add_local_once(move || {
        if let Some((v, st)) = weak.upgrade().and_then(|v| view_state(&v).map(|st| (v, st))) {
            settle(&v, &st);
        }
    });
}

/// What the engine says now of the view's address, for the page it shows.
fn settle(v: &WebView, st: &ViewState) {
    let (uri, loading) = (v.uri().map(|u| u.to_string()).unwrap_or_default(), v.is_loading());
    let asked = st.shown.borrow().asked().is_some();
    let moved = st.shown.borrow_mut().settles(&uri, loading);
    if !loading {
        // (what was on its way did not come: the page shown has its own
        // site's settings again)
        let host = host_of_uri(st.shown.borrow().page());
        if !st.shown.borrow().page().is_empty() && !st.site.borrow().is_empty() && *st.site.borrow() != host {
            apply_site(v, &host);
            *st.site.borrow_mut() = host;
        }
    }
    if moved {
        let page = st.shown.borrow().page().to_string();
        tell(st, PageSignal::Uri(page));
    }
    if asked && st.shown.borrow().asked().is_none() {
        tell(st, PageSignal::Stays);
    }
}

/// Tell the interface of this view (nobody for a small window of its own).
fn tell(st: &ViewState, what: PageSignal) {
    let to = st.tell.borrow().clone();
    if let Some(to) = to {
        to(what);
    }
}

/// What this view itself loads, never a frame of its page: only there does
/// the engine name a main resource, or say that a site sent the tab on.
fn follow_loads(view: &WebView) {
    follow_address(view);
    view.connect_resource_load_started(|v, resource, request| {
        if v.main_resource().as_ref() == Some(resource) {
            if let (Some(st), Some(uri)) = (view_state(v), request.uri()) {
                st.asked.borrow_mut().loads(&uri, Instant::now());
            }
        }
    });
    view.connect_load_changed(|v, ev| {
        if let (LoadEvent::Redirected, Some(st), Some(uri)) = (ev, view_state(v), v.uri()) {
            st.asked.borrow_mut().sent_on(&uri);
        }
    });
}

// (pure rules: see guard.rs, testable without GTK)
pub use crate::guard::{download_needs_ask, download_site, is_shortcut_message, message_body, GESTURE_WINDOW};

/// A download waiting for the person's answer.
struct PendingDownload {
    /// Its number: the question shown in a tab answers for the downloads it
    /// names, never for another tab's.
    ask: u64,
    download: webkit6::Download,
    /// The network session it belongs to (its allowance is kept there).
    session: Option<NetworkSession>,
    suggested: String,
    uri: String,
    site: String,
    dest: Rc<RefCell<Option<PathBuf>>>,
    denied: Rc<Cell<bool>>,
}

type AskSink = Rc<dyn Fn(u64, String)>;

/// Window `slot` shows the "Allow downloads on …?" bar (for a view that is
/// no tab: a link preview — a tab hears of its own, `PageSignal::DownloadAsk`).
pub fn add_download_ask_sink(slot: usize, ask: impl Fn(u64, String) + 'static) {
    DOWNLOAD_ASK_SINKS.with(|s| s.borrow_mut().push((slot, Rc::new(ask))));
}

/// Ask the person about a download a site started by itself, in the tab it
/// comes from.
fn ask_downloads(waiting: PendingDownload, state: Option<&Rc<ViewState>>) {
    let (ask, site) = (waiting.ask, waiting.site.clone());
    PENDING_DOWNLOADS.with(|q| q.borrow_mut().push(waiting));
    if let Some(tell) = state.and_then(|s| s.tell.borrow().clone()) {
        return tell(PageSignal::DownloadAsk(ask, site));
    }
    let active = ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    let sink = DOWNLOAD_ASK_SINKS.with(|s| {
        let s = s.borrow();
        s.iter().find(|(n, _)| *n == active).or_else(|| s.first()).map(|(_, f)| f.clone())
    });
    match sink {
        Some(f) => f(ask, site),
        // no window to ask in: the download does not happen
        None => answer_downloads(&[ask], false),
    }
}

/// The person's answer for the waiting downloads `asks`: they go to the
/// Downloads folder (and the site may download until Sanaga quits, in that
/// profile, container or private session only), or they are cancelled.
pub fn answer_downloads(asks: &[u64], allow: bool) {
    let mine: Vec<PendingDownload> = PENDING_DOWNLOADS.with(|q| {
        let mut q = q.borrow_mut();
        let (mine, rest): (Vec<PendingDownload>, Vec<PendingDownload>) = q.drain(..).partition(|p| asks.contains(&p.ask));
        *q = rest;
        mine
    });
    for p in mine {
        if allow {
            DOWNLOAD_SITES.with(|d| {
                let mut d = d.borrow_mut();
                if !d.iter().any(|(s, x)| *s == p.session && *x == p.site) {
                    d.push((p.session.clone(), p.site.clone()));
                }
            });
            choose_destination(&p.download, &p.suggested, &p.uri, &p.dest, &p.denied);
        } else {
            p.denied.set(true);
            p.download.cancel();
        }
    }
}

fn view_state(v: &WebView) -> Option<Rc<ViewState>> {
    VIEW_STATES.with(|s| {
        let mut s = s.borrow_mut();
        s.retain(|(w, _)| w.upgrade().is_some());
        s.iter().find(|(w, _)| w.upgrade().as_ref() == Some(v)).map(|(_, st)| st.clone())
    })
}

/// The page a download comes from: the one its view shows.
fn referrer_of(view: Option<&WebView>) -> String {
    view.map(shown_uri).unwrap_or_default()
}

/// The blocker is ready: the pages already open get it (from their next request).
fn blocker_ready() {
    let views: Vec<WebView> = VIEWS.with(|v| {
        let mut v = v.borrow_mut();
        v.retain(|w| w.upgrade().is_some());
        v.iter().filter_map(|w| w.upgrade()).collect()
    });
    for view in views {
        // (with the settings of the site it has now)
        let site = view_state(&view).map(|st| st.site.borrow().clone()).filter(|s| !s.is_empty());
        let host = site.unwrap_or_else(|| host_of_uri(&shown_uri(&view)));
        apply_site(&view, &host);
    }
}

/// The network blocker is switched on (Settings › Privacy).
pub static BLOCKER_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

/// The big block lists are used (Settings › Privacy).
pub static LISTS_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

fn debug_lists(what: &str) {
    if std::env::var_os("SANAGA_DEBUG_BLOCKER").is_some() {
        eprintln!("block lists: {what}");
    }
}

/// One compiled list is ready: it replaces the one of the same name.
fn list_ready(f: webkit6::UserContentFilter) {
    let id = f.identifier();
    LISTS.with(|l| {
        let mut l = l.borrow_mut();
        l.retain(|x| x.identifier() != id);
        l.push(f);
    });
    blocker_ready();
}

/// WebKit compiles one converted list (on its own thread; it takes a while).
/// `then` runs once it is compiled (or failed).
fn compile_list(store: &webkit6::UserContentFilterStore, k: usize, path: &Path, then: impl FnOnce() + 'static) {
    let started = std::time::Instant::now();
    store.save_from_file(&crate::blocklist::list_id(k), &gtk::gio::File::for_path(path), None::<&gtk::gio::Cancellable>, move |res| {
        match res {
            Ok(f) => {
                debug_lists(&format!("list {k} compiled in {:.1} s", started.elapsed().as_secs_f64()));
                list_ready(f);
            }
            // (the list kept from last time, if any, stays in use)
            Err(e) => eprintln!("listes de blocage : {e}"),
        }
        then();
    });
    debug_lists(&format!("list {k} handed to WebKit in {} ms", started.elapsed().as_millis()));
}

/// Compile the converted lists one after the other. Taking a list from
/// Sanaga holds WebKit — and so the window — for about a tenth of a second
/// (some 40 000 rules): one at a time, each once the one before is
/// compiled, it is three short holds seconds apart, once a week, instead of
/// one long one; and the compilations don't fight for the processor.
fn compile_lists(store: webkit6::UserContentFilterStore, mut files: std::collections::VecDeque<(usize, PathBuf)>) {
    let Some((k, path)) = files.pop_front() else { return };
    let next = store.clone();
    compile_list(&store, k, &path, move || compile_lists(next, files));
}

/// The big block lists: those compiled earlier are loaded at once (nothing
/// asked of the network); when they are a week old (or not there yet) they
/// are fetched and converted on a thread, then compiled by WebKit. A fetch
/// that fails changes nothing: the lists kept go on being used.
pub fn prepare_lists() {
    use crate::blocklist::{list_id, MAX_LISTS};
    let Some(dir) = FILTERS_DIR.with(|d| d.borrow().clone()) else { return };
    if !LISTS_ON.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let store = webkit6::UserContentFilterStore::new(&dir.to_string_lossy());
    let (kept, stale) = crate::blocklist::kept(&dir);
    if LISTS.with(|l| l.borrow().is_empty()) {
        for (k, path) in kept.iter().enumerate() {
            let (store2, path) = (store.clone(), path.clone());
            store.load(&list_id(k), None::<&gtk::gio::Cancellable>, move |res| match res {
                Ok(f) => list_ready(f),
                // converted but not compiled (Sanaga was closed meanwhile): compiled now
                Err(_) => compile_list(&store2, k, &path, || {}),
            });
        }
    }
    static FETCHING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if !stale || FETCHING.swap(true, std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    std::thread::spawn(move || {
        let result = crate::blocklist::update(&dir);
        gtk::glib::MainContext::default().invoke(move || {
            FETCHING.store(false, std::sync::atomic::Ordering::Relaxed);
            let (files, n) = match result {
                Ok(r) => r,
                Err(e) => return debug_lists(&format!("not updated ({e})")),
            };
            debug_lists(&format!("{n} rules in {} lists", files.len()));
            let store = webkit6::UserContentFilterStore::new(&dir.to_string_lossy());
            compile_lists(store.clone(), files.iter().cloned().enumerate().collect());
            for k in files.len()..MAX_LISTS {
                let id = list_id(k);
                LISTS.with(|l| l.borrow_mut().retain(|x| x.identifier().as_deref() != Some(id.as_str())));
                store.remove(&id, None::<&gtk::gio::Cancellable>, |_| {});
            }
        });
    });
}

/// Compile the blocker's rules (once; WebKit keeps them compiled in `dir`).
pub fn prepare_filters(dir: &Path) {
    if BLOCKER.with(|b| b.borrow().is_some()) {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    FILTERS_DIR.with(|d| *d.borrow_mut() = Some(dir.to_path_buf()));
    // a compilation cut short (Sanaga closed meanwhile) leaves its work file behind
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with("ContentRuleList-") && !name.starts_with("ContentRuleList-sanaga-") {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    prepare_lists();
    let store = webkit6::UserContentFilterStore::new(&dir.to_string_lossy());
    let rules = gtk::glib::Bytes::from_owned(crate::site_prefs::blocker_rules().into_bytes());
    store.save("sanaga-blocker", &rules, None::<&gtk::gio::Cancellable>, |res| match res {
        Ok(f) => {
            BLOCKER.with(|b| *b.borrow_mut() = Some(f));
            blocker_ready();
        }
        Err(e) => eprintln!("bloqueur : {e}"),
    });
    let fonts = gtk::glib::Bytes::from_static(crate::site_prefs::no_fonts_rules().as_bytes());
    store.save("sanaga-nofonts", &fonts, None::<&gtk::gio::Cancellable>, |res| {
        if let Ok(f) = res {
            NO_FONTS.with(|b| *b.borrow_mut() = Some(f));
        }
    });
}

/// Is this a private tab's page? (What is chosen about a site in private
/// tabs is for them only.)
fn in_private(v: &WebView) -> bool {
    let session = v.network_session();
    session.is_some() && PRIVATE.with(|p| *p.borrow() == session)
}

/// The website settings of `host` go into the page about to load: its
/// JavaScript, the blocker, its fonts, and its look.
fn apply_site(v: &WebView, host: &str) {
    let prefs = crate::site_prefs::for_host(host, in_private(v));
    if let Some(st) = WebViewExt::settings(v) {
        // (Sanaga's own scripts keep working: only the page's are stopped)
        if st.enables_javascript_markup() != prefs.js {
            st.set_enable_javascript_markup(prefs.js);
        }
        // video formats the processor would decode at a high cost (see codecs.rs)
        let hw = crate::codecs::hardware_only_types(is_video_site(host));
        if st.media_content_types_requiring_hardware_support().map(|g| g.to_string()) != hw {
            st.set_media_content_types_requiring_hardware_support(hw.as_deref());
        }
    }
    let Some(ucm) = v.user_content_manager() else { return };
    let block = prefs.blocker && BLOCKER_ON.load(std::sync::atomic::Ordering::Relaxed);
    BLOCKER.with(|b| match (block, b.borrow().as_ref()) {
        (true, Some(f)) => ucm.add_filter(f),
        _ => ucm.remove_filter_by_id("sanaga-blocker"),
    });
    // the big lists, with the blocker (and their own switch)
    if block && LISTS_ON.load(std::sync::atomic::Ordering::Relaxed) {
        LISTS.with(|l| l.borrow().iter().for_each(|f| ucm.add_filter(f)));
    } else {
        for k in 0..crate::blocklist::MAX_LISTS {
            ucm.remove_filter_by_id(&crate::blocklist::list_id(k));
        }
    }
    NO_FONTS.with(|b| match (!prefs.fonts, b.borrow().as_ref()) {
        (true, Some(f)) => ucm.add_filter(f),
        _ => ucm.remove_filter_by_id("sanaga-nofonts"),
    });
    ucm.remove_all_style_sheets();
    let css = prefs.css();
    if !css.is_empty() {
        ucm.add_style_sheet(&webkit6::UserStyleSheet::new(&css, UserContentInjectedFrames::AllFrames, webkit6::UserStyleLevel::User, &[], &[]));
    }
}

/// Would `host`'s settings change something a page's process only takes
/// when it starts (JavaScript on or off, the video formats)?
fn starts_with_process(v: &WebView, host: &str) -> bool {
    let prefs = crate::site_prefs::for_host(host, in_private(v));
    WebViewExt::settings(v).is_some_and(|st| {
        st.enables_javascript_markup() != prefs.js || st.media_content_types_requiring_hardware_support().map(|g| g.to_string()) != crate::codecs::hardware_only_types(is_video_site(host))
    })
}

/// The address of the page a view really shows (the one its scripts, its
/// dialogs and its requests belong to), whatever is on its way to it. A
/// window a page opened shows, until its own page comes, what that page puts
/// in it: it speaks in that page's name.
pub fn shown_uri(v: &WebView) -> String {
    let now = || v.uri().map(|u| u.to_string()).unwrap_or_default();
    let Some(st) = view_state(v) else { return now() };
    let page = st.shown.borrow().page().to_string();
    let opener = st.opener.borrow().clone();
    if !opener.is_empty() && (page.is_empty() || page == "about:blank") {
        return opener;
    }
    // (nothing was shown there yet, and nobody opened it)
    if page.is_empty() {
        return now();
    }
    page
}

// ------------------------------------------------------------ keyboard shortcuts

/// The key a shortcut is read from. Shortcuts are named after Latin
/// letters: on a keyboard set to another alphabet (Russian, Greek, Arabic,
/// Hebrew…) the key pressed gives another letter, and Ctrl+T, Ctrl+W or
/// Ctrl+L did nothing. The key then counts as the Latin letter it gives in
/// another layout of the same keyboard, or as the letter printed on that
/// key of a QWERTY keyboard; a key whose digit needs Shift (French AZERTY)
/// counts as that digit.
pub fn shortcut_key(display: Option<&gtk::gdk::Display>, keyval: gtk::gdk::Key, keycode: u32) -> gtk::gdk::Key {
    let ascii = |k: gtk::gdk::Key| k.to_unicode().filter(|c| c.is_ascii() && !c.is_ascii_control());
    // (arrows, F keys, Tab… and keys that already give a Latin character)
    if keyval.to_unicode().is_none() || ascii(keyval).is_some_and(|c| !digit_row_sign(c)) {
        return keyval;
    }
    let others = display.and_then(|d| d.map_keycode(keycode)).unwrap_or_default();
    // (&, ", ' and ( are 1, 3, 4 and 5 without Shift on an AZERTY keyboard:
    // Ctrl with that key is that tab. On another keyboard they stay signs.)
    if ascii(keyval).is_some() {
        return others.iter().map(|(_, k)| *k).find(|k| ascii(*k).is_some_and(|c| c.is_ascii_digit())).unwrap_or(keyval);
    }
    if let Some((_, k)) = others.iter().find(|(at, k)| at.level() == 0 && ascii(*k).is_some_and(|c| c.is_ascii_alphabetic())) {
        return *k;
    }
    if let Some((_, k)) = others.iter().find(|(_, k)| ascii(*k).is_some_and(|c| c.is_ascii_digit())) {
        return *k;
    }
    qwerty_letter(keycode).and_then(|c| gtk::gdk::Key::from_name(c.to_string())).unwrap_or(keyval)
}

/// A sign the digit keys of some keyboards give without Shift, and that is
/// no shortcut of Sanaga's by itself (- and = are: they zoom).
fn digit_row_sign(c: char) -> bool {
    matches!(c, '&' | '"' | '\'' | '(' | ')' | '!' | '_')
}

/// The letter printed on this key of a QWERTY keyboard (`keycode`: the
/// key's number as GTK gives it, the kernel's plus 8).
fn qwerty_letter(keycode: u32) -> Option<char> {
    let rows: [(u32, &str); 3] = [(24, "qwertyuiop"), (38, "asdfghjkl"), (52, "zxcvbnm")];
    rows.iter().find_map(|(first, letters)| keycode.checked_sub(*first).and_then(|k| letters.chars().nth(k as usize)))
}

/// A key press as a shortcut message ("cs:t" = Ctrl+Shift+T, ":f5").
fn shortcut_message(display: Option<&gtk::gdk::Display>, keyval: gtk::gdk::Key, keycode: u32, state: gtk::gdk::ModifierType) -> Option<String> {
    use gtk::gdk::ModifierType as M;
    let key = shortcut_key(display, keyval, keycode).to_lower();
    let name = key.name()?;
    let key: String = match name.as_str() {
        "Tab" | "ISO_Left_Tab" | "KP_Tab" => "tab".into(),
        "Delete" | "KP_Delete" => "delete".into(),
        "Page_Down" | "KP_Page_Down" => "pagedown".into(),
        "Page_Up" | "KP_Page_Up" => "pageup".into(),
        "Left" | "KP_Left" => "arrowleft".into(),
        "Right" | "KP_Right" => "arrowright".into(),
        "Home" | "KP_Home" => "home".into(),
        "KP_Add" => "+".into(),
        "KP_Subtract" => "-".into(),
        "KP_0" => "0".into(),
        "F3" | "F5" | "F6" | "F9" | "F11" | "F12" => name.to_lowercase(),
        // the keyboard's own play / pause keys
        "AudioPlay" => "mediaplay".into(),
        "AudioPause" | "AudioStop" => "mediapause".into(),
        _ => key.to_unicode().filter(|c| c.is_ascii_graphic())?.to_ascii_lowercase().to_string(),
    };
    let flag = |m: M, c: &'static str| if state.contains(m) { c } else { "" };
    Some(format!("{}{}{}:{key}", flag(M::CONTROL_MASK, "c"), flag(M::SHIFT_MASK, "s"), flag(M::ALT_MASK, "a")))
}

/// The shortcuts that are Sanaga's whatever the page does with the key
/// (as in every browser: a page cannot keep its own tab from closing).
/// The others go to the page first, and to Sanaga if the page leaves them.
fn reserved_shortcut(name: &str) -> bool {
    // (back, forward and home too: the engine takes Alt+arrow for a
    // sideways scroll of the page and never hands the key back)
    matches!(name, "new" | "window" | "private" | "reopen" | "close" | "next" | "prev" | "tabright" | "tableft" | "quit" | "back" | "fwd" | "home") || name.starts_with("tab")
}

/// A key the page was given and did not use (the engine hands it back to
/// the window): one of Sanaga's shortcuts? True when it was, and ran.
/// This also holds when the key was pressed in a frame of another site
/// inside the page, where Sanaga's own script never ran.
pub fn key_left_by_page(view: &WebView, keyval: gtk::gdk::Key, keycode: u32, state: gtk::gdk::ModifierType) -> bool {
    let Some(st) = view_state(view) else { return false };
    let Some(msg) = shortcut_message(Some(&view.display()), keyval, keycode, state) else { return false };
    // (Escape belongs to the page, except for a tool of Sanaga's at work
    // in it: its script says so)
    if msg.ends_with(":escape") || shortcut_name(&msg).is_none() {
        return false;
    }
    let tell = st.tell.borrow().clone();
    match tell {
        Some(tell) => {
            tell(PageSignal::Message(msg));
            true
        }
        None => false,
    }
}

/// The play / pause key of the keyboard, pressed while Sanaga's interface
/// has the keyboard: the shortcut it names. (Pressed in a page, the page
/// has it first, then it comes back like any other key: `key_left_by_page`.)
pub fn media_key(keyval: gtk::gdk::Key) -> Option<&'static str> {
    match keyval.name()?.as_str() {
        "AudioPlay" => Some("mediaplay"),
        "AudioPause" | "AudioStop" => Some("mediapause"),
        _ => None,
    }
}

/// What the play / pause key does in a page: the sound or video that plays
/// is paused; with "play", the first one that can play starts when none
/// does. (Next and previous are the desktop's: the engine publishes each
/// page that plays as a media player — MPRIS — with the page's own
/// commands.)
pub const MEDIA_KEY_JS: &str = "(function(play){var m=Array.prototype.slice.call(document.querySelectorAll('video,audio'));var on=m.filter(function(x){return !x.paused&&!x.ended});if(on.length){on.forEach(function(x){x.pause()});return}if(play&&m.length){var p=m[0].play();if(p&&p.catch)p.catch(function(){})}})";

/// Which of Sanaga's shortcuts a message names.
pub fn shortcut_name(msg: &str) -> Option<&'static str> {
    let (mods, key) = msg.split_once(':')?;
    let c = mods.contains('c');
    let s = mods.contains('s');
    let a = mods.contains('a');
    Some(match (c, s, a, key) {
        // Ctrl+1…8: that tab; Ctrl+9: the last one
        (true, false, false, "1") => "tab1",
        (true, false, false, "2") => "tab2",
        (true, false, false, "3") => "tab3",
        (true, false, false, "4") => "tab4",
        (true, false, false, "5") => "tab5",
        (true, false, false, "6") => "tab6",
        (true, false, false, "7") => "tab7",
        (true, false, false, "8") => "tab8",
        (true, false, false, "9") => "tablast",
        // Ctrl+F5, Shift+F5: load again without the cache
        (true, _, _, "f5") | (false, true, _, "f5") => "hardreload",
        // F3, Ctrl+G: the next match of the search; with Shift: the one before
        (_, true, _, "f3") | (true, true, _, "g") => "findprev",
        (_, false, _, "f3") | (true, false, _, "g") => "findnext",
        (false, false, true, "d") => "addr",
        (_, _, _, "mediaplay") => "mediaplay",
        (_, _, _, "mediapause") => "mediapause",
        (true, true, _, "n") => "private",
        (true, true, _, "t") => "reopen",
        (true, true, _, "b") => "bmbar",
        (true, true, _, "r") => "reader",
        (true, true, _, "\\") | (true, true, _, "|") => "overview",
        (true, true, _, "l") => "sidebar",
        (true, true, _, "o") => "overview",
        (true, true, _, "f") => "contacts",
        (true, true, _, "a") => "tabsearch",
        (true, false, false, "k") => "tabsearch",
        (true, true, _, "e") => "split",
        (true, false, false, "e") => "ask",
        (true, true, _, "delete") => "cleardata",
        (true, false, false, "s") => "savepage",
        (true, false, true, "i") => "inspector",
        (true, true, _, "i") => "inspector",
        (_, _, _, "f12") => "inspector",
        (true, true, _, "m") => "devices",
        (_, _, _, "f9") => "focus",
        (true, true, _, "y") => "summary",
        (_, _, _, "escape") => "esc",
        (true, false, false, "p") => "print",
        (true, false, false, "u") => "source",
        (_, _, _, "f11") => "fullscreen",
        (true, true, _, "d") => "readinglist",
        (true, true, _, "tab") => "prev",
        (true, _, _, "pagedown") => "tabright",
        (true, _, _, "pageup") => "tableft",
        (true, false, _, "t") => "new",
        (true, false, _, "n") => "window",
        (true, _, _, "w") => "close",
        (true, false, _, "tab") => "next",
        (true, _, _, "l") | (_, _, _, "f6") => "addr",
        (true, _, _, "r") | (_, _, _, "f5") => "reload",
        (_, _, true, "arrowleft") => "back",
        (_, _, true, "arrowright") => "fwd",
        (_, _, true, "home") => "home",
        (true, _, _, "d") => "bookmark",
        (true, _, _, "h") => "history",
        (true, _, _, "j") => "downloads",
        (true, _, _, "f") => "find",
        (true, _, _, "=") | (true, _, _, "+") => "zin",
        (true, _, _, "-") => "zout",
        (true, _, _, "0") => "zreset",
        (true, _, _, "q") => "quit",
        _ => return None,
    })
}

/// Sites that offer every video in H.264 as well (see codecs.rs).
fn is_video_site(host: &str) -> bool {
    let h = host.trim_start_matches("www.").trim_start_matches("m.").trim_start_matches("music.");
    h == "youtube.com" || h == "youtube-nocookie.com"
}

/// Set the identity (user agent) chosen for `host`, before asking for a page
/// there. True when it changed. A simulated device's identity is left alone.
fn set_identity(v: &WebView, host: &str, default_ua: &str) -> bool {
    let Some(st) = WebViewExt::settings(v) else { return false };
    let current = st.user_agent().map(|u| u.to_string()).unwrap_or_default();
    let ours = current == default_ua || crate::identity::Identity::ALL.iter().any(|i| i.user_agent() == Some(current.as_str()));
    let want = crate::identity::for_host(host, in_private(v)).user_agent().unwrap_or(default_ua).to_string();
    if !ours || want == current {
        return false;
    }
    st.set_user_agent(Some(&want));
    true
}

use crate::guard::host_of as host_of_uri;

/// A finished download: its address, its file, whether it went well, and
/// whether it is a private tab's.
type DownloadSink = Rc<dyn Fn(String, Option<PathBuf>, bool, bool)>;

/// The window used last (its number): downloads are shown there.
pub static ACTIVE_WINDOW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Window `slot` wants to hear about finished downloads.
pub fn add_download_sink(slot: usize, done: impl Fn(String, Option<PathBuf>, bool, bool) + 'static) {
    DOWNLOAD_SINKS.with(|s| s.borrow_mut().push((slot, Rc::new(done))));
}

/// Window `slot` closed.
pub fn remove_download_sink(slot: usize) {
    DOWNLOAD_SINKS.with(|s| s.borrow_mut().retain(|(n, _)| *n != slot));
    DOWNLOAD_ASK_SINKS.with(|s| s.borrow_mut().retain(|(n, _)| *n != slot));
}

fn report_download(url: String, path: Option<PathBuf>, ok: bool, private: bool) {
    let active = ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    let sink = DOWNLOAD_SINKS.with(|s| {
        let s = s.borrow();
        s.iter().find(|(n, _)| *n == active).or_else(|| s.first()).map(|(_, f)| f.clone())
    });
    if let Some(f) = sink {
        f(url, path, ok, private);
    }
}

/// A download name picked but whose file WebKit has not created yet: no
/// other download may take it meanwhile.
fn is_reserved(p: &Path) -> bool {
    RESERVED.with(|r| r.borrow().iter().any(|x| x == p))
}

fn reserve(p: &Path) {
    RESERVED.with(|r| r.borrow_mut().push(p.to_path_buf()));
}

fn release(p: &Path) {
    RESERVED.with(|r| r.borrow_mut().retain(|x| x != p));
}

/// Where a download goes: the Downloads folder, under a safe, free name
/// made from WebKit's suggestion (WebKit creates the file only if nothing
/// is there: it never replaces a file) — or where the person says, when
/// the settings ask them each time.
fn choose_destination(download: &webkit6::Download, suggested: &str, uri: &str, dest: &Rc<RefCell<Option<PathBuf>>>, denied: &Rc<Cell<bool>>) {
    let path = crate::net::download_destination(suggested, uri, is_reserved);
    if !crate::net::download_asks() {
        reserve(&path);
        start_writing(download, &path, false);
        *dest.borrow_mut() = Some(path);
        return;
    }
    // "Ask where to save each file": the system's own window, with the name
    // and the folder Sanaga would have used. The download waits meanwhile
    // (the engine has asked where to put it and goes on once told).
    let (download, dest, denied) = (download.clone(), dest.clone(), denied.clone());
    let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    crate::shell::save_dialog(&name, path.parent(), move |chosen| match chosen {
        Some(path) => {
            // (a file already there: the window asked before replacing it)
            start_writing(&download, &path, true);
            *dest.borrow_mut() = Some(path);
        }
        None => {
            denied.set(true);
            download.cancel();
        }
    });
}

/// The download starts writing its file at `path`; from here on it is
/// listed as under way (how far it is, a way to stop it).
fn start_writing(download: &webkit6::Download, path: &Path, replace: bool) {
    RUNNING.with(|r| r.borrow_mut().push(Running { download: download.clone(), path: path.to_path_buf(), stopped: false }));
    download.set_allow_overwrite(replace);
    download.set_destination(&path.to_string_lossy());
    if let Some(tell) = download.web_view().as_ref().and_then(view_state).and_then(|s| s.tell.borrow().clone()) {
        tell(PageSignal::DownloadStarted);
    }
}

/// The number of the next question about a download.
static NEXT_ASK: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// The most a page's kept state may weigh.
pub const MAX_STATE: usize = 1 << 20;

/// A download under way.
struct Running {
    download: webkit6::Download,
    path: PathBuf,
    /// The person stopped it.
    stopped: bool,
}

thread_local! {
    /// The downloads under way, for the downloads page: until now a
    /// download said nothing between its start and its end, however long.
    static RUNNING: RefCell<Vec<Running>> = const { RefCell::new(Vec::new()) };
}

/// A download under way, as the downloads page shows it.
pub struct DownloadProgress {
    pub path: PathBuf,
    /// Bytes received so far, and the size the site announced (0: not told).
    pub received: u64,
    pub total: u64,
}

/// The downloads under way (oldest first).
pub fn running_downloads() -> Vec<DownloadProgress> {
    RUNNING.with(|r| {
        r.borrow()
            .iter()
            .filter(|d| !d.stopped)
            .map(|d| DownloadProgress { path: d.path.clone(), received: d.download.received_data_length(), total: d.download.response().map(|x| x.content_length()).unwrap_or(0) })
            .collect()
    })
}

/// How many downloads are under way.
pub fn downloads_under_way() -> usize {
    RUNNING.with(|r| r.borrow().iter().filter(|d| !d.stopped).count())
}

/// Stop a download under way (the part already received is removed).
pub fn stop_download(path: &Path) {
    let found = RUNNING.with(|r| {
        r.borrow_mut().iter_mut().find(|d| d.path == path && !d.stopped).map(|d| {
            d.stopped = true;
            d.download.clone()
        })
    });
    if let Some(download) = found {
        download.cancel();
    }
}

/// A download ended: it is no longer under way. True when the person had
/// stopped it.
fn download_ended(download: &webkit6::Download) -> bool {
    RUNNING.with(|r| {
        let mut r = r.borrow_mut();
        let stopped = r.iter().any(|d| d.download == *download && d.stopped);
        r.retain(|d| d.download != *download);
        stopped
    })
}

/// The engine of a profile folder (made once, then shared by the windows).
pub fn profile_context(dir: &Path) -> Engine {
    if let Some(e) = ENGINES.with(|c| c.borrow().iter().find(|(d, _)| d == dir).map(|(_, e)| e.clone())) {
        return e;
    }
    // cookies and site data: closed to other users (folder 0700, files 0600)
    crate::store::ensure_private_dir(dir);
    crate::store::close_files(dir);
    let d = dir.to_string_lossy().to_string();
    limit_network();
    let session = NetworkSession::new(Some(&d), Some(&d));
    new_session(&session);
    if let Some(cm) = session.cookie_manager() {
        cm.set_persistent_storage(&dir.join("cookies").to_string_lossy(), CookiePersistentStorage::Text);
    }
    accept_cookies(&session);
    enable_favicons(&session);
    let engine = Engine { ctx: new_context(), session };
    secure_context(&engine);
    ENGINES.with(|cs| cs.borrow_mut().push((dir.to_path_buf(), engine.clone())));
    engine
}

/// Site icons are loaded by WebKit itself, with the page, through that
/// page's own session (Sanaga makes no request of its own for them).
fn enable_favicons(session: &NetworkSession) {
    if let Some(dm) = session.website_data_manager() {
        dm.set_favicons_enabled(true);
    }
}

/// The memory a page's process may use before WebKit starts giving memory
/// back (caches, decoded pictures, unused JavaScript memory), in MB. WebKit's
/// own default is the whole memory up to 3 GB, so it only tidies up once a
/// page uses 1 GB or more; Sanaga starts at a third of this (about 340 MB on
/// 8 GB, 680 MB from 16 GB) and is firmer from a half.
fn page_memory_limit() -> u32 {
    let total_mb = std::fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|m| m.lines().find(|l| l.starts_with("MemTotal:")).and_then(|l| l.split_whitespace().nth(1)).and_then(|k| k.parse::<u64>().ok()))
        .map(|kb| kb / 1024)
        .unwrap_or(8192);
    (total_mb / 8).clamp(768, 2048) as u32
}

fn pressure_settings() -> webkit6::MemoryPressureSettings {
    let mut s = webkit6::MemoryPressureSettings::new();
    s.set_memory_limit(page_memory_limit());
    s.set_conservative_threshold(0.33);
    s.set_strict_threshold(0.5);
    // checked every 10 s (WebKit: 30 s)
    s.set_poll_interval(10.0);
    s
}

/// The web engine's version ("2.52.6"), for crash reports.
/// The engine in use belongs to a series that no longer gets security
/// fixes: its age in months, when it is well past the next series' coming
/// (a year and a month: a distribution is given time to bring the new one).
pub fn engine_is_old(now: u64) -> Option<i64> {
    crate::guard::engine_series_age(webkit6::functions::minor_version(), now).filter(|months| *months >= 13)
}

pub fn engine_version() -> String {
    format!("{}.{}.{}", webkit6::functions::major_version(), webkit6::functions::minor_version(), webkit6::functions::micro_version())
}

/// The folder of the small library the page processes load (page-helper/:
/// it tells Sanaga which process a page runs in, for the Activity page).
/// Installed in `lib/sanaga` next to `bin`; when Sanaga runs from its build
/// folder, the library sits next to the program and is copied to a folder
/// of its own (WebKit loads every library of the folder it is given, and
/// the build folder is not Sanaga's alone). None: Activity shows the
/// processes without saying which tab each one serves.
fn helper_dir() -> Option<PathBuf> {
    static DIR: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    DIR.get_or_init(|| {
        const NAME: &str = "libsanaga_page_helper.so";
        let exe = std::env::current_exe().ok()?;
        let bin = exe.parent()?;
        for lib in ["lib", "lib64"] {
            let dir = bin.parent()?.join(lib).join("sanaga");
            if dir.join(NAME).is_file() {
                return Some(dir);
            }
        }
        let built = bin.join(NAME);
        if !built.is_file() {
            return None;
        }
        // (kept as long as Sanaga runs; removed by the system with the
        // runtime folder otherwise)
        let dir = Box::leak(Box::new(crate::guard::PrivateDir::new("sanaga-helper").ok()?));
        std::fs::copy(&built, dir.path().join(NAME)).ok()?;
        Some(dir.path().to_path_buf())
    })
    .clone()
}

/// The processes of a profile's pages, with Sanaga's memory limits.
fn new_context() -> WebContext {
    let ctx = WebContext::builder().memory_pressure_settings(&pressure_settings()).build();
    // (before the first page process starts)
    if let Some(dir) = helper_dir() {
        ctx.set_web_process_extensions_directory(&dir.to_string_lossy());
    }
    ctx
}

/// "start time:process number", as page-helper/ sends it.
fn parse_process(text: &str) -> Option<(u64, u32)> {
    let (start, pid) = text.split_once(':')?;
    Some((start.parse().ok()?, pid.parse().ok()?))
}

/// The network process's memory limits (once, before the first session).
fn limit_network() {
    static NETWORK: std::sync::Once = std::sync::Once::new();
    NETWORK.call_once(|| NetworkSession::set_memory_pressure_settings(&mut pressure_settings()));
}

/// An engine that keeps nothing (no profile folder: tests, screenshots).
pub fn ephemeral_engine() -> Engine {
    limit_network();
    let session = NetworkSession::new_ephemeral();
    new_session(&session);
    accept_cookies(&session);
    enable_favicons(&session);
    let engine = Engine { ctx: new_context(), session };
    secure_context(&engine);
    engine
}

/// Sites may keep cookies (logins…); other sites' cookies inside a page are
/// refused (third-party: trackers). Said explicitly: WebKitGTK 6's default
/// differs between versions.
fn accept_cookies(session: &NetworkSession) {
    if let Some(cm) = session.cookie_manager() {
        #[allow(unused_mut)]
        let mut policy = webkit6::CookieAcceptPolicy::NoThirdParty;
        // test aid (debug builds only): SANAGA_COOKIES=always
        #[cfg(debug_assertions)]
        {
            if std::env::var("SANAGA_COOKIES").as_deref() == Ok("always") {
                policy = webkit6::CookieAcceptPolicy::Always;
            }
        }
        cm.set_accept_policy(policy);
    }
}

/// The engine of private tabs (the profile's processes, a session that keeps nothing).
pub fn private_engine(base: Option<&Engine>) -> Engine {
    Engine { ctx: base.map(|e| e.ctx.clone()).unwrap_or_default(), session: private_session() }
}

thread_local! {
    /// How many private tabs each window has (see `note_private_tabs`).
    static PRIVATE_TABS: RefCell<Vec<(usize, usize)>> = const { RefCell::new(Vec::new()) };
}

/// Each window says how many private tabs it has. When the last private
/// tab of all windows is closed, the private session ends: its cookies and
/// sign-ins are gone, as closing a private window does in other browsers.
/// (It used to last until Sanaga quit: a private tab opened hours later
/// was still signed in.)
pub fn note_private_tabs(window: usize, count: usize) {
    let none_left = PRIVATE_TABS.with(|t| {
        let mut t = t.borrow_mut();
        t.retain(|(w, _)| *w != window);
        if count > 0 {
            t.push((window, count));
        }
        t.is_empty()
    });
    if none_left {
        if let Some(ended) = PRIVATE.with(|p| p.borrow_mut().take()) {
            // (and what was allowed in it: the next one starts afresh)
            DOWNLOAD_SITES.with(|d| d.borrow_mut().retain(|(s, _)| s.as_ref() != Some(&ended)));
            crate::site_prefs::end_private();
            crate::identity::end_private();
        }
    }
}

/// The session shared by private tabs.
fn private_session() -> NetworkSession {
    PRIVATE.with(|p| {
        p.borrow_mut()
            .get_or_insert_with(|| {
                limit_network();
                let s = NetworkSession::new_ephemeral();
                new_session(&s);
                accept_cookies(&s);
                enable_favicons(&s);
                s
            })
            .clone()
    })
}

/// Spell checking. (With WebKitGTK 6 every page always runs in its sandbox,
/// walled off from the rest of the computer.)
pub fn secure_context(engine: &Engine) {
    enable_spell_checking(&engine.ctx);
}

/// Spell checking in text fields: the interface language and English.
pub fn enable_spell_checking(ctx: &WebContext) {
    let lang = match crate::i18n::language() {
        "fr" => "fr_FR",
        "es" => "es_ES",
        "pt" => "pt_PT",
        "de" => "de_DE",
        _ => "en_US",
    };
    ctx.set_spell_checking_enabled(true);
    let langs: Vec<&str> = if lang == "en_US" { vec![lang] } else { vec![lang, "en_US"] };
    ctx.set_spell_checking_languages(&langs);
}

/// Where downloads go, and who is told when one ends.
fn watch_downloads(session: &NetworkSession, done: impl Fn(String, Option<PathBuf>, bool, bool) + 'static) {
    let done = Rc::new(done);
    session.connect_download_started(move |session, download| {
        // (a private tab's, or a guest window's: nothing says where its
        // downloads came from)
        let keeps_nothing = session.is_ephemeral();
        if std::env::var_os("SANAGA_DEBUG_DOWNLOADS").is_some() {
            eprintln!("download started {:?}", download.request().and_then(|r| r.uri()));
        }
        let failed = Rc::new(RefCell::new(false));
        let dest: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let view = download.web_view();
        let referrer = referrer_of(view.as_ref());
        // (the page it comes from is noted now: a page that closes itself
        // meanwhile does not become a download nobody is asked about)
        let state = view.as_ref().and_then(view_state);
        let from_page = view.is_some();
        // the address the person asked for turning into a download? (Known
        // as it starts: the file itself may take its time.)
        let asked = state.as_ref().is_some_and(|s| {
            let uri = download.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            s.asked_file.take() || s.asked.borrow_mut().take_file(&uri, Instant::now())
        });
        let denied = Rc::new(Cell::new(false));
        let (d2, denied2, site_ref, state2) = (dest.clone(), denied.clone(), referrer.clone(), state);
        let kept = session.downgrade();
        download.connect_decide_destination(move |download, suggested| {
            let uri = download.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            // (a download Sanaga started itself has no page: never asked; a
            // page Sanaga doesn't follow is always asked)
            if from_page {
                let session = kept.upgrade();
                let site = download_site(&site_ref, &uri);
                // a real action of the person's in that page, not used yet;
                // or the address the person opened turning into a download
                let fresh = state2.as_ref().is_some_and(|state| {
                    let recent = |t: Option<Instant>| t.is_some_and(|t| t.elapsed() <= GESTURE_WINDOW);
                    let in_page = recent(state.gesture.get()) && !state.gesture_used.get();
                    asked || in_page || recent(state.typed.get())
                });
                let allowed = DOWNLOAD_SITES.with(|d| d.borrow().iter().any(|(s, x)| *s == session && *x == site));
                if download_needs_ask(fresh, false, allowed) {
                    if download.web_view().is_none() {
                        // (its page is gone: nobody to ask, no file)
                        denied2.set(true);
                        download.cancel();
                        return true;
                    }
                    // the download waits (WebKit 2.40+) until the person answers
                    let ask = NEXT_ASK.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    ask_downloads(
                        PendingDownload { ask, download: download.clone(), session, suggested: suggested.to_string(), uri, site, dest: d2.clone(), denied: denied2.clone() },
                        state2.as_ref(),
                    );
                    return true;
                }
                // (one download per action)
                if let Some(state) = state2.as_ref().filter(|_| fresh) {
                    state.gesture_used.set(true);
                    state.typed.set(None);
                }
            }
            choose_destination(download, suggested, &uri, &d2, &denied2);
            true
        });
        let f2 = failed.clone();
        download.connect_failed(move |_, e| {
            if std::env::var_os("SANAGA_DEBUG_DOWNLOADS").is_some() {
                eprintln!("download failed: {e}");
            }
            *f2.borrow_mut() = true;
        });
        let done = done.clone();
        // (a private session that ends with its last tab lets the downloads
        // under way come to their end)
        let session = session.clone();
        download.connect_finished(move |download| {
            let _until_here = &session;
            let uri = download.request().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_default();
            let path = dest.borrow().clone();
            if let Some(p) = &path {
                release(p);
            }
            if download_ended(download) {
                // stopped by the person: nothing to show, nothing left behind
                if let Some(p) = &path {
                    let _ = std::fs::remove_file(p);
                }
                return;
            }
            if denied.get() {
                return; // the person said no: nothing to show
            }
            let ok = !*failed.borrow();
            if let (true, Some(p), true) = (ok, &path, keeps_nothing) {
                forget_origin(p);
            }
            if let (true, Some(p), false) = (ok, &path, keeps_nothing) {
                // where it came from (after redirections), for the file manager
                let from = download.response().and_then(|r| r.uri()).map(|u| u.to_string()).unwrap_or_else(|| uri.clone());
                if let Err(e) = crate::net::mark_download(p, &from, &referrer) {
                    eprintln!("download mark: {e}");
                }
            }
            done(uri, path, ok, keeps_nothing);
        });
    });
}

/// A file downloaded in a private tab: the engine writes the address it came
/// from in the file itself (and in the system's notes about files). A
/// neutral mark takes its place: the file manager still asks before opening
/// a program that comes from the Internet, and nothing says which site.
/// (The engine writes it on its own time, just after the end: looked at
/// again for a few seconds.)
fn forget_origin(path: &Path) {
    let path = path.to_path_buf();
    let clean = |p: &Path| {
        if let Err(e) = crate::guard::mark_download_unnamed(p) {
            eprintln!("download mark: {e}");
        }
        let f = gtk::gio::File::for_path(p);
        let noted =
            f.query_info("metadata::download-uri", gtk::gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gtk::gio::Cancellable>).ok().and_then(|i| i.attribute_as_string("metadata::download-uri"));
        if noted.is_some_and(|n| !n.is_empty()) {
            let _ = f.set_attribute_string("metadata::download-uri", "", gtk::gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, None::<&gtk::gio::Cancellable>);
        }
    };
    clean(&path);
    let left = Cell::new(20u32);
    gtk::glib::timeout_add_local(Duration::from_millis(250), move || {
        clean(&path);
        left.set(left.get() - 1);
        if left.get() == 0 {
            gtk::glib::ControlFlow::Break
        } else {
            gtk::glib::ControlFlow::Continue
        }
    });
}

/// Runs in the engine's PDF reader (pdf.js, in a frame of its own origin
/// that no page can be): hands it a search asked by Sanaga, and says how
/// many it found in the whole document and which one is shown.
const PDF_FIND_JS: &str = r#"(function () {
  if (location.protocol !== 'webkit-pdfjs-viewer:') return;
  var listening = false;
  window.addEventListener('message', function (e) {
    var ask = e.data && e.data.sanagaFind, app = window.PDFViewerApplication;
    if (!ask || e.source !== window.parent || !app || !app.eventBus) return;
    var tell = function (c, over) { window.parent.postMessage({ sanagaFound: [c ? c.current : 0, c ? c.total : 0, over ? 1 : 0] }, '*'); };
    if (!listening) {
      listening = true;
      app.eventBus.on('updatefindmatchescount', function (x) { tell(x.matchesCount, false); });
      // (state 3: still reading the document)
      app.eventBus.on('updatefindcontrolstate', function (x) { tell(x.matchesCount, x.state !== 3); });
    }
    if (!ask.q) return app.eventBus.dispatch('findbarclose', { source: window });
    app.eventBus.dispatch('find', { source: window, type: ask.again ? 'again' : '', query: ask.q, caseSensitive: false, entireWord: false, highlightAll: true, findPrevious: ask.back, matchDiacritics: false });
  });
})();"#;

/// Runs in Sanaga's world of the page around the reader: passes a search to
/// it, and its answers back.
const PDF_ASK_JS: &str = r#"function (ask) {
  var frame = document.querySelector('iframe');
  if (!frame || !frame.contentWindow) return;
  if (!window.__sanagaPdf) {
    window.__sanagaPdf = true;
    window.addEventListener('message', function (e) {
      var found = e.source === frame.contentWindow && e.data && e.data.sanagaFound;
      if (found) window.ipc.postMessage('pdf:' + found.map(Number).join('/'));
    });
  }
  frame.contentWindow.postMessage({ sanagaFind: ask }, '*');
}"#;

/// The JavaScript world of Sanaga's own scripts. The page's scripts (and
/// any frame inside it) can't see it, can't replace its functions and can't
/// reach its message channel: only Sanaga's scripts, run in the top frame,
/// talk to Sanaga.
pub const WORLD: &str = "sanaga";

/// The bytes of what a view shows (its main resource: a page's HTML, or a
/// PDF, a picture…) with their kind, as the engine holds them — nothing is
/// fetched again. `None`: the view shows nothing, or it is bigger than `max`.
pub fn main_resource_bytes(view: &webkit6::WebView, max: usize, then: impl FnOnce(Option<(String, Vec<u8>)>) + 'static) {
    let Some(res) = view.main_resource() else { return then(None) };
    let kind = res.response().and_then(|r| r.mime_type()).map(|m| m.to_string()).unwrap_or_default();
    if res.response().is_some_and(|r| r.content_length() > max as u64) {
        return then(None);
    }
    res.data(None::<&gtk::gio::Cancellable>, move |got| then(got.ok().filter(|b| b.len() <= max).map(|b| (kind, b))));
}

/// Gives Sanaga's scripts `window.ipc.postMessage(...)` in their world (top
/// frame only). Each message carries the address of the page that sent it,
/// so a message from a page that has navigated since is dropped
/// (`message_body`).
const IPC_JS: &str = "if (window.top === window) Object.defineProperty(window, 'ipc', { value: Object.freeze({ postMessage: function (x) { window.webkit.messageHandlers.ipc.postMessage(location.href + '\\n' + String(x)); } }) });";

/// Sanaga's scripts go into its own world; the person's extensions act on
/// the page itself (its world), without Sanaga's channel. All run in the top
/// frame only.
fn add_scripts(ucm: &UserContentManager, own: &[&str], page: &[&str]) {
    for js in std::iter::once(IPC_JS).chain(own.iter().copied()) {
        ucm.add_script(&UserScript::for_world(js, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, WORLD, &[], &[]));
    }
    for js in page {
        ucm.add_script(&UserScript::new(js, UserContentInjectedFrames::TopFrame, UserScriptInjectionTime::Start, &[], &[]));
    }
    // (the engine's PDF reader only: an origin no site can have)
    ucm.add_script(&UserScript::new(PDF_FIND_JS, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, &["webkit-pdfjs-viewer://*/*"], &[]));
}

/// How long a key press in the page vouches for the shortcut message that
/// follows it.
const KEY_WINDOW: Duration = Duration::from_millis(1500);

pub struct PageView {
    view: WebView,
    /// The search just asked is a new one (not "next" or "previous").
    find_fresh: std::rc::Rc<std::cell::Cell<bool>>,
    /// WebKit's own identity (user agent) for this page.
    default_ua: String,
    state: Rc<ViewState>,
}

impl PageView {
    /// How far the page being loaded has come (0 to 1), as the engine
    /// estimates it.
    pub fn load_progress(&self) -> f32 {
        self.view.estimated_load_progress() as f32
    }

    /// No page was ever shown in this view (it was opened for an address
    /// that turned out to be a file).
    pub fn shows_nothing(&self) -> bool {
        self.state.shown.borrow().page().is_empty()
    }

    /// Something of a site is on its screen: a page, or what the page that
    /// opened it may have put there.
    pub fn shows_a_page(&self) -> bool {
        !self.shows_nothing() || !self.state.opener.borrow().is_empty()
    }

    /// The address the person asked for here, while it is on its way (the
    /// page shown is still the one before: see `guard::Shown`).
    pub fn asked(&self) -> Option<String> {
        self.state.shown.borrow().asked().map(str::to_string)
    }

    /// Something is on its way to this view.
    pub fn awaits(&self) -> bool {
        self.state.shown.borrow().awaits()
    }

    /// Leave the full screen a page asked for (the page is asked to: the
    /// engine gives the browser no call of its own for it).
    pub fn leave_fullscreen(&self) {
        let _ = self.evaluate_own("if (document.fullscreenElement && document.exitFullscreen) document.exitFullscreen(); else if (document.webkitFullscreenElement && document.webkitExitFullscreen) document.webkitExitFullscreen();");
    }

    /// Was the page shown received over HTTPS with a certificate the
    /// system trusts (true), or with one it does not, after the person
    /// chose to go on (false)? None: not over HTTPS, or not known yet.
    pub fn secure(&self) -> Option<bool> {
        match self.state.tls.get() {
            1 => Some(true),
            2 => Some(false),
            _ => None,
        }
    }
}

impl PageView {
    /// A new page. `scripts` run at the start of every page (top frame).
    /// `opener`: the page that opened this one (its windows share the engine).
    /// `popups`: makes the pages this one opens; without it they open as new tabs.
    /// `automation`: the page belongs to a window driven by test software.
    pub fn new(
        engine: Option<&Engine>,
        private: bool,
        own: &[&str],
        page: &[&str],
        opener: Option<&WebView>,
        popups: Option<PopupMaker>,
        automation: bool,
        on: impl Fn(PageSignal) + 'static,
    ) -> PageView {
        let ucm = UserContentManager::new();
        add_scripts(&ucm, own, page);
        let on = Rc::new(on);
        let o = on.clone();
        // (the view, once made: to check where each message comes from)
        let me: Rc<RefCell<Option<gtk::glib::WeakRef<WebView>>>> = Rc::new(RefCell::new(None));
        let me2 = me.clone();
        ucm.connect_script_message_received(Some("ipc"), move |_, value| {
            let text = value.to_str().to_string();
            let Some(view) = me2.borrow().as_ref().and_then(|w| w.upgrade()) else { return };
            let Some(st) = view_state(&view) else { return };
            settle(&view, &st);
            let current = st.shown.borrow().page().to_string();
            // (Sanaga's own error page is shown under the address that
            // failed, but is a blank document to itself: its buttons speak
            // as "about:blank")
            let own_error_page = text.starts_with("about:blank\n") && st.error_shown.get();
            let Some(body) = message_body(&text, if own_error_page { "about:blank" } else { &current }) else { return };
            // a shortcut only follows a real key press in the page (seen by
            // GTK, not claimed by a script)
            if is_shortcut_message(body) && (body != ":escape" || st.key_at.get().is_none_or(|t| t.elapsed() > KEY_WINDOW)) {
                return;
            }
            o(PageSignal::Message(body.to_string()));
        });
        // Sanaga's channel exists only in Sanaga's world
        ucm.register_script_message_handler("ipc", Some(WORLD));
        // Like Safari: videos may start by themselves only without sound
        // (no page shouting at you when it opens)
        let policies = webkit6::WebsitePolicies::builder().autoplay(webkit6::AutoplayPolicy::AllowWithoutSound).build();
        let mut b = WebView::builder().user_content_manager(&ucm).website_policies(&policies);
        // (said when the page is made: the engine then lets the test software drive it)
        if automation {
            b = b.is_controlled_by_automation(true);
        }
        match opener {
            // same engine process and data as the opener
            Some(o) => b = b.related_view(o),
            None => {
                if let Some(e) = engine {
                    b = b.web_context(&e.ctx);
                    b = b.network_session(&if private { private_session() } else { e.session.clone() });
                } else if private {
                    b = b.network_session(&private_session());
                }
            }
        }
        let view = b.build();
        VIEWS.with(|v| v.borrow_mut().push(view.downgrade()));
        let state = Rc::new(ViewState::default());
        // (a page opened by another shares its engine process: neither is
        // ended alone — see `alone_in_its_process`)
        if let Some(o) = opener {
            state.related.set(true);
            *state.opener.borrow_mut() = shown_uri(o);
            if let Some(theirs) = view_state(o) {
                theirs.related.set(true);
            }
        }
        VIEW_STATES.with(|s| s.borrow_mut().push((view.downgrade(), state.clone())));
        follow_loads(&view);
        *me.borrow_mut() = Some(view.downgrade());
        // real key presses in the page (they vouch for forwarded shortcuts)
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (st, o) = (state.clone(), on.clone());
        *state.tell.borrow_mut() = Some(on.clone() as Rc<dyn Fn(PageSignal)>);
        keys.connect_key_pressed(move |c, keyval, keycode, mods| {
            st.key_at.set(Some(Instant::now()));
            // Sanaga's own shortcuts (new tab, close tab, next tab…) are
            // read here, from the keyboard, before the page sees the key:
            // they work in a frame of another site, on a page that no
            // longer answers, and on a keyboard set to another alphabet.
            // Every other key goes to the page; the ones it leaves come
            // back through the window (`key_left_by_page`).
            if let Some(msg) = shortcut_message(c.widget().map(|w| w.display()).as_ref(), keyval, keycode, mods) {
                if shortcut_name(&msg).is_some_and(reserved_shortcut) {
                    o(PageSignal::Message(msg));
                    return gtk::glib::Propagation::Stop;
                }
            }
            gtk::glib::Propagation::Proceed
        });
        view.add_controller(keys);
        if let Some(st) = WebViewExt::settings(&view) {
            st.set_enable_webgl(true);
            // drawing apps and games (Photopea, Canva, canvas games) draw
            // with the graphics card
            st.set_enable_2d_canvas_acceleration(true);
            st.set_enable_webaudio(true);
            // video calls (Meet, Teams, Jitsi…) and adaptive video streaming
            st.set_enable_webrtc(true);
            st.set_enable_media_stream(true);
            st.set_enable_mediasource(true);
            // test aid (debug builds only): let test pages open windows without a click
            #[cfg(debug_assertions)]
            {
                if std::env::var_os("SANAGA_TEST_POPUPS").is_some() {
                    st.set_javascript_can_open_windows_automatically(true);
                }
                // (a camera, a microphone and a screen made up by the engine:
                // to try the questions and the capture sign on a machine
                // that has none)
                if std::env::var_os("SANAGA_MOCK_CAPTURE").is_some() {
                    st.set_enable_mock_capture_devices(true);
                }
            }
            // (clipboard: WebKit's default, a page reads it only on a user gesture)
            st.set_enable_page_cache(true);
            st.set_enable_developer_extras(true);
            // Sanaga handles the two-finger swipe itself (shell.rs)
            st.set_enable_back_forward_navigation_gestures(false);
        }
        let o = on.clone();
        let st = state.clone();
        view.connect_load_changed(move |v, ev| {
            match ev {
                // website settings: before the new page is made. (Right
                // for an address Sanaga opens itself, a reload, back and
                // forward; for a link or a form of the page, the engine
                // still gives the page being left here — see the response
                // below, which knows where the page really comes from.)
                LoadEvent::Started | LoadEvent::Redirected => {
                    let host = host_of_uri(v.uri().as_deref().unwrap_or_default());
                    apply_site(v, &host);
                    *st.site.borrow_mut() = host;
                    // (the padlock is the page's on the screen: it stays
                    // until another page answers)
                }
                LoadEvent::Committed => {
                    let uri = st.shown.borrow().page().to_string();
                    st.error_shown.set(st.error_next.replace(false));
                    // the padlock: what the engine says of the certificate
                    // this very page came with (never for Sanaga's own
                    // error page, shown under the address that failed)
                    st.tls.set(match v.tls_info() {
                        _ if st.error_shown.get() => 0,
                        Some((_, problems)) if problems.is_empty() => 1,
                        Some(_) => 2,
                        None => 0,
                    });
                    st.asked_again.borrow_mut().clear();
                    // (the https address answered — or sent on to another
                    // page: nothing to fall back from any more)
                    *st.https_try.borrow_mut() = None;
                    // a new page: its downloads need its own actions
                    st.gesture.set(None);
                    st.typed.set(None);
                    st.asked.borrow_mut().answered();
                    st.asked_file.set(false);
                    let js = crate::site_prefs::for_host(&host_of_uri(&uri), in_private(v)).script();
                    if !js.is_empty() {
                        v.evaluate_javascript(&js, None, None, None::<&gtk::gio::Cancellable>, |_| {});
                    }
                    o(PageSignal::Started(uri))
                }
                LoadEvent::Finished => {
                    let page = st.shown.borrow().page().to_string();
                    o(PageSignal::Finished(page))
                }
                _ => {}
            }
        });
        let o = on.clone();
        view.connect_title_notify(move |v| o(PageSignal::Title(v.title().map(|t| t.to_string()).unwrap_or_default())));
        // find in page: the engine says how many it found, or that it found none
        let find_fresh = std::rc::Rc::new(std::cell::Cell::new(false));
        if let Some(find) = view.find_controller() {
            // The engine says how many matches there are, not which one it
            // shows. The match shown is the page's selection: Sanaga counts
            // the matches before it (in its own world of the page).
            let (o, fresh, page) = (on.clone(), find_fresh.clone(), view.downgrade());
            find.connect_found_text(move |f, n| {
                o(PageSignal::Found(n));
                let Some(page) = page.upgrade() else { return };
                let words = f.search_text().map(|t| t.to_string()).unwrap_or_default();
                let js = format!("({FIND_PLACE_JS})({}, {})", crate::guard::js_str(&words), fresh.replace(false));
                let o = o.clone();
                page.evaluate_javascript(&js, Some(WORLD), None, None::<&gtk::gio::Cancellable>, move |said| {
                    let said = said.map(|v| v.to_str().to_string()).unwrap_or_default();
                    if let Some((at, of)) = said.split_once('/') {
                        o(PageSignal::FoundAt(at.parse().unwrap_or(0), of.parse().ok()));
                    }
                });
            });
            let o = on.clone();
            find.connect_failed_to_find_text(move |_| o(PageSignal::Found(0)));
        }
        // where the link under the mouse goes (told when it changes)
        let o = on.clone();
        let over: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        view.connect_mouse_target_changed(move |_, hit, _| {
            let link = if hit.context_is_link() { hit.link_uri().map(|u| u.to_string()) } else { None };
            if *over.borrow() != link {
                *over.borrow_mut() = link.clone();
                o(PageSignal::Hover(link));
            }
        });
        // a video's full-screen button: the engine makes the window fill
        // the screen; Sanaga takes its own bars away (they used to stay,
        // the video filling only the page's place under them)
        let o = on.clone();
        view.connect_enter_fullscreen(move |_| {
            o(PageSignal::Fullscreen(true));
            false
        });
        let o = on.clone();
        view.connect_leave_fullscreen(move |_| {
            o(PageSignal::Fullscreen(false));
            false
        });
        // the page's icon, as WebKit loaded it
        let o = on.clone();
        view.connect_favicon_notify(move |v| {
            if let Some(tex) = v.favicon() {
                o(PageSignal::Favicon(shown_uri(v), tex.save_to_png_bytes().to_vec()));
            }
        });
        let o = on.clone();
        view.connect_create(move |v, action| {
            // window.open(): a real page linked to this one (sign-in windows
            // need it to send their answer back), shown in a new tab
            if let Some(make) = &popups {
                if let Some(w) = make(v) {
                    // the click that opened it may start a download there
                    if action.is_user_gesture() {
                        mark_gesture(&w);
                    }
                    return Some(w.upcast::<gtk::Widget>());
                }
            }
            let action = action.clone();
            if let Some(u) = action.request().and_then(|r| r.uri()) {
                o(PageSignal::NewWindow(u.to_string()));
            }
            None
        });
        // How Sanaga introduces itself, per site (Chrome for the few web apps
        // that refuse WebKit, or the person's choice): set before the page is
        // asked for. A simulated device's identity is left alone.
        let default_ua = WebViewExt::settings(&view).and_then(|s| s.user_agent()).map(|u| u.to_string()).unwrap_or_default();
        let default_ua_kept = default_ua.clone();
        let o = on.clone();
        view.connect_decide_policy(move |v, decision, kind| {
            // Ctrl+click, middle click, Shift+click on a link: a new tab or
            // window (WebKit leaves this to the browser)
            if kind == webkit6::PolicyDecisionType::NavigationAction || kind == webkit6::PolicyDecisionType::NewWindowAction {
                if let Some(a) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()) {
                    // a link to Netflix, Disney+, Spotify… (clicked, or opened
                    // in a new window): nothing is loaded here, where it can't
                    // play; Sanaga opens it where it does
                    if a.navigation_type() == webkit6::NavigationType::LinkClicked || kind == webkit6::PolicyDecisionType::NewWindowAction {
                        if let Some(u) = a.request().and_then(|r| r.uri()).map(|u| u.to_string()).filter(|u| crate::identity::protected_url(u).is_some()) {
                            decision.ignore();
                            o(PageSignal::Protected(u));
                            return true;
                        }
                    }
                    // a link to the mail program, the phone, a torrent
                    // program (mailto:, tel:, sms:, magnet:), clicked by the
                    // person: the system opens it, the page stays. (The
                    // engine cannot load such an address: the page was
                    // replaced by an error page.)
                    if a.is_user_gesture() {
                        if let Some(u) = a.request().and_then(|r| r.uri()).map(|u| u.to_string()).filter(|u| crate::guard::system_link(u)) {
                            decision.ignore();
                            gtk::gio::AppInfo::launch_default_for_uri_async(&u, None::<&gtk::gio::AppLaunchContext>, None::<&gtk::gio::Cancellable>, |_| {});
                            return true;
                        }
                    }
                    let m = a.modifiers();
                    let ctrl = m & gtk::gdk::ModifierType::CONTROL_MASK.bits() != 0;
                    let shift = m & gtk::gdk::ModifierType::SHIFT_MASK.bits() != 0;
                    let middle = a.mouse_button() == 2;
                    if std::env::var_os("SANAGA_DEBUG_MENU").is_some() {
                        eprintln!("navigation {:?} kind={kind:?} modifiers={m:#x} button={} gesture={}", a.navigation_type(), a.mouse_button(), a.is_user_gesture());
                    }
                    // (a real click only, never a script's; a web address,
                    // or a local file from a local page: never Sanaga's own
                    // pages or other schemes)
                    let page = shown_uri(v);
                    if a.navigation_type() == webkit6::NavigationType::LinkClicked && (ctrl || middle || shift) && a.is_user_gesture() {
                        if let Some(u) = a.request().and_then(|r| r.uri()).map(|u| u.to_string()).filter(|u| crate::guard::link_may_open_elsewhere(u, &page)) {
                            let how = if (ctrl || middle) && shift {
                                1
                            } else if ctrl || middle {
                                0
                            } else {
                                2
                            };
                            decision.ignore();
                            o(PageSignal::OpenLink(u, how));
                            return true;
                        }
                    }
                }
            }
            // A file the browser cannot show (archive, installer, unknown
            // type): downloaded, as in Chrome (WebKit would just ignore it).
            if kind == webkit6::PolicyDecisionType::Response {
                if let Some(r) = decision.downcast_ref::<webkit6::ResponsePolicyDecision>() {
                    if std::env::var_os("SANAGA_DEBUG_DOWNLOADS").is_some() {
                        eprintln!(
                            "response {:?} {:?} main={} shown={}",
                            r.response().and_then(|x| x.mime_type()),
                            r.response().and_then(|x| x.uri()),
                            r.is_main_frame_main_resource(),
                            r.is_mime_type_supported()
                        );
                    }
                    // A site reported as phishing or malware (wherever the
                    // address asked for led to): nothing of it is shown or
                    // run, Sanaga's warning takes its place.
                    if r.is_main_frame_main_resource() {
                        let uri = r.response().and_then(|x| x.uri()).map(|u| u.to_string()).unwrap_or_default();
                        if dangerous(&uri) {
                            decision.ignore();
                            if let Some(st) = view_state(v) {
                                *st.https_try.borrow_mut() = None;
                            }
                            o(PageSignal::LoadFailed(uri, LoadError::Dangerous, String::new()));
                            return true;
                        }
                    }
                    // "HTTPS first" for an address the page went to by
                    // itself (a script, a form, a page that sends on): only
                    // here is it known that the whole tab is going there —
                    // a frame inside a page asks the same way before. What
                    // came over http is not shown: https is asked, and http
                    // again only if the site has no https.
                    if r.is_main_frame_main_resource() {
                        let uri = r.response().and_then(|x| x.uri()).map(|u| u.to_string()).unwrap_or_default();
                        let get = r.request().and_then(|q| q.http_method()).is_none_or(|m| m == "GET");
                        if let Some(st) = view_state(v).filter(|_| get && uri.starts_with("http://")) {
                            let sent_back = st.https_try.borrow().as_ref().is_some_and(|(https, _)| host_of_uri(https) == host_of_uri(&uri));
                            if sent_back {
                                // (its https address sends back to http: the
                                // site is http, and is not asked twice)
                                *st.https_try.borrow_mut() = None;
                                http_only(&host_of_uri(&uri));
                            } else {
                                let https = https_first(v, &st, &uri);
                                if https != uri {
                                    decision.ignore();
                                    let weak = v.downgrade();
                                    st.asked.borrow_mut().sent_on(&https);
                                    gtk::glib::idle_add_local_once(move || {
                                        if let Some(v) = weak.upgrade() {
                                            ask_again(&v, &https);
                                        }
                                    });
                                    return true;
                                }
                            }
                        }
                    }
                    if r.is_main_frame_main_resource() && !r.is_mime_type_supported() {
                        let status = r.response().map(|x| x.status_code()).unwrap_or(200);
                        if (200..300).contains(&status) {
                            if let Some(st) = view_state(v) {
                                st.asked_file.set(st.asked.borrow_mut().take());
                            }
                            decision.download();
                            return true;
                        }
                    }
                    // The page about to be shown: its site's settings
                    // (JavaScript off, blocker, dark, fonts) are set now if
                    // the view still has another site's — a link clicked or
                    // a form sent in a page starts under the address of the
                    // page being left, which got its own settings again.
                    if r.is_main_frame_main_resource() {
                        if let (Some(uri), Some(st)) = (r.response().and_then(|x| x.uri()).map(|u| u.to_string()), view_state(v)) {
                            let host = host_of_uri(&uri);
                            if *st.site.borrow() != host {
                                // (JavaScript on or off and the video
                                // formats are given to a page's process
                                // when it starts, and the engine has
                                // started one for this site already)
                                let too_late = starts_with_process(v, &host);
                                apply_site(v, &host);
                                *st.site.borrow_mut() = host;
                                // so the page is asked for again, this time
                                // by Sanaga and under its own address (a
                                // form being sent goes on as it is)
                                if too_late && r.request().and_then(|q| q.http_method()).is_none_or(|m| m == "GET") && *st.asked_again.borrow() != uri {
                                    *st.asked_again.borrow_mut() = uri.clone();
                                    decision.ignore();
                                    // (once the engine has dropped this
                                    // load: asked at once, the new one
                                    // started under the old page's address)
                                    let v = v.clone();
                                    st.asked.borrow_mut().sent_on(&uri);
                                    gtk::glib::idle_add_local_once(move || ask_again(&v, &uri));
                                    return true;
                                }
                            }
                        }
                    }
                }
                return false;
            }
            // a click on the page (for its downloads: see download_needs_ask)
            if kind == webkit6::PolicyDecisionType::NavigationAction || kind == webkit6::PolicyDecisionType::NewWindowAction {
                if let Some(a) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>().and_then(|n| n.navigation_action()) {
                    if a.is_user_gesture() {
                        mark_gesture(v);
                    }
                    if kind == webkit6::PolicyDecisionType::NavigationAction {
                        about_to_go(v, &a);
                    }
                }
            }
            if kind != webkit6::PolicyDecisionType::NavigationAction {
                return false;
            }
            let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() else { return false };
            let Some(action) = nav.navigation_action() else { return false };
            // Only a link clicked by the person: WebKit asks here for the
            // frames inside a page too (a "Sign in with Google" frame…), and
            // loading such a frame's address would replace the whole tab.
            // (Addresses typed or opened by Sanaga get their identity in load_url.)
            if action.navigation_type() != webkit6::NavigationType::LinkClicked || !action.is_user_gesture() {
                return false;
            }
            let Some(req) = action.request() else { return false };
            let uri = req.uri().map(|u| u.to_string()).unwrap_or_default();
            let host = host_of_uri(&uri);
            if host.is_empty() {
                return false;
            }
            let get = req.http_method().is_none_or(|m| m == "GET");
            // "HTTPS first" for a link of the page too (one that opens in
            // this tab: a link aimed at a named frame stays in its frame)
            let target = match view_state(v) {
                Some(st) if get && action.frame_name().is_none_or(|n| n.is_empty()) => https_first(v, &st, &uri),
                _ => uri.clone(),
            };
            if !set_identity(v, &host, &default_ua) && target == uri {
                return false;
            }
            // ask again with the new identity, or over https (a form being
            // sent goes on as it is)
            if get {
                // (the tab goes where the person clicked; where a page's
                // link leads is not an address they typed: the bar waits
                // for it to answer)
                decision.ignore();
                match view_state(v) {
                    Some(st) => {
                        *st.asked.borrow_mut() = crate::guard::Asked::by_person(&target);
                        st.shown.borrow_mut().asks(&target, false);
                        ask_engine(v, &st, &target);
                    }
                    None => v.load_uri(&target),
                }
                return true;
            }
            false
        });
        // the page's right-click menu: the engine's own lines said in
        // Sanaga's language, then Sanaga's page tools, the inspector last
        let o = on.clone();
        view.connect_context_menu(move |v, menu, hit| {
            // (lines of the engine that have no name Sanaga can change come
            // with a selection: "copy link with highlight", which Sanaga
            // offers itself below, in its own language)
            let inspect = tidy_menu(menu, v.is_loading(), hit.context_is_selection() && !hit.context_is_media() && !hit.context_is_image());
            let add = |label: &str, what: &'static str, arg: String| {
                let action = gtk::gio::SimpleAction::new(&format!("sanaga-{what}"), None);
                let o = o.clone();
                action.connect_activate(move |_, _| o(PageSignal::Tool(what, arg.clone())));
                menu.append(&webkit6::ContextMenuItem::from_gaction(&action, label, None));
            };
            // words selected in the page: look them up on the web (the page
            // is asked for them when the line is chosen, in Sanaga's own
            // world: it cannot answer anything else in their place)
            if hit.context_is_selection() && !hit.context_is_editable() {
                let action = gtk::gio::SimpleAction::new("sanaga-search-selection", None);
                let (tell, page) = (o.clone(), v.downgrade());
                action.connect_activate(move |_, _| {
                    let Some(page) = page.upgrade() else { return };
                    let o = tell.clone();
                    page.evaluate_javascript("String(window.getSelection())", Some(WORLD), None, None::<&gtk::gio::Cancellable>, move |found| {
                        let words: String = found.map(|w| w.to_str().to_string()).unwrap_or_default().split_whitespace().collect::<Vec<_>>().join(" ");
                        if !words.is_empty() {
                            o(PageSignal::Tool("search-selection", words.chars().take(300).collect()));
                        }
                    });
                });
                menu.append(&webkit6::ContextMenuItem::from_gaction(&action, crate::i18n::tr("Rechercher la sélection sur le Web"), None));
                // the same words, to ask the assistant about
                let action = gtk::gio::SimpleAction::new("sanaga-ask-selection", None);
                let (tell, page) = (o.clone(), v.downgrade());
                action.connect_activate(move |_, _| {
                    let Some(page) = page.upgrade() else { return };
                    let o = tell.clone();
                    page.evaluate_javascript("String(window.getSelection())", Some(WORLD), None, None::<&gtk::gio::Cancellable>, move |found| {
                        let words = found.map(|w| w.to_str().to_string()).unwrap_or_default();
                        if !words.trim().is_empty() {
                            o(PageSignal::Tool("ask-selection", words.trim().chars().take(20_000).collect()));
                        }
                    });
                });
                menu.append(&webkit6::ContextMenuItem::from_gaction(&action, crate::i18n::tr("Demander à l’assistant…"), None));
                // a link that opens the page at these very words (a "text
                // fragment": the first and last words when there are many)
                if shown_uri(v).starts_with("http") {
                    let action = gtk::gio::SimpleAction::new("sanaga-link-to-selection", None);
                    let (tell, page) = (o.clone(), v.downgrade());
                    action.connect_activate(move |_, _| {
                        let Some(page) = page.upgrade() else { return };
                        let (o, to) = (tell.clone(), page.clone());
                        page.evaluate_javascript(LINK_TO_SELECTION_JS, Some(WORLD), None, None::<&gtk::gio::Cancellable>, move |found| {
                            let link = found.map(|w| w.to_str().to_string()).unwrap_or_default();
                            if link.starts_with("http") {
                                to.clipboard().set_text(&link);
                                o(PageSignal::Tool("link-copied", String::new()));
                            }
                        });
                    });
                    menu.append(&webkit6::ContextMenuItem::from_gaction(&action, crate::i18n::tr("Copier le lien vers ce passage"), None));
                }
            }
            if !menu.last().is_none_or(|l| l.is_separator()) {
                menu.append(&webkit6::ContextMenuItem::new_separator());
            }
            if hit.context_is_link() {
                if let Some(link) = hit.link_uri() {
                    add(crate::i18n::tr("Aperçu du lien"), "preview", link.to_string());
                    add(crate::i18n::tr("Ouvrir le lien dans un onglet privé"), "private-link", link.to_string());
                    add(crate::i18n::tr("Ouvrir le lien dans un conteneur…"), "container-link", link.to_string());
                }
            }
            if hit.context_is_media() {
                add(crate::i18n::tr("Vidéo flottante"), "pip", String::new());
            }
            add(crate::i18n::tr("Supprimer un élément de la page…"), "zap", String::new());
            add(crate::i18n::tr("Modifier le texte de la page"), "edit-text", String::new());
            add(crate::i18n::tr("Réglages de ce site…"), "site-settings", String::new());
            if let Some(inspect) = inspect {
                menu.append(&webkit6::ContextMenuItem::new_separator());
                menu.append(&inspect);
            }
            if std::env::var_os("SANAGA_DEBUG_MENU").is_some() {
                eprintln!("page menu: {} items", menu.n_items());
            }
            false
        });
        // the page did not load: Sanaga's own error page (not WebKit's)
        let o = on.clone();
        let st = state.clone();
        view.connect_load_failed(move |v, _, uri, e| {
            if std::env::var_os("SANAGA_DEBUG_MENU").is_some() {
                eprintln!("load failed {uri}: domain={} message={:?}", e.domain().as_str(), e.message());
            }
            match classify(e) {
                // "HTTPS first": the site has no https, its http address is asked
                Some(_) if http_instead(v, &st, uri) => true,
                Some(kind) => {
                    *st.https_try.borrow_mut() = None;
                    o(PageSignal::LoadFailed(uri.to_string(), kind, e.message().to_string()));
                    true
                }
                None => false,
            }
        });
        let o = on.clone();
        let st = state.clone();
        view.connect_load_failed_with_tls_errors(move |v, uri, cert, flags| {
            // "HTTPS first": https was Sanaga's idea, and what answers there
            // is not the site (a certificate for another name): the address
            // the person asked for is loaded, as without the setting
            if http_instead(v, &st, uri) {
                return true;
            }
            let host = host_of_uri(uri);
            TLS_SEEN.with(|t| {
                let mut t = t.borrow_mut();
                t.retain(|(h, _)| *h != host);
                t.push((host.clone(), cert.clone()));
            });
            o(PageSignal::LoadFailed(uri.to_string(), LoadError::Certificate, format!("{flags:?}")));
            true
        });
        // alert(), confirm(), prompt(), "leave this page?": Sanaga's dialogs
        let o = on.clone();
        view.connect_script_dialog(move |v, d| {
            let kind = match d.dialog_type() {
                webkit6::ScriptDialogType::Alert => DialogKind::Alert,
                webkit6::ScriptDialogType::Confirm => DialogKind::Confirm,
                webkit6::ScriptDialogType::Prompt => DialogKind::Prompt(d.prompt_get_default_text().map(|t| t.to_string()).unwrap_or_default()),
                _ => DialogKind::Leave,
            };
            // (the page that speaks is the one shown, not one on its way)
            let info = DialogInfo { kind, message: d.message().map(|m| m.to_string()).unwrap_or_default(), host: host_of_uri(&shown_uri(v)) };
            let key = keep_dialog(Pending::Script(d.clone(), v.downgrade()), info);
            o(PageSignal::Dialog(key));
            true
        });
        // a site asking for a user name and password (HTTP authentication)
        let o = on.clone();
        view.connect_authenticate(move |_, r| {
            if r.is_for_proxy() {
                return false;
            }
            let host = r.host().map(|h| h.to_string()).unwrap_or_default();
            let info = DialogInfo { kind: DialogKind::Login(r.realm().map(|x| x.to_string()).unwrap_or_default()), message: String::new(), host };
            let key = keep_dialog(Pending::Auth(r.clone()), info);
            o(PageSignal::Dialog(key));
            true
        });
        // the page's process says who it is (page-helper/; again after the
        // engine moves the page to another process)
        let st = state.clone();
        view.connect_user_message_received(move |_, message| {
            if message.name().as_deref() != Some("sanaga-process") {
                return false;
            }
            if let Some(who) = message.parameters().and_then(|p| p.str().and_then(parse_process)) {
                st.process.set(Some(who));
            }
            true
        });
        // a page that closes itself (window.close(), allowed by WebKit only
        // for windows a script opened): its tab closes
        let o = on.clone();
        view.connect_close(move |_| o(PageSignal::Close));
        // the page's process stopped: say so, instead of a blank page (the
        // other tabs are not touched); ending it on purpose is not a crash
        let o = on.clone();
        let st = state.clone();
        view.connect_web_process_terminated(move |_, reason| {
            st.process.set(None);
            match reason {
                webkit6::WebProcessTerminationReason::ExceededMemoryLimit => o(PageSignal::Crashed(true)),
                webkit6::WebProcessTerminationReason::Crashed => o(PageSignal::Crashed(false)),
                _ => {}
            }
        });
        PageView { view, find_fresh, default_ua: default_ua_kept, state }
    }

    pub fn webview(&self) -> WebView {
        self.view.clone()
    }
    /// The engine process this page runs in (when it started, its number as
    /// it sees it), once it has said so: see `net::processes_cached`.
    pub fn process(&self) -> Option<(u64, u32)> {
        view_state(&self.view).and_then(|s| s.process.get())
    }
    /// Does the page's process still answer? (false: stuck in a script…)
    pub fn responsive(&self) -> bool {
        self.view.is_web_process_responsive()
    }
    /// The address of the page on the screen (not what a page script claims,
    /// nor what is on its way); None when no page was shown yet.
    pub fn uri(&self) -> Option<String> {
        settle(&self.view, &self.state);
        Some(self.state.shown.borrow().page().to_string()).filter(|p| !p.is_empty())
    }
    /// Replace the scripts run in this page (extensions switched on or off)
    /// and load it again so the change shows at once.
    pub fn set_scripts(&self, own: &[&str], page: &[&str]) {
        if let Some(ucm) = self.view.user_content_manager() {
            ucm.remove_all_scripts();
            ucm.remove_all_style_sheets();
            add_scripts(&ucm, own, page);
            self.asks_itself();
            self.view.reload();
        }
    }
    /// Open an address. `by_person`: the person asked for it now (typed, a
    /// favourite, a link in Sanaga), not a restored or woken tab; if this
    /// address itself turns into a download, it goes straight to Downloads.
    pub fn load_url(&self, url: &str, by_person: bool) -> R<()> {
        if let Some(s) = view_state(&self.view) {
            s.typed.set(by_person.then(Instant::now));
            s.asked_file.set(false);
            *s.asked.borrow_mut() = if by_person { crate::guard::Asked::by_person(url) } else { Default::default() };
        }
        // (a site reported as dangerous is not even asked: the warning
        // comes as for a page that failed)
        if dangerous(url) {
            if let Some(tell) = self.state.tell.borrow().clone() {
                tell(PageSignal::LoadFailed(url.to_string(), LoadError::Dangerous, String::new()));
                return Ok(());
            }
        }
        self.state.shown.borrow_mut().asks(url, by_person);
        let url = https_first(&self.view, &self.state, url);
        self.state.asked.borrow_mut().sent_on(&url);
        set_identity(&self.view, &host_of_uri(&url), &self.default_ua);
        ask_engine(&self.view, &self.state, &url);
        Ok(())
    }
    /// Show a page Sanaga made (a page's source).
    pub fn load_own(&self, html: &str) {
        self.asks_itself();
        self.view.load_html(html, None);
    }
    fn asks_itself(&self) {
        asks_itself(&self.state);
    }
    /// Give up what is on its way: the page shown stays.
    pub fn stop(&self) {
        *self.state.https_try.borrow_mut() = None;
        self.view.stop_loading();
    }
    /// Run a script in the page's own world (the person's buttons, site
    /// settings): it has no access to Sanaga's channel.
    pub fn evaluate_script(&self, js: &str) -> R<()> {
        self.view.evaluate_javascript(js, None, None, None::<&gtk::gio::Cancellable>, |_| {});
        Ok(())
    }

    /// Run one of Sanaga's scripts in Sanaga's world (top frame), where the
    /// page can't see or change it.
    pub fn evaluate_own(&self, js: &str) -> R<()> {
        self.view.evaluate_javascript(js, Some(WORLD), None, None::<&gtk::gio::Cancellable>, |_| {});
        Ok(())
    }
    /// Ask one of Sanaga's scripts for an answer (a text), in Sanaga's
    /// world. The answer comes straight from the engine: nothing the page
    /// runs can give another in its place.
    pub fn ask_own(&self, js: &str, then: impl FnOnce(Option<String>) + 'static) {
        self.view.evaluate_javascript(js, Some(WORLD), None, None::<&gtk::gio::Cancellable>, move |found| then(found.ok().map(|v| v.to_str().to_string())));
    }
    /// Find in page with the engine's own search: every match is marked,
    /// the current one stands out, and the page tells how many there are
    /// (`PageSignal::Found`). `fresh`: the words changed; else go to the
    /// next match (the one before when `backwards`).
    pub fn find(&self, text: &str, backwards: bool, fresh: bool) {
        use webkit6::FindOptions;
        if self.shows_pdf() {
            return self.find_in_pdf(text, backwards, fresh);
        }
        let Some(find) = self.view.find_controller() else { return };
        let fresh = fresh || find.search_text().as_deref() != Some(text);
        self.find_fresh.set(fresh);
        if fresh {
            let mut how = FindOptions::CASE_INSENSITIVE | FindOptions::WRAP_AROUND;
            if backwards {
                how |= FindOptions::BACKWARDS;
            }
            find.search(text, how.bits(), 999);
        } else if backwards {
            find.search_previous();
        } else {
            find.search_next();
        }
    }
    /// The page shown is a PDF, drawn by the engine's reader.
    fn shows_pdf(&self) -> bool {
        let kind = self.view.main_resource().and_then(|r| r.response()).and_then(|r| r.mime_type());
        kind.is_some_and(|k| k.eq_ignore_ascii_case("application/pdf"))
    }

    /// Find in a PDF: asked of the reader, which searches the whole
    /// document. (The engine's own search sees only the pages already
    /// drawn, and covers the words it finds.) The answer comes as
    /// "pdf:3/97" (`PDF_ASK_JS`).
    fn find_in_pdf(&self, text: &str, backwards: bool, fresh: bool) {
        let _ = self.evaluate_own(&format!("({PDF_ASK_JS})({{ q: {}, back: {backwards}, again: {} }})", crate::guard::js_str(text), !fresh));
    }

    /// The search is over: the marks leave the page.
    pub fn find_done(&self) {
        if self.shows_pdf() {
            return self.find_in_pdf("", false, true);
        }
        if let Some(find) = self.view.find_controller() {
            find.search_finish();
        }
    }
    pub fn zoom(&self, z: f64) -> R<()> {
        self.view.set_zoom_level(z);
        Ok(())
    }
    pub fn reload(&self) -> R<()> {
        self.asks_itself();
        self.view.reload();
        Ok(())
    }
    /// What the engine keeps of this page: the pages before and after it
    /// (back, forward), where each was scrolled to, what was typed in them.
    pub fn session_state(&self) -> Option<Vec<u8>> {
        self.view.session_state().and_then(|s| s.serialize()).map(|b| b.to_vec()).filter(|b| !b.is_empty() && b.len() <= MAX_STATE)
    }

    /// Put back a state taken with `session_state` and show its page. False
    /// when it holds nothing to show (the address is then loaded as usual).
    pub fn restore_state(&self, state: &[u8]) -> bool {
        let state = webkit6::WebViewSessionState::new(&gtk::glib::Bytes::from(state));
        self.view.restore_session_state(&state);
        match self.view.back_forward_list().and_then(|l| l.current_item()) {
            Some(item) => {
                self.asks_itself();
                self.view.go_to_back_forward_list_item(&item);
                true
            }
            None => false,
        }
    }

    /// Ask the page to close: its "leave this page?" question is asked if
    /// it has one; the page then closes itself (`PageSignal::Close`) unless
    /// the person chooses to stay.
    pub fn try_close(&self) {
        self.view.try_close();
    }
    /// Load the page again from the network, nothing taken from the cache.
    pub fn reload_fresh(&self) {
        self.asks_itself();
        self.view.reload_bypass_cache();
    }
    pub fn go_back(&self) -> R<()> {
        self.asks_itself();
        self.view.go_back();
        Ok(())
    }
    pub fn go_forward(&self) -> R<()> {
        self.asks_itself();
        self.view.go_forward();
        Ok(())
    }
    pub fn can_go_back(&self) -> R<bool> {
        Ok(self.view.can_go_back())
    }
    pub fn can_go_forward(&self) -> R<bool> {
        Ok(self.view.can_go_forward())
    }
    pub fn print(&self) -> R<()> {
        let op = webkit6::PrintOperation::new(&self.view);
        let parent = self.view.root().and_then(|r| r.downcast::<gtk::Window>().ok());
        op.run_dialog(parent.as_ref());
        Ok(())
    }
    pub fn open_devtools(&self) {
        if let Some(i) = self.view.inspector() {
            i.show();
        }
    }
    pub fn set_visible(&self, v: bool) -> R<()> {
        self.view.set_visible(v);
        Ok(())
    }
}

impl PageView {
    /// Show Sanaga's own page for a load that failed, under the address
    /// that failed. Its buttons may then ask Sanaga (see `error_shown`).
    pub fn show_error_page(&self, html: &str, url: &str) {
        if let Some(st) = view_state(&self.view) {
            st.error_next.set(true);
            st.shown.borrow_mut().asks(url, false);
            st.shown.borrow_mut().sends(url);
        }
        self.view.load_alternate_html(html, url, None);
    }
}

impl Drop for PageView {
    fn drop(&mut self) {
        // the page leaves the window (and its engine process ends)
        crate::shell::detach(&self.view);
        // (the engine keeps a closed page's process around: ending it
        // gives the memory back at once — unless another page lives in it)
        if alone_in_its_process(&self.view) {
            self.view.terminate_web_process();
        }
    }
}

/// Is this view the only one of its engine process? A page opened by
/// another (window.open: a sign-in or payment window) runs in its opener's
/// process: ending that process when the small window closed — or was put
/// to sleep — ended the page that had opened it too, which stayed blank,
/// without a word.
fn alone_in_its_process(view: &WebView) -> bool {
    let Some(mine) = view_state(view) else { return true };
    let process = mine.process.get();
    VIEW_STATES.with(|s| {
        !s.borrow().iter().any(|(other, st)| {
            let Some(other) = other.upgrade() else { return false };
            if other == *view {
                return false;
            }
            // (the process each page said it runs in; until both are known,
            // a page that opened or was opened by another counts as shared)
            match (process, st.process.get()) {
                (Some(a), Some(b)) => a == b,
                _ => mine.related.get() || st.related.get(),
            }
        })
    })
}

/// A plain page for a small window of its own (link preview, floating
/// video), with the profile's cookies.
pub fn plain_view(engine: Option<&Engine>) -> WebView {
    let mut b = WebView::builder();
    if let Some(e) = engine {
        b = b.web_context(&e.ctx).network_session(&e.session);
    }
    let view = b.build();
    if let Some(st) = WebViewExt::settings(&view) {
        st.set_enable_mediasource(true);
        st.set_enable_webgl(true);
        st.set_media_playback_requires_user_gesture(false);
    }
    // its downloads follow the same rule as a tab's (see download_needs_ask):
    // the page shown, and the person's actions in it
    let state = Rc::new(ViewState::default());
    VIEW_STATES.with(|s| s.borrow_mut().push((view.downgrade(), state.clone())));
    follow_loads(&view);
    view.connect_load_changed(move |_, ev| {
        if matches!(ev, LoadEvent::Committed) {
            state.gesture.set(None);
            state.typed.set(None);
            state.asked.borrow_mut().answered();
        }
    });
    view.connect_decide_policy(|v, decision, kind| {
        if kind == webkit6::PolicyDecisionType::NavigationAction || kind == webkit6::PolicyDecisionType::NewWindowAction {
            if let Some(nav) = decision.downcast_ref::<webkit6::NavigationPolicyDecision>() {
                if let Some(a) = nav.navigation_action() {
                    if a.is_user_gesture() {
                        mark_gesture(v);
                    }
                    about_to_go(v, &a);
                }
            }
        }
        false
    });
    view
}

/// Open an address the person asked for in a small window (a link preview):
/// if it turns into a download, it goes straight to Downloads.
pub fn load_by_person(view: &WebView, url: &str) {
    if let Some(s) = view_state(view) {
        s.typed.set(Some(Instant::now()));
        *s.asked.borrow_mut() = crate::guard::Asked::by_person(url);
        s.shown.borrow_mut().asks(url, true);
        s.shown.borrow_mut().sends(url);
    }
    view.load_uri(url);
}

/// A WebKit snapshot (GDK texture) as a cairo picture (to draw a device
/// frame around it, or make thumbnails).
pub fn texture_to_surface(tex: &gtk::gdk::Texture) -> Option<gtk::cairo::ImageSurface> {
    let (w, h) = (tex.width(), tex.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut surf = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h).ok()?;
    let stride = surf.stride() as usize;
    {
        let mut data = surf.data().ok()?;
        // cairo's ARGB32 is premultiplied B, G, R, A in memory on little-endian machines
        tex.download(&mut data, stride);
    }
    surf.mark_dirty();
    Some(surf)
}
