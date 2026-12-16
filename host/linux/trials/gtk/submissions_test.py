"""Exercise installed forms and app-owned Linux modules on a private display."""
import http.server
import json
import os
import shutil
import ssl
import subprocess
import sys
import tempfile
import threading
from contextlib import contextmanager
from pathlib import Path

from gi.repository import GLib

from desktop_test import interaction, spi, until


@contextmanager
def service(handler, port, context=None):
    with http.server.ThreadingHTTPServer(("127.0.0.1", port), handler) as server:
        if context:
            server.socket = context.wrap_socket(server.socket, server_side=True)
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield server
        finally:
            server.shutdown()
            thread.join(timeout=5)


class Json(http.server.BaseHTTPRequestHandler):
    def body(self):
        assert self.headers["Content-Type"] == "application/json"
        return json.loads(self.rfile.read(int(self.headers["Content-Length"])))

    def reply(self, result, status=200):
        body = json.dumps(result).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


@contextmanager
def window(executable):
    with subprocess.Popen([executable]) as app:
        try:
            def own():
                for node in spi.Registry.getDesktop(0):
                    try:
                        if node and node.get_process_id() == app.pid:
                            return node
                    except GLib.Error:
                        # The previous process may still be leaving the registry.
                        continue

            root = until(app, "application owner", own)

            def get(name, role=None):
                def find(node):
                    try:
                        if node.name == name and (role is None or node.getRole() == role):
                            return node
                        for child in node:
                            if child and (item := find(child)):
                                return item
                    except GLib.Error:
                        # Dismissal can retire an alert partway through a traversal.
                        return None
                return until(app, name, lambda: find(root))

            _, click, send = interaction(app)
            yield app, get, click, send
        finally:
            if app.poll() is None:
                app.terminate()


def focus(app, send, width=540):
    wid = subprocess.check_output([
        "xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid), "--name", "."
    ], text=True, timeout=5).splitlines()[0]
    send("windowfocus", "--sync", wid)
    send("windowsize", "--sync", wid, width, 780)


def inventory(executable):
    rows = [dict(id=1, title="Pencils", quantity=3)]
    effects = []
    applied = threading.Event()
    release = threading.Event()
    refreshed = threading.Event()

    class Inventory(Json):
        def do_GET(self):
            if self.path == "/api/items":
                self.reply(rows)
                if applied.is_set():
                    refreshed.set()
            elif self.path == "/api/items/1":
                self.reply(rows[0])
            else:
                self.send_error(404)

        def do_PATCH(self):
            assert self.path == "/api/items/1"
            edit = self.body()
            assert edit["id"] == "1" and edit["quantity"] == 3
            rows[0]["title"] = edit["title"]
            effects.append(edit)
            applied.set()
            if mode == "held":
                assert release.wait(10)
            elif mode == "confirmed":
                self.reply(rows[0])
            elif mode == "gateway":
                self.reply({}, 504)

    with service(Inventory, 43189):
        for mode, old, new in [
            ("lost", "Pencils", "Pens"),
            ("gateway", "Pens", "Pencils"),
            ("held", "Pencils", "Pens"),
            ("confirmed", "Pens", "Brushes"),
        ]:
            applied.clear()
            refreshed.clear()
            with window(executable) as (app, get, click, send):
                if effects:
                    assert get("I understand").queryAction().doAction(0)
                assert get(old).queryAction().doAction(0)
                focus(app, send)

                field = get("Title", spi.ROLE_TEXT)
                until(app, "editable", lambda: field.getState().contains(spi.STATE_EDITABLE))
                text = field.queryText()
                until(app, "original title", lambda: text.getText(0, text.characterCount) == old)
                # The loading status occupies a line above Title. GTK publishes
                # the new value before the next allocation removes that line.
                heading = get("Edit item", spi.ROLE_HEADING)
                label = get("Title", spi.ROLE_LABEL)

                def editor_placed():
                    def bounds(node):
                        return node.queryComponent().getExtents(spi.WINDOW_COORDS)

                    header, caption, entry = map(bounds, [heading, label, field])
                    return (caption.height > 0 and header.y + header.height == caption.y
                            and abs(entry.y - caption.y - caption.height) <= 2)

                until(app, "editor layout without loading status", editor_placed)
                click(field)
                until(app, "title focus", lambda: field.getState().contains(spi.STATE_FOCUSED))
                send("key", "ctrl+a")
                until(app, "selected title", lambda: text.getNSelections() == 1
                      and tuple(text.getSelection(0)) == (0, len(old)))
                send("type", new)
                until(app, "updated title", lambda: text.getText(0, text.characterCount) == new)
                save = get("Save")
                until(app, "valid draft", lambda: save.getState().contains(spi.STATE_SENSITIVE))
                assert save.queryAction().doAction(0)
                assert applied.wait(5)
                assert effects[-1]["title"] == new, effects
                if mode == "confirmed":
                    assert refreshed.wait(5)
                    assert get("Settings").queryAction().doAction(0)
                    get("Show item counts")
                elif mode != "held":
                    get("I understand")
            if mode == "held":
                release.set()
        assert len(effects) == 4 and effects[0] == effects[2], effects
        with window(executable) as (_, get, _, _):
            get("Brushes")
        assert len(effects) == 4
        print("Inventory lost reply, gateway timeout, interruption and fresh save passed")


def studio(executable):
    effects = []
    cards = [dict(name=name, host="Linux", live=False, refreshing=False, current=True,
                  refused=None, preview=None) for name in ("Paper", "Canvas", "Brush")]
    board = dict(design="Sketch", bounds=dict(live=1, refreshes=1), cards=cards)
    reads = []

    class Studio(Json):
        def do_GET(self):
            assert self.path == "/board"
            reads.append(len(effects))
            cards[-1]["current"] = len(reads) > 1
            cards[-1]["refused"] = None if len(reads) == 1 else "No brush preview"
            self.reply(board)

        def do_POST(self):
            effects.append(self.path)
            if self.path == "/edit":
                assert self.body() == dict(token="note.ink", value="indigo")
                board["design"] = "indigo"
            else:
                cards[0]["live"] = self.path == "/select/Paper"
            self.reply(dict(accepted=True, refused=None))

    with service(Studio, 4740), window(executable) as (app, get, click, send):
        get("No brush preview")
        focus(app, send, 940)
        click(get("Select"))
        click(get("Deselect"))
        until(app, "deselection", lambda: 2 in reads)
        click(get("note.ink"))
        send("type", "indigo")
        click(get("Set note.ink"))
        until(app, "edit", lambda: 3 in reads)
        assert reads[:2] == [0, 0] and 1 in reads
        assert effects == ["/select/Paper", "/deselect/Paper", "/edit"]
        assert board["design"] == "indigo"
        print("Studio refresh, selection and edit passed")


def certificate(folder):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=folder, check=True, stderr=subprocess.PIPE)
    key = ["-newkey", "rsa:2048", "-nodes"]
    openssl("req", "-x509", *key, "-keyout", "ca.key", "-out", "ca.pem", "-days", "1",
            "-subj", "/CN=Fixture", "-addext", "basicConstraints=critical,CA:TRUE")
    openssl("req", *key, "-subj", "/CN=shop.example", "-keyout", "leaf.key", "-out", "leaf.csr")
    (folder / "extensions").write_text(
        "subjectAltName=DNS:shop.example,IP:127.0.0.1\n"
        "extendedKeyUsage=serverAuth\nbasicConstraints=CA:FALSE\n"
    )
    openssl("x509", "-req", "-in", "leaf.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-out", "leaf.pem", "-days", "1", "-extfile", "extensions")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(folder / "leaf.pem", folder / "leaf.key")
    return context


def check_photo(app, get):
    from desktop_test import display, X
    connection = display.Display()
    try:
        root = connection.screen().root
        image = get("Hearthline Jacket, image 1 of 3", spi.ROLE_IMAGE)

        def painted():
            x, y, w, h = image.queryComponent().getExtents(spi.WINDOW_COORDS)
            if min(w, h) < 32:
                return False
            point = root.get_image(x + w // 2, y + h // 3, 1, 1, X.ZPixmap, 0xFFFFFF)
            blue, green, red = point.data[:3]
            # The JPEG encoder rounds samples in the colour conversion.
            return abs(red - 36) <= 3 and abs(green - 178) <= 3 and abs(blue - 115) <= 3

        until(app, "product JPEG pixels", painted)
    finally:
        connection.close()


def item_codes(executable, searches):
    def text(field):
        value = field.queryText()
        return value.getText(0, value.characterCount)

    with window(executable) as (app, get, click, send):
        get("Outer Layers")
        focus(app, send)
        assert get("Search").queryAction().doAction(0)
        for code in ("  jkt-12  ", "wEsT-7"):
            field = get("Enter item code", spi.ROLE_TEXT)
            assert text(field) == ""
            click(field)
            send("type", "--delay", 10, code)
            until(app, "item code", lambda: text(field) == code)
            query = get("Search products", spi.ROLE_TEXT)
            click(query)
            assert text(query) == ""
            click(field)
            assert text(field) == code
            send("key", "Return")
            expected = code.strip().upper()
            until(app, "normalized search", lambda: text(query) == expected and expected in searches)
            get("81 results")
            click(query)
            send("key", "ctrl+a", "BackSpace")
        assert text(get("Enter item code", spi.ROLE_TEXT)) == ""
        assert searches == ["JKT-12", "WEST-7"], searches


def build_provider(cli, root):
    output = subprocess.check_output(
        [cli, "build", "linux", "--release", "--json"], cwd=root, text=True, timeout=900
    )
    result = json.loads(output)["result"]
    assert result["host"]["runner"] == "exact-linux-provider"
    return result["product_path"]


def badge(cli, folder):
    from desktop_test import display, X

    root = folder / "badge"
    shutil.copytree("apps/badge", root, ignore=shutil.ignore_patterns("target", ".exact"))
    executable = build_provider(cli, root)
    with window(executable) as (app, get, click, send):
        def activate(title):
            assert get(title, spi.ROLE_PUSH_BUTTON).queryAction().doAction(0)

        def foreground(title):
            wid = subprocess.check_output([
                "xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid),
                "--name", f"^{title}$",
            ], text=True, timeout=5).strip()
            send("windowfocus", "--sync", wid)
            frame = get(title, spi.ROLE_FRAME)
            until(app, title, lambda: frame.getState().contains(spi.STATE_ACTIVE))

        def edit(title):
            foreground("Badge")
            activate(title)
            get("Done", spi.ROLE_PUSH_BUTTON)
            foreground("Crop badge")

        def preview(square):
            x, y, w, h = get("Badge preview", spi.ROLE_IMAGE).queryComponent().getExtents(
                spi.WINDOW_COORDS
            )
            side = min(w, h)
            if side < 64:
                return
            image = connection.screen().root.get_image(
                x + (w - side) // 2, y + (h - side) // 2, side, side, X.ZPixmap, 0xFFFFFF
            )
            # The original has a gold corner. The round preview clips it away.
            offset = 4 * ((side // 10) * side + side // 10)
            corner = image.data[offset:offset + 3]
            center = 4 * ((side // 2) * side + side // 2)
            if corner == image.data[center:center + 3]:
                return
            if square == (corner == bytes([90, 213, 252])):
                return image.data

        get("Original")
        focus(app, send, 620)
        connection = display.Display()
        try:
            foreground("Badge")
            original = until(app, "square original", lambda: preview(True))
            edit("Crop badge")
            activate("Cancel")
            get("Cancelled. Your badge is unchanged.")
            get("Original")
            edit("Crop badge")
            get("Zoom", spi.ROLE_SLIDER).queryValue().currentValue = 2
            get("480 px")
            activate("Rotate")
            area = get("Move the illustration with the arrow keys or drag it", spi.ROLE_IMAGE)
            click(area)
            until(app, "crop focus", lambda: area.getState().contains(spi.STATE_FOCUSED))
            send("key", "Right")
            activate("Done")
            get("480 × 480 px")
            crop = until(app, "round preview", lambda: preview(False))
            edit("Edit again")
            send("key", "Escape")
            get("Cancelled. Your badge is unchanged.")
            get("480 × 480 px")
            until(app, "preserved crop", lambda: preview(False) == crop)
            activate("Reset")
            get("Original")
            until(app, "original after reset", lambda: preview(True) == original)
            edit("Crop badge")
            # A GTK modal blocks window manager requests to the parent. Use its Close button.
            activate("Close")
            assert app.wait(timeout=5) == 0
        finally:
            connection.close()
    with window(executable) as (_, get, _, _):
        get("Original")
        get("Crop the illustration into a round badge.")
    print("Badge crop, cancel, reset and relaunch passed")


def stocktake(cli, folder):
    root = folder / "stocktake"
    shutil.copytree("apps/stocktake", root, ignore=shutil.ignore_patterns("target", ".exact"))
    executable = build_provider(cli, root)
    with window(executable) as (_, get, _, _):
        get("Scan label", spi.ROLE_PUSH_BUTTON)
        get("Product code LIME-42", spi.ROLE_IMAGE)
        assert get("Try LIME-42").queryAction().doAction(0)
        get("Total units · 1")
    with window(executable) as (_, get, _, _):
        assert get("All counts").queryAction().doAction(0)
        get("LIME-42  ·  1")
    path = folder / "exact/apps/dev.exact.stocktake/modules/stock/stock-v1"
    path.write_text("damaged\n")
    with window(executable) as (_, get, _, _):
        assert get("Try LIME-42").queryAction().doAction(0)
        get("Use 1–48 letters, digits, dots, underscores or dashes.")
        assert path.read_text() == "damaged\n"


def shop(cli, folder, check_product=check_photo):
    searches = []
    project = Path("apps/shop")
    operations = []
    fixtures = {
        "Home": "home", "CollectionProducts": "collection-1",
        "Product": "product-hearthline", "CartCreate": "cart-create",
        "CartLinesUpdate": "cart-update-2",
    }

    import gi
    gi.require_version("GdkPixbuf", "2.0")
    from gi.repository import GdkPixbuf

    photo = GdkPixbuf.Pixbuf.new(GdkPixbuf.Colorspace.RGB, False, 8, 32, 24)
    photo.fill(0x24B273FF)
    _, jpeg = photo.save_to_bufferv("jpeg", ["quality"], ["100"])
    served = threading.Event()

    class Shop(Json):
        def do_GET(self):
            if self.path != "/images/hearthline-jacket.jpg?width=1080":
                self.send_error(404)
                return
            assert {"image/jpeg", "image/webp", "image/png"} <= set(self.headers["Accept"].split(", "))
            self.send_response(200)
            self.send_header("Content-Type", "image/jpeg")
            self.end_headers()
            self.wfile.write(jpeg)
            served.set()

        def do_POST(self):
            assert self.path == "/api"
            request = self.body()
            operation = request["operationName"]
            operations.append(operation)
            if operation == "CartLinesUpdate":
                assert request["variables"]["lines"] == [{"id": "line-outer-01", "quantity": 2}]
            if operation == "Search":
                searches.append(request["variables"]["query"])
                fixture = "search-1"
            else:
                fixture = fixtures[operation]
            file = project / "data" / (fixture + ".json")
            self.reply(json.loads(file.read_text().replace("https://shop.example", origin)))

    with service(Shop, 0, certificate(folder)) as server:
        origin = f"https://127.0.0.1:{server.server_port}"
        root = folder / "shop"
        shutil.copytree(project / "modules", root / "modules")
        for source in [*project.glob("*.contract"), project / "app.json"]:
            text = source.read_text().replace("https://shop.example", origin)
            (root / source.name).write_text(text)
        executable = build_provider(cli, root)
        os.environ["HTTPS_PROXY"] = "http://127.0.0.1:1"
        with window(executable) as (_, get, _, _):
            get("Retry")
            assert not operations
        os.environ["SSL_CERT_FILE"] = str(folder / "ca.pem")
        with window(executable) as (app, get, _, _):
            assert get("Outer Layers").queryAction().doAction(0)
            # Home and the collection both contain this jacket.
            get("Featured")
            for name in ["Hearthline Jacket, $123.58", "Add to cart · $123.58", "Increase quantity"]:
                action = get(name)
                if name.startswith("Add to cart"):
                    until(app, "JPEG request", served.is_set)
                    check_product(app, get)
                assert action.queryAction().doAction(0)
            get("$247.16")
            assert operations == list(fixtures), operations
        item_codes(executable, searches)
        print("Shop HTTPS trust, product JPEG, cart, quantity and item codes passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as data:
        os.environ["XDG_DATA_HOME"] = data
        inventory(sys.argv[1])
        studio(sys.argv[2])
        if len(sys.argv) > 3:
            badge(sys.argv[3], Path(data))
            stocktake(sys.argv[3], Path(data))
            shop(sys.argv[3], Path(data))
