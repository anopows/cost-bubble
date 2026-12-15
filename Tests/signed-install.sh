#!/bin/bash
# Exercise the distribution boundary using a real, ad-hoc-signed control bundle.
set -euo pipefail
cd "$(dirname "$0")/.."
app=${1:?Pass an absolute path to the source-built Cost Bubble.app}
temp=$(mktemp -d)
trap 'rm -rf -- "$temp"' EXIT
mkdir -p "$temp/package/scripts"
cp -R bin package.json install.sh "$temp/package/"
cp scripts/install.sh scripts/install.ps1 scripts/signed-release.cjs scripts/{unpack-release,verify-release-app}.sh "$temp/package/scripts/"
version=$(node -p 'require("./package.json").version')
cd "$temp/package"
expect_failure() {
    local message=$1
    shift
    if "$@" >"$temp/result.log" 2>&1; then
        echo "Unexpected success: $*" >&2; exit 1
    fi
    grep -F "$message" "$temp/result.log" >/dev/null || { cat "$temp/result.log" >&2; exit 1; }
}
expect_failure "no signed release manifest" node bin/cost-bubble.cjs install
expect_failure "no signed release manifest" npm pack --pack-destination "$temp"
/usr/bin/ditto -c -k --sequesterRsrc --keepParent "$app" "$temp/archive.zip"
sha=$(/usr/bin/shasum -a 256 "$temp/archive.zip")
sha=${sha%% *}
echo "{\"teamID\":\"TESTTEAM01\",\"version\":\"0.0.0\",\"sha256\":\"$sha\"}" >scripts/signed-release.json
expect_failure "different version" node scripts/signed-release.cjs
echo "{\"teamID\":\"TESTTEAM01\",\"version\":\"$version\",\"sha256\":\"$sha\"}" >scripts/signed-release.json
node -e 'for (const name of require("./scripts/signed-release.cjs").assetNames()) console.log(process.argv[1] + "  " + name)' "$sha" > scripts/SHA256SUMS.txt
npm pack --quiet --pack-destination "$temp"
tar -tzf "$temp/cost-bubble-$version.tgz" >"$temp/contents"
for file in scripts/install.sh scripts/install.ps1 scripts/SHA256SUMS.txt scripts/signed-release.json scripts/verify-release-app.sh scripts/unpack-release.sh bin/cost-bubble.cjs; do
    grep -Fx "package/$file" "$temp/contents" >/dev/null
done
expect_failure "checksum does not match" scripts/unpack-release.sh "$temp/archive.zip" "$temp/invalid" TESTTEAM01 "$version" wrong
[[ ! -e "$temp/invalid" ]]
expect_failure "failed to satisfy" scripts/unpack-release.sh "$temp/archive.zip" "$temp/untrusted" TESTTEAM01 "$version" "$sha"
echo "Verified package contents, manifest checks, checksum rejection and signature rejection."
