#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 ReMeow contributors
# SPDX-License-Identifier: Apache-2.0

set -euo pipefail
binary=${1:?usage: bash tools/sign-macos-candidate.sh EXECUTABLE}
test -f "$binary"
for name in APPLE_CERTIFICATE_P12 APPLE_CERTIFICATE_PASSWORD APPLE_TEAM_ID APPLE_ID APPLE_APP_PASSWORD; do
    if [[ -z ${!name:-} ]]; then
        printf 'Missing macOS signing setting %s\n' "$name" >&2
        exit 1
    fi
done
[[ "$APPLE_TEAM_ID" =~ ^[A-Z0-9]{10}$ ]]

stage=$(mktemp -d)
keychain="$stage/remeow.keychain-db"
cleanup() {
    security delete-keychain "$keychain" >/dev/null 2>&1 || true
    rm -rf -- "$stage"
}
trap cleanup EXIT
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
printf '%s' "$APPLE_CERTIFICATE_P12" | base64 -D > "$stage/certificate.p12"
security import "$stage/certificate.p12" -k "$keychain" \
    -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign
rm -f -- "$stage/certificate.p12"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
identities=$(security find-identity -v -p codesigning "$keychain" |
    awk -v team="($APPLE_TEAM_ID)" '/Developer ID Application/ && index($0, team) { print $2 }')
if [[ ! "$identities" =~ ^[0-9A-Fa-f]{40}$ ]]; then
    printf 'Expected one Developer ID Application identity for the configured team\n' >&2
    exit 1
fi
codesign --force --options runtime --timestamp --keychain "$keychain" --sign "$identities" "$binary"
codesign --verify --strict \
    -R="anchor apple generic and certificate leaf[subject.OU] = \"$APPLE_TEAM_ID\" and certificate leaf[field.1.2.840.113635.100.6.1.13] exists" \
    "$binary"
ditto -c -k --keepParent "$binary" "$stage/notarize.zip"
xcrun notarytool submit "$stage/notarize.zip" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" \
    --password "$APPLE_APP_PASSWORD" --wait --timeout 30m --output-format json > "$stage/notary.json"
jq -e '.status == "Accepted"' "$stage/notary.json" >/dev/null
printf 'Apple notarization accepted\n'
