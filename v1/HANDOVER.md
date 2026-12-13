# Cost Bubble 2.0.0

## Local macOS test on main, 13 December 2026

The local Apple silicon build in `~/Applications/Cost Bubble.app` is signed with Developer ID. The public release is unchanged. In active chats D1 shows chat and daily spend, context usage and limit, percentage when known, and cache status. Near the bottom of the window the breakdown opens upward. Other providers and platforms retain their existing placement.

In Codex a drag lasts until the window size, sidebar or composer layout changes. The offset stays in memory by default. **≡ → Remember custom position in Codex** opts into saving a window-relative offset. Turning it off restores automatic placement. **Reset position & width** clears a custom offset. The installed preference is off. The macOS adapter tracks the cached composer bounds every 30 ms while visible, with full checks at about 120 ms or on movement. It allows 350 ms for a detached editor to return before reverting to header placement.

New Codex chats show a compact daily total aligned with the project picker. On narrow layouts or at high HUD zoom it moves above that row. Hover opens the summary upward and to the left. Clicking the total opens the chat list. The previous build and preferences are in `~/Library/Application Support/io.github.anopows.cost-bubble/Backups/20261213-195520-before-new-chat/`. The released app is in the sibling `20261213-193958-before-D1/` folder. Both contain `Cost Bubble.app.previous` and `prefs.json`.

All 22 Rust tests, Chromium and WebKit smoke tests, release build, signature verification and bundled reader checks passed. A live New Chat check measured a 112 × 26 total centered exactly on both picker controls with no overlap. The 336 × 98 hover panel kept its bottom right corner fixed and collapsed correctly. Going back restored the 420 × 36 active strip. Narrow placement was tested in Rust.

Live checks on the secondary display verified temporary drag reset with each side panel, sidebar expansion with the right panel open, and resizing and restoring the window. The strip returned 10 points above the composer and 8 points from its right edge. Measured delay after the composer moved ranged from 15 to 146 ms across sampled panel changes and 21 to 133 ms on resize. The original complete disappearance was not reproduced. The opt-in persistence round trip was tested in Rust. Check the native menu toggle across an app restart before release.

## Published release

[GitHub v2.0.0](https://github.com/anopows/cost-bubble/releases/tag/v2.0.0) and [npm 2.0.0](https://www.npmjs.com/package/cost-bubble/v/2.0.0) are published. The tag and `release/2.0.0` point to `607ce96`. Continue development on `main`. The shared Rust, Tauri and TypeScript app is in `v1/`. Start with [the build instructions](README.md) and [release notes](../docs/release-2.0.md).

[Native CI](https://github.com/anopows/cost-bubble/actions/runs/48892298463) and the [macOS build](https://github.com/anopows/cost-bubble/actions/runs/48892298462) passed at the tag commit. All seven public downloads matched their SHA-256 checksums. The npm tarball matched the tested package byte for byte. Both the packed installer and `npx cost-bubble@latest install` launched the notarized universal app and enabled it at login. Gatekeeper, the stapled ticket and the bundled reader checks passed.

The live macOS check confirmed the compact display, opening the breakdown by click and collapsing it. It did not measure native hover flicker. For the next patch, check the spend bar below $1 in `src/pill.ts`. At $0.18 the segments filled only part of the bar because the flex factors use raw dollar values. Normalize the proportions and cover zero spend.

Neon High and Opus 5.5 High reviewed the candidate. Follow-up changes cover screen bounds, wider totals, unknown context limits, daily driver selection, midnight rollover, cache rewrite pricing and guardian detection across resumed sessions.

Hover now keeps the compact header mounted while the webview measures the breakdown at its requested width. The native window waits for that height before resizing. The offline smoke test passed in Chromium and WebKit. It compares the compact frame pixel for pixel before and during measurement, including wide totals and cache warnings. Check the native transition on a desktop too, since the browser test cannot observe OS window compositing. The cache details explain how the estimate contributes to today’s total.

All 17 local Rust tests passed at release. The Quick start README highlights the macOS npm installer (macOS 14+, Node.js 18+) and links to all platform downloads. It uses 4× captures of the compiled 2.0 interface with synthetic usage. The “Center a div” example places the bubble after the title in a staged Codex window. The expanded view is a separate close-up. Windows and X11 smoke tests use synthetic provider windows. Wayland checks the tray. Check real signed-in chat selection separately when available.

The macOS installer uses the signed archive digest in `scripts/signed-release.json`. Keep each published version’s assets available for older installers. Follow [the signed release procedure](../docs/signed-releases.md) for updates. Use Windows and Linux packages built by the cross-platform workflow on the same commit as the tag.
