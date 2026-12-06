# Cost Bubble

**Live session cost and context monitoring for Codex, Claude Code, and Antigravity on macOS, Windows and Linux.**

Cost Bubble sits as a lightweight native floating pill right beside your AI coding app’s sidebar—keeping the open session’s estimated spend, context-window fill, and active background chats visible at a glance without breaking your flow.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble follows sample Codex chats, expands to show today’s sessions, and reveals the context window split, hourly burn chart, cost drivers, and clickable subagents on hover" width="840" />
</p>

## What It Shows

- **Live session pulse** — Automatically follows your open chat (`▸`) in **Codex**, **Claude Code**, or **Antigravity Desktop**, plus up to two other chats ranked by recent spend, weighted with a 150-second half-life.
- **Input token gauge** — Four bars show the latest request’s input size. Their color changes at 50k, 100k, 200k and 300k tokens. Hover for a segmented cached/fresh context bar, headroom, and pricing-tier status. Purple dots underneath mark active subagents.
- **Instant cost breakdown** — Hover or click any price for 5-minute, hourly, daily, and lifetime spend, spend mix with cache-hit efficiency and estimated cache-miss overhead, a 1-hour stacked burn chart, top cost drivers with timestamps, and clickable Codex subagents.
- **Recent sessions on hover** — Hover the pill to compare recent chats, see today’s spend, sort by recent activity, daily cost or recency, or click any title to switch chats. Click outside or `×` to dismiss pinned popups.
- **Native & unobtrusive** — Built with native desktop integration. Drag or resize per app; stays quietly available on New Chat screens in Codex, Claude Code, and Antigravity while hiding on ordinary non-Code Claude chats.

---

## Install

Choose the download for your computer from the [latest release](https://github.com/anopows/cost-bubble/releases/latest).

| Platform | Install |
| --- | --- |
| macOS 14 or later, Intel or Apple Silicon | Open **Cost-Bubble-macOS.zip**, move **Cost Bubble.app** into Applications, then open it. The universal app is signed and notarized. |
| Windows 10/11, x64 or ARM64 | Run the **-setup.exe** for your system type. It installs for your Windows user. The installer is unsigned, so SmartScreen may ask you to confirm the publisher. |
| Ubuntu 24.04, amd64 or arm64 | Download the matching **.deb**. From its folder run `sudo apt install ./cost-bubble_1.0.0_amd64.deb` (use `arm64` on ARM). Open **Cost Bubble** from the applications menu. |
| Other compatible Linux distributions | Download the matching **.AppImage**, make it executable in file properties, then open it. |

On macOS, `npx cost-bubble@latest install` also installs the app and enables it at login. Use that command to upgrade an existing npm installation. On Linux, the floating HUD uses X11. Wayland desktops with AppIndicator support show spend in the tray.

### Enable Accessibility

Cost Bubble uses macOS Accessibility to detect the active chat, align beside the sidebar, and jump to a chat when clicked.

1. Click the gauge icon in the macOS menu bar and choose **Open Accessibility Settings…** (or open **System Settings → Privacy & Security → Accessibility**).
2. Turn on **Cost Bubble**. If it isn’t listed, click **+**, press **⌘⇧G**, enter `~/Applications/Cost Bubble.app`, and click **Open**.
3. Open an existing chat in **Codex**, the **Code** section of **Claude Desktop**, or **Antigravity Desktop** to see the pill appear beside the sidebar.

---

## Using the Pill

| Action | What happens |
| --- | --- |
| **Hover the pill** | Expands to show the current chat (`▸`) plus other chats active today (from your 12 most recent). |
| **Hover the signal bars** | Shows the latest request’s cached/fresh context split, headroom, and pricing tier. **Click** to pin it open (click outside or `×` to close). |
| **Hover a price** | Opens the full cost breakdown: 5-min / 1-hr / today / lifetime spend, spend mix & cache-miss overhead, 1-hour stacked burn chart, top cost drivers, and clickable Codex subagents. **Click** to pin it open. |
| **Click a chat title** | Switches directly to that chat in the active desktop app. *(Antigravity leaves its picker open if multiple titles match.)* |
| **Read the header total** | Shows today’s combined spend across this app’s chats. Lifetime estimates appear in each chat’s price breakdown. |
| **Click `⇅`** | Cycles row order between **Decay**, **Cost**, and **Recent**. |
| **Drag the left edge, pinch, or `−` / `+`** | Moves or resizes the pill—each desktop app remembers its own position. Use **`≡`** for pin, auto-fit, 12-chat history, and reset options. |

---

## How Estimates Work

- **Direct local pricing:** Reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog (refreshed daily to a local cache, with a bundled offline fallback). A **`—`** means pricing is unavailable; sessions with incomplete pricing show the sum of their priced requests. Estimates may differ from subscription invoices or API bills.
- **Fast requests:** Codex uses the recorded response tier when available and falls back to the chat’s recorded speed. Fast, priority and Ultrafast estimates include the applicable cache and long-context rates. Claude uses the speed recorded on each response. A recognized premium tier without a known price is shown as unpriced. Antigravity estimates use the recorded model and tokens; its workflow mode alone does not establish a billing tier.
- **Input token bars:** Mint, cyan, yellow, orange and red mark progressively larger input sizes including cached input. Hover for the exact token count and the context-window share when recorded.
- **Subagents & auto-reviewers:** Up to four purple dots underneath the signal bars indicate ordinary subagents. Automatic reviewers are separated into their own row in the cost breakdown and included in totals when priced.
- **Per-request vs. per-turn rates:** Latest, average, and peak figures measure individual requests in Codex and Antigravity, or turns in Claude Code. If a refresh fails, the pill retains its last successful reading and continues aging spend out of the 5-minute window.
- **Local-only readers:** The Rust readers normalize each app’s local storage and cache parsed usage. Custom `CODEX_HOME` and `CLAUDE_CONFIG_DIR` paths are preserved at install time.

---

## Update & Uninstall

- **Windows and Linux:** Install the latest matching package to update. Use Installed Apps on Windows, your package manager for the Debian package, or remove the downloaded AppImage.
- **macOS update with npm:** Re-run `npx cost-bubble@latest install`.
- **Quit temporarily:** Click the menu bar gauge icon and choose **Quit Cost Bubble**.
- **Uninstall:** Unload the login agent, move the items below to the Trash, and optionally remove **Cost Bubble** from Accessibility Settings.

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
