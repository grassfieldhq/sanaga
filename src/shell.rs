//! Sanaga's window: one native GTK 4 window (Wayland or X11).
//!
//! Sanaga's interface (tabs, toolbar, menus, internal pages) is drawn with the
//! graphics card in a GL area filling the window, and each web page is a
//! normal GTK part of the same window, placed over the page area. GTK 4
//! composes both on the graphics card in the same frame: resizing stays
//! smooth, and a page's animations are not copied by the processor any more.

use crate::app::Sanaga;
use eframe::egui::{self, pos2, vec2, Event, Modifiers, PointerButton, Pos2, Rect, ViewportCommand, ViewportId};
use gtk::gdk;
use gtk::glib;
use gtk::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

struct Host {
    overlay: gtk::Overlay,
    area: gtk::GLArea,
    /// A see-through layer above the pages, shown only while a menu or a
    /// panel of the interface is open over a page: the interface is drawn
    /// in it too, and the page stays alive underneath (instead of being
    /// replaced by a picture of itself).
    top: gtk::GLArea,
    /// The layer above the pages is in use.
    live: Cell<bool>,
    /// The layer can't be used on this system (the old way is used: a picture of the page).
    top_lost: Cell<bool>,
    window: gtk::Window,
    insets: Cell<[i32; 4]>,
    /// Arrow shown while swiping back / forward over a page.
    swipe_hint: gtk::Label,
    /// Sanaga's short messages ("Link copied"…), above the page: drawn by
    /// the interface they would be hidden under it.
    toast: gtk::Label,
    /// The address of the link under the mouse, at the bottom left of the
    /// page, above it.
    status: gtk::Label,
    /// The mobile simulator's drawn device, above the page (clicks go through).
    device_frame: gtk::DrawingArea,
    device_pic: Rc<RefCell<Option<gtk::cairo::ImageSurface>>>,
    /// Back (-1) or forward (1) asked by a gesture or a mouse button.
    nav: Cell<i32>,
    shot: RefCell<Option<String>>,
    tip_shown: RefCell<Option<String>>,
    /// When the next frame is already asked for.
    next: Rc<Cell<Option<Instant>>>,
    /// A frame of the interface is asked for (it runs once GTK is idle).
    wanted: Cell<bool>,
    /// Waiting for the screen's next refresh.
    ticking: Cell<bool>,
    /// The one timer that stands in for the screen's refresh is running.
    fallback: Cell<bool>,
    /// How many frames this window's interface ran (the timer above only
    /// steps in when none ran since it was set).
    frames: Cell<u64>,
    /// The window's number (0 = the first window).
    slot: usize,
}

/// One open window: its parts and its interface.
struct Win {
    host: Rc<Host>,
    gui: std::rc::Weak<RefCell<Gui>>,
    input: Rc<RefCell<Input>>,
    im: gtk::IMMulticontext,
}

/// Asks a window for a frame of its interface. The interface runs when GTK
/// is idle, never while GTK draws (GTK 4 does not allow adding or moving a
/// page while drawing), then GTK draws what it made.
fn wake(h: &Host) {
    if h.wanted.replace(true) {
        return;
    }
    let slot = h.slot;
    glib::idle_add_local_once(move || run_window(slot));
}

/// What the input handlers hold: the GL area, and its window to wake.
#[derive(Clone)]
struct Wake {
    area: gtk::GLArea,
    host: std::rc::Weak<Host>,
}
impl Wake {
    fn queue_render(&self) {
        if let Some(h) = self.host.upgrade() {
            wake(&h);
        }
    }
}
impl std::ops::Deref for Wake {
    type Target = gtk::GLArea;
    fn deref(&self) -> &gtk::GLArea {
        &self.area
    }
}

/// One frame of a window's interface.
fn run_window(slot: usize) {
    let found = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == slot).map(|x| (x.host.clone(), x.gui.upgrade(), x.input.clone(), x.im.clone())));
    let Some((host, Some(gui), input, im)) = found else { return };
    host.wanted.set(false);
    host.frames.set(host.frames.get().wrapping_add(1));
    let Ok(mut g) = gui.try_borrow_mut() else {
        // (busy: a dialog of this window is open) try again shortly
        let h = Rc::downgrade(&host);
        glib::timeout_add_local_once(Duration::from_millis(30), move || {
            if let Some(h) = h.upgrade() {
                wake(&h);
            }
        });
        return;
    };
    // what the interface asks of "the window" now applies to this one
    HOST.with(|h| *h.borrow_mut() = Some(host.clone()));
    if crate::page::ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed) == host.slot {
        let arrived: Vec<String> = INCOMING.with(|i| i.borrow_mut().drain(..).collect());
        if !arrived.is_empty() {
            g.app.open_from_outside(arrived);
        }
    }
    let dropped = std::mem::take(&mut input.borrow_mut().dropped);
    if !dropped.is_empty() {
        g.app.open_dropped(dropped);
    }
    let commands = std::mem::take(&mut input.borrow_mut().commands);
    for name in commands {
        g.app.run_command(name);
    }
    let area = host.area.clone();
    update(&mut g, &area, &input, &host, &im);
    if crate::page::ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed) == host.slot {
        crate::globalmenu::show(g.app.menu_look());
    }
    // Ctrl+N, a tab moved to a new window
    if let Some(urls) = g.app.take_window_request() {
        glib::timeout_add_local_once(Duration::ZERO, move || {
            open_window(urls);
        });
    }
}

/// A line of the desktop's menu bar was chosen: the window used last does
/// it. ("edit:…" goes to the page when the keyboard is in it, else to the
/// field of Sanaga's that has it.)
pub fn command(name: &'static str) {
    let active = crate::page::ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    let found = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == active).map(|x| (x.host.clone(), x.input.clone())));
    let Some((host, input)) = found else { return };
    if let Some(what) = name.strip_prefix("edit:") {
        match page_of(gtk::prelude::RootExt::focus(&host.window)) {
            Some(view) => {
                use webkit6::prelude::*;
                view.execute_editing_command(what);
            }
            None => edit_field(what, &host, &input),
        }
    } else {
        input.borrow_mut().commands.push(name);
    }
    wake(&host);
}

/// The web page this widget is, or is in.
fn page_of(widget: Option<gtk::Widget>) -> Option<webkit6::WebView> {
    widget.and_then(|w| if w.is::<webkit6::WebView>() { Some(w) } else { w.ancestor(webkit6::WebView::static_type()) }).and_then(|w| w.downcast().ok())
}

/// Undo, Copy, Paste… in the field of Sanaga's interface that has the
/// keyboard: what its keys do.
fn edit_field(what: &str, host: &Rc<Host>, input: &Rc<RefCell<Input>>) {
    let key = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
    let event = match what {
        "Cut" => Event::Cut,
        "Copy" => Event::Copy,
        "Undo" => key(egui::Key::Z, Modifiers::COMMAND),
        "Redo" => key(egui::Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
        "SelectAll" => key(egui::Key::A, Modifiers::COMMAND),
        "Paste" => {
            let (input, host2) = (input.clone(), Rc::downgrade(host));
            host.area.clipboard().read_text_async(None::<&gtk::gio::Cancellable>, move |res| {
                if let Ok(Some(t)) = res {
                    input.borrow_mut().events.push(Event::Paste(t.replace("\r\n", "\n")));
                    if let Some(h) = host2.upgrade() {
                        wake(&h);
                    }
                }
            });
            return;
        }
        _ => return,
    };
    input.borrow_mut().events.push(event);
}

/// What the interface made, waiting for GTK to draw it.
struct Frame {
    prims: Vec<egui::ClippedPrimitive>,
    ppp: f32,
    size: [i32; 2],
}

thread_local! {
    /// The window being drawn now (what the interface's requests apply to).
    static HOST: RefCell<Option<Rc<Host>>> = const { RefCell::new(None) };
    /// All open windows.
    static WINDOWS: RefCell<Vec<Win>> = const { RefCell::new(Vec::new()) };
    /// The number the next window gets.
    static NEXT_SLOT: Cell<usize> = const { Cell::new(1) };
    /// Addresses sent by other launches of Sanaga, for the window used last.
    static INCOMING: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    /// Hover help asked during this frame.
    static TOOLTIP: RefCell<Option<String>> = const { RefCell::new(None) };
    /// Input made up by tests (clicks...).
    static INJECT: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    static INJECT_NOW: RefCell<Vec<Event>> = const { RefCell::new(Vec::new()) };
    /// The main loop (quitting it ends Sanaga).
    static MAIN: RefCell<Option<glib::MainLoop>> = const { RefCell::new(None) };
    /// `--screenshot FILE`: the job for the window, and quitting once the picture is saved.
    static SHOT_JOB: RefCell<Option<crate::app::ScreenshotJob>> = const { RefCell::new(None) };
    static QUIT_AFTER_SHOT: Cell<bool> = const { Cell::new(false) };
}

/// `--screenshot`: save a picture of the window, then quit.
pub fn shot_and_quit(path: String) {
    QUIT_AFTER_SHOT.with(|q| q.set(true));
    request_shot(path);
}

pub fn set_tooltip(text: String) {
    TOOLTIP.with(|t| *t.borrow_mut() = Some(text));
}

/// Test aid: a mouse click at (x, y), pressed then released.
#[cfg_attr(not(debug_assertions), allow(dead_code))] // (test aids: debug builds)
pub fn gtk_click(x: f64, y: f64, button: u32) {
    let b = match button {
        3 => PointerButton::Secondary,
        2 => PointerButton::Middle,
        _ => PointerButton::Primary,
    };
    let p = pos2(x as f32, y as f32);
    inject(vec![
        Event::PointerMoved(p),
        Event::PointerButton { pos: p, button: b, pressed: true, modifiers: Modifiers::default() },
        Event::PointerButton { pos: p, button: b, pressed: false, modifiers: Modifiers::default() },
    ]);
}

/// Test aid: like `inject`, optionally all in one frame.
#[cfg_attr(not(debug_assertions), allow(dead_code))] // (test aids: debug builds)
pub fn inject_together(together: bool, events: Vec<Event>) {
    if together {
        INJECT_NOW.with(|i| i.borrow_mut().extend(events));
        if let Some(h) = host() {
            wake(&h);
        }
    } else {
        inject(events);
    }
}

/// Test aid: input events added to the next frames.
#[cfg_attr(not(debug_assertions), allow(dead_code))] // (test aids: debug builds)
pub fn inject(events: Vec<Event>) {
    INJECT.with(|i| i.borrow_mut().extend(events));
    if let Some(h) = host() {
        wake(&h);
    }
}

fn host() -> Option<Rc<Host>> {
    HOST.with(|h| h.borrow().clone())
}

/// The mark password managers put on what they copy: clipboard histories
/// that heed it (Grassfield's, those built on wl-paste) keep nothing that
/// carries it. (Its presence says it: GTK hands over no content for a type
/// without a "/", so a history that reads the value, KDE's, is not told.)
const SECRET_MARK: &str = "x-kde-passwordManagerHint";

/// The tab in front is a private one: what is copied from it carries the
/// secret mark.
static PRIVATE_FRONT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn set_private_front(on: bool) {
    PRIVATE_FRONT.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn private_front() -> bool {
    PRIVATE_FRONT.load(std::sync::atomic::Ordering::Relaxed)
}

/// `content` with the secret mark beside it.
fn with_secret_mark(content: &gdk::ContentProvider) -> gdk::ContentProvider {
    let mark = gdk::ContentProvider::for_bytes(SECRET_MARK, &gtk::glib::Bytes::from_static(b"secret"));
    gdk::ContentProvider::new_union(&[content.clone(), mark])
}

/// How long a password stays in the clipboard.
const SECRET_LASTS: Duration = Duration::from_secs(60);

/// Copy a password: marked as a secret, so that no clipboard history keeps
/// it, and gone from the clipboard after a minute (unless something else
/// was copied meanwhile).
pub fn copy_secret(text: &str) {
    let Some(clipboard) = gdk::Display::default().map(|d| d.clipboard()) else { return };
    let content = with_secret_mark(&gdk::ContentProvider::for_value(&text.to_value()));
    if clipboard.set_content(Some(&content)).is_err() {
        return;
    }
    gtk::glib::timeout_add_local_once(SECRET_LASTS, move || {
        if clipboard.content().as_ref() == Some(&content) {
            let _ = clipboard.set_content(None::<&gdk::ContentProvider>);
        }
    });
}

/// What a private tab's page puts in the clipboard gets the secret mark too
/// (the engine copies by itself: the mark is added as soon as it has).
fn mark_private_copies(clipboard: &gdk::Clipboard) {
    clipboard.connect_changed(|c| {
        if !private_front() || !c.is_local() || c.formats().contain_mime_type(SECRET_MARK) {
            return;
        }
        if let Some(content) = c.content() {
            let _ = c.set_content(Some(&with_secret_mark(&content)));
        }
    });
}

/// Is Sanaga running in its GTK window (so web pages can be shown)?
pub fn active() -> bool {
    host().is_some()
}

fn apply_insets(w: &impl IsA<gtk::Widget>, [l, t, r, b]: [i32; 4]) {
    w.set_margin_start(l);
    w.set_margin_top(t);
    w.set_margin_end(r);
    w.set_margin_bottom(b);
}

/// The name of the box each page is in.
const PLACE: &str = "page-place";

/// Put a web page into the window, over the page area: in a box of its own,
/// which holds its distances from the window's edges. (The engine tells the
/// input method where the caret is by adding the view's place in its
/// parent, and GTK adds it too: with the distances on the view itself, the
/// Japanese or Chinese suggestions opened too low by the height of the bars.
/// In its box, the view is at 0, 0.)
pub fn attach(view: &webkit6::WebView) {
    let Some(h) = host() else { return };
    view.set_halign(gtk::Align::Fill);
    view.set_valign(gtk::Align::Fill);
    view.set_hexpand(true);
    view.set_vexpand(true);
    let place = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    place.set_widget_name(PLACE);
    place.append(view);
    view.bind_property("visible", &place, "visible").sync_create().build();
    apply_insets(&place, h.insets.get());
    h.overlay.add_overlay(&place);
    raise_overlays(&h);
    watch_gestures(view, Rc::downgrade(&h));
}

/// A page takes its place under the simulator's frame, the swipe arrow,
/// the layer of the menus and the messages (GTK draws the window's parts in
/// their order). It is moved there, and those parts are never taken out and
/// put back: that would take the menus' layer's OpenGL context away.
fn raise_overlays(h: &Host) {
    let first_above = h.device_frame.upcast_ref::<gtk::Widget>();
    for c in children(&h.overlay) {
        if c.widget_name() == PLACE && c.prev_sibling().is_some_and(|p| p.widget_name() != PLACE && p != *h.area.upcast_ref::<gtk::Widget>()) {
            c.insert_before(&h.overlay, Some(first_above));
        }
    }
}

/// Show the simulator's device picture at `pos` (window coordinates), or hide it.
pub fn set_device_frame(pic: Option<([i32; 2], gtk::cairo::ImageSurface)>) {
    let Some(h) = host() else { return };
    let a = &h.device_frame;
    match pic {
        Some(([x, y], surf)) => {
            let scale = a.scale_factor().max(1);
            let (w, hh) = (surf.width() / scale, surf.height() / scale);
            if std::env::var_os("SANAGA_DEBUG_FRAME").is_some() {
                eprintln!("device frame at {x},{y} size {w}x{hh}");
            }
            if a.margin_start() != x || a.margin_top() != y || a.content_width() != w || a.content_height() != hh {
                a.set_margin_start(x);
                a.set_margin_top(y);
                a.set_content_width(w);
                a.set_content_height(hh);
            }
            *h.device_pic.borrow_mut() = Some(surf);
            a.queue_draw();
            if !a.is_visible() {
                a.set_visible(true);
                raise_overlays(&h);
            }
        }
        None => {
            if a.is_visible() {
                a.set_visible(false);
            }
            h.device_pic.borrow_mut().take();
        }
    }
}

fn children(w: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut out = Vec::new();
    let mut c = w.first_child();
    while let Some(x) = c {
        c = x.next_sibling();
        out.push(x);
    }
    out
}

/// Test aid: where each part of the window really is.
#[cfg_attr(not(debug_assertions), allow(dead_code))] // (test aids: debug builds)
pub fn debug_allocations() {
    let Some(h) = host() else { return };
    for c in children(&h.overlay) {
        eprintln!(
            "alloc {} visible={} w={} h={} margins l={} t={} r={} b={}",
            c.type_().name(),
            c.is_visible(),
            c.width(),
            c.height(),
            c.margin_start(),
            c.margin_top(),
            c.margin_end(),
            c.margin_bottom()
        );
    }
}

/// A gesture or a mouse button asked to go back (-1) or forward (1).
pub fn take_nav() -> i32 {
    host().map(|h| h.nav.replace(0)).unwrap_or(0)
}

fn ask_nav(h: &Host, dir: i32) {
    h.nav.set(dir);
    wake(h);
}

/// Two fingers sliding sideways on a touchpad go back / forward (Chrome,
/// Firefox); the mouse's side buttons too.
fn watch_gestures(view: &webkit6::WebView, host: std::rc::Weak<Host>) {
    let click = gtk::GestureClick::new();
    click.set_button(0);
    click.set_propagation_phase(gtk::PropagationPhase::Capture);
    let h = host.clone();
    click.connect_pressed(move |g, _, _, _| {
        let Some(h) = h.upgrade() else { return };
        match g.current_button() {
            8 => ask_nav(&h, -1),
            9 => ask_nav(&h, 1),
            _ => return,
        }
        g.set_state(gtk::EventSequenceState::Claimed);
    });
    view.add_controller(click);
    // (sum sideways, sum up-down, decided: Some(true) = a sideways swipe)
    let state: Rc<Cell<(f64, f64, Option<bool>)>> = Rc::new(Cell::new((0.0, 0.0, None)));
    let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
    scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
    let (st, h) = (state.clone(), host.clone());
    scroll.connect_scroll(move |c, dx, dy| {
        let Some(h) = h.upgrade() else { return glib::Propagation::Proceed };
        if c.unit() != gdk::ScrollUnit::Surface {
            return glib::Propagation::Proceed; // a mouse wheel, not a touchpad
        }
        let (mut sx, mut sy, mut decided) = st.get();
        sx += dx;
        sy += dy;
        if decided.is_none() && sx.abs() + sy.abs() > 3.0 {
            decided = Some(sx.abs() > 2.5 * sy.abs());
        }
        st.set((sx, sy, decided));
        if decided == Some(true) {
            show_swipe(&h, if sx < 0.0 { -1 } else { 1 }, (sx.abs() / SWIPE_GO).min(1.0));
        }
        glib::Propagation::Proceed
    });
    scroll.connect_scroll_end(move |_| {
        let Some(h) = host.upgrade() else { return };
        let (sx, _, decided) = state.get();
        if decided == Some(true) && sx.abs() >= SWIPE_GO {
            ask_nav(&h, if sx < 0.0 { -1 } else { 1 });
        }
        state.set((0.0, 0.0, None));
        show_swipe(&h, 0, 0.0);
    });
    view.add_controller(scroll);
}

const SWIPE_GO: f64 = 22.0;

/// Test aid: the swipe arrow, and the navigation a finished swipe asks for.
#[cfg_attr(not(debug_assertions), allow(dead_code))] // (test aids: debug builds)
pub fn test_swipe(dir: i32, progress: f64, finish: bool) {
    let Some(h) = host() else { return };
    show_swipe(&h, dir, progress);
    if finish {
        show_swipe(&h, 0, 0.0);
        ask_nav(&h, dir);
    }
}

/// Show a short message at the bottom of the page, above it (None hides it).
/// False when there is no GTK window (the interface draws it then).
pub fn toast(text: Option<&str>) -> bool {
    let Some(h) = host() else { return false };
    let l = &h.toast;
    match text {
        Some(t) => {
            let [_, _, _, bottom] = h.insets.get();
            if l.margin_bottom() != bottom + 28 {
                l.set_margin_bottom(bottom + 28);
            }
            if l.text() != t {
                l.set_text(t);
            }
            if !l.is_visible() {
                l.set_visible(true);
                raise_overlays(&h);
            }
        }
        None => {
            if l.is_visible() {
                l.set_visible(false);
            }
        }
    }
    true
}

/// Show where the link under the mouse goes, at the bottom left of the page
/// and above it (None hides it). False when there is no GTK window.
pub fn status(text: Option<&str>) -> bool {
    let Some(h) = host() else { return false };
    let l = &h.status;
    match text {
        Some(t) => {
            let [left, _, _, bottom] = h.insets.get();
            if l.margin_bottom() != bottom || l.margin_start() != left {
                l.set_margin_bottom(bottom);
                l.set_margin_start(left);
            }
            if l.text() != t {
                l.set_text(t);
            }
            if !l.is_visible() {
                l.set_visible(true);
                raise_overlays(&h);
            }
        }
        None => {
            if l.is_visible() {
                l.set_visible(false);
            }
        }
    }
    true
}

/// The arrow at the page's edge while swiping (`dir` 0 hides it).
fn show_swipe(h: &Host, dir: i32, progress: f64) {
    let l = &h.swipe_hint;
    if dir == 0 || progress < 0.15 {
        l.set_visible(false);
        return;
    }
    let [left, _, right, _] = h.insets.get();
    l.set_text(if dir < 0 { "←" } else { "→" });
    l.set_halign(if dir < 0 { gtk::Align::Start } else { gtk::Align::End });
    let slide = (progress * 40.0) as i32;
    l.set_margin_start(left + 8 + if dir < 0 { slide } else { 0 });
    l.set_margin_end(right + 8 + if dir > 0 { slide } else { 0 });
    l.set_opacity(0.35 + 0.65 * progress);
    if progress >= 1.0 {
        l.add_css_class("ready");
    } else {
        l.remove_css_class("ready");
    }
    l.set_visible(true);
}

/// One page's own place (split view: two pages side by side), as
/// distances from the window's edges.
pub fn place_view(view: &webkit6::WebView, insets: [i32; 4]) {
    let Some(place) = view.parent().filter(|p| p.widget_name() == PLACE) else { return };
    if [place.margin_start(), place.margin_top(), place.margin_end(), place.margin_bottom()] != insets {
        apply_insets(&place, insets);
    }
}

/// The page leaves the window.
pub fn detach(view: &webkit6::WebView) {
    let Some(parent) = view.parent() else { return };
    match (parent.downcast_ref::<gtk::Box>(), parent.parent().and_downcast::<gtk::Overlay>()) {
        (Some(place), Some(overlay)) if place.widget_name() == PLACE => {
            overlay.remove_overlay(place);
            place.remove(view);
        }
        _ => view.unparent(),
    }
}

/// The page area, as distances from the window's left, top, right and bottom
/// edges. Pages keep these distances by themselves when the window changes size.
pub fn set_page_area(insets: [i32; 4]) {
    let Some(h) = host() else { return };
    if h.insets.get() == insets {
        return;
    }
    h.insets.set(insets);
    for c in children(&h.overlay) {
        if c != *h.area.upcast_ref::<gtk::Widget>()
            && c != *h.top.upcast_ref::<gtk::Widget>()
            && c != *h.swipe_hint.upcast_ref::<gtk::Widget>()
            && c != *h.device_frame.upcast_ref::<gtk::Widget>()
            && c != *h.toast.upcast_ref::<gtk::Widget>()
            && c != *h.status.upcast_ref::<gtk::Widget>()
        {
            apply_insets(&c, insets);
        }
    }
}

/// A small window of its own: a link preview, or a floating video kept above
/// the others (`pin`). `open_label`: a button that opens what it shows in a
/// tab of the last window used. True when the window opened.
#[allow(clippy::too_many_arguments)]
pub fn float_window(engine: Option<&crate::page::Engine>, title: &str, url: Option<&str>, html: Option<(&str, &str)>, w: i32, h: i32, open_label: Option<&str>, pin: bool) -> bool {
    use webkit6::prelude::*;
    if host().is_none() {
        return false;
    }
    let view = crate::page::plain_view(engine);
    let win = gtk::Window::new();
    win.set_title(Some(title));
    win.set_default_size(w, h);
    win.set_icon_name(Some("sanaga"));
    let header = gtk::HeaderBar::new();
    header.set_title_widget(Some(&gtk::Label::new(Some(title))));
    if let Some(label) = open_label {
        let b = gtk::Button::with_label(label);
        b.add_css_class("suggested-action");
        let (v, wn) = (view.clone(), win.clone());
        b.connect_clicked(move |_| {
            // (the page it shows)
            let page = crate::page::shown_uri(&v);
            if !page.is_empty() {
                open_in_last_window(page);
            }
            wn.close();
        });
        header.pack_end(&b);
    }
    win.set_titlebar(Some(&header));
    win.set_child(Some(&view));
    match (url, html) {
        // (asked for by the person: a link preview, a floating video)
        (Some(u), _) => crate::page::load_by_person(&view, u),
        (None, Some((page, base))) => view.load_html(page, Some(base)),
        _ => return false,
    }
    let v = view.clone();
    win.connect_close_request(move |_| {
        v.terminate_web_process();
        glib::Propagation::Proceed
    });
    win.present();
    crate::desktop::float_window(title, w, h, pin);
    true
}

/// The open windows: number and title (the sidebar lists them).
pub fn window_list() -> Vec<(usize, String)> {
    WINDOWS.with(|w| w.borrow().iter().map(|x| (x.host.slot, x.host.window.title().map(|t| t.to_string()).unwrap_or_default())).collect())
}

/// A picture of a part of the window as GTK last drew it (a web page: what
/// is on screen, even while its page is busy or frozen by an alert).
pub fn widget_texture(w: &impl IsA<gtk::Widget>) -> Option<gdk::Texture> {
    let w = w.as_ref();
    if !w.is_visible() || w.width() < 2 || w.height() < 2 {
        return None;
    }
    let parent = w.parent()?;
    let snap = gtk::Snapshot::new();
    parent.snapshot_child(w, &snap);
    let node = snap.to_node()?;
    let renderer = w.native()?.renderer()?;
    // (GTK renders a node at one pixel per point: on a dense screen the
    // picture is asked for at the screen's own scale, so it is as large,
    // and as sharp, as the page it stands for)
    let scale = w.scale_factor().max(1) as f32;
    if scale > 1.0 {
        let scaled = gtk::gsk::TransformNode::new(&node, Some(&gtk::gsk::Transform::new().scale(scale, scale)));
        return Some(renderer.render_texture(&scaled, None));
    }
    Some(renderer.render_texture(&node, None))
}

thread_local! {
    static PIXEL_GRID: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
}

/// The pixels of the screen for one point of the window being drawn: 1.25
/// on a screen at 125 %, where GTK draws the interface at 2 and brings it
/// down. What must be sharp (a hairline, the window's buttons) is laid on
/// that grid. None when Sanaga only draws a picture of itself.
pub fn pixel_grid() -> Option<f32> {
    PIXEL_GRID.with(|p| p.get())
}

/// Is Ctrl held down right now? (The keyboard's real state, even while a
/// page had the keyboard.)
pub fn ctrl_held() -> Option<bool> {
    gdk::Display::default().and_then(|d| d.default_seat()).and_then(|s| s.keyboard()).map(|k| k.modifier_state().contains(gdk::ModifierType::CONTROL_MASK))
}

/// Can menus be drawn over the living page (the layer above the pages works)?
pub fn live_overlay_available() -> bool {
    host().is_some_and(|h| !h.top_lost.get())
}

/// Show or hide the layer above the pages. While it shows, it takes the
/// mouse (a click outside a menu closes it, as before) and the interface
/// is drawn in it over the living page.
pub fn set_live_overlay(on: bool) {
    let Some(h) = host() else { return };
    let on = on && !h.top_lost.get();
    if h.live.replace(on) == on {
        return;
    }
    // the whole window while a menu is open, a point in the corner otherwise
    let (align, size) = if on { (gtk::Align::Fill, -1) } else { (gtk::Align::Start, 1) };
    h.top.set_halign(align);
    h.top.set_valign(align);
    h.top.set_size_request(size, size);
    h.top.set_can_target(on);
    h.top.queue_render();
}

/// Give the keyboard to Sanaga's interface (away from the page).
pub fn focus_interface() {
    if let Some(h) = host() {
        h.area.grab_focus();
    }
}

/// The title of the window being drawn now.
pub fn window_title() -> String {
    host().and_then(|h| h.window.title()).map(|t| t.to_string()).unwrap_or_default()
}

/// Bring window `slot` to the front.
pub fn present_window(slot: usize) {
    if let Some(h) = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == slot).map(|x| x.host.clone())) {
        h.window.present();
    }
}

/// Open an address in a new tab of the window used last.
pub fn open_in_last_window(url: String) {
    INCOMING.with(|i| i.borrow_mut().push(url));
    if let Some(h) = last_used_window() {
        h.window.present();
        wake(&h);
    }
}

/// Save a picture of the whole window (test aid).
pub fn request_shot(path: String) {
    if let Some(h) = host() {
        *h.shot.borrow_mut() = Some(path);
        wake(&h);
    }
}

fn save_shot(window: &gtk::Window, path: &str) {
    let (w, h) = (window.width().max(1), window.height().max(1));
    let Some(content) = window.child() else { return };
    let snap = gtk::Snapshot::new();
    window.snapshot_child(&content, &snap);
    let mut node = snap.to_node();
    if node.is_none() {
        // (screen asleep: GTK has not laid the window out since a change)
        content.allocate(w, h, -1, None);
        let snap = gtk::Snapshot::new();
        window.snapshot_child(&content, &snap);
        node = snap.to_node();
    }
    let renderer = window.renderer();
    let (Some(node), Some(renderer)) = (node.as_ref(), renderer) else {
        eprintln!("live shot impossible ({w}x{h}, picture {}, drawing {})", node.is_some(), window.renderer().is_some());
        return;
    };
    let tex = renderer.render_texture(node, None);
    if let Some(dir) = std::path::Path::new(path).parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    let quit = QUIT_AFTER_SHOT.with(|q| q.get());
    match tex.save_to_png(path) {
        Ok(()) if quit => eprintln!("Capture enregistrée : {path}"),
        Ok(()) => eprintln!("live shot {path}"),
        Err(e) => eprintln!("Capture impossible ({path}) : {e}"),
    }
    if quit {
        quit_main();
    }
}

/// Ask the person where to save a file, without waiting: `then` is told the
/// place chosen (`None`: they closed the window). The window proposes
/// `name` in `folder`, and asks itself before replacing a file.
pub fn save_dialog(name: &str, folder: Option<&std::path::Path>, then: impl FnOnce(Option<std::path::PathBuf>) + 'static) {
    let dialog = gtk::FileDialog::builder().title(crate::i18n::tr("Enregistrer sous")).modal(true).initial_name(name).build();
    if let Some(folder) = folder {
        dialog.set_initial_folder(Some(&gtk::gio::File::for_path(folder)));
    }
    let parent = host().map(|h| h.window.clone());
    dialog.save(parent.as_ref(), None::<&gtk::gio::Cancellable>, move |res| then(res.ok().and_then(|f| f.path())));
}

/// Ask the person for a folder, without waiting: `then` is told the one
/// chosen (`None`: they closed the window).
pub fn folder_dialog(title: &str, start: Option<&std::path::Path>, then: impl FnOnce(Option<std::path::PathBuf>) + 'static) {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    if let Some(start) = start {
        dialog.set_initial_folder(Some(&gtk::gio::File::for_path(start)));
    }
    let parent = host().map(|h| h.window.clone());
    dialog.select_folder(parent.as_ref(), None::<&gtk::gio::Cancellable>, move |res| then(res.ok().and_then(|f| f.path())));
}

/// Ask a file of the person (blocking until they answer): the system's file
/// dialog (GTK 4 only has an asynchronous one, so a small loop waits).
pub fn choose_file(title: &str, patterns: &[&str], filter_name: &str, save_as: Option<&str>) -> Option<std::path::PathBuf> {
    let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
    if !patterns.is_empty() {
        let filter = gtk::FileFilter::new();
        for p in patterns {
            filter.add_pattern(p);
        }
        filter.set_name(Some(filter_name));
        let list = gtk::gio::ListStore::new::<gtk::FileFilter>();
        list.append(&filter);
        dialog.set_filters(Some(&list));
    }
    if let Some(name) = save_as {
        dialog.set_initial_name(Some(name));
    }
    let parent = host().map(|h| h.window.clone());
    let result: Rc<RefCell<Option<std::path::PathBuf>>> = Rc::new(RefCell::new(None));
    let wait = glib::MainLoop::new(None, false);
    let (r, w) = (result.clone(), wait.clone());
    let done = move |res: Result<gtk::gio::File, glib::Error>| {
        *r.borrow_mut() = res.ok().and_then(|f| f.path());
        w.quit();
    };
    if save_as.is_some() {
        dialog.save(parent.as_ref(), None::<&gtk::gio::Cancellable>, done);
    } else {
        dialog.open(parent.as_ref(), None::<&gtk::gio::Cancellable>, done);
    }
    wait.run();
    result.take()
}

/// What the input handlers collect between two frames.
#[derive(Default)]
struct Input {
    events: Vec<Event>,
    modifiers: Modifiers,
    sent_modifiers: Modifiers,
    focused: bool,
    /// Last mouse press: button, position in the window, time, device (to
    /// start a window move or resize).
    press: (u32, f64, f64, u32),
    device: Option<gdk::Device>,
    /// The keyboard went from Sanaga's interface to a page.
    chrome_lost_focus: bool,
    /// Links, files or words dropped on the interface (from a page, the file
    /// manager, another program), not opened yet.
    dropped: Vec<String>,
    /// Shortcuts by name that only the window sees (the keyboard's play /
    /// pause keys), not run yet.
    commands: Vec<&'static str>,
}

impl Drop for Gui {
    /// A window closed between a frame made and that frame drawn still
    /// holds picture changes (a font just found, an icon) that will never
    /// be sent to its graphics context — which goes with the window. They
    /// are let go of: the library takes changes dropped unsent for a
    /// mistake, and stopped Sanaga (debug builds) when the other window was
    /// closed at that moment.
    fn drop(&mut self) {
        self.delta.clear();
        self.delta_top.clear();
    }
}

/// Screen readers (Orca…) read Sanaga's interface through AT-SPI: egui
/// describes what it draws (AccessKit), this adapter publishes it, and the
/// reader's actions (press a button, move the focus) come back as input.
struct A11y {
    adapter: accesskit_unix::Adapter,
    /// A screen reader asked for the interface.
    on: Arc<std::sync::atomic::AtomicBool>,
    /// Its actions, for the next frame.
    actions: Arc<std::sync::Mutex<Vec<accesskit::ActionRequest>>>,
}

struct A11yActivate {
    on: Arc<std::sync::atomic::AtomicBool>,
    ctx: egui::Context,
}
impl accesskit::ActivationHandler for A11yActivate {
    fn request_initial_tree(&mut self) -> Option<accesskit::TreeUpdate> {
        self.on.store(true, std::sync::atomic::Ordering::Relaxed);
        self.ctx.request_repaint();
        None
    }
}
struct A11yAction {
    actions: Arc<std::sync::Mutex<Vec<accesskit::ActionRequest>>>,
    ctx: egui::Context,
}
impl accesskit::ActionHandler for A11yAction {
    fn do_action(&mut self, request: accesskit::ActionRequest) {
        if let Ok(mut q) = self.actions.lock() {
            q.push(request);
        }
        self.ctx.request_repaint();
    }
}
struct A11yDeactivate {
    on: Arc<std::sync::atomic::AtomicBool>,
}
impl accesskit::DeactivationHandler for A11yDeactivate {
    fn deactivate_accessibility(&mut self) {
        self.on.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}

fn new_a11y(ctx: &egui::Context) -> A11y {
    let on = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let actions = Arc::new(std::sync::Mutex::new(Vec::new()));
    let adapter = accesskit_unix::Adapter::new(A11yActivate { on: on.clone(), ctx: ctx.clone() }, A11yAction { actions: actions.clone(), ctx: ctx.clone() }, A11yDeactivate { on: on.clone() });
    A11y { adapter, on, actions }
}

struct Gui {
    a11y: A11y,
    app: Sanaga,
    ctx: egui::Context,
    gl: Option<Arc<glow::Context>>,
    painter: Option<egui_glow::Painter>,
    start: Instant,
    cursor: egui::CursorIcon,
    text_focus: bool,
    /// Frames in a row that ended in an error of Sanaga's own (see `update`).
    failed_frames: u8,
    /// The last frame made (drawn again if GTK asks), and the picture changes
    /// not sent to the graphics card yet.
    frame: Option<Frame>,
    delta: egui::TexturesDelta,
    /// The layer above the pages has its own painter (its own OpenGL
    /// context): it is sent every picture the interface uses, as they come.
    painter_top: Option<egui_glow::Painter>,
    delta_top: egui::TexturesDelta,
    /// Pictures the interface let go of last frame (freed once drawn).
    free_top: Vec<egui::TextureId>,
}

fn modifiers_of(state: gdk::ModifierType) -> Modifiers {
    let ctrl = state.contains(gdk::ModifierType::CONTROL_MASK);
    Modifiers { alt: state.contains(gdk::ModifierType::ALT_MASK), ctrl, shift: state.contains(gdk::ModifierType::SHIFT_MASK), mac_cmd: false, command: ctrl }
}

fn key_of(kv: gdk::Key) -> Option<egui::Key> {
    let name = kv.to_lower().name()?;
    let n = match name.as_str() {
        "Return" | "KP_Enter" | "ISO_Enter" => "Enter",
        "BackSpace" => "Backspace",
        "Tab" | "ISO_Left_Tab" | "KP_Tab" => "Tab",
        "Left" | "KP_Left" => "ArrowLeft",
        "Right" | "KP_Right" => "ArrowRight",
        "Up" | "KP_Up" => "ArrowUp",
        "Down" | "KP_Down" => "ArrowDown",
        "Page_Up" | "KP_Page_Up" => "PageUp",
        "Page_Down" | "KP_Page_Down" => "PageDown",
        "KP_Home" => "Home",
        "KP_End" => "End",
        "KP_Delete" => "Delete",
        "KP_Insert" => "Insert",
        "space" | "KP_Space" => "Space",
        "minus" | "KP_Subtract" => "Minus",
        "plus" | "KP_Add" => "Plus",
        "equal" | "KP_Equal" => "Equals",
        "comma" => "Comma",
        "period" | "KP_Decimal" => "Period",
        "slash" | "KP_Divide" => "Slash",
        "backslash" => "Backslash",
        "semicolon" => "Semicolon",
        "colon" => "Colon",
        "bracketleft" => "OpenBracket",
        "bracketright" => "CloseBracket",
        "apostrophe" => "Quote",
        "grave" => "Backtick",
        "bar" => "Pipe",
        "question" => "Questionmark",
        "exclam" => "Exclamationmark",
        other => match other.strip_prefix("KP_") {
            Some(d) if d.len() == 1 => return egui::Key::from_name(d),
            _ => other,
        },
    };
    egui::Key::from_name(n)
}

/// Turns names like `eglGetProcAddress` into GL function addresses.
fn gl_loader() -> Result<impl Fn(&str) -> *const std::ffi::c_void, String> {
    type GetProc = unsafe extern "C" fn(*const std::ffi::c_char) -> *const std::ffi::c_void;
    let wayland = gdk::Display::default().map(|d| d.type_().name().contains("Wayland")).unwrap_or(false);
    let open = |names: &[&str]| names.iter().find_map(|n| unsafe { libloading::Library::new(n).ok() });
    let (lib, sym): (Option<libloading::Library>, &[u8]) =
        if wayland { (open(&["libEGL.so.1", "libEGL.so"]), b"eglGetProcAddress\0") } else { (open(&["libGL.so.1", "libGL.so"]), b"glXGetProcAddressARB\0") };
    let lib: &'static libloading::Library = Box::leak(Box::new(lib.ok_or("bibliothèque OpenGL introuvable")?));
    let get: GetProc = unsafe { *lib.get::<GetProc>(sym).map_err(|e| e.to_string())? };
    let direct: Option<&'static libloading::Library> = open(&["libGL.so.1", "libOpenGL.so.0", "libGLESv2.so.2"]).map(|l| &*Box::leak(Box::new(l)));
    Ok(move |name: &str| {
        let c = std::ffi::CString::new(name).unwrap_or_default();
        let p = unsafe { get(c.as_ptr()) };
        if !p.is_null() {
            return p;
        }
        direct.and_then(|l| unsafe { l.get::<*const std::ffi::c_void>(c.as_bytes_with_nul()).ok().map(|s| *s) }).unwrap_or(std::ptr::null())
    })
}

/// The screen's refresh may never come (the window is hidden, the screen is
/// off): a fifth of a second after a frame was asked for, the frame runs
/// anyway if none ran meanwhile (`seen`: the frames run when the timer was
/// set). While frames go on being asked for, the timer goes on watching.
fn refresh_fallback(slot: usize, seen: u64) {
    glib::timeout_add_local_once(Duration::from_millis(200), move || {
        let Some(h) = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == slot).map(|x| x.host.clone())) else { return };
        if !h.wanted.get() {
            h.fallback.set(false);
        } else if h.frames.get() == seen {
            h.fallback.set(false);
            run_window(slot);
        } else {
            refresh_fallback(slot, h.frames.get());
        }
    });
}

/// Ask for the next frame in `delay` (keeps the earliest request).
fn schedule(host: &Rc<Host>, delay: Duration) {
    if delay.is_zero() {
        // an animation: the next frame comes with the screen's next refresh
        // (or a little later if the window is not on screen: hidden, screen off)
        if host.wanted.replace(true) {
            return;
        }
        let slot = host.slot;
        if !host.ticking.replace(true) {
            host.area.add_tick_callback(move |_, _| {
                if let Some(h) = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == slot).map(|x| x.host.clone())) {
                    h.ticking.set(false);
                    if h.wanted.get() {
                        run_window(slot);
                    }
                }
                glib::ControlFlow::Break
            });
        }
        // (one such timer per window, however many frames ask: a new one at
        // every frame made the frames multiply while a page was loading)
        if !host.fallback.replace(true) {
            refresh_fallback(slot, host.frames.get());
        }
        return;
    }
    let next = &host.next;
    if delay > Duration::from_secs(3600) {
        return;
    }
    let at = Instant::now() + delay;
    if next.get().is_some_and(|n| n <= at) {
        return;
    }
    next.set(Some(at));
    let h = Rc::downgrade(host);
    glib::timeout_add_local_once(delay, move || {
        if let Some(h) = h.upgrade() {
            if h.next.get() == Some(at) {
                h.next.set(None);
                wake(&h);
            }
        }
    });
}

/// A window's interface asked for a frame (from any thread, through the
/// main loop).
fn frame_for(slot: usize, delay: Duration) {
    let h = WINDOWS.with(|w| w.borrow().iter().find(|x| x.host.slot == slot).map(|x| x.host.clone()));
    if let Some(h) = h {
        schedule(&h, delay);
    }
}

/// Where the running Sanaga listens for addresses opened from elsewhere (one
/// per data folder and profile): in $XDG_RUNTIME_DIR only (the user's own
/// closed folder). Without it, every launch runs on its own.
fn instance_socket(urls: &[String]) -> Option<std::path::PathBuf> {
    use std::hash::{Hash, Hasher};
    let profile = urls.iter().find_map(|u| u.strip_prefix("profil:")).unwrap_or("");
    let mut h = std::collections::hash_map::DefaultHasher::new();
    crate::store::Store::root_dir().hash(&mut h);
    profile.hash(&mut h);
    match crate::store::runtime_dir() {
        Some(dir) => Some(dir.join(format!("sanaga-{:016x}.sock", h.finish()))),
        // No runtime folder (XDG_RUNTIME_DIR not set: some sessions, a
        // remote shell): the profile's own folder, closed to other users.
        // Without a socket each launch became a Sanaga of its own on the
        // same profile, each rewriting its files from what it had in memory.
        None => {
            let sock = crate::store::Store::profile_dir(profile).join("instance.sock");
            // (the system takes socket paths of about a hundred bytes)
            (sock.as_os_str().len() < 100).then_some(sock)
        }
    }
}

/// One Sanaga at a time writes a profile: this one's lock on it, held for
/// as long as it runs (the system lets go of it when Sanaga ends, however
/// it ends).
static PROFILE_LOCK: std::sync::OnceLock<std::fs::File> = std::sync::OnceLock::new();

/// Take the profile for this Sanaga. False when another Sanaga has it.
fn lock_profile(urls: &[String]) -> bool {
    use std::os::unix::io::AsRawFd;
    let profile = urls.iter().find_map(|u| u.strip_prefix("profil:")).unwrap_or("");
    let dir = crate::store::Store::profile_dir(profile);
    crate::store::ensure_private_dir(&dir);
    let Ok(file) = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("lock")) else {
        // (a folder that cannot be written: nothing will be saved either)
        return true;
    };
    // SAFETY: a valid descriptor; the lock ends with the file, kept in
    // `PROFILE_LOCK` until Sanaga ends.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
        return false;
    }
    let _ = PROFILE_LOCK.set(file);
    true
}

// (message limits and checks: see guard.rs, testable without GTK)
use crate::guard::{accept_forwarded, allow_message, read_bounded, MAX_LINES, MAX_MESSAGE, MAX_READERS, READ_DEADLINE};

thread_local! {
    /// When the last messages from other launches arrived (rate limit).
    static RECENT_MESSAGES: RefCell<std::collections::VecDeque<Instant>> = const { RefCell::new(std::collections::VecDeque::new()) };
}

/// Connections being read now (each on its own short-lived thread).
static READERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Is the other end of the socket this same user (SO_PEERCRED)?
#[cfg(target_os = "linux")]
fn same_user(stream: &std::os::unix::net::UnixStream) -> bool {
    use std::os::unix::io::AsRawFd;
    let mut cred = libc::ucred { pid: 0, uid: 0, gid: 0 };
    let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // SAFETY: a valid socket, and a buffer of `len` bytes for the answer.
    let rc = unsafe { libc::getsockopt(stream.as_raw_fd(), libc::SOL_SOCKET, libc::SO_PEERCRED, (&mut cred as *mut libc::ucred).cast(), &mut len) };
    // SAFETY: getuid has no preconditions and cannot fail.
    rc == 0 && len as usize == std::mem::size_of::<libc::ucred>() && cred.uid == unsafe { libc::getuid() }
}

#[cfg(not(target_os = "linux"))]
fn same_user(stream: &std::os::unix::net::UnixStream) -> bool {
    use std::os::unix::io::AsRawFd;
    let (mut uid, mut gid) = (0, 0);
    // SAFETY: a valid socket and two places for the answer.
    let rc = unsafe { libc::getpeereid(stream.as_raw_fd(), &mut uid, &mut gid) };
    rc == 0 && uid == unsafe { libc::getuid() }
}

/// Sanaga already runs with this data: hand it the addresses (it opens them
/// in new tabs and comes to the front) instead of starting a second copy that
/// would write the same files.
fn forward_to_running(sock: &std::path::Path, urls: &[String]) -> bool {
    use std::io::Write;
    let Ok(mut s) = std::os::unix::net::UnixStream::connect(sock) else { return false };
    let list: Vec<&str> = urls.iter().map(|u| u.as_str()).filter(|u| !u.starts_with("profil:")).collect();
    s.write_all(list.join("\n").as_bytes()).is_ok()
}

/// Addresses sent by another launch of Sanaga (on the main loop): only what
/// `accept_forwarded` lets through.
fn incoming(text: String, profile: Vec<String>) {
    // a few messages at a time
    if !RECENT_MESSAGES.with(|r| allow_message(&mut r.borrow_mut(), Instant::now())) {
        return;
    }
    let lines: Vec<String> = text.lines().filter_map(accept_forwarded).take(MAX_LINES).collect();
    if lines.is_empty() {
        return;
    }
    if lines.iter().any(|l| l == "nouvelle-fenetre:") {
        // `sanaga --new-window`: a window of its own
        let mut w: Vec<String> = lines.into_iter().filter(|l| l != "nouvelle-fenetre:").collect();
        w.extend(profile);
        open_window(w);
    } else {
        INCOMING.with(|i| i.borrow_mut().extend(lines));
        if let Some(h) = last_used_window() {
            h.window.present();
            wake(&h);
        }
    }
}

fn quit_main() {
    // (no page is left waiting for an answer: see `dismiss_dialogs`)
    crate::page::dismiss_dialogs();
    MAIN.with(|m| {
        if let Some(l) = m.borrow().as_ref() {
            l.quit();
        }
    });
}

/// `sanaga --screenshot FILE`: the normal window draws its fixed scene for a
/// moment, its picture is saved, and Sanaga quits. (Through GTK, it works
/// even when the window is not on screen, e.g. the screen is asleep.)
pub fn run_screenshot(urls: Vec<String>, job: crate::app::ScreenshotJob) -> Result<(), String> {
    let path = job.path.to_string_lossy().to_string();
    SHOT_JOB.with(|s| *s.borrow_mut() = Some(job));
    // whatever happens, a picture within the minute
    let urls: Vec<String> = urls.into_iter().filter(|u| !u.starts_with("webapp:")).collect();
    run_inner(urls, Some(path))
}

pub fn run(urls: Vec<String>) -> Result<(), String> {
    run_inner(urls, None)
}

fn run_inner(urls: Vec<String>, shot: Option<String>) -> Result<(), String> {
    // one Sanaga per data folder and profile (web apps run on their own; a
    // screenshot never talks to a running Sanaga)
    let sock = instance_socket(&urls);
    // (a guest window keeps nothing and runs on its own too)
    let single = shot.is_none() && !urls.iter().any(|u| u.starts_with("webapp:") || u == "invite:");
    if single {
        if sock.as_ref().is_some_and(|sock| forward_to_running(sock, &urls)) {
            return Ok(());
        }
        // No Sanaga answered: this one takes the profile. If another has
        // it all the same — two launches at the same moment, each finding
        // nobody and both starting; one that no longer answers; a profile
        // whose folder is too deep for a socket — the addresses are handed
        // to it as soon as it listens, and this launch ends rather than
        // write the same files beside it.
        if !lock_profile(&urls) {
            for _ in 0..40 {
                std::thread::sleep(Duration::from_millis(100));
                if sock.as_ref().is_some_and(|sock| forward_to_running(sock, &urls)) {
                    return Ok(());
                }
            }
            // (said and ended here: an error returned would start the
            // plain window without a web engine, on the same profile)
            eprintln!("{}", crate::i18n::tr("Sanaga est déjà ouvert avec ce profil."));
            std::process::exit(1);
        }
    }
    glib::set_prgname(Some("sanaga"));
    glib::set_application_name("Sanaga");
    gtk::init().map_err(|e| e.to_string())?;
    // light or dark, before GTK reads its theme
    if let Some(s) = gtk::Settings::default() {
        let dark = crate::store::Store::peek_dark(urls.iter().find_map(|u| u.strip_prefix("profil:")).unwrap_or(""));
        if s.is_gtk_application_prefer_dark_theme() != dark {
            s.set_gtk_application_prefer_dark_theme(dark);
        }
    }
    crate::stage("gtk ready");
    gtk::Window::set_default_icon_name("sanaga");
    crate::desktop::set_native();
    if let Some(display) = gdk::Display::default() {
        let css = gtk::CssProvider::new();
        css.load_from_string(
            "#sanaga-swipe { background: rgba(255,255,255,0.97); color: #1a73e8; border-radius: 999px; padding: 6px 15px 9px 15px; font-size: 24px; font-weight: bold; box-shadow: 0 2px 8px rgba(0,0,0,0.25); }
             #sanaga-swipe.ready { background: #1a73e8; color: white; }
             #sanaga-status { background: rgba(245,245,246,0.97); color: #303034; border-top-right-radius: 8px; padding: 3px 10px; font-size: 12px; box-shadow: 0 0 0 1px rgba(0,0,0,0.12); }
             #sanaga-toast { background: rgba(30,30,32,0.92); color: white; border-radius: 999px; padding: 8px 18px; font-size: 13px; box-shadow: 0 4px 16px rgba(0,0,0,0.28); }",
        );
        gtk::style_context_add_provider_for_display(&display, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }

    // addresses sent by other launches of Sanaga (links opened from other apps)
    if let Some(sock) = sock.as_ref().filter(|_| single) {
        let _ = std::fs::remove_file(sock); // left by a Sanaga that did not close cleanly
        if let Ok(listener) = std::os::unix::net::UnixListener::bind(sock) {
            use std::os::unix::fs::PermissionsExt;
            // only this user (the folder is closed already)
            let _ = std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600));
            let profile: Vec<String> = urls.iter().filter(|u| u.starts_with("profil:")).cloned().collect();
            // (the thread sleeps until another launch connects: it used to
            // wake twenty times a second to look, for as long as Sanaga was
            // open. Each connection is read on a thread of its own, with a
            // deadline: a slow or silent peer can't hold up the others.)
            std::thread::Builder::new()
                .name("sanaga-instance".into())
                .spawn(move || loop {
                    let stream = match listener.accept() {
                        Ok((s, _)) => s,
                        // (interrupted, or no file left to open one more:
                        // not a loop that spins)
                        Err(_) => {
                            std::thread::sleep(Duration::from_millis(200));
                            continue;
                        }
                    };
                    // the same user only, a few connections at a time
                    if !same_user(&stream) || READERS.load(std::sync::atomic::Ordering::Relaxed) >= MAX_READERS {
                        continue;
                    }
                    READERS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let profile = profile.clone();
                    let started = std::thread::Builder::new().name("sanaga-instance-read".into()).spawn(move || {
                        // a small message, sent at once: a slow peer is dropped
                        let message = read_bounded(&stream, MAX_MESSAGE, READ_DEADLINE);
                        READERS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                        if let Some(buf) = message {
                            let text = String::from_utf8_lossy(&buf).to_string();
                            glib::MainContext::default().invoke(move || incoming(text, profile));
                        }
                    });
                    if started.is_err() {
                        READERS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                    }
                })
                .ok();
        }
    }

    if std::env::var_os("SANAGA_DEBUG_FRAMES").is_some() {
        glib::timeout_add_local(Duration::from_secs(1), || {
            let n = WINDOWS.with(|w| w.borrow().len());
            let busy = WINDOWS.with(|w| w.borrow().iter().map(|x| x.gui.upgrade().map(|g| g.try_borrow_mut().is_err())).collect::<Vec<_>>());
            eprintln!("tick windows={n} busy={busy:?}");
            glib::ControlFlow::Continue
        });
    }
    if let Some(ms) = std::env::var("SANAGA_DEBUG_STALLS").ok().and_then(|v| v.parse::<u64>().ok()) {
        watch_stalls(Duration::from_millis(ms.max(10)));
    }
    if shot.is_none() {
        crate::globalmenu::start();
    }
    let main = glib::MainLoop::new(None, false);
    MAIN.with(|m| *m.borrow_mut() = Some(main.clone()));
    if let Some(path) = shot {
        glib::timeout_add_local_once(Duration::from_secs(45), move || shot_and_quit(path));
    }
    let urls: Vec<String> = urls.into_iter().filter(|u| u != "nouvelle-fenetre:").collect();
    let Some(first) = open_window(urls) else { return Err("fenêtre indisponible".into()) };
    // the other windows of the last session
    let extra = first.borrow_mut().app.take_extra_sessions();
    let profile = first.borrow().app.profile_marker();
    for tabs in extra {
        let mut w = tabs;
        w.extend(profile.clone());
        open_window(w);
    }
    drop(first);
    quit_on_signals();
    main.run();
    // what was saved last is on the disk before Sanaga ends
    crate::store::flush_saves();
    // closed as it should
    crate::crash::mark_stopped();
    if let Some(sock) = sock.as_ref().filter(|_| single) {
        let _ = std::fs::remove_file(sock);
    }
    WINDOWS.with(|w| w.borrow_mut().clear());
    HOST.with(|h| *h.borrow_mut() = None);
    MAIN.with(|m| *m.borrow_mut() = None);
    Ok(())
}

thread_local! {
    /// The longest time Sanaga's own work took since the last stall was
    /// told: laying out a frame (the interface's code), and painting it
    /// (the graphics card, or the processor without one). For `watch_stalls`.
    static COSTS: std::cell::Cell<[Duration; 2]> = const { std::cell::Cell::new([Duration::ZERO; 2]) };
}

fn note_cost(which: usize, took: Duration) {
    COSTS.with(|c| {
        let mut v = c.get();
        v[which] = v[which].max(took);
        c.set(v);
    });
}

/// What Sanaga was last asked to do (a command's name), for `watch_stalls`.
static DOING: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

/// Note what Sanaga is asked to do now (only read by `SANAGA_DEBUG_STALLS`).
pub fn doing(what: &str) {
    if let Ok(mut d) = DOING.lock() {
        d.clear();
        d.push_str(what);
    }
}

/// `SANAGA_DEBUG_STALLS=50`: say every time the window stopped answering
/// for that many milliseconds or more — whatever held it (a frame, a page
/// event, a file, another program waited for). A thread asks the window's
/// loop for a sign of life and measures how late it comes; one line per
/// stall, with the last command asked and what Sanaga's own frame cost.
/// With `SANAGA_DEBUG_STALL_STACKS=200`, a stall that lasts that long also
/// prints where the window's thread is at that moment (its call stack).
/// Nothing runs unless the variable is set. (tools/lag-audit.sh reads these
/// lines.)
fn watch_stalls(limit: Duration) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static ANSWERED: AtomicU64 = AtomicU64::new(0);
    let stacks = std::env::var("SANAGA_DEBUG_STALL_STACKS").ok().and_then(|v| v.parse::<u64>().ok()).map(Duration::from_millis);
    // SAFETY: this thread's own handle (the window's thread: it lives as
    // long as Sanaga), and a handler set for a signal nothing else uses.
    let window_thread = unsafe { libc::pthread_self() };
    if stacks.is_some() {
        unsafe { libc::signal(libc::SIGUSR2, stack_asked as extern "C" fn(libc::c_int) as libc::sighandler_t) };
    }
    let started = Instant::now();
    let _ = std::thread::Builder::new().name("sanaga-stalls".into()).spawn(move || {
        let mut n = 0u64;
        loop {
            n += 1;
            let asked = Instant::now();
            // (what was asked last when the stall began)
            let what = DOING.lock().map(|d| d.clone()).unwrap_or_default();
            glib::MainContext::default().invoke(move || {
                let late = asked.elapsed();
                ANSWERED.store(n, Ordering::Relaxed);
                let [layout, paint] = COSTS.with(|c| c.replace([Duration::ZERO; 2]));
                if late >= limit {
                    eprintln!(
                        "stall {} ms at {:.1} s after {} (layout {} ms, painting {} ms)",
                        late.as_millis(),
                        asked.duration_since(started).as_secs_f64(),
                        if what.is_empty() { "start" } else { &what },
                        layout.as_millis(),
                        paint.as_millis()
                    );
                }
            });
            let mut shown = false;
            while ANSWERED.load(Ordering::Relaxed) < n {
                std::thread::sleep(Duration::from_millis(5));
                if !shown && stacks.is_some_and(|after| asked.elapsed() >= after) {
                    shown = true;
                    // SAFETY: the window's thread is still there (see above).
                    unsafe { libc::pthread_kill(window_thread, libc::SIGUSR2) };
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// Runs in the window's thread while it is held up: prints where it is.
/// (A development aid only, asked for with SANAGA_DEBUG_STALL_STACKS:
/// reading the stack inside a signal is not something a program may rely on.)
extern "C" fn stack_asked(_: libc::c_int) {
    let stack = std::backtrace::Backtrace::force_capture().to_string();
    // Sanaga's own steps, and the first step outside it (what it waits in)
    let lines: Vec<&str> = stack.lines().map(|l| l.trim()).filter(|l| !l.starts_with("at ")).collect();
    let mine: Vec<&str> = lines.iter().filter(|l| l.contains("sanaga::") && !l.contains("stack_asked")).take(8).copied().collect();
    let outside: Vec<&str> = lines.iter().skip_while(|l| !l.contains("stack_asked")).skip(1).take(16).copied().collect();
    eprintln!("  held in: {}", outside.join(" < "));
    for l in mine {
        eprintln!("    {l}");
    }
}

/// The write end of the pipe the signal handler pokes (see `quit_on_signals`).
static STOP_PIPE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// Runs inside the signal: only tells the waiting thread, through the pipe.
extern "C" fn stop_asked(signal: libc::c_int) {
    let fd = STOP_PIPE.load(std::sync::atomic::Ordering::Relaxed);
    // SAFETY: `write` and `signal` may be called inside a signal handler;
    // the pipe's write end stays open as long as Sanaga runs.
    unsafe {
        if fd >= 0 {
            libc::write(fd, [1u8].as_ptr().cast(), 1);
        }
        // asked a second time (Sanaga is stuck): the system's own way
        libc::signal(signal, libc::SIG_DFL);
    }
}

/// Asked to stop by the system (logging out, `kill`, Ctrl+C in a terminal):
/// close as the Quit command does — tabs saved, and nothing taken for a
/// crash at the next start. A thread waits on a pipe (it costs nothing
/// until then) and hands the request to the window's loop.
fn quit_on_signals() {
    let mut fds = [0 as libc::c_int; 2];
    // SAFETY: `fds` has room for the two ends; closed on exec, so the
    // engine's processes don't inherit them.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        return;
    }
    let (read_end, write_end) = (fds[0], fds[1]);
    STOP_PIPE.store(write_end, std::sync::atomic::Ordering::Relaxed);
    let waiting = std::thread::Builder::new().name("sanaga-signals".into()).spawn(move || {
        let mut byte = [0u8; 1];
        loop {
            // SAFETY: a valid descriptor and a buffer of one byte.
            let n = unsafe { libc::read(read_end, byte.as_mut_ptr().cast(), 1) };
            if n == 1 {
                glib::MainContext::default().invoke(quit_all);
            } else if n == 0 || std::io::Error::last_os_error().kind() != std::io::ErrorKind::Interrupted {
                break;
            }
        }
    });
    if waiting.is_ok() {
        let handler = stop_asked as extern "C" fn(libc::c_int) as libc::sighandler_t;
        for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            // SAFETY: a handler that only calls async-signal-safe functions.
            unsafe { libc::signal(signal, handler) };
        }
    }
}

/// The window used last (it gets the links opened from other applications).
fn last_used_window() -> Option<Rc<Host>> {
    let active = crate::page::ACTIVE_WINDOW.load(std::sync::atomic::Ordering::Relaxed);
    WINDOWS.with(|w| {
        let w = w.borrow();
        w.iter().find(|x| x.host.slot == active).or_else(|| w.first()).map(|x| x.host.clone())
    })
}

/// Close one window: its tabs are saved; if other windows stay open, they are
/// not reopened next time (as in Chrome). The last window quits Sanaga.
fn close_window(host: &Rc<Host>, gui: &Rc<RefCell<Gui>>) {
    let others = WINDOWS.with(|w| w.borrow().iter().filter(|x| !Rc::ptr_eq(&x.host, host)).count());
    if let Ok(mut g) = gui.try_borrow_mut() {
        g.app.on_close();
        if others > 0 {
            g.app.close_window();
        }
    }
    WINDOWS.with(|w| w.borrow_mut().retain(|x| !Rc::ptr_eq(&x.host, host)));
    if HOST.with(|h| h.borrow().as_ref().is_some_and(|c| Rc::ptr_eq(c, host))) {
        let next = WINDOWS.with(|w| w.borrow().first().map(|x| x.host.clone()));
        HOST.with(|h| *h.borrow_mut() = next);
    }
    if others == 0 {
        quit_main();
        return;
    }
    // Sanaga goes on with its other windows: this one's pages end now
    // (once GTK is done closing it)
    let (host, gui) = (host.clone(), Rc::downgrade(gui));
    glib::timeout_add_local_once(Duration::ZERO, move || release_window(host, gui));
}

/// A closed window lets go of everything: its pages end (their engine
/// processes with them) and its parts are taken apart. GTK only frees a
/// window nothing refers to any more, and this one's own handlers refer to
/// it and to its interface, which holds the pages: left alone, they all
/// stayed — a video went on playing with no window to stop it — until
/// Sanaga quit.
fn release_window(host: Rc<Host>, gui: std::rc::Weak<RefCell<Gui>>) {
    if let Some(g) = gui.upgrade() {
        match g.try_borrow_mut() {
            Ok(mut g) => g.app.release_pages(),
            // (its interface is busy: a file dialog it opened is still up)
            Err(_) => {
                glib::timeout_add_local_once(Duration::from_millis(200), move || release_window(host, gui));
                return;
            }
        }
    }
    // Taking a part apart drops its handlers, and with them what they held
    // (the interface, this very window).
    // SAFETY: GTK takes a widget apart this way itself when it frees it;
    // the only risk is using the widget afterwards, and nothing does: the
    // window is closed, it is no longer in the list of windows, and its
    // handlers, timers and frames all look it up there first.
    unsafe {
        // (from the outside in: each part lets go of the ones it holds)
        host.window.run_dispose();
        host.overlay.run_dispose();
        host.top.run_dispose();
        host.area.run_dispose();
    }
}

/// Quit Sanaga: every window saves its tabs, then the program ends.
fn quit_all() {
    let all: Vec<Rc<RefCell<Gui>>> = WINDOWS.with(|w| w.borrow().iter().filter_map(|x| x.gui.upgrade()).collect());
    for g in all {
        if let Ok(mut g) = g.try_borrow_mut() {
            g.app.on_close();
        }
    }
    quit_main();
}

fn button_of(b: u32) -> Option<PointerButton> {
    match b {
        1 => Some(PointerButton::Primary),
        2 => Some(PointerButton::Middle),
        3 => Some(PointerButton::Secondary),
        8 => Some(PointerButton::Extra1),
        9 => Some(PointerButton::Extra2),
        _ => None,
    }
}

/// Open a Sanaga window. `urls` as on the command line; the first window
/// restores the last session, the others start with the given addresses (or
/// the home page).
fn open_window(urls: Vec<String>) -> Option<Rc<RefCell<Gui>>> {
    let first = WINDOWS.with(|w| w.borrow().is_empty()) && !urls.iter().any(|u| u.starts_with("fenetre:"));
    let slot = if first {
        0
    } else {
        let n = NEXT_SLOT.with(|n| n.get());
        NEXT_SLOT.with(|c| c.set(n + 1));
        n
    };
    let mut urls = urls;
    if slot > 0 && !urls.iter().any(|u| u.starts_with("fenetre:")) {
        urls.push(format!("fenetre:{slot}"));
    }
    let urls: Vec<String> = urls.into_iter().map(|u| if u.starts_with("fenetre:") { format!("fenetre:{slot}") } else { u }).collect();

    let window = gtk::Window::new();
    window.set_title(Some("Sanaga"));
    window.set_default_size(1280, 800);
    window.set_size_request(560, 380);
    window.set_decorated(false);
    window.set_icon_name(Some("sanaga"));
    let overlay = gtk::Overlay::new();
    let area = gtk::GLArea::new();
    area.set_has_depth_buffer(false);
    area.set_auto_render(false);
    area.set_focusable(true);
    area.set_hexpand(true);
    area.set_vexpand(true);
    overlay.set_child(Some(&area));
    window.set_child(Some(&overlay));
    // the layer above the pages (see Host::top)
    let top = gtk::GLArea::new();
    top.set_has_depth_buffer(false);
    top.set_auto_render(false);
    top.set_focusable(false);
    top.set_can_target(false);
    // (GTK takes a hidden part's OpenGL context away, and the pictures sent
    // to it with it: the layer always exists, one point wide in the
    // window's corner — over the toolbar, never over a page — until a menu opens)
    top.set_halign(gtk::Align::Start);
    top.set_valign(gtk::Align::Start);
    top.set_size_request(1, 1);
    top.connect_resize(|top, _, _| top.queue_render());

    // the swipe arrow (Chrome-like round button at the page's edge)
    let swipe_hint = gtk::Label::new(Some("←"));
    swipe_hint.set_widget_name("sanaga-swipe");
    swipe_hint.set_valign(gtk::Align::Center);
    swipe_hint.set_visible(false);
    swipe_hint.set_can_target(false);
    // clicks and scrolling go through it to the page
    let device_frame = gtk::DrawingArea::new();
    device_frame.set_halign(gtk::Align::Start);
    device_frame.set_valign(gtk::Align::Start);
    device_frame.set_visible(false);
    device_frame.set_can_target(false);
    let device_pic: Rc<RefCell<Option<gtk::cairo::ImageSurface>>> = Rc::new(RefCell::new(None));
    {
        let pic = device_pic.clone();
        device_frame.set_draw_func(move |a, cr, _, _| {
            if let Some(s) = pic.borrow().as_ref() {
                let scale = a.scale_factor().max(1) as f64;
                cr.scale(1.0 / scale, 1.0 / scale);
                let _ = cr.set_source_surface(s, 0.0, 0.0);
                let _ = cr.paint();
            }
        });
    }
    // short messages, at the bottom of the page (clicks go through them)
    let toast = gtk::Label::new(None);
    toast.set_widget_name("sanaga-toast");
    toast.set_halign(gtk::Align::Center);
    toast.set_valign(gtk::Align::End);
    toast.set_visible(false);
    toast.set_can_target(false);
    toast.set_wrap(true);
    toast.set_max_width_chars(70);
    // where a link goes, at the bottom left of the page (clicks go through)
    let status = gtk::Label::new(None);
    status.set_widget_name("sanaga-status");
    status.set_halign(gtk::Align::Start);
    status.set_valign(gtk::Align::End);
    status.set_visible(false);
    status.set_can_target(false);
    status.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    status.set_max_width_chars(90);
    overlay.add_overlay(&device_frame);
    overlay.add_overlay(&swipe_hint);
    overlay.add_overlay(&status);
    overlay.add_overlay(&top);
    overlay.add_overlay(&toast);
    let host_rc = Rc::new(Host {
        overlay: overlay.clone(),
        area: area.clone(),
        top: top.clone(),
        live: Cell::new(false),
        top_lost: Cell::new(false),
        window: window.clone(),
        insets: Cell::new([0, 88, 0, 0]),
        swipe_hint,
        toast,
        status,
        device_frame,
        device_pic,
        nav: Cell::new(0),
        shot: RefCell::new(None),
        tip_shown: RefCell::new(None),
        next: Rc::new(Cell::new(None)),
        wanted: Cell::new(false),
        ticking: Cell::new(false),
        fallback: Cell::new(false),
        frames: Cell::new(0),
        slot,
    });
    // (the window being made is the one the interface talks to while it starts)
    HOST.with(|h| *h.borrow_mut() = Some(host_rc.clone()));

    let ctx = egui::Context::default();
    // repaint requests (also from other threads: network, favicons...)
    ctx.set_request_repaint_callback(move |info| {
        let delay = info.delay;
        glib::MainContext::default().invoke(move || frame_for(slot, delay));
    });
    crate::stage("window built");
    let app = Sanaga::new(&ctx, urls, SHOT_JOB.with(|s| s.borrow_mut().take()));
    crate::stage("app ready");
    let gui = Rc::new(RefCell::new(Gui {
        a11y: new_a11y(&ctx),
        app,
        ctx: ctx.clone(),
        gl: None,
        painter: None,
        start: Instant::now(),
        cursor: egui::CursorIcon::Default,
        text_focus: false,
        failed_frames: 0,
        frame: None,
        delta: Default::default(),
        painter_top: None,
        delta_top: Default::default(),
        free_top: Vec::new(),
    }));
    crate::page::ACTIVE_WINDOW.store(slot, std::sync::atomic::Ordering::Relaxed);
    let input = Rc::new(RefCell::new(Input { focused: true, ..Default::default() }));

    // text input (accents, compose key, input methods)
    let im = gtk::IMMulticontext::new();
    WINDOWS.with(|w| w.borrow_mut().push(Win { host: host_rc.clone(), gui: Rc::downgrade(&gui), input: input.clone(), im: im.clone() }));
    let waker = Wake { area: area.clone(), host: Rc::downgrade(&host_rc) };
    im.set_client_widget(Some(&area));
    // What is being composed (a dead key waiting for its letter, the
    // syllables of a Chinese, Japanese or Korean input method) shows in the
    // field while it is typed. Only the finished text used to arrive: those
    // were typed blind in every field of Sanaga's.
    let composing = Rc::new(Cell::new(false));
    {
        let (input, area, composing) = (input.clone(), waker.clone(), composing.clone());
        im.connect_preedit_changed(move |im| {
            let (text, _, _) = im.preedit_string();
            let text = text.to_string();
            // (nothing shown and nothing to show: not a composition)
            if text.is_empty() && !composing.get() {
                return;
            }
            composing.set(!text.is_empty());
            input.borrow_mut().events.push(Event::Ime(egui::ImeEvent::Preedit { text, active_range_chars: None }));
            area.queue_render();
        });
    }
    {
        let (input, area) = (input.clone(), waker.clone());
        im.connect_commit(move |_, text| {
            // (the end of a composition replaces what was shown of it; a
            // plain character is plain text, as before)
            let event = if composing.replace(false) { Event::Ime(egui::ImeEvent::Commit(text.to_string())) } else { Event::Text(text.to_string()) };
            input.borrow_mut().events.push(event);
            area.queue_render();
        });
    }

    // ---- GL ----
    {
        let (gui, w) = (gui.clone(), waker.clone());
        area.connect_realize(move |area| {
            // (the clipboard is the display's: one for all the windows)
            static MARKED: std::sync::Once = std::sync::Once::new();
            MARKED.call_once(|| mark_private_copies(&area.clipboard()));
            if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
                eprintln!("GL area realize");
            }
            crate::stage("gl: realize begins");
            area.make_current();
            crate::stage("gl: context current");
            if let Some(e) = area.error() {
                eprintln!("OpenGL indisponible : {e}");
                return;
            }
            let loader = match gl_loader() {
                Ok(l) => l,
                Err(e) => {
                    eprintln!("OpenGL indisponible : {e}");
                    return;
                }
            };
            let gl = Arc::new(unsafe { glow::Context::from_loader_function(loader) });
            if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
                use glow::HasContext;
                unsafe {
                    eprintln!(
                        "GL {} | {} | GLSL {} | es={}",
                        gl.get_parameter_string(glow::VERSION),
                        gl.get_parameter_string(glow::RENDERER),
                        gl.get_parameter_string(glow::SHADING_LANGUAGE_VERSION),
                        area.uses_es()
                    );
                }
            }
            match egui_glow::Painter::new(gl.clone(), "", None, true) {
                Ok(p) => {
                    crate::stage("gl: painter made");
                    let mut g = gui.borrow_mut();
                    g.gl = Some(gl);
                    g.painter = Some(p);
                    w.queue_render();
                }
                Err(e) => eprintln!("OpenGL indisponible : {e}"),
            }
        });
    }
    {
        let gui = gui.clone();
        area.connect_unrealize(move |area| {
            area.make_current();
            if let Ok(mut g) = gui.try_borrow_mut() {
                if let Some(mut p) = g.painter.take() {
                    p.destroy();
                }
            }
        });
    }
    {
        let (gui, w) = (gui.clone(), waker.clone());
        area.connect_render(move |area, _| {
            let Ok(mut g) = gui.try_borrow_mut() else { return glib::Propagation::Stop };
            draw(&mut g, area);
            // the window changed size: a new frame for the new size
            let size = [area.width().max(1), area.height().max(1)];
            if g.frame.as_ref().is_some_and(|f| f.size != size) {
                w.queue_render();
            }
            glib::Propagation::Stop
        });
    }

    // ---- the layer above the pages ----
    {
        let (gui, host) = (gui.clone(), Rc::downgrade(&host_rc));
        top.connect_realize(move |top| {
            crate::stage("gl: top layer begins");
            top.make_current();
            let made = top.error().is_none().then(gl_loader).and_then(|l| l.ok()).and_then(|loader| {
                let gl = Arc::new(unsafe { glow::Context::from_loader_function(loader) });
                egui_glow::Painter::new(gl, "", None, true).ok()
            });
            let err = top.error().map(|e| e.to_string());
            let (Some(p), Ok(mut g)) = (made, gui.try_borrow_mut()) else {
                if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
                    eprintln!("top layer: no painter ({err:?})");
                }
                if let Some(h) = host.upgrade() {
                    h.top_lost.set(true);
                }
                return;
            };
            if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
                eprintln!("top layer: ready");
            }
            crate::stage("gl: top layer made");
            g.painter_top = Some(p);
        });
    }
    {
        let (gui, host) = (gui.clone(), Rc::downgrade(&host_rc));
        top.connect_unrealize(move |top| {
            // its painter and pictures go with it: they could not be made
            // again (the interface only sends each picture once), so the
            // old way takes over for this window
            top.make_current();
            if let Ok(mut g) = gui.try_borrow_mut() {
                if let Some(mut p) = g.painter_top.take() {
                    p.destroy();
                }
            }
            if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
                eprintln!("top layer: unrealized");
            }
            if let Some(h) = host.upgrade() {
                h.top_lost.set(true);
                h.live.set(false);
            }
        });
    }
    {
        let (gui, host) = (gui.clone(), Rc::downgrade(&host_rc));
        top.connect_render(move |top, _| {
            let Ok(mut g) = gui.try_borrow_mut() else { return glib::Propagation::Stop };
            let live = host.upgrade().is_some_and(|h| h.live.get());
            draw_top(&mut g, top, live);
            glib::Propagation::Stop
        });
    }

    // ---- input ----
    let input0 = input.clone();
    // (the pointer: on the interface, and on the layer above the pages while it shows)
    for (k, target) in [area.clone(), top.clone()].into_iter().enumerate() {
        {
            let motion = gtk::EventControllerMotion::new();
            let (input, a) = (input0.clone(), waker.clone());
            motion.connect_motion(move |c, x, y| {
                let mut i = input.borrow_mut();
                i.modifiers = modifiers_of(c.current_event_state());
                i.events.push(Event::PointerMoved(pos2(x as f32, y as f32)));
                a.queue_render();
            });
            let (input, a) = (input0.clone(), waker.clone());
            let (host, is_top) = (Rc::downgrade(&host_rc), k == 1);
            motion.connect_leave(move |_| {
                // (one layer taking the other's place under the pointer is not
                // the pointer leaving the window)
                if host.upgrade().is_some_and(|h| h.live.get() != is_top) {
                    return;
                }
                input.borrow_mut().events.push(Event::PointerGone);
                a.queue_render();
            });
            target.add_controller(motion);
        }
        {
            let click = gtk::GestureClick::new();
            click.set_button(0);
            let (input, a) = (input0.clone(), waker.clone());
            click.connect_pressed(move |g, _, x, y| {
                if !a.has_focus() {
                    a.grab_focus();
                }
                let mut i = input.borrow_mut();
                i.modifiers = modifiers_of(g.current_event_state());
                let b = g.current_button();
                i.press = (b, x, y, g.current_event_time());
                i.device = g.current_event_device();
                if let Some(button) = button_of(b) {
                    let modifiers = i.modifiers;
                    i.events.push(Event::PointerButton { pos: pos2(x as f32, y as f32), button, pressed: true, modifiers });
                }
                a.queue_render();
            });
            let (input, a) = (input0.clone(), waker.clone());
            click.connect_released(move |g, _, x, y| {
                let mut i = input.borrow_mut();
                i.modifiers = modifiers_of(g.current_event_state());
                if let Some(button) = button_of(g.current_button()) {
                    let modifiers = i.modifiers;
                    i.events.push(Event::PointerButton { pos: pos2(x as f32, y as f32), button, pressed: false, modifiers });
                }
                a.queue_render();
            });
            target.add_controller(click);
        }
        {
            let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
            let (input, a) = (input0.clone(), waker.clone());
            scroll.connect_scroll(move |c, dx, dy| {
                // a mouse wheel moves by lines, a touchpad by points
                let (unit, delta) =
                    if c.unit() == gdk::ScrollUnit::Wheel { (egui::MouseWheelUnit::Line, vec2(-dx as f32, -dy as f32)) } else { (egui::MouseWheelUnit::Point, vec2(-dx as f32, -dy as f32) * 1.0) };
                let mut i = input.borrow_mut();
                i.modifiers = modifiers_of(c.current_event_state());
                let modifiers = i.modifiers;
                i.events.push(Event::MouseWheel { unit, delta, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers });
                a.queue_render();
                glib::Propagation::Stop
            });
            target.add_controller(scroll);
        }
    }
    {
        let keys = gtk::EventControllerKey::new();
        keys.set_im_context(Some(&im));
        let (input, a) = (input0.clone(), waker.clone());
        keys.connect_key_pressed(move |c, kv, keycode, state| {
            // (the keyboard's play / pause keys, when the desktop has not
            // kept them for itself)
            if let Some(name) = crate::page::media_key(kv) {
                input.borrow_mut().commands.push(name);
                a.queue_render();
                return glib::Propagation::Stop;
            }
            let modifiers = modifiers_of(state);
            // (a shortcut is named after a Latin letter, whatever alphabet
            // the keyboard is set to: Ctrl+C, V, T, W, L… on a Russian or
            // Greek keyboard; text itself comes through the input method)
            let kv = if modifiers.ctrl || modifiers.alt { crate::page::shortcut_key(c.widget().map(|w| w.display()).as_ref(), kv, keycode) } else { kv };
            let key = key_of(kv);
            {
                let mut i = input.borrow_mut();
                i.modifiers = modifiers;
                if modifiers.command && !modifiers.alt {
                    match key {
                        Some(egui::Key::C) => i.events.push(Event::Copy),
                        Some(egui::Key::X) => i.events.push(Event::Cut),
                        _ => {}
                    }
                }
                if let Some(key) = key {
                    i.events.push(Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers });
                }
            }
            if modifiers.command && !modifiers.alt && key == Some(egui::Key::V) {
                let (input, a2) = (input.clone(), a.clone());
                a.clipboard().read_text_async(None::<&gtk::gio::Cancellable>, move |res| {
                    if let Ok(Some(t)) = res {
                        input.borrow_mut().events.push(Event::Paste(t.replace("\r\n", "\n")));
                        a2.queue_render();
                    }
                });
            }
            a.queue_render();
            glib::Propagation::Stop
        });
        let (input, a) = (input0.clone(), waker.clone());
        keys.connect_key_released(move |c, kv, keycode, state| {
            // (GTK gives the state from before this key: a modifier let go
            // is still in it)
            let mut modifiers = modifiers_of(state);
            let kv = if modifiers.ctrl || modifiers.alt { crate::page::shortcut_key(c.widget().map(|w| w.display()).as_ref(), kv, keycode) } else { kv };
            match kv.name().as_deref() {
                Some("Control_L" | "Control_R") => {
                    modifiers.ctrl = false;
                    modifiers.command = false;
                }
                Some("Shift_L" | "Shift_R") => modifiers.shift = false,
                Some("Alt_L" | "Alt_R" | "Meta_L" | "Meta_R") => modifiers.alt = false,
                _ => {}
            }
            let mut i = input.borrow_mut();
            i.modifiers = modifiers;
            if let Some(key) = key_of(kv) {
                i.events.push(Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers });
            }
            a.queue_render();
        });
        area.add_controller(keys);
    }
    {
        // A link, a file or words dropped on the interface (the tab bar, the
        // toolbar, the side panel) open in new tabs. (Dropped on a page,
        // they are the page's: the engine handles them.)
        let drop = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY | gdk::DragAction::LINK);
        drop.set_types(&[gdk::FileList::static_type(), String::static_type()]);
        let (input, a) = (input.clone(), area.clone());
        drop.connect_drop(move |_, value, _, _| {
            let items: Vec<String> = if let Ok(files) = value.get::<gdk::FileList>() {
                files.files().iter().map(|f| f.uri().to_string()).collect()
            } else if let Ok(text) = value.get::<String>() {
                vec![text]
            } else {
                Vec::new()
            };
            if items.is_empty() {
                return false;
            }
            input.borrow_mut().dropped.extend(items);
            a.queue_render();
            true
        });
        area.add_controller(drop);
    }
    {
        // A key pressed in a page that the page did not use comes back up
        // to the window: Sanaga's shortcuts are read from it there (find,
        // reload, zoom, the address field…). A web application that uses
        // the key itself (Ctrl+S, Ctrl+K, Ctrl+F in an editor) keeps it.
        let left = gtk::EventControllerKey::new();
        left.set_propagation_phase(gtk::PropagationPhase::Bubble);
        let win = window.downgrade();
        left.connect_key_pressed(move |_, kv, keycode, state| {
            let focused = win.upgrade().and_then(|w| gtk::prelude::RootExt::focus(&w));
            match page_of(focused) {
                Some(view) if crate::page::key_left_by_page(&view, kv, keycode, state) => glib::Propagation::Stop,
                _ => glib::Propagation::Proceed,
            }
        });
        window.add_controller(left);
    }
    {
        let focus = gtk::EventControllerFocus::new();
        let im2 = im.clone();
        focus.connect_enter(move |_| im2.focus_in());
        let (input, a, im2) = (input0.clone(), waker.clone(), im.clone());
        focus.connect_leave(move |_| {
            im2.focus_out();
            let mut i = input.borrow_mut();
            i.chrome_lost_focus = true;
            i.modifiers = Modifiers::default();
            a.queue_render();
        });
        area.add_controller(focus);
    }
    {
        let (input, a) = (input0.clone(), waker.clone());
        window.connect_is_active_notify(move |w| {
            let f = w.is_active();
            let mut i = input.borrow_mut();
            i.focused = f;
            if f {
                crate::page::ACTIVE_WINDOW.store(slot, std::sync::atomic::Ordering::Relaxed);
            }
            i.events.push(Event::WindowFocused(f));
            a.queue_render();
        });
    }
    {
        let (gui, host) = (gui.clone(), host_rc.clone());
        window.connect_close_request(move |_| {
            close_window(&host, &gui);
            glib::Propagation::Proceed
        });
    }

    crate::stage("before present");
    window.present();
    // (a window opened later gets what the first one got from the desktop)
    if slot > 0 {
        crate::desktop::hide_desktop_titlebar();
    }
    crate::stage("presented");
    area.grab_focus();
    waker.queue_render();
    crate::stage("window shown");
    Some(gui)
}

fn update(g: &mut Gui, area: &gtk::GLArea, input: &Rc<RefCell<Input>>, host: &Rc<Host>, im: &gtk::IMMulticontext) {
    if g.painter.is_none() {
        return;
    }
    // (the window has not been given its size yet — on Wayland the first
    // frames come before it, one pixel wide: nothing is laid out in that;
    // looked at again shortly, the size comes with the window's first show)
    if area.width() < 32 || area.height() < 32 {
        schedule(host, Duration::from_millis(100));
        return;
    }
    let scale = area.scale_factor().max(1) as f32;
    let (w, h) = (area.width().max(1), area.height().max(1));
    let zoom = g.ctx.zoom_factor();
    let device = area.native().and_then(|n| n.surface()).map(|s| s.scale() as f32).filter(|s| *s > 0.0).unwrap_or(scale);
    PIXEL_GRID.with(|p| p.set(Some(device * zoom)));
    let mut raw = egui::RawInput::default();
    let screen = Rect::from_min_size(Pos2::ZERO, vec2(w as f32, h as f32) / zoom);
    raw.screen_rect = Some(screen);
    raw.time = Some(g.start.elapsed().as_secs_f64());
    let lost_focus;
    {
        let mut i = input.borrow_mut();
        raw.events = std::mem::take(&mut i.events);
        if (zoom - 1.0).abs() > f32::EPSILON {
            for e in &mut raw.events {
                match e {
                    Event::PointerMoved(p) => *p = (p.to_vec2() / zoom).to_pos2(),
                    Event::PointerButton { pos, .. } => *pos = (pos.to_vec2() / zoom).to_pos2(),
                    _ => {}
                }
            }
        }
        if i.modifiers != i.sent_modifiers {
            i.sent_modifiers = i.modifiers;
            raw.events.insert(0, Event::ModifiersChanged(i.modifiers));
        }
        raw.focused = i.focused;
        lost_focus = std::mem::take(&mut i.chrome_lost_focus);
        let vp = raw.viewports.entry(ViewportId::ROOT).or_default();
        vp.native_pixels_per_point = Some(scale);
        vp.focused = Some(i.focused);
        vp.maximized = Some(host.window.is_maximized());
        vp.fullscreen = Some(host.window.is_fullscreen());
        vp.inner_rect = Some(screen);
    }
    if let Some(p) = &g.painter {
        raw.max_texture_side = Some(p.max_texture_side());
    }
    if lost_focus {
        // the page has the keyboard now: Sanaga's text fields let go of it
        if let Some(id) = g.ctx.memory(|m| m.focused()) {
            g.ctx.memory_mut(|m| m.surrender_focus(id));
        }
    }
    // test clicks: one press or release per frame, so each is seen
    INJECT.with(|q| {
        let mut q = q.borrow_mut();
        while let Some(e) = (!q.is_empty()).then(|| q.remove(0)) {
            let stop = matches!(e, Event::PointerButton { .. } | Event::Key { pressed: false, .. });
            raw.events.push(e);
            if stop {
                break;
            }
        }
        if !q.is_empty() {
            wake(host);
        }
    });
    INJECT_NOW.with(|q| raw.events.append(&mut q.borrow_mut()));
    // a screen reader is listening: egui describes the interface, and the
    // reader's actions become input
    if g.a11y.on.load(std::sync::atomic::Ordering::Relaxed) {
        g.ctx.enable_accesskit();
        if let Ok(mut q) = g.a11y.actions.lock() {
            raw.events.extend(q.drain(..).map(Event::AccessKitActionRequest));
        }
        g.a11y.adapter.update_window_focus_state(input.borrow().focused);
        let size = accesskit::Rect { x0: 0.0, y0: 0.0, x1: w as f64, y1: h as f64 };
        g.a11y.adapter.set_root_window_bounds(size, size);
    }
    TOOLTIP.with(|t| *t.borrow_mut() = None);
    let ctx = g.ctx.clone();
    let app = &mut g.app;
    let laid_out = Instant::now();
    // An error of Sanaga's own while it makes a frame (a panic) must not
    // take the window and every tab with it: the frame is dropped, the
    // error is reported (see main.rs), and the next frame starts afresh.
    // The same error three frames in a row is not going away: Sanaga then
    // stops as before, and the next start brings the tabs back.
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.run_ui(raw, |ui| app.frame_ui(ui))));
    let mut full = match made {
        Ok(full) => {
            g.failed_frames = 0;
            full
        }
        Err(_) => {
            g.failed_frames += 1;
            if g.failed_frames >= 3 {
                crate::store::flush_saves();
                std::process::abort();
            }
            // (the frame the error cut short is closed, so that the
            // interface can start the next one; what it had drawn is
            // dropped — but not the pictures it made: the next frames
            // count on them, and they are sent with the next one)
            if let Ok(mut cut) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| ctx.end_pass())) {
                if g.painter_top.is_some() {
                    g.delta_top.append(cut.textures_delta.clone());
                }
                g.delta.append(std::mem::take(&mut cut.textures_delta));
            }
            g.app.after_error(g.failed_frames);
            schedule(host, Duration::from_millis(50));
            return;
        }
    };
    let took = laid_out.elapsed();
    note_cost(0, took);
    // (SANAGA_DEBUG_STALLS: Sanaga's own work for one frame, when it shows)
    if took >= Duration::from_millis(4) && std::env::var_os("SANAGA_DEBUG_STALLS").is_some() {
        eprintln!("frame {} ms after {}", took.as_millis(), DOING.lock().map(|d| if d.is_empty() { "start".to_string() } else { d.clone() }).unwrap_or_default());
    }
    if let Some(update) = full.platform_output.accesskit_update.take() {
        g.a11y.adapter.update_if_active(|| update);
    }
    // hover help: a system tooltip, above the page
    let tip = TOOLTIP.with(|t| t.borrow_mut().take());
    if *host.tip_shown.borrow() != tip {
        area.set_tooltip_text(tip.as_deref());
        if tip.is_some() {
            area.trigger_tooltip_query();
        }
        *host.tip_shown.borrow_mut() = tip;
    }

    // The keyboard follows: a text field of Sanaga's interface took it (address
    // bar, search...) -> to the interface; it let go of it (Enter, Escape) ->
    // back to the page shown.
    let text_focus = ctx.memory(|m| m.focused().is_some());
    if text_focus && !area.has_focus() {
        area.grab_focus();
    } else if !text_focus && g.text_focus && area.has_focus() {
        if let Some(page) = g.app.shown_page() {
            page.grab_focus();
        }
    }
    g.text_focus = text_focus;

    // what the interface asks of the window
    let out = &full.platform_output;
    if out.cursor_icon != g.cursor {
        g.cursor = out.cursor_icon;
        area.set_cursor_from_name(Some(cursor_name(out.cursor_icon)));
        host.top.set_cursor_from_name(Some(cursor_name(out.cursor_icon)));
    }
    for c in &out.commands {
        match c {
            egui::OutputCommand::CopyText(t) if private_front() => {
                let _ = area.clipboard().set_content(Some(&with_secret_mark(&gdk::ContentProvider::for_value(&t.to_value()))));
            }
            egui::OutputCommand::CopyText(t) => area.clipboard().set_text(t),
            egui::OutputCommand::OpenUrl(u) => {
                let _ = std::process::Command::new("xdg-open").arg(&u.url).spawn();
            }
            _ => {}
        }
    }
    if let Some(ime) = &out.ime {
        let r = ime.cursor_rect;
        im.set_cursor_location(&gdk::Rectangle::new((r.left() * zoom) as i32, (r.top() * zoom) as i32, (r.width() * zoom).max(1.0) as i32, (r.height() * zoom).max(1.0) as i32));
    }
    let (mut close, mut repaint) = (false, Duration::MAX);
    if let Some(vo) = full.viewport_output.get(&ViewportId::ROOT) {
        repaint = vo.repaint_delay;
        for c in &vo.commands {
            let win = &host.window;
            let toplevel = win.surface().and_then(|s| s.downcast::<gdk::Toplevel>().ok());
            match c {
                ViewportCommand::Close => close = true,
                ViewportCommand::Title(t) => win.set_title(Some(t)),
                ViewportCommand::StartDrag => {
                    let i = input.borrow();
                    let (b, x, y, t) = i.press;
                    if let (Some(top), Some(dev)) = (&toplevel, &i.device) {
                        top.begin_move(dev, b.max(1) as i32, x, y, t);
                    }
                    drop(i);
                    let_go(input, x, y);
                }
                ViewportCommand::BeginResize(dir) => {
                    use egui::ResizeDirection as D;
                    let edge = match dir {
                        D::North => gdk::SurfaceEdge::North,
                        D::South => gdk::SurfaceEdge::South,
                        D::East => gdk::SurfaceEdge::East,
                        D::West => gdk::SurfaceEdge::West,
                        D::NorthEast => gdk::SurfaceEdge::NorthEast,
                        D::NorthWest => gdk::SurfaceEdge::NorthWest,
                        D::SouthEast => gdk::SurfaceEdge::SouthEast,
                        D::SouthWest => gdk::SurfaceEdge::SouthWest,
                    };
                    let i = input.borrow();
                    let (b, x, y, t) = i.press;
                    if let Some(top) = &toplevel {
                        top.begin_resize(edge, i.device.as_ref(), b.max(1) as i32, x, y, t);
                    }
                    drop(i);
                    let_go(input, x, y);
                }
                ViewportCommand::Maximized(true) => win.maximize(),
                ViewportCommand::Maximized(false) => win.unmaximize(),
                ViewportCommand::Minimized(true) => win.minimize(),
                ViewportCommand::Fullscreen(true) => win.fullscreen(),
                ViewportCommand::Fullscreen(false) => win.unfullscreen(),
                ViewportCommand::Focus => win.present(),
                _ => {}
            }
        }
    }

    // keep the picture for GTK, which draws it next
    let mut full = full;
    let prims = ctx.tessellate(std::mem::take(&mut full.shapes), full.pixels_per_point);
    // (the layer above the pages gets the same pictures)
    if !host.top_lost.get() {
        g.delta_top.append(full.textures_delta.clone());
        send_top_textures(g, host);
    }
    g.delta.append(std::mem::take(&mut full.textures_delta));
    g.frame = Some(Frame { prims, ppp: full.pixels_per_point, size: [w, h] });
    area.queue_render();
    if host.live.get() {
        host.top.queue_render();
    }
    if close {
        if g.app.take_quit_all() {
            // (not "when idle": a window that keeps drawing is never idle,
            // and the request to close then waited for ever — see below)
            glib::timeout_add_local_once(Duration::ZERO, quit_all);
        } else {
            // close this window (as its close button does), once this frame is done
            let win = host.window.clone();
            glib::timeout_add_local_once(Duration::ZERO, move || win.close());
        }
        return;
    }
    if std::env::var_os("SANAGA_DEBUG_FRAMES").is_some() {
        eprintln!("frame t={:.2} next in {:?}", g.start.elapsed().as_secs_f64(), repaint);
    }
    schedule(host, repaint);
    if let Some(path) = host.shot.borrow_mut().take() {
        let win = host.window.clone();
        glib::idle_add_local_once(move || save_shot(&win, &path));
    }
}

/// The desktop takes the mouse over to move or resize the window: the
/// button's release never reaches Sanaga. The interface is told the button
/// was let go, or it went on believing the bar was being dragged (no
/// hover, no close buttons on the tabs) until the next click.
fn let_go(input: &Rc<RefCell<Input>>, x: f64, y: f64) {
    let mut i = input.borrow_mut();
    let modifiers = i.modifiers;
    i.events.push(Event::PointerButton { pos: pos2(x as f32, y as f32), button: PointerButton::Primary, pressed: false, modifiers });
}

/// The layer above the pages gets the pictures the interface made or let
/// go of (its painter has its own OpenGL context). Pictures let go of are
/// freed one frame later: the frame being drawn may still show them.
fn send_top_textures(g: &mut Gui, host: &Host) {
    let Some(p) = g.painter_top.as_mut() else { return };
    if g.delta_top.set.is_empty() && g.delta_top.free.is_empty() && g.free_top.is_empty() {
        return;
    }
    host.top.make_current();
    for id in g.free_top.drain(..) {
        p.free_texture(id);
    }
    for (id, images) in g.delta_top.set.drain() {
        for image in &images {
            p.set_texture(id, image);
        }
    }
    g.free_top = g.delta_top.free.drain().collect();
}

/// GTK draws the layer above the pages: the interface again, see-through
/// where it draws nothing (the page area), or nothing at all when no menu
/// is open.
fn draw_top(g: &mut Gui, top: &gtk::GLArea, live: bool) {
    let scale = top.scale_factor().max(1) as f32;
    let size_px = [(top.width().max(1) as f32 * scale) as u32, (top.height().max(1) as f32 * scale) as u32];
    let Some(p) = g.painter_top.as_mut() else { return };
    p.clear(size_px, [0.0, 0.0, 0.0, 0.0]);
    if let (true, Some(frame)) = (live, g.frame.as_ref()) {
        p.paint_primitives(size_px, frame.ppp, &frame.prims);
    }
}

/// GTK draws the window: Sanaga's interface goes into the GL area.
fn draw(g: &mut Gui, area: &gtk::GLArea) {
    if std::env::var_os("SANAGA_DEBUG_FRAMES").is_some() {
        eprintln!("draw {}x{} mapped={} has_frame={}", area.width(), area.height(), area.is_mapped(), g.frame.is_some());
    }
    let Some(frame) = g.frame.as_ref() else { return };
    let Some(p) = g.painter.as_mut() else { return };
    let scale = area.scale_factor().max(1) as f32;
    let (w, h) = (area.width().max(1), area.height().max(1));
    let size_px = [(w as f32 * scale) as u32, (h as f32 * scale) as u32];
    let mut delta = std::mem::take(&mut g.delta);
    let painted = Instant::now();
    p.clear(size_px, [0.0, 0.0, 0.0, 1.0]);
    p.paint_and_update_textures(size_px, frame.ppp, &frame.prims, &mut delta);
    note_cost(1, painted.elapsed());
    if let Some(gl) = &g.gl {
        use glow::HasContext;
        if std::env::var_os("SANAGA_DEBUG_GL").is_some() {
            let e = unsafe { gl.get_error() };
            if e != 0 {
                eprintln!("GL error 0x{e:x}");
            }
        }
        // the window is opaque: blended text left see-through pixels behind
        unsafe {
            gl.disable(glow::SCISSOR_TEST);
            gl.color_mask(false, false, false, true);
            gl.clear_color(0.0, 0.0, 0.0, 1.0);
            gl.clear(glow::COLOR_BUFFER_BIT);
            gl.color_mask(true, true, true, true);
        }
    }
}

fn cursor_name(c: egui::CursorIcon) -> &'static str {
    use egui::CursorIcon as C;
    match c {
        C::PointingHand => "pointer",
        C::Text => "text",
        C::VerticalText => "vertical-text",
        C::Wait => "wait",
        C::Progress => "progress",
        C::Crosshair => "crosshair",
        C::Help => "help",
        C::ContextMenu => "context-menu",
        C::Cell => "cell",
        C::Alias => "alias",
        C::Copy => "copy",
        C::Move => "move",
        C::NoDrop => "no-drop",
        C::NotAllowed => "not-allowed",
        C::Grab => "grab",
        C::Grabbing => "grabbing",
        C::AllScroll => "all-scroll",
        C::ResizeHorizontal | C::ResizeColumn => "col-resize",
        C::ResizeVertical | C::ResizeRow => "row-resize",
        C::ResizeEast => "e-resize",
        C::ResizeWest => "w-resize",
        C::ResizeNorth => "n-resize",
        C::ResizeSouth => "s-resize",
        C::ResizeNorthEast => "ne-resize",
        C::ResizeNorthWest => "nw-resize",
        C::ResizeSouthEast => "se-resize",
        C::ResizeSouthWest => "sw-resize",
        C::ResizeNeSw => "nesw-resize",
        C::ResizeNwSe => "nwse-resize",
        C::ZoomIn => "zoom-in",
        C::ZoomOut => "zoom-out",
        C::None => "none",
        _ => "default",
    }
}
