#!/bin/bash
# The caller supplies a fresh staging directory. Verify before running any bundled code.
set -euo pipefail
archive=$1
destination=$2
team=$3
version=$4
digest=$5
actual=$(/usr/bin/shasum -a 256 "$archive")
[[ "${actual%% *}" == "$digest" ]] || { echo "The release archive checksum does not match." >&2; exit 1; }
/usr/bin/ditto -x -k "$archive" "$destination"
app="$destination/Cost Bubble.app"
"$(dirname "$0")/verify-release-app.sh" "$app" "$team" "$version"
/usr/sbin/spctl --assess --type execute "$app"
"$app/Contents/MacOS/cost-bubble" --check-bundle
