#!/usr/bin/env bash
# Publish the release of $1 (a tag) with the files that follow, or finish one
# that stopped half way. A file that is there stays, because somebody can have
# it already. The release is public only once all of them are there.
set -euo pipefail

tag="${1:?tag required}"
shift
here="$(dirname "${BASH_SOURCE[0]}")"
# shellcheck source=release-tags.sh
. "$here/release-tags.sh"
check_release_tag "$tag"

# Not `gh release view`: it also fails when GitHub does not answer.
releases="$(gh release list --limit 1000 --json tagName,isDraft,isPrerelease,isLatest)"
state="$(jq -r --arg tag "$tag" \
    '.[] | select(.tagName == $tag) | if .isDraft or .isPrerelease then "unfinished" else "public" end' <<<"$releases")"
latest="$(jq -r '.[] | select(.isLatest) | .tagName' <<<"$releases")"
# Finishing an old release must not take the place of a newer one.
is_latest=true
if [ -n "$latest" ] && [ "$(printf '%s\n%s\n' "${latest#v}" "${tag#v}" | sort -V | tail -n1)" != "${tag#v}" ]; then
    is_latest=false
fi

# macOS ignores TMPDIR without a name.
notes="$(mktemp "${TMPDIR:-/tmp}/notes.XXXXXX")"
trap 'rm -f "$notes"' EXIT
bash "$here/release-notes.sh" "$tag" >"$notes"

if [ -z "$state" ]; then
    gh release create "$tag" "$@" --title "$tag" --notes-file "$notes" --latest="$is_latest"
    exit 0
fi

# An upload that broke leaves a file in another state.
have="$(gh release view "$tag" --json assets --jq '.assets[] | select(.state == "uploaded") | .name')"
missing=()
for file in "$@"; do
    grep -qxF -- "$(basename "$file")" <<<"$have" || missing+=("$file")
done
if [ ${#missing[@]} -gt 0 ]; then
    echo "Release $tag lacks ${missing[*]}."
    gh release upload "$tag" "${missing[@]}" --clobber
fi
if [ "$state" = unfinished ]; then
    gh release edit "$tag" --draft=false --prerelease=false --latest="$is_latest" --notes-file "$notes"
fi
echo "Release $tag has all its files."
