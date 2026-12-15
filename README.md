# Cost Bubble

See how much your AI chat is costing, how full your context is, and whether prompt caching is working in **Codex**, **Claude Code**, and **Antigravity**. Runs locally on macOS, Windows, and Linux.

[Install](#install) · [Warnings](#warnings) · [Hover breakdown](#hover-breakdown) · [How estimates work](#how-estimates-work)

<p><img src="docs/readme/codex.webp" width="800" alt="A Codex chat window with Cost Bubble docked above the composer. Callouts point to This chat ($6.40), Codex today ($28.90 today), Context window (142k / 258k, 55%), and Cache hit rate (Cache 96%)."></p>

Cost Bubble follows your active chat. Hover for a breakdown or click a number for details. The screenshots show the macOS layout with sample data. Windows and Linux X11 use a floating two-line layout.

## Warnings

Look for an amber ring, cache percentage, or moon before sending your next prompt.

### Context nearly full

<p><img src="docs/readme/warning-context.webp" width="640" alt="Cost Bubble docked above the Codex composer showing an amber context ring and 238k / 258k (92%) with a callout: 90%+ context used."></p>

The ring turns amber at **90%**. Click it to see how many tokens are left.

### Low cache reuse

<p><img src="docs/readme/warning-low-cache.webp" width="640" alt="Cost Bubble docked above the Codex composer showing Cache 19% in amber with a callout: Under 60% cache hit."></p>

The cache percentage turns amber when the latest main request has at least **50,000 input tokens** and reuses less than **60%** of them. A large new file can explain a sudden drop.

### Cache idle

<p><img src="docs/readme/warning-cache-idle.webp" width="640" alt="Cost Bubble docked above the Codex composer showing an amber crescent moon and Cache idle with a callout: 30+ min idle, cache may be cold."></p>

The moon appears after **30 minutes** of inactivity if losing the cached input could cost at least **$0.01** extra. Click it to see the estimate. Idle time alone can’t confirm expiry.

## Hover breakdown

Hover over the bubble to see where the money went without leaving your chat. Click to keep it open.

### Spend split and overview

<p><img src="docs/readme/breakdown-overview.webp" width="800" alt="Expanded Cost Bubble above the Codex composer showing $6.40 of $28.90 today split into Uncached $2.24, Cached $1.96, Output $1.85, and Agents $0.35, with 95% today and 96% latest cache hits, $2.13 cache-miss cost, and Top driver Long output 12k Fast ($1.04)."></p>

The bar breaks today’s chat cost into **Uncached** input, **Cached** input, **Output**, and **Agents** (subagent work). Click **Agents** to inspect each helper, the daily total to compare chats, or **Thread details ›** for recent requests and lifetime spend.

### Low cache reuse and cache-miss cost

<p><img src="docs/readme/breakdown-low-cache.webp" width="800" alt="Expanded Cost Bubble after a $2.14 cache miss, raising the chat total to $8.54. Uncached grew to $4.16, an amber Low cache reuse box shows 91% today vs 19% latest with $3.95 cache-miss cost, and Top driver shows Cache miss 120k fresh Fast ($2.14)."></p>

The latest request reused **19%** of its input, even though today’s hit rate is **91%**. **Cache-miss cost** estimates how much extra uncached input cost compared with cache reads, and is already part of your total.

### Top drivers

<p><img src="docs/readme/breakdown-top-drivers.webp" width="800" alt="Expanded Top driver list inside Cost Bubble showing three requests: 15:18 Cache miss 120k fresh Fast ($2.14), 14:42 Long output 12k Fast ($1.04), and 14:11 Fresh input 44k Fast ($0.78)."></p>

Click **Top driver** to see today’s most expensive requests in this chat, along with what drove each one (**Cache miss**, **Long output**, or **Fresh input**) and its total cost. On macOS, use **Back to overview** or press **Esc** to return.

## Install

Use Node.js 18+ for the npm installer. **Versions through 3.1.1 support macOS only via npm.** Windows and Linux support starts with the next npm release. For earlier versions, use the downloads or shell installers below.

```sh
npx cost-bubble@latest install
```

The npm installer checks the download against the SHA-256 packaged for that version. On macOS it installs the signed app and enables launch at login. Windows uses the per-user installer. Linux uses a Debian package where `apt-get` is available (may prompt for sudo) and a per-user AppImage elsewhere. To choose the AppImage explicitly, run `npx cost-bubble@latest install --appimage`.

| Platform | Download | Setup |
| --- | --- | --- |
| **macOS 14+** | [Universal app (.zip)](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip) | Unzip, open **Cost Bubble**, and enable it in **System Settings → Privacy & Security → Accessibility**. |
| **Windows 10 / 11** | [x64 installer](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe) · [ARM64 installer](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe) | Run the installer and open **Cost Bubble** from Start. |
| **Linux** | [x86_64 AppImage](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage) · [ARM64 AppImage](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage) · [Debian (.deb)](https://github.com/anopows/cost-bubble/releases/latest) | Make the AppImage executable and run it or install the `.deb`. X11 shows the floating bubble. Wayland shows totals in a compatible tray. |

<details>
<summary>Shell installers (macOS, Linux, and Windows PowerShell)</summary>

**macOS or Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
```

</details>

## How estimates work

Cost Bubble reads your local chat logs and estimates costs using public USD API prices from [LiteLLM](https://github.com/BerriAI/litellm) (with a built-in offline copy). Your chats stay on your machine. Subscription plans and actual bills may differ from API estimates.

- **Daily totals** include usage recorded for the active app since local midnight, including CLI sessions in the same logs.
- **Subagents** count once under the parent chat. The free Codex automatic reviewer is excluded.
- **≥** marks a partial total when a model price is missing. A dash means a value is unavailable.

<details>
<summary>Controls, custom log paths, updates, and uninstall</summary>

- **Move and resize** — Drag the bubble to reposition it. Hover and click **−** or **+** to scale it. Click to pin the breakdown open, and click outside or **×** to close it.
- **Custom log directories** — Set `CODEX_HOME` or `CLAUDE_CONFIG_DIR` if your logs live outside the default locations.
- **Updates** — Starting with 3.1.0, Cost Bubble checks GitHub for a stable release at launch and every 24 hours. Check again from the menu bar or system tray. When a new version is available, click the notice in the expanded bubble or tray to see release notes and downloads. On macOS an ↑ also appears beside the daily total. Run your installer again when you’re ready. The check sends no chat content or usage data.
- **Uninstall**
  - **macOS** — Quit Cost Bubble. If installed via CLI, run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and delete `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. Remove the app from `~/Applications` (or `/Applications`). Optional cache lives in `~/Library/Caches/io.github.anopows.cost-bubble/`.
  - **Windows** — Remove **Cost Bubble** in **Settings → Apps → Installed apps**.
  - **Linux** — Run `sudo apt remove cost-bubble` for `.deb`, or delete the AppImage (`~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop` for npm and the shell installer).

</details>

---

[Release notes](docs/release-3.1.1.md) · [Build and test](v1/README.md) · [Release and signing guide](docs/signed-releases.md) · [MIT license](LICENSE)
