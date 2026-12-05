# Cost Bubble

See the estimated cost of the chat you have open in Codex, Claude Code or Antigravity on macOS. One native floating pill sits beside the active app’s sidebar. The arrow marks the open chat. Up to two other recent chats appear beneath it when they have a positive recorded cost in the last five minutes, largest recent spend first. Each row shows its selected-period estimate. Claude Code uses the current signed-in desktop catalog, which can include chats from different working directories. Hover to see recent chats, or click a title to switch to it.

![Current chat and another chat with recent spend](docs/compact.png)

## Install on macOS 14 or later

With Node.js 22.15 or later and Apple’s Command Line Tools installed, run the [npm installer](https://www.npmjs.com/package/cost-bubble) in Terminal:

```sh
npx cost-bubble@latest install
```

This installs the Cost Bubble app, its CodeBurn pricing reader and its login item for your Mac account. Once it launches, enable **Cost Bubble** under **System Settings → Privacy & Security → Accessibility** and open a supported chat.

Prefer a globally installed command? Run `npm install --global cost-bubble`, then `cost-bubble install`.

You can also install the pinned GitHub release with `npx --allow-git=root github:anopows/cost-bubble#v0.1.3 install`.

If you need the prerequisites, [install Node.js](https://nodejs.org/), then run `xcode-select --install` and let it finish. The published 0.1.3 installer builds and signs the app locally. The forthcoming Developer ID installer downloads a universal app signed and notarized by the publisher. The Command Line Tools also supply the Python interpreter used by the session reader. To install from source, download and extract the [release archive](https://github.com/anopows/cost-bubble/releases), then run `./install.sh --with-codeburn` in the extracted folder.

## Enable Accessibility

1. Click the gauge in the macOS menu bar and choose **Open Accessibility Settings…**. You can also open **System Settings → Privacy & Security → Accessibility**. Some macOS versions label this pane **Device Control and Data Access**.
2. Turn on **Cost Bubble**. If it is missing, click **+**, press **Command–Shift–G**, enter `~/Applications/Cost Bubble.app` and click **Open**. Authenticate if macOS asks.
3. Bring an existing chat to the front in Codex, the Code section of Claude Desktop, or Antigravity Desktop. Look for its title beside the sidebar. Home screens and ordinary Claude chats do not show a session estimate.

Accessibility lets the app identify the focused chat, measure the sidebar and open a chat you click. When moving from a source build to the first Developer ID release, enable the signed app once. Normal updates from the same signing team should retain that grant. If a rebuild stops recognizing chats even though the switch is on, remove its old entry with **−**, then add the installed app again. Restart the helper from Terminal if needed.

```sh
launchctl kickstart -k "gui/$(id -u)/io.github.anopows.cost-bubble"
```

## Use the pill

| Action | What you see |
| --- | --- |
| Hover over the pill | The arrow marks your open chat. The list initially includes other chats active today among the 12 most recent. |
| Click a chat title | Opens the chat in the same desktop app. Antigravity leaves the picker open if several titles match. |
| Hover over the token bars | Shows the latest request’s input tokens, including cached input. Bar fill shows the fraction of the reported context window used by those tokens. For Antigravity Desktop the limit comes from the matching request in the local conversation database. When the provider omits the limit, the bars stay gray and hover still shows the recorded count. |
| Hover over a price | Compares the last five minutes and hour, shows the input/output share, and separates cache reads and writes. The lifetime row compares the latest, average and peak request or turn. Click to keep the breakdown open. |
| Click the total | Switches between today and lifetime. The total covers listed chats with estimates. |
| Drag the pill or use − / + | Moves or resizes it. Each app remembers its own position. |

![Cost expansion showing ordinary subagents and automatic reviews separately](docs/cost-detail.png)

![Example session list with the current chat first and estimates beside each title](docs/preview.png)

## How estimates work

Cost Bubble matches the selected chat to local session metadata and looks up that session’s estimate in [CodeBurn](https://github.com/getagentseal/codeburn). A dash means pricing is unavailable. A ≥ amount is the priced portion of a session with incomplete cost data. When a refresh fails, the HUD keeps its last successful reading and continues to age recent spend out of the five-minute window. Subscription invoices and API bills can differ from the estimate. The cost expansion shows recorded spend in the last five minutes and hour. A session’s average, peak and latest amounts use Claude turns or individual Codex and Antigravity requests. Purple dots represent ordinary subagents (up to four dots). Automatic reviewers appear only in the cost expansion. Their usage contributes to the estimate where the provider prices it. A dash beside a group means some of its pricing is unavailable. The HUD identifies automatic reviewers from recorded roles and models. If a provider omits request-level prices or timestamps, that usage cannot qualify a chat for a recent-spend row.

The Swift app uses the same rows, gestures, sorting and cost expansion across all three apps. Local readers normalize desktop records and transcripts. Codex reviewer metadata is cached by file identity so older compressed rollouts are read only when they change. The installer preserves custom `CODEX_HOME`, `CLAUDE_CONFIG_DIR` and `CODEBURN_CACHE_DIR` paths set in your shell. Desktop updates that change local storage or sidebar navigation can affect detection.

## Update or remove

If you previously used Desktop Session HUD, install Cost Bubble and grant it Accessibility. Once you see the new pill, unload the earlier login agent with `launchctl bootout "gui/$(id -u)/local.costhud.desktop"`. Move the earlier agent plist out of `~/Library/LaunchAgents/` to prevent a second pill at the next login. You can keep the earlier app as a backup. The new app has its own saved positions and zoom setting.

To update, run the new release’s installer. To stop the helper for this login, use its menu bar **Quit** command. To remove it, unload the login agent with the following command, then use Finder’s **Go → Go to Folder…** to locate and move the listed items to the Trash.

```sh
launchctl bootout "gui/$(id -u)/io.github.anopows.cost-bubble"
```

- `~/Applications/Cost Bubble.app`
- `~/Library/LaunchAgents/io.github.anopows.cost-bubble.plist`
- `~/Library/Application Support/Cost Bubble/` (the pricing reader installed by the npm command)

You can also remove the Accessibility entry in System Settings.

## Development

Run `/usr/bin/python3 -B -m unittest -v` for session-reader tests. Use `./build.sh /absolute/path/Cost Bubble.app` to build without installing. Run the resulting app’s `Contents/MacOS/SessionHUD --check-bundle` to verify that its bundled reader loads. See [Publishing a signed macOS release](docs/signed-releases.md) for signing, notarization, npm packaging and upgrade verification. Released under the [MIT License](LICENSE).
