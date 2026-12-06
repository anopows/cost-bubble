# Cost Bubble

**Live session cost and context monitoring for Codex, Claude Code, and Antigravity on macOS.**

Cost Bubble sits as a lightweight native floating pill right beside your AI coding app’s sidebar—keeping the open session’s estimated spend, context-window fill, and active background chats visible at a glance without breaking your flow.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble follows sample Codex chats, expands to show today’s sessions, and reveals the context window split, hourly burn chart, cost drivers, and clickable subagents on hover" width="840" />
</p>

## What It Shows

- **Live session pulse** — Automatically follows your open chat (`▸`) in **Codex**, **Claude Code**, or **Antigravity Desktop**, plus up to two other chats ranked by recent spend, weighted with a 150-second half-life.
- **Input token gauge** — Four bars show the latest request’s input size. Their color changes at 50k, 100k, 200k and 300k tokens. Hover for a segmented cached/fresh context bar, headroom, and pricing-tier status. Purple dots underneath mark active subagents.
- **Instant cost breakdown** — Hover or click any price for 5-minute, hourly, daily, and lifetime spend, spend mix with cache-hit efficiency and estimated cache-miss overhead, a 1-hour stacked burn chart, top cost drivers with timestamps, and clickable Codex subagents.
- **Recent sessions on hover** — Hover the pill to compare recent chats, see today’s spend, sort by recent activity, daily cost or recency, or click any title to switch chats. Click outside or `×` to dismiss pinned popups.
- **Native & unobtrusive** — Built in Swift/AppKit. Drag or resize per app; stays quietly available on New Chat screens in Codex, Claude Code, and Antigravity while hiding on ordinary non-Code Claude chats.

---

## Install

Requires **macOS 14+**, **Node.js 18+**, and **Python 3.8+**.

```sh
npx cost-bubble@latest install
```

This installs **Cost Bubble.app** and enables its login item for your Mac account. No API keys or external pricing CLIs are required.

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
- **Input token bars:** Mint, cyan, yellow, orange and red mark progressively larger input sizes including cached input. Hover for the exact token count and the context-window share when recorded.
- **Subagents & auto-reviewers:** Up to four purple dots underneath the signal bars indicate ordinary subagents. Automatic reviewers are separated into their own row in the cost breakdown and included in totals when priced.
- **Per-request vs. per-turn rates:** Latest, average, and peak figures measure individual requests in Codex and Antigravity, or turns in Claude Code. If a refresh fails, the pill retains its last successful reading and continues aging spend out of the 5-minute window.
- **Local-only readers:** All three apps share the same Swift UI, while lightweight Python readers normalize each app’s local storage with incremental file-identity caching. Custom `CODEX_HOME` and `CLAUDE_CONFIG_DIR` paths are preserved at install time.

---

## Update & Uninstall

- **Update:** Re-run `npx cost-bubble@latest install`.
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

Building from source requires **Apple Command Line Tools** (`xcode-select --install`).

```sh
# Install from a local checkout
./install.sh

# Build without installing and verify the bundled reader loads
./build.sh "/absolute/path/Cost Bubble.app"
"/absolute/path/Cost Bubble.app/Contents/MacOS/SessionHUD" --check-bundle

# Run session-reader unit tests
PYTHONPATH=Sources/Readers python3 -B -m unittest discover -s Tests/Readers -v
```

If a local rebuild stops recognizing chats while Accessibility is enabled, remove and re-add `~/Applications/Cost Bubble.app` in Accessibility Settings, then restart the helper if needed:

```sh
launchctl kickstart -k "gui/$(id -u)/io.github.anopows.cost-bubble"
```

See [Publishing a signed macOS release](docs/signed-releases.md) for signing, notarization, npm packaging, and upgrade verification.

Released under the [MIT License](LICENSE).
