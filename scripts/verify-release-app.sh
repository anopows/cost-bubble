#!/bin/bash
set -euo pipefail
app=${1:?Expected an app bundle}
team=${2:?Expected an Apple Team ID}
version=${3:?Expected a release version}
[[ "$team" =~ ^[A-Z0-9]{10}$ ]] || { echo "Invalid Apple Team ID." >&2; exit 1; }
# Require Apple's Developer ID intermediate and Application certificate extensions.
requirement="identifier \"io.github.anopows.cost-bubble\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"$team\""
/usr/bin/codesign --verify --strict --all-architectures -R "=$requirement" "$app"
[[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$app/Contents/Info.plist")" == "$version" ]] || {
    echo "The signed app does not match the requested release version." >&2; exit 1;
}
arch_info=$(/usr/bin/file -b "$app/Contents/MacOS/cost-bubble")
[[ "$arch_info" == *"(for architecture arm64):"* && "$arch_info" == *"(for architecture x86_64):"* ]] || {
    echo "The signed app is not a universal arm64/x86_64 binary." >&2; exit 1;
}
