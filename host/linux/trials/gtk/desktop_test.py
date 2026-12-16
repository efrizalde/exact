"""Drive the GTK trials and installed Linux apps through the display and read it through AT-SPI."""
import json
import os
import threading
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import pyatspi as spi
from gi.repository import GLib
from Xlib import X, display, protocol


def until(app, description, read, timeout=10):
    end = time.monotonic() + timeout
    while time.monotonic() < end:
        if app.poll() is not None:
            raise AssertionError(f"app exited {app.returncode} before {description}")
        if value := read():
            return value
        time.sleep(0.05)
    raise AssertionError(f"did not observe {description}")


def find(root, name, role=None):
    if root.name == name and (role is None or root.getRole() == role):
        return root
    for child in root:
        # A route change can remove a child during this traversal.
        if child is None:
            continue
        try:
            if item := find(child, name, role):
                return item
        except GLib.Error as error:
            # AT-SPI can still list a window after its process exits.
            if error.domain != "atspi_error" or error.code != 0:
                raise


def interaction(app):
    def get(name, role=None):
        return until(app, name, lambda: find(spi.Registry.getDesktop(0), name, role))

    def send(*args):
        subprocess.run(["xdotool", *map(str, args)], timeout=5, check=True)

    def click(widget):
        # GTK can report a 12 by 10 style box before allocating the widget.
        # All pointer targets in these fixtures have at least 24 pixels per side.
        def allocated():
            x, y, w, h = widget.queryComponent().getExtents(spi.WINDOW_COORDS)
            if x >= 0 and y >= 0 and w >= 24 and h >= 24:
                return x, y, w, h

        x, y, w, h = until(app, f"layout of {widget.name}", allocated)
        send("mousemove", x + w // 2, y + h // 2, "click", 1)

    return get, click, send


def drive(app, notes, reopened=False):
    connection = display.Display()
    root = connection.screen().root
    get, click, send = interaction(app)
    get("Ideas, sorted" if reopened else "Ideas" if notes else "Saved:  (0)")
    window = subprocess.check_output(
        ["xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid),
         "--name", "^Notes" if notes else "^Exact$"], timeout=5, text=True
    ).strip()
    send("windowfocus", "--sync", window)

    if reopened:
        assert get("Ideas, sorted").getRole() == spi.ROLE_PUSH_BUTTON
    elif notes:
        drive_notes(app, get, click, send)
    else:
        drive_form(app, root, window, get, click, send)
    close(app, connection, window)


def drive_notes(app, get, click, send):
    def bounds(widget):
        return widget.queryComponent().getExtents(spi.WINDOW_COORDS)

    groceries = get("Groceries")
    ideas = get("Ideas")
    assert ideas.getRole() == spi.ROLE_PUSH_BUTTON
    until(app, "laid out list", lambda: bounds(ideas)[3] >= 24)
    _, top, _, height = bounds(groceries)
    assert height > 0 and top + height <= bounds(ideas)[1]
    click(ideas)
    title = get("Title")
    assert title.getRole() == spi.ROLE_TEXT
    click(title)

    def value(field):
        text = field.queryText()
        return text.getText(0, text.characterCount)

    until(app, "original title", lambda: value(title) == "Ideas")
    send("key", "End")
    send("type", "--delay", 1, ", sorted")
    until(app, "edited title", lambda: value(title) == "Ideas, sorted")
    click(get("Save"))
    send("key", "alt+Left")
    activated = get("Ideas, sorted").queryAction().doAction(0)
    assert activated
    reopened = get("Title")
    until(app, "reopened title", lambda: value(reopened) == "Ideas, sorted")
    click(get("Back"))
    get("Groceries")


def drive_form(app, root, window, get, click, send):
    # The Xvfb window is at the origin. Read the form's left padding.
    def background(rgb):
        def shown():
            return root.get_image(12, 128, 1, 1, X.ZPixmap, 0xFFFFFF).data[:3] == rgb

        until(app, f"displayed colour {rgb.hex()}", shown)

    background(bytes.fromhex("e1e1e1"))
    field = get("Project name")
    assert not get("Unavailable").getState().contains(spi.STATE_SENSITIVE)
    click(get("Unavailable"))
    click(field)
    send("type", "--delay", 1, "Exp")
    get("Draft: Exp")
    send("key", "Home", "Right", "Delete", "x", "End", "o")
    get("Draft: Expo")
    send("key", "ctrl+a", "ctrl+c", "End", "ctrl+v")
    get("Draft: ExpoExpo")
    send("key", "ctrl+a", "ctrl+v")
    get("Draft: Expo")
    send("key", "Tab", "Return")
    get("Saved: Expo (1)")
    background(bytes.fromhex("99cc99"))
    width = field.queryComponent().getExtents(spi.WINDOW_COORDS)[2]
    send("windowsize", window, 740, 540)
    until(app, "wider field", lambda: field.queryComponent().getExtents(spi.WINDOW_COORDS)[2] > width)
    click(get("Clear"))
    get("Draft: ")
    until(app, "editor cleared", lambda: field.queryText().characterCount == 0)
    click(get("Save"))
    get("Saved:  (2)")


def request_close(connection, window):
    # Use the same close request a window manager sends, including when
    # the worker is waiting for GTK to finish painting.
    target = connection.create_resource_object("window", int(window))
    target.send_event(protocol.event.ClientMessage(
        window=target, client_type=connection.intern_atom("WM_PROTOCOLS"),
        data=(32, [connection.intern_atom("WM_DELETE_WINDOW"), X.CurrentTime, 0, 0, 0])
    ))
    connection.flush()


def close(app, connection, window):
    request_close(connection, window)
    assert app.wait(timeout=5) == 0


def check(command, notes=False, reopened=False, **settings):
    env = dict(os.environ, GDK_BACKEND="x11", GSK_RENDERER="cairo", **settings)
    with subprocess.Popen(command, env=env) as app:
        try:
            drive(app, notes, reopened)
        finally:
            app.terminate()
            app.wait(timeout=5)


def controls(contracts, cases=("alerts", "fields", "tabs", "starter", "message"), args=()):
    for case, executable in zip(cases, contracts, strict=True):
        with tempfile.TemporaryDirectory() as data:
            env = dict(os.environ, GDK_BACKEND="x11", GSK_RENDERER="cairo", XDG_DATA_HOME=data)
            with subprocess.Popen([executable, *args], env=env) as app:
                try:
                    drive_controls(app, case)
                finally:
                    if app.poll() is None:
                        app.terminate()


def drive_controls(app, case):
    get, click, send = interaction(app)

    def press(name):
        assert get(name).queryAction().doAction(0), name

    def has(name, state):
        return get(name).getState().contains(state)

    def text(field):
        t = field.queryText()
        return t.getText(0, t.characterCount)

    def window():
        result = subprocess.run(
            ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."],
            capture_output=True, text=True, timeout=5,
        )
        return result.stdout.strip()

    identifier = until(app, "visible window", window)
    send("windowfocus", "--sync", identifier)
    def bounds(name):
        return tuple(get(name).queryComponent().getExtents(spi.WINDOW_COORDS))

    if case in ("world", "swarm", "plant"):
        from world_test import play

        play(app, case, get, click, send, identifier, bounds, until)
    elif case == "photo":
        get("Releases: 0, resets: 0")
        until(app, "card laid out", lambda: bounds("Postcard")[2:] == (192, 96))
        original = bounds("Postcard")
        x, y, w, h = original
        press("Enlarge")
        until(app, "scaled around center", lambda: bounds("Postcard") == (x - 48, y - 24, 288, 144))

        def move(amount):
            send("mousemove", x + w // 2 + amount, y + h // 2)

        move(0)
        send("mousedown", 1)
        move(16)
        move(106)
        until(app, "translated card", lambda: bounds("Postcard")[0] > x + 25)
        held = bounds("Postcard")
        send("mouseup", 1)
        get("Releases: 1, resets: 0")
        until(app, "retained scale and position", lambda: bounds("Postcard") == held)
        send("click", "--repeat", 2, "--delay", 65, 1)
        get("Releases: 1, resets: 1")
        until(app, "double tap reset", lambda: bounds("Postcard") == original)
    elif case in ("gestures", "virtual-drop"):
        get("Exact Gestures")
        send("windowsize", identifier, 800, 800)
        until(app, "cards laid out", lambda: bounds("4. Height Drawer")[2] > 550)
        _, top, _, height = bounds("Holds: 0 · Drops: 0")
        assert top + height + 10 <= bounds("4. Height Drawer")[1]

        def grab(name):
            x, y, w, h = bounds(name)
            x, y = x + w // 2, y + h // 2
            send("mousemove", x, y, "mousedown", 1)
            return x, y

        x, y = grab("1. Swipe Card")
        send("mousemove", x + 16, y)
        send("mousemove", x + 160, y)
        send("mouseup", 1)
        get("Swipes: 1 (right)")
        x, y = grab("3. Hold + Drag (sequence)")
        get("Holds: 1 · Drops: 0")
        send("mousemove", x + 20, y)
        send("mousemove", x + 92, y)
        send("mouseup", 1)
        get("Holds: 1 · Drops: 1")

        press("Reorder")
        get("Drops: 0 · none")
        until(app, "column layout", lambda: bounds("Done (0)")[0] > 380)
        first = bounds("Reorder t1")
        x, y = grab("Reorder t1")
        send("mousemove", x, y + 16)
        send("mousemove", x, y + 50)
        until(app, "open gap", lambda: bounds("Reorder t2")[1] < y)
        send("mouseup", 1)
        get("Drops: 1 · t1->t3")
        get("1. Single List (t2, t1, t3, t4)")
        x, y = grab("Move c1")
        send("mousemove", x + 20, y)
        send("mousemove", x + 405, y)
        send("mouseup", 1)
        get("Drops: 2 · c1:col-todo->col-done@end")
        get("2. Group Board (Todo: c2,c3 | Done: c1)")

        def reset():
            press("Reset")
            get("Drops: 0 · none")

        reset()
        until(app, "reset list layout", lambda: (
            bounds("Reorder t1") == first and bounds("Reorder t2")[1] == first[1] + 44
        ))
        count = 30 if case == "virtual-drop" else 12
        last = f"Reorder t{count}"
        desktop = spi.Registry.getDesktop(0)
        if case == "virtual-drop":
            assert find(desktop, last) is None
        x, y = grab("Reorder t1")
        end = bounds("Reorder t5")[1] + 18
        send("mousemove", x, y + 16)
        send("mousemove", x, end)

        def end_gap():
            # A newly mounted grip can report its parent's origin before allocation.
            left, top, width, height = bounds(last)
            return (
                (left + width // 2, width, height) == (x, 34, 30)
                and 44 < end - top < 88
                and abs(top - bounds(f"Reorder t{count - 1}")[1] - 44) <= 1
            )

        until(app, "end gap", end_gap)
        if case == "virtual-drop":
            assert find(desktop, "Reorder t1") is None
        send("mousemove", x, end + 4)
        send("mouseup", 1)
        get("Drops: 1 · t1->end")
        if case == "virtual-drop":
            print(case, "passed", flush=True)
            return

        reset()
        click(get("Reset"))
        send("key", "Tab")
        until(app, "enter list", lambda: has("Reorder t1", spi.STATE_FOCUSED))
        send("key", "shift+Tab")
        until(app, "exit list", lambda: has("Reset", spi.STATE_FOCUSED))
        send("key", "Tab", "space", "Down", "Escape")
        get("Drops: 0 · none")
        send("key", "space", "Down", "Return")
        get("Drops: 1 · t1->t3")
        for _ in range(12):
            if has("Move c1", spi.STATE_FOCUSED):
                break
            send("key", "Tab")
        until(app, "board grip", lambda: has("Move c1", spi.STATE_FOCUSED))
        send("key", "space", "Right", "Return")
        get("Drops: 2 · c1:col-todo->col-done@end")

        reset()
        press("Reorder t1")
        press("Move down")
        get("Drops: 1 · t1->t3")
        press("Move c1")
        press("Move to col-done")
        get("Drops: 2 · c1:col-todo->col-done@end")
    elif case == "hold":
        get("Holds: 0, drops: 0")
        until(app, "parcel laid out", lambda: bounds("Parcel")[2] > 140)
        x, y, _, _ = bounds("Parcel")

        def move(amount):
            send("mousemove", x + 32 + amount, y + 12)

        def lift(count):
            move(0)
            send("mousedown", 1)
            get(f"Holds: {count}, drops: {count - 1}")
            move(16)
            move(96)
            until(app, "parcel follows", lambda: bounds("Parcel")[0] > x + 55)

        move(0)
        send("mousedown", 1)
        move(96)
        send("mouseup", 1)
        lift(1)
        send("mouseup", 1)
        get("Holds: 1, drops: 1")
        until(app, "returned", lambda: bounds("Parcel")[0] == x)
        lift(2)
        press("Start over")
        get("Holds: 0, drops: 0")
        send("mouseup", 1)
        until(app, "cancelled", lambda: bounds("Parcel")[0] == x)
        lift(1)
        send("mouseup", 1)
        get("Holds: 1, drops: 1")
    elif case == "drawer":
        get("Height: 64, releases: 0")

        def height():
            return bounds("Adjustable drawer")[3]

        until(app, "drawer at rest", lambda: height() == 64)
        x, y, _, h = bounds("Handle")

        def drag(amount):
            send("mousemove", x + 12, y + h // 2 - amount)

        for count, start, end in [(1, 64, 124), (2, 124, 64)]:
            sign = 1 if end > start else -1
            drag(0)
            send("mousedown", 1)
            drag(sign * 12)
            drag(sign * 40)
            until(app, "intermediate height", lambda: 75 < height() < 112)
            get(f"Height: {start}, releases: {count - 1}")
            drag(sign * 72)
            until(app, "full travel", lambda: abs(height() - end) < 3)
            send("mouseup", 1)
            get(f"Height: {end}, releases: {count}")
            until(app, "settled drawer", lambda: height() == end)
        drag(0)
        send("mousedown", 1)
        drag(12)
        drag(40)
        until(app, "another pull", lambda: 75 < height() < 112)
        press("Toggle drawer")
        get("Height: 124, releases: 2")
        send("mouseup", 1)
        press("Toggle drawer")
        get("Height: 64, releases: 2")
        until(app, "toggle overrides drag", lambda: height() == 64)
    elif case == "sheet":
        get("Sheet: 0, releases: 0")
        until(app, "sheet ready", lambda: bounds("Travel plans")[2] > 300)
        top = bounds("Travel plans")[1]
        x, y, _, h = bounds("Berlin")
        first = bounds("Oslo")[1]

        def position():
            moved = top - bounds("Travel plans")[1]
            offset = first - bounds("Oslo")[1] - moved
            return moved, offset

        def drag(by):
            send("mousemove", x + 150, y + h // 2 - by)

        drag(0)
        send("mousedown", 1)
        drag(12)
        drag(40)
        until(app, "sheet moves before scrolling", lambda: 10 < position()[0] < 45 and position()[1] == 0)
        drag(218)
        until(app, "remaining travel scrolls content", lambda: position()[0] == 120 and position()[1] > 55)
        advance = position()[1]
        drag(178)
        until(app, "reverse scroll", lambda: position() == (120, advance - 40))
        drag(76)
        until(app, "sheet collapses only after top", lambda: 30 < position()[0] < 80 and position()[1] == 0)
        drag(218)
        until(app, "expand again", lambda: position()[0] == 120 and position()[1] > 55)
        send("mouseup", 1)
        get("Sheet: -120, releases: 1")
        until(app, "settled detent", lambda: position()[0] == 120)
        advance = position()[1]
        drag(120)
        send("mousedown", 1)
        drag(108)
        drag(68)
        until(app, "second contact scrolls first", lambda: position() == (120, advance - 40))
        drag(-114)
        until(app, "close at top", lambda: position()[0] <= 0 and position()[1] == 0)
        send("mouseup", 1)
        get("Sheet: 0, releases: 2")
        until(app, "settled closed", lambda: position() == (0, 0))
        drag(0)
        send("mousedown", 1)
        drag(12)
        drag(142)
        until(app, "reopen", lambda: position()[0] == 120)
        send("mouseup", 1)
        get("Sheet: -120, releases: 3")
        press("Reset sheet")
        get("Sheet: 0, releases: 3")
        until(app, "authored reset", lambda: position()[0] == 0)
    elif case == "swipe":
        get("Archived: 0")
        until(app, "rows laid out", lambda: bounds("Birch")[2] > 250)
        x, y, _, height = bounds("Birch")
        start = (x + 240, y + height // 2)
        def pull(distance):
            send("mousemove", *start, "mousedown", 1)
            for dx in (12, 22, distance):
                send("mousemove", start[0] - dx, start[1])

        pull(36)
        until(app, "held displacement", lambda: bounds("Birch")[0] < x - 10)
        assert bounds("Amber")[1] < y
        send("mouseup", 1)
        until(app, "short swipe returned", lambda: bounds("Birch")[0] == x)
        get("Archived: 0")
        pull(180)
        until(app, "past the knee", lambda: bounds("Birch")[0] < x - 55)
        send("windowsize", "--sync", identifier, 690, 520)
        until(app, "drag invalidated by resize", lambda: bounds("Birch")[0] == x
              and bounds("Birch")[2] > 500)
        send("mouseup", 1)
        get("Archived: 0")
        pull(180)
        until(app, "row held", lambda: bounds("Birch")[0] < x - 55)
        assert bounds("Birch")[1] == y
        send("mouseup", 1)
        get("Archived: 1")
        until(app, "keyed row removed", lambda: not find(spi.Registry.getDesktop(0), "Birch"))
        until(app, "next item moved up", lambda: bounds("Cedar")[1] == y)
        send("mousemove", *start, "click", "--repeat", 8, 5)
        until(app, "scroll still works", lambda: bounds("Amber")[1] < 0)
        get("Archived: 1")
    elif case == "grid":
        def wide():
            first, last = bounds("Birch"), bounds("Cedar")
            return first[1] == last[1] and last[0] - first[0] > 560 and first[2] > 260

        send("windowsize", "--sync", identifier, 960, 540)
        until(app, "three columns", wide)
        connection = display.Display()
        def edges():
            x, y, width, height = bounds("Willow")
            # GTK excludes window shadows from accessibility coordinates.
            def count(x, y, w, h, rgb):
                raw = connection.screen().root.get_image(x, y, w, h, X.ZPixmap, 0xFFFFFF).data
                return raw.count(bytes.fromhex(rgb)[::-1])
            return (count(x, y + 15, 20, 20, "367455") == 60
                    and count(x + width // 2, y + height - 8, 20, 22, "b46226") == 60)
        until(app, "solid sides and contrasting bottom edge", edges)
        click(get("Willow"))
        left = bounds("Selected")
        until(app, "first selection", lambda: bounds("Paper: Willow")[0] > left[0] + 420)
        send("windowsize", "--sync", identifier, 480, 540)
        until(app, "single column", lambda: bounds("Cedar")[1] > bounds("Birch")[1]
              and bounds("Cedar")[0] == bounds("Birch")[0] and bounds("Cedar")[2] > 440)
        until(app, "edges after reflow", edges)
        click(get("Cedar"))
        until(app, "updated selection", lambda: bounds("Paper: Cedar")[1] == bounds("Selected")[1]
              and bounds("Paper: Cedar")[0] >= 230)
        send("windowsize", "--sync", identifier, 960, 540)
        until(app, "three columns restored", wide)
    elif case == "text":
        heading = get("Product details")
        assert heading.getRole() == spi.ROLE_HEADING
        title = ("A long product title that wraps onto two lines and ends with "
                 "an ellipsis before the full description")
        until(app, "allocated title", lambda: bounds(title)[2] == 200)
        assert text(get(title)) == title
        assert bounds("Ships today")[3] < bounds(title)[3] < bounds("Ships today")[3] * 2
        assert text(get("  Natural   spacing  ")) == "Natural spacing"
        assert text(get("  Preserved   spacing  ")) == "  Preserved   spacing  "
        assert not has("Unavailable", spi.STATE_SENSITIVE)
        send("mousemove", 118, 260, "click", "--repeat", 14, "--delay", 20, 5)
        until(app, "last strip in view", lambda: 0 < bounds("Second product")[1] < 450)
    elif case == "rich":
        paragraph = "Inline runs: bold, serif italic, monospace, underlined, and struck in one paragraph."
        get("Tier-2 Contract Slice")
        until(app, "initial measure", lambda: bounds(paragraph)[2] == 280)
        assert text(get(paragraph)) == paragraph
        click(get("190 pt"))
        until(app, "narrow reflow", lambda: bounds(paragraph)[2] == 190)
        narrow = bounds(paragraph)[3]
        click(get("330 pt"))
        until(app, "wide reflow", lambda: bounds(paragraph)[2] == 330)
        assert bounds(paragraph)[3] < narrow
        mixed = "Mixed BiDi: Hello مرحبا שלום 世界 — 12345 🚀🎨📱"
        send("mousemove", 121, 326, "click", "--repeat", 50, "--delay", 10, 5)
        until(app, "last paragraph visible", lambda: 0 < bounds(mixed)[1] < 450)
        assert text(get(mixed)) == mixed
    elif case == "document":
        send("windowsize", "--sync", identifier, 1030, 804)
        connection = display.Display()
        def title(expected):
            until(app, expected, lambda: subprocess.check_output(
                ["xdotool", "getwindowname", identifier], text=True, timeout=5,
            ).strip() == expected)

        def painted():
            raw = connection.screen().root.get_image(0, 0, 1030, 804, X.ZPixmap, 0xFFFFFF).data
            return all(raw.count(bytes.fromhex(rgb)[::-1]) > 800
                       for rgb in ("b67b47", "d5aa74", "e2c064", "758c7c"))

        title("Foldroom: a fixture shop")
        get("Three folded objects on a shelf")
        until(app, "four authored SVG fills", painted)
        press("Objects")
        title("Foldroom objects")
        get("Paper lamp 24 tokens")
        press("Storage")
        until(app, "storage items only", lambda: not find(spi.Registry.getDesktop(0), "Paper lamp 24 tokens"))
        press("Fold box 12 tokens")
        press("Add to cart")
        get("1 object in your cart")
        press("Return to objects")
        get("All objects")
        get("Cart: 1")
        press("Write to the shop")
        title("Write a fixture message")
        click(get("Reply address"))
        send("key", "Return")
        get("Enter an address containing an at sign and a dot.")
        send("type", "user@example.test")
        send("key", "Return")
        get("Address accepted for this local check.")
        from gi.repository import GLib
        messages = []
        def announced(event):
            messages.append(event.any_data)
        def latest():
            context = GLib.MainContext.default()
            while context.pending():
                context.iteration(False)
            return any("Shelf cleared" in message for message in messages)
        spi.Registry.registerEventListener(announced, "object:announcement")
        press("Packing feed")
        press("Mark packing feed")
        get("Marked")
        get("Shelf cleared")
        until(app, "accessible packing update", latest)
        spi.Registry.deregisterEventListener(announced, "object:announcement")
        assert "5 updates Shelf cleared" in messages, messages
        send("windowsize", "--sync", identifier, 600, 580)
        press("Fixture guide")
        title("How this fixture works")
        until(app, "document reflows to the viewport", lambda: 420 < bounds("Fixture guide")[2] < 600)
        heading = "A second visit and a return"
        until(app, "section below the viewport", lambda: bounds(heading)[1] > 800)
        press("Repeat visits")
        until(app, "section visible", lambda: 0 < bounds(heading)[1] < 700)
    elif case == "appearance":
        send("windowsize", "--sync", identifier, 560, 735)
        connection = display.Display()
        def ink(name):
            x, y, w, h = bounds(name)
            raw = connection.screen().root.get_image(x + 22, y + 9, w - 44, h - 15, X.ZPixmap, 0xFFFFFF).data
            return min(raw[i:i+3][::-1] for i in range(0, len(raw), 4))

        get("0")
        until(app, "authored red at 40% opacity", lambda: ink("Authored disabled") == bytes.fromhex("ff9999"))
        assert ink("Transparent hit") == bytes.fromhex("ffffff")
        click(get("Transparent hit"))
        get("1")
        click(get("Inherited none"))
        click(get("Restored auto"))
        get("2")
        assert not has("Authored disabled", spi.STATE_SENSITIVE)
        click(get("Authored disabled"))
        click(get("Toggle disabled"))
        until(app, "enabled", lambda: has("Authored disabled", spi.STATE_SENSITIVE))
        until(app, "authored blue", lambda: ink("Authored disabled") == bytes.fromhex("0000ff"))
        click(get("Authored disabled"))
        get("3")
        x, y, _, _ = bounds("One")
        def sideways(button):
            send("mousemove", x + 55, y + 12, "click", "--repeat", 4, "--delay", 14, button)

        sideways(7)
        until(app, "start of wide snap area", lambda: bounds("Two")[0] == x)
        sideways(6)
        until(app, "first snap area", lambda: bounds("One")[0] == x)
        top = bounds("Peaks")[1]
        def wheel(steps, button):
            send("mousemove", 110, top + 65, "click", "--repeat", steps, "--delay", 15, button)

        wheel(4, 5)
        until(app, "peak under heading", lambda: bounds("Peak")[1] < top - 25)
        assert bounds("Peaks")[1] == top
        wheel(9, 5)
        until(app, "second section pinned", lambda: bounds("Valleys")[1] == top)
        assert bounds("Peaks")[1] < top - 50
        send("mousemove", 101, top + 18)
        get("Lake")
        send("mousemove", 390, top + 18)
        get("Water")
        wheel(18, 4)
        until(app, "start of list", lambda: bounds("Valleys")[1] > top + 300)
        click(get("Advance"))
        wheel(4, 5)
        until(app, "static first heading", lambda: bounds("Peaks")[1] < top - 50)
        sideways(7)
        # At the leading edge of the oversized second item its six pixel
        # margin touches the twelve pixel left padding of the scrollport.
        until(app, "padded snap area", lambda: bounds("Two")[0] == x + 18)
        faded = ink("Transparent hit")[0]
        assert 125 < faded < 200
        click(get("Advance"))
        until(app, "full opacity", lambda: ink("Transparent hit")[0] < faded - 70)
        get("3")
        connection.close()
    elif case == "navigate":
        get("Home")
        get("0")
        assert get("External").getRole() == spi.ROLE_LINK
        click(get("Details"))
        get("Detail screen")
        click(get("Back"))
        get("1")
        assert not find(spi.Registry.getDesktop(0), "Detail screen")
        def below_header():
            y = bounds("Details")[1]
            return y if y > bounds("Home")[1] + bounds("Home")[3] > 0 else None
        initial = until(app, "body below header", below_header)
        for action in ("Change chrome", "Toggle cover", "Pad safe area", "Change chrome"):
            click(get(action))
        until(app, "no header", lambda: not find(spi.Registry.getDesktop(0), "Home"))
        until(app, "reclaimed header space", lambda: 0 < bounds("Details")[1] < initial)
        click(get("Reset"))
        get("Home")
        click(get("Details"))
        get("Detail screen")
        send("key", "alt+Left")
        get("2")
        send("mousemove", 115, 265, "click", "--repeat", 34, "--delay", 16, 5)
        until(app, "scroll content moved", lambda: bounds("Details")[1] < 0)
        assert 0 <= bounds("Home")[1] < 105
    elif case == "vectors":
        connection = display.Display()
        root = connection.screen().root
        get("Ready")
        def painted(name, rgb):
            def contains():
                x, y, w, h = bounds(name)
                if min(w, h) < 20:
                    return False
                raw = root.get_image(x, y, w, h, X.ZPixmap, 0xFFFFFF).data
                return sum(raw[i:i+3] == rgb[::-1] for i in range(0, len(raw), 4)) >= 12
            until(app, f"{name} painted {rgb.hex()}", contains)

        get("Row 7")
        assert get("Next").getRole() == spi.ROLE_IMAGE
        painted("Next", bytes.fromhex("346789"))
        painted("Change icon", bytes.fromhex("0000ff"))
        assert not find(spi.Registry.getDesktop(0), "Search")
        click(get("Change icon"))
        get("Pressed")
        painted("Change icon", bytes.fromhex("ff0000"))
        press("Unrelated")
        get("1")
        painted("Change icon", bytes.fromhex("ff0000"))
        press("Disable")
        until(app, "disabled icon", lambda: not has("Disabled icon", spi.STATE_SENSITIVE))
        press("Change icon")
        get("Ready")
        painted("Change icon", bytes.fromhex("0000ff"))
        connection.close()
    elif case == "scroll":
        get("At top")
        until(app, "allocated row", lambda: bounds("Book 1")[2] >= 240)
        header = bounds("Selected: 0")
        first = bounds("Book 1")
        list_start = bounds("Volume 0")
        start = bounds("Start")
        # Three steps land between the stops. Only snapping aligns the far
        # edge of the second 180 px button with the 216 px viewport.
        send("mousemove", start[0] + 20, start[1] + 20)
        send("click", "--repeat", 3, "--delay", 15, 7)
        until(app, "snap to last product", lambda: bounds("Finish")[0] == start[0] + 36)
        send("click", "--repeat", 3, "--delay", 15, 6)
        until(app, "snap to first product", lambda: bounds("Start") == start)
        click(get("Start"))
        get("Selected: 20")
        send("key", "Tab")
        until(app, "horizontal focus reveal", lambda: bounds("Finish")[0] < start[0] + 50)
        click(get("Finish"))
        get("Selected: 21")
        x, y, _, _ = first
        send("mousemove", x + 100, y + 8, "click", "--repeat", 14, "--delay", 12, 5)
        get("Scrolled")
        until(app, "last book in view", lambda: bounds("Book 8")[1] <= start[1] + 116)
        assert bounds("Volume 0") == list_start
        click(get("Book 8"))
        get("Selected: 8")
        click(get("First book"))
        get("Selected: 1")
        until(app, "first book visible", lambda: start[1] <= bounds("Book 1")[1] <= first[1])
        x, y, _, _ = list_start
        send("mousemove", x + 90, y + 18, "click", "--repeat", 180, "--delay", 6, 5)
        until(app, "last row in view", lambda: 0 < bounds("Volume 79")[1] <= y + 65)
        assert not find(spi.Registry.getDesktop(0), "Volume 0")
        click(get("Volume 79"))
        assert bounds("Selected: 79")[1] == header[1]
        click(get("Reset"))
        get("Selected: 0")
    elif case == "alerts":
        press("Open alert")
        get("Keep")
        assert not find(spi.Registry.getDesktop(0), "Open guarded")
        press("Remove")
        get("remove|1")
        press("Open guarded")
        get("Done guarded")
        send("key", "Escape")
        press("Done guarded")
        get("cancels:1")
        get("remove|2")
        press("Open sheet")
        get("Item name")
        press("Done")
        get("remove|3")
        press("Disable action")
        press("Open alert")
        assert not has("Remove", spi.STATE_SENSITIVE)
        send("key", "Escape")
        get("remove|4")
    elif case == "fields":
        click(get("Name"))
        send("key", "Return")
        until(app, "next editor", lambda: has("Tinted", spi.STATE_FOCUSED))
        press("Next")
        click(get("Name"))
        send("type", "typed")
        until(app, "native typing", lambda: text(get("Name")) == "typed")
    elif case == "tabs":
        click(get("Details"))
        until(app, "tab focus", lambda: has("Details", spi.STATE_FOCUSED))
        send("key", "Right")
        get("4.8 from 210 reviews.")
        assert has("Reviews", spi.STATE_SELECTED)
        assert not has("Details", spi.STATE_SELECTED)
        click(get("All"))
        until(app, "radio focus", lambda: has("All", spi.STATE_FOCUSED))
        send("key", "Right")
        until(app, "radio selection", lambda: has("Open", spi.STATE_CHECKED))
        press("Sort by price")
        until(app, "pressed", lambda: has("Sort by price", spi.STATE_PRESSED))
        press("Upload more")
        until(app, "progress", lambda: abs(get("Upload").queryValue().currentValue - 0.8) < 0.01)
        press("Hide promo")
        until(app, "hidden promotion", lambda: not find(spi.Registry.getDesktop(0), "Free shipping this week"))
        press("Delete item")
        press("Cancel")
        until(app, "dismissed", lambda: not find(spi.Registry.getDesktop(0), "Cancel"))
    elif case == "starter":
        click(get("Add an action"))
        get("1 action")
        press("Add a note")
        get("2 actions")
    else:
        from forms_test import message
        message(app, get, click, send, press, text)
    close(app, display.Display(), identifier)
    print(case, "passed", flush=True)


def navigate_tabs(app, waiting, get, click, send, translucent):
    def follow(name, expected):
        click(get(name))
        get(expected)

    follow("Search", "Search products")
    follow("Saved", "Saved products")
    follow("Home", "Products")
    follow("Products", "Product detail")
    follow("Search", "Search products")
    follow("Home", "Product detail")
    send("key", "alt+Left")
    get("Products")
    follow("Cover", "Covered products")
    if translucent:
        get("Products")
    else:
        assert not find(spi.Registry.getDesktop(0), "Products")
    waiting.set()
    follow("Uncover", "Canvas tote")
    follow("Canvas tote", "Product detail")
    follow("Back", "Products")
    get("Canvas tote")


def connected(cli, mode, tabs, translucent=False):
    """Withhold the initial response while interacting with the window."""
    import http.server

    sample = "apple-tabs" if tabs else "apple-list"
    origin = Path(__file__).resolve().parents[4] / "apps" / sample / "app.contract"
    endpoint = "https://products.example" if tabs else "https://list.example"
    waiting = threading.Event()
    first = threading.Event()
    searched = threading.Event()
    requests = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            if self.path == "/items":
                first.set()
                if waiting.wait(12):
                    self.reply([{"id": 1, "title": "Canvas tote"}])
                return
            if self.path == "/rows/1":
                first.set()
                if not waiting.wait(12):
                    return
                start = 0
            elif self.path == "/rows/2":
                start = 30
            elif self.path == "/search/blue":
                self.reply({"rows": []})
                searched.set()
                return
            else:
                self.send_error(400)
                return
            self.reply({"last": start == 30, "rows": [
                {"id": str(n), "title": f"Tile {n}"} for n in range(start, start + 30)
            ]})

        def reply(self, value):
            data = json.dumps(value).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)

    with tempfile.TemporaryDirectory() as project, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        url = f"http://127.0.0.1:{server.server_port}"
        source = origin.read_text().replace(endpoint, url)
        if translucent:
            source = source.replace("z-index=100", "z-index=100 opacity=0.5")
        (Path(project) / "app.contract").write_text(source)
        args = ["build", "linux"] if mode == "build" else ["dev", "linux", "--once"]
        report = subprocess.run([cli, *args, "--json"], cwd=project, text=True, capture_output=True, timeout=15)
        assert report.returncode == 0, report.stdout + report.stderr
        executable = json.loads(report.stdout)["result"]["product_path"]
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            with subprocess.Popen([executable]) as app:
                try:
                    get, click, send = interaction(app)
                    field = get("Products" if tabs else "Search")
                    assert first.wait(5)
                    window = subprocess.check_output(
                        ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."],
                        text=True, timeout=5).strip()
                    send("windowfocus", "--sync", window)
                    if tabs:
                        navigate_tabs(app, waiting, get, click, send, translucent)
                    else:
                        click(field)
                        send("type", "--delay", 15, "blue")
                        assert searched.wait(5), requests
                        click(get("Close search"))
                        until(app, "search dismissed", lambda: not find(spi.Registry.getDesktop(0), "Search"))
                        waiting.set()
                        get("Tile 0")
                        send("mousemove", 148, 288)

                        def at_end():
                            last = find(spi.Registry.getDesktop(0), "Tile 59")
                            if last and 0 < last.queryComponent().getExtents(spi.WINDOW_COORDS).y < 480:
                                return True
                            send("click", "--repeat", 5, "--delay", 10, 5)
                            return False

                        until(app, "end of second page", at_end)
                        assert not find(spi.Registry.getDesktop(0), "Tile 0")
                    close(app, display.Display(), window)
                finally:
                    if app.poll() is None:
                        app.terminate()
        finally:
            waiting.set()
            server.shutdown()
            thread.join()
    expected = ["/items"] if tabs else ["/rows/1", "/search/blue", "/rows/2"]
    assert requests == expected, requests
    print(f"{sample} {mode} passed", flush=True)


def images(cli, mode, tinted=True):
    import http.server
    import shutil

    sample = Path(__file__).resolve().parents[4] / "apps" / "apple-images"
    picture = (sample / "assets/sample.png").read_bytes()
    release = threading.Event()
    replied = threading.Event()
    requests = []

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            requests.append(self.path)
            data = picture
            status = 200
            if self.path == "/rows":
                data = json.dumps([
                    {"id": n, "url": url + ("/slow" if n == 11 else "/fast")}
                    for n in (0, 1, 2, 3, 4, 10, 11)
                ]).encode()
            elif self.path == "/slow":
                release.wait(timeout=15)
                status, data = 404, b""
            elif self.path == "/fail":
                status, data = 503, b""
            elif self.path == "/fast":
                status = 503
            else:
                status, data = 404, b""
            self.send_response(status)
            self.send_header("Content-Type", "application/json" if self.path == "/rows" else "image/png")
            self.end_headers()
            self.wfile.write(data)
            if self.path == "/slow":
                replied.set()

    with tempfile.TemporaryDirectory() as tmp, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server:
        url = f"http://127.0.0.1:{server.server_port}"
        shutil.copytree(sample, tmp, dirs_exist_ok=True)
        path = Path(tmp) / "app.contract"
        source = path.read_text().replace("http://127.0.0.1:1", url)
        if not tinted:
            source = "\n".join(line for line in source.splitlines() if "-exact-tint-color" not in line) + "\n"
            # An opaque group can lack metadata. Its children must still paint.
            head, body = source.split("    column gap=8")
            source = head + '    column role="group" gap=8' + body
            # A failed replacement must retain the last good picture.
            source = source.replace("replaced && r.id == 11 ?", f'cached && r.id == 11 ? "{url}/fail" : replaced && r.id == 11 ?')
            source = source.replace('text "Cache"', 'text (cached ? "Changed" : "Cache")')
        path.write_text(source)
        args = ["build", "linux"] if mode == "build" else ["dev", "linux", "--once"]
        result = subprocess.run([cli, *args, "--json"], cwd=tmp, text=True, capture_output=True, timeout=15)
        assert result.returncode == 0, result.stdout + result.stderr
        exe = json.loads(result.stdout)["result"]["product_path"]
        shutil.rmtree(Path(tmp) / "assets")
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            with subprocess.Popen([exe]) as app:
                try:
                    photo_window(app, requests, release, replied, tinted)
                finally:
                    if app.poll() is None:
                        app.terminate()
        finally:
            release.set()
            server.shutdown()
            thread.join(timeout=5)
    assert sorted(requests) == ["/fail", "/fast", "/rows", "/slow"], requests
    print("images", mode, "tinted" if tinted else "original", "passed")


def photo_window(app, requests, release, replied, tinted):
    get, click, _ = interaction(app)
    connection = display.Display()
    root = connection.screen().root

    def bounds(name):
        return tuple(get(name).queryComponent().getExtents(spi.WINDOW_COORDS))

    def count(name, colour):
        x, y, w, h = bounds(name)
        if w <= 0 or h <= 0:
            return 0
        raw = root.get_image(x, y, w, h, X.ZPixmap, 0xFFFFFF).data
        target = bytes.fromhex(colour)[::-1]
        return sum(raw[i:i+3] == target for i in range(0, len(raw), 4))

    try:
        until(app, "all four requests", lambda: len(requests) >= 4)
        get("Bundled image loaded")
        get("Remote image: error")
        until(app, "natural dimensions", lambda: bounds("Natural")[2:] == (40, 20))
        for label in ("Favourite", "Bundled", "Failed", "Photo 11"):
            assert get(label).getRole() == spi.ROLE_IMAGE, label
        until(app, "packaged stripes", lambda: count("Bundled", "ff0000") >= 1000)
        until(app, "symbol colour", lambda: count("Favourite", "ff0000") > 150)
        # The centre stripe is half the PNG width. Cover crops both outer stripes.
        for n, (low, high) in enumerate([(2700, 3400), (1400, 1700), (4800, 6400), (380, 420), (380, 420)]):
            until(app, f"fit {n}", lambda: low <= count(f"Photo {n}", "ff0000") <= high)
        assert count("Photo 0", "0000ff") > 800
        assert count("Photo 11", "0000ff") == 0
        click(get("Repoint"))
        until(app, "ready replacement", lambda: count("Photo 11", "0000ff") > 450)
        release.set()
        until(app, "late failure", replied.is_set)
        click(get("Cache"))
        if not tinted:
            get("Changed")
        until(app, "original colours", lambda: count("Photo 11", "0000ff") > 450)
        assert 1400 <= count("Photo 11", "ff0000") <= 1700
        click(get("Retire"))
        until(app, "retired rows", lambda: not find(spi.Registry.getDesktop(0), "Photo 11"))
        until(app, "natural image after retirement", lambda: bounds("Natural")[1] < 200)
        assert bounds("Natural")[2:] == (40, 20)
        window = subprocess.check_output(["xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."], timeout=5)
        close(app, connection, window.strip())
    finally:
        connection.close()



def exercise_studio(command, recover, attempts, finished):
    with subprocess.Popen(command + ["--studio"]) as app:
        try:
            get, click, send = interaction(app)
            get("No brush preview")
            window = subprocess.check_output(
                ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."],
                text=True, timeout=5,
            ).strip()
            send("windowfocus", "--sync", window)

            def point(name):
                return get(name).queryComponent().getExtents(spi.WINDOW_COORDS)
            send("windowsize", "--sync", window, 960, 760)
            until(app, "three cards", lambda: point("Brush")[0] - point("Paper")[0] > 500)
            click(get("Select"))
            get("Deselect")
            selected = recover("--recover")
            assert selected["key"] == attempts[0] and selected["outcome"] == "applied"
            recover("--ack", attempts[0])
            send("windowsize", "--sync", window, 500, 760)
            until(app, "stacked cards", lambda: point("Brush")[1] > point("Canvas")[1] > point("Paper")[1])
            click(get("Deselect"))
            until(app, "card released", lambda: not find(spi.Registry.getDesktop(0), "Deselect"))
            recover("--ack", attempts[1])
            click(get("note.ink"))
            send("type", "indigo")
            click(get("Set note.ink"))
            assert finished.wait(5)
        finally:
            if app.poll() is None:
                app.terminate()
    record = recover("--recover")
    assert record["key"] == attempts[2] and record["outcome"] == "applied"
    assert recover("--recover") == record
    recover("--ack", record["key"])


def writes(executable, studio):
    import http.server

    instance = "studio-a" if studio else "inventory-a"
    cards = [dict(name=name, host="Linux", live=False, refreshing=False, current=True,
                  refused=None, preview=None) for name in ("Paper", "Canvas", "Brush")]
    board = dict(design="Sketch", bounds=dict(live=1, refreshes=1), cards=cards)
    reads = []
    rows = json.loads(Path("apps/navigation-forms/data/items.json").read_text())
    detail = threading.Event()
    send_detail = threading.Event()
    dispatched = threading.Event()
    release = threading.Event()
    finished = threading.Event()
    mode = "lost"
    outcomes = {}
    attempts = []
    effects = []
    refreshed = threading.Event()
    lock = threading.Lock()

    class Handler(http.server.BaseHTTPRequestHandler):
        def reply(self, result):
            body = json.dumps(result).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)

        def do_GET(self):
            if self.path == "/instance":
                self.reply(instance)
            elif studio and self.path == "/board":
                reads.append(len(effects))
                cards[-1]["current"] = len(reads) > 1
                cards[-1]["refused"] = None if len(reads) == 1 else "No brush preview"
                self.reply(board)
            elif self.path == "/api/items":
                self.reply(rows)
                if mode == "confirmed" and finished.is_set():
                    refreshed.set()
            elif self.path == "/api/items/1":
                detail.set()
                if send_detail.wait(8):
                    self.reply(rows[0])
            else:
                self.send_error(404)

        def do_POST(self):
            if studio and self.path in ("/select/Paper", "/deselect/Paper", "/edit"):
                assert self.headers["Trial-Instance"] == instance
                key = self.headers["Idempotency-Key"]
                attempts.append(key)
                with lock:
                    if key not in outcomes:
                        if self.path == "/edit":
                            edit = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
                            assert edit == dict(token="note.ink", value="indigo"), edit
                            board["design"] = edit["value"]
                        else:
                            cards[0]["live"] = self.path == "/select/Paper"
                        effects.append(self.path)
                        outcomes[key] = dict(key=key, instance=instance, outcome="applied",
                                             item=dict(accepted=True, refused=None))
                if self.path == "/edit":
                    self.close_connection = True
                    finished.set()
                else:
                    self.reply(outcomes[key])
                return
            if self.path != "/resolve" or self.headers["Trial-Instance"] != instance:
                self.send_error(409)
                return
            key = self.headers["Idempotency-Key"]
            with lock:
                result = outcomes.setdefault(key, dict(key=key, instance=instance, outcome="sealed"))
            self.reply(result)

        def do_PATCH(self):
            if self.path != "/api/items/1" or self.headers["Trial-Instance"] != instance:
                self.send_error(409)
                return
            key = self.headers["Idempotency-Key"]
            edit = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
            assert edit["id"] == "1"
            attempts.append(key)
            dispatched.set()
            if mode == "late":
                assert release.wait(12)
            with lock:
                if key not in outcomes:
                    rows[0] = dict(id=1, title=edit["title"], quantity=edit["quantity"])
                    effects.append(key)
                    outcomes[key] = dict(key=key, instance=instance, outcome="applied", item=rows[0])
                result = outcomes[key]
            finished.set()
            if mode == "confirmed":
                self.reply(result)
            else:
                self.close_connection = True

    with tempfile.TemporaryDirectory() as root, http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler) as service:
        thread = threading.Thread(target=service.serve_forever, daemon=True)
        thread.start()
        command = [executable, root, str(service.server_port)]

        def recover(*args, success=True):
            p = subprocess.run(command + list(args), capture_output=True, timeout=10, text=True)
            assert (p.returncode == 0) == success, (p.stderr, p.stdout)
            return json.loads(p.stdout) if p.stdout else None

        def save(old, new, quantity):
            dispatched.clear()
            finished.clear()
            with subprocess.Popen(command) as app:
                try:
                    get, click, send = interaction(app)
                    def field(name):
                        return get(name, spi.ROLE_TEXT)

                    def enter(widget, text):
                        click(widget)
                        send("key", "ctrl+a")
                        send("type", text)

                    get("Inventory trial")
                    window = subprocess.check_output(
                        ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "."],
                        text=True, timeout=5,
                    ).strip()
                    send("windowfocus", "--sync", window)
                    send("windowsize", "--sync", window, 540, 730)
                    assert get(old).queryAction().doAction(0)
                    assert detail.wait(5)
                    title = field("Title")
                    if not send_detail.is_set():
                        assert not title.getState().contains(spi.STATE_EDITABLE)
                        send_detail.set()
                    until(app, "editable title", lambda: title.getState().contains(spi.STATE_EDITABLE))
                    enter(title, new)
                    amount = field("Quantity")
                    enter(amount, "x")
                    get("Enter a whole quantity of zero or more.")
                    until(app, "invalid field", lambda: amount.getState().contains(spi.STATE_INVALID_ENTRY))
                    assert not get("Save").getState().contains(spi.STATE_SENSITIVE)
                    enter(amount, quantity)
                    until(app, "valid draft", lambda: get("Save").getState().contains(spi.STATE_SENSITIVE))
                    send("key", "Return")
                    assert dispatched.wait(5), "missing PATCH"
                    if mode == "lost":
                        get("Could not save. Try again.")
                    elif mode == "confirmed":
                        assert refreshed.wait(5)
                        assert get("Settings").queryAction().doAction(0)
                        get("Show item counts")
                        assert get("Items").queryAction().doAction(0)
                        until(app, "saved title after returning", lambda: field("Title").queryText().getText(0, len(new)) == new)
                finally:
                    if app.poll() is None:
                        app.terminate()

        try:
            if studio:
                exercise_studio(command, recover, attempts, finished)
                assert effects == ["/select/Paper", "/deselect/Paper", "/edit"]
                assert board["design"] == "indigo"
                assert len(set(attempts)) == len(attempts) == 3
                assert reads[:2] == [0, 0] and 1 in reads and 2 in reads
                print("Studio passed with three distinct commits")
                return
            save("Pencils", "Pens", "4")
            assert len(effects) == 1 and rows[0] == dict(id=1, title="Pens", quantity=4)
            instance = "replacement"
            recover("--recover", success=False)
            recover("--ack", attempts[0], success=False)
            instance = "inventory-a"
            first = recover("--recover")
            assert first["outcome"] == "applied" and first["key"] == attempts[0]
            assert recover("--recover") == first
            recover("--ack", "other", success=False)
            recover("--ack", first["key"])
            mode = "late"
            save("Pens", "Erasers", "2")
            second = recover("--recover")
            assert second["outcome"] == "sealed" and second["key"] == attempts[1]
            release.set()
            assert finished.wait(5) and effects == [first["key"]]
            recover("--ack", second["key"])
            mode = "confirmed"
            save("Pens", "Erasers", "2")
            third = recover("--recover")
            assert third["outcome"] == "applied" and third["key"] == attempts[2]
            assert len(set(attempts)) == len(attempts) == 3
            assert effects == [first["key"], third["key"]]
            assert rows[0] == dict(id=1, title="Erasers", quantity=2)
            recover("--ack", third["key"])
            recover("--recover", success=False)
            print("Inventory passed with three attempts and two effects")
        finally:
            release.set()
            send_detail.set()
            service.shutdown()
            thread.join(timeout=5)


def notebook(executable, upgrade):
    from contextlib import contextmanager

    desktop = spi.Registry.getDesktop(0)
    connection = display.Display()

    @contextmanager
    def launch(binary, data):
        env = dict(os.environ, XDG_DATA_HOME=data)
        with subprocess.Popen([binary], env=env) as app:
            try:
                yield app
            finally:
                if app.poll() is None:
                    app.terminate()

    def refused(data, why):
        with launch(upgrade, data) as other:
            get, _, send = interaction(other)
            get("Collection unavailable")
            if why:
                get(why)
            other_app = until(other, "refusal", lambda: next(
                (node for node in desktop if node and node.get_process_id() == other.pid), None))
            dialog = until(other, "dialog", lambda: next(
                (item for item in other_app if item and find(item, "Collection unavailable")), None))
            assert find(dialog, "Close").queryAction().doAction(0)
            assert other.wait(timeout=5) != 0

    with tempfile.TemporaryDirectory() as data:
        for phase, binary in enumerate([executable, upgrade, upgrade, upgrade]):
            with launch(binary, data) as app:
                get, click, send = interaction(app)
                get("New note")
                if phase == 0:
                    refused(data, "the collection `notes` cannot open: store is busy; retry")
                window = subprocess.check_output(
                    ["xdotool", "search", "--onlyvisible", "--pid", str(app.pid),
                     "--name", "^Notebook$"], text=True, timeout=5).strip()
                send("windowfocus", "--sync", window)

                def edit(label, title):
                    field = get(label)
                    click(field)
                    send("key", "ctrl+a")
                    send("type", "--delay", 1, title)
                    text = field.queryText()
                    until(app, title, lambda: text.getText(0, text.characterCount) == title)

                def ordered(first, second):
                    def top(name):
                        return get(name).queryComponent().getExtents(spi.WINDOW_COORDS)[1]
                    until(app, "updated order", lambda: 0 < top(first) < top(second))

                if phase == 0:
                    for title in ("Olive", "Birch"):
                        edit("New note", title)
                        click(get("Add note"))
                        get(title)
                    ordered("Birch", "Olive")
                if phase == 1:
                    ordered("Birch", "Olive")
                    click(get("Olive"))
                    edit("Title", "Cedar")
                    click(get("Save"))
                    get("Cedar")
                    click(get("Done"))
                    get("New note")
                if phase > 0:
                    ordered("Cedar", "Birch")
                    assert find(desktop, "Olive") is None
                if phase == 2:
                    # Release the pointer and close without waiting for another paint.
                    edit("New note", "Elm")
                    x, y, w, h = get("Add note").queryComponent().getExtents(spi.WINDOW_COORDS)
                    send("mousemove", x + w // 2, y + h // 2, "mousedown", 1, "mouseup", 1)
                if phase == 3:
                    ordered("Elm", "Cedar")
                    elm = get("Elm").queryComponent()
                    top = elm.getExtents(spi.WINDOW_COORDS)[1]
                    click(get("Add note"))
                    until(app, "empty title above Elm",
                          lambda: elm.getExtents(spi.WINDOW_COORDS)[1] > top)
                close(app, connection, window)
        path = Path(data) / "exact/apps/com.exact.notebook/Origin/selector"
        path.write_bytes(b"invalid")
        refused(data, None)
        assert path.read_bytes() == b"invalid"
    print("Notebook passed")


if __name__ == "__main__":
    if len(sys.argv) == 3 and sys.argv[1] in ("--pickup", "--inputs"):
        from forms_test import exercise
        sys.exit(exercise(sys.argv[2], sys.argv[1] == "--inputs"))
    if len(sys.argv) == 3 and sys.argv[1] == "--guest":
        from reader_test import exercise_bundle
        sys.exit(exercise_bundle(sys.argv[2]))
    if len(sys.argv) == 3 and sys.argv[1] == "--reader":
        from reader_test import exercise
        sys.exit(exercise(sys.argv[2]))
    if len(sys.argv) in (3, 4) and sys.argv[1] == "--notebook":
        notebook(sys.argv[2], sys.argv[-1])
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] in ("--inventory", "--studio"):
        writes(sys.argv[2], studio=sys.argv[1] == "--studio")
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] == "--virtual-drop":
        cli = str(Path(sys.argv[2]).resolve())
        origin = Path(__file__).resolve().parents[4] / "apps/apple-gestures/app.contract"

        def items(count):
            return json.dumps([f"t{i + 1}" for i in range(count)])

        with tempfile.TemporaryDirectory() as project:
            source = origin.read_text().replace(items(12), items(30))
            (Path(project) / "app.contract").write_text(source)
            report = subprocess.run([cli, "build", "linux", "--json"], cwd=project,
                                    text=True, capture_output=True, timeout=15, check=True)
            controls([json.loads(report.stdout)["result"]["product_path"]], ("virtual-drop",))
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] == "--images":
        cli = str(Path(sys.argv[2]).resolve())
        for mode in ("build", "dev"):
            images(cli, mode)
        images(cli, "build", tinted=False)
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] in ("--document", "--grid", "--swipe", "--sheet", "--drawer", "--hold", "--photo", "--gestures", "--world", "--swarm", "--plant", "--appearance"):
        controls(sys.argv[2:], (sys.argv[1][2:],))
        if sys.argv[1] in ("--world", "--swarm", "--plant"):
            controls(sys.argv[2:], (sys.argv[1][2:],), args=("--cairo",))
            from world_test import saved
            saved(sys.argv[2], sys.argv[1][2:], interaction, request_close, find)
        sys.exit(0)
    if len(sys.argv) == 4 and sys.argv[1] == "--game-dev":
        from world_test import edit_game
        edit_game(sys.argv[2], sys.argv[3])
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] in ("--navigate", "--vectors", "--scroll"):
        controls(sys.argv[2:], (sys.argv[1][2:],))
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] in ("--paged", "--routes"):
        cli = str(Path(sys.argv[2]).resolve())
        tabs = sys.argv[1] == "--routes"
        for mode in ("build", "dev"):
            connected(cli, mode, tabs)
        if tabs:
            connected(cli, "build", tabs, translucent=True)
        sys.exit(0)
    if len(sys.argv) == 4 and sys.argv[1] == "--typography":
        controls(sys.argv[2:], ("text", "rich"))
        sys.exit(0)
    if len(sys.argv) == 3 and sys.argv[1] == "--transfer":
        from transfer_test import exercise
        sys.exit(exercise(sys.argv[2]))
    if len(sys.argv) == 7 and sys.argv[1] == "--controls":
        controls(sys.argv[2:])
        sys.exit(0)
    if len(sys.argv) == 4 and sys.argv[1] == "--installed":
        with tempfile.TemporaryDirectory() as data:
            check([sys.argv[2]], XDG_DATA_HOME=data)
            check([sys.argv[3]], notes=True, XDG_DATA_HOME=data)
            check([sys.argv[3]], notes=True, reopened=True, XDG_DATA_HOME=data)
        sys.exit(0)
    if len(sys.argv) not in (2, 3):
        sys.exit("usage: desktop_test.py gtk-desktop [gtk-notes] | --installed form notes | --controls alerts fields tabs starter message | --transfer gtk-transfer | --inputs app | --pickup app | --reader gtk-reader | --guest gtk-reader | --scroll library | --typography text rich | --paged exact | --routes exact | --vectors app | --navigate app | --notebook app [upgrade] | --virtual-drop exact | --images exact | --appearance app | --document app | --grid app | --swipe app | --sheet app | --drawer app | --hold app | --photo app | --gestures app | --inventory gtk-inventory | --studio gtk-inventory | --world gtk-world | --swarm gtk-world | --plant gtk-world | --game-dev exact vulkan-driver.json")
    check([sys.argv[1], Path(__file__).with_name("form.contract")])
    if len(sys.argv) == 3:
        check([sys.argv[2]], notes=True)
