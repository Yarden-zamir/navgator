#!/usr/bin/env bash
# Print release notes for $1 (a tag): every commit since the previous tag.
set -euo pipefail

tag="${1:?tag required}"
# shellcheck source=release-tags.sh
. "$(dirname "${BASH_SOURCE[0]}")/release-tags.sh"
is_release_tag "$tag" || {
    echo "The tag \"$tag\" is no release." >&2
    exit 1
}

# The release immediately below $tag, or empty when $tag is the first one.
previous_tag="$(release_tags | awk -v tag="$tag" 'found == 1 { print; found = 2 } $0 == tag { found = 1 }')"

if [ -n "$previous_tag" ]; then
    range="${previous_tag}..${tag}"
else
    range="$tag"
fi

echo "## Changelog"
echo
if [ -n "$previous_tag" ]; then
    echo "Changes since ${previous_tag}."
    echo
fi
for commit in $(git rev-list --reverse "$range"); do
    short="$(git rev-parse --short "$commit")"
    subject="$(git log -1 --format=%s "$commit")"
    body="$(git log -1 --format=%b "$commit")"
    echo "- ${short} ${subject}"
    if [ -n "$body" ]; then
        while IFS= read -r line; do
            if [ -n "$line" ]; then
                echo "  ${line}"
            fi
        done <<<"$body"
    fi
done
