#!/usr/bin/env bash
# Offline checks for scripts/github_release.sh. All gh calls use local fixtures.
set -euo pipefail
script=$(realpath "$(dirname "$0")/github_release.sh")
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
cd "$tmp"
git init -q
git -c user.name=CI -c user.email=ci@example.com commit -qm fixture --allow-empty
export SOURCE_COMMIT GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/master
export GITHUB_REPOSITORY=owner/repo VERSION=1.2.3 DRAFT=false
SOURCE_COMMIT=$(git rev-parse HEAD)
for platform in x86_64-unknown-linux-gnu.tar.gz x86_64-pc-windows-msvc.zip; do
  dir="release-builds/get-hired-${platform%%.*}"
  mkdir -p "$dir"
  file="get-hired-$VERSION-$platform"
  echo "$platform" > "$dir/$file"
  (cd "$dir" && sha256sum "$file" > "$file.sha256")
done
sed -i 's/$/\r/' release-builds/*/*.zip.sha256

gh() {
  echo "$*" >> calls
  case "$1 $2" in
    "api -X") git tag v1.2.3 "$SOURCE_COMMIT" ;;
    "release view") test -f release.json && cat release.json ;;
    "release create")
      [[ "$*" == *"--draft"* && "$*" == *"--generate-notes"* ]]
      mkdir assets
      for arg in "$@"; do
        if [[ -f "$arg" ]]; then cp "$arg" assets/; fi
      done
      ;;
    "release download") cp "assets/$5" "$7/" ;;
    "release edit") test "$4" = --draft=false ;;
    *) return 1 ;;
  esac
}
export -f gh

bash "$script"
files=(assets/*)
test "${#files[@]}" = 4
grep -q '^release edit v1.2.3 --draft=false' calls

# Recovery derives the version from the original artifacts and reuses identical downloads.
export VERSION='' GITHUB_EVENT_NAME=workflow_dispatch
jq -n --args '{isDraft:false,assets:[$ARGS.positional[] | {name: .}]}' "${files[@]##*/}" > release.json
: > calls
bash "$script"
test "$(grep -c '^release download' calls)" = 4
if grep -Eq '^api|^release (create|edit|upload)' calls; then exit 1; fi

# No changes may be made on a mismatched tag or checksum.
: > calls
if SOURCE_COMMIT=wrong bash "$script" > error.log; then exit 1; fi
grep -q "another commit" error.log
echo corrupt >> release-builds/*/*.zip
if bash "$script" > error.log; then exit 1; fi
grep -q "Checksum mismatch" error.log
test ! -s calls
echo 'PASS GitHub archive checks, tagging, publication and retry'
