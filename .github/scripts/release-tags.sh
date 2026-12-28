# Which tags are releases: vMAJOR.MINOR.PATCH and no others. Source this.

is_release_tag() {
    [[ "$1" =~ ^v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$ ]]
}

# All of them, the newest first.
release_tags() {
    local tag
    git tag --list 'v*' --sort=-v:refname | while IFS= read -r tag; do
        if is_release_tag "$tag"; then echo "$tag"; fi
    done
}

# The newest one, or empty when there is none.
newest_release_tag() {
    release_tags | sed -n 1p
}

# True when the version $1 is newer than $2.
version_gt() {
    [ "$1" != "$2" ] && [ "$(printf '%s\n%s\n' "$1" "$2" | sort -V | tail -n1)" = "$1" ]
}

manifest_version() {
    awk -F '"' '/^version =/ { print $2; exit }' "${1:-Cargo.toml}"
}

# Fails for a tag that must not become the release of this checkout.
check_release_tag() {
    if ! is_release_tag "$1"; then
        echo "The tag \"$1\" is no release. Those are called vMAJOR.MINOR.PATCH." >&2
        return 1
    fi
    if [ "$1" != "v$(manifest_version)" ]; then
        echo "The tag is $1, but Cargo.toml says $(manifest_version)." >&2
        return 1
    fi
}
