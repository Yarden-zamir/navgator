#!/usr/bin/env bash
# Build navgator-app and install it as Navgator.app.
#
#   scripts/install-app.sh            install to /Applications and start it
#   scripts/install-app.sh --login    also start it at every login
#   scripts/install-app.sh --no-start only install
#   scripts/install-app.sh --bundle <folder>
#                                     only build Navgator.app into the folder
#
# The app is built and signed on this Mac, so macOS shows no download warning.
# macOS ties folder permissions to the signature. The default ad-hoc signature
# changes with every build, so macOS asks again after an update. To keep the
# answers, run `scripts/sign-app.sh --make` once: it makes a free certificate
# for this Mac. NAVGATOR_SIGN_IDENTITY names another one.
# Set NAVGATOR_APP_DIR to install to another folder.
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
app_dir="${NAVGATOR_APP_DIR:-/Applications}"
login=false
start=true
bundle_to=
while [ $# -gt 0 ]; do
    case "$1" in
    --bundle)
        bundle_to="$(cd "${2:?--bundle needs a folder}" && pwd -P)"
        shift
        ;;
    --login) login=true ;;
    --no-start) start=false ;;
    *)
        echo "unknown option: $1" >&2
        exit 2
        ;;
    esac
    shift
done

[ "$(uname -s)" = Darwin ] || {
    echo "navgator-app needs macOS" >&2
    exit 1
}

cd "$root"
cargo build --release --package navgator-app
binary="$(cargo metadata --format-version 1 --no-deps | /usr/bin/plutil -extract target_directory raw -o - -)/release/navgator-app"
# shellcheck source=../.github/scripts/release-tags.sh
. .github/scripts/release-tags.sh
version="$(manifest_version)"

stage="$(mktemp -d "${TMPDIR:-/tmp}/navgator-app.XXXXXX")"
trap 'rm -rf "$stage"' EXIT
bundle="$stage/Navgator.app"
mkdir -p "$bundle/Contents/MacOS" "$bundle/Contents/Resources"
cp "$binary" "$bundle/Contents/MacOS/navgator-app"
cp launcher/app/assets/Navgator.icns "$bundle/Contents/Resources/Navgator.icns"
cat >"$bundle/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleIdentifier</key><string>com.yarden-zamir.navgator</string>
  <key>CFBundleName</key><string>Navgator</string>
  <key>CFBundleExecutable</key><string>navgator-app</string>
  <key>CFBundleIconFile</key><string>Navgator</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>NSAppTransportSecurity</key>
  <dict>
    <key>NSAllowsArbitraryLoadsInWebContent</key><true/>
    <key>NSAllowsLocalNetworking</key><true/>
  </dict>
  <key>LSUIElement</key><true/>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
scripts/sign-app.sh "$bundle"

if [ -n "$bundle_to" ]; then
    rm -rf "$bundle_to/Navgator.app"
    mv "$bundle" "$bundle_to/Navgator.app"
    echo "Built $bundle_to/Navgator.app ($version)"
    exit 0
fi

target="$app_dir/Navgator.app"
if [ -x "$target/Contents/MacOS/navgator-app" ]; then
    # Another copy, such as one with other settings, is none of our business.
    runs() {
        local running
        while read -r running; do
            [ "$running" -ef "$target/Contents/MacOS/navgator-app" ] && return
        done < <(pgrep -x -U "$UID" navgator-app | xargs -n1 ps -o comm= -p)
        return 1
    }
    # A broken app cannot answer, and an update is what repairs it.
    "$target/Contents/MacOS/navgator-app" quit || true
    # Quit waits for a running create or git task.
    for ((i = 0; i < 120; i++)); do
        runs || break
        [ "$i" != 10 ] || echo "Waiting for Navgator to finish its work..."
        sleep 0.5
    done
    if runs; then
        echo "Navgator still runs. Quit it, then run this again." >&2
        exit 1
    fi
fi
mkdir -p "$app_dir"
rm -rf "$target"
mv "$bundle" "$target"
echo "Installed $target ($version)"

agent="$HOME/Library/LaunchAgents/com.yarden-zamir.navgator.plist"
if $login; then
    mkdir -p "$(dirname "$agent")"
    # plutil writes the XML, so the folder can have any name. The old file stays
    # until the new one is whole.
    new="$stage/agent.plist"
    /usr/bin/plutil -create xml1 "$new"
    /usr/bin/plutil -insert Label -string com.yarden-zamir.navgator "$new"
    /usr/bin/plutil -insert ProgramArguments -array "$new"
    for word in /usr/bin/open -g "$target" --args start; do
        /usr/bin/plutil -insert ProgramArguments -string "$word" -append "$new"
    done
    /usr/bin/plutil -insert RunAtLoad -bool true "$new"
    /usr/bin/plutil -insert LimitLoadToSessionType -string Aqua "$new"
    mv "$new" "$agent"
    echo "Starts at login: $agent"
fi
if $start; then
    /usr/bin/open "$target"
fi
