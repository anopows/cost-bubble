# Cost Bubble

A lightweight floating pill that shows live session cost and context fill right beside your **Codex**, **Claude Code**, or **Antigravity** sidebar—on **macOS**, **Windows**, and **Linux**.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble smoked-glass pill following Codex chats, expanding on hover with context details, and opening the inline Spend mix sheet on click" width="840" />
</p>

- **Live spend & context at a glance** — Follows your active chat automatically in a translucent smoked-glass pill, with a compact context micro-bar, purple dots for active subagents, and a hover status strip for context fill, cache hit rate, subagents, and call count.
- **Inline Spend mix breakdown** — Click any session’s **cost** or **context bar** to expand a Spend mix sheet right inside the pill—showing uncached, cached, output, and subagent spend, estimated cache-miss overhead, and top cost drivers over $0.50.
- **Switch chats from the pill** — Hover to compare today’s sessions and daily total, sort by activity or cost, or click any title to jump straight to that chat.

---

## Install

### macOS

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

Or `npx cost-bubble@latest install`, or download **[Cost-Bubble-macOS.zip](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip)**.

> **First run:** Enable **Cost Bubble** in **System Settings → Privacy & Security → Accessibility** (or click the menu bar gauge icon → *Open Accessibility Settings…*).

### Windows

```powershell
irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
```

Or download the installer: **[x64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe)** · **[ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe)**.

### Linux

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

Or download **[AppImage (x86_64)](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage)** · **[AppImage (ARM64)](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage)** · **[.deb packages](https://github.com/anopows/cost-bubble/releases/latest)**. *(Floating pill uses X11; Wayland shows spend in the tray.)*

---

## Controls

| Action | Result |
| --- | --- |
| **Hover pill** | Expand today’s sessions, daily total, and live context/cache strip |
| **Click cost or context bar** | Toggle inline Spend mix sheet (spend split, cache rate, top drivers >$0.50) |
| **Click chat title** | Jump to that chat |
| **Click outside / `Esc` / `×`** | Close open Spend mix sheet |
| **Drag, left edge, `−` / `+`, `⇅`, `≡`** | Move, resize, zoom, sort, or change theme & options per app |

---

## How Estimates Work

Cost Bubble reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog. Everything stays on your machine; estimates may differ from API or subscription bills.

<details>
<summary>Pricing, update & uninstall details</summary>

- **Fast & priority tiers:** Codex and Claude fast/priority/ultrafast requests use their recorded speed tier when priced; unrecognized premium tiers display as unpriced (`—`).
- **Subagents & reviewers:** Purple dots mark active subagents, and subagent/reviewer spend is included in session totals and the Spend mix breakdown.
- **Custom config paths:** `CODEX_HOME` and `CLAUDE_CONFIG_DIR` are respected automatically.
- **Update:** Re-run your platform’s install command above.
- **Uninstall:**
  - **Windows:** Remove **Cost Bubble** from **Settings → Apps → Installed Apps**.
  - **Linux:** `sudo apt remove cost-bubble` (for `.deb`), or delete `~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop`.
  - **macOS:** Run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and delete `~/Applications/Cost Bubble.app`, `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`, and optionally `~/Library/Caches/io.github.anopows.cost-bubble/`.

</details>

---

## Development

See [v1/README.md](v1/README.md) to build and test from source, or [docs/signed-releases.md](docs/signed-releases.md) for macOS signing. Released under the [MIT License](LICENSE).
