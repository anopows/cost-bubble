# Cost Bubble

Cost Bubble shows the estimated cost of your chat and how much of the model’s context window you’ve used. It floats beside the sidebar in **Codex**, **Claude Code** and **Antigravity**, updating as you switch chats.

![Cost Bubble beside the sidebar in a sample Codex window. The active chat is “Speed up checkout”.](docs/codex.png)

In this staged example, the checkout chat accounts for **$10.67** of the **$72.77** total across all Codex chats today. It uses **166k** of the **258k** tokens the model can hold at once.

<details>
<summary>What you’ll see when you hover over the bubble</summary>

![Expanded Cost Bubble in the same sample chat, showing the cost of new input, cached input, output and agents.](docs/codex-breakdown.png)

The colored bar shows how much went to new input, reused input, output and other agents. In this chat, the model reused **96%** of today’s input tokens. The **$2.39** estimate for cache misses is already included in the chat total.

</details>

## Install

The screenshots show the [2.0 preview](docs/release-2.0.md). The downloads below install the latest stable version. To try the preview, [build it from this branch](v1/README.md).

| Platform | Download | First steps |
| --- | --- | --- |
| macOS 14 or later | [Mac app](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-macOS.zip) · Intel and Apple silicon | Unzip and open Cost Bubble. Allow access in **System Settings → Privacy & Security → Accessibility** so it can follow the active window. |
| Windows 10 or 11 | [x64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-x64-setup.exe) · [ARM64](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Windows-arm64-setup.exe) | Run the installer, then open Cost Bubble from Start. |
| Linux | [x86_64 AppImage](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-x86_64.AppImage) · [ARM64 AppImage](https://github.com/anopows/cost-bubble/releases/latest/download/Cost-Bubble-Linux-aarch64.AppImage) · [Debian packages](https://github.com/anopows/cost-bubble/releases/latest) | Make the AppImage executable and launch it, or install the `.deb`. X11 supports the floating bubble. On Wayland, check the system tray for totals. |

<details>
<summary>Install from the command line</summary>

**macOS or Linux**

```sh
curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
```

On macOS you can also run `npx cost-bubble@latest install`.

**Windows PowerShell**

```powershell
irm https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.ps1 | iex
```

</details>

## Using the bubble

Open a chat in a supported desktop app. The bubble appears next to the sidebar. Drag it to move it, or hover and use **−** and **+** to change its size.

- **Keep the breakdown open.** Click the bubble to pin it. Click outside or select **×** to close it.
- **Find expensive requests.** Select **Top driver** to see which requests cost the most today. Select **Agents** to see work delegated to other agents.
- **Compare chats.** Click the daily total in the breakdown. Select a chat’s cost to inspect it or its title to switch to it.
- **Look back further.** Open **Thread details** for recent costs and the total since the chat began. Daily totals reset at local midnight.

## How costs are estimated

Cost Bubble estimates what your usage would cost at published API rates. Your subscription or invoice may differ. It reads local usage records and downloads model prices from [LiteLLM](https://github.com/BerriAI/litellm). Cost Bubble keeps your chat data on your device.

<details>
<summary>What do the cache warnings mean?</summary>

Models can reuse earlier parts of a conversation at a lower price. **Low cache reuse** means the latest large request reused less than 60% of its input. This can happen when you add a lot of new text.

**Cache idle** appears after a pause of at least 30 minutes. Open the breakdown to see how much extra it could cost to process the previously cached text again. Local logs can’t tell you exactly when the cache expires.

</details>

<details>
<summary>Why do I see a dash or a ≥ sign?</summary>

A **—** means the app is missing a value, such as the model’s context limit or the price for a particular speed setting. **≥** means some requests could be priced and others couldn’t. The amount shown is the known subtotal.

Paid agents count toward the chat total. Cost Bubble excludes the known free Codex automatic reviewer. [More about pricing and cache estimates](docs/release-2.0.md)

</details>

<details>
<summary>Custom folders, updates and removal</summary>

Cost Bubble respects `CODEX_HOME` and `CLAUDE_CONFIG_DIR`. To update, download the latest version or repeat the install command.

- **Windows** — Remove Cost Bubble in **Settings → Apps → Installed apps**.
- **Linux** — Run `sudo apt remove cost-bubble` for a Debian package. For a standalone AppImage, remove the downloaded file. The command-line installer uses `~/.local/bin/cost-bubble` and `~/.local/share/applications/cost-bubble.desktop`.
- **macOS** — Quit Cost Bubble and remove the app. If you used the installer, first run `launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"` and remove `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`. The installer puts the app in `~/Applications`. Its optional cache lives in `~/Library/Caches/io.github.anopows.cost-bubble/`.

</details>

## Development

[Build and test](v1/README.md) · [Sign a macOS release](docs/signed-releases.md) · [MIT license](LICENSE)
