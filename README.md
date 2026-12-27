# Sanaga

**A fast, light web browser for Linux** — built in Rust on GTK 4 and
WebKitGTK 6, with one bar, tabs and tab groups,
containers, a network ad blocker, per-site settings, page tools and a built-in
mobile simulator for web developers.

Sanaga is named after the Sanaga, the longest river in Cameroon.

![Sanaga showing a Wikipedia article](docs/screenshots/browser.png)

| New tab | Menu and page tools |
|---|---|
| ![The new tab page with favourites, privacy and sobriety reports](docs/screenshots/new-tab.png) | ![The ⋮ menu with More tools open: containers, focus mode, keep on top, floating video, website settings, remove an element, edit text, unlock copy, archived version](docs/screenshots/menu.png) |

| Containers | Settings for this website |
|---|---|
| ![Tabs in the Work and Shopping containers, each with its colour, and the container chooser](docs/screenshots/containers.png) | ![The website settings panel: JavaScript, blocker, fonts, dark mode, no sticky bars, copy unlocked, page font, identity](docs/screenshots/site-settings.png) |

| Tree tabs (vertical) | Focus mode with a window border |
|---|---|
| ![Vertical tabs as a tree: each tab under the page it was opened from](docs/screenshots/tree-tabs.png) | ![Focus mode: only the page, inside a gradient window border](docs/screenshots/focus-border.png) |

| Sidebar, dark look | Settings |
|---|---|
| ![The floating sidebar in the dark look: tab groups, favourites, reading list, history](docs/screenshots/sidebar-dark.png) | ![Settings: window border, compact mode, tree tabs, application icon colours](docs/screenshots/settings.png) |

| Mobile simulator |
|---|
| ![The mobile simulator showing a page in a phone's frame, with the browser bars of that phone](docs/screenshots/mobile-simulator.png) |

---

## Why Sanaga

- **Light on memory.** Tabs only start their page when you first show them,
  a memory saver puts long-unused tabs to sleep, and only a few web pages run
  at the same time. A hundred open tabs do not mean a hundred running pages.
- **Quiet when idle.** The interface only redraws when something changes; a
  still page costs nothing. Low power mode on battery.
- **Native and smooth.** One native GTK 4 window (Wayland or X11): the page and
  the interface are composed together on the graphics card.
- **Private and safe by default.** Pages run in a sandbox, cross-site tracking
  prevention, a network blocker of ads and trackers (the requests never
  leave), containers, a privacy report, passwords kept in the system keyring,
  no telemetry, no account.

## Features

**Browsing**
- Full web engine (WebKitGTK 6), plus an optional *Light* engine for very fast,
  simplified pages.
- Address bar with suggestions (history, bookmarks, open tabs, calculator,
  search shortcuts), arrow-key navigation, site info and zoom per site.
- Reader mode, find in page, print, save page, full screen, page source view
  with colours, line numbers and line wrapping (Ctrl+U).
- Built-in PDF reader (search in the whole document, zoom, print, annotations).
- Files the browser can't show (archives, installers…) are downloaded; a
  downloads bar and page, where a click on a finished one opens it (documents,
  pictures, sound, video, archives; any other file is shown in its folder).
- The ✦ button: the assistant (below), and the page translated into the
  language you choose (20 languages; Google, or in place with the AI of your
  choice: Claude Code run with no tools, Claude, a local Ollama model —
  offline). Codex and Gemini CLI can read local files even locked down, so
  Sanaga never sends them the text of a page.
- Extensions written from a description.
- Clear error pages: site not found, no connection (reloads by itself when it
  comes back), refused, too slow, invalid certificate (back to safety, or go
  on knowingly), blocked port — with search and archived-copy shortcuts.
- Alerts, confirmations, prompts and site logins in Sanaga's own sheets, the
  site's name on top; a site that insists can be silenced.

**The assistant** (the ✦ button, Ctrl+E)
- A conversation at the side of the page: ask about the page shown, go on
  asking, stop, take the last question back. A summary (Ctrl+Shift+Y) is
  its first question. Words selected in a page can be asked about from the
  page's menu; a question typed in the address bar can be asked too
  (Shift+Enter).
- With the model of your choice: one on this computer (Ollama — nothing
  leaves it), Claude with your own key, or Claude Code run with no tools.
  No account, no subscription to Sanaga. Without a model, the summary is
  Sanaga's own extract. From a private tab, only a model on this computer
  answers.
- More than the page: other tabs with "@", text files, pictures, PDFs.
- Saved requests: `/summarise`, `/explain`, `/compare`, `/to-do`, and your
  own, kept as text files (`sanaga://skills`).
- It can look into your browser — the history ("that page about X I read
  last week"), the open tabs, favourites, earlier conversations — and act
  when you accept: open an address, close or group tabs, run a command,
  fill the fields of a form (never a password, never sending it). A model
  only ever has the tools Sanaga gives it; each action is shown first, and
  with a model outside your computer you are asked before it looks into
  your history, tabs or favourites.
- Your own outside tools (MCP servers), on `sanaga://tools`: every call is
  shown with what is sent.
- Conversations kept on your computer, reopened and searched; an answer
  kept as a note (`sanaga://notes`), printed or saved as PDF.
- An administrator can switch AI off, or keep given sites from every model
  (`/etc/sanaga/policy.txt`).

**Tabs and windows**
- Chrome-style tab row: pinned tabs, drag to reorder, mute, duplicate, “new tab
  to the right”, reopen closed tab.
- Tab groups as in Chrome: a coloured label before the group's tabs (click to
  fold), an editor that opens at once (name, colour, actions), drag a tab in or
  out of a group.
- Many tabs: arrows and a counter open the searchable list of all tabs; tab
  overview with thumbnails (Ctrl+Shift+O); tab search (Ctrl+Shift+A).
- Tab switcher: hold Ctrl and press Tab to see the tabs used last as
  pictures; let go to show one (Ctrl+Page Down / Up follow the tab bar).
- Vertical tabs as a **tree**: a tab opened from a page goes under it; fold a
  branch, close it in one go.
- Several windows (Ctrl+N), all restored at start; move a tab or a whole tab
  group to its own window; the sidebar lists the open windows.
- Unified sidebar: tab groups, windows, favourites, reading list, history.
- Link preview in a small window (right-click a link, or `sanaga --preview URL`
  from another application).

**Privacy and security**
- **Containers**: tabs with their own cookies, logins and site data — two
  accounts of one site side by side (right-click a tab or a link › Open in a
  container).
- **Network blocker** of ads and trackers (on by default, per-site switch),
  plus cookie-banner hiding.
- Cross-site tracking prevention with a privacy report; no `<a ping>`; videos
  never start with sound; notification requests refused quietly.
- Passwords and AutoFill in the system keyring, filled only when you pick an
  account in Sanaga's bar; import of bookmarks, history
  and passwords from Chrome, Chromium, Brave, Edge, Vivaldi and Firefox.
- Private tabs, profiles (each with its emoji and its own launcher in your
  applications), sync of bookmarks, reading list and open tabs through any
  shared folder (Syncthing, Nextcloud, a USB key…).
- Per-site browser identity (Automatic, Safari, Chrome, Firefox) for the few
  web apps that refuse WebKit; DRM services (Netflix, Spotify…) are recognised
  and opened in an app or browser that can play them.

**Website settings** (right-click in a page › Settings for this website…)
- JavaScript, web fonts and the blocker, site by site.
- The page's look: dark mode, another font, no sticky headers and bars.
- Copy and paste unlocked on sites that forbid it.
- Parts of the page removed for good (element remover), restored in one click.

**Page tools**
- Floating video: the page's video in a small window kept above the others.
- Remove an element, edit the page's text (for a screenshot or a mock-up),
  archived version of the page (Internet Archive, also offered when a site
  doesn't load).

**Look and comfort**
- A light window: toolbar capsules, tab pills, floating sidebar.
- Your layout: tabs on top, at the bottom or down the side; address bar on
  top, at the bottom or floating; compact mode.
- Focus mode (F9): only the page. Keep the window on top.
- Window border: accent colour, gradient or animated colours.
- Accent colour and light/dark follow the system (Grassfield) or your choice;
  five application icon colours.
- Your own toolbar buttons (an address, a Sanaga command or your script) and a
  » menu to tuck buttons away; right-click the toolbar to choose its buttons.
- Touchpad swipe and mouse side buttons for back/forward, native tooltips.
- Welcome tour with the first choices; Settings with search.
- Screen readers: the interface and the pages are published over AT-SPI.
- Interface in English, French, Spanish, Portuguese and German.

**Extensions**
- Built-in: no cookie banners, no autoplay, dark mode for every site.
- Extensions made for Chrome (`.crx`, `.zip`, unpacked folder) or Firefox
  (`.xpi`) that act inside pages, and user scripts (`.user.js`) —
  Settings › Extensions › Install an extension…
- Your own `.js` / `.css` files, or extensions written for you from a
  description (Sanaga alone, Ollama, Claude, Claude Code, Codex): written
  switched off, you read the code and the sites it acts on, then turn it on.
- Switching one on or off applies at once to the open pages.

**For web developers**
- Web inspector (Ctrl+Shift+I or F12), docked or in its own window.
- Test software can drive Sanaga through WebDriver (Selenium…):
  `sanaga --automation`, in a window that keeps nothing — see
  [docs/AUTOMATION.md](docs/AUTOMATION.md).

**When something goes wrong**
- Activity (`sanaga://activity`): memory and processor of every process and
  of every tab; a tab that weighs too much can be put to sleep.
- After a crash, the tabs come back and a bar says so. A short report stays
  on your computer (`sanaga://crashes`): you read it, and send it or not —
  nothing is ever sent by itself, and it holds no page address.

**Mobile simulator** (Ctrl+Shift+M, or the phone button)
- 120 devices: iPhone, Pixel, Galaxy, Tecno, Infinix, itel, Xiaomi, OnePlus…,
  tablets and computers, or any free size; portrait and landscape; zoom.
- Drawn device frames (camera island, notch, punch-hole, home button, tablet,
  laptop, monitor) in five colours, with a status bar.
- The device's own browser around the page: bars laid out as Safari's on Apple
  devices, as Chrome's on Android and computers. Their back, forward,
  reload buttons and the address field work.
- Mobile browser identity (iOS / Android user agent) and touch emulation, so
  sites send their mobile version.
- Screenshots (with the device, screen only, whole page) and **video
  recording** (MP4) of the device.
- Your own frame pictures: put a PNG with a transparent screen in the frames
  folder, named like the device; Sanaga finds the screen by itself.

## Install

Download a package from the
[Releases page](https://github.com/grassfieldhq/sanaga/releases) (the latest
one, named after its version, e.g. **0.7.0**). Packages bring
everything, video codecs included:

| Your system | Download | Install |
|---|---|---|
| **Any distribution** (openSUSE, Debian 12, Solus…) | `sanaga-*.flatpak` | `flatpak install --user sanaga-*.flatpak` |
| Debian 13, Ubuntu 24.04+, Mint, Pop!_OS… | `sanaga_*_amd64.deb` | `sudo apt install ./sanaga_*_amd64.deb` |
| Fedora 43+ | `sanaga-*.x86_64.rpm` | `sudo dnf install ./sanaga-*.x86_64.rpm` |
| Arch, Manjaro, EndeavourOS, Omarchy… | `sanaga-*.pkg.tar.zst` | `sudo pacman -U sanaga-*.pkg.tar.zst` |
| Others (GTK 4 and WebKitGTK 6 installed) | `sanaga-*-x86_64-linux.tar.gz` | unpack, then `./install.sh` (no admin rights) |

The packages are built by GitHub at every push (see
[docs/RELEASING.md](docs/RELEASING.md)); how the codecs come in:
[docs/PACKAGING.md](docs/PACKAGING.md).

### From source


Sanaga runs on Linux (Wayland or X11). You need:

| What | Arch / Manjaro | Debian / Ubuntu (24.04+) | Fedora |
|---|---|---|---|
| Rust 1.88+ | `rustup` | `rustup` | `rustup` |
| GTK 4 | `gtk4` | `libgtk-4-dev` | `gtk4-devel` |
| WebKitGTK 6 | `webkitgtk-6.0` | `libwebkitgtk-6.0-dev` | `webkitgtk6.0-devel` |
| WebKit's page sandbox | `bubblewrap` `xdg-dbus-proxy` | `bubblewrap` `xdg-dbus-proxy` | `bubblewrap` `xdg-dbus-proxy` |
| Video codecs (YouTube…) | `gst-libav` `gst-plugins-bad` `gst-plugin-va` | `gstreamer1.0-libav` `gstreamer1.0-plugins-bad` `gstreamer1.0-vaapi` | `gstreamer1-plugin-libav` `gstreamer1-plugins-bad-free` |
| *(optional)* passwords | `libsecret` (`secret-tool`) | `libsecret-tools` | `libsecret` |
| *(optional)* video recording | `ffmpeg` | `ffmpeg` | `ffmpeg` |

Then:

```sh
git clone https://github.com/grassfieldhq/sanaga.git
cd sanaga
cargo build --release
./target/release/sanaga
```

To install it for your user — program in `~/.local/bin`, launcher in your
applications menu, icon — without admin rights:

```sh
packaging/install.sh              # build and install
packaging/install.sh --uninstall  # remove it (your data stays)
```

Packaging Sanaga for a distribution (the Grassfield build uses
`SANAGA_DISTRO=grassfield` and depends on `bubblewrap`, `xdg-dbus-proxy` and
the GStreamer codec packages): see
[packaging/DISTRIBUTIONS.md](packaging/DISTRIBUTIONS.md).

## Usage

```sh
sanaga [address …]            # open these addresses (or restore the last session)
sanaga --profile Work         # use the "Work" profile (its own data)
sanaga --app https://…        # open one site on its own, as a web app
sanaga --new-window           # a new window in the running Sanaga
sanaga --preview https://…    # preview a link in a small window
sanaga --reader https://…     # open in Reader mode
sanaga --apercu               # start on the tab overview
sanaga --screenshot out.png   # draw the window once, save a picture, quit
sanaga --automation           # let test software drive it (WebDriver); keeps nothing
```

### Keyboard shortcuts

| Action | Keys |
|---|---|
| New tab / close tab | Ctrl+T / Ctrl+W |
| New window | Ctrl+N |
| Reopen closed tab | Ctrl+Shift+T |
| New private tab | Ctrl+Shift+N |
| Tab switcher (tabs used last) | Ctrl+Tab / Ctrl+Shift+Tab |
| Next / previous tab in the bar | Ctrl+Page Down / Ctrl+Page Up |
| Address bar | Ctrl+L, F6 |
| Reload | Ctrl+R, F5 |
| Back / forward / home | Alt+← / Alt+→ / Alt+Home |
| Find in page | Ctrl+F |
| Bookmark this page / bookmarks bar | Ctrl+D / Ctrl+Shift+B |
| Add to reading list | Ctrl+Shift+D |
| History / downloads | Ctrl+H / Ctrl+J |
| Reader | Ctrl+Shift+R |
| Tab overview | Ctrl+Shift+O |
| Command palette (tabs, commands, favourites, history) | Ctrl+K, Ctrl+Shift+A |
| Split view (two tabs side by side) | Ctrl+Shift+E |
| Sidebar | Ctrl+Shift+L |
| Zoom in / out / reset | Ctrl++ / Ctrl+− / Ctrl+0 |
| Page source / print / save | Ctrl+U / Ctrl+P / Ctrl+S |
| Web inspector | Ctrl+Shift+I, F12 |
| Mobile simulator | Ctrl+Shift+M |
| Ask the assistant / page summary | Ctrl+E / Ctrl+Shift+Y |
| Focus mode | F9 |
| Fill in my contact details | Ctrl+Shift+F |
| Full screen | F11 |
| Clear browsing data | Ctrl+Shift+Delete |

### Where your data is

Everything stays on your computer, in `~/.local/share/sanaga/`
(or `$XDG_DATA_HOME/sanaga/`): settings, history (`history.db`, a SQLite
database: every visit, without limit), bookmarks, session, site
data (`webkit/`, and `webkit/containers/<name>/` for each container), website
settings (`sites.tsv`), your toolbar buttons (`buttons.tsv`), extensions
(`extensions/`), device frames (`cadres/`), crash reports (`crashes/`), the
assistant's conversations (`chats.db`), saved requests (`skills/`), notes
(`notes/`) and outside tools (`mcp.tsv`), and one sub-folder per extra
profile (`profils/<name>/`). Passwords, the Claude key and the access tokens
of outside tools are not stored there: they go to the system keyring.

## How it is built

| Part | Files |
|---|---|
| Native window: GTK 4 window, the interface drawn by [egui](https://github.com/emilk/egui) in a GL area, pages as WebKit widgets on top, input and window commands | `src/shell.rs` |
| One web page (WebKitGTK view, scripts, downloads, signals, blocker, website settings applied) | `src/page.rs`, `src/site_prefs.rs` |
| Page tools, containers, website settings panel, toolbar buttons | `src/app/tools.rs`, `src/app/containers.rs`, `src/app/sitepanel.rs`, `src/app/buttons.rs` |
| Extensions (built-in, files, Chrome / Firefox packages) | `src/extensions.rs`, `src/webext.rs` |
| The interface (tabs, toolbar, menus, internal pages, simulator…) | `src/app/` |
| Light engine (HTML to blocks, Reader) | `src/html.rs`, `src/net.rs` |
| Saved data, profiles, sync, keyring, imports | `src/store.rs`, `src/sync.rs`, `src/keyring.rs`, `src/migrate.rs`, `src/import.rs` |
| Device frames and drawn mobile browsers (cairo) | `src/frames.rs`, `src/app/devices.rs`, `src/app/scene.rs` |
| Crash reports, the bar after a crash | `src/crash.rs`, `src/app/crashes.rs` |
| Which process serves which tab (loaded by the page processes) | `page-helper/` |
| Fuzzing of the file and page readers | `src/mutate.rs`, `fuzz/`, [docs/FUZZING.md](docs/FUZZING.md) |
| The assistant: conversations and models, the tools Sanaga gives a model, forms, the panel | `src/chat.rs`, `src/ai.rs`, `src/ai_cli.rs`, `src/app/assistant.rs`, `src/app/aitools.rs`, `src/app/aiforms.rs` |
| Kept conversations, saved requests, notes, outside tools (MCP), the administrator's policy | `src/chats.rs`, `src/skills.rs`, `src/notes.rs`, `src/mcp.rs`, `src/policy.rs`, and their pages in `src/app/` |
| Translations | `src/i18n.rs`, `assets/i18n/` |

`eframe` is only used for `--screenshot` (a picture of the interface without
web engine). Comments in the code explain *why* things are done the way they are.

## Platforms

| System | Status |
|---|---|
| Linux (Wayland, X11) | ✅ Supported |
| FreeBSD and other BSDs | Should work (GTK 4 and WebKitGTK are available), untested |
| Windows | ❌ Not yet — planned, see [docs/PORTING.md](docs/PORTING.md) |
| macOS | ❌ Not yet — planned, see [docs/PORTING.md](docs/PORTING.md) |

Building on Windows or macOS stops with a clear message. The interface code
(egui) already runs everywhere; the parts to port are the window, the web
engine bridge and a few system services.

## Known limitations

- Linux only for now (GTK 4 + WebKitGTK 6) — see [Platforms](#platforms).
- Chrome and Firefox extensions work when they act inside pages; those needing a
  background service or a pop-up (password managers…) are not supported
  (WebKitGTK has no extension API).
- Video sites (YouTube…) need the GStreamer codecs above (H.264, AAC, AV1,
  Opus). Sanaga checks them, shows the exact install command and can open it
  in a terminal, where the package manager asks for confirmation (Settings ›
  General › Video and music, or the bar shown on the site). A distribution
  that ships the codecs with Sanaga builds it with `SANAGA_DISTRO=<name>`
  (e.g. `SANAGA_DISTRO=grassfield`): then Sanaga never offers to install them.
- An accent typed with two keys (`^` then `e`) in the very instant after a
  click in a page's field may come out without its accent on a slow or busy
  computer: WebKitGTK turns the input method on only once the page's process
  has answered, and hands the keys over meanwhile. Nothing is lost a moment
  later.
- DRM video (Netflix, Disney+, Prime Video, Spotify web…) needs Widevine,
  which no WebKitGTK browser has. Sanaga opens these sites in the Spotify app
  or in an installed browser that has Widevine (Chrome, Chromium with
  Widevine, Brave, Edge, Vivaldi, Firefox) — as an app window, and by itself
  if you choose so.
- The assistant: a tab's frames from other sites are not read (the engine
  keeps them apart); a PDF is read by Claude only; a video's subtitles are
  not read; there is no dictation. Outside tools (MCP) take an access
  token, not the sign-in windows (OAuth) some services ask for. The tools
  of a conversation are those it began with. The Claude side was checked
  against the documentation and a stand-in service (`tools/fake-model.py`),
  not against the real service: no key was at hand.
- Passkeys: WebKitGTK gives pages no WebAuthn (looked for in 2.52).
- Keeping a window on top and placing the floating video are done with
  Hyprland; on other desktops the desktop decides.
- Emoji in Sanaga's own interface are in colour when the system has a colour
  emoji font (black and white otherwise). Other alphabets there use the
  system's fonts. Right-to-left sentences (Arabic, Hebrew) read right
  wherever a title or a name is shown; in a field being typed in (the
  address bar), each word is drawn properly but the words follow one
  another from left to right until the text is shown elsewhere.
- Encrypted DNS (Settings › Privacy) goes through a small relay Sanaga
  runs on this computer, since the web engine has no setting for it: the
  pages' bytes pass through it untouched. It is not used together with a
  proxy (the proxy finds the sites' addresses itself), and the names of
  the home or office network stay with the system's DNS.
- Video recording has no sound; its size is the device's size on screen (use
  100 % zoom for sharper videos).
- Window moving, maximising and the title bar integration have extra support for
  Hyprland; other desktops use the standard GTK behaviour.

## Review

A strict, feature-by-feature check of Sanaga, with what was fixed:
[docs/REVIEW.md](docs/REVIEW.md).

## Stability

Can a site crash Sanaga, can a feature make it lag? What was looked for,
measured and fixed, and what stays out of reach:
[docs/STABILITY-AUDIT-2026-11-11.md](docs/STABILITY-AUDIT-2026-11-11.md).

## Interface

Settings, their search and navigation, the ✦ features: what was found and
fixed, and what still separates them from the very best:
[docs/UX-AUDIT-2026-11-11.md](docs/UX-AUDIT-2026-11-11.md).

## Audit

What people dislike in Chrome, Firefox and Safari, checked against Sanaga:
[docs/AUDIT.md](docs/AUDIT.md).

What the Dia browser does better than Sanaga, what it takes to get there,
and what was done of it:
[docs/DIA-AUDIT-2026-11-17.md](docs/DIA-AUDIT-2026-11-17.md).

## Roadmap

What is left before Sanaga is a production-ready daily browser, in order:
[docs/PRODUCTION.md](docs/PRODUCTION.md).

## Contributing

Contributions are welcome — bug reports, translations, devices, code. Please read
[CONTRIBUTING.md](CONTRIBUTING.md) and our [Code of Conduct](CODE_OF_CONDUCT.md).
Security issues: see [SECURITY.md](SECURITY.md).

## License

Sanaga is released under the [MIT License](LICENSE).
The bundled fonts (Inter, Noto Sans, Noto Serif) are under the SIL Open Font
License 1.1 — see [assets/FONTS-LICENSE.md](assets/FONTS-LICENSE.md).
The notices of the libraries built into the program are in
`THIRD-PARTY-NOTICES.txt` in each package (`python3 tools/notices.py` writes it).

*Sanaga is an independent project. It is not affiliated with Google, Apple,
Samsung or any other company. Product names such as Chrome, Safari, iPhone,
iPad, Pixel or Galaxy are used only to describe what the simulator imitates;
they belong to their owners. The device frames and browser bars are drawn by
Sanaga itself and contain no third-party logos or artwork.*
