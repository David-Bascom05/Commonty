#!/usr/bin/env bash
# Offline production authorization of exact, independently validated bytes.
# app/sign-update.sh PACKAGE 0.N PLATFORM VALIDATION.json POLICY.json
set -euo pipefail
[ "$#" -eq 5 ] || { echo "usage: $0 PACKAGE 0.N PLATFORM VALIDATION.json POLICY.json" >&2; exit 2; }
package=$1
version=$2
platform=$3
bundle=$4
policy=$5
[[ $version =~ ^0\.[1-9][0-9]*$ ]] || { echo "the version is 0.N" >&2; exit 1; }
[[ $platform =~ ^[a-z0-9]+-[a-z0-9_]+$ ]] || { echo "invalid platform" >&2; exit 1; }
verifier=${COMMONTY_CI_VERIFIER:-commonty-ci-evidence}
"$verifier" verify-artifact "$policy" "$bundle" "app/$version.0/$platform" "$package"
keys=${COMMONTY_KEYS:-$HOME/.config/commonty-os/keys}
[ ! -e "$package.minisig" ] && [ ! -e "$package.sig" ] || { echo "a signature already exists" >&2; exit 1; }
# This key is not read until independent validation has succeeded.
printf -v comment 'timestamp:%s\tfile:%s\tversion:%s.0' "$(date +%s)" "$(basename "$package")" "$version"
echo | minisign -S -s <(base64 -d "$keys/app-update") -m "$package" -x "$package.minisig" \
  -t "$comment"
base64 -w0 "$package.minisig" > "$package.sig"
echo "validated and signed: $package" >&2
