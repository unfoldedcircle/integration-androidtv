#!/bin/sh
# Prints the version of a build of the driver (design D4 of the change rust-workspace).
#
# - A tag v<version>: the version is the tag without "v"; it must be <major>.<minor>.<patch>,
#   optionally with -alpha.N, -beta.N or -rc.N, and equal the version of the driver's Cargo.toml.
# - Any other commit: the last tag of the driver's major.minor and the commit, as
#   <tag>g<hash> after a pre-release tag or <tag>-g<hash> after a release tag; without such a tag,
#   the Cargo.toml version takes its place. The hash is cut so that the version has at most 20
#   characters, the most the Remote accepts.
#
# Usage: tools/build-version.sh [tag]   (the tag of the build; empty for other builds)
set -eu

MAX=20
cd "$(dirname "$0")/.."
crate=$(sed -n 's/^version = "\(.*\)"$/\1/p' crates/intg-androidtv/Cargo.toml | head -n 1)
[ -n "$crate" ] || { echo "no version in crates/intg-androidtv/Cargo.toml" >&2; exit 1; }
tag=${1:-}

if [ -n "$tag" ]; then
    version=${tag#v}
    # A release or a pre-release of the plan's series (PLAN.md Q17), nothing else.
    if ! echo "$tag" | grep -Eqx 'v[0-9]+\.[0-9]+\.[0-9]+(-(alpha|beta|rc)\.[0-9]+)?'; then
        echo "The tag $tag is not v<major>.<minor>.<patch>, optionally with -alpha.N, -beta.N or -rc.N." >&2
        exit 1
    fi
    if [ "$version" != "$crate" ]; then
        echo "The tag $tag does not match the version $crate of Cargo.toml." >&2
        exit 1
    fi
else
    # Only tags of the Rust driver: the same major.minor as Cargo.toml (not the Python v0.10.x).
    series=$(echo "$crate" | cut -d. -f1,2)
    hash=$(git rev-parse --short=12 HEAD)
    if described=$(git describe --match "v$series.*" --tags --long HEAD 2>/dev/null); then
        base=$(echo "$described" | sed 's/^v\(.*\)-\([0-9][0-9]*\)-g[0-9a-f]*$/\1/')
        count=$(echo "$described" | sed 's/^v.*-\([0-9][0-9]*\)-g[0-9a-f]*$/\1/')
    else
        base=$crate
        count=1
    fi
    if [ "$count" -eq 0 ]; then
        version=$base
    else
        case $base in *-*) sep="" ;; *) sep="-" ;; esac
        fit=$((MAX - ${#base} - ${#sep} - 1))
        if [ "$fit" -lt 4 ]; then
            echo "The base $base leaves fewer than 4 characters of the commit hash." >&2
            exit 1
        fi
        version="$base${sep}g$(echo "$hash" | cut -c1-"$fit")"
    fi
fi

if [ "${#version}" -gt "$MAX" ]; then
    echo "The version $version has more than $MAX characters: the Remote refuses the archive." >&2
    exit 1
fi
echo "$version"
