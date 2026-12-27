#!/usr/bin/env python3
"""The address bar on the real window (WebKit included): it says the address
of the page on the screen, whatever is on its way to the tab. What the person
typed is said while it is awaited, with no padlock, and for its own load only.

    tools/address-test.py [target/debug/sanaga]

Needs a display and a debug build (the scripted steps are not in a release
build). It serves its own pages on this computer, one of them never answers,
in a profile of its own: nothing of yours is touched.
"""
import http.server
import os
import pathlib
import re
import socket
import subprocess
import sys
import tempfile
import threading

program = sys.argv[1] if len(sys.argv) > 1 else "target/debug/sanaga"
pace = float(os.environ.get("SLOW", "1"))

# a site that takes connections and never says a word
mute = socket.create_server(("127.0.0.1", 0), backlog=64)
MUTE = f"http://mute.localhost:{mute.getsockname()[1]}/"
held = []
reached = threading.Condition()


def never_answer():
    while True:
        held.append(mute.accept()[0])
        with reached:
            reached.notify_all()


PAGES = {
    "/plain": "",
    # a page that sends its own tab away, by way of another address
    "/leaves": "setTimeout(function () { location.href = '/away' }, 300)",
    # …when the mute site has just been asked for by the person (its own
    # requests are then answered, or given up by the engine)
    "/meanwhile": "function go() { setTimeout(function () { location.href = '/away' }, 500) } fetch('/reached').then(go, go)",
    "/meanwhile-same": "function go() { setTimeout(function () { location.href = '%s' }, 500) } fetch('/reached').then(go, go)" % MUTE,
    "/moves": "setTimeout(function () { history.pushState(0, '', '/moved#x') }, 300)",
}


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        body, more = b"", {}
        if self.path == "/away":
            status, more = 302, {"Location": MUTE}
        elif self.path == "/nothing":
            status = 204
        elif self.path == "/reached":
            with reached:
                reached.wait(30)
            status = 200
        elif self.path in PAGES:
            status = 200
            body = f"<title>{self.path[1:]}</title><p>{self.path}</p><script>{PAGES[self.path]}</script>".encode()
        else:
            status = 404
        self.send_response(status)
        if status != 204:
            self.send_header("Content-Type", "text/html")
            self.send_header("Content-Length", str(len(body)))
        for name, value in more.items():
            self.send_header(name, value)
        try:
            self.end_headers()
            self.wfile.write(body)
        except BrokenPipeError:
            pass  # (the page left meanwhile)

    def log_message(self, *_):
        pass


site = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=site.serve_forever, daemon=True).start()
threading.Thread(target=never_answer, daemon=True).start()
HOME = f"http://home.localhost:{site.server_port}"

# What is done in the tab, one step every two seconds, then what must be on
# the screen: the page, and the address asked for that the bar says (None:
# the page's own is there).
CASES = [
    ("a page that sends its tab to a site that does not answer", ["/leaves"], "/leaves", None),
    ("a typed address that does not answer", ["/plain", MUTE], "/plain", MUTE),
    ("the same, given up", ["/plain", MUTE, "stop"], "/plain", None),
    ("a typed address that sends the tab to another site", ["/plain", "/away"], "/plain", "/away"),
    ("a page that sends its tab away while a typed address is awaited", ["/meanwhile", MUTE], "/meanwhile", None),
    ("the same, to the very address that was typed", ["/meanwhile-same", MUTE], "/meanwhile-same", None),
    ("a typed address that has no page to show", ["/plain", "/nothing"], "/plain", None),
    ("a page that changes its own address", ["/moves"], "/moved#x", None),
]


def whole(address):
    return HOME + address if address and address.startswith("/") else address


steps, at = [], 5.0
for _, does, _, _ in CASES:
    for what in does:
        steps.append((at, "stoploading" if what == "stop" else "go:" + whole(what)))
        at += 2
    steps += [(at, "tabs"), (at, "address"), (at, "probe:location.href")]
    at += 1
steps.append((at, "quit"))

home = pathlib.Path(tempfile.mkdtemp(prefix="sanaga-address-"))
data = home / "data" / "sanaga"
data.mkdir(parents=True)
(data / "settings.txt").write_text("language=en\nlanguage_chosen=1\nhome=sanaga://newtab\n")
env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(home / "data"), XDG_CONFIG_HOME=str(home / "config"), XDG_CACHE_HOME=str(home / "cache"))
env["SANAGA_LIVE_TEST"] = ",".join(f"{t * pace:.1f}:{what}" for t, what in steps)
said = subprocess.run([program, "sanaga://newtab"], env=env, timeout=at * pace + 60, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, text=True, errors="replace", check=False).stderr

failed = 0
# (what was said after each case, from its line "live tabs" on)
parts = re.split(r"^(?=live tabs )", said, flags=re.M)[1:]
for i, (name, _, page, asked) in enumerate(CASES):
    part = parts[i] if i < len(parts) else ""
    tab, bar, there = (re.search(what, part, re.M) for what in (r"^live tabs \*(.*)$", r"^live address (.*)$", r"^live probe (.*)$"))
    typed = bar and re.search(r'asked=Some\("(.*?)"\)', bar[1])
    got = [found and found[1] for found in (there, tab, typed)]
    # (over http: no padlock in any of them)
    ok = got == [whole(page), whole(page), whole(asked)] and "Some(true)" not in bar[1]
    print(("ok      " if ok else "FAILED  ") + name)
    if not ok:
        failed += 1
        print(f"        the page is {got[0]}; said as the page's: {got[1]}; asked for: {got[2]}")
site.shutdown()
if failed:
    raise SystemExit(f"{failed} of {len(CASES)} failed")
print("address: all good")
