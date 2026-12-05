#!/bin/bash
# Build a locally signed, native app using Apple's Command Line Tools.
set -euo pipefail
cd "$(dirname "$0")"
target=${1:?Usage: ./build.sh /absolute/path/Cost Bubble.app}
[[ "$target" = /* && ! -e "$target" ]] || { echo "Choose a new, absolute output path." >&2; exit 1; }
[[ "$(uname -s)" == Darwin ]] || { echo "This app requires macOS." >&2; exit 1; }
mkdir -p "$target/Contents/MacOS" "$target/Contents/Resources"
executable="$target/Contents/MacOS/SessionHUD"
case "${2:-}" in
    --release)
        for arch in arm64 x86_64; do
            xcrun swiftc -O -target "$arch-apple-macos14.0" Sources/*.swift -o "$executable.$arch"
        done
        /usr/bin/lipo -create "$executable.arm64" "$executable.x86_64" -output "$executable"
        rm -- "$executable.arm64" "$executable.x86_64"
        ;;
    "") xcrun swiftc -O -target "$(uname -m)-apple-macos14.0" Sources/*.swift -o "$executable" ;;
    *) echo "Unknown build option: $2" >&2; exit 1 ;;
esac
install -m 644 Info.plist "$target/Contents/Info.plist"
install -m 644 antigravity_context.py session_cost.py codex_sessions.py usage_activity.py reviewer_records.py local_database.py pricing.py local_usage.py pricing_snapshot.json "$target/Contents/Resources/"
# The release driver signs the assembled universal bundle with Developer ID.
if [[ "${2:-}" != --release ]]; then
    /usr/bin/codesign --force --sign - "$target"
    /usr/bin/codesign --verify --strict "$target"
fi
