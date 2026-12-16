"""Exercise the native SDUI trial in a private X11 or Wayland session."""
import os
import subprocess
import sys
import tempfile

from desktop_test import spi, until
from submissions_test import window


def check(executable, capture=lambda name: None):
    with window(executable) as (app, get, _, send):
        def press(name, role=spi.ROLE_PUSH_BUTTON):
            assert get(name, role).queryAction().doAction(0), name

        def page(name):
            press(name, spi.ROLE_PAGE_TAB)

        def counter(n, section, clicks):
            get(f"Section: {section} | Server revision: v{n} | Server action clicks: {clicks}")

        counter(1, "overview", 0)
        second = subprocess.run([executable], capture_output=True, text=True, timeout=10)
        assert second.returncode and "session is already open" in second.stderr
        wayland = os.environ.get("GDK_BACKEND") == "wayland"
        if not wayland:
            wid = subprocess.check_output([
                "xdotool", "search", "--onlyvisible", "--all", "--pid", str(app.pid),
                "--name", "^Exact3 Showcase$"
            ], timeout=5, text=True).strip()
            send("windowfocus", "--sync", wid)

        def key(name):
            if wayland:
                subprocess.run(["wtype", "-P", name, "-s", "35", "-p", name], timeout=5, check=True)
            else:
                send("key", name)

        def focused(name):
            return get(name, spi.ROLE_PUSH_BUTTON).getState().contains(spi.STATE_FOCUSED)

        # The tab switcher and scroller can each be a focus stop.
        start = "Scratchpad  ·  0 local taps"
        for _ in range(12):
            if focused(start):
                break
            key("Tab")
        until(app, "scratchpad focus", lambda: focused(start))
        key("space")
        scratch = "Scratchpad  ·  1 local taps"
        until(app, "focus on edited scratchpad", lambda: focused(scratch))
        key("Tab")
        action = "Server Action (+1)"
        until(app, "action focus", lambda: focused(action))
        key("space")
        counter(2, "overview", 1)
        until(app, "action focus after refresh", lambda: focused(action))
        press("Finance")
        counter(3, "finance", 1)
        press("Study")
        counter(4, "study", 1)
        press("Test Unknown Component Fallback")
        get("Fallback: FutureChartV9 is unknown on this binary and degraded safely to primitive text.")
        press("Hide Unknown Component")
        counter(6, "study", 1)
        press("Refresh X3RS Screen")
        counter(7, "study", 1)
        get(scratch)
        capture("feed")

        page("Calculator")
        get("$2,528.27")
        get("$510,177.95")
        slider = get("Loan amount", spi.ROLE_SLIDER).queryValue()
        slider.currentValue = 411000
        get("Loan amount: $410000")
        assert slider.currentValue == 410000
        get("$2,591.48")
        get("amort    1: $396,333.33   →   30: $0.00", spi.ROLE_IMAGE)
        capture("calc")

        page("Quiz")
        first = "A: X3WD (Sandboxed)"
        press(first)
        press("B: Zero (ephemeral detent sheet only)")
        press("A: Bounded acyclic State Cell DAG")
        get("Quiz complete! Final score: 3/3")
        press("Emit Score WidgetEvent")
        get("Local event · submit_quiz_score · 34 bytes")
        capture("quiz")
        press("Restart Quiz")
        get(first)

        page("Diagrams")
        get("Monthly payment formula", spi.ROLE_IMAGE)
        get("How a server screen or widget reaches the app", spi.ROLE_IMAGE)
        capture("diagrams")
        page("Artifact")
        get("Orbital double pendulum")
        get("Static preview of a double pendulum and its orbit", spi.ROLE_IMAGE)
        get("Interactive browser artifacts are unavailable in this build. No browser or remote script runs here.")
        capture("preview")
        page("Live screen")
        get(scratch)
        counter(7, "study", 1)
        if wayland:
            subprocess.run(["wtype", "-M", "ctrl", "-k", "w", "-m", "ctrl"], timeout=5, check=True)
        else:
            send("key", "ctrl+w")
        assert app.wait(timeout=5) == 0
        print("Showcase screen, widgets, diagrams, keyboard focus and close passed")



def assistant(executable, capture=lambda name: None):
    from submissions_test import focus

    with window(executable) as (app, get, _, send):
        def read(text):
            return text.getText(0, text.characterCount)

        get("Recent Notes v1")
        if os.environ.get("GDK_BACKEND") != "wayland":
            focus(app, send)
        draft = get("Note draft", spi.ROLE_TEXT)
        draft.queryEditableText().setTextContents("Unsent draft")
        text = draft.queryText()
        until(app, "draft", lambda: read(text) == "Unsent draft")
        text.setCaretOffset(4)
        get("$2,528.27")
        slider = get("Loan amount", spi.ROLE_SLIDER).queryValue()
        slider.currentValue = 410000
        get("$2,591.48")
        get("amort    1: $396,333.33   →   30: $0.00", spi.ROLE_IMAGE)
        capture("before")
        prompt = get("Ask Notes Assistant", spi.ROLE_TEXT)
        prompt.queryEditableText().setTextContents("Summarize")
        until(app, "prompt", lambda: read(prompt.queryText()) == "Summarize")
        assert get("Send", spi.ROLE_PUSH_BUTTON).queryAction().doAction(0)
        get("Recent Notes v2")
        assert read(text) == "Unsent draft"
        assert text.caretOffset == 4
        assert slider.currentValue == 410000
        get("$2,591.48")
        assert not read(prompt.queryText())
        capture("after")
        assert get("Pinned", spi.ROLE_LINK).queryAction().doAction(0)
        get("Pinned Notes v2")
        get("No pinned messages")
        assert get("Recent", spi.ROLE_LINK).queryAction().doAction(0)
        get("Recent Notes v2")
        get("$2,528.27")
        assert get("Loan amount", spi.ROLE_SLIDER).queryValue().currentValue == 400000
        assert get("Close", spi.ROLE_PUSH_BUTTON).queryAction().doAction(0)
        assert app.wait(timeout=5) == 0
        print("Notes Assistant kept the draft, caret and calculator on refresh and retired the previous row on navigation")



def compiled(executable, capture=lambda name: None):
    from submissions_test import focus

    with window(executable) as (app, get, _, send):
        def press(name, role=spi.ROLE_PUSH_BUTTON):
            assert get(name, role).queryAction().doAction(0), name

        def follow(name):
            press(name, spi.ROLE_LINK)

        if os.environ.get("GDK_BACKEND") != "wayland":
            focus(app, send, 820)
        get("Section: overview | Server revision: v1 | Server action clicks: 0")
        press("Scratchpad  ·  0 local taps")
        get("Scratchpad  ·  1 local taps", spi.ROLE_PUSH_BUTTON)
        press("Server Action (+1)")
        get("Section: overview | Server revision: v2 | Server action clicks: 1")
        get("Scratchpad  ·  1 local taps")
        press("Test Unknown Component Fallback")
        get("Fallback: FutureChartV9 is unknown on this binary and degraded safely to primitive text.")
        follow("Finance")
        get("Section: finance | Server revision: v4 | Server action clicks: 1")
        capture("feed")

        follow("Widgets (X3WD)")
        get("$2,528.27")
        get("Loan amount", spi.ROLE_SLIDER).queryValue().currentValue = 410000
        get("$2,591.48")
        get("amort    1: $396,333.33   →   30: $0.00", spi.ROLE_IMAGE)
        press("A: X3WD (Sandboxed)")
        press("B: Zero (ephemeral detent sheet only)")
        press("A: Bounded acyclic State Cell DAG")
        get("Quiz complete! Final score: 3/3")
        press("Emit Score WidgetEvent")
        get("Local event · submit_quiz_score · 34 bytes")
        get("Monthly payment formula", spi.ROLE_IMAGE)
        get("How a server screen or widget reaches the app", spi.ROLE_IMAGE)
        capture("widgets")

        follow("Artifact preview")
        get("Static preview of a double pendulum and its orbit", spi.ROLE_IMAGE)
        get("Interactive browser artifacts are unavailable in this build. No browser or remote script runs here.")
        capture("preview")
        follow("Live Feed (X3RS)")
        get("Section: overview | Server revision: v5 | Server action clicks: 1")
        press("Close")
        assert app.wait(timeout=5) == 0
        print("Compiled showcase navigation, feed actions, calculator, quiz, diagrams and preview passed")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as directory:
        os.environ["XDG_DATA_HOME"] = directory
        if sys.argv[1] == "--compiled":
            compiled(sys.argv[2])
        elif sys.argv[1] == "--assistant":
            assistant(sys.argv[2])
        else:
            check(sys.argv[1])
