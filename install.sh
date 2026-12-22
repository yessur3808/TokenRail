#!/bin/bash
# Fast, verified installer and updater for TokenRail on macOS.
# Works for both fresh installs and seamless upgrades from any older version.
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/yessur3808/TokenRail/main/install.sh | bash
#   curl -fsSL https://raw.githubusercontent.com/yessur3808/TokenRail/main/install.sh | bash -s -- --force
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
    echo "TokenRail requires macOS 13 or later." >&2
    exit 1
fi

FORCE=0
for arg in "$@"; do
    case "$arg" in
        --force|-f) FORCE=1 ;;
        --help|-h)
            echo "Usage: install.sh [--force]"
            exit 0
            ;;
        *)
            echo "Unknown option: $arg" >&2
            exit 1
            ;;
    esac
done

REPO="yessur3808/TokenRail"
API_URL="https://api.github.com/repos/${REPO}/releases/latest"

# Pick target directory: prefer existing install location, otherwise /Applications or ~/Applications.
if [[ -n "${TOKENRAIL_APP_DIR:-}" ]]; then
    APP_DIR="$TOKENRAIL_APP_DIR"
elif [[ -d "/Applications/TokenRail.app" && -w "/Applications" ]]; then
    APP_DIR="/Applications"
elif [[ -d "$HOME/Applications/TokenRail.app" ]]; then
    APP_DIR="$HOME/Applications"
elif [[ -w "/Applications" ]]; then
    APP_DIR="/Applications"
else
    APP_DIR="$HOME/Applications"
fi
mkdir -p "$APP_DIR"
APP="$APP_DIR/TokenRail.app"

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT

# Fetch latest release tag and asset URLs.
META="$TMP/release.json"
curl -fsSL --connect-timeout 8 --max-time 20 \
    -H "Accept: application/vnd.github+json" \
    "$API_URL" -o "$META"

TAG="$(python3 - "$META" <<'PY'
import json, sys
d = json.load(open(sys.argv[1]))
assert not d.get("draft") and not d.get("prerelease")
print(d["tag_name"])
PY
)"
LATEST_VER="${TAG#v}"

INSTALLED_VER=""
if [[ -f "$APP/Contents/Info.plist" ]]; then
    INSTALLED_VER="$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist" 2>/dev/null || true)"
fi

if [[ "$FORCE" -eq 0 && -n "$INSTALLED_VER" && "$INSTALLED_VER" == "$LATEST_VER" ]]; then
    echo "TokenRail ${INSTALLED_VER} is already up to date in ${APP}."
    if ! pgrep -x tokenrail >/dev/null 2>&1; then
        open -a "$APP"
    fi
    exit 0
fi

BASE_URL="https://github.com/${REPO}/releases/download/${TAG}"
if [[ -n "$INSTALLED_VER" ]]; then
    echo "Updating TokenRail ${INSTALLED_VER} -> ${LATEST_VER}..."
else
    echo "Installing TokenRail ${LATEST_VER}..."
fi

# Download archive and checksums in parallel.
curl -fsSL --connect-timeout 10 --max-time 60 --retry 2 \
    "${BASE_URL}/TokenRail-macOS.zip" -o "$TMP/TokenRail-macOS.zip" &
PID_ZIP=$!
curl -fsSL --connect-timeout 10 --max-time 20 --retry 2 \
    "${BASE_URL}/SHA256SUMS" -o "$TMP/SHA256SUMS" &
PID_SUMS=$!
wait "$PID_ZIP"
wait "$PID_SUMS"

# Verify SHA-256 checksum.
(cd "$TMP" && shasum -a 256 -c SHA256SUMS >/dev/null)

# Extract and verify code signature.
mkdir -p "$TMP/extract"
ditto -x -k "$TMP/TokenRail-macOS.zip" "$TMP/extract"
STAGED="$TMP/extract/TokenRail.app"
if [[ ! -x "$STAGED/Contents/MacOS/tokenrail" ]]; then
    echo "Downloaded archive is missing TokenRail.app" >&2
    exit 1
fi
codesign --verify --strict "$STAGED"
xattr -dr com.apple.quarantine "$STAGED" 2>/dev/null || true

# Stage on the destination filesystem for atomic replacement with rollback safety.
NEW_APP="$APP_DIR/.TokenRail.app.new.$$"
BACKUP_APP="$APP_DIR/.TokenRail.app.prev.$$"
rm -rf "$NEW_APP" "$BACKUP_APP"
ditto "$STAGED" "$NEW_APP"

# Gracefully stop any running TokenRail instance before swapping and relaunching.
if pgrep -x tokenrail >/dev/null 2>&1; then
    pkill -x tokenrail || true
    for _ in $(seq 1 40); do
        pgrep -x tokenrail >/dev/null 2>&1 || break
        sleep 0.05
    done
fi

HAD_OLD=0
if [[ -d "$APP" ]]; then
    mv "$APP" "$BACKUP_APP"
    HAD_OLD=1
fi

if ! mv "$NEW_APP" "$APP"; then
    if [[ "$HAD_OLD" -eq 1 ]]; then
        mv "$BACKUP_APP" "$APP" || true
    fi
    rm -rf "$NEW_APP"
    echo "Failed to replace ${APP}." >&2
    exit 1
fi
rm -rf "$BACKUP_APP"

open -n "$APP"
echo "TokenRail ${LATEST_VER} is installed and running (${APP})."
