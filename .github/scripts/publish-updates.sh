#!/usr/bin/env bash
# Publishes one release to the update host (Cloudflare R2), nidi style:
#
#   <bucket>/v<version>/<msi>   the update package
#   <bucket>/latest.json        the feed the app reads (plugins.updater)
#
# The .msi comes from the GitHub Release and is signed here with
# --app-version, so the signature binds the version (requireSignedVersion).
#
# Needs: RELEASE_TAG, R2_ACCOUNT_ID, R2_ACCESS_KEY_ID, R2_SECRET_ACCESS_KEY,
# R2_BUCKET, TAURI_SIGNING_PRIVATE_KEY, TAURI_SIGNING_PRIVATE_KEY_PASSWORD,
# GH_TOKEN. Optional: UPDATE_BASE_URL.
set -euo pipefail

base_url=${UPDATE_BASE_URL:-https://d4dps.marsdoo.com}
version=${RELEASE_TAG#v}
dir=$(mktemp -d)
win="D4DPS_${version}_x64_en-US.msi"

gh release download "$RELEASE_TAG" --repo "$GITHUB_REPOSITORY" --dir "$dir" --pattern "$win"

# The key is one base64 line; accept the decoded two-line text too and
# restore dropped '=' padding. Never prints key material.
key=$(printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" | tr -d '[:space:]')
if printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" | head -n1 | grep -q '^untrusted comment:'; then
  key=$(printf '%s\n' "$TAURI_SIGNING_PRIVATE_KEY" | base64 -w0)
fi
while (( ${#key} % 4 )); do key+='='; done
if ! printf '%s' "$key" | base64 -d 2>/dev/null | head -n1 | grep -q '^untrusted comment:'; then
  echo "::error::TAURI_SIGNING_PRIVATE_KEY is not a valid Tauri signing key (${#key} chars)."
  exit 1
fi
export TAURI_SIGNING_PRIVATE_KEY=$key

npx --yes @tauri-apps/cli@2.12.6 signer sign --app-version "$version" "$dir/$win" >/dev/null

python3 - "$dir" "$version" "$base_url" "$win" <<'PY'
import json, sys, datetime, pathlib
d, version, base, win = sys.argv[1:]
d = pathlib.Path(d)
entry = {"url": f"{base}/v{version}/{win}", "signature": (d / f"{win}.sig").read_text().strip()}
feed = {
    "version": version,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"windows-x86_64": entry, "windows-x86_64-msi": entry},
}
(d / "latest.json").write_text(json.dumps(feed, indent=2) + "\n")
PY

export AWS_ACCESS_KEY_ID=$R2_ACCESS_KEY_ID
export AWS_SECRET_ACCESS_KEY=$R2_SECRET_ACCESS_KEY
export AWS_DEFAULT_REGION=auto
export AWS_REQUEST_CHECKSUM_CALCULATION=when_required
export AWS_RESPONSE_CHECKSUM_VALIDATION=when_required
s3() { aws s3 --endpoint-url "https://${R2_ACCOUNT_ID}.r2.cloudflarestorage.com" "$@"; }

# Package first, feed last, so the feed never points at a missing file.
s3 cp "$dir/$win" "s3://$R2_BUCKET/v$version/$win" --no-progress
s3 cp "$dir/latest.json" "s3://$R2_BUCKET/latest.json" --no-progress \
  --content-type application/json --cache-control "no-cache"

echo "Published v$version: $base_url/latest.json"
cat "$dir/latest.json"
