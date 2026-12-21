# Cost Bubble 3.3

The maintained Rust and Tauri app lives in `v1/` on all three platforms. The directory name is independent of the release number.

## Architecture

- `crates/cost-bubble-core/` — Pure Rust cross-platform data, pricing, and presentation engine:
  - Bundled SQLite (`rusqlite`) + read-only snapshot fallback (`local_database.rs`)
  - Bundled Zstandard (`zstd`) for compressed Codex rollouts (`reviewer_records.rs`)
  - Custom wire-format protobuf decoder for Antigravity conversation DBs (`antigravity_context.rs`)
  - LiteLLM daily pricing cache + embedded offline `pricing_snapshot.json` (`pricing.rs`)
  - Incremental mtime/size/inode usage cache (`local_usage.rs`)
  - Session identity, recent lists, helpers, subagents, decay scoring, 1A/2A breakdown models (`codex_sessions.rs`, `usage_activity.rs`, `session_cost.rs`, `presentation.rs`)
- `src-tauri/` — Tauri v2 native host:
  - `src/controller.rs` — Unified HUD state machine (hover/grace timers, geometry, sorting, drag/resize, preferences)
  - `src/tray.rs` — System tray / menu bar with daily spend readout + native `≡` options popup
  - `src/platform/` — Thin OS adapter trait (`DesktopPlatform`):
    - `macos.rs` — `AXUIElement`, `NSPanel` non-activating floating HUD + vibrancy, `NSWorkspace`, `CGEvent`, Carbon hotkeys, global click-outside monitor
    - `linux.rs` — X11 window tracking, AT-SPI2 chat and sidebar detection, GTK overlays, and a tray on Wayland
    - `windows.rs` — Win32 foreground and monitor geometry, non-activating HUD windows, UI Automation and registered chat links
- `src/` — Shared Vite + TypeScript UI (`index.html` pill + `detail.html` helper breakdowns)

## Build & Test

```sh
# 1. Run Rust core unit & parity tests
cargo test --manifest-path v1/Cargo.toml --workspace

# 2. Build frontend
npm --prefix v1 ci
npm --prefix v1 run build

# 3. Build native release app bundle
npm --prefix v1 run tauri -- build --bundles app

# 4. Verify bundled pricing & reader
"v1/target/release/bundle/macos/Cost Bubble.app/Contents/MacOS/cost-bubble" --check-bundle
```

On macOS, automatic placement measures the gap between controls in the Codex, Antigravity and T3 Code input bars or in the row below Claude Code’s input. Click the chip to toggle the breakdown. With less than 60 points available after padding, Codex hides the chip and the other apps fall back to a floating strip. Manually positioned bubbles keep their hover behavior.

The active inline chip uses a transparent window with a two-point context underline. The native host restores blur and shadow for the expanded panel. Claude omits the word “tokens” in the narrower footer. WebKit drops labels first, then values as needed, while retaining warning icons.

### Optional frontend smoke test

After the frontend build, run the following from the repository root with a Chromium executable and a separate install of `playwright-core`. The script serves compiled files locally through a synthetic Tauri bridge and blocks requests to other hosts.

```sh
NODE_PATH=/path/to/node_modules CHROMIUM_PATH=/path/to/chromium node v1/scripts/pocket-smoke.cjs
```

For WebKit, replace `CHROMIUM_PATH` with `WEBKIT_PATH` pointing to the matching Playwright WebKit launcher. Use the `playwright-core` version paired with that browser build.

### Linux

On Ubuntu 24.04, install the Debian package for your processor with `sudo apt install ./cost-bubble_4.2.1_amd64.deb` (or the `arm64` package). Launch **Cost Bubble** from the applications menu. The floating pill follows supported chat windows on X11. Hover over the bubble to see the cost breakdown. Click the bubble to keep it open. Click outside or select × to close it. On Wayland, the tray menu shows spend on desktops with StatusNotifier/AppIndicator support.

The pill and detail popups share an appearance. Choose **≡ → Appearance → Automatic, Light or Dark**. Automatic follows the system on macOS. On X11 it checks three pixels along the active provider’s top edge and uses the system preference when the result is ambiguous. A running X11 compositor supplies translucent surfaces. Without one, the HUD uses a solid fill with rounded corners.

For a source build, run `npm ci` and `npm run tauri -- build --bundles deb` from `v1/`. The package is written under `target/release/bundle/deb/`. The disposable Ubuntu setup script installs build and desktop test dependencies. Pass `WITH_CLAUDE=1` to install Claude Desktop or `WITH_RDP=1` to add a loopback-only XFCE remote desktop.

Run the desktop checks from `v1/` after building. They use synthetic profiles and isolated displays.

```bash
for scale in 1 2; do
  appearance_args=()
  if [ "$scale" = 1 ]; then appearance_args+=(--composited); fi
  GDK_SCALE=$scale WEBKIT_DISABLE_DMABUF_RENDERER=1 xvfb-run -a -s "-screen 0 1920x1200x24" \
    dbus-run-session -- /usr/bin/python3 scripts/linux-smoke.py target/release/cost-bubble "${appearance_args[@]}"
done
dbus-run-session -- /usr/bin/python3 scripts/linux-wayland-smoke.py target/release/cost-bubble
```

### Windows

Build from a Visual Studio developer shell with the Rust MSVC toolchain, Node.js and WebView2 installed. In `v1`, run `npm ci` followed by `npm run tauri -- build --ci --bundles nsis`. The per-user installer is under `target/release/bundle/nsis/`.

The Windows HUD follows the foreground Codex, Claude, Antigravity or T3 Code desktop window. With the pointer over the HUD, Ctrl + plus/minus adjusts zoom and Ctrl + 0 resets it. Windows UI Automation supplies the visible sidebar and document route. Codex can also use the desktop log, and Claude and Antigravity can match a unique recent session title. Chat selection uses registered Codex, Claude or T3 Code links or conversation controls exposed by Antigravity. Light, Dark and Automatic appearance are available in the HUD menu.

The Windows CI smoke test installs the NSIS package and runs `scripts/windows-smoke.ps1` in a fresh desktop account using a synthetic provider window and a temporary URI handler.
