# Security Policy

Sanaga is a web browser: it shows pages from anywhere on the internet, keeps
passwords (in the system keyring) and site data. Security reports are taken
seriously.

## Supported versions

Only the latest release receives security fixes during the 0.x series.

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report them privately through GitHub's private vulnerability reporting
(*Security → Report a vulnerability* in the repository), or contact a
maintainer directly. Please include:

- what an attacker can do (for example: read another site's data, run code,
  read saved passwords, escape the page);
- the steps or a page to reproduce it;
- your Sanaga version, distribution and WebKitGTK version.

We aim to acknowledge reports within a week and to keep you informed until the
issue is fixed. We are happy to credit you in the release notes if you wish.

## Scope

Sanaga relies on **WebKitGTK** to load and run web pages. Problems inside the
web engine itself should also be reported to the WebKitGTK project
(<https://webkitgtk.org/security.html>); keep your distribution's WebKitGTK
package up to date, as it brings the engine's security fixes.

Things that are in scope for Sanaga itself include: how Sanaga stores settings,
history and sessions; the password and AutoFill features; data imports from
other browsers; extensions handling; the scripts Sanaga adds to pages; and the
`sanaga://` internal pages.

## How Sanaga protects you (summary)

The last security audit and its fixes are in
[docs/SECURITY-AUDIT-2026-11-08.md](docs/SECURITY-AUDIT-2026-11-08.md).

- **Pages can't drive the browser.** Sanaga's own page scripts and its
  page-to-browser message channel live in an isolated JavaScript world, in the
  top frame only; a page or an iframe can neither see nor call them. Messages
  from a page that has navigated since are dropped, a forwarded keyboard
  shortcut must follow a real key press, and actions that change something
  (saving site settings, the floating video, the codec install, AI features)
  start only from Sanaga's own interface.
- **Passwords** stay in the system keyring and are filled only after you pick
  an account in Sanaga's bar, after the origin of the top-level page is checked
  again; frames are never filled.
- **Downloads** go to the Downloads folder under a safe name (a site can't
  choose another folder, never replaces a file, `.desktop`/`.service` files are
  made inert), are marked with where they came from (`user.xdg.origin.url`,
  `user.xdg.referrer.url`), and a site that starts a download by itself or
  several at once must be allowed first. The rule holds for every session: a
  profile's, a container's, a guest window's and each private one. A file
  saved from a private tab carries a neutral mark (`about:internet`) in place
  of its address. A click on a finished download opens documents, pictures,
  sound, video and archives, when the file's name, the type the system gives
  it and its content all agree, with the application the system has for the
  very type that was checked. Every other file is shown in its folder
  instead, and so is one whose application is a program that runs files
  (Java, Wine, a shell, an interpreter).
- **Questions of pages** (camera, location, downloads…) are shown on their own
  tab only, and are answered no when that tab closes or goes to another site;
  a private tab offers no answer that would be remembered.
- **The address bar** gives the address of the page on the screen, as do the
  questions and the settings of its site, until another page answers. An
  address you typed is shown while it is awaited, never with a padlock. What
  does not fit is cut from the path, then from the beginning of the name.
- **Private tabs** keep nothing: what is chosen in one about a site (its
  settings, the identity shown to it) is held in memory, counts in private
  tabs only and is forgotten with the last one, as is the list of its
  downloads.
- **Copied passwords** are marked as secrets
  (`x-kde-passwordManagerHint`), so that clipboard histories that heed it
  (Grassfield's) do not keep them, and leave the clipboard after a minute.
  What is copied in a private tab carries the same mark.
- **Crash reports** stay on the computer (`crashes/`, closed to other
  users) until the person sends one themselves; they hold where Sanaga
  stopped and the system's version, never a page's address, and the home
  folder's name is taken out.
- **Test software** can drive Sanaga only when it is started with
  `--automation`, in a window that keeps nothing and shares nothing with
  the profiles ([docs/AUTOMATION.md](docs/AUTOMATION.md)).
- **Page text and AI**: the text of a page is only sent to models run with no
  tools and no access to your files; their answer goes back into the page as
  plain text.
- **Your data**: Sanaga's folders are private (0700), its files 0600; temporary
  files go to private folders; the single-instance socket accepts only your
  own user and web addresses.
- **Network**: favicons come from WebKit with the page; Sanaga's own requests
  use the system's certificate authorities.
