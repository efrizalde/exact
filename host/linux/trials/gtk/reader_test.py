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
        page_source = page_source.replace("  view:", """  state inlineLoads = 0
  state localLoads = 0
  action inlineLoaded:
    inlineLoads = inlineLoads + 1
  action localLoaded:
    localLoads = localLoads + 1
  view:""")
        page_source = page_source.replace('testId="inline"', 'testId="inline" load=inlineLoaded')
        page_source = page_source.replace('testId="message"', 'testId="message" load=localLoaded')
        page_source = page_source.replace('text "Toggle"', 'text `Toggle ${localLoads}`')
        page_source = page_source.replace('text "Unsupported"', 'text `Unsupported ${inlineLoads}`')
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
    def expect(name):
        observe(name, lambda: find(column, name))

    layout(90, 486)
    expect("Toggle 1")
    expect("Unsupported 1")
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
    expect("Unsupported 2")
    press("Unsupported 2")
    wide = layout(None, 312)
    send("windowsize", window, 300, 1010)
    assert layout(None, 486) > wide
    send("windowsize", window, 800, 1010)
    assert layout(None, 312) == wide
    expect("Unsupported 2")
    for action in ("Reset", "Next", "Reset"):
        press(action)
    layout(62, 312)
    press("Toggle 1")
    layout(62, 0)
    press("Toggle 1")
    layout(62, 312)
    expect("Toggle 2")
    close(app, display.Display(), window)


def exercise_bundle(executable):
    """The original page must drive Contract actions through its own WebView."""
    import shutil

    project = Path(__file__).resolve().parents[4] / "apps/caltrain"
    assets = ["deck/index.html", "deck/deck.css", "deck/deck.mjs",
              "deck/deck-chunk.mjs", "deck/deck.json"]
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        shutil.copytree(project / "deck", root / "deck")
        (root / "app.contract").write_text("""component App:
  state deckLoads = 0
  state deckMessage = ""
  state showing = true
  action recordDeckLoad:
    deckLoads = deckLoads + 1
  action recordDeckMessage(payload):
    deckMessage = payload
  action toggle:
    showing = !showing
    deckMessage = ""
  view:
    column width="100%":
      button "Toggle" press=toggle testId="toggle"
      text `Loads ${deckLoads}` testId="load-count"
      text `Received ${deckMessage}` testId="deck-message"
      if showing:
        iframe src="/deck/index.html" sandbox="allow-scripts allow-same-origin" width="100%" load=recordDeckLoad message=recordDeckMessage testId="deck-frame"
""")
        with subprocess.Popen([executable, root, "--bundle", *assets]) as app:
            try:
                drive_bundle(app)
            finally:
                if app.poll() is None:
                    app.terminate()


def drive_bundle(app):
    def owner():
        return next((node for node in spi.Registry.getDesktop(0)
                     if node and node.get_process_id() == app.pid), None)

    root = until(app, "the guest process", owner, timeout=45)

    def expect(name):
        return until(app, name, lambda: find(root, name), timeout=45)

    def bounds(node):
        return tuple(node.queryComponent().getExtents(spi.WINDOW_COORDS))

    def send(*args):
        return subprocess.check_output(["xdotool", *map(str, args)], timeout=5, text=True).strip()

    expect("Received deck-ready")
    expect("Loads 1")
    window = send("search", "--all", "--pid", app.pid, "--name", "^Exact Reader$")
    toggle = expect("Toggle")

    def click_page(role):
        # WebKit's embedded tree gives coordinates relative to the document.
        x, y, _, _ = bounds(list(toggle.parent)[-1])
        button = expect("navigation probe")
        target = next(child for child in button.parent if child.getRole() == role)
        left, top, w, h = bounds(target)
        fx, fy, _, _ = bounds(expect("Exact Reader"))
        send("mousemove", "--window", window, x - fx + left + w // 2, y - fy + top + h // 2, "click", 1)

    click_page(spi.ROLE_PARAGRAPH)
    expect("Received deck-tapped")
    click_page(spi.ROLE_PUSH_BUTTON)
    expect("Received attacker-navigating")
    click_page(spi.ROLE_PARAGRAPH)
    expect("Received deck-tapped")
    expect("Loads 1")
    assert toggle.queryAction().doAction(0)
    until(app, "document removal", lambda: len(list(toggle.parent)) == 3, timeout=45)
    assert toggle.queryAction().doAction(0)
    expect("Loads 2")
    expect("Received deck-ready")
    close(app, display.Display(), window)
