#!/bin/sh
# Releases Surge Pilot on Apple Silicon macOS:
#   scripts/release.sh <version> [notes.md]
set -eu
cd "$(dirname "$0")/.."

if [ $# -lt 1 ] || [ $# -gt 2 ]; then
  echo "Usage: scripts/release.sh <version> [notes.md]" >&2
  exit 1
fi

version="$1"
notes_file="${2:-}"
tag="v$version"

if [ "$(uname -s)" != "Darwin" ] || [ "$(uname -m)" != "arm64" ]; then
  echo "Error: release.sh must run on Apple Silicon macOS." >&2
  exit 1
fi

branch="$(git branch --show-current)"
if [ "$branch" != "main" ]; then
  echo "Error: must be on main branch (current: $branch)." >&2
  exit 1
fi

if [ -n "$(git status --porcelain)" ]; then
  echo "Error: working tree is not clean." >&2
  exit 1
fi

cargo_version="$(grep -m1 '^version = ' Cargo.toml | cut -d'"' -f2)"
if [ "$cargo_version" != "$version" ]; then
  echo "Error: Cargo.toml version is $cargo_version, expected $version." >&2
  exit 1
fi

lock_version="$(awk '/^name = "surge-pilot"$/{getline; gsub(/version = "|"/, ""); print; exit}' Cargo.lock)"
if [ "$lock_version" != "$version" ]; then
  echo "Error: Cargo.lock surge-pilot version is $lock_version, expected $version." >&2
  exit 1
fi

if [ -n "$notes_file" ] && [ ! -f "$notes_file" ]; then
  echo "Error: notes file not found: $notes_file" >&2
  exit 1
fi

echo "==> Running cargo test --locked"
cargo test --locked

echo "==> Building DMG"
dmg="$(scripts/build-dmg.sh)"
sha="$(shasum -a 256 "$dmg" | awk '{print $1}')"
echo "DMG: $dmg"
echo "SHA256: $sha"

if git rev-parse "$tag" >/dev/null 2>&1; then
  echo "==> Tag $tag already exists locally"
else
  echo "==> Creating and pushing tag $tag"
  git tag "$tag"
  git push origin "$tag"
fi

echo "==> Creating GitHub Release $tag"
if [ -n "$notes_file" ]; then
  gh release create "$tag" "$dmg" --title "Surge Pilot $tag" --notes-file "$notes_file"
else
  gh release create "$tag" "$dmg" --title "Surge Pilot $tag" --generate-notes
fi

echo "==> Updating B1anker/homebrew-tap"
tap_dir="$(brew --repo b1anker/tap 2>/dev/null || true)"
cleanup_tap=0
if [ -z "$tap_dir" ] || [ ! -d "$tap_dir/.git" ]; then
  tap_dir="$(mktemp -d "${TMPDIR:-/tmp}/homebrew-tap.XXXXXX")"
  cleanup_tap=1
  gh repo clone B1anker/homebrew-tap "$tap_dir"
else
  git -C "$tap_dir" pull --ff-only
fi

cask="$tap_dir/Casks/surge-pilot.rb"
VERSION="$version" SHA256="$sha" perl -i -pe '
  s/^(\s*version\s+)"[^"]*"/$1"$ENV{VERSION}"/;
  s/^(\s*sha256\s+)"[^"]*"/$1"$ENV{SHA256}"/;
' "$cask"

if [ -n "$(git -C "$tap_dir" status --porcelain)" ]; then
  git -C "$tap_dir" add Casks/surge-pilot.rb
  git -C "$tap_dir" commit -m "Update surge-pilot to $tag"
  git -C "$tap_dir" push
fi

if [ "$cleanup_tap" -eq 1 ]; then
  rm -rf "$tap_dir"
fi

echo "==> Upgrading local Homebrew cask"
brew update
if brew list --cask b1anker/tap/surge-pilot >/dev/null 2>&1; then
  brew upgrade --cask b1anker/tap/surge-pilot
else
  brew install --cask b1anker/tap/surge-pilot
fi

installed_version="$(defaults read "/Applications/Surge Pilot.app/Contents/Info.plist" CFBundleShortVersionString)"
echo "==> Installed version: $installed_version"
if [ "$installed_version" != "$version" ]; then
  echo "Warning: expected $version, got $installed_version. Try: brew reinstall --cask b1anker/tap/surge-pilot" >&2
  exit 1
fi
