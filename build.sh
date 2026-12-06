#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/v1"
target=${1:?Pass a new absolute .app destination}
[[ "$target" = /* && ! -e "$target" ]] || { echo "Choose a new absolute output path." >&2; exit 1; }
args=()
bundle="${CARGO_TARGET_DIR:-$PWD/target}"
case "${2:-}" in
    --release) args+=(--target universal-apple-darwin); bundle="$bundle/universal-apple-darwin" ;;
    "") ;;
    *) echo "Unknown option: $2" >&2; exit 1 ;;
esac
npm ci
npm run tauri -- build --ci --bundles app ${args[@]+"${args[@]}"}
ditto "$bundle/release/bundle/macos/Cost Bubble.app" "$target"
# The release driver signs the assembled universal bundle with Developer ID.
if [[ "${2:-}" != --release ]]; then
    /usr/bin/codesign --force --sign - "$target"
    /usr/bin/codesign --verify --strict "$target"
fi
