#!/usr/bin/env bash
# Collects one GitHub Release's .msi and portable .exe into dist/ for the shared publish step
# (the marsderp/packages action). With the signing
# key it also signs the .msi for the in-app updater, with --app-version so
# the signature binds the version (requireSignedVersion), and writes
# dist/latest.json. Without the key there is no feed and the app's updater
# stays off (empty plugins.updater.pubkey).
#
# Needs: RELEASE_TAG, GH_TOKEN. Optional: TAURI_SIGNING_PRIVATE_KEY,
# TAURI_SIGNING_PRIVATE_KEY_PASSWORD. Writes msi=<file> to GITHUB_OUTPUT.
set -euo pipefail

version=${RELEASE_TAG#v}
win="D4DPS_${version}_x64_en-US.msi"
exe="D4DPS_${version}_x64_portable.exe"
mkdir -p dist
gh release download "$RELEASE_TAG" --repo "$GITHUB_REPOSITORY" --dir dist --pattern "$win" --clobber
gh release download "$RELEASE_TAG" --repo "$GITHUB_REPOSITORY" --dir dist --pattern "$exe" --clobber
echo "msi=$win" >> "${GITHUB_OUTPUT:-/dev/null}"
echo "portable=$exe" >> "${GITHUB_OUTPUT:-/dev/null}"

if [ -z "${TAURI_SIGNING_PRIVATE_KEY:-}" ]; then
  echo "::notice::TAURI_SIGNING_PRIVATE_KEY is not set: no update feed, Scoop only."
  exit 0
fi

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
npx --yes @tauri-apps/cli@2.12.6 signer sign --app-version "$version" "dist/$win" >/dev/null
npx --yes @tauri-apps/cli@2.12.6 signer sign --app-version "$version" "dist/$exe" >/dev/null

# Bare file names: the publish step turns them into release URLs.
python3 - "$version" "$win" "$exe" <<'PY'
import json, sys, datetime, pathlib
version, win, exe = sys.argv[1:]
sig = lambda f: pathlib.Path(f"dist/{f}.sig").read_text().strip()
entry = {"url": win, "signature": sig(win)}
# The portable exe asks for this key (updater target), installed copies for
# the two above.
portable = {"url": exe, "signature": sig(exe)}
feed = {
    "version": version,
    "pub_date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
    "platforms": {"windows-x86_64": entry, "windows-x86_64-msi": entry, "windows-x86_64-portable": portable},
}
pathlib.Path("dist/latest.json").write_text(json.dumps(feed, indent=2) + "\n")
PY
cat dist/latest.json
