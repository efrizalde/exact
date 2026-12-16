"""Run the unchanged account Notebook against two isolated test identities."""
from contextlib import contextmanager, nullcontext
from http.client import HTTPConnection
import os
import select
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.parse import urlsplit
from xml.etree import ElementTree

from desktop_test import close, display, find, interaction, spi, until

APP = "com.exact.notebookauth"
INSTALLED = f"/usr/lib/{APP}/app"


def browser(url):
    # Only the trial's loopback provider and disposable accounts run here.
    request = urlsplit(url)
    assert request.scheme == "http" and request.hostname == "127.0.0.1"
    assert request.path == "/oauth/authorize"
    home = Path.home()
    visits = home / "visits"
    seen = visits.read_text()
    visits.write_text(seen + ".")
    if len(seen) >= 5:
        return  # Leave the last sign-in pending until the window closes.
    account = ["alice", "bob", "alice", "bob", "alice"][len(seen)]
    provider = HTTPConnection(request.hostname, request.port, timeout=5)
    provider.request("GET", request.path + "?" + request.query + "&account=" + account)
    callback = provider.getresponse().getheader("Location")
    assert callback.startswith(APP + ":/oauth?")
    # Neither an earlier response nor another route can consume this login.
    for wrong in [
        APP + ":/oauth?state=old&error=access_denied",
        callback + "&state=old",
        callback.replace(":/oauth?", ":/elsewhere?"),
    ]:
        subprocess.run([INSTALLED, wrong], check=True, timeout=5)
    subprocess.run(["gio", "open", callback], check=True, timeout=5)
    subprocess.run([INSTALLED, callback], check=True, timeout=5)


def install(root):
    home = Path(root)
    data = home / "share"
    entries = data / "applications"
    entries.mkdir(parents=True)
    env = dict(
        os.environ, HOME=root, XDG_DATA_HOME=str(data), XDG_DATA_DIRS="/usr/share",
        XDG_CONFIG_HOME=root, XDG_CACHE_HOME=root, GIO_USE_VFS="local",
    )
    env.setdefault("XAUTHORITY", str(Path.home() / ".Xauthority"))
    (home / "visits").write_text("")
    (entries / "browser.desktop").write_text(
        "[Desktop Entry]\nType=Application\nName=Test browser\n"
        f'Exec=/usr/bin/python3 "{Path(__file__).resolve()}" --browser %u\n'
        "MimeType=x-scheme-handler/http;\n"
    )
    (home / "mimeapps.list").write_text(
        "[Default Applications]\nx-scheme-handler/http=browser.desktop;\n"
    )
    subprocess.run(["update-desktop-database", entries], check=True, env=env, timeout=5)
    subprocess.run([INSTALLED, APP + ":/oauth?state=cold"], env=env, timeout=3, check=True)
    assert not (data / "exact" / "accounts").exists()
    return env


@contextmanager
def provider(server, env):
    with subprocess.Popen(
        [server, "--port", "8787", "--callback-scheme", APP], stdout=subprocess.PIPE, env=env
    ) as child:
        try:
            assert select.select([child.stdout], [], [], 5)[0]
            assert child.stdout.readline().strip() == b"http://127.0.0.1:8787"
            yield
        finally:
            child.terminate()
            child.wait(timeout=5)


def drive(app, click, type_text):
    get, _, _ = interaction(app)

    def absent(*labels):
        root = spi.Registry.getDesktop(0)
        for label in labels:
            assert not find(root, label), label

    def enter(account):
        click(get("Sign in"))
        get("Signed in as " + account)
        get("Profile " + account)
        field = get("New note")
        assert field.queryText().characterCount == 0
        return field

    def leave(account, text):
        click(get("Sign out"))
        get("Sign in")
        absent(text, "New note", "Profile " + account, "Signed in as " + account)

    def contents():
        value = get("New note").queryText()
        return value.getText(0, value.characterCount)

    def add(field, text):
        click(field)
        type_text(text)
        until(app, "draft", lambda: contents() == text)
        click(get("Add note"))
        get(text)
        click(get("New note"))
        type_text("draft")
        until(app, "unsaved draft", lambda: "draft" in contents())

    absent("New note", "Add note")
    add(enter("alice"), "apples")
    leave("alice", "apples")
    field = enter("bob")
    absent("apples", "Profile alice")
    add(field, "pears")
    leave("bob", "pears")
    enter("alice")
    get("apples")
    absent("pears", "Profile bob")


@contextmanager
def keyring(env):
    home = Path(env["HOME"])
    daemon = ["gnome-keyring-daemon", "--foreground", "--components=secrets",
              "--unlock", "-C", home / "keyring"]
    with subprocess.Popen(daemon, env=env, stdin=subprocess.PIPE) as child:
        try:
            child.stdin.write(b"disposable")
            child.stdin.close()
            subprocess.run(
                ["gdbus", "wait", "--session", "--timeout", "5", "org.freedesktop.secrets"],
                check=True, env=env, timeout=7,
            )
            assert (Path(env["XDG_DATA_HOME"]) / "keyrings/login.keyring").exists()
            yield
        finally:
            child.terminate()
            child.wait(timeout=5)


@contextmanager
def window(executable, env, label):
    with subprocess.Popen([executable], env=env) as app:
        try:
            get, click, send = interaction(app)
            get(label)
            handle = subprocess.check_output(
                ["xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid),
                 "--name", "^Notebook$"], text=True, timeout=5
            ).strip()
            send("windowfocus", "--sync", handle)
            yield app, get, click, send
            close(app, display.Display(), handle)
        finally:
            if app.poll() is None:
                app.terminate()


def lock_account(env, app):
    subprocess.run(
        ["gdbus", "call", "--session", "-d", "org.freedesktop.secrets",
         "-o", "/org/freedesktop/secrets", "-m", "org.freedesktop.Secret.Service.Lock",
         "['/org/freedesktop/secrets/collection/login']"],
        check=True, env=env, timeout=5,
    )
    get = interaction(app)[0]
    get("Sign in")
    for name in ("apples", "New note", "Profile alice"):
        assert not find(spi.Registry.getDesktop(0), name)


def conflict(executable, env):
    attempt = subprocess.run(
        [executable], env=env, capture_output=True, text=True, timeout=5
    )
    assert attempt.returncode and "Close the running copy" in attempt.stderr, attempt.stderr


def wrong_handler(env, dev, visits):
    shadow = Path(env["XDG_DATA_HOME"]) / "applications" / f"{APP}.desktop"
    shadow.write_text(
        "[Desktop Entry]\nType=Application\nName=Other build\n"
        f"Exec={dev} %u\nMimeType=x-scheme-handler/{APP};\n"
    )
    with window(dev, env, "Sign in") as (_, get, click, _):
        click(get("Sign in"))
        get("Sign-in unavailable")
        assert not visits.read_text()
    shadow.unlink()


def exercise(backend, server, dev, portable):
    service = backend == "keyring"
    vault = keyring if service else lambda _: nullcontext()
    with tempfile.TemporaryDirectory() as root:
        env = install(root)
        visits = Path(root) / "visits"
        with vault(env), provider(server, env):
            wrong_handler(env, dev, visits)
            with window(INSTALLED, env, "Sign in") as (app, _, click, send):
                conflict(dev, env)
                drive(app, click, lambda text: send("type", "--delay", 20, text))
                assert visits.read_text() == "..."
            for copy, account in [(dev, "bob"), (portable, "alice")]:
                with window(copy, env, "Sign in") as (_, get, click, _):
                    conflict(INSTALLED, env)
                    click(get("Sign in"))
                    get("Profile " + account)
                    assert not find(spi.Registry.getDesktop(0), "apples")
            with window(INSTALLED, env, "Signed in as alice") as (app, get, _, _):
                get("apples")
                if service:
                    lock_account(env, app)
        accounts = Path(env["XDG_DATA_HOME"]) / "exact" / "accounts"
        credentials = [f for f in accounts.glob("*/files/**/*") if f.is_file()]
        assert bool(credentials) != service
        assert all(f.stat().st_mode & 0o077 == 0 for f in credentials)
        with vault(env):
            with window(INSTALLED, env, "Signed in as alice") as (app, get, click, _):
                get("apples")
                assert not find(spi.Registry.getDesktop(0), "pears")
                assert get("New note").queryText().characterCount == 0
                assert visits.read_text() == "....."
                click(get("Sign out"))
                click(get("Sign in"))
                get("Cancel")
                until(app, "pending browser", lambda: visits.read_text() == "......")
            with window(dev, env, "Signed in as bob") as (_, get, click, _):
                get("New note")
                assert not find(spi.Registry.getDesktop(0), "apples")
                click(get("Sign out"))
                get("Sign in")
            print(backend, "passed routing, isolated accounts and offline restart")


def isolated(paths):
    with tempfile.TemporaryDirectory() as root:
        env = dict(os.environ, HOME=root, XDG_RUNTIME_DIR=root, XDG_CONFIG_HOME=root,
                   XDG_CACHE_HOME=root, XDG_DATA_HOME=root)
        env.setdefault("XAUTHORITY", str(Path.home() / ".Xauthority"))
        for name in ("DBUS_SESSION_BUS_ADDRESS", "GNOME_KEYRING_CONTROL", "AT_SPI_BUS_ADDRESS"):
            env.pop(name, None)
        entries = Path(root) / "dbus-1/services"
        entries.mkdir(parents=True)
        service = "org.a11y.Bus.service"
        (entries / service).symlink_to(Path("/usr/share/dbus-1/services") / service)
        # The standard service directories include system services even with XDG_DATA_DIRS set.
        config = Path(root) / "session.conf"
        bus = ElementTree.parse("/usr/share/dbus-1/session.conf")
        dirs = bus.find("standard_session_servicedirs")
        dirs.tag = "servicedir"
        dirs.text = str(entries)
        bus.write(config)
        for backend, flags in [("keyring", []), ("files", [f"--config-file={config}"])]:
            subprocess.run(
                ["dbus-run-session", *flags, "--", sys.executable, __file__,
                 "--private", backend, *paths],
                check=True, env=env,
            )


if __name__ == "__main__":
    if sys.argv[1] == "--browser":
        browser(sys.argv[2])
    elif sys.argv[1] == "--private":
        exercise(*sys.argv[2:])
    else:
        isolated(sys.argv[1:])
