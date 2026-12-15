#!/usr/bin/env bash
# Cross-platform latest-release installer for Cost Bubble (macOS 14+ and Linux x86_64/arm64).
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/anopows/cost-bubble/main/scripts/install.sh | bash -s -- --appimage
set -euo pipefail

repo="anopows/cost-bubble"
base_url="https://github.com/$repo/releases/latest/download"
team_id="4YJ6CF8CRP"
label="io.github.anopows.cost-bubble"
app_name="Cost Bubble"
prefer_appimage=0
release_version=""
# The npm CLI ships the exact checksums for its own version.
if [[ "${1:-}" == --release ]]; then
    release_version=${2:?Missing version}
    [[ "$release_version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ && "$(uname -s)" == Linux ]] || exit 1
    base_url="https://github.com/$repo/releases/download/v$release_version"
    shift 2
fi

for arg in "$@"; do
    case "$arg" in
        --appimage) prefer_appimage=1 ;;
        -h|--help)
            echo "Usage: install.sh [--appimage]"
            echo "Installs the latest Cost Bubble release for macOS or Linux."
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

need_cmd() {
    command -v "$1" >/dev/null 2>&1 || { echo "Missing required command: $1" >&2; exit 1; }
}

need_cmd curl

download() {
    local url=$1 dest=$2
    curl --fail --silent --show-error --location --retry 2 \
        --proto '=https' --proto-redir '=https' \
        "$url" -o "$dest"
}

sha256_file() {
    local file=$1
    if command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$file" | awk '{print $1}'
    elif command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$file" | awk '{print $1}'
    else
        echo "Missing shasum or sha256sum to verify downloads." >&2
        exit 1
    fi
}

lookup_checksum() {
    local sums_file=$1 asset=$2
    awk -v target="$asset" '{ sub(/\r$/, "") } $2 == target { print $1; exit }' "$sums_file"
}

verify_checksum() {
    local sums_file=$1 asset=$2 file=$3
    local expected actual
    expected="$(lookup_checksum "$sums_file" "$asset")"
    [[ "$expected" =~ ^[0-9a-fA-F]{64}$ ]] || {
        echo "Checksum entry not found for $asset in SHA256SUMS.txt." >&2
        exit 1
    }
    actual="$(sha256_file "$file" | tr '[:upper:]' '[:lower:]')"
    expected="$(printf '%s' "$expected" | tr '[:upper:]' '[:lower:]')"
    [[ "$actual" == "$expected" ]] || {
        echo "Checksum mismatch for $asset (expected $expected, got $actual)." >&2
        exit 1
    }
}

install_macos() {
    local major
    major="$(sw_vers -productVersion | cut -d. -f1)"
    (( major >= 14 )) || { echo "macOS 14 or later is required." >&2; exit 1; }

    local apps="$HOME/Applications"
    local agents="$HOME/Library/LaunchAgents"
    local app="$apps/$app_name.app"
    local plist="$agents/$label.plist"
    local domain="gui/$(id -u)"
    local job="$domain/$label"

    if [[ -e "$app" ]] && [[ "$(/usr/libexec/PlistBuddy -c 'Print :CFBundleIdentifier' "$app/Contents/Info.plist" 2>/dev/null || true)" != "$label" ]]; then
        echo "An unrelated app already exists at $app. Move it aside before installing." >&2
        exit 1
    fi
    if [[ -e "$plist" ]] && [[ "$(/usr/libexec/PlistBuddy -c 'Print :Label' "$plist" 2>/dev/null || true)" != "$label" ]]; then
        echo "A different login agent already uses $plist." >&2
        exit 1
    fi

    mkdir -p "$apps" "$agents"
    stage="$(mktemp -d "$apps/.$label.XXXXXXXX")"
    was_loaded=0
    swapping=0
    new_app=0
    new_plist=0

    wait_for_unload() {
        local attempt
        for ((attempt=0; attempt<50; attempt++)); do
            if ! launchctl print "$job" >/dev/null 2>&1; then return 0; fi
            sleep 0.1
        done
        return 1
    }

    cleanup_macos() {
        local result=$?
        trap - EXIT
        if (( result != 0 && swapping )); then
            if (( new_plist )); then
                launchctl bootout "$job" >/dev/null 2>&1 || true
                wait_for_unload || true
                mv "$plist" "$stage/failed.plist" || true
            fi
            if (( new_app )); then mv "$app" "$stage/failed.app" || true; fi
            if [[ -e "$stage/previous.app" ]]; then
                mv "$stage/previous.app" "$app" || { echo "Recover the previous app from $stage" >&2; exit 1; }
            fi
            if [[ -e "$stage/previous.plist" ]]; then
                mv "$stage/previous.plist" "$plist" || { echo "Recover the previous agent from $stage" >&2; exit 1; }
            fi
            if (( was_loaded )); then launchctl bootstrap "$domain" "$plist" || true; fi
        fi
        rm -rf -- "$stage"
        exit "$result"
    }
    trap cleanup_macos EXIT
    trap 'exit 1' HUP INT TERM

    local sums="$stage/SHA256SUMS.txt"
    local archive="$stage/Cost-Bubble-macOS.zip"
    echo "Downloading latest Cost Bubble for macOS..."
    download "$base_url/SHA256SUMS.txt" "$sums"
    download "$base_url/Cost-Bubble-macOS.zip" "$archive"
    verify_checksum "$sums" "Cost-Bubble-macOS.zip" "$archive"

    /usr/bin/ditto -x -k "$archive" "$stage/unpacked"
    local unpacked_app="$stage/unpacked/$app_name.app"
    local requirement="identifier \"$label\" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] exists and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate leaf[subject.OU] = \"$team_id\""
    /usr/bin/codesign --verify --strict --all-architectures -R "=$requirement" "$unpacked_app"
    /usr/sbin/spctl --assess --type execute "$unpacked_app"
    "$unpacked_app/Contents/MacOS/cost-bubble" --check-bundle

    /usr/bin/plutil -create xml1 "$stage/agent.plist"
    /usr/bin/plutil -insert Label -string "$label" "$stage/agent.plist"
    /usr/bin/plutil -insert ProgramArguments -json '[]' "$stage/agent.plist"
    /usr/bin/plutil -insert ProgramArguments.0 -string "$app/Contents/MacOS/cost-bubble" "$stage/agent.plist"
    /usr/bin/plutil -insert RunAtLoad -bool YES "$stage/agent.plist"
    /usr/bin/plutil -insert LimitLoadToSessionType -string Aqua "$stage/agent.plist"
    /usr/bin/plutil -insert KeepAlive -json '{"SuccessfulExit":false}' "$stage/agent.plist"
    /usr/bin/plutil -insert EnvironmentVariables -json '{}' "$stage/agent.plist"
    for key in CODEX_HOME CLAUDE_CONFIG_DIR; do
        if [[ -n "${!key:-}" ]]; then
            /usr/bin/plutil -insert "EnvironmentVariables.$key" -string "${!key}" "$stage/agent.plist"
        fi
    done
    /usr/bin/plutil -lint "$stage/agent.plist" >/dev/null

    if launchctl print "$job" >/dev/null 2>&1; then
        launchctl bootout "$job"
        was_loaded=1
        swapping=1
        wait_for_unload
    fi
    swapping=1
    if [[ -e "$app" ]]; then mv "$app" "$stage/previous.app"; fi
    if [[ -e "$plist" ]]; then mv "$plist" "$stage/previous.plist"; fi
    mv "$unpacked_app" "$app"
    new_app=1
    mv "$stage/agent.plist" "$plist"
    new_plist=1
    launchctl bootstrap "$domain" "$plist"
    launchctl print "$job" >/dev/null
    swapping=0

    echo "Installed $app and enabled it at login."
    echo "Next: enable Cost Bubble in System Settings -> Privacy & Security -> Accessibility."
}

install_linux() {
    local machine deb_arch appimage_arch
    machine="$(uname -m)"
    case "$machine" in
        x86_64|amd64) deb_arch="amd64"; appimage_arch="x86_64" ;;
        aarch64|arm64) deb_arch="arm64"; appimage_arch="aarch64" ;;
        *) echo "Unsupported Linux architecture: $machine" >&2; exit 1 ;;
    esac

    stage="$(mktemp -d "${TMPDIR:-/tmp}/cost-bubble.XXXXXXXX")"
    cleanup_linux() { rm -rf -- "$stage"; }
    trap cleanup_linux EXIT
    trap 'exit 1' HUP INT TERM

    local sums="$stage/SHA256SUMS.txt"
    if [[ -n "$release_version" ]]; then
        sums="$(dirname "${BASH_SOURCE[0]}")/SHA256SUMS.txt"
    else
        download "$base_url/SHA256SUMS.txt" "$sums"
    fi

    local deb_asset=""
    if (( ! prefer_appimage )) && command -v apt-get >/dev/null 2>&1; then
        if [[ -n "$release_version" ]]; then
            deb_asset="cost-bubble_${release_version}_${deb_arch}.deb"
        else
            deb_asset="$(awk -v suffix="_${deb_arch}.deb" '{ sub(/\r$/, "") } $2 ~ ("^cost-bubble_.*" suffix "$") { print $2; exit }' "$sums")"
        fi
    fi

    if [[ -n "$deb_asset" ]]; then
        local deb_path="$stage/$deb_asset"
        echo "Downloading $deb_asset..."
        download "$base_url/$deb_asset" "$deb_path"
        verify_checksum "$sums" "$deb_asset" "$deb_path"
        if [[ "$(id -u)" -eq 0 ]]; then
            apt-get install -y "$deb_path"
        else
            sudo apt-get install -y "$deb_path"
        fi
        /usr/bin/cost-bubble --check-bundle
        echo "Installed Cost Bubble ($deb_asset). Launch it from your applications menu or run 'cost-bubble'."
    else
        local asset="Cost-Bubble-Linux-${appimage_arch}.AppImage"
        local downloaded="$stage/$asset"
        local bin_dir="$HOME/.local/bin"
        local dest="$bin_dir/cost-bubble"
        local desktop_dir="${XDG_DATA_HOME:-$HOME/.local/share}/applications"
        echo "Downloading $asset..."
        download "$base_url/$asset" "$downloaded"
        verify_checksum "$sums" "$asset" "$downloaded"
        mkdir -p "$bin_dir" "$desktop_dir"
        install -m 755 "$downloaded" "$dest"
        cat > "$desktop_dir/cost-bubble.desktop" <<EOF
[Desktop Entry]
Name=Cost Bubble
Comment=Live session cost and context monitor for Codex, Claude Code, and Antigravity
Exec=$dest
Terminal=false
Type=Application
Categories=Development;Utility;
EOF
        echo "Installed $dest and desktop entry at $desktop_dir/cost-bubble.desktop."
        if [[ ":$PATH:" != *":$bin_dir:"* ]]; then
            echo "Run '$dest' or add $bin_dir to your PATH."
        else
            echo "Launch Cost Bubble from your applications menu or run 'cost-bubble'."
        fi
    fi
    echo "Note: the floating pill runs on X11; Wayland desktops with AppIndicator support show spend in the tray."
}

case "$(uname -s)" in
    Darwin) install_macos ;;
    Linux) install_linux ;;
    *)
        echo "Unsupported OS: $(uname -s). On Windows, run scripts/install.ps1 in PowerShell." >&2
        exit 1
        ;;
esac
