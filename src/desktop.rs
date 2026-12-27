//! Sanaga draws its own title bar (the window's buttons are in its toolbar: app/capsule.rs).
//! This module tells the desktop not to add a second one, and lets the window
//! be resized from its edges.

use eframe::egui::{self, pos2, Rect};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static MOVING: AtomicBool = AtomicBool::new(false);
/// Sanaga's window is a native GTK window: moving and resizing it are asked
/// to the desktop directly (smooth, no polling).
static NATIVE: AtomicBool = AtomicBool::new(false);

pub fn set_native() {
    NATIVE.store(true, Ordering::SeqCst);
}

fn hypr_socket() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/tmp"));
    [runtime.join("hypr").join(&sig).join(".socket.sock"), PathBuf::from("/tmp/hypr").join(&sig).join(".socket.sock")].into_iter().find(|p| p.exists())
}

/// One request to the Hyprland compositor (same protocol as `hyprctl`).
fn hypr(sock: &PathBuf, cmd: &str) -> Option<String> {
    let mut s = UnixStream::connect(sock).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(500))).ok()?;
    s.write_all(cmd.as_bytes()).ok()?;
    let mut out = String::new();
    s.read_to_string(&mut out).ok()?;
    Some(out)
}

fn two_ints(s: &str) -> Option<(i64, i64)> {
    let mut it = s.split(|c: char| !(c.is_ascii_digit() || c == '-')).filter(|t| !t.is_empty()).map(|t| t.parse::<i64>());
    Some((it.next()?.ok()?, it.next()?.ok()?))
}

/// How Hyprland is told which window is meant: the window in use, by its
/// address, when it is one of this Sanaga's — the person has just clicked
/// in it — and this process otherwise. Naming the process alone, a second
/// window's zoom button, F11 or drag acted on whichever window of Sanaga
/// Hyprland found first.
fn this_window(sock: &PathBuf) -> String {
    let pid = std::process::id();
    hypr(sock, "j/activewindow").and_then(|w| own_window(&w, pid)).unwrap_or_else(|| format!("pid:{pid}"))
}

/// "address:0x…" of the window described (Hyprland's `activewindow`), when
/// it belongs to process `pid`.
fn own_window(described: &str, pid: u32) -> Option<String> {
    if !described.contains(&format!("\"pid\": {pid},")) {
        return None;
    }
    let address = described.split("\"address\":").nth(1)?.split('"').nth(1)?;
    (address.starts_with("0x") && address[2..].chars().all(|c| c.is_ascii_hexdigit())).then(|| format!("address:{address}"))
}

/// Every window of process `pid` in Hyprland's list of windows, each as
/// "address:0x…".
fn own_windows(list: &str, pid: u32) -> Vec<String> {
    list.split("\"address\":").filter(|o| o.contains(&format!("\"pid\": {pid},"))).filter_map(|o| o.split('"').nth(1)).filter(|a| a.starts_with("0x")).map(|a| format!("address:{a}")).collect()
}

/// The description of one window in Hyprland's list of windows: the one
/// with this address ("address:0x…"), or the first of this process ("pid:N").
fn window_in<'a>(list: &'a str, window: &str) -> Option<&'a str> {
    match window.strip_prefix("address:") {
        Some(address) => list.split("\"address\":").find(|o| o.trim_start().starts_with(&format!("\"{address}\""))),
        None => {
            let pid = window.strip_prefix("pid:")?;
            list.split("\"address\":").find(|o| o.contains(&format!("\"pid\": {pid},")))
        }
    }
}

/// Position of a window, from the compositor's window list.
fn window_pos(sock: &PathBuf, window: &str) -> Option<(i64, i64)> {
    let list = hypr(sock, "j/clients")?;
    let obj = window_in(&list, window)?;
    let at = obj.split("\"at\":").nth(1)?;
    two_ints(at.split(']').next()?)
}

/// Start moving the window with the mouse (called when a drag begins on an
/// empty part of the toolbar or tab bar). Returns false when the desktop isn't
/// Hyprland; the caller then asks the window system to do it.
pub fn begin_move() -> bool {
    if NATIVE.load(Ordering::SeqCst) {
        return false;
    }
    let Some(sock) = hypr_socket() else { return false };
    if MOVING.swap(true, Ordering::SeqCst) {
        return true;
    }
    let window = this_window(&sock);
    std::thread::Builder::new()
        .name("sanaga-move".into())
        .spawn(move || {
            let start_cursor = hypr(&sock, "cursorpos").and_then(|c| two_ints(&c));
            let start_win = window_pos(&sock, &window);
            let (Some((cx0, cy0)), Some((wx0, wy0))) = (start_cursor, start_win) else {
                MOVING.store(false, Ordering::SeqCst);
                return;
            };
            let mut last = (wx0, wy0);
            while MOVING.load(Ordering::SeqCst) {
                if let Some((cx, cy)) = hypr(&sock, "cursorpos").and_then(|c| two_ints(&c)) {
                    let target = (wx0 + cx - cx0, wy0 + cy - cy0);
                    if target != last {
                        let lua = format!("dispatch hl.dsp.window.move({{ x = {}, y = {}, window = '{window}' }})", target.0, target.1);
                        if hypr(&sock, &lua).map(|r| r.trim() != "ok").unwrap_or(true) {
                            let _ = hypr(&sock, &format!("dispatch movewindowpixel exact {} {},{window}", target.0, target.1));
                        }
                        last = target;
                    }
                }
                std::thread::sleep(Duration::from_millis(8));
            }
        })
        .ok();
    true
}

/// Stop following the mouse (button released).
pub fn end_move() {
    MOVING.store(false, Ordering::SeqCst);
    RESIZING.store(false, Ordering::SeqCst);
}

/// On Hyprland desktops whose title-bar plugin honours the
/// `grassfield-client-chrome` tag (as for Chromium), tag Sanaga's window so the
/// desktop doesn't draw its own title bar on top of Sanaga's toolbar.
pub fn hide_desktop_titlebar() {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return;
    }
    let pid = std::process::id();
    std::thread::Builder::new()
        .name("sanaga-titlebar".into())
        .spawn(move || {
            // wait for the window to appear, then tag every window of this
            // Sanaga (a few passes: a window just opened is listed a moment
            // later). Naming the process alone tagged its first window
            // only: the desktop drew its title bar over the others.
            let mut passes = 0;
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(300));
                let Ok(out) = Command::new("hyprctl").args(["clients", "-j"]).output() else { return };
                let text = String::from_utf8_lossy(&out.stdout);
                let mine = own_windows(&text, pid);
                if mine.is_empty() {
                    continue;
                }
                for window in mine {
                    let lua = format!("hl.dsp.window.tag({{ tag = '+grassfield-client-chrome', window = '{window}' }})");
                    let ok = Command::new("hyprctl").args(["dispatch", &lua]).output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "ok").unwrap_or(false);
                    if !ok {
                        // older, non-Lua Hyprland configurations
                        let _ = Command::new("hyprctl").args(["dispatch", "tagwindow", "+grassfield-client-chrome", &window]).output();
                    }
                }
                passes += 1;
                if passes >= 4 {
                    return;
                }
            }
        })
        .ok();
}

/// One request to Hyprland, in its Lua form (Hyprland 0.55+) or else the
/// classic one. True when Hyprland said "ok".
fn dispatch(sock: &PathBuf, lua: &str, classic: &str) -> bool {
    hypr(sock, &format!("dispatch {lua}")).is_some_and(|r| r.trim() == "ok") || hypr(sock, &format!("dispatch {classic}")).is_some_and(|r| r.trim() == "ok")
}

/// A field of the JSON object of one window or screen (Hyprland's answers).
fn field<'a>(obj: &'a str, key: &str) -> Option<&'a str> {
    Some(obj.split(&format!("\"{key}\":")).nth(1)?.trim_start().split([',', '}', '\n']).next()?.trim())
}

/// The screen in use: position and size (in points).
fn focused_monitor(sock: &PathBuf) -> Option<(i64, i64, i64, i64)> {
    let list = hypr(sock, "j/monitors")?;
    // (each screen's object starts with its id and name; "description" follows,
    // then its size, position and state)
    let m = list.split("\"description\":").skip(1).find(|o| o.split("\"description\":").next().is_some_and(|x| field(x, "focused") == Some("true")))?;
    let num = |k: &str| field(m, k).and_then(|v| v.parse::<f64>().ok());
    let sc = num("scale").filter(|s| *s > 0.0).unwrap_or(1.0);
    Some((num("x")? as i64, num("y")? as i64, (num("width")? / sc) as i64, (num("height")? / sc) as i64))
}

/// A small window of Sanaga's (link preview, floating video): floating, at its
/// size, and above the others in the screen's corner when `pin` (Hyprland;
/// elsewhere the desktop places it).
pub fn float_window(title: &str, w: i32, h: i32, pin: bool) {
    let Some(sock) = hypr_socket() else { return };
    let title = title.to_string();
    let pattern = title.replace(['(', ')', '^', '$', '|', '.', '*', '+', '?', '[', ']', '\''], ".");
    std::thread::Builder::new()
        .name("sanaga-float".into())
        .spawn(move || {
            // (the window needs a moment to appear)
            std::thread::sleep(Duration::from_millis(400));
            let lua_sel = format!("'title:^({pattern})$'");
            let sel = format!("title:^({pattern})$");
            dispatch(&sock, &format!("hl.dsp.window.float({{ action = 'enable', window = {lua_sel} }})"), &format!("setfloating {sel}"));
            dispatch(&sock, &format!("hl.dsp.window.resize({{ x = {w}, y = {h}, exact = true, window = {lua_sel} }})"), &format!("resizewindowpixel exact {w} {h},{sel}"));
            if pin {
                // bottom-right corner of the screen in use, above everything
                if let Some((mx, my, mw, mh)) = focused_monitor(&sock) {
                    let (x, y) = (mx + mw - w as i64 - 24, my + mh - h as i64 - 24);
                    dispatch(&sock, &format!("hl.dsp.window.move({{ x = {x}, y = {y}, window = {lua_sel} }})"), &format!("movewindowpixel exact {x} {y},{sel}"));
                }
                let pinned = hypr(&sock, "j/clients").is_some_and(|l| l.split("\"address\":").any(|o| o.contains(&format!("\"title\": \"{title}\"")) && o.contains("\"pinned\": true")));
                if !pinned {
                    dispatch(&sock, &format!("hl.dsp.window.pin({{ window = {lua_sel} }})"), &format!("pin {sel}"));
                }
            } else {
                dispatch(&sock, &format!("hl.dsp.window.center({{ window = {lua_sel} }})"), &format!("centerwindow {sel}"));
            }
        })
        .ok();
}

/// Keep Sanaga's window above the others (or let it go). False when the
/// desktop can't (only Hyprland can be asked for now).
pub fn keep_on_top(on: bool, title: &str) -> bool {
    let Some(sock) = hypr_socket() else { return false };
    let pid = std::process::id();
    // this process's window used last (never another application's)
    let Some(list) = hypr(&sock, "j/clients") else { return false };
    let mine = list
        .split("\"address\":")
        .skip(1)
        .filter(|o| o.contains(&format!("\"pid\": {pid},")) && o.contains(&format!("\"title\": \"{}\"", title.replace('"', "\\\""))))
        .filter_map(|o| {
            let addr = o.trim().trim_start_matches('"').split('"').next()?.to_string();
            let focus: i64 = field(o, "focusHistoryID")?.parse().ok()?;
            Some((focus, addr, o.contains("\"floating\": true"), o.contains("\"pinned\": true")))
        })
        .min_by_key(|w| w.0);
    let Some((_, addr, floating, pinned)) = mine else { return false };
    let (lua_sel, sel) = (format!("'address:{addr}'"), format!("address:{addr}"));
    if on {
        if !floating {
            dispatch(&sock, &format!("hl.dsp.window.float({{ action = 'enable', window = {lua_sel} }})"), &format!("setfloating {sel}"));
        }
        pinned || dispatch(&sock, &format!("hl.dsp.window.pin({{ window = {lua_sel} }})"), &format!("pin {sel}"))
    } else {
        if pinned {
            dispatch(&sock, &format!("hl.dsp.window.pin({{ window = {lua_sel} }})"), &format!("pin {sel}"));
        }
        true
    }
}

static RESIZING: AtomicBool = AtomicBool::new(false);
static MAXIMIZED: AtomicBool = AtomicBool::new(false);
const MIN_W: i64 = 560;
const MIN_H: i64 = 380;

/// Position and size of this process's window.
fn window_geom(sock: &PathBuf, window: &str) -> Option<((i64, i64), (i64, i64))> {
    let list = hypr(sock, "j/clients")?;
    let obj = window_in(&list, window)?;
    let at = two_ints(obj.split("\"at\":").nth(1)?.split(']').next()?)?;
    let size = two_ints(obj.split("\"size\":").nth(1)?.split(']').next()?)?;
    Some((at, size))
}

/// Zoom button / double-click: fill the screen, or go back.
/// Full screen (F11): the page takes the whole screen.
pub fn toggle_fullscreen(ctx: &egui::Context, on: bool) {
    if let Some(sock) = hypr_socket() {
        let window = this_window(&sock);
        let lua = format!("dispatch hl.dsp.window.fullscreen({{ mode = 'fullscreen', window = '{window}' }})");
        if hypr(&sock, &lua).map(|r| r.trim() == "ok").unwrap_or(false) {
            return;
        }
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(on));
}

pub fn toggle_maximize(ctx: &egui::Context) {
    // (a Grassfield session has a zoom of its own, with its margins: the
    // ordinary request of a window asks for it, as every app's does —
    // Hyprland's own mode filled the screen to its edges, and hid the
    // windows behind from the Overview)
    if crate::system_look::grassfield() {
        let on = ctx.input(|i| i.viewport().maximized == Some(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!on));
        return;
    }
    let now = !MAXIMIZED.load(Ordering::SeqCst);
    MAXIMIZED.store(now, Ordering::SeqCst);
    if let Some(sock) = hypr_socket() {
        let window = this_window(&sock);
        let lua = format!("dispatch hl.dsp.window.fullscreen({{ mode = 'maximized', window = '{window}' }})");
        if hypr(&sock, &lua).map(|r| r.trim() == "ok").unwrap_or(false) {
            return;
        }
        if hypr(&sock, "dispatch fullscreen 1").map(|r| r.trim() == "ok").unwrap_or(false) {
            return;
        }
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(now));
}

/// What the system says a file is: by its name and its content (the app that
/// opens it is chosen from that), then by its content alone. Nothing for
/// what is not a plain file.
fn kinds_of(path: &std::path::Path) -> Option<(String, String)> {
    use gtk::gio::{self, prelude::FileExt};
    use std::io::Read;
    let info = gio::File::for_path(path).query_info("standard::type,standard::content-type", gio::FileQueryInfoFlags::NOFOLLOW_SYMLINKS, gio::Cancellable::NONE).ok()?;
    if info.file_type() != gio::FileType::Regular {
        return None;
    }
    let mut head = Vec::new();
    std::fs::File::open(path).ok()?.take(64 * 1024).read_to_end(&mut head).ok()?;
    let (inside, _) = gio::content_type_guess(None::<&std::path::Path>, head.as_slice());
    Some((info.content_type()?.to_string(), inside.to_string()))
}

/// A finished download was clicked: it opens when it is a document, a
/// picture, sound, video or an archive (see `guard::opens_on_click`); any
/// other file is shown in its folder, so that nothing downloaded runs at a
/// click.
///
/// It goes straight to the application the system has for the type that was
/// just checked. (Not through xdg-open, nor GIO's "open this file", which in
/// a Flatpak hands it to the desktop: each works the type out once more, by
/// rules of its own.) None that shows such a file, as from inside a Flatpak,
/// where the computer's applications are not seen: it is shown in its folder.
pub fn open_download(path: &std::path::Path) {
    use gtk::gio::{self, prelude::AppInfoExt};
    let opened = checked_kind(path).and_then(|kind| application_for(&kind)).is_some_and(|app| app.launch(&[gio::File::for_path(path)], gio::AppLaunchContext::NONE).is_ok());
    if !opened {
        show_file(path);
    }
}

/// The type of a download that opens at a click (nothing for the others).
fn checked_kind(path: &std::path::Path) -> Option<String> {
    kinds_of(path).filter(|(kind, inside)| crate::guard::opens_on_click(path, kind, inside)).map(|(kind, _)| kind)
}

/// The application chosen for this type of file, when it is one that shows
/// files (see `guard::takes_downloads`).
fn application_for(kind: &str) -> Option<gtk::gio::AppInfo> {
    use gtk::gio::prelude::AppInfoExt;
    let app = gtk::gio::AppInfo::default_for_type(kind, false)?;
    let me = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_string_lossy().to_string())).unwrap_or_default();
    crate::guard::takes_downloads(&app.commandline()?.to_string_lossy(), &me).then_some(app)
}

/// Open a folder in the file manager.
pub fn open_folder(dir: &std::path::Path) {
    let _ = Command::new("xdg-open").arg(dir).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
}

/// Show a file in the file manager, chosen in its folder (the freedesktop
/// FileManager1 service: Files, Nautilus, Dolphin…); where none answers, its
/// folder opens.
pub fn show_file(path: &std::path::Path) {
    use gtk::glib::prelude::*;
    let folder = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| path.to_path_buf());
    let uri = gtk::gio::prelude::FileExt::uri(&gtk::gio::File::for_path(path)).to_string();
    gtk::gio::bus_get(gtk::gio::BusType::Session, None::<&gtk::gio::Cancellable>, move |bus| {
        let Ok(bus) = bus else { return open_folder(&folder) };
        bus.call(
            Some("org.freedesktop.FileManager1"),
            "/org/freedesktop/FileManager1",
            "org.freedesktop.FileManager1",
            "ShowItems",
            Some(&(vec![uri], "").to_variant()),
            None,
            gtk::gio::DBusCallFlags::NONE,
            20_000,
            None::<&gtk::gio::Cancellable>,
            move |answer| {
                if answer.is_err() {
                    open_folder(&folder);
                }
            },
        );
    });
}

/// The system's settings, where the date and the time are set.
pub fn open_date_settings() {
    for (program, args) in [("grassfield-settings", &["--section=datetime"][..]), ("gnome-control-center", &["datetime"]), ("systemsettings", &["kcm_clock"]), ("cinnamon-settings", &["calendar"])] {
        if Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn().is_ok() {
            return;
        }
    }
}

/// Minimise button: put the window away.
pub fn minimize(ctx: &egui::Context) {
    if hypr_socket().is_some() && std::path::Path::new("/usr/share/grassfield/shell").exists() {
        // the desktop's own "minimize" (it acts on the active window: this one)
        let ok = Command::new("env")
            .args(["-u", "QS_CONFIG_PATH", "-u", "QS_CONFIG_NAME", "-u", "QS_MANIFEST", "qs", "ipc", "-p", "/usr/share/grassfield/shell", "call", "windows", "minimize"])
            .spawn()
            .is_ok();
        if ok {
            return;
        }
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
}

/// Follow the mouse while an edge is dragged. `sx`/`sy`: -1 left/top edge, 1 right/bottom, 0 untouched.
fn begin_resize(sx: i64, sy: i64) -> bool {
    if NATIVE.load(Ordering::SeqCst) {
        return false;
    }
    let Some(sock) = hypr_socket() else { return false };
    if RESIZING.swap(true, Ordering::SeqCst) {
        return true;
    }
    let window = this_window(&sock);
    std::thread::Builder::new()
        .name("sanaga-resize".into())
        .spawn(move || {
            let start_cursor = hypr(&sock, "cursorpos").and_then(|c| two_ints(&c));
            let (Some((cx0, cy0)), Some(((x0, y0), (w0, h0)))) = (start_cursor, window_geom(&sock, &window)) else {
                RESIZING.store(false, Ordering::SeqCst);
                return;
            };
            let mut last = (x0, y0, w0, h0);
            while RESIZING.load(Ordering::SeqCst) {
                if let Some((cx, cy)) = hypr(&sock, "cursorpos").and_then(|c| two_ints(&c)) {
                    let w = (w0 + sx * (cx - cx0)).max(MIN_W);
                    let h = (h0 + sy * (cy - cy0)).max(MIN_H);
                    let x = if sx < 0 { x0 + w0 - w } else { x0 };
                    let y = if sy < 0 { y0 + h0 - h } else { y0 };
                    let next = (x, y, w, h);
                    if next != last {
                        if (w, h) != (last.2, last.3) {
                            let _ = hypr(&sock, &format!("dispatch hl.dsp.window.resize({{ x = {w}, y = {h}, exact = true, window = '{window}' }})"));
                        }
                        let _ = hypr(&sock, &format!("dispatch hl.dsp.window.move({{ x = {x}, y = {y}, window = '{window}' }})"));
                        last = next;
                    }
                }
                // ~60 updates a second: smooth without flooding the window with size changes
                std::thread::sleep(Duration::from_millis(16));
            }
        })
        .ok();
    true
}

/// True when the desktop itself resizes windows from their borders
/// (Hyprland's `resize_on_border`): its own resizing follows the mouse
/// directly and is smoother than Sanaga asking for each new size.
fn desktop_resizes_borders() -> bool {
    static ANSWER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ANSWER.get_or_init(|| {
        let Some(sock) = hypr_socket() else { return false };
        hypr(&sock, "j/getoption general:resize_on_border")
            .map(|o| {
                let o = o.replace([' ', '\n'], "");
                o.contains("\"bool\":true") || o.contains("\"int\":1")
            })
            .unwrap_or(false)
    })
}

/// Without a system title bar the window's edges resize it.
pub fn resize_edges(ctx: &egui::Context) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if MAXIMIZED.load(Ordering::SeqCst) || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    if desktop_resizes_borders() {
        return;
    }
    let r = ctx.content_rect();
    let e = 6.0;
    let edges = [
        (Rect::from_min_max(r.left_top(), pos2(r.left() + e * 2.0, r.top() + e * 2.0)), D::NorthWest, C::ResizeNorthWest, (-1, -1)),
        (Rect::from_min_max(pos2(r.right() - e * 2.0, r.top()), pos2(r.right(), r.top() + e * 2.0)), D::NorthEast, C::ResizeNorthEast, (1, -1)),
        (Rect::from_min_max(pos2(r.left(), r.bottom() - e * 2.0), pos2(r.left() + e * 2.0, r.bottom())), D::SouthWest, C::ResizeSouthWest, (-1, 1)),
        (Rect::from_min_max(pos2(r.right() - e * 2.0, r.bottom() - e * 2.0), r.right_bottom()), D::SouthEast, C::ResizeSouthEast, (1, 1)),
        (Rect::from_min_max(r.left_top(), pos2(r.right(), r.top() + e)), D::North, C::ResizeNorth, (0, -1)),
        (Rect::from_min_max(pos2(r.left(), r.bottom() - e), r.right_bottom()), D::South, C::ResizeSouth, (0, 1)),
        (Rect::from_min_max(r.left_top(), pos2(r.left() + e, r.bottom())), D::West, C::ResizeWest, (-1, 0)),
        (Rect::from_min_max(pos2(r.right() - e, r.top()), r.right_bottom()), D::East, C::ResizeEast, (1, 0)),
    ];
    let Some(p) = ctx.pointer_hover_pos() else { return };
    for (rect, dir, cursor, (sx, sy)) in edges {
        if rect.contains(p) {
            ctx.set_cursor_icon(cursor);
            if ctx.input(|i| i.pointer.primary_pressed()) && !begin_resize(sx, sy) {
                ctx.send_viewport_cmd(egui::ViewportCommand::BeginResize(dir));
            }
            break;
        }
    }
}

// (.desktop escaping: see guard.rs, testable without GTK)
pub use crate::guard::{desktop_value, exec_arg};

#[cfg(test)]
mod tests {
    /// The files themselves, as the system reads them: the names a click never
    /// opens, and the contents that are not what the name says.
    #[test]
    fn a_click_opens_a_download_that_is_what_its_name_says() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("sanaga-opens-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let opens_on_click = |path: &std::path::Path| super::checked_kind(path).is_some();
        let opens = |name: &str, content: &[u8]| {
            let path = dir.join(name);
            std::fs::write(&path, content).unwrap();
            opens_on_click(&path)
        };
        let pdf = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n1 0 obj\n".as_slice();
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x02\0\0\0".as_slice();
        let zip = b"PK\x03\x04\x14\0\0\0\0\0\0\0!\0".as_slice();
        let program = b"MZ\x90\0\x03\0\0\0\x04\0\0\0\xff\xff\0\0".as_slice();
        let script = b"#!/bin/sh\necho bonjour\n".as_slice();
        for (name, content) in [("rapport.pdf", pdf), ("Photo.PNG", png), ("archive.zip", zip), ("lisez-moi.txt", b"Bonjour a tous.\n".as_slice())] {
            assert!(opens(name, content), "{name}: {:?}", super::kinds_of(&dir.join(name)));
        }
        for ext in ["exe", "scr", "com", "cpl", "lnk", "bat", "cmd", "vbs", "vbe", "wsf", "hta", "reg", "jnlp", "jar", "msi", "tout-autre"] {
            for content in [program, script, pdf, zip] {
                assert!(!opens(&format!("facture.{ext}"), content), "{ext}");
            }
        }
        for (name, content) in [("facture.pdf", program), ("facture2.pdf", script), ("photo2.png", script), ("notes.txt", script), ("facture", pdf), ("vide.pdf", b"".as_slice())] {
            assert!(!opens(name, content), "{name}: {:?}", super::kinds_of(&dir.join(name)));
        }
        // a link, a folder, a file that may run: never opened either
        std::os::unix::fs::symlink(dir.join("rapport.pdf"), dir.join("lien.pdf")).unwrap();
        std::fs::create_dir(dir.join("dossier.pdf")).unwrap();
        assert!(!opens_on_click(&dir.join("lien.pdf")) && !opens_on_click(&dir.join("dossier.pdf")));
        std::fs::set_permissions(dir.join("rapport.pdf"), std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!opens_on_click(&dir.join("rapport.pdf")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Java program under the name of an archive or of a document: other
    /// tools name it by what they find in it, the system by its name.
    const JAR: &[u8] = b"PK\x03\x04\x14\0\x08\x08\x08\0\0\0\x21\0\0\0\0\0\0\0\0\0\0\0\0\0\x09\0\x04\0META-INF/\xfe\xca\0\0";

    /// (Started by the test after it, in a session that has its own
    /// applications: GIO reads the session's folders once per process.)
    #[test]
    #[ignore = "run by a_download_opens_with_the_application_of_its_checked_type"]
    fn in_a_session_of_its_own() {
        let Some(dir) = std::env::var_os("SANAGA_TEST_SESSION").map(PathBuf::from) else { return };
        let app = |kind: &str| application_for(kind).and_then(|a| gtk::gio::prelude::AppInfoExt::id(&a)).map(|id| id.to_string());
        assert_eq!(app("application/zip").as_deref(), Some("viewer.desktop"));
        assert_eq!(app("application/pdf").as_deref(), Some("viewer.desktop"));
        // (chosen for that type, but not for a download; and a type without any)
        for kind in ["application/java-archive", "text/plain", "image/png", "audio/mpeg", "text/csv", "application/x-lz4"] {
            assert_eq!(app(kind), None, "{kind}");
        }
        for name in ["photos.zip", "report.docx"] {
            let path = dir.join(name);
            std::fs::write(&path, JAR).unwrap();
            open_download(&path);
            let told = dir.join("opened");
            let since = std::time::Instant::now();
            while !told.exists() && since.elapsed().as_secs() < 20 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            assert_eq!(std::fs::read_to_string(&told).unwrap_or_default(), format!("viewer {}\n", path.display()));
            std::fs::remove_file(&told).unwrap();
        }
    }

    #[test]
    fn a_download_opens_with_the_application_of_its_checked_type() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("sanaga-session-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let entries = dir.join("data/applications");
        for d in [&entries, &dir.join("bin"), &dir.join("config"), &dir.join("system")] {
            std::fs::create_dir_all(d).unwrap();
        }
        // the system's list of types, and none of its applications
        std::os::unix::fs::symlink("/usr/share/mime", dir.join("system/mime")).unwrap();
        let mut chosen = String::from("[Default Applications]\n");
        for (name, kinds) in [
            ("viewer", &["application/zip", "application/pdf", "application/vnd.openxmlformats-officedocument.wordprocessingml.document"][..]),
            ("java", &["application/java-archive", "application/x-java-archive"]),
            ("sh", &["text/plain", "text/csv"]),
            ("sanaga", &["image/png"]),
            ("wine", &["audio/mpeg"]),
        ] {
            // each stand-in only writes that it was called, and with what
            let program = dir.join("bin").join(name);
            std::fs::write(&program, format!("#!/bin/sh\necho \"{name} $*\" > \"{0}/new\" && mv \"{0}/new\" \"{0}/opened\"\n", dir.display())).unwrap();
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
            let list: String = kinds.iter().map(|k| format!("{k};")).collect();
            std::fs::write(entries.join(format!("{name}.desktop")), format!("[Desktop Entry]\nType=Application\nName={name}\nExec={} %f\nMimeType={list}\n", program.display())).unwrap();
            kinds.iter().for_each(|k| chosen.push_str(&format!("{k}={name}.desktop\n")));
        }
        std::fs::write(dir.join("config/mimeapps.list"), chosen).unwrap();
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["desktop::tests::in_a_session_of_its_own", "--exact", "--ignored"])
            .env("SANAGA_TEST_SESSION", &dir)
            .env("HOME", &dir)
            .env("XDG_DATA_HOME", dir.join("data"))
            .env("XDG_CONFIG_HOME", dir.join("config"))
            .env("XDG_DATA_DIRS", dir.join("system"))
            .env("XDG_CONFIG_DIRS", dir.join("system"))
            .env("XDG_CURRENT_DESKTOP", "Test")
            .env("WAYLAND_DISPLAY", "none")
            .env_remove("DISPLAY")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout).to_string() + &String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Two windows of one Sanaga (process 4242) and one of another program,
    /// as `hyprctl clients -j` lists them.
    const CLIENTS: &str = r#"[{
    "address": "0x55d0aa10",
    "mapped": true,
    "at": [10, 20],
    "size": [1280, 800],
    "class": "sanaga",
    "pid": 4242,
    "fullscreen": 0
},{
    "address": "0x55d0bb20",
    "at": [300, 40],
    "size": [900, 700],
    "class": "kitty",
    "pid": 777,
    "fullscreen": 0
},{
    "address": "0x55d0cc30",
    "at": [1400, 60],
    "size": [1000, 600],
    "class": "sanaga",
    "pid": 4242,
    "fullscreen": 0
}]"#;

    #[test]
    fn the_window_in_use_is_named_by_its_address() {
        // the window in use is one of this Sanaga's: its address
        let active = "{\n    \"address\": \"0x55d0cc30\",\n    \"at\": [1400, 60],\n    \"pid\": 4242,\n    \"fullscreen\": 0\n}";
        assert_eq!(super::own_window(active, 4242).as_deref(), Some("address:0x55d0cc30"));
        // another program's window, or nothing readable: not ours
        assert_eq!(super::own_window(active, 777), None);
        assert_eq!(super::own_window("{}", 4242), None);
        assert_eq!(super::own_window("{\"address\": \"; rm -rf\", \"pid\": 4242,}", 4242), None);
        // each window of the process is found, and the right one described
        assert_eq!(super::own_windows(CLIENTS, 4242), ["address:0x55d0aa10", "address:0x55d0cc30"]);
        assert!(super::own_windows(CLIENTS, 1).is_empty());
        let second = super::window_in(CLIENTS, "address:0x55d0cc30").unwrap();
        assert!(second.contains("[1400, 60]") && !second.contains("[10, 20]"));
        // by process alone: the first one (as before)
        assert!(super::window_in(CLIENTS, "pid:4242").unwrap().contains("[10, 20]"));
        assert!(super::window_in(CLIENTS, "address:0xdead").is_none());
    }

    use super::*;

    #[test]
    fn reads_compositor_answers() {
        assert_eq!(two_ints("3850, 636"), Some((3850, 636)));
        assert_eq!(two_ints("-12, 40\n"), Some((-12, 40)));
        let list = r#"[{"address": "0x1", "at": [10, 20], "pid": 7, "x": 1}, {"address": "0x2", "at": [5060, -35], "size": [1280, 800], "pid": 42, "y": 2}]"#;
        let obj = list.split("\"address\":").find(|o| o.contains("\"pid\": 42,")).unwrap();
        assert_eq!(two_ints(obj.split("\"at\":").nth(1).unwrap().split(']').next().unwrap()), Some((5060, -35)));
    }

    #[test]
    fn live_window_position_if_on_hyprland() {
        // Only meaningful on a Hyprland desktop; elsewhere there's no socket.
        if let Some(sock) = hypr_socket() {
            assert!(hypr(&sock, "cursorpos").and_then(|c| two_ints(&c)).is_some());
        }
    }
}
