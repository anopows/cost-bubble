# Cost Bubble

A lightweight floating pill that shows live session cost and context fill right beside your **Codex**, **Claude Code**, or **Antigravity** sidebar—on **macOS**, **Windows**, and **Linux**.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble following Codex chats, expanding on hover, and opening context and cost breakdowns on click" width="840" />
</p>

- **Live spend & context at a glance** — Follows your active chat automatically, with a 4-bar input gauge (color-coded up to 300k+ tokens) and purple dots for active subagents.
- **Click for breakdowns** — Click any **price** for 5-min / 1-hr / daily / lifetime spend, cache efficiency, hourly burn chart, cost drivers, and clickable subagents. Click the **signal bars** for cached vs. fresh context and headroom.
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
| **Hover pill** | Expand today’s sessions and daily total |
| **Click price** | Toggle cost breakdown (hourly burn, spend mix, drivers, subagents) |
| **Click signal bars** | Toggle context window & cache breakdown |
| **Click chat title** | Jump to that chat |
| **Click outside / `Esc` / `×`** | Close open breakdown |
| **Drag, left edge, `−` / `+`, `⇅`, `≡`** | Move, resize, zoom, sort, or change theme & options per app |

---

## How Estimates Work

Cost Bubble reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog. Everything stays on your machine; estimates may differ from API or subscription bills.

<details>
<summary>Pricing, update & uninstall details</summary>

- **Fast & priority tiers:** Codex and Claude fast/priority/ultrafast requests use their recorded speed tier when priced; unrecognized premium tiers display as unpriced (`—`).
- **Subagents & reviewers:** Purple dots mark active subagents; automatic reviewers appear in their own breakdown row and are included in totals.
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
