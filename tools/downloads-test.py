#!/usr/bin/env python3
"""Downloads on the real window (WebKit included): a file is never replaced and
a site that starts a download by itself is asked about, in a normal tab, in a
private one, and in the private session made after the first one ended.

    tools/downloads-test.py [target/debug/sanaga]

Needs a display and a debug build (the scripted clicks are not in a release
build). It serves its own pages on 127.0.0.1, in a profile and a Downloads
folder of its own: nothing of yours is touched.
"""
import http.server
import os
import pathlib
import subprocess
import sys
import tempfile
import threading

program = sys.argv[1] if len(sys.argv) > 1 else "target/debug/sanaga"
MINE = b"my own document"


asked = []


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        asked.append(self.path)
        if self.path.startswith("/file"):
            self.send_response(200)
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Content-Disposition", 'attachment; filename="report.pdf"')
            body = b"from the site"
        else:
            # (a page that starts a download by itself)
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            body = b"<title>page</title><p>hello</p><script>setTimeout(function () { location.href = '/file' }, 300)</script>"
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
threading.Thread(target=server.serve_forever, daemon=True).start()
site = f"http://127.0.0.1:{server.server_port}"
slow = float(os.environ.get("SLOW", "1"))


def run(name, steps, seconds):
    """Start Sanaga on a new profile, run the steps, and give what is in Downloads."""
    home = pathlib.Path(tempfile.mkdtemp(prefix="sanaga-dl-"))
    downloads = home / "Downloads"
    downloads.mkdir()
    (downloads / "report.pdf").write_bytes(MINE)
    data = home / "data" / "sanaga"
    data.mkdir(parents=True)
    (data / "settings.txt").write_text("language=en\nlanguage_chosen=1\nhome=sanaga://newtab\n")
    asked.clear()
    script = ",".join(f"{t * slow:.1f}:{what}" for t, what in steps + [(seconds, "quit")])
    env = dict(os.environ, HOME=str(home), XDG_DATA_HOME=str(home / "data"), XDG_CONFIG_HOME=str(home / "config"), XDG_CACHE_HOME=str(home / "cache"), SANAGA_LIVE_TEST=script)
    subprocess.run([program, "sanaga://newtab"], env=env, timeout=seconds * slow + 60, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, check=False)
    found = {f.name: f.read_bytes() for f in downloads.iterdir()}
    origin = {}
    for f in downloads.iterdir():
        try:
            origin[f.name] = os.getxattr(f, "user.xdg.origin.url").decode()
        except OSError:
            origin[f.name] = None
    written = "".join(f.read_text(errors="replace") for f in data.glob("*.t*") if f.is_file())
    print(f"{name}: {sorted(found)} {origin}")
    return found, origin, written


failed = []


def check(ok, what):
    print(("ok      " if ok else "FAILED  ") + what)
    if not ok:
        failed.append(what)


go = lambda t, path: [(t, "addr"), (t + 0.5, f"type:{site}{path}"), (t + 1, "key:Enter")]
# a file asked for by its address, in a private tab: kept beside the one there
found, origin, written = run("private tab", [(4, "private")] + go(5, "/file"), 14)
check(found.get("report.pdf") == MINE, "the person's file is untouched")
check(found.get("report (2).pdf") == b"from the site", "the file asked for is there, under a free name")
check(origin.get("report (2).pdf") in (None, "about:internet"), "it does not say which site it came from")
check("127.0.0.1" not in written, "no list on the disk names the site")
# the first private session ended, another began
found, _, _ = run("second private session", [(4, "private"), (6, "close"), (8, "private")] + go(9, "/file"), 18)
check(found.get("report.pdf") == MINE, "the person's file is untouched in the next private session")
check(found.get("report (2).pdf") == b"from the site", "and the file asked for is there")
# a page that starts one by itself: asked first, nothing written meanwhile
for name, steps in (("normal tab", []), ("private tab", [(4, "private")]), ("second private session", [(4, "private"), (6, "close"), (8, "private")])):
    start = steps[-1][0] + 1 if steps else 4
    found, _, _ = run(name + ", a page that downloads by itself", steps + go(start, "/"), start + 14)
    check("/" in asked and "/file" in asked, f"{name}: the page was opened and asked for its file")
    check(found == {"report.pdf": MINE}, f"{name}: nothing is written before the person answers")

server.shutdown()
if failed:
    raise SystemExit(f"{len(failed)} check(s) failed")
print("downloads: all good")
