#!/usr/bin/env bash
# Builds dist/DopeDB.app and dist/DopeDB-macos-arm64.dmg.
#
# On its own it signs them for this computer only. With APPLE_SIGNING_IDENTITY it signs
# them for everybody and has Apple notarize them, which also needs APPLE_API_KEY_PATH,
# APPLE_API_KEY and APPLE_API_ISSUER.
set -euo pipefail
cd "$(dirname "$0")/.."

identity="${APPLE_SIGNING_IDENTITY:-}"
app=dist/DopeDB.app
image=dist/DopeDB-macos-arm64.dmg

if [[ "$(uname -m)" != arm64 ]]; then
  echo "DopeDB for macOS is built on a Mac with Apple silicon." >&2
  exit 1
fi

sign() {
  if [[ -n "$identity" ]]; then
    codesign --force --options runtime --timestamp --sign "$identity" "$@"
  else
    codesign --force --sign - "$@"
  fi
}

# Has Apple check a file, and stops unless it is accepted.
notarize() {
  local answer status
  answer="$(xcrun notarytool submit "$1" \
    --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" \
    --wait --timeout 20m --output-format json)"
  status="$(plutil -extract status raw -o - - <<<"$answer")"
  if [[ "$status" != Accepted ]]; then
    echo "Apple did not accept $1: $answer" >&2
    exit 1
  fi
}

# Attaches Apple's answer to the file. It can take a moment to arrive.
staple() {
  local wait
  for wait in 5 10 20 40 0; do
    if xcrun stapler staple "$1"; then return; fi
    sleep "$wait"
  done
  echo "Apple's ticket for $1 did not arrive." >&2
  exit 1
}

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
cargo build --release --locked -p dopedb-app -p dopedb-cli
built="${CARGO_TARGET_DIR:-target}/release"

rm -rf "$app" "$image" dist/disk
mkdir -p "$app/Contents/MacOS" "$app/Contents/Helpers" "$app/Contents/Resources/ko.lproj"
sed "s/@VERSION@/$version/" packaging/Info.plist > "$app/Contents/Info.plist"
echo 'NSLocalNetworkUsageDescription = "로컬 네트워크에 있는, 직접 추가한 DB에 연결합니다.";' \
  > "$app/Contents/Resources/ko.lproj/InfoPlist.strings"
cp assets/brand/icon.icns "$app/Contents/Resources/"
python3 packaging/licenses.py aarch64-apple-darwin "$app/Contents/Resources/Licenses.txt"
cp "$built/dopedb-app" "$app/Contents/MacOS/"
# What AI tools start. The app looks for it here.
cp "$built/dopedb" "$app/Contents/Helpers/"

sign --identifier dev.dopedb.desktop.cli "$app/Contents/Helpers/dopedb"
sign "$app"
codesign --verify --strict --deep "$app"
if [[ -n "$identity" ]]; then
  ditto -c -k --keepParent "$app" dist/DopeDB.zip
  notarize dist/DopeDB.zip
  rm dist/DopeDB.zip
  staple "$app"
fi

mkdir dist/disk
ditto "$app" dist/disk/DopeDB.app
ln -s /Applications dist/disk/Applications
hdiutil create -quiet -volname DopeDB -srcfolder dist/disk -format UDZO "$image"
rm -rf dist/disk
if [[ -n "$identity" ]]; then
  sign "$image"
  notarize "$image"
  staple "$image"
  # What a computer that downloads it will ask.
  spctl --assess --type execute "$app"
  spctl --assess --type open --context context:primary-signature "$image"
fi
echo "$image is DopeDB $version."
