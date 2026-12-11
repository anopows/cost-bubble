# Cost Bubble 2.0 candidate

The release branch is `release/2.0.0`. The shared Rust, Tauri and TypeScript app is in `v1/`. Start with [the build instructions](README.md) and [release notes](../docs/release-2.0.md).

Neon High and Opus 5.5 High reviewed the candidate. Follow-up changes cover screen bounds, wider totals, unknown context limits, daily driver selection, midnight rollover, cache rewrite pricing and guardian detection across resumed sessions.

Local checks cover the Rust workspace, the production frontend and the optional Pocket smoke test. Run the cross-platform workflow on the exact candidate commit before release. Windows and X11 tests use synthetic provider windows. Wayland checks the tray. Check real signed-in chat selection separately when available.

The npm installer manifest stays on the last published build until signing. For publication, follow [the signed release procedure](../docs/signed-releases.md), verify the new manifest, check the Windows and Linux artifacts from the approved commit and run the package checks before tagging or publishing.
