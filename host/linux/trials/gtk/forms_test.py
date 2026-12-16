"""Desktop input tests against Pickup and Controls."""
import subprocess

from gi.repository import GLib
from desktop_test import close, display, find, interaction, spi, until


def exercise(executable, inputs):
    with subprocess.Popen([executable]) as app:
        try:
            get, click, send = interaction(app)
            title = "Controls" if inputs else "Pickup"
            get("Lock")
            window = subprocess.check_output(
                ["xdotool", "search", "--all", "--pid", str(app.pid), "--name", f"^{title}$"],
                text=True, timeout=5,
            ).strip()
            send("windowfocus", window)
            def key(name):
                send("key", name)

            def pointer(x, y, button):
                send("mousemove", x, y)
                if button:
                    send("mousedown" if button == 1 else "mouseup", 1)

            if inputs:
                toggles(app, key, click, pointer)
            else:
                drive(app, key, click)
            close(app, display.Display(), window)
        finally:
            if app.poll() is None:
                app.terminate()


def drive(app, key, click):
    get, _, _ = interaction(app)
    hours, lock = get("Hours"), get("Lock")
    column = hours.parent

    def observe(description, read):
        def live():
            try:
                return read()
            except GLib.Error:
                # GTK retires the popup subtree on replacement or dismissal.
                return None

        return until(app, description, live)

    menu = observe("Pickup", lambda: find(column, "Pickup"))
    assert menu.getRole() == spi.ROLE_COMBO_BOX

    def state(node, flag):
        return node.getState().contains(flag)

    def chosen(value, title):
        observe(f"selected {title!r} with value {value!r}", lambda:
                menu.description == title and find(column, "Destination " + value)
                and not state(menu, spi.STATE_EXPANDED))
        assert menu.name == "Pickup"

    def choices(park):
        def ready():
            row = find(menu, "Park " + park)
            if row and row.getRole() == spi.ROLE_LIST_ITEM:
                items = list(row.parent)
                if (len(items) == 5 and all(items) and state(menu, spi.STATE_EXPANDED)
                        and any(state(item, spi.STATE_FOCUSED) for item in items)
                        and all(state(items[i], spi.STATE_SENSITIVE) == (park == "open")
                                for i in (2, 4))):
                    return items

        rows = observe(f"choices while the park is {park}", ready)
        assert [r.name for r in rows] == [
            "Library", "Library", "Park " + park, "No pickup", "Museum",
        ]
        return rows

    def focus(command, row):
        key(command)
        observe(f"{command} to {row.name}", lambda: state(row, spi.STATE_FOCUSED))

    chosen("east", "Library")
    key("Tab")
    key("space")
    rows = choices("closed")
    assert state(rows[1], spi.STATE_SELECTED)
    focus("Home", rows[0])
    key("Return")
    chosen("west", "Library")

    click(menu)
    rows = choices("closed")
    focus("End", rows[4])
    key("Return")
    focus("Up", rows[3])
    key("Return")
    chosen("", "No pickup")

    key("space")
    choices("closed")
    assert hours.queryAction().doAction(0)
    rows = choices("open")
    focus("End", rows[4])
    key("Return")
    chosen("Museum", "Museum")

    key("space")
    choices("open")
    assert hours.queryAction().doAction(0)
    rows = choices("closed")
    assert state(rows[4], spi.STATE_SELECTED)
    key("Escape")
    chosen("Museum", "Museum")

    click(lock)
    observe("a locked menu", lambda: not state(menu, spi.STATE_SENSITIVE))
    click(menu)
    click(lock)
    observe("the unlocked menu", lambda: state(menu, spi.STATE_SENSITIVE))
    chosen("Museum", "Museum")


def toggles(app, key, click, pointer):
    get, _, _ = interaction(app)
    flag, switch, slider = [get(name) for name in ("Flag", "Include read", "Batch size")]
    lock = get("Lock")
    assert flag.getRole() == spi.ROLE_CHECK_BOX
    assert slider.getRole() == spi.ROLE_SLIDER
    value = slider.queryValue()
    assert (value.minimumValue, value.maximumValue, value.currentValue) == (5, 50, 10)

    def state(node, bit):
        return node.getState().contains(bit)

    def focus(node):
        key("Tab")
        until(app, f"focus on {node.name}", lambda: state(node, spi.STATE_FOCUSED))

    def count():
        label = next(n.name for n in lock.parent if n and n.name.startswith("Adjustments "))
        return tuple(map(int, label.removeprefix("Adjustments ").split(" / ")))

    get("Status plain all 10")
    assert not state(flag, spi.STATE_CHECKED) and state(switch, spi.STATE_CHECKED)
    focus(flag)
    key("space")
    get("Trail IC")
    focus(switch)
    key("space")
    get("Trail ICS")
    get("Status flagged unread 10")
    assert state(flag, spi.STATE_CHECKED) and not state(switch, spi.STATE_CHECKED)
    focus(slider)
    key("Right")
    get("Status flagged unread 15")
    get("Adjustments 1 / 1")

    x, y, width, height = slider.queryComponent().getExtents(spi.WINDOW_COORDS)
    middle = y + height // 2

    def preview(threshold):
        return value.currentValue >= threshold and count()[0] > 1

    pointer(x + (width - 24) * 2 // 9, middle, 1)
    try:
        pointer(x + width // 2, middle, 0)
        until(app, "an intermediate range edit", lambda: preview(20))
        assert count()[1] == 1
        pointer(x + width - 10, middle, 0)
        get("Status flagged unread 50")
        assert count()[1] == 1
    finally:
        pointer(x + width - 10, middle, 2)
    until(app, "one drag commit", lambda: count()[1] == 2)
    key("Left")
    get("Status flagged unread 45")
    assert count()[1] == 3
    click(lock)
    until(app, "the disabled controls", lambda: all(
        not state(c, spi.STATE_SENSITIVE) for c in (flag, switch, slider)
    ))
    for control in (flag, switch, slider, lock):
        click(control)
    until(app, "the enabled controls", lambda: state(flag, spi.STATE_SENSITIVE))
    get("Status flagged unread 45")
    get("Trail ICS")
    assert count()[1] == 3
    focus(flag)

    caption = get("Flag messages for review")
    x, y, width, height = caption.queryComponent().getExtents(spi.WINDOW_COORDS)
    y += height // 2
    pointer(x + 8, y, 1)
    try:
        pointer(x + width // 5, y, 0)
        until(app, "selected caption text", lambda: caption.queryText().getNSelections() == 1)
    finally:
        pointer(x + width // 5, y, 2)


def message(app, get, click, send, press, text):
    field = get("Draft")
    assert field.getState().contains(spi.STATE_MULTI_LINE)
    click(field)
    send("type", "one")
    send("key", "Return")
    until(app, "first line", lambda: text(field) == "one\n")
    press("Show help")
    press("Resume editing")
    until(app, "draft focus", lambda: field.getState().contains(spi.STATE_FOCUSED))
    send("type", "two")
    until(app, "line break", lambda: text(field) == "one\ntwo")
    press("Save")
    get("Saved: one\ntwo")
    press("Clear")
    until(app, "cleared", lambda: text(field) == "")
