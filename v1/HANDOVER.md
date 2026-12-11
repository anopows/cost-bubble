# Cost Bubble 2.0 candidate

The release branch is `release/2.0.0`. The shared Rust, Tauri and TypeScript app is in `v1/`. Start with [the build instructions](README.md) and [release notes](../docs/release-2.0.md).

Neon High and Opus 5.5 High reviewed the candidate. Follow-up changes cover screen bounds, wider totals, unknown context limits, daily driver selection, midnight rollover, cache rewrite pricing and guardian detection across resumed sessions.

On macOS the default Codex placement now uses the free space after the chat title. A narrow header or high zoom moves the bubble below the title bar. An intentional drag overrides automatic placement until **Reset position & width**. Four placement tests cover title geometry, warnings, toolbar-only accessibility data and manual offsets. Confirm the position in a live Codex window after changing chats or resizing the sidebar.

Hover now keeps the compact header mounted while the webview measures the breakdown at its requested width. The native window waits for that height before resizing. The offline smoke test passed in Chromium and WebKit. It compares the compact frame pixel for pixel before and during measurement, including wide totals and cache warnings. Check the native transition on a desktop too, since the browser test cannot observe OS window compositing. The cache details explain how the estimate contributes to today’s total.

The Rust workspace, production frontend and optional UI smoke test passed locally. Both [cross-platform CI](https://github.com/anopows/cost-bubble/actions/runs/48882887212) and the [macOS build](https://github.com/anopows/cost-bubble/actions/runs/48882887622) passed on `dd6ada0`. The README screenshots show the compiled 2.0 interface over a staged Codex conversation with sample usage. Recheck CI on the exact release commit. Windows and X11 tests use synthetic provider windows. Wayland checks the tray. Check real signed-in chat selection separately when available.

The npm installer manifest stays on the last published build until signing. For publication, follow [the signed release procedure](../docs/signed-releases.md), verify the new manifest, check the Windows and Linux artifacts from the approved commit and run the package checks before tagging or publishing.
