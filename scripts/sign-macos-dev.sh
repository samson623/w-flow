#!/bin/sh
set -eu

if [ "$#" -ne 1 ]; then
  echo "usage: sign-macos-dev.sh <VoiceFlow Desktop.app>" >&2
  exit 2
fi

app_path=$1
requirement='=designated => identifier "com.darrenmoore.voiceflowdesktop"'

codesign \
  --force \
  --deep \
  --sign - \
  --requirements "$requirement" \
  --entitlements "$(dirname "$0")/../src-tauri/Entitlements.plist" \
  "$app_path"

codesign --verify --deep --strict --verbose=2 "$app_path"
codesign -dr - "$app_path"
