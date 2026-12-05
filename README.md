# Cost Bubble

**Live session cost and context monitoring for Codex, Claude Code, and Antigravity on macOS.**

Cost Bubble sits as a lightweight native floating pill right beside your AI coding app’s sidebar—keeping the open session’s estimated spend, context-window fill, and active background chats visible at a glance without breaking your flow.

<p align="center">
  <img src="docs/demo.gif" alt="Cost Bubble following a Codex session switch, expanding on hover, inspecting token context and full cost breakdown, then minimizing on hover away" width="840" />
</p>

## What It Shows

- **Live session pulse** — Automatically follows your open chat (`▸`) in **Codex**, **Claude Code**, or **Antigravity Desktop**, plus up to two other chats with spend in the last 5 minutes.
- **Context-window gauge** — Four cyan signal bars show how much of the model’s context window the latest request used. Purple dots underneath mark active subagents.
- **Instant cost breakdown** — Hover or click any price for last-5-minute, hourly, daily, and lifetime spend, input/output and cache token splits, per-request rates, and subagent / auto-review totals.
- **Recent sessions on hover** — Hover the pill to compare recent chats, switch between today and lifetime totals, sort by recency, cost, or activity, or click any title to switch chats.
- **Native & unobtrusive** — Built in Swift/AppKit. Drag or resize per app; hides automatically on home screens and ordinary non-Code Claude chats.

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
| **Hover the signal bars** | Shows the latest request’s input tokens inline and its share of the model’s context window. **Click** to pin it open. |
| **Hover a price** | Opens the full cost breakdown: 5-min / 1-hr / today / lifetime spend, token & cache splits, per-request rates, and subagent / auto-review totals. **Click** to pin it open. |
| **Click a chat title** | Switches directly to that chat in the active desktop app. *(Antigravity leaves its picker open if multiple titles match.)* |
| **Click the total** | Toggles row prices between **Today** and **Lifetime** estimates for the listed chats. |
| **Click `⇅`** | Cycles row order between **Recent**, **Cost**, and **Activity** (last 5 minutes). |
| **Drag, pinch, or `−` / `+`** | Moves or resizes the pill—each desktop app remembers its own position. Use **`≡`** for pin, auto-fit, 12-chat history, and reset options. |

---

## How Estimates Work

- **Direct local pricing:** Reads your local session logs directly and prices token usage against [LiteLLM](https://github.com/BerriAI/litellm)’s public pricing catalog (refreshed daily to a local cache, with a bundled offline fallback). A **`—`** means pricing is unavailable; a **`≥`** amount reflects the priced portion of a session with incomplete cost data. Estimates may differ from subscription invoices or API bills.
- **Context-window bars:** Measures the latest request’s input tokens (including cached input) against the recorded context window (read from matching local generation records for Antigravity Desktop). Bars stay gray when the provider omits the limit; hover still shows the recorded token count.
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
python3 -B -m unittest -v
```

If a local rebuild stops recognizing chats while Accessibility is enabled, remove and re-add `~/Applications/Cost Bubble.app` in Accessibility Settings, then restart the helper if needed:

```sh
launchctl kickstart -k "gui/$(id -u)/io.github.anopows.cost-bubble"
```

See [Publishing a signed macOS release](docs/signed-releases.md) for signing, notarization, npm packaging, and upgrade verification.

Released under the [MIT License](LICENSE).
