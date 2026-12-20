#!/usr/bin/env bash
# Points the Scoop manifest (bucket/d4dps.json in the bucket repo) at one
# release: version, .msi URL on the update host, and its sha256. Adds the
# manifest from packaging/scoop/d4dps.json on the first release.
#
# Needs: RELEASE_TAG, SCOOP_BUCKET_TOKEN (fine-grained PAT, Contents: read
# and write on the bucket repo). Optional: SCOOP_BUCKET_REPO (default
# marsderp/scoop-bucket), UPDATE_BASE_URL.
set -euo pipefail

base_url=${UPDATE_BASE_URL:-https://d4dps.marsdoo.com}
repo=${SCOOP_BUCKET_REPO:-marsderp/scoop-bucket}
version=${RELEASE_TAG#v}
dir=$(mktemp -d)

url="$base_url/v$version/D4DPS_${version}_x64_en-US.msi"
curl -fsSL --retry 3 -o "$dir/d4dps.msi" "$url"
sha=$(sha256sum "$dir/d4dps.msi" | cut -d' ' -f1)
echo "$url"
echo "sha256 $sha"

git clone -q --depth 1 "https://x-access-token:${SCOOP_BUCKET_TOKEN}@github.com/${repo}.git" "$dir/bucket"
manifest="$dir/bucket/bucket/d4dps.json"
if [ ! -f "$manifest" ]; then
  mkdir -p "$(dirname "$manifest")"
  cp packaging/scoop/d4dps.json "$manifest"
  (cd "$dir/bucket" && git add bucket/d4dps.json)
fi

# '#/dl.msi_' makes Scoop download the .msi without extracting it, so the
# installer script can run it with msiexec.
python3 - "$manifest" "$version" "$url#/dl.msi_" "$sha" <<'PY'
import json, sys
path, version, url, sha = sys.argv[1:]
with open(path, encoding="utf-8") as f:
    m = json.load(f)
m["version"] = version
m["architecture"]["64bit"]["url"] = url
m["architecture"]["64bit"]["hash"] = sha
with open(path, "w", encoding="utf-8", newline="\n") as f:
    json.dump(m, f, indent=4, ensure_ascii=False)
    f.write("\n")
PY

cd "$dir/bucket"
if git diff --quiet HEAD; then
  echo "Manifest already at $version."
  exit 0
fi
git -c user.name="github-actions[bot]" -c user.email="41898282+github-actions[bot]@users.noreply.github.com" \
  commit -q -am "d4dps $version"
git push -q origin HEAD
echo "Manifest updated to $version in $repo."
