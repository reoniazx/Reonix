#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"
profile=${1:-release}
case "$profile" in
    debug) cargo build --package reonix --bin reonix ;;
    release) cargo build --release --package reonix --bin reonix ;;
    *) printf 'Usage: sh scripts/bundle-macos.sh [debug|release]\n' >&2; exit 2 ;;
esac

bundle_dir="$project_dir/target/$profile/Reonix.app"
mkdir -p "$bundle_dir/Contents/MacOS" "$bundle_dir/Contents/Resources"
cp "target/$profile/reonix" "$bundle_dir/Contents/MacOS/reonix"
cp packaging/Info.plist "$bundle_dir/Contents/Info.plist"
codesign --force --sign - "$bundle_dir"
printf '%s\n' "$bundle_dir"
