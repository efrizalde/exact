"""Read the shared desktop document fixture through the GTK accessibility tree."""
import http.server
from pathlib import Path
import subprocess
import tempfile
import urllib.request

from gi.repository import GLib
from desktop_test import close, display, find, spi, until
from submissions_test import service


def exercise(executable):
    fixture = Path(__file__).resolve().parents[3] / "macos/tests/reader"
    requests = []

    class Observer(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            self.send_response(200)
            self.end_headers()
            self.wfile.write(b"<b>Unexpected navigation</b>")

        do_POST = do_GET

    with service(Observer, 0) as server, tempfile.TemporaryDirectory() as tmp:
        url = f"http://127.0.0.1:{server.server_port}"
        with urllib.request.urlopen(url + "/control", timeout=5) as check:
            assert check.status == 200
        root = Path(tmp)
        page_source = (fixture / "app.contract").read_text()
        (root / "app.contract").write_text(
            page_source.rstrip() + '\n      button "After list" press=reset\n'
        )
        local = root / "nested.html"
        local.write_text("<p>Unexpected file</p>")
        page = (fixture / "message.html").read_text()
        probes = """<meta http-equiv="refresh" content="0;url=URL/refresh">
<style>
@import url('URL/styles');
@font-face { font-family: example; src: url(URL/font) }
body { background: url(URL/bg) }
body > div { position: absolute; top: 30px }
a { display: block; height: 30px; font-family: example, sans-serif }
</style>
<div><a href="URL/link">Ordinary</a>
<a href="URL/other" target="_blank">New window</a>
<a href="URL/download" download>Download</a>
<a href="data:text/html,Other">Data</a>
<form action="URL/form"><button>Submit</button></form>
<img alt="Icon" src="URL/image" onerror="document.body.innerText='Changed'">
<iframe width="1" height="1" src="URL/frame"></iframe>
<iframe width="1" height="1" src="FILE"></iframe></div>
""".replace("URL", url).replace("FILE", local.as_uri())
        (root / "message.html").write_text(page + probes)
        with subprocess.Popen([executable, root]) as app:
            try:
                drive(app)
            finally:
                if app.poll() is None:
                    app.terminate()
    assert requests == ["/control"], requests


def drive(app):
    def observe(description, read):
        def current():
            try:
                return read()
            except GLib.Error:
                # An old document can leave the accessibility bus during traversal.
                return None

        return until(app, description, current, timeout=45)

    def owner():
        return next((node for node in spi.Registry.getDesktop(0)
                     if node and node.get_process_id() == app.pid), None)

    root = observe("the reader process", owner)
    reset = observe("the reader controls", lambda: find(root, "Reset"))
    column = reset.parent

    def bounds(node):
        return tuple(node.queryComponent().getExtents(spi.WINDOW_COORDS))

    def layout(inline, local):
        def ready():
            frames = [w for w in list(column)[4:] if w and w.name != "After list"]
            if len(frames) != (3 if local else 2) or not all(frames):
                return None
            x, y, width, first = bounds(frames[0])
            if inline is None:
                if not 0 < first < 60 or not find(frames[0], refusal):
                    return None
            elif first != inline:
                return None
            if local:
                if bounds(frames[1]) != (x, y + first, width, local):
                    return None
                if not find(frames[1], "Local message"):
                    return None
            _, top, _, height = bounds(frames[-1])
            if top == y + first + local and height == 128 and find(frames[-1], "Message 0"):
                return first

        return observe(f"inline {inline} and bundled {local} above the list", ready)

    def send(*args):
        return subprocess.check_output(["xdotool", *map(str, args)], timeout=5, text=True).strip()

    def press(name):
        x, y, w, h = bounds(find(column, name))
        send("mousemove", "--window", window, x + w // 2, y + h // 2, "click", 1)

    refusal = "This document is unavailable. Use a bundled HTML file or an HTML data URL."
    layout(90, 486)
    window = send("search", "--all", "--pid", app.pid, "--name", "^Exact Reader$")
    send("windowfocus", window, "windowsize", window, 800, 1010)
    layout(90, 312)
    stops = sorted(column, key=lambda node: bounds(node)[1])
    assert len(stops) == 8
    for key, order in (("Tab", stops + stops[:1]), ("shift+Tab", reversed(stops))):
        for expected in order:
            send("key", key)
            observe(f"{key} to {expected.name} at {bounds(expected)}",
                    lambda: expected.getState().contains(spi.STATE_FOCUSED))

    for name in ("Ordinary", "New window", "Download", "Data", "Local message", "Submit"):
        link = observe(name, lambda: find(column, name))
        assert link.queryAction().doAction(0), name
        layout(90, 312)
        assert sum(child.getRole() == spi.ROLE_FRAME for child in root) == 1
    for message in ("Changed", "Script ran", "Unexpected navigation", "Unexpected file"):
        assert not find(column, message)
    press("Next")
    layout(218, 312)
    press("Unsupported")
    wide = layout(None, 312)
    send("windowsize", window, 300, 1010)
    assert layout(None, 486) > wide
    send("windowsize", window, 800, 1010)
    assert layout(None, 312) == wide
    for action in ("Reset", "Next", "Reset"):
        press(action)
    layout(62, 312)
    press("Toggle")
    layout(62, 0)
    press("Toggle")
    layout(62, 312)
    close(app, display.Display(), window)
