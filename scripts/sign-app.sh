#!/usr/bin/env bash
# Sign an app with a certificate that exists only on this Mac. It is free.
#
#   scripts/sign-app.sh --make     make the certificate, once
#   scripts/sign-app.sh <app>      sign with it, or ad hoc when there is none
#
# macOS remembers what the user allowed an app by its signature. An ad-hoc one
# is another one after each build, so macOS forgets the answer. With the same
# certificate it stays the same app. Nobody else trusts this certificate, and a
# program of yours that reads the key can pass for Navgator: it is as safe as
# your own account, and no more.
set -euo pipefail

name="Navgator on this Mac"
folder="$HOME/Library/Application Support/navgator-signing"
keychain="$folder/navgator.keychain-db"
secret="$folder/password"

unlocked() { security unlock-keychain -p "$(cat "$secret")" "$keychain"; }

if [ "${1-}" = --make ]; then
    [ ! -f "$keychain" ] || {
        echo "There is one already: $keychain"
        exit 0
    }
    umask 077
    mkdir -p "$folder"
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    # Only this script opens the keychain, so nobody has to know its password.
    /usr/bin/uuidgen >"$secret"
    /usr/bin/openssl req -x509 -newkey rsa:2048 -sha256 -days 7300 -nodes -subj "/CN=$name" \
        -addext basicConstraints=critical,CA:false -addext keyUsage=critical,digitalSignature \
        -addext extendedKeyUsage=critical,codeSigning \
        -keyout "$work/key.pem" -out "$work/cert.pem" 2>/dev/null
    security create-keychain -p "$(cat "$secret")" "$keychain"
    security set-keychain-settings "$keychain"
    unlocked
    security import "$work/key.pem" -k "$keychain" -T /usr/bin/codesign >/dev/null
    security import "$work/cert.pem" -k "$keychain" >/dev/null
    # Without it, macOS asks at each use.
    security set-key-partition-list -S apple-tool:,apple: -s -k "$(cat "$secret")" "$keychain" >/dev/null
    echo "Made the certificate \"$name\". Navgator asks for its permissions once more, and then never again."
    exit 0
fi

app="${1:?an app, or --make}"
if [ -n "${NAVGATOR_SIGN_IDENTITY:-}" ]; then
    /usr/bin/codesign --force --sign "$NAVGATOR_SIGN_IDENTITY" "$app"
    exit 0
fi
if [ ! -f "$keychain" ]; then
    /usr/bin/codesign --force --sign - "$app"
    exit 0
fi
# codesign finds a certificate only in the keychains of the list. It gets the
# old list back, whatever happens.
list=()
while IFS= read -r line; do
    line="${line#"${line%%[![:space:]]*}"}"
    line="${line%\"}"
    list+=("${line#\"}")
done < <(security list-keychains -d user)
trap 'security list-keychains -d user -s "${list[@]}"' EXIT
unlocked
security list-keychains -d user -s "${list[@]}" "$keychain"
/usr/bin/codesign --force --timestamp=none --sign "$name" --keychain "$keychain" "$app"
