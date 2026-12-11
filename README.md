# Cost Bubble

Track the estimated cost and context usage of your active **Codex**, **Claude Code** or **Antigravity** conversation on macOS, Windows and Linux.

<p align="center">
  <img src="docs/twin-stacks.png" alt="Twin stacks showing $10.67 of $72.77 today and 166k of 258k tokens" width="164" />
</p>

**Twin stacks** puts the current thread’s spend today above the provider’s daily total. The other stack shows tokens used and the context limit. When the app can’t read the limit, it shows a dash and uses absolute token bands for the meter.

<p align="center">
  <img src="docs/pocket.png" alt="Pocket showing spend mix, cache hits, included overhead and the top cost driver for a synthetic thread" width="336" />
</p>

Hover to open **Pocket**. Compare uncached input, cache reads, output and agents. Check today’s cache rate alongside the latest main call, or open the most expensive calls for the day. [What changed in 2.0](docs/release-2.0.md)

---

## Install

These commands install the latest published release. For the 2.0 candidate, use the [source build instructions](v1/README.md).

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
| **Hover the bubble** | Open Pocket |
| **Click the stacks** | Pin or release the breakdown |
| **Click the daily total in Pocket** | Compare other threads by activity or spend. Choose a title to switch or an amount to inspect |
| **Click a spend category, cache row or top driver** | Inspect that part of today’s estimate |
| **Thread details** | See lifetime spend, context, token counts and recent costs where available |
| **Click outside or use ×** | Collapse Pocket |
| **Drag, left edge, − / +, ≡** | Move, resize, zoom or change appearance and options |

---

## How Estimates Work

Cost Bubble reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog. Everything stays on your machine; estimates may differ from API or subscription bills.

<details>
<summary>Pricing, update & uninstall details</summary>

- **Fast & priority tiers:** Codex and Claude fast/priority/ultrafast requests use their recorded speed tier when priced; unrecognized premium tiers display as unpriced (`—`).
- **Subagents & reviewers:** Agent spend is included once. The known account-scoped Codex guardian auto-reviewer is excluded. Other reviewers remain eligible for pricing.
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
