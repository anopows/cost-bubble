#!/usr/bin/env python3
"""Inspect active X11 windows and AT-SPI2 DocumentWeb URLs / Sidebar rects on Linux."""
import os
import subprocess
from urllib.parse import urlsplit

def x11_info():
    print("=== X11 Active Window ===")
    for cmd in (["xprop", "-root", "_NET_ACTIVE_WINDOW"], ["wmctrl", "-lpG"]):
        try:
            out = subprocess.check_output(cmd, text=True, stderr=subprocess.STDOUT)
            print(f"$ {' '.join(cmd)}\n{out.strip()}")
        except Exception as exc:
            print(f"$ {' '.join(cmd)} failed: {exc}")

def atspi_info():
    print("\n=== AT-SPI2 Applications & Web Documents ===")
    try:
        import pyatspi
    except ImportError:
        print("pyatspi not installed (apt install python3-pyatspi)")
        return
    desktop = pyatspi.Registry.getDesktop(0)
    for app in desktop:
        if not app:
            continue
        name = app.name or ""
        if not any(k in name.lower() for k in ("claude", "antigravity", "codex", "chatgpt", "electron")):
            continue
        print(f"\nApp: {name!r} (children={app.childCount})")
        queue = [app]
        visited = 0
        while queue and visited < 300:
            node = queue.pop(0)
            visited += 1
            try:
                role = node.getRoleName()
                nname = node.name or ""
            except Exception:
                continue
            if role in ("document web", "document frame"):
                doc_url = None
                try:
                    doc = node.queryDocument()
                    doc_url = doc.getAttributeValue("URI") or doc.getAttributeValue("DocURL")
                except Exception:
                    pass
                url = urlsplit(doc_url or "")
                # A diagnostic should never print OAuth queries or inline HTML.
                route = url.path.split("/")[1:2] if url.scheme in ("https", "app") else []
                print(f"  [{role}] scheme={url.scheme!r} host={url.hostname!r} route={route!r}")
            if "sidebar" in nname.lower():
                try:
                    ext = node.queryComponent().getExtents(pyatspi.DESKTOP_COORDS)
                    print(f"  [sidebar candidate: {role}] name={nname!r} extents=({ext.x},{ext.y},{ext.width},{ext.height})")
                except Exception:
                    pass
            if role in ("application", "frame", "filler", "panel", "scroll pane", "split pane", "document web", "landmark", "grouping"):
                try:
                    for i in range(min(node.childCount, 48)):
                        ch = node.getChildAtIndex(i)
                        if ch:
                            queue.append(ch)
                except Exception:
                    pass

def storage_paths():
    print("\n=== Local Provider Paths ===")
    home = os.path.expanduser("~")
    for p in (
        f"{home}/.config/Claude/claude-code-sessions",
        f"{home}/.claude/projects",
        f"{home}/.config/Antigravity/app_storage.json",
        f"{home}/.gemini/antigravity/conversation_summaries.db",
        os.path.join(os.environ.get("XDG_STATE_HOME", f"{home}/.local/state"), "codex/logs"),
        f"{home}/.codex",
    ):
        print(f"  {'EXISTS' if os.path.exists(p) else 'missing':7s} {p}")

if __name__ == "__main__":
    x11_info()
    atspi_info()
    storage_paths()
