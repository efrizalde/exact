"""Compare the native Linux Commands window with LLP 1253.001 D1."""
import os
import subprocess
import sys
from contextlib import contextmanager

from desktop_test import find, interaction, spi, until


@contextmanager
def window(executable):
    with subprocess.Popen([executable]) as app:
        try:
            _, _, send = interaction(app)

            def own():
                for candidate in spi.Registry.getDesktop(0):
                    if candidate and candidate.get_process_id() == app.pid:
                        return candidate

            root = until(app, "window owner", own)

            def get(name):
                return until(app, name, lambda: find(root, name))

            get("Mark read")
            wid = subprocess.check_output([
                "xdotool", "search", "--onlyvisible", "--pid", str(app.pid), "--name", "^Commands$"
            ], text=True).splitlines()[-1]
            send("windowsize", "--sync", wid, 720, 820)
            send("windowfocus", "--sync", wid)
            yield app, get, wid
        finally:
            if app.poll() is None:
                app.terminate()


def check(executable):
    with window(executable) as (app, get, wid):
        _, click, send = interaction(app)

        def key(chord):
            send("key", "--clearmodifiers", chord)

        def menu(name, label):
            top = get(name)
            click(top)
            return until(app, f"{name} menu item {label}", lambda: find(top, label))

        key("ctrl+shift+z")
        get("S")
        entry = menu("Edit", "Retry")
        assert entry.queryAction().doAction(0)
        get("SR")
        click(get("Mute"))
        get("Unmute")
        key("ctrl+shift+z")
        get("SRR")
        key("ctrl+u")
        get("SRRA")
        click(get("Expand"))
        until(app, "Other enabled", lambda: get("Other").getState().contains(spi.STATE_SENSITIVE))
        key("ctrl+u")
        get("SRRAO")
        click(get("Unmute"))
        key("ctrl+a")
        get("Flagged")
        key("ctrl+Return")
        get("Unflagged")
        key("ctrl+shift+bracketleft")
        get("Flagged")
        key("ctrl+shift+bracketright")
        get("Unflagged")
        field = get("Search")
        click(field)
        send("type", "editable")
        key("ctrl+a")
        send("type", "e")
        text = field.queryText()
        until(app, "Select All in the editor", lambda: text.getText(0, text.characterCount) == "e")
        get("Unflagged")
        key("ctrl+u")
        until(app, "editor cleared its line", lambda: text.characterCount == 0)
        key("F12")
        get("Flagged")
        click(get("Details"))
        get("Unflagged")
        key("ctrl+w")
        key("ctrl+u")
        get("SRRAOO")

        with window(executable) as (other, second, _):
            click(second("Mute"))
            second("Unmute")
            key("ctrl+shift+z")
            second("R")
            key("ctrl+shift+w")
            assert other.wait(timeout=5) == 0
        send("windowfocus", "--sync", wid)
        get("Mute")
        click(get("Details"))
        get("Flagged")
        key("ctrl+shift+z")
        get("SRRAOOS")
        key("ctrl+shift+w")
        assert app.wait(timeout=5) == 0
        print("Menu, binding changes, editor, Close and window isolation passed")


if __name__ == "__main__":
    check(os.path.abspath(sys.argv[1]))
