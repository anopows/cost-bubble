# Cost Bubble 2.0.0

[GitHub v2.0.0](https://github.com/anopows/cost-bubble/releases/tag/v2.0.0) and [npm 2.0.0](https://www.npmjs.com/package/cost-bubble/v/2.0.0) are published. The tag and `release/2.0.0` point to `607ce96`. Continue development on `main`. The shared Rust, Tauri and TypeScript app is in `v1/`. Start with [the build instructions](README.md) and [release notes](../docs/release-2.0.md).

[Native CI](https://github.com/anopows/cost-bubble/actions/runs/48892298463) and the [macOS build](https://github.com/anopows/cost-bubble/actions/runs/48892298462) passed at the tag commit. All seven public downloads matched their SHA-256 checksums. The npm tarball matched the tested package byte for byte. Both the packed installer and `npx cost-bubble@latest install` launched the notarized universal app and enabled it at login. Gatekeeper, the stapled ticket and the bundled reader checks passed.

The live macOS check confirmed the compact display, opening the breakdown by click and collapsing it. It did not measure native hover flicker. For the next patch, check the spend bar below $1 in `src/pill.ts`. At $0.18 the segments filled only part of the bar because the flex factors use raw dollar values. Normalize the proportions and cover zero spend.

Neon High and Opus 5.5 High reviewed the candidate. Follow-up changes cover screen bounds, wider totals, unknown context limits, daily driver selection, midnight rollover, cache rewrite pricing and guardian detection across resumed sessions.

On macOS the default Codex placement now uses the free space after the chat title. A narrow header or high zoom moves the bubble below the title bar. An intentional drag overrides automatic placement until **Reset position & width**. Four placement tests cover title geometry, warnings, toolbar-only accessibility data and manual offsets. Confirm the position in a live Codex window after changing chats or resizing the sidebar.

Hover now keeps the compact header mounted while the webview measures the breakdown at its requested width. The native window waits for that height before resizing. The offline smoke test passed in Chromium and WebKit. It compares the compact frame pixel for pixel before and during measurement, including wide totals and cache warnings. Check the native transition on a desktop too, since the browser test cannot observe OS window compositing. The cache details explain how the estimate contributes to today’s total.

All 17 local Rust tests passed. The Quick start README highlights the macOS npm installer (macOS 14+, Node.js 18+) and links to all platform downloads. It uses 4× captures of the compiled 2.0 interface with synthetic usage. The “Center a div” example places the bubble after the title in a staged Codex window. The expanded view is a separate close-up. Windows and X11 smoke tests use synthetic provider windows. Wayland checks the tray. Check real signed-in chat selection separately when available.

The macOS installer uses the signed archive digest in `scripts/signed-release.json`. Keep each published version’s assets available for older installers. Follow [the signed release procedure](../docs/signed-releases.md) for updates. Use Windows and Linux packages built by the cross-platform workflow on the same commit as the tag.
