# Cost Bubble

**Live session cost and context monitoring for Codex, Claude Code, and Antigravity on macOS, Windows and Linux.**

Cost Bubble sits as a lightweight native floating pill right beside your AI coding app’s sidebar—keeping the open session’s estimated spend, context-window fill, and active background chats visible at a glance without breaking your flow.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble follows sample Codex chats, expands on hover to show today’s sessions, and opens the context window split, hourly burn chart, cost drivers, and clickable subagents on click" width="840" />
</p>

## What It Shows

- **Live session pulse** — Automatically follows your open chat (`▸`) in **Codex**, **Claude Code**, or **Antigravity Desktop**, plus up to two other chats ranked by recent spend, weighted with a 150-second half-life.
- **Input token gauge** — Four bars show the latest request’s input size. Their color changes at 50k, 100k, 200k and 300k tokens. Click the bars for a segmented cached/fresh context bar, headroom, and pricing-tier status. Purple dots underneath mark active subagents.
- **Instant cost breakdown** — Click any price for 5-minute, hourly, daily, and lifetime spend, spend mix with cache-hit efficiency and estimated cache-miss overhead, a 1-hour stacked burn chart, top cost drivers with timestamps, and clickable Codex subagents.
- **Recent sessions on hover** — Hover the pill to compare recent chats, see today’s spend, sort by recent activity, daily cost or recency, or click any title to switch chats. Click outside, press `Esc`, or click `×` to close open popups.
- **Native & unobtrusive** — Built with native desktop integration. Drag or resize per app; stays quietly available on New Chat screens in Codex, Claude Code, and Antigravity while hiding on ordinary non-Code Claude chats.

---

## Install

No API keys or external runtimes required. Every installer below verifies the release SHA-256 checksum automatically.

### macOS (14+, Apple Silicon & Intel)

**One-command install** (downloads the signed, notarized universal app, verifies its Apple Developer ID signature, and enables launch at login):

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

Or install with npm:

```sh
npx cost-bubble@latest install
```

Or download directly: **[Cost-Bubble-macOS.zip](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip)** — unzip, drag **Cost Bubble.app** into **Applications**, and open it.

<details>
<summary><strong>First-time setup: Enable Accessibility on macOS</strong> (required to follow active chats)</summary>

Cost Bubble uses macOS Accessibility to detect the active chat, align beside the sidebar, and jump to a chat when clicked.

1. Click the gauge icon in the macOS menu bar and choose **Open Accessibility Settings…** (or open **System Settings → Privacy & Security → Accessibility**).
2. Turn on **Cost Bubble**. If it isn’t listed, click **+**, press **⌘⇧G**, enter `~/Applications/Cost Bubble.app` (or `/Applications/Cost Bubble.app`), and click **Open**.
3. Open a chat in **Codex**, the **Code** section of **Claude Desktop**, or **Antigravity Desktop** to see the pill appear beside the sidebar.

</details>

### Windows (10/11, x64 & ARM64)

**One-command install** in PowerShell (auto-detects x64 vs ARM64, verifies checksum, installs per-user, and launches):

```powershell
irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
```

Or download the installer directly:
- **Windows x64:** [Cost-Bubble-Windows-x64-setup.exe](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe)
- **Windows ARM64:** [Cost-Bubble-Windows-arm64-setup.exe](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe)

*(The Windows installer is unsigned, so browser downloads may show a SmartScreen confirmation prompt.)*

### Linux (Ubuntu 24.04 & other distros, x86_64 & ARM64)

**One-command install** (auto-detects architecture; installs the `.deb` via `apt` on Debian/Ubuntu, or installs the `.AppImage` to `~/.local/bin/cost-bubble` with a desktop launcher on other distros):

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

*(Pass `--appimage` with `bash -s -- --appimage` to install the AppImage on Debian/Ubuntu.)*

Or download directly:
- **AppImage:** [x86_64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage) · [ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage) *(make executable and run)*
- **Debian / Ubuntu `.deb`:** grab the matching `.deb` from the [latest release](https://github.com/anopows/cost-bubble/releases/latest) and run `sudo apt install ./cost-bubble_*_amd64.deb` (or `arm64`).

*(The floating pill uses X11. Wayland desktops with AppIndicator support show spend in the system tray.)*

---

## Using the Pill

| Action | What happens |
| --- | --- |
| **Hover the pill** | Expands to show the current chat (`▸`) plus other chats active today (from your 12 most recent). |
| **Click the signal bars** | Opens the latest request’s cached/fresh context split, headroom, and pricing tier. Click again, press `Esc`, or click outside / `×` to close. |
| **Click a price** | Opens the full cost breakdown: 5-min / 1-hr / today / lifetime spend, spend mix & cache-miss overhead, 1-hour stacked burn chart, top cost drivers, and clickable Codex subagents. Click again, press `Esc`, or click outside / `×` to close. |
| **Click a chat title** | Switches directly to that chat in the active desktop app. *(Antigravity leaves its picker open if multiple titles match.)* |
| **Read the header total** | Shows today’s combined spend across this app’s chats. Lifetime estimates appear in each chat’s price breakdown. |
| **Click `⇅`** | Cycles row order between **Decay**, **Cost**, and **Recent**. |
| **Drag the left edge, pinch, or `−` / `+`** | Moves or resizes the pill—each desktop app remembers its own position. Use **`≡`** for pin, auto-fit, 12-chat history, and reset options. |

---

## How Estimates Work

- **Direct local pricing:** Reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog (refreshed daily to a local cache, with a bundled offline fallback). A **`—`** means pricing is unavailable; sessions with incomplete pricing show the sum of their priced requests. Estimates may differ from subscription invoices or API bills.
- **Fast requests:** Codex uses the recorded response tier when available and falls back to the chat’s recorded speed. Fast, priority and Ultrafast estimates include the applicable cache and long-context rates. Claude uses the speed recorded on each response. A recognized premium tier without a known price is shown as unpriced. Antigravity estimates use the recorded model and tokens; its workflow mode alone does not establish a billing tier.
- **Input token bars:** Mint, cyan, yellow, orange and red mark progressively larger input sizes including cached input. Click the bars for the exact token count and the context-window share when recorded.
- **Subagents & auto-reviewers:** Up to four purple dots underneath the signal bars indicate ordinary subagents. Automatic reviewers are separated into their own row in the cost breakdown and included in totals when priced.
- **Per-request vs. per-turn rates:** Latest, average, and peak figures measure individual requests in Codex and Antigravity, or turns in Claude Code. If a refresh fails, the pill retains its last successful reading and continues aging spend out of the 5-minute window.
- **Local-only readers:** The Rust readers normalize each app’s local storage and cache parsed usage. Custom `CODEX_HOME` and `CLAUDE_CONFIG_DIR` paths are preserved at install time.

---

## Update & Uninstall

- **Update:** Re-run your platform’s install command above (or `npx cost-bubble@latest install` on macOS).
- **Quit temporarily:** Click the tray / menu bar gauge icon and choose **Quit Cost Bubble**.
- **Uninstall on Windows:** Remove **Cost Bubble** from **Settings → Apps → Installed Apps**.
- **Uninstall on Linux:** Run `sudo apt remove cost-bubble` (for `.deb`), or delete `~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop` (for `.AppImage`).
- **Uninstall on macOS:** Unload the login agent, move the items below to the Trash, and optionally remove **Cost Bubble** from Accessibility Settings.

```sh
launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"
```

- `~/Applications/Cost Bubble.app`
- `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`
- `~/Library/Caches/io.github.anopows.cost-bubble/` *(optional pricing and scan cache)*

---

## Development

See the [cross-platform build and test instructions](v1/README.md) and [macOS signing instructions](docs/signed-releases.md).

Released under the [MIT License](LICENSE).
