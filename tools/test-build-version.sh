#!/bin/sh
# Tests tools/build-version.sh (design D4 of the change rust-workspace) in a throwaway git
# repository: the version of a tag build, the tags it refuses, and the version of other builds.
# The tags exist only in that repository.
#
# Usage: tools/test-build-version.sh
set -eu

script="$(cd "$(dirname "$0")" && pwd)/build-version.sh"
repo=$(mktemp -d)
trap 'rm -rf "$repo"' EXIT
failures=0

git_() { git -C "$repo" -c user.name=test -c user.email=test@example.invalid \
    -c commit.gpgsign=false -c tag.gpgsign=false "$@"; }

# Sets the version of the driver's Cargo.toml and commits it.
crate_version() {
    printf '[package]\nname = "intg-androidtv"\nversion = "%s"\n' "$1" > "$repo/crates/intg-androidtv/Cargo.toml"
    git_ add -A
    git_ commit -q --allow-empty -m "version $1"
}

commit() { git_ commit -q --allow-empty -m "change"; }

# expect <expected version or "fail"> <tag or ""> <description>
expect() {
    if got=$("$repo/tools/build-version.sh" "$2" 2>/dev/null); then :; else got=fail; fi
    if [ "$got" = "$1" ]; then
        echo "ok   $3: ${got}"
    else
        echo "FAIL $3: expected $1, got $got"
        failures=$((failures + 1))
    fi
}

# expect_like <regular expression> <description>: a build without a tag.
expect_like() {
    if got=$("$repo/tools/build-version.sh" "" 2>/dev/null); then :; else got=fail; fi
    if echo "$got" | grep -Eqx "$1" && [ "${#got}" -le 20 ]; then
        echo "ok   $2: $got"
    else
        echo "FAIL $2: expected $1 (at most 20 characters), got $got"
        failures=$((failures + 1))
    fi
}

mkdir -p "$repo/tools" "$repo/crates/intg-androidtv"
cp "$script" "$repo/tools/build-version.sh"
git_ init -q
crate_version 0.10.1
git_ tag v0.10.1
crate_version 0.20.0-alpha.1
sha() { git_ rev-parse --short=12 HEAD | cut -c1-"$1"; }

echo "Tag builds"
expect 0.20.0-alpha.1 v0.20.0-alpha.1 "the tag matches Cargo.toml"
expect fail v0.20.0-alpha.2 "the tag is another pre-release"
expect fail v0.20.0 "the tag is the release of the pre-release"
expect fail v0.10.1 "the tag is a Python release"
expect fail 0.20.0-alpha.1 "the tag has no v"
expect fail v0.20.0-alpha1 "the pre-release has no dot"
expect fail v0.20.0-preview.1 "the pre-release is not alpha, beta or rc"
expect fail v0.20.0-alpha.1+build "the tag has build metadata"
expect fail v0.20 "the tag has no patch"
crate_version 0.20.0-beta.12
expect 0.20.0-beta.12 v0.20.0-beta.12 "a beta"
crate_version 0.20.0-rc.3
expect 0.20.0-rc.3 v0.20.0-rc.3 "a release candidate"
expect fail v0.20.0-rc.30 "the release candidate differs"
crate_version 0.20.0
expect 0.20.0 v0.20.0 "a release"
expect fail v0.20.0-rc.3 "a pre-release tag on a release version"
crate_version 0.20.0-alpha.1234567890
expect fail v0.20.0-alpha.1234567890 "a version of more than 20 characters"

echo "Builds without a tag"
crate_version 0.20.0-alpha.1
expect_like "0\.20\.0-alpha\.1g$(sha 5)" "no tag of the series, the Python tag v0.10.1 is ignored"
git_ tag v0.20.0-alpha.1
expect 0.20.0-alpha.1 "" "the tagged commit"
commit
expect_like "0\.20\.0-alpha\.1g$(sha 5)" "a commit after a pre-release tag"
crate_version 0.20.0
git_ tag v0.20.0
commit
expect_like "0\.20\.0-g$(sha 12)" "a commit after a release tag"

if [ "$failures" -ne 0 ]; then
    echo "$failures failed" >&2
    exit 1
fi
echo "All passed"
