//! Sanaga's security rules that need neither GTK nor WebKit (only std,
//! `url`, `percent-encoding` and `libc`): download names and marks, the
//! checks on page messages, .desktop escaping, the single-instance socket's
//! limits, private folders and permissions. Kept apart so they can be tested
//! anywhere: `tools/guard-tests` builds this file on its own.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

// ---------------------------------------------------------------- the site of an address

/// The address of a site's page, taken apart.
#[derive(Debug, Clone, PartialEq)]
pub struct Parts {
    /// "https", in small letters.
    pub scheme: String,
    /// "www.site.example", in small letters, "[::1]" (never empty).
    pub host: String,
    /// The port, when it is not the scheme's own.
    pub port: Option<u16>,
    /// What comes after: the path, the query, the #fragment.
    pub rest: String,
}

/// An address taken apart, when it is a site's: None for a file of this
/// computer, `about:blank`, a `data:` address. A page made by a site
/// ("blob:https://…") is of that site.
///
/// The engine opens names that the `url` crate does not read (a part that
/// starts with `xn--` and stands for no letters): such an address is cut at
/// the same places by hand. Every reader of a site's name goes through here:
/// a name is a name, never a whole address, and two sites never have the same.
pub fn parts_of(address: &str) -> Option<Parts> {
    let address = address.trim_start();
    let address = address.strip_prefix("blob:").unwrap_or(address);
    if let Ok(u) = url::Url::parse(address) {
        let host = u.host_str().filter(|h| !h.is_empty())?.to_string();
        let mut rest = u.path().to_string();
        for (mark, more) in [('?', u.query()), ('#', u.fragment())] {
            if let Some(more) = more {
                rest.push(mark);
                rest.push_str(more);
            }
        }
        return Some(Parts { scheme: u.scheme().to_string(), host, port: u.port(), rest });
    }
    let (scheme, after) = address.split_once("://")?;
    let scheme = scheme.to_ascii_lowercase();
    if scheme.is_empty() || scheme == "file" || !scheme.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let (site, rest) = after.split_at(after.find(['/', '?', '#', '\\']).unwrap_or(after.len()));
    // (not the user name before it, which a page can choose)
    let site = site.rsplit('@').next().unwrap_or("");
    let (name, port) = match site.find(']').filter(|_| site.starts_with('[')) {
        Some(end) => (&site[..=end], site[end + 1..].strip_prefix(':')),
        None => site.split_once(':').map_or((site, None), |(name, port)| (name, Some(port))),
    };
    let host: String = name.chars().take_while(|c| !c.is_whitespace() && !c.is_control()).collect::<String>().to_lowercase();
    if host.is_empty() {
        return None;
    }
    let usual = match scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        _ => None,
    };
    let port = port.and_then(|p| p.parse().ok()).filter(|p| Some(*p) != usual);
    Some(Parts { scheme, host, port, rest: rest.to_string() })
}

/// "https://www.site.example/x" → "www.site.example" (empty when the
/// address is no site's: see `parts_of`).
pub fn host_of(uri: &str) -> String {
    parts_of(uri).map(|p| p.host).unwrap_or_default()
}

/// Where a page is from, as its `location.origin` says it:
/// "https://site.example:8443", "file://" for a file of this computer, and
/// nothing for a page of no site (`about:blank`, a `data:` address): such
/// pages are not one site together, what is kept for one is not another's.
pub fn origin_of(uri: &str) -> String {
    if uri.trim_start().get(..5).is_some_and(|s| s.eq_ignore_ascii_case("file:")) {
        return "file://".into();
    }
    match parts_of(uri).filter(|p| matches!(p.scheme.as_str(), "http" | "https" | "ftp" | "ws" | "wss")) {
        Some(Parts { scheme, host, port: Some(port), .. }) => format!("{scheme}://{host}:{port}"),
        Some(Parts { scheme, host, .. }) => format!("{scheme}://{host}"),
        None => String::new(),
    }
}

/// Can a page at `from` be at `to` without another one being loaded (its
/// scripts moved it, or a #fragment)? Only inside its own site; a page of no
/// site keeps its address, up to what follows the path.
fn same_page_site(from: &str, to: &str) -> bool {
    match (parts_of(from), parts_of(to)) {
        (Some(a), Some(b)) => (a.scheme, a.host, a.port) == (b.scheme, b.host, b.port),
        (None, None) => {
            let path = |a: &str| a.split(['?', '#']).next().unwrap_or("").to_string();
            !from.is_empty() && path(from) == path(to)
        }
        _ => false,
    }
}

/// Whose address a tab says: the one of the page on its screen, whatever is
/// on its way there. While a page is asked for, the engine already gives
/// that one's address, and the page before it stays on the screen, in use,
/// until the other one answers.
///
/// The address the person asked for (typed, a favourite…) can be said in the
/// address bar meanwhile, never as the one of the page shown: `asked`. It is
/// over as soon as the load on its way is not that very one any more.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Shown {
    /// The page on the screen (empty: none was ever shown).
    page: String,
    /// What the person asked for, while its load is on its way.
    asked: Option<String>,
    /// The same, when that load just ended without a page: Sanaga may ask
    /// for it once more (`again`).
    ended: Option<String>,
    /// The address Sanaga gave the engine, until the engine starts to load
    /// it (empty: the page itself again, or one of its history).
    sent: Option<String>,
    /// A load has started, and no page has answered yet.
    coming: bool,
    /// Nothing will come, though the engine still says so (`stays`).
    given_up: bool,
}

impl Shown {
    /// The address of the page on the screen.
    pub fn page(&self) -> &str {
        &self.page
    }

    /// The address the person asked for, while it is on its way.
    pub fn asked(&self) -> Option<&str> {
        self.asked.as_deref()
    }

    /// Something is on its way to the tab.
    pub fn awaits(&self) -> bool {
        self.coming || self.sent.is_some()
    }

    /// Sanaga is about to load an address: the person's (`by_person`: said
    /// in the address bar meanwhile), or not. `sends` follows.
    pub fn asks(&mut self, address: &str, by_person: bool) {
        self.asked = by_person.then(|| address.to_string());
        self.ended = None;
        self.given_up = false;
    }

    /// Sanaga gives this address to the engine: the one asked for, or
    /// another in its place (https first). Empty: a reload, back, forward.
    pub fn sends(&mut self, address: &str) {
        self.sent = Some(address.to_string());
    }

    /// What was asked for just ended without a page, and Sanaga asks for it
    /// once more (http instead of https…). `sends` follows.
    pub fn again(&mut self) {
        self.asked = self.asked.take().or(self.ended.take());
    }

    /// The person stays on the page: what they asked for will not come,
    /// though the engine goes on saying its address.
    pub fn stays(&mut self) {
        *self = Shown { page: std::mem::take(&mut self.page), given_up: true, ..Default::default() };
    }

    /// A load starts in the tab, and the engine says `uri`. The address
    /// asked for goes on being said for its own load only, once: not for one
    /// the page starts meanwhile, be it to the same address.
    pub fn starts(&mut self, uri: &str) {
        let ours = self.sent.take().is_some_and(|sent| !sent.is_empty() && same_form(&sent) == same_form(uri));
        if !ours {
            self.asked = None;
        }
        self.ended = None;
        self.given_up = false;
        self.coming = true;
    }

    /// A page answers and takes the screen. The engine says `uri`; `made_of`
    /// is the address of what it was made from, when it is known. (When the
    /// person asks for another address at that very moment, the engine says
    /// that one already.)
    pub fn answers(&mut self, uri: &str, made_of: Option<&str>) {
        let other = self.sent.as_ref().is_some_and(|sent| !sent.is_empty() && same_form(sent) == same_form(uri));
        self.page = match made_of.filter(|m| other && !m.is_empty()) {
            Some(own) => own.to_string(),
            None => uri.to_string(),
        };
        self.coming = false;
        self.ended = None;
        if self.sent.is_none() {
            self.asked = None;
        }
    }

    /// The engine says `uri`, outside of a page that answers: the page moved
    /// by itself (its scripts, a #fragment), or nothing is on its way any
    /// more (`loading` is false: it failed, was stopped, became a file).
    /// True when the page on the screen has another address than before.
    pub fn settles(&mut self, uri: &str, loading: bool) -> bool {
        if loading {
            // (an address on its way is not the page's)
            if self.awaits() || self.given_up || !same_page_site(&self.page, uri) {
                return false;
            }
        } else {
            if self.asked.is_some() {
                self.ended = self.asked.take();
            }
            self.sent = None;
            self.coming = false;
            self.given_up = false;
        }
        if uri.is_empty() || uri == self.page {
            return false;
        }
        self.page = uri.to_string();
        true
    }
}

// ---------------------------------------------------------------- downloads

/// The extensions the desktop treats as programs or services: a download
/// with one of them gets ".download" added, so opening it never runs it.
const INERT_EXTENSIONS: [&str; 9] = ["desktop", "service", "socket", "timer", "path", "mount", "automount", "target", "directory"];

/// The files a click on a finished download opens, by the end of their name:
/// documents, pictures, sound, video and archives. Every other one is shown
/// in its folder, where the file manager asks before anything runs — a list
/// of what is dangerous would always miss some (another system's programs,
/// which a compatibility layer or a virtual machine may run).
const OPENED_EXTENSIONS: &[&str] = &[
    "pdf", "epub", "djvu", "txt", "md", "csv", "tsv", "rtf", "odt", "ods", "odp", "odg", "doc", "docx", "xls", "xlsx", "ppt", "pptx", // documents
    "png", "jpg", "jpeg", "jpe", "jfif", "gif", "webp", "avif", "heic", "heif", "bmp", "tif", "tiff", "ico", "svg", "jxl", // pictures
    "mp3", "ogg", "oga", "opus", "flac", "wav", "m4a", "aac", "wma", "aif", "aiff", // sound
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "ogv", "mpg", "mpeg", "wmv", "3gp", // video
    "zip", "7z", "rar", "tar", "gz", "tgz", "bz2", "tbz2", "xz", "txz", "zst", "lz", "lzma", "lz4", // archives
];

/// The content types of those files, other than pictures, sound and video.
const OPENED_TYPES: &[&str] = &[
    "application/pdf",
    "application/epub+zip",
    "text/plain",
    "text/markdown",
    "text/x-markdown",
    "text/csv",
    "text/tab-separated-values",
    "text/rtf",
    "application/rtf",
    "application/vnd.oasis.opendocument.text",
    "application/vnd.oasis.opendocument.spreadsheet",
    "application/vnd.oasis.opendocument.presentation",
    "application/vnd.oasis.opendocument.graphics",
    "application/msword",
    "application/vnd.ms-excel",
    "application/vnd.ms-powerpoint",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    "application/vnd.openxmlformats-officedocument.presentationml.presentation",
    "application/ogg",
    "application/x-matroska",
    "application/vnd.ms-asf",
    "application/zip",
    "application/x-7z-compressed",
    "application/vnd.rar",
    "application/x-rar",
    "application/x-rar-compressed",
    "application/x-tar",
    "application/gzip",
    "application/x-gzip",
    "application/x-compressed-tar",
    "application/x-bzip",
    "application/x-bzip2",
    "application/x-bzip-compressed-tar",
    "application/x-bzip2-compressed-tar",
    "application/x-xz",
    "application/x-xz-compressed-tar",
    "application/zstd",
    "application/x-zstd-compressed-tar",
    "application/x-lzip",
    "application/x-lzip-compressed-tar",
    "application/x-lzma",
    "application/x-lzma-compressed-tar",
    "application/x-lz4",
    "application/x-lz4-compressed-tar",
    "application/x-compress",
];

/// A content type of the list above. (Not the lists of sounds and videos to
/// play: they name other files.)
fn is_opened_type(kind: &str) -> bool {
    let kind = kind.to_ascii_lowercase();
    let media = ["image/", "audio/", "video/"].iter().any(|k| kind.starts_with(k)) && !kind.contains("url") && !kind.contains("scpls");
    media || OPENED_TYPES.contains(&kind.as_str())
}

/// May a click on a finished download open it? Only when its name, the type
/// the system gives it (`kind`: the app that opens is chosen from it) and
/// what is in it (`inside`: its type by its content alone) all say a
/// document, a picture, sound, video or an archive. A content nothing
/// recognises says nothing against the two others.
pub fn opens_on_click(path: &Path, kind: &str, inside: &str) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    let (stem, ext) = split_ext(&name);
    // (a system's package is an archive by its last extension)
    let package = stem.ends_with(".pkg") || stem.ends_with(".pkg.tar");
    let unknown = matches!(inside, "application/octet-stream" | "application/x-ole-storage");
    OPENED_EXTENSIONS.contains(&ext.trim_start_matches('.')) && !package && is_opened_type(kind) && (unknown || is_opened_type(inside)) && !is_executable(path)
}

/// Programs that run the file they are given (or what is inside it), and
/// those that only look for another application to give it to.
const RUNNERS: [&str; 4] = [
    // languages
    "java javaw javaws jexec jarwrapper dotnet mono python pypy perl ruby node nodejs deno bun lua luajit php tclsh wish rscript jshell groovy",
    // shells
    "sh bash dash ash zsh fish ksh mksh csh tcsh nu elvish xonsh pwsh busybox",
    // another system's programs (Wine's own: see below)
    "proton umu-run bottles bottles-cli com.usebottles.bottles lutris playonlinux crossover cxrun cxstart dosbox dosbox-x dosbox-staging",
    // openers
    "xdg-open gio kde-open kioclient exo-open gnome-open gvfs-open run-mailcap mimeopen mimeo handlr handlr-regex rifle gtk-launch dex",
];

/// May a finished download be given to the application started with `exec`
/// (the command of its desktop entry)? Not to a program that runs files, nor
/// to one that would choose an application again, nor back to Sanaga (`me`:
/// the name of its program), which would download it once more.
pub fn takes_downloads(exec: &str, me: &str) -> bool {
    let runner = |name: &str| RUNNERS.iter().any(|line| line.split(' ').any(|r| r == name));
    let me = me.to_ascii_lowercase();
    let mut any = false;
    for word in exec.split(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | '=' | ';' | '|' | '&' | '(' | ')' | '$')) {
        let name = word.rsplit(['/', '\\']).next().unwrap_or("").to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        any = true;
        // ("python3.14", "kde-open5": the same programs with their version)
        let plain = name.trim_end_matches(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-'));
        let itself = matches!(name.as_str(), "sanaga" | "site.grassfield.sanaga") || name == me;
        if itself || name.starts_with("wine") || runner(&name) || runner(plain) {
            return false;
        }
    }
    any
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// Longest file name kept (in bytes; file systems allow 255).
const MAX_NAME: usize = 200;

/// Characters that change the direction of the text: they can make
/// "photo\u{202E}gpj.exe" look like "photoexe.jpg".
fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{061C}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// "name.ext" → ("name", ".ext"); a name without a dot (or starting with
/// one) has no extension.
fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    }
}

/// A safe name for a downloaded file, from the name WebKit or the site
/// suggests: percent-decoded, then only its last part (a "/" or "\" can
/// never choose another folder), without control or direction-changing
/// characters, without leading or trailing dots and spaces (no hidden
/// file, no ".."), not too long, and made inert when the desktop could run
/// it (.desktop, .service…).
pub fn safe_download_name(suggested: &str) -> String {
    let decoded = percent_encoding::percent_decode_str(suggested).decode_utf8_lossy();
    let base = decoded.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base.chars().filter(|c| !c.is_control()).map(|c| if is_bidi_control(c) { '_' } else { c }).collect();
    let mut name = cleaned.trim_matches(|c: char| c == '.' || c.is_whitespace()).to_string();
    if name.is_empty() {
        name = "telechargement".into();
    }
    if name.len() > MAX_NAME {
        let (stem, ext) = split_ext(&name);
        let ext = if ext.len() <= 16 { ext.to_string() } else { String::new() };
        let mut cut = MAX_NAME.saturating_sub(ext.len());
        while cut > 0 && !stem.is_char_boundary(cut.min(stem.len())) {
            cut -= 1;
        }
        name = format!("{}{ext}", &stem[..cut.min(stem.len())]);
    }
    let ext = split_ext(&name).1.trim_start_matches('.').to_ascii_lowercase();
    if INERT_EXTENSIONS.contains(&ext.as_str()) {
        name.push_str(".download");
    }
    name
}

/// A free place for `name` in `dir`: the name itself, else "name (2).ext",
/// "name (3).ext"… Anything already there counts as taken, even a link
/// pointing nowhere, and so do the names `taken` reserves (downloads that
/// have not created their file yet).
pub fn unique_path_with(dir: &Path, name: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let free = |p: &Path| std::fs::symlink_metadata(p).is_err() && !taken(p);
    let first = dir.join(name);
    if free(&first) {
        return first;
    }
    let (stem, ext) = split_ext(name);
    for n in 2..10_000 {
        let p = dir.join(format!("{stem} ({n}){ext}"));
        if free(&p) {
            return p;
        }
    }
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    dir.join(format!("{stem} ({stamp}){ext}"))
}

pub fn unique_path(dir: &Path, name: &str) -> PathBuf {
    unique_path_with(dir, name, |_| false)
}

/// An address as recorded with a downloaded file (the "where from" mark):
/// no user name or password, no #fragment, and not too long for an
/// extended attribute (a data: address keeps only its type). None when
/// there is nothing worth recording.
pub fn address_for_mark(url: &str) -> Option<String> {
    let mut u = url::Url::parse(url.trim()).ok()?;
    match u.scheme() {
        "about" | "javascript" => return None,
        "data" => {
            let head: String = url.trim().split([',', ';']).next().unwrap_or("data:").chars().take(128).collect();
            return Some(head);
        }
        _ => {}
    }
    let _ = u.set_username("");
    let _ = u.set_password(None);
    u.set_fragment(None);
    let mut s = u.to_string();
    if s.len() > 2048 {
        let mut cut = 2048;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
    }
    Some(s)
}

/// Mark a downloaded file with where it came from, as the freedesktop.org
/// convention says (`user.xdg.origin.url`, `user.xdg.referrer.url`): the
/// file manager reads them and asks before running a downloaded program.
/// Set on the opened file itself (never through a link).
#[cfg(target_os = "linux")]
pub fn mark_download(path: &Path, origin: &str, referrer: &str) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let mut result = Ok(());
    for (name, value) in [(c"user.xdg.origin.url", address_for_mark(origin)), (c"user.xdg.referrer.url", address_for_mark(referrer))] {
        let Some(value) = value else { continue };
        // SAFETY: a valid open descriptor, a NUL-terminated name, and a
        // buffer of `value.len()` bytes that lives through the call.
        let rc = unsafe { libc::fsetxattr(file.as_raw_fd(), name.as_ptr(), value.as_ptr().cast(), value.len(), 0) };
        if rc != 0 {
            result = Err(std::io::Error::last_os_error());
        }
    }
    result
}

#[cfg(not(target_os = "linux"))]
pub fn mark_download(_path: &Path, _origin: &str, _referrer: &str) -> std::io::Result<()> {
    Ok(())
}

/// What a file downloaded in a private tab says of where it comes from: the
/// Internet, and nothing more.
pub const UNNAMED_ORIGIN: &str = "about:internet";

/// Give a file downloaded in a private tab that neutral mark, in place of
/// the address the engine wrote in it. (Nothing is written when it is there
/// already.)
#[cfg(target_os = "linux")]
pub fn mark_download_unnamed(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let file = std::fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(std::io::Error::other("not a regular file"));
    }
    let (origin, referrer, neutral) = (c"user.xdg.origin.url", c"user.xdg.referrer.url", UNNAMED_ORIGIN.as_bytes());
    let mut now = [0u8; 32];
    // SAFETY: a valid open descriptor, NUL-terminated names, and buffers of
    // the lengths given that live through the calls.
    unsafe {
        libc::fremovexattr(file.as_raw_fd(), referrer.as_ptr());
        let n = libc::fgetxattr(file.as_raw_fd(), origin.as_ptr(), now.as_mut_ptr().cast(), now.len());
        if n == neutral.len() as isize && now[..neutral.len()] == *neutral {
            return Ok(());
        }
        if libc::fsetxattr(file.as_raw_fd(), origin.as_ptr(), neutral.as_ptr().cast(), neutral.len(), 0) != 0 {
            return Err(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
pub fn mark_download_unnamed(_path: &Path) -> std::io::Result<()> {
    Ok(())
}

/// The rule for downloads: they go straight to the Downloads folder
/// when the person just acted on the page and no other download used that
/// action; a site that starts a download by itself, or several at once,
/// must be allowed first (unless the person already allowed that site).
pub fn download_needs_ask(gesture_fresh: bool, gesture_used: bool, site_allowed: bool) -> bool {
    !site_allowed && (!gesture_fresh || gesture_used)
}

/// How long after the person's action a page may start its download.
pub const GESTURE_WINDOW: Duration = Duration::from_secs(10);

/// The address the person asked a tab for (typed, a favourite, a link they
/// clicked), from the moment they asked until a page answers. When a file
/// answers instead, it is the file they asked for: downloaded without a
/// question, however long the site took. A page that goes elsewhere by
/// itself meanwhile ends it: what comes then is not what the person asked.
///
/// A click in the page asks for an address when the tab itself goes there.
/// The engine does not say, of a click, whether it sends the tab or only a
/// frame of the page: the tab's own load, which follows at once, does
/// (`loads`). Without one the click counts for `GESTURE_WINDOW`, like any
/// other action in the page.
#[derive(Default, Debug, Clone, PartialEq)]
pub struct Asked {
    address: Option<String>,
    clicked: Option<(String, Instant)>,
}

impl Asked {
    /// The person opens `address`.
    pub fn by_person(address: &str) -> Self {
        Self { address: Some(same_form(address)), clicked: None }
    }

    /// The tab, or a frame in it, is about to go to `address`: by a click of
    /// the person's (`gesture`), or by the page itself. (Not where a site
    /// sends on what was asked: see `sent_on`.)
    pub fn goes_to(&mut self, address: &str, gesture: bool, now: Instant) {
        let address = same_form(address);
        if gesture {
            self.clicked = Some((address, now));
            return;
        }
        // (the page's own doing, even where a click sent a frame)
        self.clicked.take_if(|(clicked, _)| *clicked == address);
        if self.address.as_ref() != Some(&address) {
            self.address = None;
        }
    }

    /// The tab itself (not a frame) now loads `address`: when a click just
    /// asked for it, that is what the person asked this tab for.
    pub fn loads(&mut self, address: &str, now: Instant) {
        if self.just_clicked(&same_form(address), now) {
            self.address = self.clicked.take().map(|(address, _)| address);
        }
    }

    fn just_clicked(&self, address: &str, now: Instant) -> bool {
        self.clicked.as_ref().is_some_and(|(clicked, at)| clicked == address && now.saturating_duration_since(*at) <= GESTURE_WINDOW)
    }

    /// The site sends the tab on, or Sanaga itself asks for `address` in
    /// place of the one asked (https first, another identity): still what
    /// the person asked.
    pub fn sent_on(&mut self, address: &str) {
        if self.address.is_some() {
            self.address = Some(same_form(address));
        }
    }

    /// A page answered.
    pub fn answered(&mut self) {
        *self = Self::default();
    }

    /// What the tab was going to is a file: was it asked by the person?
    /// (Once.)
    pub fn take(&mut self) -> bool {
        self.address.take().is_some()
    }

    /// The file at `address` starts to download (a link that says so): was
    /// it asked by the person? (Once.)
    pub fn take_file(&mut self, address: &str, now: Instant) -> bool {
        let address = same_form(address);
        if self.just_clicked(&address, now) {
            self.clicked = None;
            return true;
        }
        self.address.as_ref() == Some(&address) && self.take()
    }
}

/// An address as the engine writes it, without its #fragment.
fn same_form(address: &str) -> String {
    let full = url::Url::parse(address).map(|u| u.to_string()).unwrap_or_else(|_| address.to_string());
    without_fragment(&full).to_string()
}

/// No Sanaga that checks the clock was built before that day (1 December
/// 2026, seconds since 1970).
const CLOCK_FLOOR: u64 = 1_796_083_200;

/// Can `now` be the date, for a Sanaga built at `built` (seconds since
/// 1970, as its file says)? Not before that day (a day is left for the time
/// zones), nor twenty years after. A Flatpak dates every file of an app
/// 1970, and some systems do the same with their packages: such a date says
/// nothing of when Sanaga was built, and the floor takes its place. (Taken
/// as it is, every certificate a site cannot prove was blamed on a clock
/// that is right.)
pub fn clock_is_wrong(now: u64, built: u64) -> bool {
    const DAY: u64 = 86_400;
    let built = built.max(CLOCK_FLOOR);
    now + DAY < built || now > built + 20 * 365 * DAY
}

/// The site named in "Allow downloads on …?": the page's, else the file's.
pub fn download_site(referrer: &str, uri: &str) -> String {
    let h = host_of(referrer);
    if !h.is_empty() {
        return h;
    }
    let h = host_of(uri);
    if !h.is_empty() {
        return h;
    }
    uri.split(':').next().unwrap_or("").to_string()
}

// ---------------------------------------------------------------- page messages

fn without_fragment(u: &str) -> &str {
    u.split('#').next().unwrap_or(u)
}

/// A message of Sanaga's page scripts ("address\nbody"): its body when it
/// comes from the page the view shows now (the #fragment may differ),
/// nothing when that page has navigated since.
pub fn message_body<'a>(msg: &'a str, current: &str) -> Option<&'a str> {
    let (from, body) = msg.split_once('\n')?;
    (!current.is_empty() && without_fragment(from) == without_fragment(current)).then_some(body)
}

/// A keyboard shortcut forwarded by the page script ("cs:t", ":f5"…).
pub fn is_shortcut_message(body: &str) -> bool {
    body.split_once(':').is_some_and(|(mods, key)| !key.is_empty() && mods.chars().all(|c| matches!(c, 'c' | 's' | 'a')))
}

/// A selector the element remover could have made (it becomes part of the
/// site's style sheet): short, one line, nothing that could end the rule.
pub fn plausible_selector(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.len() <= 512 && !s.chars().any(|c| c.is_control() || matches!(c, '{' | '}' | '<' | '@' | ';' | '\\'))
}

/// The ports no browser connects to over HTTP (the list of the Fetch
/// standard, which the engine follows): mail, shells, printers… A page
/// could otherwise make the browser speak to those services.
const RESTRICTED_PORTS: &[u16] = &[
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117, 119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512,
    513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636, 989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669,
    6679, 6697, 10080,
];

/// Is this a web address on a port browsers refuse? The engine then shows
/// an empty page without a word: Sanaga shows its own page that says why.
pub fn restricted_port(address: &str) -> bool {
    url::Url::parse(address).ok().filter(|u| matches!(u.scheme(), "http" | "https")).and_then(|u| u.port()).is_some_and(|p| RESTRICTED_PORTS.contains(&p))
}

/// The https address to try before an http one ("HTTPS first"), when there
/// is one worth trying: a site of the Internet named by its domain, on the
/// usual port. Not a computer of the home or the office (an address in
/// numbers, a single word, `.local`, `.lan`...), which rarely has https and
/// would only be slower to reach; not another port, where https does not
/// answer.
pub fn https_first(address: &str) -> Option<String> {
    let u = url::Url::parse(address.trim()).ok()?;
    if u.scheme() != "http" || u.port().is_some() || !u.username().is_empty() {
        return None;
    }
    let Some(url::Host::Domain(host)) = u.host() else { return None };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let last = host.rsplit('.').next().unwrap_or("");
    let local =
        !host.contains('.') || matches!(last, "local" | "localhost" | "lan" | "home" | "internal" | "intranet" | "corp" | "test" | "invalid" | "example" | "onion") || host.ends_with(".home.arpa");
    if local {
        return None;
    }
    Some(format!("https{}", &u.as_str()["http".len()..]))
}

/// The http address a page is asked at when its https one did not answer
/// (the other way round of `https_first`): only for the very address that
/// was tried, never for one a page redirected to.
pub fn http_instead(address: &str) -> Option<String> {
    let u = url::Url::parse(address.trim()).ok()?;
    (u.scheme() == "https" && u.port().is_none()).then(|| format!("http{}", &u.as_str()["https".len()..]))
}

/// What the settings say of the proxy pages go through.
#[derive(Debug, PartialEq, Eq, Clone)]
pub enum ProxyChoice {
    /// The one the system is set to use (or none).
    System,
    /// A direct connection, whatever the system says.
    Direct,
    /// This one: `http://host:3128`, `socks5://host:1080`...
    Custom(String),
}

/// The proxy named by the settings' text: "" the system's, "none" a direct
/// connection, else a proxy's address (a bare `host:port` is an http
/// proxy). `None`: not an address a proxy can have — nothing is sent
/// anywhere on a guess.
pub fn proxy_choice(setting: &str) -> Option<ProxyChoice> {
    let t = setting.trim();
    if t.is_empty() {
        return Some(ProxyChoice::System);
    }
    if t.eq_ignore_ascii_case("none") || t.eq_ignore_ascii_case("direct") {
        return Some(ProxyChoice::Direct);
    }
    let full = if t.contains("://") { t.to_string() } else { format!("http://{t}") };
    let u = url::Url::parse(&full).ok()?;
    let scheme = u.scheme();
    if !matches!(scheme, "http" | "socks" | "socks4" | "socks4a" | "socks5") {
        return None;
    }
    let host = u.host_str().filter(|h| !h.is_empty())?;
    // (the port is said: a proxy has no usual one)
    let port = u.port()?;
    let login = match (u.username(), u.password()) {
        ("", _) => String::new(),
        (user, Some(pass)) => format!("{user}:{pass}@"),
        (user, None) => format!("{user}@"),
    };
    Some(ProxyChoice::Custom(format!("{scheme}://{login}{host}:{port}")))
}

/// What was dropped on Sanaga's interface, as what to open: a web address
/// or a local file as it is, anything else as words to search for (`Err`).
/// Never one of Sanaga's own pages or commands: a page can start a drag
/// with any text, and the person only sees a link being moved.
pub fn dropped_item(text: &str) -> Option<Result<String, String>> {
    // (several addresses dropped as one text: one per line, comments with #)
    let t = text.trim();
    if t.is_empty() || t.len() > 8192 || t.starts_with('#') {
        return None;
    }
    if let Ok(u) = url::Url::parse(t) {
        if matches!(u.scheme(), "http" | "https" | "file") && !t.chars().any(|c| c.is_control()) {
            return Some(Ok(u.to_string()));
        }
    }
    // (a path of this computer)
    if t.starts_with('/') && !t.contains(['\n', '\r']) && Path::new(t).exists() {
        return Some(Ok(format!("file://{t}")));
    }
    let words: String = t.chars().map(|c| if c.is_control() { ' ' } else { c }).take(300).collect();
    Some(Err(words.trim().to_string()))
}

/// A link meant for another program of the computer (the mail program, the
/// phone, a torrent program): handed to the system when the person clicks
/// it. Only these few: any other scheme could start a program a page has
/// no business starting.
pub fn system_link(address: &str) -> bool {
    let scheme = address.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
    matches!(scheme.as_str(), "mailto" | "tel" | "sms" | "magnet") && address.len() < 8192 && !address.chars().any(|c| c.is_control())
}

/// May a link of a page be opened elsewhere by Sanaga (Ctrl+click, middle
/// click, "open in a private tab")? Web addresses only, or a local file from
/// a local page: never Sanaga's own pages, scripts or other schemes.
pub fn link_may_open_elsewhere(link: &str, page: &str) -> bool {
    let scheme = |u: &str| url::Url::parse(u).ok().map(|x| x.scheme().to_string()).or_else(|| parts_of(u).map(|p| p.scheme)).unwrap_or_default();
    match scheme(link).as_str() {
        "http" | "https" => true,
        "file" => scheme(page) == "file",
        _ => false,
    }
}

/// Identity providers whose sign-in frames ("Sign in with Google"…) may use
/// their cookies inside the page they are on without asking (Storage
/// Access, after a click in the frame), so signing in through them works.
/// Social networks (Facebook, X, LinkedIn…) are not on the list: their
/// frames are everywhere and follow people from site to site, so the person
/// is asked, as in Safari. Each profile, container and private session keeps
/// its own cookies: a grant never crosses them.
const SIGN_IN_PROVIDERS: [&str; 7] = ["google.com", "apple.com", "microsoftonline.com", "live.com", "microsoft.com", "auth0.com", "okta.com"];

pub fn sign_in_provider(domain: &str) -> bool {
    let d = domain.trim_start_matches('.').to_ascii_lowercase();
    SIGN_IN_PROVIDERS.iter().any(|p| d == *p || d.ends_with(&format!(".{p}")))
}

// ---------------------------------------------------------------- .desktop entries

/// One argument of a .desktop file's Exec key, as the Desktop Entry
/// specification wants it: in double quotes, with a backslash before `"`,
/// `` ` ``, `$` and `\`, and `%` doubled (else it would be a field code);
/// then every backslash doubled again, because the whole value is also a
/// key-file string. Control characters (a line break would start a new
/// key) are dropped.
pub fn exec_arg(arg: &str) -> String {
    let mut quoted = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                quoted.push('\\');
                quoted.push(c);
            }
            '%' => quoted.push_str("%%"),
            c if c.is_control() => {}
            c => quoted.push(c),
        }
    }
    quoted.push('"');
    quoted.replace('\\', "\\\\")
}

/// A plain value of a .desktop file (Name=, Comment=, Icon=): one line, its
/// backslashes escaped.
pub fn desktop_value(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect::<String>().replace('\\', "\\\\")
}

// ---------------------------------------------------------------- single-instance socket

/// Largest message another launch may send, and how many it may send.
pub const MAX_MESSAGE: usize = 64 * 1024;
pub const MAX_LINES: usize = 64;
const RATE_MAX: usize = 20;
const RATE_WINDOW: Duration = Duration::from_secs(10);

/// Connections read at the same time, and how long one may take to send
/// its message.
pub const MAX_READERS: usize = 8;
pub const READ_DEADLINE: Duration = Duration::from_millis(500);

/// Read one message from another launch: at most `max` bytes, and all of it
/// before `deadline` (a slow or silent peer is dropped). None: too big, too
/// slow, or an error.
pub fn read_bounded(stream: &std::os::unix::net::UnixStream, max: usize, deadline: Duration) -> Option<Vec<u8>> {
    use std::io::Read;
    let end = Instant::now() + deadline;
    let mut reader = stream;
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let left = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?;
        reader.set_read_timeout(Some(left)).ok()?;
        match reader.read(&mut chunk) {
            Ok(0) => return Some(buf),
            Ok(n) => {
                buf.extend_from_slice(&chunk[..n]);
                if buf.len() > max {
                    return None;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
}

/// At most RATE_MAX messages in RATE_WINDOW: true when this one may pass.
pub fn allow_message(times: &mut std::collections::VecDeque<Instant>, now: Instant) -> bool {
    while times.front().is_some_and(|t| now.duration_since(*t) > RATE_WINDOW) {
        times.pop_front();
    }
    if times.len() >= RATE_MAX {
        return false;
    }
    times.push_back(now);
    true
}

/// What another launch of Sanaga may hand over: web addresses (http,
/// https, and file: for local pages opened from the file manager), text
/// without a scheme (it becomes an https address or a search), and
/// Sanaga's own flags. Anything else (javascript:, data:, sanaga://,
/// view-source:…) is dropped.
pub fn accept_forwarded(line: &str) -> Option<String> {
    let line = line.trim();
    if line.is_empty() || line.len() > 8192 || line.chars().any(|c| c.is_control()) {
        return None;
    }
    if line == "nouvelle-fenetre:" || line == "apercu:" {
        return Some(line.to_string());
    }
    for flag in ["lecteur:", "preview:"] {
        if let Some(rest) = line.strip_prefix(flag) {
            return accept_forwarded(rest).filter(|r| !r.ends_with(':')).map(|r| format!("{flag}{r}"));
        }
    }
    match url::Url::parse(line) {
        Ok(u) if matches!(u.scheme(), "http" | "https" | "file") => Some(line.to_string()),
        // "localhost:8080/x", "example.org:8443": a host and port typed
        // without a scheme (the parser takes the host for a scheme)
        Ok(u) if (u.scheme() == "localhost" || u.scheme().contains('.')) && line.get(u.scheme().len() + 1..).is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit())) => Some(line.to_string()),
        Ok(_) => None,
        // no scheme ("example.com", "fleuve du Cameroun"): looked up as typed
        Err(_) => Some(line.to_string()),
    }
}

// ---------------------------------------------------------------- private folders and files

/// $XDG_RUNTIME_DIR, when it is a real folder of this user's, closed to
/// everyone else (the place for sockets and short-lived private files).
pub fn runtime_dir() -> Option<PathBuf> {
    use std::os::unix::fs::MetadataExt;
    let d = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR")?);
    let m = std::fs::symlink_metadata(&d).ok()?;
    // SAFETY: getuid has no preconditions and cannot fail.
    let me = unsafe { libc::getuid() };
    (d.is_absolute() && m.is_dir() && m.uid() == me && m.mode() & 0o077 == 0).then_some(d)
}

/// A new, empty folder only this user can enter (mode 0700), removed when
/// dropped: in $XDG_RUNTIME_DIR when there is one, else in the temp folder,
/// under a random name created atomically (like mkdtemp: never a folder
/// that already exists, never through a link).
pub struct PrivateDir(PathBuf);

impl PrivateDir {
    pub fn new(prefix: &str) -> std::io::Result<PrivateDir> {
        use std::hash::{BuildHasher, Hasher};
        use std::os::unix::fs::DirBuilderExt;
        // (the temp folder when the runtime folder can't be written to)
        let bases: Vec<PathBuf> = runtime_dir().into_iter().chain(std::iter::once(std::env::temp_dir())).collect();
        let mut last = std::io::Error::other("no free name for a private folder");
        for base in bases {
            for n in 0..16u32 {
                let mut h = std::collections::hash_map::RandomState::new().build_hasher();
                h.write_u128(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
                h.write_u32(std::process::id());
                h.write_u32(n);
                let path = base.join(format!("{prefix}-{:016x}", h.finish()));
                match std::fs::DirBuilder::new().mode(0o700).create(&path) {
                    Ok(()) => return Ok(PrivateDir(path)),
                    Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(e) => {
                        last = e;
                        break;
                    }
                }
            }
        }
        Err(last)
    }

    pub fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A folder of Sanaga's data (history, sessions, cookies…): created if
/// needed, and closed to other users (0700).
pub fn ensure_private_dir(dir: &Path) {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir);
    if let Ok(m) = std::fs::symlink_metadata(dir) {
        if m.is_dir() && m.permissions().mode() & 0o077 != 0 {
            let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
        }
    }
}

/// The files of a data folder that earlier versions left readable by
/// others: closed (0600). Links are left alone.
pub fn close_files(dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        // (the entry's own metadata: a link is not followed)
        let Ok(m) = e.metadata() else { continue };
        let mode = m.permissions().mode();
        if m.is_file() && mode & 0o077 != 0 {
            let _ = std::fs::set_permissions(e.path(), std::fs::Permissions::from_mode(mode & 0o700));
        }
    }
}

/// A JavaScript string literal (for handing values to a page safely).
pub fn js_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '<' => out.push_str("\\u003c"),
            c if (c as u32) < 0x20 || c == '\u{2028}' || c == '\u{2029}' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ---------------------------------------------------------------- the engine's age

/// How many months old a WebKitGTK series is at `now` (seconds since
/// 1970): its stable series come out every March and September (2.44 in
/// March 2024, 2.46 in September 2024, and so on), and only the latest one
/// gets security fixes. `None` for a development series (odd numbers) and
/// for those before 2.44.
pub fn engine_series_age(minor: u32, now: u64) -> Option<i64> {
    if minor % 2 == 1 || minor < 44 {
        return None;
    }
    // (months counted from year 0; March is month 2)
    let series = (2024 * 12 + 2) + ((minor as i64 - 44) / 2) * 6;
    // the year and month of `now` (the civil calendar from a count of days)
    let z = (now / 86_400) as i64 + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Some(year * 12 + (month - 1) - series)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_series_has_an_age() {
        // (the 15th of a month, in seconds since 1970)
        let at = |y: i64, m: i64| -> u64 {
            let before = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][(m - 1) as usize];
            let leaps = (y - 1969) / 4 + i64::from(m > 2 && y % 4 == 0);
            ((y - 1970) * 365 + leaps + before + 14) as u64 * 86_400
        };
        // 2.48 came out in March 2025
        assert_eq!(engine_series_age(48, at(2025, 3)), Some(0));
        assert_eq!(engine_series_age(48, at(2025, 9)), Some(6));
        assert_eq!(engine_series_age(48, at(2026, 11)), Some(20));
        assert_eq!(engine_series_age(52, at(2026, 11)), Some(8));
        assert_eq!(engine_series_age(54, at(2026, 11)), Some(2));
        assert_eq!(engine_series_age(44, at(2024, 3)), Some(0));
        assert_eq!(engine_series_age(46, at(2024, 12)), Some(3));
        assert_eq!(engine_series_age(46, at(2025, 1)), Some(4));
        // a series from the future (the clock is wrong), a development series, an old one
        assert_eq!(engine_series_age(60, at(2026, 11)), Some(-16));
        assert_eq!(engine_series_age(53, at(2026, 11)), None);
        assert_eq!(engine_series_age(40, at(2026, 11)), None);
    }

    #[test]
    fn what_is_dropped_is_an_address_a_file_or_words() {
        assert_eq!(dropped_item(" https://example.org/a b "), Some(Ok("https://example.org/a%20b".to_string())));
        assert_eq!(dropped_item("file:///tmp/x.html"), Some(Ok("file:///tmp/x.html".to_string())));
        assert_eq!(dropped_item("/"), Some(Ok("file:///".to_string())));
        // words: searched for, whatever they look like
        assert_eq!(dropped_item("hello  world"), Some(Err("hello  world".to_string())));
        for own in ["sanaga://settings", "javascript:alert(1)", "data:text/html,<p>x", "preview:https://example.org", "apercu:", "profil:other", "about:blank"] {
            assert!(matches!(dropped_item(own), Some(Err(_))), "{own}");
        }
        assert_eq!(dropped_item("line one\nline two"), Some(Err("line one line two".to_string())));
        assert_eq!(dropped_item("   "), None);
        assert_eq!(dropped_item("# a comment of a list of addresses"), None);
    }

    #[test]
    fn https_is_tried_first_for_sites_of_the_internet_only() {
        assert_eq!(https_first("http://example.org/a?b=1#c").as_deref(), Some("https://example.org/a?b=1#c"));
        assert_eq!(https_first("http://WWW.Example.org").as_deref(), Some("https://www.example.org/"));
        for kept in [
            "https://example.org/",
            "http://example.org:8080/",
            "http://localhost/",
            "http://router/",
            "http://192.168.1.1/",
            "http://[::1]/",
            "http://printer.local/",
            "http://nas.lan/x",
            "http://box.home.arpa/",
            "http://abc.onion/",
            "http://user@example.org/",
            "file:///tmp/a",
            "sanaga://newtab",
            "not an address",
        ] {
            assert_eq!(https_first(kept), None, "{kept}");
        }
        assert_eq!(http_instead("https://example.org/a?b").as_deref(), Some("http://example.org/a?b"));
        assert_eq!(http_instead("https://example.org:8443/"), None);
        assert_eq!(http_instead("http://example.org/"), None);
    }

    #[test]
    fn the_proxy_setting_is_an_address_or_nothing() {
        assert_eq!(proxy_choice(""), Some(ProxyChoice::System));
        assert_eq!(proxy_choice("  none "), Some(ProxyChoice::Direct));
        assert_eq!(proxy_choice("proxy.example:3128"), Some(ProxyChoice::Custom("http://proxy.example:3128".into())));
        assert_eq!(proxy_choice("socks5://127.0.0.1:9050"), Some(ProxyChoice::Custom("socks5://127.0.0.1:9050".into())));
        assert_eq!(proxy_choice("http://awa:secret@proxy.example:8080/"), Some(ProxyChoice::Custom("http://awa:secret@proxy.example:8080".into())));
        // no port, another kind of address, words
        for wrong in ["proxy.example", "http://proxy.example", "ftp://proxy.example:21", "https://proxy.example:443", "my proxy", "socks5://:1080"] {
            assert_eq!(proxy_choice(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn links_for_other_programs() {
        assert!(system_link("mailto:awa@example.org?subject=Bonjour"));
        assert!(system_link("TEL:+237600000000"));
        assert!(system_link("magnet:?xt=urn:btih:abc"));
        assert!(!system_link("https://example.org/"));
        assert!(!system_link("file:///etc/passwd"));
        assert!(!system_link("javascript:alert(1)"));
        assert!(!system_link("vscode://open?x"));
        assert!(!system_link("mailto:a@b\nBcc: c@d"));
        assert!(!system_link("mailto"));
    }

    #[test]
    fn ports_browsers_refuse() {
        assert!(restricted_port("http://localhost:6000/"));
        assert!(restricted_port("https://example.com:25/x"));
        assert!(restricted_port("http://127.0.0.1:6697"));
        // ordinary ports, the default ones, other schemes
        assert!(!restricted_port("http://localhost:8080/"));
        assert!(!restricted_port("https://example.com/"));
        assert!(!restricted_port("http://example.com:80/"));
        assert!(!restricted_port("file:///etc/hosts"));
        assert!(!restricted_port("not an address"));
    }

    #[test]
    fn download_names_stay_in_the_folder() {
        // an encoded "/" or "\" can't choose the folder: only the last part is kept
        assert_eq!(safe_download_name("..%2F..%2F.config%2Fautostart%2Fevil.desktop"), "evil.desktop.download");
        assert_eq!(safe_download_name("a%2F..%2F..%2Fx.txt"), "x.txt");
        assert_eq!(safe_download_name("..\\..\\x.txt"), "x.txt");
        assert_eq!(safe_download_name("../../.local/share/applications/app.desktop"), "app.desktop.download");
        // no hidden file, no "..", never empty
        assert_eq!(safe_download_name(".bashrc"), "bashrc");
        assert_eq!(safe_download_name(".."), "telechargement");
        assert_eq!(safe_download_name("..."), "telechargement");
        assert_eq!(safe_download_name(""), "telechargement");
        assert_eq!(safe_download_name(" . report.pdf . "), "report.pdf");
    }

    #[test]
    fn download_names_lose_control_characters_and_runnable_extensions() {
        assert_eq!(safe_download_name("in\u{0}voice\n.pdf"), "invoice.pdf");
        assert_eq!(safe_download_name("in%00voice%0A.pdf"), "invoice.pdf");
        // a direction change can't disguise the extension
        assert_eq!(safe_download_name("photo\u{202E}gpj.exe"), "photo_gpj.exe");
        // the desktop never runs what was downloaded
        assert_eq!(safe_download_name("Setup.DESKTOP"), "Setup.DESKTOP.download");
        assert_eq!(safe_download_name("x.service"), "x.service.download");
        assert_eq!(safe_download_name("x.desktop."), "x.desktop.download");
        assert_eq!(safe_download_name("x.desktop%20"), "x.desktop.download");
        // ordinary names are kept as they are
        assert_eq!(safe_download_name("Rapport annuel 2026.pdf"), "Rapport annuel 2026.pdf");
        assert_eq!(safe_download_name("archive%20(1).tar.gz"), "archive (1).tar.gz");
        assert_eq!(safe_download_name("été.txt"), "été.txt");
    }

    #[test]
    fn long_download_names_are_cut_on_a_character() {
        let long = format!("{}.pdf", "é".repeat(300));
        let n = safe_download_name(&long);
        assert!(n.len() <= MAX_NAME);
        assert!(n.ends_with(".pdf"));
        let long = "x".repeat(400);
        assert_eq!(safe_download_name(&long).len(), MAX_NAME);
    }

    #[test]
    fn download_marks_hide_passwords() {
        assert_eq!(address_for_mark("https://user:secret@files.example/a.zip?x=1#top").as_deref(), Some("https://files.example/a.zip?x=1"));
        assert_eq!(address_for_mark("https://files.example/a.zip").as_deref(), Some("https://files.example/a.zip"));
        assert_eq!(address_for_mark("data:application/x-sh;base64,ZWNobyBoaQ==").as_deref(), Some("data:application/x-sh"));
        assert_eq!(address_for_mark("blob:https://site.example/1234").as_deref(), Some("blob:https://site.example/1234"));
        assert_eq!(address_for_mark("about:blank"), None);
        assert_eq!(address_for_mark(""), None);
        let long = format!("https://site.example/{}", "é".repeat(3000));
        assert!(address_for_mark(&long).is_some_and(|m| m.len() <= 2048));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn downloaded_files_carry_their_origin() {
        let dir = std::env::temp_dir().join(format!("sanaga-mark-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("setup.sh");
        std::fs::write(&f, b"echo hi").unwrap();
        let read = |name: &std::ffi::CStr| -> Option<String> {
            let path = std::ffi::CString::new(f.to_string_lossy().as_bytes()).unwrap();
            let mut buf = vec![0u8; 4096];
            // SAFETY: NUL-terminated strings and a buffer of buf.len() bytes.
            let n = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), buf.as_mut_ptr().cast(), buf.len()) };
            (n >= 0).then(|| String::from_utf8_lossy(&buf[..n as usize]).to_string())
        };
        match mark_download(&f, "https://me:pw@dl.example/setup.sh#x", "https://site.example/page") {
            Ok(()) => {
                assert_eq!(read(c"user.xdg.origin.url").as_deref(), Some("https://dl.example/setup.sh"));
                assert_eq!(read(c"user.xdg.referrer.url").as_deref(), Some("https://site.example/page"));
            }
            // (a file system without user extended attributes)
            Err(e) => assert_eq!(e.raw_os_error(), Some(libc::EOPNOTSUPP), "{e}"),
        }
        // a private tab's file: from the Internet, and nothing more
        match mark_download_unnamed(&f) {
            Ok(()) => {
                assert_eq!(read(c"user.xdg.origin.url").as_deref(), Some(UNNAMED_ORIGIN));
                assert_eq!(read(c"user.xdg.referrer.url"), None);
                mark_download_unnamed(&f).unwrap();
            }
            Err(e) => assert_eq!(e.raw_os_error(), Some(libc::EOPNOTSUPP), "{e}"),
        }
        // never through a link
        let link = dir.join("link.sh");
        std::os::unix::fs::symlink(&f, &link).unwrap();
        assert!(mark_download(&link, "https://dl.example/x", "").is_err());
        assert!(mark_download_unnamed(&link).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn downloads_never_replace_a_file() {
        let dir = std::env::temp_dir().join(format!("sanaga-download-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_path(&dir, "a.pdf"), dir.join("a.pdf"));
        std::fs::write(dir.join("a.pdf"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.pdf"), dir.join("a (2).pdf"));
        // a link pointing nowhere is taken too
        std::os::unix::fs::symlink(dir.join("nowhere"), dir.join("b.txt")).unwrap();
        assert_eq!(unique_path(&dir, "b.txt"), dir.join("b (2).txt"));
        // names reserved by downloads in progress
        let reserved = dir.join("c (2)");
        assert_eq!(unique_path_with(&dir, "c", |p| p == dir.join("c") || p == reserved), dir.join("c (3)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_date_before_sanaga_was_built_is_wrong() {
        let built = 1_798_000_000; // December 2026
        assert!(clock_is_wrong(90_000, built) && clock_is_wrong(built - 3 * 86_400, built));
        assert!(!clock_is_wrong(built - 3600, built) && !clock_is_wrong(built + 5 * 365 * 86_400, built));
        assert!(clock_is_wrong(built + 30 * 365 * 86_400, built));
        // (a Flatpak's files are dated 1970: the clock is not wrong for that,
        // and one that went back to 1970 still is)
        for packaged in [0, 1] {
            assert!(!clock_is_wrong(built, packaged) && !clock_is_wrong(built + 5 * 365 * 86_400, packaged));
            assert!(clock_is_wrong(90_000, packaged));
        }
    }

    #[test]
    fn a_click_on_a_download_opens_what_is_on_the_list_and_nothing_else() {
        let opens = |name: &str, kind: &str, inside: &str| opens_on_click(Path::new(name), kind, inside);
        for (name, kind, inside) in [
            ("rapport.pdf", "application/pdf", "application/pdf"),
            ("photo.JPG", "image/jpeg", "image/jpeg"),
            ("archive.zip", "application/zip", "application/zip"),
            ("notes (2).odt", "application/vnd.oasis.opendocument.text", "application/zip"),
            ("ancien.doc", "application/msword", "application/x-ole-storage"),
            ("liste.csv", "text/csv", "text/plain"),
            ("chanson.mp3", "audio/mpeg", "application/octet-stream"),
            ("sources.tar.gz", "application/x-compressed-tar", "application/gzip"),
        ] {
            assert!(opens(name, kind, inside), "{name}");
        }
        // a name that is not on the list, whatever the system and the content say
        for ext in [
            "exe",
            "scr",
            "com",
            "cpl",
            "lnk",
            "pif",
            "bat",
            "cmd",
            "vbs",
            "vbe",
            "wsf",
            "hta",
            "reg",
            "msi",
            "ps1",
            "jnlp",
            "jar",
            "apk",
            "sh",
            "run",
            "py",
            "pl",
            "appimage",
            "deb",
            "rpm",
            "flatpakref",
            "iso",
            "html",
            "docm",
            "xlsm",
            "desktop",
            "download",
            "tout-autre",
        ] {
            assert!(!opens(&format!("facture.{ext}"), "application/pdf", "application/pdf"), "{ext}");
            assert!(!opens(&format!("facture.pdf.{ext}"), "application/octet-stream", "application/octet-stream"), "{ext}");
        }
        for name in ["sans-extension", ".pdf", "x.pkg.tar.zst", "x.pkg.zst", "facture.pdf.", "facture.pdf "] {
            assert!(!opens(name, "application/pdf", "application/zip"), "{name}");
        }
        // a name on the list, and a type or a content that says something else
        for other in [
            "application/x-msdownload",
            "application/vnd.microsoft.portable-executable",
            "application/x-shellscript",
            "application/x-desktop",
            "application/x-java-archive",
            "text/html",
            "audio/x-mpegurl",
            "inode/symlink",
            "",
        ] {
            assert!(!opens("facture.pdf", other, "application/pdf"), "{other}");
            assert!(!opens("facture.pdf", "application/pdf", other), "{other}");
        }
        assert!(!opens("facture.pdf", "application/octet-stream", "application/pdf"));
    }

    #[test]
    fn a_download_is_given_to_an_application_that_shows_it() {
        let takes = |exec: &str| takes_downloads(exec, "sanaga-dev");
        for exec in [
            "grassfield-preview %U",
            "/usr/bin/evince %U",
            "libreoffice --writer %U",
            "mpv --player-operation-mode=pseudo-gui -- %U",
            "env LC_ALL=fr_FR.UTF-8 /snap/bin/libreoffice.writer %U",
            "/usr/bin/flatpak run --branch=stable --arch=x86_64 --command=papers --file-forwarding org.gnome.Papers @@u %U @@",
            "nvim %F",
            "\"/opt/Vue rapide/vue\" %f",
        ] {
            assert!(takes(exec), "{exec}");
        }
        for exec in [
            "/usr/lib/jvm/java-27-openjdk/bin/java -jar",
            "java -jar %f",
            "env WINEPREFIX=/home/a/.wine wine start /unix %f",
            "wine64 start %f",
            "/usr/bin/python3.14 %f",
            "\"/bin/sh\" -c \"exec %f\"",
            "sh -c 'viewer %f'",
            "xterm -e bash %f",
            "/usr/bin/flatpak run --command=bottles-cli com.usebottles.bottles run %u",
            "xdg-open %u",
            "kde-open5 %u",
            "gio open %u",
            "handlr-regex open %u",
            "gtk-launch viewer %u",
            "dex /usr/share/applications/viewer.desktop",
            "jshell %f",
            "groovy %f",
            // (Sanaga itself, whatever its program is called)
            "sanaga %U",
            "/opt/bin/sanaga --profile=Travail %U",
            "/usr/bin/flatpak run --file-forwarding site.grassfield.Sanaga @@u %U @@",
            "/home/a/sanaga-dev %U",
            // (nothing to judge)
            "",
            "  ",
        ] {
            assert!(!takes(exec), "{exec}");
        }
    }

    #[test]
    fn a_file_asked_for_is_not_asked_about() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        // an address typed: however long the site takes, its file is asked for
        let mut a = Asked::by_person("https://dl.example/setup.zip#top");
        a.goes_to("https://dl.example/setup.zip", false, at(0));
        a.loads("https://dl.example/setup.zip", at(0));
        a.sent_on("https://cdn.example/7/setup.zip");
        assert!(a.take());
        // (once)
        assert!(!a.take());
        // a link clicked, that the tab then loads: the same
        let mut a = Asked::default();
        a.goes_to("https://dl.example/a.zip", true, at(0));
        a.loads("https://dl.example/a.zip", at(0));
        a.sent_on("https://cdn.example/a.zip");
        assert!(!a.take_file("https://dl.example/other.zip", at(90)) && a.take_file("https://cdn.example/a.zip", at(90)));
        // a link clicked, that says it is a file
        let mut a = Asked::default();
        a.goes_to("https://dl.example/a.pdf", true, at(0));
        assert!(!a.take_file("https://dl.example/other.pdf", at(0)) && a.take_file("https://dl.example/a.pdf", at(0)) && !a.take_file("https://dl.example/a.pdf", at(0)));
        // https tried in place of what was typed
        let mut a = Asked::by_person("http://dl.example");
        a.sent_on("https://dl.example/");
        a.goes_to("https://dl.example", false, at(0));
        assert!(a.take());
        // the page went elsewhere by itself meanwhile, or a page answered
        let mut a = Asked::by_person("https://dl.example/slow");
        a.goes_to("https://evil.example/x.deb", false, at(5));
        a.loads("https://evil.example/x.deb", at(5));
        assert!(!a.take());
        let mut a = Asked::by_person("https://dl.example/");
        a.goes_to("https://dl.example/x.deb", true, at(0));
        a.answered();
        a.goes_to("https://dl.example/x.deb", false, at(1));
        a.loads("https://dl.example/x.deb", at(1));
        assert!(!a.take() && !a.take_file("https://dl.example/x.deb", at(1)));
        // nothing was asked: being sent on gives no right
        let mut a = Asked::default();
        a.sent_on("https://a.example/x");
        assert!(!a.take());
    }

    #[test]
    fn a_click_that_only_moves_a_frame_asks_nothing_of_the_tab() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        // a click sends a frame of the page to an address; the tab goes
        // there by itself then or later, or a file comes from there
        for later in [1, 60] {
            let mut a = Asked::default();
            a.goes_to("https://site.example/x.deb", true, at(0));
            assert!(!a.take());
            a.goes_to("https://site.example/x.deb", false, at(later));
            a.loads("https://site.example/x.deb", at(later));
            assert!(!a.take() && !a.take_file("https://site.example/x.deb", at(later)));
        }
        let mut a = Asked::default();
        a.goes_to("https://site.example/x.deb", true, at(0));
        assert!(!a.take_file("https://site.example/x.deb", at(60)));
        // what the person typed before that click is still what they asked
        let mut a = Asked::by_person("https://dl.example/slow.zip");
        a.goes_to("https://site.example/menu", true, at(3));
        assert!(!a.take_file("https://site.example/menu", at(60)) && a.take());
    }

    #[test]
    fn downloads_follow_the_persons_actions() {
        // a click, one download: no question
        assert!(!download_needs_ask(true, false, false));
        // no click: asked
        assert!(download_needs_ask(false, false, false));
        // a second download from the same click: asked
        assert!(download_needs_ask(true, true, false));
        // a site the person allowed: never asked
        assert!(!download_needs_ask(false, false, true));
        assert!(!download_needs_ask(true, true, true));
    }

    #[test]
    fn messages_from_a_page_that_navigated_are_dropped() {
        assert_eq!(message_body("https://a.example/x\ntool:zap-done:#ad", "https://a.example/x"), Some("tool:zap-done:#ad"));
        assert_eq!(message_body("https://a.example/x#top\nform:dirty", "https://a.example/x#end"), Some("form:dirty"));
        assert_eq!(message_body("https://a.example/x\nform:dirty", "https://b.example/"), None);
        assert_eq!(message_body("https://a.example/x\nform:dirty", ""), None);
        assert_eq!(message_body("no address", "https://a.example/x"), None);
        // the body may hold line breaks of its own
        assert_eq!(message_body("about:blank\ntr:0\n[\"a\"]", "about:blank"), Some("tr:0\n[\"a\"]"));
    }

    #[test]
    fn shortcut_messages_are_recognised() {
        assert!(is_shortcut_message("cs:t"));
        assert!(is_shortcut_message(":f5"));
        assert!(is_shortcut_message("c:q"));
        assert!(!is_shortcut_message("tool:zap-done:x"));
        assert!(!is_shortcut_message("form:dirty"));
        assert!(!is_shortcut_message("sum:x"));
        assert!(!is_shortcut_message("c:"));
    }

    #[test]
    fn download_question_names_the_site() {
        assert_eq!(download_site("https://www.example.org/page", "https://cdn.example.net/f.zip"), "www.example.org");
        assert_eq!(download_site("", "https://cdn.example.net/f.zip"), "cdn.example.net");
        assert_eq!(download_site("about:blank", "data:text/plain,hi"), "data");
    }

    #[test]
    fn other_launches_hand_over_web_addresses_only() {
        assert_eq!(accept_forwarded("https://example.org/a?b=1").as_deref(), Some("https://example.org/a?b=1"));
        assert_eq!(accept_forwarded("http://example.org").as_deref(), Some("http://example.org"));
        assert_eq!(accept_forwarded("file:///home/me/page.html").as_deref(), Some("file:///home/me/page.html"));
        assert_eq!(accept_forwarded("example.org").as_deref(), Some("example.org"));
        assert_eq!(accept_forwarded("localhost:8080/x").as_deref(), Some("localhost:8080/x"));
        assert_eq!(accept_forwarded("fleuve du Cameroun").as_deref(), Some("fleuve du Cameroun"));
        assert_eq!(accept_forwarded("nouvelle-fenetre:").as_deref(), Some("nouvelle-fenetre:"));
        assert_eq!(accept_forwarded("apercu:").as_deref(), Some("apercu:"));
        assert_eq!(accept_forwarded("preview:https://example.org/").as_deref(), Some("preview:https://example.org/"));
        assert_eq!(accept_forwarded("lecteur:https://example.org/").as_deref(), Some("lecteur:https://example.org/"));
        for bad in [
            "javascript:alert(1)",
            "data:text/html,<script>x</script>",
            "sanaga://settings",
            "view-source:https://a.org",
            "about:config",
            "preview:javascript:x",
            "preview:apercu:",
            "profil:Travail",
            "https://a.org/\u{0}x",
            "",
        ] {
            assert_eq!(accept_forwarded(bad), None, "{bad}");
        }
        assert_eq!(accept_forwarded(&format!("https://a.org/{}", "x".repeat(9000))), None);
    }

    #[test]
    fn slow_or_big_messages_are_dropped() {
        use std::io::Write;
        use std::os::unix::net::UnixStream;
        // a message sent at once
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(b"https://example.org/").unwrap();
        a.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!(read_bounded(&b, 1024, Duration::from_millis(500)).as_deref(), Some(&b"https://example.org/"[..]));
        // a peer that says nothing: dropped at the deadline
        let (_a, b) = UnixStream::pair().unwrap();
        let t = Instant::now();
        assert_eq!(read_bounded(&b, 1024, Duration::from_millis(100)), None);
        assert!(t.elapsed() < Duration::from_secs(2));
        // too big
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(&[b'x'; 2048]).unwrap();
        a.shutdown(std::net::Shutdown::Write).unwrap();
        assert_eq!(read_bounded(&b, 1024, Duration::from_millis(500)), None);
    }

    #[test]
    fn links_opened_elsewhere_are_web_addresses() {
        assert!(link_may_open_elsewhere("https://a.example/x", "https://b.example/"));
        assert!(link_may_open_elsewhere("http://a.example/", "https://b.example/"));
        assert!(!link_may_open_elsewhere("javascript:alert(1)", "https://b.example/"));
        assert!(!link_may_open_elsewhere("sanaga://settings", "https://b.example/"));
        assert!(!link_may_open_elsewhere("file:///etc/passwd", "https://b.example/"));
        assert!(link_may_open_elsewhere("file:///home/me/b.html", "file:///home/me/a.html"));
        assert!(!link_may_open_elsewhere("data:text/html,x", "https://b.example/"));
        assert!(!link_may_open_elsewhere("", "https://b.example/"));
    }

    #[test]
    fn only_sign_in_services_get_their_cookies_without_asking() {
        assert!(sign_in_provider("google.com"));
        assert!(sign_in_provider("accounts.google.com"));
        assert!(sign_in_provider("login.microsoftonline.com"));
        assert!(!sign_in_provider("facebook.com"));
        assert!(!sign_in_provider("x.com"));
        assert!(!sign_in_provider("linkedin.com"));
        assert!(!sign_in_provider("evilgoogle.com"));
        assert!(!sign_in_provider("google.com.evil.example"));
    }

    #[test]
    fn other_launches_are_rate_limited() {
        let mut times = std::collections::VecDeque::new();
        let now = Instant::now();
        for _ in 0..RATE_MAX {
            assert!(allow_message(&mut times, now));
        }
        assert!(!allow_message(&mut times, now));
        assert!(allow_message(&mut times, now + RATE_WINDOW + Duration::from_secs(1)));
    }

    /// How a desktop reads one quoted Exec argument back (key-file string
    /// first, then the quoting rule, then %%).
    fn read_exec_arg(v: &str) -> Option<String> {
        let mut s = String::new();
        let mut it = v.chars();
        while let Some(c) = it.next() {
            if c == '\\' {
                match it.next()? {
                    '\\' => s.push('\\'),
                    's' => s.push(' '),
                    o => {
                        s.push('\\');
                        s.push(o);
                    }
                }
            } else {
                s.push(c);
            }
        }
        let inner = s.strip_prefix('"')?.strip_suffix('"')?;
        let mut out = String::new();
        let mut it = inner.chars();
        while let Some(c) = it.next() {
            match c {
                '\\' => out.push(it.next()?),
                '"' | '`' | '$' => return None, // unescaped: would end or expand
                c => out.push(c),
            }
        }
        Some(out.replace("%%", "%"))
    }

    #[test]
    fn hostile_addresses_stay_one_exec_argument() {
        let hostile = "https://e.example/\"; rm -rf ~; echo \"$HOME`id`%f\\x%20y\nExec=evil";
        let q = exec_arg(hostile);
        assert!(!q.contains('\n'));
        assert_eq!(read_exec_arg(&q).as_deref(), Some("https://e.example/\"; rm -rf ~; echo \"$HOME`id`%f\\x%20yExec=evil"));
        assert_eq!(exec_arg("https://a.example/?q=1%202"), "\"https://a.example/?q=1%%202\"");
        assert_eq!(exec_arg("a$b"), "\"a\\\\$b\"");
        assert_eq!(desktop_value("Site\nExec=evil \\o/"), "SiteExec=evil \\\\o/");
    }

    #[test]
    fn element_remover_selectors_stay_selectors() {
        assert!(plausible_selector("body > div.ad:nth-of-type(2)"));
        assert!(plausible_selector("#banner"));
        assert!(!plausible_selector(""));
        assert!(!plausible_selector("x{} @import url(//evil)"));
        assert!(!plausible_selector("a;b"));
        assert!(!plausible_selector("a\nb"));
        assert!(!plausible_selector(&"a".repeat(600)));
    }

    #[test]
    fn private_folders_are_closed_and_new() {
        use std::os::unix::fs::PermissionsExt;
        let a = PrivateDir::new("sanaga-test").unwrap();
        let b = PrivateDir::new("sanaga-test").unwrap();
        assert_ne!(a.path(), b.path());
        let mode = std::fs::metadata(a.path()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        let kept = a.path().to_path_buf();
        drop(a);
        assert!(!kept.exists());
    }

    #[test]
    fn a_site_is_named_by_its_name_alone() {
        // (what the `url` crate reads, and what it does not: xn--0 stands
        // for no letters, and the engine opens it)
        for (address, host, origin) in [
            ("https://www.Example.org/a?b#c", "www.example.org", "https://www.example.org"),
            ("https://example.org:443/", "example.org", "https://example.org"),
            ("http://nas.lan:8080/files", "nas.lan", "http://nas.lan:8080"),
            ("https://xn--0.evil.test/", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://xn--0.evil.test", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("HTTPS://XN--0.Evil.test:8443/a/b", "xn--0.evil.test", "https://xn--0.evil.test:8443"),
            ("https://xn--0.evil.test:443/a", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://xn--0.evil.test/accounts.google.com", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://xn--0.evil.test?accounts.google.com", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://xn--0.evil.test#@accounts.google.com", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://xn--0.evil.test\\@accounts.google.com", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://accounts.google.com@xn--0.evil.test/x", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("https://accounts.google.com:x@y@xn--0.evil.test:81/x", "xn--0.evil.test", "https://xn--0.evil.test:81"),
            ("https://xn--0.evil.test wants/", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("blob:https://xn--0.evil.test/0d0f", "xn--0.evil.test", "https://xn--0.evil.test"),
            ("blob:https://example.org/0d0f", "example.org", "https://example.org"),
            ("http://[::1]:8000/x", "[::1]", "http://[::1]:8000"),
            ("http://user@[::1]/", "[::1]", "http://[::1]"),
            // of no site: no name, nothing kept for it
            ("about:blank", "", ""),
            ("about:srcdoc", "", ""),
            ("data:text/html,https://example.org/", "", ""),
            ("blob:null/0d0f", "", ""),
            ("javascript:alert(1)", "", ""),
            ("https://", "", ""),
            ("https:///", "", ""),
            ("https://@/x", "", ""),
            ("not an address", "", ""),
            ("", "", ""),
            ("file:///home/ada/a.html", "", "file://"),
        ] {
            assert_eq!(host_of(address), host, "{address}");
            assert_eq!(origin_of(address), origin, "{address}");
        }
        // two sites are never one
        assert_ne!(origin_of("https://xn--0.evil.test/"), origin_of("https://xn--0.other.test/"));
        assert_eq!(download_site("https://xn--0.evil.test/", "https://cdn.example/f"), "xn--0.evil.test");
        assert_eq!(download_site("", "https://xn--0.evil.test/f"), "xn--0.evil.test");
        // the rest of the address is kept for the address bar
        let at = parts_of("https://a@xn--0.evil.test:8443/x?y#z").unwrap();
        assert_eq!((at.port, at.rest.as_str()), (Some(8443), "/x?y#z"));
    }

    const A: &str = "https://a.test/";
    const B: &str = "https://b.test/x";
    const C: &str = "https://c.test:60000/";

    /// A tab that shows `A`, with nothing on its way.
    fn on_a() -> Shown {
        let mut s = Shown::default();
        s.asks(A, true);
        s.sends(A);
        s.starts(A);
        s.answers(A, Some(A));
        assert!(!s.settles(A, false));
        assert_eq!((s.page(), s.asked(), s.awaits()), (A, None, false));
        s
    }

    #[test]
    fn a_page_on_its_way_is_not_the_one_shown() {
        // the page sends its tab elsewhere, which sends it further: the
        // engine says the new address, nothing answers
        let mut s = on_a();
        s.starts(A);
        assert!(!s.settles(C, true));
        assert_eq!((s.page(), s.asked(), s.awaits()), (A, None, true));
        // …it answers at last
        s.answers(C, Some(C));
        assert_eq!((s.page(), s.awaits()), (C, false));
        // …or fails, or is stopped: the engine says the page's own again
        let mut s = on_a();
        s.starts(A);
        assert!(!s.settles(C, true) && !s.settles(A, false));
        assert_eq!((s.page(), s.awaits()), (A, false));
        // (to another page of the same site too)
        s.starts(A);
        assert!(!s.settles("https://a.test/later", true));
        assert_eq!(s.page(), A);
    }

    #[test]
    fn the_address_asked_for_is_said_for_its_own_load_only() {
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        assert!(!s.settles(B, true));
        assert_eq!((s.page(), s.asked()), (A, Some(B)));
        s.starts(B);
        assert_eq!((s.page(), s.asked()), (A, Some(B)));
        // it sends the tab on: what is said stays what was asked for
        assert!(!s.settles(C, true));
        assert_eq!((s.page(), s.asked()), (A, Some(B)));
        s.answers(C, Some(C));
        assert_eq!((s.page(), s.asked()), (C, None));

        // the page shown starts a load of its own meanwhile, be it to the
        // same address: the one asked for is over
        for its in [A, B] {
            let mut s = on_a();
            s.asks(B, true);
            s.sends(B);
            s.starts(B);
            // (with the end of the first told before, or not)
            if its == A {
                assert!(!s.settles(A, false));
                assert_eq!(s.asked(), None);
            }
            s.starts(its);
            assert_eq!((s.page(), s.asked()), (A, None));
            assert!(!s.settles(B, true));
            assert_eq!((s.page(), s.asked()), (A, None));
        }
        // …before the engine started the one asked for
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        s.starts(A);
        assert_eq!((s.page(), s.asked()), (A, None));
        // a page's link opened by the person is not an address they typed
        let mut s = on_a();
        s.asks(B, false);
        s.sends(B);
        s.starts(B);
        assert_eq!((s.page(), s.asked()), (A, None));
    }

    #[test]
    fn what_was_asked_for_and_never_came() {
        // it failed, or was stopped
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        s.starts(B);
        assert!(!s.settles(A, false));
        assert_eq!((s.page(), s.asked(), s.awaits()), (A, None, false));
        // …and Sanaga asks for it once more (http instead of https)
        s.again();
        s.sends("http://b.test/x");
        assert_eq!(s.asked(), Some(B));
        s.starts("http://b.test/x");
        assert_eq!((s.page(), s.asked()), (A, Some(B)));
        s.answers("http://b.test/x", None);
        assert_eq!((s.page(), s.asked()), ("http://b.test/x", None));
        // (not when another load took its place)
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        s.starts(B);
        s.settles(A, false);
        s.starts(A);
        s.again();
        assert_eq!(s.asked(), None);
        // the person stays on a page that asked whether to leave it: the
        // engine goes on saying the other address
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        s.stays();
        assert!(!s.settles(B, true) && !s.settles("https://a.test/later", true));
        assert_eq!((s.page(), s.asked(), s.awaits()), (A, None, false));
        assert!(s.settles("https://a.test/#later", false));
        assert_eq!(s.page(), "https://a.test/#later");
        // another address asked for: the end of the first says nothing
        let mut s = on_a();
        s.asks(B, true);
        s.sends(B);
        s.starts(B);
        s.asks(C, true);
        s.sends(C);
        assert!(!s.settles(C, true));
        assert_eq!((s.page(), s.asked()), (A, Some(C)));
        // the page before it answers just then
        s.answers(C, Some(B));
        assert_eq!((s.page(), s.asked()), (B, Some(C)));
    }

    #[test]
    fn a_page_moves_by_itself_inside_its_site() {
        let mut s = on_a();
        assert!(s.settles("https://a.test/two", false));
        assert_eq!(s.page(), "https://a.test/two");
        // (its pictures still load)
        assert!(s.settles("https://a.test/three#x", true));
        // (never to another site, nor to one of its own ports)
        assert!(!s.settles(B, true) && !s.settles("https://a.test:8443/", true) && !s.settles("http://a.test/", true));
        assert_eq!(s.page(), "https://a.test/three#x");
        // names the `url` crate does not read follow the same rule
        let mut s = Shown::default();
        s.starts("https://xn--0.evil.test/");
        s.answers("https://xn--0.evil.test/", None);
        assert!(!s.settles("https://xn--0.other.test/", true));
        assert!(s.settles("https://xn--0.evil.test/two", true));
        // a page of no site
        let mut s = Shown::default();
        s.starts("");
        s.answers("about:blank", None);
        assert!(!s.settles("about:srcdoc", true) && !s.settles(B, true));
        assert_eq!(s.page(), "about:blank");
        // the page itself again, or one of the tab's history
        let mut s = on_a();
        s.asks("", false);
        s.sends("");
        s.starts(B);
        assert_eq!((s.page(), s.asked(), s.awaits()), (A, None, true));
        s.answers(B, Some(B));
        assert_eq!(s.page(), B);
    }
}
