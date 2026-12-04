#!/bin/bash
# Build a locally signed, native app using Apple's Command Line Tools.
set -euo pipefail
cd "$(dirname "$0")"
target=${1:?Usage: ./build.sh /absolute/path/Cost Bubble.app}
[[ "$target" = /* && ! -e "$target" ]] || { echo "Choose a new, absolute output path." >&2; exit 1; }
[[ "$(uname -s)" == Darwin ]] || { echo "This app requires macOS." >&2; exit 1; }
mkdir -p "$target/Contents/MacOS" "$target/Contents/Resources"
xcrun swiftc -O -target "$(uname -m)-apple-macos14.0" Sources/*.swift -o "$target/Contents/MacOS/SessionHUD"
install -m 644 Info.plist "$target/Contents/Info.plist"
install -m 644 antigravity_context.py session_cost.py codex_sessions.py usage_activity.py reviewer_records.py local_database.py "$target/Contents/Resources/"
codesign --force --sign - "$target"
codesign --verify --strict "$target"
