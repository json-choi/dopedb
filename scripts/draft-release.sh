#!/usr/bin/env bash
# Tags the pushed head of main and opens the draft release that the release workflow
# fills. Only the owner runs it, and only to release. See docs/RELEASE.md.
set -euo pipefail
cd "$(dirname "$0")/.."

readonly repository=json-choi/dopedb

stop() {
  echo "$1" >&2
  exit 1
}

version="$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)"
readonly version tag="app-v$version"

[[ "${1:-}" != -- ]] || shift
[[ $# == 0 || "$*" == "$version" ]] || stop "Cargo.toml says $version."
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || stop "$version is not a stable version."
[[ "$(git branch --show-current)" == main ]] || stop "Releases are made from main."
[[ -z "$(git status --porcelain)" ]] || stop "There are uncommitted changes."
cargo metadata --locked --format-version 1 > /dev/null || stop "Cargo.lock is out of date."
git fetch origin main --tags
[[ "$(git rev-parse HEAD)" == "$(git rev-parse origin/main)" ]] || stop "main is not pushed."
! git show-ref --verify --quiet "refs/tags/$tag" || stop "$tag already exists."

notes="$(mktemp)"
trap 'rm -f "$notes"' EXIT
download="https://github.com/$repository/releases/download/$tag"
cat > "$notes" <<END
| | |
| --- | --- |
| macOS 15 or later, Apple silicon | [DopeDB-macos-arm64.dmg]($download/DopeDB-macos-arm64.dmg) |
| Windows 10 or later, x64 | [DopeDB-windows-x64-setup.exe]($download/DopeDB-windows-x64-setup.exe) |

The macOS app is signed and notarized. The Windows installer is not code-signed, so
SmartScreen may ask before it runs.
END

bash scripts/with-repository-owner-identity.sh git tag -a "$tag" -m "DopeDB $version"
bash scripts/with-gh-owner.sh git push origin "refs/tags/$tag"
bash scripts/with-gh-owner.sh gh release create "$tag" --repo "$repository" --verify-tag \
  --draft --title "DopeDB $version" --notes-file "$notes" \
  || stop "The tag is pushed but the draft is missing. Create it before approving the build."
echo "Look at the draft and the commit, then approve the stable-release environment."
