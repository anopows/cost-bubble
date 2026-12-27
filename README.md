# Cost Bubble

See how much your AI chat is costing, how full your context is, and whether prompt caching is working in **Codex**, **Claude Code**, **Antigravity**, and **T3 Code**. Runs locally on macOS, Windows, and Linux.

[Install](#install) · [Warnings](#warnings) · [Cost breakdown](#cost-breakdown) · [How estimates work](#how-estimates-work)

On macOS, the numbers beside your input show **this chat’s estimated API cost over the last 24 hours**, **context tokens** and the **latest cache hit rate**. The blue underline grows as the context fills. Click the numbers to see what made the chat expensive.

**Codex** keeps the numbers in the main input bar, even when Side chat is open.

<p><img src="docs/readme/codex.webp" width="800" alt="Codex input bar showing $6.40, 142k tokens, 55% context usage underlined and 96% cache hits."></p>

**Claude Code** shows the shorter token count between Local and the model selector, just below the input.

<p><img src="docs/readme/claude.webp" width="800" alt="Claude Code footer showing $6.40, 128k tokens, 64% context usage underlined and 96% cache hits."></p>

**Antigravity** shows the full labels inside the input bar, between the model and permission controls.

<p><img src="docs/readme/antigravity.webp" width="800" alt="Antigravity toolbar showing $6.40, 128k tokens, 13% context usage underlined and 96% cache hits."></p>

**T3 Code** shows the numbers in the main chat toolbar, even when a side chat is open.

These examples use sample data and illustrated composers. As space shrinks, labels disappear first and warning icons take priority. If the controls leave no room, Claude Code, Antigravity, and T3 Code fall back to a floating bubble and Codex hides the numbers until space returns. Hover over a floating bubble for details. Windows and Linux X11 use a two-line bubble.

## Warnings

Look for an amber triangle, down arrow, moon, gauge or rising line before sending your next prompt.

### Context nearly full

<p><img src="docs/readme/warning-context.webp" width="360" alt="Usage chip showing an amber triangle and underline at 238k tokens."></p>

At **90%**, the underline turns amber and a triangle appears beside the token count. Click the chip and open **Rereading context** to see how full it is.

### Low cache reuse

<p><img src="docs/readme/warning-low-cache.webp" width="360" alt="Usage chip showing Cache 19% in amber."></p>

A down arrow appears and the cache percentage turns amber when the latest main request has at least **50,000 input tokens** and reuses less than **60%** of them. A large new file can explain a sudden drop. The first recorded main request gets no low-reuse warning.

### Cache idle

<p><img src="docs/readme/warning-cache-idle.webp" width="360" alt="Usage chip showing an amber crescent moon and Idle +$1.36."></p>

The moon appears once the cached input has probably expired and losing it could cost at least **$0.01** extra. The chip shows that extra cost for your next request.

- **Claude Code** records whether it paid for a 5-minute or a 1-hour cache, so the moon follows that exactly.
- **Other models** use what your own history shows. Cost Bubble looks at earlier pauses and finds after how long most of a prompt was billed again. Without at least five similar pauses it waits **30 minutes**.

### Subscription running out

<p><img src="docs/readme/warning-limit.webp" width="360" alt="Usage chip showing 5-hour $6 left in amber."></p>

A gauge with what is left replaces the cache rate when your Codex or Claude Code plan needs attention. It appears once **75%** of a 5-hour or weekly window is used, or from **50%** when your average pace would use up the window before it resets. The breakdown and the menu always list what is left of each window. The menu bar adds it too, such as **$63 · $18 left**, while that app has reported usage within the last five hours. [How the dollar amount is estimated](#left-to-spend).

Readings update while each app runs. Antigravity limits are off until you turn them on in the menu, which asks first. A T3 Code chat shows every limit of each provider it has used.

### High burn rate

<p><img src="docs/readme/warning-burn.webp" width="360" alt="Usage chip showing $18 per hour in amber."></p>

A rising line with an hourly rate appears when the last **15 minutes** cost at least **$5** and **three times** your typical active quarter hour of the last day. Without enough history the threshold is $10.

## Cost breakdown

Click the inline chip or hover over the floating bubble to see where the money went without leaving your chat.

On macOS, a new chat shows the last 24 hours for the active provider. While the first request is waiting for usage data, a short line replaces the empty figures.

<p><img src="docs/readme/panel-chat.webp" width="420" alt="Breakdown of a $6.40 chat by hour. Cache misses are 33 percent, followed by rereading context, output, new input and agents."></p>

- **One list explains the cost and labels the chart.** Click a row to open its breakdown in place and light up its part of the chart. Click again to close it.
- **Cache misses** lead the list in a warm color when there are any. They count only tokens that were cached before and had to be sent again, and only the extra paid over reading them from cache. New files and messages are not misses. Open the row for each miss, its cause and how long the cache lasts.
<p><img src="docs/readme/panel-misses.webp" width="420" alt="Cache misses opened in place, listing three misses with their causes and a chart of cache hits by request."></p>

- **Rereading context** shows how the context grew and when it was compacted. **Output**, **New input** and **Agents** list the largest requests or runs. In Codex, click a run to open its thread.
- **Click an hour** to see only that hour.
- **Model** groups the same chart and list by model.

Press **Esc** to go back.

### Menu bar

<p><img src="docs/readme/menu.webp" width="324" alt="Menu bar popover showing $53.55 today, totals for four apps, and what is left to spend: $188 of a work budget, $410 for Claude Code, $680 for Codex and 80% for Antigravity."></p>

Spending and app budgets are grouped by **Codex**, **Claude Code**, **Antigravity** and **T3 Code**. Subscription limits show the provider behind the app, such as **Gemini** for Antigravity.

On macOS, the menu bar shows what you spent today. A day starts at 03:00, so late work stays together. Click it for every app, their limits and Settings, and switch between **Today**, **7d**, **Week**, **Month** and **All**. Point at a bar to see its cost. Click a chat to open it in its app.

A limit you have not used for 30 minutes turns gray and no longer shows a warning in the menu bar.

### Left to spend

**Left to spend** shows what remains of each budget and subscription, and how much a day that allows until the reset. Click a row to see each window and where the amount comes from.

A budget is exact. Subscriptions only report a percentage, so Cost Bubble estimates their dollars. It compares your recorded usage at API prices with the percentage it took, and rounds the result. Until about 5% of a window has been used, and again after you change plans, the row shows a percentage. If you also use the subscription on another computer or on the web, the estimate is too low.

### Track a ChatGPT session on macOS

Choose **Track ChatGPT session → Start** in the menu bar before chatting. Choose **Finish** afterwards to see the percentage points used in each window. **Clear** discards the readings. The meter needs a signed-in desktop CLI bundled with ChatGPT or Codex in `/Applications`.

This measures the change in the [shared ChatGPT and Codex allowance](https://help.openai.com/en/articles/20001625-understanding-chatgpt-and-codex-shared-usage-limits) across all chats and devices. When Codex runs at the same time, Cost Bubble uses its local calls and the allowance value learned before Start to estimate how much to subtract. It shows the account change alongside the split. The ChatGPT estimate includes other devices and cloud work. The split can be unavailable if local prices or history are missing. Instant text replies are exempt, and small changes can round to zero. A reset can prevent comparison. Session readings stay in memory and do not add costs to local totals.

The CLI asks OpenAI for account limits when you start, refresh, reopen the menu or finish, and once a minute while the menu stays open during tracking. No chat content or conversation IDs are needed for these checks.

### Budgets

If you use an API key or a gateway such as LiteLLM, open **Settings** in the menu bar and set a monthly budget for that app. It turns amber at 75%, without guessing when it will run out. It counts this Mac’s usage in the calendar month at API prices, so other machines are not included. Limits that Codex or Claude Code report themselves appear without any setup. Budgets are available on macOS.

Cost Bubble also finds custom providers in your Codex and Claude Code settings. Each gateway can have its own budget across every app that uses it. Everything counts at API prices until you say otherwise. Under **Billing & budgets** you can rename one, mark it as **Quota** or **Free** to leave it out of dollar totals, or choose **Same as** when two entries share one budget, for example when one app uses a local proxy and another connects directly. If a gateway names models like `team/model`, you can bill each such group apart.

### GitHub Copilot

If a Copilot editor plugin has signed in on this computer, you can turn on **GitHub Copilot limits** in Settings. It is off by default. Cost Bubble then sends that sign-in to GitHub every five minutes, and to nobody else, to read your monthly allowance.

## Install

With Node.js 18+, use the same command on macOS, Windows and Linux. Windows and Linux support starts with Cost Bubble 3.1.2.

```sh
npx cost-bubble@latest install
```

The npm installer checks the download against the SHA-256 packaged for that version. On macOS it installs the signed app and enables launch at login. Windows uses the per-user installer. Linux uses a Debian package where `apt-get` is available (may prompt for sudo) and a per-user AppImage elsewhere. To choose the AppImage explicitly, run `npx cost-bubble@latest install --appimage`.

| Platform | Download | Setup |
| --- | --- | --- |
| **macOS 14+** | [Universal app (.zip)](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip) | Unzip and open **Cost Bubble**. Choose menu bar only or allow Accessibility for the in-chat display. |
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

### Update the Mac app with your global npm packages

To opt in, run these commands once with the npm prefix you normally update.

```sh
npm install -g cost-bubble@latest
cost-bubble install --follow-npm
```

After that, run **`npm update -g`** as usual. The login app checks the local package once a minute and on startup. When the package has a newer stable version, the app downloads that exact release, checks the npm and GitHub checksums and Apple signature, then restarts. The previous app stays in a backup beside it. If the download fails, the app retries after an hour. You can still update from the menu.

This works with npm install scripts disabled. If you switch npm prefixes, repeat setup. To stop following npm, run `cost-bubble install` without the flag or remove the global package with `npm uninstall -g cost-bubble`. Removing the package leaves the app installed. Windows and Linux still use the install command above.

## How estimates work

Cost Bubble reads your local chat logs and estimates costs using public USD API prices from [LiteLLM](https://github.com/BerriAI/litellm) (with a built-in offline copy). Your chats stay on your machine. Subscription plans and actual bills may differ from API estimates.

- **Totals** beside a chat cover the last 24 hours, so work past midnight stays together and old calls drop out hour by hour. They include usage recorded for the active app, including CLI sessions in the same logs. Calls made through T3 Code count toward T3 Code alone, even when a subagent uses a different provider.
- **Subagents** count once under the parent chat. The free Codex automatic reviewer is excluded. 
- **≥** marks a partial total when a model price or usage record is missing. A dash means a value is unavailable.

<details>
<summary>Controls, custom log paths, updates, and uninstall</summary>

- **Move and resize** — Drag the bubble to reposition it. Use **⋯ → Size** to change the zoom. Click outside or select **×** to close it.
- **Custom log directories** — Set `CODEX_HOME`, `CLAUDE_CONFIG_DIR`, or `T3CODE_HOME` if your logs live outside the default locations.
- **Updates** — Versions 3.1.0 through 3.3.0 check GitHub at launch and daily. Run the installer again to upgrade from those versions. Version 4 checks at launch and hourly, and you can still check manually. Checks send no chat content or usage data.
  - **macOS 4.0 and later** — When an update is available, choose **Update & restart** in the menu bar. Cost Bubble verifies the download and signature, then replaces the app in its current folder. That folder must be writable. The previous app stays in a hidden `.cost-bubble-backup-*` folder beside the app. The **View** link inside the bubble opens release notes.
  - **Windows and Linux** — Use the tray link to open the release page and download the installer.
- **Uninstall**
  - **macOS** — Quit Cost Bubble. If installed via CLI, run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and delete `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. Remove the app from `~/Applications` (or `/Applications`). Optional cache lives in `~/Library/Caches/io.github.anopows.cost-bubble/`.
  - **Windows** — Remove **Cost Bubble** in **Settings → Apps → Installed apps**.
  - **Linux** — Run `sudo apt remove cost-bubble` for `.deb`, or delete the AppImage (`~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop` for npm and the shell installer).

</details>

---

[Release notes](docs/release-4.7.0.md) · [Build and test](v1/README.md) · [Release and signing guide](docs/signed-releases.md) · [MIT license](LICENSE)
