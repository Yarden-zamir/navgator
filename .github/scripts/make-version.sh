#!/usr/bin/env bash
# Make a version of $SHA, the newest commit on main, unless there is nothing to
# release. Each argument is the name of a check that has to be green on it. One
# with a "?" at its end passed as far as the caller knows, and GitHub can show
# that a moment later. It must not have failed.
#
# The Mac and the browser build end in any order, and each starts this at its
# end. The first one finds the other check still open and leaves it to that.
set -euo pipefail

here="$(dirname "${BASH_SOURCE[0]}")"
# shellcheck source=release-tags.sh
. "$here/release-tags.sh"

if [ "$(git rev-parse HEAD)" != "$SHA" ]; then
    echo "main has a newer commit, which starts this again once it passed."
    exit 0
fi
# The website has its own way out: site.yml. This also stops at the commit of a
# version, which has no browser build of its own.
last="$(newest_release_tag)"
if [ -n "$last" ] && git diff --quiet "$last" HEAD -- . ':!site' ':!scripts/site-*'; then
    echo "Nothing but the website changed since $last."
    exit 0
fi

for wanted in "$@"; do
    check="${wanted%\?}"
    # A check can run again on the same commit, and the last run counts.
    state="$(CHECK="$check" gh api --method GET "repos/$GITHUB_REPOSITORY/commits/$SHA/check-runs" \
        -f check_name="$check" -f per_page=100 \
        --jq '[.check_runs[] | select(.name == env.CHECK)] | max_by(.id) | if . == null then "missing" else .conclusion // .status end')"
    case "$state" in
    success) ;;
    missing | queued | in_progress | waiting | requested | pending)
        if [ "$wanted" != "$check" ]; then continue; fi
        echo "\"$check\" has not ended yet ($state). It starts this again when it passes."
        exit 0
        ;;
    *)
        echo "\"$check\" did not pass ($state), so there is no version. Run it again to get one." >&2
        exit 1
        ;;
    esac
done
bash "$here/bump-version.sh" navgator
