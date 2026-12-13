# Cost Bubble

Cost Bubble shows the estimated cost of your chat, how full the context window is, and how much input came from cache. It follows the active chat in **Codex**, **Claude Code**, and **Antigravity**.

[Install for macOS, Windows, or Linux](#install) · [How estimates work](#how-estimates-work)

<p><img src="docs/readme/codex.webp" width="800" alt="A sample Codex chat with Cost Bubble above the message box. Arrows point to the chat cost, today’s Codex total, context usage, and cache hit rate."></p>

This chat accounts for **$8.00** of the **$32.77** estimated for Codex today. It uses **58%** of the model’s context window. On the latest request, **96%** of the input tokens came from cache.

*The screenshots use sample data and preview the new macOS layout. [Version 2.0.0](docs/release-2.0.md) shows the amounts on two lines and displays cache warnings when they apply.*

## What the warnings mean

### Context nearly full

<p><img src="docs/readme/context.webp" width="600" alt="An amber ring shows 92% of the context window in use, or 238k of 258k tokens."></p>

The ring turns amber at **90%**. Select it to see how many tokens are left. Daily costs reset at local midnight, but the conversation keeps its context.

### Low cache reuse

<p><img src="docs/readme/low-reuse.webp" width="600" alt="Cache 22% appears in amber on the right of the bubble."></p>

The cache percentage turns amber when the chat’s latest request has at least **50,000 input tokens** and reuses **less than 60%** of them. A large new file can explain a sudden drop. Hover to compare that request with the rest of the day.

### Cache idle

<p><img src="docs/readme/idle.webp" width="600" alt="A crescent moon and Cache idle replace the cache percentage."></p>

The moon appears after **30 minutes** of inactivity if processing the cached input again could cost at least **$0.01** extra. Select **Cache idle** to see the estimate. Idle time alone can’t tell you whether the cache has expired.

## Explore the breakdown

### Where did the $8.00 go?

Hover over the bubble to open the breakdown. The bar splits today’s cost for this chat into new input and cache writes, cache reads, model output, and work by other agents.

<p><img src="docs/readme/overview.webp" width="600" alt="Hover breakdown showing $3.20 uncached, $2.40 cached, $2.00 output, and $0.40 for agents. The largest request cost $1.00, mostly for output."></p>

Select **Agents** to see each agent’s share. **Thread details** shows recent request costs and the total since the chat began. Select the daily amount to compare chats in the same app.

### Why did the next request cost $1.94?

<p><img src="docs/readme/cache.webp" width="600" alt="The chat total rose to $9.94. Low cache reuse highlights 91% today and 22% latest. Top driver reports a cache miss with 117k fresh tokens."></p>

The chat’s overall hit rate is **91%** today, but the latest request reused only **22%** of its input. That left 117,000 of 150,000 tokens to process at the higher uncached rate.

The **$4.82 cache-miss cost** estimates how much extra this chat’s new input and cache writes cost today compared with cache reads. It’s already included in the **$9.94** total.

### Which requests cost the most?

Select **Top driver** to see up to three of today’s most expensive requests in this chat.

<p><img src="docs/readme/drivers.webp" width="600" alt="Top driver list. A cache miss at 14:22 cost $1.94, a long output at 14:05 cost $1.00, and fresh input at 13:54 cost $0.68."></p>

At 14:05, the biggest expense was generating 11,000 output tokens. At 14:22, it was processing 117,000 fresh input tokens. **Fast** is the speed setting. Each price covers the **entire request**.

## Install

### macOS 14 or later

[Download the universal app](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip), unzip it, and open **Cost Bubble**. Or install it with Node.js 18 or later to start it automatically at login.

```sh
npx cost-bubble@latest install
```

Enable **Cost Bubble** in **System Settings → Privacy & Security → Accessibility** so it can follow the active chat. Open a conversation in a supported desktop app.

### Windows 10 or 11

Run the [x64 installer](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe) or [ARM64 installer](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe), then open **Cost Bubble** from Start.

### Linux

Download the AppImage for [x86_64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage) or [ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage) and make it executable, or install a [Debian package](https://github.com/anopows/cost-bubble/releases/latest). X11 supports the floating bubble. On Wayland, use a compatible system tray to see totals.

<details>
<summary>Shell installers</summary>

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

Cost Bubble reads local usage records and applies public API prices in US dollars. It downloads public rates from [LiteLLM](https://github.com/BerriAI/litellm) and includes a copy for offline use. It doesn’t upload your chats. Your subscription or invoice may differ from these estimates.

- **Today** includes usage recorded for the same app since local midnight, including command-line sessions when they share the same logs.
- **Cache warnings** use the main chat’s latest request. Low reuse takes priority over idle time.
- **Agents** count once in the parent chat. Cost Bubble excludes the known free Codex automatic reviewer.
- **≥** marks a subtotal when some prices are missing. **—** means the value is unavailable.

<details>
<summary>Controls, updates, and removal</summary>

Drag the bubble to move it. Hover and select **−** or **+** to resize it. Click to keep the panel open. Click outside or select **×** to close it.

For custom log locations, set `CODEX_HOME` or `CLAUDE_CONFIG_DIR`. To update, run the installer again or download the latest release.

**Uninstall**

- **macOS** — Quit Cost Bubble. If you used a command-line installer, run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and remove `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. Remove the app from its install folder. The command-line installer uses `~/Applications`. The optional cache lives in `~/Library/Caches/io.github.anopows.cost-bubble/`.
- **Windows** — Open **Settings → Apps → Installed apps** and uninstall Cost Bubble.
- **Linux** — For a Debian package, run `sudo apt remove cost-bubble`. For an AppImage, remove the file. The shell installer’s AppImage and launcher default to `~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop`.

</details>

---

[Release notes](docs/release-2.0.md) · [Build and test](v1/README.md) · [macOS signing](docs/signed-releases.md) · [MIT license](LICENSE)
