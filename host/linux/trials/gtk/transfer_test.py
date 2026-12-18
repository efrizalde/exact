"""Exercise the local drop through X11, including a second GTK client."""
import subprocess

import gi

from desktop_test import close, display, find, interaction, spi, until

gi.require_version("Gtk", "4.0")
gi.require_version("Gdk", "4.0")
from gi.repository import Gdk, GLib, Gtk


def exercise(executable):
    with subprocess.Popen([executable]) as app:
        try:
            drive(app)
        finally:
            if app.poll() is None:
                app.terminate()


def drive(app):
    locate, click, send = interaction(app)

    def window(title):
        return subprocess.check_output(
            ["xdotool", "search", "--name", "^" + title + "$"], timeout=5, text=True
        ).strip()

    def bounds(widget):
        return tuple(widget.queryComponent().getExtents(spi.WINDOW_COORDS))

    def center(widget):
        x, y, w, h = bounds(widget)
        if w >= 24 and h >= 24:
            return x + w // 2, y + h // 2

    card = locate("Peak")
    destination = locate("Drop here").parent
    main = window("Exact Transfer")
    send("windowfocus", main)
    origin = until(app, "the link layout", lambda: center(card))
    target = until(app, "the drop view", lambda: center(destination))

    def pump():
        context = GLib.MainContext.default()
        while context.pending():
            context.iteration(False)

    def drag(start, end, trail=None, preview=None, cancel=False, revoke=False):
        x, y = start
        u, v = end
        send("mousemove", x, y, "mousedown", 1)
        try:
            # Exceed GTK's lift threshold inside the link, then cross
            # the receiver in several native motion events.
            def started():
                nonlocal offset
                offset = 40 - offset
                send("mousemove", x + offset, y)
                pump()
                if trail is None:
                    return lift.get_drag()
                return find(card.parent, "Events " + trail + "S")

            offset = 10
            until(app, "a native drag", started)
            for step in range(1, 11):
                send("mousemove", x + (u - x) * step // 10, y + (v - y) * step // 10)
                pump()
            if revoke:
                # The receiver closes its own preview under a stationary pointer.
                get("Trace " + preview + "PCcp")
            elif preview is not None:
                get("Trace " + preview + "PC")
                get("Items 0")
            if cancel:
                send("mousemove", u, v + 160)
                get("Trace " + preview + "PCcp")
        finally:
            send("mouseup", 1)

    def get(name):
        return until(app, name, lambda: pump() or find(card.parent, name))

    drag(origin, target, "", "")
    get("Events SDE")
    get("Trace PCDp")
    get("item-41")
    drag(origin, target, "SDE")
    get("Events SDESE")
    get("Trace PCDp")
    click(get("Clear"))
    get("Empty")
    drag(origin, target, "SDESE", "PCDp")
    get("Events SDESESDE")
    get("item-41")
    click(get("Clear"))
    get("Empty")
    drag(origin, target, "SDESESDE", "PCDpPCDp", cancel=True)
    get("Events SDESESDESE")
    get("Empty")

    peer = Gtk.Window(title="Text client", default_width=220, default_height=180)
    data = []
    completed = []
    sink = Gtk.DropTarget.new(str, Gdk.DragAction.COPY)

    def received(_, value, x, y):
        data.append(value)
        return True

    sink.connect("drop", received)
    peer.add_controller(sink)
    lift = Gtk.DragSource.new()
    lift.set_actions(Gdk.DragAction.COPY)
    lift.set_content(Gdk.ContentProvider.new_for_value("item-41"))
    lift.connect("drag-end", lambda *args: completed.append(True))
    peer.add_controller(lift)
    peer.present()
    try:
        until(app, "the other client", lambda: pump() or peer.get_mapped())
        send("windowmove", window("Text client"), 770, 40)
        outside = (860, 130)
        drag(origin, outside, "SDESESDESE")
        until(app, "public text", lambda: pump() or data)
        assert data == ["Peak"], data
        get("Events SDESESDESESE")
        drag(outside, target)
        until(app, "foreign drag completion", lambda: pump() or completed)
        get("Empty")
        drag(origin, target, "SDESESDESESE", "PCDpPCDpPCcp")
        get("Events SDESESDESESESDE")
        get("item-41")
    finally:
        peer.destroy()
    click(get("Clear"))
    get("Empty")
    click(get("Revoke on entry"))
    drag(origin, target, "SDESESDESESESDE", "PCDpPCDpPCcpPCDp", revoke=True)
    get("Events SDESESDESESESDESE")
    get("Empty")
    close(app, display.Display(), main)
