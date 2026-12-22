#!/usr/bin/env python3
"""Exercise the built HUD on an isolated X11 display with synthetic Claude sessions.

Run under dbus-run-session and xvfb-run with a temporary HOME. The same script
serves the GTK provider window in a separate process so AT-SPI can inspect it.
"""
import contextlib
import json
import os
import re
import signal
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import uuid

TITLE = "Current Linux smoke chat"
OTHER = "Second Linux smoke chat"


def fixture_window():
    import gi
    gi.require_version("Gtk", "3.0")
    from gi.repository import Gdk, GLib, Gtk
    win = Gtk.Window(title=TITLE)
    win.set_wmclass("com.anthropic.claude", "com.anthropic.Claude")
    win.set_default_size(820, 540)
    row = Gtk.Box()
    sidebar = Gtk.Label(label="Chats")
    sidebar.set_size_request(184, -1)
    sidebar.get_accessible().set_name("Sidebar")
    row.pack_start(sidebar, False, False, 0)
    row.pack_start(Gtk.Label(label=TITLE), True, True, 0)
    win.add(row)
    # Distinct, flat backgrounds let the root screenshot distinguish alpha
    # blending from a window that is merely painted in the matching theme.
    def paint(rgb):
        color = Gdk.RGBA()
        color.parse(rgb)
        win.override_background_color(Gtk.StateFlags.NORMAL, color)
        return True
    paint("#83e4ff")
    GLib.unix_signal_add(GLib.PRIORITY_DEFAULT, signal.SIGUSR1, paint, "#343a48")
    win.show_all()
    Gtk.main()


def run(*args):
    return subprocess.check_output(args, text=True, stderr=subprocess.DEVNULL).strip()


def wait_for(description, check, timeout=12):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            value = check()
            if value:
                return value
        except subprocess.CalledProcessError:
            pass
        time.sleep(0.1)
    raise AssertionError(f"Timed out waiting for {description}")


def window(title):
    ids = run("xdotool", "search", "--onlyvisible", "--name", f"^{title}$")
    return ids.splitlines()[0] if ids else None


def geometry(wid):
    attrs = run("xwininfo", "-id", wid).splitlines()
    return tuple(int(next(s.split(":")[-1] for s in attrs if key in s))
                 for key in ("Absolute upper-left X:", "Absolute upper-left Y:", "Width:", "Height:"))


def seed(home):
    config = home / ".config"
    sessions = config / "Claude/claude-code-sessions/account/workspace"
    sessions.mkdir(parents=True)
    prefs = config / "io.github.anopows.cost-bubble"
    prefs.mkdir()
    (prefs / "prefs.json").write_text(json.dumps({"show_all_chats": True}))
    routes = []
    for title in (TITLE, OTHER):
        route = str(uuid.uuid4())
        routes.append(route)
        data = {"sessionId": f"local_{route}", "cliSessionId": str(uuid.uuid4()),
                "title": title, "lastActivityAt": int(time.time() * 1000)}
        (sessions / f"local_{route}.json").write_text(json.dumps(data))
        project = home / ".claude/projects/smoke"
        project.mkdir(parents=True, exist_ok=True)
        usage = {"input_tokens": 10000, "output_tokens": 200, "cache_read_input_tokens": 80000,
                 "context_window_size": 200000}
        event = {"type": "assistant", "requestId": route, "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
                 "message": {"model": "claude-opus-5-5", "usage": usage}}
        (project / (data["cliSessionId"] + ".jsonl")).write_text(json.dumps(event) + "\n")
    return routes


def test(binary):
    scale = int(os.environ.get("GDK_SCALE", "1"))
    with tempfile.TemporaryDirectory(prefix="cost-bubble-x11-") as tmp, contextlib.ExitStack() as children:
        home = Path(tmp)
        second = seed(home)[1]
        env = {**os.environ, "HOME": tmp, "CLAUDE_CONFIG_DIR": str(home / ".claude"), "XDG_CONFIG_HOME": str(home / ".config"),
               "XDG_CACHE_HOME": str(home / ".cache"), "XDG_DATA_HOME": str(home / ".local/share"),
               "GNOME_ACCESSIBILITY": "1", "XDG_SESSION_TYPE": "x11", "GDK_BACKEND": "x11"}
        # Register an isolated desktop handler for the same URI scheme as Claude.
        opener = home / "xdg-open"
        opener.write_text('#!/bin/sh\nprintf "%s" "$1" > "$HOME/opened-uri"\n')
        opener.chmod(0o755)
        apps = Path(env["XDG_DATA_HOME"]) / "applications"
        apps.mkdir(parents=True)
        (apps / "smoke.desktop").write_text(
            f"[Desktop Entry]\nName=Smoke\nType=Application\nExec={opener} %u\nMimeType=x-scheme-handler/claude;\n")
        (home / ".config/mimeapps.list").write_text("[Default Applications]\nx-scheme-handler/claude=smoke.desktop;\n")

        def launch(*args):
            proc = subprocess.Popen(args, env=env)
            def stop():
                proc.terminate()
                try:
                    proc.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
            children.callback(stop)
            return proc

        launch("openbox")
        wait_for("window manager", lambda: "window id # 0x" in run("xprop", "-root", "_NET_SUPPORTING_WM_CHECK"))
        composite = "--composited" in sys.argv
        if composite:
            launch("xcompmgr", "-n")
        fixture = launch(sys.executable, __file__, "--fixture")
        host = wait_for("provider", lambda: window(TITLE))
        run("xdotool", "windowactivate", "--sync", host)
        x, y, _, _ = geometry(host)
        run("xdotool", "mousemove", "1", "1")
        launch(binary)
        pill = wait_for("HUD", lambda: window("Cost Bubble"))
        def anchored():
            px, py, w, _ = geometry(pill)
            expected_y = max(y + 10*scale, 29*scale)
            return abs(px-x-190*scale) <= 2 and abs(py-expected_y) <= 2 and w == 180*scale
        wait_for("AT-SPI sidebar alignment", anchored)
        assert run("xdotool", "getactivewindow") == host
        from PIL import ImageGrab
        def check_paint(wid, backdrop, surface, opacity, bottom_only=False):
            px, py, width, height = geometry(wid)
            img = ImageGrab.grab(bbox=(px, py, px + width, py + height))
            corners = ((0, height-1), (width-1, height-1)) if bottom_only else (
                (0, 0), (width-1, 0), (0, height-1), (width-1, height-1)
            )
            for corner in corners:
                if img.getpixel(corner)[:3] != backdrop:
                    return False
            alpha = opacity if composite else 1.0
            expected = tuple(round(a * alpha + b * (1-alpha)) for a, b in zip(surface, backdrop))
            sample = img.getpixel((width // 2, height - 3*scale))[:3]
            return max(abs(a-b) for a, b in zip(sample, expected)) <= 3

        light_bg, dark_bg = (131, 228, 255), (52, 58, 72)
        light, dark = (232, 237, 244), (20, 22, 26)
        wait_for("light pill corners and fill", lambda: check_paint(pill, light_bg, light, .88))
        fixture.send_signal(signal.SIGUSR1)
        wait_for("live dark pill corners and fill", lambda: check_paint(pill, dark_bg, dark, .62))
        def point(dx, dy):
            px, py, _, _ = geometry(pill)
            run("xdotool", "mousemove", str(px+dx*scale), str(py+dy*scale))
        point(60, 18)
        wait_for("Pocket opens", lambda: geometry(pill)[2] == 336*scale and geometry(pill)[3] >= 140*scale)
        def hidden(title):
            try:
                return not window(title)
            except subprocess.CalledProcessError:
                return True
        def options_visible():
            for wid in re.findall(r"^\s+(0x[\da-f]+) ", run("xwininfo", "-root", "-children"), re.MULTILINE):
                if "_NET_WM_WINDOW_TYPE_POPUP_MENU" in run("xprop", "-id", wid, "_NET_WM_WINDOW_TYPE"):
                    if "IsViewable" in run("xwininfo", "-id", wid):
                        return True
            return False
        # Give the refresh timer time to re-enter the menu loop before dismissal.
        for _ in range(2):
            point(284, 57)
            run("xdotool", "click", "1")
            wait_for("native options menu", options_visible)
            time.sleep(.4)
            run("xdotool", "key", "Escape")
            wait_for("options dismissal", lambda: not options_visible())
        # Pin the compact spend stack while Pocket is open.
        point(54, 13)
        time.sleep(.6)
        assert hidden("Cost Bubble Detail")
        for wid in re.findall(r"^\s+(0x[\da-f]+) ", run("xwininfo", "-root", "-children"), re.MULTILINE):
            if "_NET_WM_WINDOW_TYPE_TOOLTIP" in run("xprop", "-id", wid, "_NET_WM_WINDOW_TYPE"):
                assert "IsViewable" not in run("xwininfo", "-id", wid), "native tooltip covers the HUD"
        assert run("xdotool", "getactivewindow") == host
        run("xdotool", "mousedown", "1")
        time.sleep(.12)
        run("xdotool", "mouseup", "1")
        time.sleep(.4)
        assert hidden("Cost Bubble Detail"), "legacy detail window should stay hidden"
        wait_for("dark expanded corners and fill", lambda: check_paint(pill, dark_bg, dark, .70, bottom_only=True))
        assert run("xdotool", "getactivewindow") == host
        point(430, 240)
        time.sleep(.7)
        assert geometry(pill)[3] >= 140*scale, "breakdown closed before outside click"
        run("xdotool", "click", "1")
        wait_for("outside-click dismissal", lambda: geometry(pill)[3] < 60*scale)
        point(60, 18)
        wait_for("second expansion", lambda: geometry(pill)[3] >= 105*scale)
        point(68, 28)
        run("xdotool", "click", "1")
        wait_for("recent thread picker", lambda: 165*scale <= geometry(pill)[3] < 250*scale)
        # The arrow opens the chat. The row itself shows its costs.
        point(315, 164)
        run("xdotool", "click", "1")
        uri = home / "opened-uri"
        wait_for("second chat deep link", lambda: uri.exists() and uri.read_text() == f"claude://claude.ai/epitaxy/local_{second}")
        point(120, 18)
        run("xdotool", "key", "ctrl+equal")
        wait_for("global zoom shortcut over HUD", lambda: geometry(pill)[2] > 336 * scale)
        run("xdotool", "key", "ctrl+0")
        wait_for("zoom reset", lambda: geometry(pill)[2] == 336 * scale)
        run("xdotool", "windowminimize", host)
        wait_for("HUD hiding on focus loss", lambda: hidden("Cost Bubble"))
        print(f"PASS X11 at {scale}x: light/dark fill and corners (composited={composite}), focus, rows, Pocket pin, outside click, URI handler, zoom, hide")


if __name__ == "__main__":
    if sys.argv[1] == "--fixture":
        fixture_window()
    else:
        test(str(Path(sys.argv[1]).resolve()))
