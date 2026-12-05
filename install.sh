#!/bin/bash
# Run from a release checkout. All installation paths belong to the current user.
set -euo pipefail
cd "$(dirname "$0")"
name="Cost Bubble"
label="io.github.anopows.cost-bubble"
apps="$HOME/Applications"
agents="$HOME/Library/LaunchAgents"
app="$apps/$name.app"
plist="$agents/$label.plist"
domain="gui/$(id -u)"
job="$domain/$label"
[[ "$(uname -s)" == Darwin ]] || { echo "This installer requires macOS." >&2; exit 1; }
major="$(sw_vers -productVersion | cut -d. -f1)"
(( major >= 14 )) || { echo "macOS 14 or later is required." >&2; exit 1; }
if [[ "${1:-}" != "--signed" ]] && ! xcrun --find swiftc >/dev/null 2>&1; then
    echo "A source build requires Apple's Command Line Tools." >&2
    exit 1
fi
if ! /usr/bin/python3 -c 'import sqlite3, plistlib' >/dev/null 2>&1; then
    echo "Install Apple's Command Line Tools with xcode-select --install, then run this installer again." >&2
    exit 1
fi
node="$(command -v node || true)"
if [[ "$node" != /* ]]; then
    echo "Install Node.js 22.15 or later, then run this installer again." >&2
    exit 1
fi
"$node" -e 'const [major, minor] = process.versions.node.split(".").map(Number); process.exit(major > 22 || major === 22 && minor >= 15 ? 0 : 1)' ||
    { echo "CodeBurn requires Node.js 22.15 or later." >&2; exit 1; }
case "${1:-}" in
    --signed|--with-codeburn)
        # The login agent must be able to run after npm's temporary cache is cleared.
        version=0.9.28
        runtime="$HOME/Library/Application Support/Cost Bubble/codeburn-$version"
        codeburn="$runtime/node_modules/.bin/codeburn"
        if [[ ! -x "$codeburn" ]] || ! "$codeburn" --version >/dev/null 2>&1; then
            mkdir -p "$runtime"
            npm install --prefix "$runtime" --global=false --no-save --package-lock=false --no-audit --no-fund "codeburn@$version"
        fi
        ;;
    "")
        codeburn="$(command -v codeburn || true)"
        if [[ "$codeburn" != /* ]]; then
            echo "Run ./install.sh --with-codeburn to install the pricing reader too." >&2
            exit 1
        fi
        ;;
    *) echo "Usage: ./install.sh [--with-codeburn]" >&2; exit 1 ;;
esac
"$codeburn" --version >/dev/null
if [[ -e "$app" ]] && [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null || true)" != "$label" ]]; then
    echo "An unrelated app already exists at $app. Choose a different location for it first." >&2
    exit 1
fi
if [[ -e "$plist" ]] && [[ "$(/usr/libexec/PlistBuddy -c 'Print :Label' "$plist" 2>/dev/null || true)" != "$label" ]]; then
    echo "A different login agent already uses $plist." >&2
    exit 1
fi
mkdir -p "$apps" "$agents"
stage="$(mktemp -d "$apps/.$label.XXXXXXXX")"
wait_for_unload() {
    local attempt
    for ((attempt=0; attempt<50; attempt++)); do
        if ! launchctl print "$job" >/dev/null 2>&1; then return 0; fi
        sleep 0.1
    done
    return 1
}
was_loaded=0
swapping=0
new_app=0
new_plist=0
cleanup() {
    result=$?
    trap - EXIT
    if (( result != 0 && swapping )); then
        if (( new_plist )); then launchctl bootout "$job" >/dev/null 2>&1 || true; wait_for_unload || true; mv "$plist" "$stage/failed.plist" || true; fi
        if (( new_app )); then mv "$app" "$stage/failed.app" || true; fi
        if [[ -e "$stage/previous.app" ]]; then mv "$stage/previous.app" "$app" || { echo "Recover the previous app from $stage" >&2; exit 1; }; fi
        if [[ -e "$stage/previous.plist" ]]; then mv "$stage/previous.plist" "$plist" || { echo "Recover the previous agent from $stage" >&2; exit 1; }; fi
        if (( was_loaded )); then launchctl bootstrap "$domain" "$plist" || true; fi
    fi
    rm -rf -- "$stage"
    exit "$result"
}
trap cleanup EXIT
trap 'exit 1' HUP INT TERM
if [[ "${1:-}" == "--signed" ]]; then
    version=${2:?Expected release version}
    archive="$stage/release.zip"
    /usr/bin/curl --fail --silent --show-error --location --retry 2 --proto '=https' --proto-redir '=https' \
        "https://github.com/anopows/cost-bubble/releases/download/v$version/Cost-Bubble-macOS.zip" -o "$archive"
    ./scripts/unpack-release.sh "$archive" "$stage/unpacked" "$3" "$version" "$4"
    mv "$stage/unpacked/$name.app" "$stage/$name.app"
else
    ./build.sh "$stage/$name.app"
fi
/usr/bin/python3 - "$stage/agent.plist" "$label" "$app" "$codeburn" "$node" <<'PY'
import os, plistlib, sys
from pathlib import Path
destination, label, app, codeburn, node = sys.argv[1:]
bins = [str(Path(node).parent), str(Path(codeburn).parent), "/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"]
env = {"PATH": os.pathsep.join(dict.fromkeys(bins)), "CODEBURN_BIN": codeburn}
for key in ("CODEX_HOME", "CLAUDE_CONFIG_DIR", "CODEBURN_CACHE_DIR"):
    if os.environ.get(key):
        env[key] = str(Path(os.environ[key]).expanduser().resolve())
with open(destination, "wb") as stream:
    plistlib.dump({"Label": label, "ProgramArguments": [str(Path(app) / "Contents/MacOS/SessionHUD")],
                   "EnvironmentVariables": env, "RunAtLoad": True, "LimitLoadToSessionType": "Aqua",
                   "KeepAlive": {"SuccessfulExit": False}}, stream)
PY
plutil -lint "$stage/agent.plist"
if launchctl print "$job" >/dev/null 2>&1; then
    launchctl bootout "$job"
    was_loaded=1
    swapping=1
    wait_for_unload
fi
swapping=1
if [[ -e "$app" ]]; then mv "$app" "$stage/previous.app"; fi
if [[ -e "$plist" ]]; then mv "$plist" "$stage/previous.plist"; fi
mv "$stage/$name.app" "$app"
new_app=1
mv "$stage/agent.plist" "$plist"
new_plist=1
launchctl bootstrap "$domain" "$plist"
launchctl print "$job" >/dev/null
swapping=0
echo "Installed $app and enabled it at login."
echo "Enable $name in System Settings → Privacy & Security → Accessibility (Device Control and Data Access on some versions)."
echo "Open an existing chat in Codex, Claude Code or Antigravity to see the pill."
