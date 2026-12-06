#!/usr/bin/env python3
"""Check the native Wayland tray on a headless Weston desktop inside dbus-run-session."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

import dbus
import dbus.service
from dbus.mainloop.glib import DBusGMainLoop
from gi.repository import GLib


class Watcher(dbus.service.Object):
    def __init__(self, bus):
        super().__init__(bus, "/StatusNotifierWatcher")
        self.item = None

    @dbus.service.method("org.kde.StatusNotifierWatcher", in_signature="s", sender_keyword="sender")
    def RegisterStatusNotifierItem(self, item, sender):
        self.item = (sender, item) if item.startswith("/") else (item, "/StatusNotifierItem")


def verify(binary):
    DBusGMainLoop(set_as_default=True)
    bus = dbus.SessionBus()
    name = dbus.service.BusName("org.kde.StatusNotifierWatcher", bus=bus, do_not_queue=True)
    watcher = Watcher(name)
    with tempfile.TemporaryDirectory(prefix="cost-bubble-wayland-") as tmp:
        env = {**os.environ, "HOME": tmp, "XDG_RUNTIME_DIR": tmp, "XDG_SESSION_TYPE": "wayland",
               "GDK_BACKEND": "wayland", "WAYLAND_DISPLAY": "wayland-test"}
        env.pop("DISPLAY", None)
        weston = subprocess.Popen(["weston", "--backend=headless-backend.so", "--idle-time=0",
                                   "--socket=wayland-test", f"--log={tmp}/weston.log"], env=env)
        try:
            deadline = time.monotonic() + 10
            while not (Path(tmp) / "wayland-test").is_socket():
                if weston.poll() is not None or time.monotonic() > deadline:
                    raise RuntimeError((Path(tmp) / "weston.log").read_text())
                time.sleep(.1)
            app = subprocess.Popen([binary], env=env)
            try:
                ctx = GLib.MainContext.default()
                deadline = time.monotonic() + 15
                while not watcher.item and app.poll() is None and time.monotonic() < deadline:
                    ctx.iteration(False)
                    time.sleep(.02)
                assert watcher.item, f"Tray registration failed (exit={app.poll()})"
                service, path = watcher.item
                props = dbus.Interface(bus.get_object(service, path), "org.freedesktop.DBus.Properties")
                menu_path = props.Get("org.kde.StatusNotifierItem", "Menu")
                menu = dbus.Interface(bus.get_object(service, menu_path), "com.canonical.dbusmenu")
                _, tree = menu.GetLayout(0, -1, ["label"])
                assert "Quit Cost Bubble" in [n[1].get("label", "") for n in tree[2]]
                print("PASS native Wayland tray registration and menu")
            finally:
                app.terminate()
                app.wait(timeout=5)
        finally:
            weston.terminate()
            weston.wait(timeout=5)


if __name__ == "__main__":
    verify(str(Path(sys.argv[1]).resolve()))
