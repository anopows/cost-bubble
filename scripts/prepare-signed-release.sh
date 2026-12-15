#!/bin/bash
# Run on the release Mac with a Developer ID Application identity and a notarytool profile.
set -euo pipefail
cd "$(dirname "$0")/.."
out=${1:?Usage: scripts/prepare-signed-release.sh /new/absolute/output-directory}
: "${DEVELOPER_ID_APPLICATION:?Set DEVELOPER_ID_APPLICATION to the signing identity}"
: "${APPLE_TEAM_ID:?Set APPLE_TEAM_ID to its ten-character Team ID}"
: "${NOTARY_PROFILE:?Set NOTARY_PROFILE to your notarytool keychain profile name}"
[[ "$out" = /* && ! -e "$out" ]] || { echo "Choose a new absolute output directory." >&2; exit 1; }
version=$(node -p 'require("./package.json").version')
[[ "$(node -p 'require("./v1/src-tauri/tauri.conf.json").version')" == "$version" ]]
if [[ -f scripts/signed-release.json ]]; then
    previous_team=$(node -p 'require("./scripts/signed-release.json").teamID')
    [[ "$previous_team" == "$APPLE_TEAM_ID" ]] || { echo "The Apple Team ID differs from the last signed release." >&2; exit 1; }
fi
source_commit=$(git rev-parse HEAD)
[[ -z "$(git status --porcelain)" ]] || { echo "Commit the release inputs before signing." >&2; exit 1; }
mkdir -p "$out"
app="$out/Cost Bubble.app"
./build.sh "$app" --release
/usr/bin/codesign --force --options runtime --timestamp --sign "$DEVELOPER_ID_APPLICATION" "$app"
scripts/verify-release-app.sh "$app" "$APPLE_TEAM_ID" "$version"
"$app/Contents/MacOS/cost-bubble" --check-bundle
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$out/notary-submission.zip"
xcrun notarytool submit "$out/notary-submission.zip" --keychain-profile "$NOTARY_PROFILE" --wait --output-format json > "$out/notary-result.json"
node -e 'if (require(process.argv[1]).status !== "Accepted") process.exit(1)' "$out/notary-result.json"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
scripts/verify-release-app.sh "$app" "$APPLE_TEAM_ID" "$version"
/usr/sbin/spctl --assess --type execute "$app"
archive="$out/Cost-Bubble-macOS.zip"
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$archive"
node - "$version" "$APPLE_TEAM_ID" "$archive" "$out/signed-release.json" <<'JS'
const fs = require('node:fs');
const {createHash} = require('node:crypto');
const [version, teamID, archive, manifest] = process.argv.slice(2);
const sha256 = createHash('sha256').update(fs.readFileSync(archive)).digest('hex');
fs.writeFileSync(manifest, JSON.stringify({version, teamID, sha256}, null, 2) + '\n');
JS
[[ "$(git rev-parse HEAD)" == "$source_commit" && -z "$(git status --porcelain)" ]] || {
    echo "Checkout changed during signing." >&2; exit 1;
}
printf '%s\n' "$source_commit" > "$out/source-commit"
echo "Prepared $archive and $out/signed-release.json"
