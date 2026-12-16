"""Exercise the compiled Contract HUD and the GPU behind it on X11."""
import pyatspi as spi


def steer(app, identifier, send, until):
    """In the 540 by 840 window only steering can take the white ship this far."""
    from Xlib import X, display
    from Xlib.ext import xtest

    d = display.Display()
    root = d.screen().root
    away = root.create_window(680, 200, 40, 40, 0, X.CopyFromParent)
    away.map()
    d.sync()

    def visible(x, y, width, height):
        pixels = root.get_image(x, y, width, height, X.ZPixmap, 0xffffff).data
        return pixels.count(b"\xff\xff\xff") > 65

    def drag(x):
        for i in range(12):
            xtest.fake_input(d, X.MotionNotify, time=4, x=x + i, y=225)
        d.sync()

    try:
        xtest.fake_input(d, X.MotionNotify, x=450, y=240)
        xtest.fake_input(d, X.ButtonPress, 1)
        d.sync()
        until(app, "steering right", lambda: drag(465) or visible(354, 260, 137, 154))
        send("windowfocus", "--sync", away.id)
        send("windowfocus", "--sync", identifier)
        # A change of focus retires the contact even before the mouse is up.
        until(app, "automatic patrol", lambda: drag(40) or visible(180, 448, 180, 84))
    finally:
        xtest.fake_input(d, X.ButtonRelease, 1)
        away.destroy()
        d.sync()
        d.close()


def garden(app, get, click, send, identifier, bounds, until):
    from Xlib import X, display

    get("20c")
    send("windowsize", identifier, 1000, 840)
    until(app, "desktop garden", lambda: bounds("Garden")[0] > 750)
    d = display.Display()
    try:
        def gold():
            x, y, _, height = bounds("20c")
            window = d.create_resource_object("window", int(identifier))
            pixels = window.get_image(x - 22, y, 22, height, X.ZPixmap, 0xffffff).data
            return sum(r > 210 and g > 155 and b < 125
                       for b, g, r in zip(pixels[0::4], pixels[1::4], pixels[2::4])) > 25

        until(app, "authored gold coin next to balance", gold)
    finally:
        d.close()
    get("Water (Q)")
    send("key", "e")
    get("Held: None (0)")
    send("key", "q")
    get("Water 2/3")
    get("Refill (R)")
    click(get("Shop"))
    get("Seed Shop")
    click(get("Buy"))
    get("Held: Carrot (1)")
    get("Bought Carrot seed (-10c)")
    # 'r' in a search must reach the editor without refilling the can.
    x, y, _, _ = bounds("Carrot")
    send("mousemove", "--window", identifier, x + 90, y - 23, "click", 1)
    send("type", "straw")
    get("Clear")
    get("Strawberry")
    get("Water 2/3")
    assert get("Clear").queryAction().doAction(0)
    get("Carrot")
    for button, title in [("Bag (0)", "Backpack (0)"), ("Market", "Market Orders"),
                          ("Garden", "Garden & View")]:
        click(get(button))
        get(title)
    click(get("Garden"))
    send("key", "r")
    get("Water 3/3")


def play(app, case, get, click, send, identifier, bounds, until):
    if case == "plant":
        return garden(app, get, click, send, identifier, bounds, until)
    if case == "world":
        from Xlib import X, display

        def chimes():
            pixels = d.screen().root.get_image(300, 284, 150, 98, X.ZPixmap, 0xffffff).data
            return sum(b > 175 and g > 160 and r < 100 for b, g, r in
                       zip(pixels[0::4], pixels[1::4], pixels[2::4])) > 250

        get("Score 0")
        send("windowsize", identifier, 540, 840)
        until(app, "tall canvas", lambda: bounds("Fire")[1] > 712)
        d = display.Display()
        try:
            until(app, "cyan chimes on the right", chimes)
        finally:
            d.close()
        click(get("Aim Right"))
        get("Aim 8°")
        click(get("Fire"))
        get("Shots 4")
        get("Flying...")
        click(get("Rewind"))
        get("Shots 5")
        get("Shards 1")
        get("Score 50")
        click(get("Reset"))
        get("Score 0")
        get("Aim 0°")
        return

    def named(prefix, node):
        if node.name.startswith(prefix):
            return node.name
        for child in node:
            if child and (name := named(prefix, child)):
                return name

    def label(prefix):
        return named(prefix, spi.Registry.getDesktop(0))

    get("DrawIndexedIndirect")
    get("Blur: GPU · Pango")
    send("windowsize", identifier, 540, 840)
    until(app, "tall canvas", lambda: bounds("PULSE")[1] > 705)
    steer(app, identifier, send, until)
    before = label("Painter ")
    until(app, "next frame", lambda: (now := label("Painter ")) and now != before)
    click(get("BLUR"))
    get("Blur: Flat · Pango")
    click(get("RST"))
    get("Blur: GPU · Pango")
    get("Drones 24")
    click(get("PULSE"))
    click(get("SPAWN"))
    until(app, "spawned", lambda: label("Wave 2 "))
    click(get("RST"))
    get("Drones 24")
    until(app, "reset", lambda: label("Wave 1 "))


def saved(executable, case, interaction, request_close, find):
    """Protect progress against concurrent writers, incompatible versions and damage."""
    import hashlib
    import os
    import subprocess
    import tempfile
    from contextlib import contextmanager
    from pathlib import Path
    from Xlib import display

    initial, command, expected = {
        "world": ("Aim 0°", "Aim Right", "Aim 8°"),
        "swarm": ("Blur: GPU · Pango", "BLUR", "Blur: Flat · Pango"),
        "plant": ("Held: Carrot (1)", "Act (E)", "Held: None (0)"),
    }[case]

    @contextmanager
    def launch():
        with subprocess.Popen([executable, "--keep"], env=environment) as app:
            try:
                get, click, _ = interaction(app)
                yield app, get, click
            finally:
                if app.poll() is None:
                    app.terminate()

    def finish(app, retry=None):
        windows = subprocess.check_output([
            "xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."
        ], text=True).splitlines()
        connection = display.Display()
        try:
            request_close(connection, windows[-1])
            if retry is not None:
                retry()
            assert app.wait(timeout=5) == 0
        finally:
            connection.close()

    with tempfile.TemporaryDirectory() as root:
        environment = dict(os.environ, XDG_DATA_HOME=root, GDK_BACKEND="x11", GSK_RENDERER="cairo")
        with launch() as (app, get, click):
            get(initial)
            click(get(command))
            get(expected)
            # Replace the lease file in this test's private directory.
            # The writer must keep the game alive until we can restore it.
            owner, = Path(root).glob("exact/trials/*/*/**/owner")
            moved = owner.rename(owner.with_name("moved"))
            owner.touch()

            def retry():
                button = get("Retry")
                moved.replace(owner)
                assert button.queryAction().doAction(0)

            finish(app, retry)
        slot, = Path(root).glob("exact/trials/*/*/**/blob-*")
        with launch() as (app, get, click):
            get(expected)
            with launch() as (other, lookup, _):
                alert = lookup("Game unavailable")
                while alert.getRole() != spi.ROLE_DIALOG:
                    alert = alert.parent
                assert find(alert, "Close").queryAction().doAction(0)
                assert other.wait(timeout=5) != 0
            finish(app)
        damaged = bytearray(slot.read_bytes())
        payload = b"different format"
        incompatible = hashlib.sha256(payload).digest() + payload
        slot.write_bytes(incompatible)
        with launch() as (app, get, _):
            alert = get("Game unavailable")
            while alert.getRole() != spi.ROLE_DIALOG:
                alert = alert.parent
            assert not find(alert, "Archive and start over")
            assert find(alert, "Close").queryAction().doAction(0)
            assert app.wait(timeout=5) != 0
        assert slot.read_bytes() == incompatible
        damaged[-1] ^= 1
        slot.write_bytes(damaged)
        with launch() as (app, get, _):
            alert = get("Archive and start over")
            while alert.getRole() != spi.ROLE_DIALOG:
                alert = alert.parent
            assert find(alert, "Close").queryAction().doAction(0)
            assert app.wait(timeout=5) == 0
        assert slot.read_bytes() == damaged
        with launch() as (app, get, click):
            archive = get("Archive and start over")
            assert slot.read_bytes() == damaged
            click(archive)
            get(initial)
            finish(app)
        assert slot.read_bytes() != damaged
        assert any(p.read_bytes() == damaged for p in slot.parent.glob("blob-*") if p != slot)
        print(case, "retry, relaunch, contention, format and recovery passed")


def edit_game(executable, driver):
    """Reject an invalid command and a failed Vulkan mount without losing the old game."""
    import json
    import os
    import shutil
    import subprocess
    import tempfile
    from pathlib import Path
    from gi.repository import GLib
    from Xlib import display
    from desktop_test import interaction, close, find, until

    with tempfile.TemporaryDirectory() as data:
        private = Path(data)
        root = private / "project"
        shutil.copytree("apps/chronobounce", root, ignore=shutil.ignore_patterns("target"))
        path = root / "app.contract"
        original = path.read_text()
        # Mask only the replacement process's loader input. The first game has
        # already opened its device and must still take commands.
        manifest = private / "driver.json"
        shutil.copyfile(driver, manifest)
        env = dict(os.environ, XDG_DATA_HOME=data, VK_DRIVER_FILES=str(manifest))
        errors = private / "errors"
        connection = display.Display()
        with errors.open("wb") as log, subprocess.Popen(
            [str(Path(executable).resolve()), "dev", "linux", "--json"],
            cwd=root, env=env, stdout=subprocess.PIPE, stderr=log,
        ) as cli:
            try:
                get, click, _ = interaction(cli)

                def windows():
                    matches = subprocess.run(
                        ["xdotool", "search", "--onlyvisible", "--name", "^ChronoBounce .*trial$"],
                        capture_output=True, text=True, timeout=5,
                    )
                    return matches.stdout.splitlines()

                def replace(source):
                    tmp = private / "new.contract"
                    tmp.write_text(source)
                    tmp.replace(path)

                def seen(name):
                    try:
                        return find(spi.Registry.getDesktop(0), name)
                    except GLib.Error:
                        return None

                get("Aim 0°")
                first, = windows()
                click(get("Aim Right"))
                get("Aim 8°")
                replace(original.replace('say("fire")', 'say("bad")'))
                until(cli, "invalid command", lambda: "declared postMessage" in errors.read_text())
                assert windows() == [first]
                get("Aim 8°")
                manifest.write_text("{}")
                replace(original.replace('text "Aim Left"', 'text "Unavailable"'))
                until(cli, "failed candidate", lambda: "did not present" in errors.read_text())
                assert windows() == [first]
                click(get("Aim Right"))
                get("Aim 16°")
                shutil.copyfile(driver, manifest)
                replace(original.replace('button press=say("fire")',
                                         'button press=say("fire"):\n            text "Launch"\n'
                                         '          button press=say("fire")'))
                until(cli, "edited button", lambda: seen("Launch"))
                until(cli, "single replacement", lambda: len(windows()) == 1 and first not in windows())
                get("Aim 0°")
                click(get("Launch"))
                get("Shots 4")
                close(cli, connection, windows()[0])
                assert json.loads(cli.stdout.read())["result"]["rebuilds"] == 2
                assert not windows()
                print("Game edit, refusal, failed mount and replacement passed")
            except Exception:
                print(errors.read_text()[-1000:])
                raise
            finally:
                if cli.poll() is None:
                    cli.terminate()
                connection.close()
