# Cost Bubble

See how much your AI chat is costing, how full your context is, and whether prompt caching is working in **Codex**, **Claude Code**, and **Antigravity**. Runs locally on macOS, Windows, and Linux.

[Install](#install) · [Warnings](#warnings) · [Cost breakdown](#cost-breakdown) · [How estimates work](#how-estimates-work)

On macOS, the numbers beside your input show **today’s estimated API cost for this chat**, **context tokens** and the **latest cache hit rate**. The blue underline grows as the context fills. Click the numbers to see the limit, percentage used and cost breakdown.

**Codex** keeps the numbers in the main input bar, even when Side chat is open.

<p><img src="docs/readme/codex.webp" width="800" alt="Codex input bar showing $6.40, 142k tokens, 55% context usage underlined and 96% cache hits."></p>

**Claude Code** shows the shorter token count between Local and the model selector, just below the input.

<p><img src="docs/readme/claude.webp" width="800" alt="Claude Code footer showing $6.40, 128k tokens, 64% context usage underlined and 96% cache hits."></p>

**Antigravity** shows the full labels inside the input bar, between the model and permission controls.

<p><img src="docs/readme/antigravity.webp" width="800" alt="Antigravity toolbar showing $6.40, 128k tokens, 13% context usage underlined and 96% cache hits."></p>

These examples use sample data and illustrated composers. As space shrinks, labels disappear first and warning icons take priority. If the controls leave no room, Claude Code and Antigravity fall back to a floating bubble and Codex hides the numbers until space returns. Hover over a floating bubble for details. Windows and Linux X11 use a two-line bubble.

## Warnings

Look for an amber triangle, down arrow or moon before sending your next prompt.

### Context nearly full

<p><img src="docs/readme/warning-context.webp" width="360" alt="Usage chip showing an amber triangle and underline at 238k tokens."></p>

At **90%**, the underline turns amber and a triangle appears beside the token count. Both turn red when you reach the limit. Click the chip and choose **Context** to see how many tokens are left.

### Low cache reuse

<p><img src="docs/readme/warning-low-cache.webp" width="360" alt="Usage chip showing Cache 19% in amber."></p>

A down arrow appears and the cache percentage turns amber when the latest main request has at least **50,000 input tokens** and reuses less than **60%** of them. A large new file can explain a sudden drop. In the development build the first recorded main request has no previous comparison and gets no low-reuse warning.

### Cache idle

<p><img src="docs/readme/warning-cache-idle.webp" width="360" alt="Usage chip showing an amber crescent moon and the last cache hit rate of 96%."></p>

The moon appears after **30 minutes** of inactivity if losing the cached input could cost at least **$0.01** extra. Open the breakdown to see the estimate. The percentage is the last measured hit rate. Idle time alone can’t confirm expiry.

## Cost breakdown

Click the inline chip or hover over the floating bubble to see where the money went without leaving your chat.

In the development build, the macOS toolbar shows today’s provider total in a new chat. When the first request is waiting for usage data, a short line replaces the empty figures. Open the readout to compare cache miss cost with this chat’s spend today. The smaller all-time figure spans the entire chat. The full miss estimate appears only while the cache is idle. Select **Cost by model** to inspect each model’s input, cache reads and output, including agent calls.

### Spend split and overview (3.3.0)

<p><img src="docs/readme/breakdown-overview.webp" width="490" alt="Cost Bubble breakdown showing $6.40 of $28.90 today split into Uncached $2.24, Cached $1.96, Output $1.85, and Agents $0.35, with 95% today and 96% latest cache hits, $2.13 cache-miss cost, and Top driver Long output 12k Fast ($1.04)."></p>

The bar breaks today’s chat cost into **Uncached** input, **Cached** input, **Output**, and **Agents** (subagent work). Click **Agents** to inspect each helper, the daily total to compare chats, or **Thread details ›** for recent requests and lifetime spend.

### Low cache reuse and cache-miss cost

<p><img src="docs/readme/breakdown-low-cache.webp" width="490" alt="Expanded Cost Bubble after a $2.14 cache miss, raising the chat total to $8.54. Uncached grew to $4.16, an amber Low cache reuse box shows 91% today vs 19% latest with $3.95 cache-miss cost, and Top driver shows Cache miss 120k fresh Fast ($2.14)."></p>

The latest request reused **19%** of its input, even though today’s hit rate is **91%**. **Cache-miss cost** estimates how much extra uncached input cost compared with cache reads, and is already part of your total.

### Top drivers

<p><img src="docs/readme/breakdown-top-drivers.webp" width="490" alt="Expanded Top driver list inside Cost Bubble showing three requests: 15:18 Cache miss 120k fresh Fast ($2.14), 14:42 Long output 12k Fast ($1.04), and 14:11 Fresh input 44k Fast ($0.78)."></p>

Click **Top driver** to see today’s most expensive requests in this chat, along with what drove each one (**Cache miss**, **Long output**, or **Fresh input**) and its total cost. On macOS, use **Back to overview** or press **Esc** to return.

## Install

With Node.js 18+, use the same command on macOS, Windows and Linux. Windows and Linux support starts with Cost Bubble 3.1.2.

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
- **Subagents** count once under the parent chat. The free Codex automatic reviewer is excluded. The development build adds **Today** and **All time** to the Agents view so the main chat, helpers and total cover the same period.
- **≥** marks a partial total when a model price is missing. A dash means a value is unavailable.

<details>
<summary>Controls, custom log paths, updates, and uninstall</summary>

- **Move and resize** — Drag the bubble to reposition it. In the breakdown, click **−** or **+** to change the zoom. Click outside or select **×** to close it.
- **Custom log directories** — Set `CODEX_HOME` or `CLAUDE_CONFIG_DIR` if your logs live outside the default locations.
- **Updates** — Versions 3.1.0 through 3.3.0 check GitHub at launch and daily. Run the installer again to upgrade from those versions. The development build checks at launch and hourly, and you can still check manually. Checks send no chat content or usage data.
  - **macOS development build** — When an update is available, choose **Update & restart** in the menu bar. Cost Bubble verifies the download and signature, then replaces the app in its current folder. That folder must be writable. The previous app stays in a hidden `.cost-bubble-backup-*` folder beside the app. The **View** link inside the bubble opens release notes.
  - **Windows and Linux** — Use the tray link to open the release page and download the installer.
- **Uninstall**
  - **macOS** — Quit Cost Bubble. If installed via CLI, run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and delete `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. Remove the app from `~/Applications` (or `/Applications`). Optional cache lives in `~/Library/Caches/io.github.anopows.cost-bubble/`.
  - **Windows** — Remove **Cost Bubble** in **Settings → Apps → Installed apps**.
  - **Linux** — Run `sudo apt remove cost-bubble` for `.deb`, or delete the AppImage (`~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop` for npm and the shell installer).

</details>

---

[Release notes](docs/release-3.3.0.md) · [Build and test](v1/README.md) · [Release and signing guide](docs/signed-releases.md) · [MIT license](LICENSE)
