# Cost Bubble

See estimated spend and context usage while working in **Codex**, **Claude Code**, or **Antigravity**. A compact floating counter stays with you as you switch chats.

**Install with npx** (macOS 14+, Node.js 18+) · [Downloads for macOS, Windows, and Linux](#install)

```sh
npx cost-bubble@latest install
```

On first launch, enable Cost Bubble in **System Settings → Privacy & Security → Accessibility**.

![Cost Bubble above a sample Codex chat about centering a div. The chat cost $10.67 today and uses 166k of 258k tokens.](docs/codex.png)

In this example, **$10.67** of today’s **$72.77** Codex spend comes from this chat, and the meter shows **166k of 258k** tokens in use.

## Install

| Platform | Download | First launch |
| --- | --- | --- |
| macOS 14+ | [Universal app](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip) | Unzip, open the app, and enable Cost Bubble in **System Settings → Privacy & Security → Accessibility**. |
| Windows 10 or 11 | [x64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe) · [ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe) | Run the installer and open Cost Bubble from Start. |
| Linux | [x86_64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage) · [ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage) · [Debian packages](https://github.com/anopows/cost-bubble/releases/latest) | Make the AppImage executable or install the Debian package. X11 displays the bubble, and Wayland shows totals in the tray. |

<details>
<summary>Install with a shell script</summary>

**macOS or Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
```

</details>

## Open a chat

Hover over the bubble to view a breakdown, click to pin it open, and drag it wherever it fits best.

- **Select the daily total** to compare chats in the same app.
- **Select Top driver** to see today’s most expensive requests.
- **Open Thread details** for recent request costs and the total since the chat started.

<details>
<summary>See the breakdown</summary>

<p align="center">
  <img src="docs/codex-breakdown.png" width="472" alt="Cost breakdown for the sample chat. New input $2.52, cached input $4.53, output $3.22, agents $0.40. The cache hit rate was 96% today.">
</p>

The bar divides today’s cost into new input, cached input, output, and work by other agents. The cache-miss estimate is already part of the total.

</details>

## About the numbers

Cost Bubble reads local usage records and downloads public API prices from [LiteLLM](https://github.com/BerriAI/litellm). Your chats stay on your device. Your subscription bill may differ from these estimates.

Daily totals reset at local midnight. The context meter stays with the conversation across days.

<details>
<summary>Cache warnings and missing prices</summary>

**Low cache reuse** shows up when the latest main request had at least 50,000 input tokens and fewer than 60% came from the cache. Fresh input can explain a low rate.

**Cache idle** shows up after 30 minutes of inactivity when losing the cached text could add at least one cent. Cost Bubble estimates that cost, though it cannot confirm whether the cache has expired.

A **—** means a value is unavailable. A **≥** marks a subtotal when some prices are missing. Paid agents count toward the chat total, and Cost Bubble excludes the known free Codex automatic reviewer.

</details>

<details>
<summary>Controls, updates, and uninstalling</summary>

Drag the bubble to move it. Hover and use **−** or **+** to resize it. Click to pin the breakdown, then click outside or choose **×** to close it.

For custom log locations, Cost Bubble reads `CODEX_HOME` and `CLAUDE_CONFIG_DIR`. To update, download the latest release or run your install command again.

**Uninstall**

- **macOS** — Quit Cost Bubble. If you used a command-line installer, run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and delete `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. Remove the app from its install folder (the installer puts it in `~/Applications`). The optional cache is stored in `~/Library/Caches/io.github.anopows.cost-bubble/`.
- **Windows** — Open **Settings → Apps → Installed apps** and uninstall Cost Bubble.
- **Linux** — On Debian, run `sudo apt remove cost-bubble`. For an AppImage, delete the file. The shell installer writes `~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop`.

</details>

---

[Release notes](docs/release-2.0.md) · [Build and test](v1/README.md) · [macOS signing](docs/signed-releases.md) · [MIT license](LICENSE)
