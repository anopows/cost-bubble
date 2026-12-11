# Cost Bubble 2.0.0

The release branch is `release/2.0.0`. The release tag is `v2.0.0`. The shared Rust, Tauri and TypeScript app is in `v1/`. Start with [the build instructions](README.md) and [release notes](../docs/release-2.0.md).

Neon High and Opus 5.5 High reviewed the candidate. Follow-up changes cover screen bounds, wider totals, unknown context limits, daily driver selection, midnight rollover, cache rewrite pricing and guardian detection across resumed sessions.

On macOS the default Codex placement now uses the free space after the chat title. A narrow header or high zoom moves the bubble below the title bar. An intentional drag overrides automatic placement until **Reset position & width**. Four placement tests cover title geometry, warnings, toolbar-only accessibility data and manual offsets. Confirm the position in a live Codex window after changing chats or resizing the sidebar.

Hover now keeps the compact header mounted while the webview measures the breakdown at its requested width. The native window waits for that height before resizing. The offline smoke test passed in Chromium and WebKit. It compares the compact frame pixel for pixel before and during measurement, including wide totals and cache warnings. Check the native transition on a desktop too, since the browser test cannot observe OS window compositing. The cache details explain how the estimate contributes to today’s total.

All 17 local Rust tests passed. The README screenshots show the compiled 2.0 interface over a staged Codex conversation with sample usage. Windows and X11 smoke tests use synthetic provider windows. Wayland checks the tray. Check real signed-in chat selection separately when available.

The macOS installer uses the signed archive digest in `scripts/signed-release.json`. Keep each published version’s assets available for older installers. Follow [the signed release procedure](../docs/signed-releases.md) for updates. Use Windows and Linux packages built by the cross-platform workflow on the same commit as the tag.
