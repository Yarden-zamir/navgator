#!/bin/bash
# Checks or builds one commit on a Mac of the owner. kitshn starts it (kitshn.recipe.ts), and GitHub Actions does the
# same work when no Mac can.
#
#   scripts/mac-build.sh checks    format, lints and all tests, also those of the app, which GitHub cannot run
#   scripts/mac-build.sh release   the command and the app, into dist/ of the checkout
#
# People work on the same Mac. So the build gets an empty home, a Rust of its own, and a fence of macOS (`profile`
# below): it cannot read the home of the owner or their keychain, or talk to other programs, and only the step that gets
# the packages reaches the internet. That stops code that goes
# wrong, such as a bad dependency, and not a person: whoever can push a branch here can also change this script.
# The bash 3.2 of macOS runs it.
set -euo pipefail
# Bash reads a script while it runs, and the build can write to this file. So it reads all of it first.
{
mode="${1:?checks or release}"
case "$mode" in checks | release) ;; *) echo "checks or release, not $mode" >&2; exit 2 ;; esac
cd "$(dirname "$0")/.."
checkout="$(pwd -P)"
# All that this makes for a tag gets public. By hand, there is no tag and nothing goes up.
if [ "$mode" = release ] && [ -n "${KITSHN_TAG:-}" ]; then
    . .github/scripts/release-tags.sh
    check_release_tag "$KITSHN_TAG"
fi
home="$(cd "$HOME" && pwd -P)"
# Releases have a cache of their own, so that nothing of a branch gets into them. All branches share the other one.
shared="$home/Library/Caches/navgator-build"
cache="$shared/$mode"
mkdir -p "$cache"

# Exit 75 gives the commit to GitHub. kitshn shows what the file $KITSHN_WHY says.
not_here() {
    echo "Not on this Mac: $1"
    echo "$1" >"${KITSHN_WHY:-/dev/null}"
    exit 75
}
# They bring new packages of strangers, which nobody here has read.
case "${KITSHN_EVENT_JSON:-}" in
*'"author":"dependabot[bot]"'*) not_here "Pull requests of Dependabot run at GitHub." ;;
esac
[ "$(uname -m)" = arm64 ] || not_here "It has no Apple chip."
# This can also change while it waits.
on_power() {
    local battery left
    battery="$(pmset -g batt)"
    case "$battery" in *"'Battery Power'"*) ;; *) return 0 ;; esac
    if grep -q '"AppleClamshellState" = Yes' <<<"$(ioreg -r -k AppleClamshellState -d 4)"; then
        not_here "Its lid is closed, and it runs on its battery."
    fi
    left="$(sed -n 's/.*[^0-9]\([0-9][0-9]*\)%.*/\1/p' <<<"$battery" | head -1)"
    [ "${left:-0}" -ge 30 ] || not_here "Its battery is at ${left:-0}%."
}
on_power
xcrun --find metal >/dev/null 2>&1 || xcode-select -p >/dev/null 2>&1 || not_here "The tools of Xcode are missing."

# The commit of a release changes only the version of one that passed.
if [ "$mode" = checks ]; then
    case "$(git log -1 --format=%s)" in
    "chore: release navgator "*)
        if git diff --quiet HEAD^ HEAD -- . ':!Cargo.toml' ':!Cargo.lock'; then
            echo "Only the version changed."
            exit 0
        fi
        ;;
    esac
fi

# Another build ends, so it waits for that. Busy processors can stay busy all day, so it gives them only a few minutes,
# and then builds with fewer jobs and more time. One build goes at a time on this Mac, also of the Homebrew tap. The
# kernel drops a lock with its process. While a check of main or a release waits, it holds `first`, and pull requests let
# it go ahead.
# kitshn has a line of its own before this one (`perMachine` and `startTimeout` in kitshn.recipe.ts).
longest_wait="${NAVGATOR_LONGEST_WAIT:-7200}"
longest_build=2700 # 5400 on a busy Mac
busy_wait=300
processors="$(sysctl -n hw.logicalcpu)"
jobs="$((processors / 2))"
# How many processors other programs keep busy. A load counts background work too. This build has nice 10 and gives way
# by itself, and so does all that has the same or more.
used_by_owner() { LC_ALL=C ps -Ao ni=,pcpu= | LC_ALL=C awk '$1 < 10 { sum += $2 } END { print int(sum / 100) }'; }
if [ "$mode" = checks ] && [ -n "${KITSHN_PR:-}" ]; then pull_request=1; else pull_request=; fi
exec 8>"$shared/first" 9>"$shared/lock"
waited=0
busy=0
said=
while :; do
    on_power
    [ -n "$pull_request" ] || lockf -s -t 0 8 || true
    used="$(used_by_owner)"
    much="$((used * 4 >= processors * 3))"
    if [ "$much" = 1 ] && [ "$busy" -lt "$busy_wait" ]; then
        busy=$((busy + 30))
        why="Its processors are busy"
        more=" ($used of $processors)"
    elif [ -n "$pull_request" ] && ! (lockf -s -t 0 7) 7>"$shared/first"; then
        why="A check of main or a release goes first"
        more=
    elif ! lockf -s -t 0 9; then
        why="It builds another commit"
        more=
    else
        break
    fi
    [ "$waited" -lt "$longest_wait" ] || not_here "$why$more, and it waited $((longest_wait / 60)) minutes."
    [ "$why" = "$said" ] || echo "It waits. $why$more."
    said="$why"
    sleep 30
    waited=$((waited + 30))
done
exec 8>&-
if [ "$much" = 1 ]; then
    jobs="$(((processors + 3) / 4))"
    longest_build=5400
fi
echo "It starts after $((waited / 60)) minutes in line, with $jobs jobs ($used of $processors processors are busy)."

work=
secret=
outside=
watch=
remove() {
    chmod -R u+w "$1" 2>/dev/null || true
    rm -rf "$1"
}
# shellcheck disable=SC2329
finish() {
    # shellcheck disable=SC2046
    [ -z "$watch" ] || kill "$watch" $(pgrep -P "$watch") 2>/dev/null || true
    [ -z "$work" ] || remove "$work"
    [ -z "$secret" ] || rm -f "$secret"
    [ -z "$outside" ] || rm -f "$outside"
}
trap finish EXIT
family() {
    local one
    for one in $(pgrep -P "$1"); do echo "$one"; family "$one"; done
}
# This Mac stays awake for the build, and the same program is its clock. A build that hangs ends, and counts as failed.
{
    caffeinate -i -t "$longest_build"
    why="The build took more than $((longest_build / 60)) minutes."
    echo "$why"
    echo "$why" >"${KITSHN_WHY:-/dev/null}"
    # shellcheck disable=SC2016
    self="$(exec sh -c 'echo $PPID')"
    # All at once, or cargo starts the next test. The script itself then ends with an error.
    # shellcheck disable=SC2046
    kill -KILL $(family $$ | grep -vx "$self") 2>/dev/null
} 9>&- &
watch=$!
# Else Bash prints the whole block when the build ends before it.
disown "$watch"

# It starts anew after 30 days, so old versions go.
if [ -n "$(find "$cache" -maxdepth 0 -Btime +30)" ]; then
    remove "$cache"
    mkdir -p "$cache"
fi
work="$(mktemp -d /private/tmp/navgator-build.XXXXXX)"
# A build that kitshn stops cannot clean up.
rm -f "$shared"/fence.*
for old in /private/tmp/navgator-build.*; do [ ! -d "$old" ] || [ "$old" = "$work" ] || remove "$old"; done
mkdir -p "$work/home" "$work/tmp" "$cache/cargo" "$cache/target"

# The same version as at GitHub. No build can write to it.
rust="$(sed -n 's/^ *toolchain: "\(.*\)"/\1/p' .github/workflows/ci.yml | head -1)"
tools="$shared/rust-$rust"
if [ ! -d "$tools" ]; then
    echo "Getting Rust $rust."
    for old in "$shared"/rust-*; do [ ! -d "$old" ] || remove "$old"; done
    curl -fsSL --retry 3 --max-time 300 -o "$work/rustup-init" \
        https://static.rust-lang.org/rustup/archive/1.28.2/aarch64-apple-darwin/rustup-init ||
        not_here "It could not get Rust."
    echo "20ef5516c31b1ac2290084199ba77dbbcaa1406c45c1d978ca68558ef5964ef5  $work/rustup-init" | shasum -a 256 -c -
    chmod +x "$work/rustup-init"
    env -i HOME="$work/home" PATH=/usr/bin:/bin RUSTUP_HOME="$tools.new" CARGO_HOME="$tools.new/launcher" \
        "$work/rustup-init" -y -q --no-modify-path --profile minimal --default-toolchain "$rust" -c clippy -c rustfmt ||
        not_here "It could not get Rust."
    mv "$tools.new" "$tools"
fi

# kitshn gives a build a small Git folder that borrows its objects from another one. The build may only read them.
git="$(git rev-parse --path-format=absolute --git-common-dir)"
objects="$git/objects"
if [ -f "$objects/info/alternates" ]; then objects="$(cd "$(head -1 "$objects/info/alternates")" && pwd -P)"; fi
# The last rule that matches decides. macOS and its tools write to other folders in /private/var/folders than the
# temporary one of the user. An SSH agent, Docker and an editor listen on Unix sockets, and only the one that finds
# addresses is open. Port 4783 is the mesh of the real kitshn (`local_only` below allows the rest of this Mac).
# The `git` of /usr/bin is a starter that keeps a cache in the closed folder, so PATH begins with the real tools.
developer="$(xcode-select -p)/usr/bin"
# Ruby and Python of macOS ask it for the tools too, and need half a minute without its cache. Nobody may write there, or
# a build could give the owner other tools. WebKit compiles the rules for websites in the same folder.
user_tmp="$(cd "$(getconf DARWIN_USER_TEMP_DIR)" && pwd -P)"
profile='(version 1)
(allow default)
(deny file-write* user-preference-write signal lsopen appleevent-send)
(deny file-read-data process-exec* (subpath (param "HOME")))
(allow file-read-data process-exec* (subpath (param "CACHE")) (subpath (param "TOOLS"))
  (subpath (param "GIT")) (subpath (param "CHECKOUT")))
(allow file-read-data (subpath (param "OBJECTS")) (subpath (string-append (param "HOME") "/Library/Fonts")))
(allow file-write* (subpath "/dev") (subpath "/private/var/folders") (subpath (param "WORK"))
  (subpath (param "CHECKOUT")) (subpath (param "CARGO")) (subpath (param "TARGET")))
(deny file-read-data file-write* (subpath (param "USER_TMP")))
(allow file-read-data (literal (string-append (param "USER_TMP") "/xcrun_db")))
(allow file-read-data file-write* (regex (string-append "^" (param "USER_TMP") "/(ContentRuleList|SerializedNFA)[^/]*$")))
(allow signal (target same-sandbox))
(deny process-info*)
(allow process-info* (target same-sandbox))
(allow process-info-listpids)
(deny sysctl-read (sysctl-name-prefix "kern.procargs"))
(deny network-outbound (remote unix-socket) (remote tcp "localhost:4783"))
(allow network-outbound (subpath (param "WORK")) (subpath (param "CHECKOUT")) (literal "/private/var/run/mDNSResponder"))
(deny process-exec* (literal "/usr/bin/security") (literal "/bin/launchctl"))
(deny mach-lookup (global-name "com.apple.SecurityServer") (global-name "com.apple.securityd.xpc")
  (global-name "com.apple.pasteboard.1"))'

# The code itself talks to this Mac only. A test that asks a server elsewhere would also wait for it.
# It can still look up names, because WebKit opens no page without that.
# Other servers of this Mac stay open, because the tests use free ports. Those have logins of their own.
local_only='
(deny network-outbound (remote tcp "*:*") (remote udp "*:*"))
(allow network-outbound (remote tcp "localhost:*") (remote udp "localhost:*"))
(deny network-outbound (remote tcp "localhost:4783"))'

# Without this, each crate that links starts `xcrun` to ask where the SDK is: 119 times in a clean build. In the fence it
# also cannot keep the answer. Ruby, Python and `cc` of macOS still use the cache above.
sdk="$(xcrun --sdk macosx --show-sdk-path)"

# Runs a command in the fence. `env -i` drops all variables of the service of kitshn. It gives way to all other work.
# Without a name, git asks the network for the one of this Mac at each step, and waits 5 seconds for nothing.
fenced() {
    nice -n 10 sandbox-exec -p "$fence" \
        -D HOME="$home" -D CACHE="$cache" -D TOOLS="$tools" -D USER_TMP="$user_tmp" -D CARGO="$cache/cargo" -D TARGET="$cache/target" \
        -D CHECKOUT="$checkout" -D WORK="$work" -D GIT="$git" -D OBJECTS="$objects" \
        env -i HOME="$work/home" TMPDIR="$work/tmp" LANG=en_US.UTF-8 \
        PATH="$tools/launcher/bin:$developer:/usr/bin:/bin:/usr/sbin:/sbin" RUSTUP_HOME="$tools" \
        CARGO_HOME="$cache/cargo" CARGO_TARGET_DIR="$cache/target" CARGO_BUILD_JOBS="$jobs" \
        CARGO_NET_OFFLINE="$([ "$fence" = "$profile" ] && echo false || echo true)" \
        CARGO_TERM_COLOR=never GIT_CONFIG_NOSYSTEM=1 SDKROOT="$sdk" \
        GIT_COMMITTER_NAME=Test GIT_COMMITTER_EMAIL=test@example.invalid \
        "$@" 9>&-
}

fence="$profile"
fenced cargo fetch --locked --target aarch64-apple-darwin
fence="$profile$local_only"

# Whether a pull request changes nothing but texts. The tests read some of them: engine/core/tests/specs.rs.
only_text() {
    local base changed
    [ -n "$pull_request" ] && base="$(git merge-base HEAD refs/heads/main 2>/dev/null)" &&
        changed="$(git diff --name-only --no-renames "$base" HEAD)" && [ -n "$changed" ] || return 1
    ! grep -qvE '^(docs/.*|skills/.*|[^/]*)\.md$' <<<"$changed"
}

# A hole in the fence must stop the build, and not wait until somebody uses it. Each of these has to fail.
must_fail() {
    if fenced "$@" >/dev/null 2>&1; then
        echo "The fence has a hole: $*" >&2
        exit 1
    fi
}
secret="$(mktemp "$shared/fence.XXXXXX")"
outside="$(mktemp "$user_tmp/navgator-fence.XXXXXX")"
fenced true
must_fail cat "$secret"
must_fail ls "$home/.ssh"
must_fail touch "$secret"
must_fail cat "$outside"
must_fail touch "$outside"
must_fail touch "$user_tmp/xcrun_db"
must_fail touch "$tools/hole"
must_fail /usr/bin/security list-keychains
must_fail curl -q -s --max-time 5 https://github.com
must_fail curl -q -s --max-time 5 http://localhost:4783
# The service of kitshn does not always know the SSH agent of the user.
agent="${SSH_AUTH_SOCK:-$(launchctl getenv SSH_AUTH_SOCK)}"
if [ -S "$agent" ]; then must_fail nc -U -w 1 "$agent"; else echo "There is no SSH agent to try."; fi

if [ "$mode" = checks ] && only_text; then
    echo "Only texts changed, so only the tests that read them run."
    fenced cargo test --locked -p navgator-core --test specs
elif [ "$mode" = checks ]; then
    fenced cargo fmt --all -- --check
    fenced cargo clippy --locked --workspace --all-targets -- -D warnings
    fenced cargo test --locked --workspace --no-fail-fast
else
    fenced cargo build --locked --release --package navgator-cli
    # Also what only packs. The build could leave a link to a file of the owner, and this ends in a public release.
    fenced mkdir -p dist
    fenced cp "$cache/target/release/navgator" dist/navgator
    fenced tar -C dist -czf dist/navgator-macos-aarch64.tar.gz navgator
    # The cask in .homebrew/ installs this one.
    fenced scripts/install-app.sh --bundle dist
    fenced ditto -c -k --keepParent dist/Navgator.app dist/Navgator-macos-aarch64.zip
fi
exit
}
