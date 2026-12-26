#!/usr/bin/env bash
# Attach the original tested archives. Never move a tag or replace an asset.
set -euo pipefail

linux=x86_64-unknown-linux-gnu
windows=x86_64-pc-windows-msvc
if [[ -z "$VERSION" ]]; then
  # Recovery uses an earlier successful build whose version can differ from Cargo.toml.
  files=(release-builds/get-hired-"$linux"/get-hired-*-"$linux".tar.gz)
  test "${#files[@]}" = 1
  VERSION=${files[0]##*/get-hired-}
  VERSION=${VERSION%-"$linux".tar.gz}
fi
[[ "$VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
tag="v$VERSION"
assets=()
for platform in "$linux.tar.gz" "$windows.zip"; do
  folder="release-builds/get-hired-${platform%%.*}"
  archive="get-hired-$VERSION-$platform"
  # Windows writes CRLF. Check the expected archive, never a path supplied by the sidecar.
  expected=$(tr -d '\r' < "$folder/$archive.sha256")
  actual=$(cd "$folder" && sha256sum "$archive")
  if [[ "$actual" != "$expected" ]]; then
    echo "::error::Checksum mismatch for $archive"
    exit 1
  fi
  assets+=("$folder/$archive" "$folder/$archive.sha256")
done

if git show-ref --verify --quiet "refs/tags/$tag"; then
  test "$(git rev-parse "refs/tags/$tag^{commit}")" = "$SOURCE_COMMIT" || {
    echo "::error::$tag already points at another commit"
    exit 1
  }
else
  [[ "$GITHUB_EVENT_NAME" == push && "$GITHUB_REF" == refs/heads/master ]]
  gh api -X POST "repos/$GITHUB_REPOSITORY/git/refs" -f ref="refs/tags/$tag" -f sha="$SOURCE_COMMIT"
fi

if release=$(gh release view "$tag" --json isDraft,assets); then
  # A previous attempt may have stopped partway through the upload.
  tmp=$(mktemp -d)
  for file in "${assets[@]}"; do
    name=${file##*/}
    if jq -e --arg name "$name" '.assets | any(.name == $name)' <<< "$release" >/dev/null; then
      gh release download "$tag" --pattern "$name" --dir "$tmp"
      cmp "$file" "$tmp/$name"
    else
      test "$(jq -r .isDraft <<< "$release")" = true
      gh release upload "$tag" "$file"
    fi
  done
  if [[ "$(jq -r .isDraft <<< "$release")" == false ]]; then
    echo "Verified existing release $tag"
    exit 0
  fi
else
  gh release create "$tag" --verify-tag --draft --generate-notes --title "Get Hired $tag" \
    --notes "Install with \`npm install -g get-hired@$VERSION\` or download the Linux or Windows x64 archive and its SHA-256 checksum below." \
    "${assets[@]}"
fi
if [[ "$DRAFT" != true ]]; then
  gh release edit "$tag" --draft=false
fi
