#!/usr/bin/env bash
# Builds the ADB helper's dex from its Java source (design D14 of the change adb-helper, ADR 0012).
#
# Usage: tools/adb-helper/build.sh           builds crates/adb-client/assets/adb-helper.dex
#        tools/adb-helper/build.sh --check   builds it elsewhere and compares it with the committed file
#
# Needs a JDK 17 (JAVA_HOME, else the javac and java of the path), curl for the first run, and
# sha256sum or shasum. No Android SDK: the helper is compiled against the stubs in stubs/, and d8
# comes from the r8 jar, which is downloaded once into a cache directory and checked on every run.
#
# Environment: JAVA_HOME; ADB_HELPER_CACHE, the directory of the r8 jar
# (default: ${XDG_CACHE_HOME:-$HOME/.cache}/uc-adb-helper).
set -euo pipefail

# The pins of the build. A change of one changes the dex: build and commit it in the same change.
JDK_MAJOR=17
R8_VERSION=9.6.3
R8_SHA256=1b6a1ae2e088c7821256c71e1e5df7b0d0b1e4ed397bede779bfe116754895ac
R8_URL="https://dl.google.com/android/maven2/com/android/tools/r8/$R8_VERSION/r8-$R8_VERSION.jar"
MIN_API=26
MAX_DEX_BYTES=262144

check=0
case "${1:-}" in
    "") ;;
    --check) check=1 ;;
    *)
        echo "usage: $0 [--check]" >&2
        exit 2
        ;;
esac

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
committed="$root/crates/adb-client/assets/adb-helper.dex"
export LC_ALL=C
# Options for the JDK from the environment would be options of this build: they can change what
# javac and d8 write, and the JDK tells of them on standard error, which a test reads.
unset JAVA_TOOL_OPTIONS JDK_JAVA_OPTIONS JDK_JAVAC_OPTIONS _JAVA_OPTIONS

fail() {
    echo "build.sh: $*" >&2
    exit 1
}

# --- 1. The JDK -------------------------------------------------------------------------------
if [ -n "${JAVA_HOME:-}" ]; then
    javac="$JAVA_HOME/bin/javac"
    java="$JAVA_HOME/bin/java"
    [ -x "$javac" ] && [ -x "$java" ] || fail "JAVA_HOME=$JAVA_HOME has no bin/javac and bin/java"
else
    javac=$(command -v javac) || fail "no javac: install a JDK $JDK_MAJOR or set JAVA_HOME"
    java=$(command -v java) || fail "no java: install a JDK $JDK_MAJOR or set JAVA_HOME"
fi
# "javac 17.0.18" and 'openjdk version "17.0.18" 2026-01-20'. The whole output is taken first and
# the line is looked for in it: a reader that stops at the first line can end the JDK early, which
# pipefail takes as a failure.
javac_out=$("$javac" -version 2>&1) || fail "$javac -version failed"
java_out=$("$java" -version 2>&1) || fail "$java -version failed"
javac_version=$(printf '%s\n' "$javac_out" | sed -n -e 's/^javac \([^ ]*\).*$/\1/p' | sed -n -e '1p')
java_version=$(printf '%s\n' "$java_out" | sed -n -e 's/^[^"]* version "\([^"]*\)".*$/\1/p' | sed -n -e '1p')
for version in "$javac_version" "$java_version"; do
    case "$version" in
        "$JDK_MAJOR" | "$JDK_MAJOR".*) ;;
        *)
            fail "the JDK is version $version, but the dex is built with JDK $JDK_MAJOR:" \
                "set JAVA_HOME to one (on macOS: JAVA_HOME=\$(/usr/libexec/java_home -v $JDK_MAJOR))"
            ;;
    esac
done

# --- 2. The r8 jar, for d8 --------------------------------------------------------------------
sha256() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum > /dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "neither sha256sum nor shasum is there to check the r8 jar"
    fi
}

cache=${ADB_HELPER_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/uc-adb-helper}
r8="$cache/r8-$R8_VERSION.jar"
if [ ! -f "$r8" ]; then
    command -v curl > /dev/null 2>&1 || fail "no curl to download $R8_URL"
    mkdir -p "$cache"
    download=$(mktemp "$cache/r8-$R8_VERSION.jar.XXXXXX")
    trap 'rm -f "$download"' EXIT
    echo "Downloading $R8_URL"
    curl --fail --silent --show-error --location --proto '=https' --tlsv1.2 --retry 3 \
        --output "$download" "$R8_URL" || fail "the download of $R8_URL failed"
    sum=$(sha256 "$download")
    [ "$sum" = "$R8_SHA256" ] || fail "the downloaded r8 jar has the SHA-256 $sum, not $R8_SHA256: not used"
    # Only a jar that was checked gets the name the build uses.
    mv "$download" "$r8"
    trap - EXIT
fi
sum=$(sha256 "$r8")
[ "$sum" = "$R8_SHA256" ] || fail "$r8 has the SHA-256 $sum, not $R8_SHA256: remove it and run again"

# --- The directory of this build --------------------------------------------------------------
if [ "$check" -eq 1 ]; then
    build=$(mktemp -d "${TMPDIR:-/tmp}/uc-adb-helper.XXXXXX")
    trap 'rm -rf "$build"' EXIT
else
    build="$here/build"
    rm -rf "$build"
    mkdir -p "$build"
fi
mkdir "$build/stubs" "$build/classes" "$build/fakes" "$build/tests" "$build/dex"

# Sorted the same way on every machine (LC_ALL=C above), one file per line.
sources() {
    find "$@" -name '*.java' -type f | sort
}

compile() {
    # shellcheck disable=SC2046 # one argument per file; no path here has a space in it
    "$javac" --release 8 -Xlint:all -Werror -encoding UTF-8 "$@"
}

# --- 3. The stubs, then the helper against them -----------------------------------------------
cd "$here"
compile -d "$build/stubs" $(sources stubs)
# The parts without Android first, without the stubs on the class path: an import of Android in
# one of them does not compile.
compile -d "$build/classes" $(sources src/com/unfoldedcircle/adbhelper/core)
compile -classpath "$build/stubs:$build/classes" -d "$build/classes" \
    $(find src/com/unfoldedcircle/adbhelper -maxdepth 1 -name '*.java' -type f | sort)

# --- 4. The dex: the helper's classes only; the stubs are what they are linked against ---------
(
    cd "$build/classes"
    # shellcheck disable=SC2046
    "$java" -classpath "$r8" com.android.tools.r8.D8 --release --min-api "$MIN_API" \
        --classpath "$build/stubs" --output "$build/dex" $(find . -name '*.class' -type f | sort)
)
dex="$build/dex/classes.dex"
[ -f "$dex" ] || fail "d8 wrote no classes.dex"
[ "$(find "$build/dex" -type f | wc -l)" -eq 1 ] || fail "d8 wrote more than one file"

# --- 5. The helper's own tests, on the JDK ----------------------------------------------------
# In place of the stubs, which only throw: pretend classes of Android that a test sets up.
compile -d "$build/fakes" $(sources fakes)
compile -classpath "$build/classes:$build/fakes" -d "$build/tests" $(sources test)
"$java" -enableassertions -classpath "$build/classes:$build/fakes:$build/tests" \
    com.unfoldedcircle.adbhelper.core.Tests "$here/testdata/lines.txt" "$dex"

# --- 6. The size budget, and the result -------------------------------------------------------
size=$(wc -c < "$dex" | tr -d ' ')
[ "$size" -le "$MAX_DEX_BYTES" ] || fail "the dex has $size bytes, over the budget of $MAX_DEX_BYTES"
built=$(sha256 "$dex")

if [ "$check" -eq 1 ]; then
    if [ ! -f "$committed" ]; then
        kept="$here/build/check/adb-helper.dex"
        mkdir -p "$(dirname "$kept")"
        cp "$dex" "$kept"
        fail "there is no ${committed#"$root"/}; the dex that was built is $kept"
    fi
    if ! cmp -s "$dex" "$committed"; then
        kept="$here/build/check/adb-helper.dex"
        mkdir -p "$(dirname "$kept")"
        cp "$dex" "$kept"
        echo "build.sh: ${committed#"$root"/} is not what the source builds." >&2
        echo "  committed: $(sha256 "$committed") ($(wc -c < "$committed" | tr -d ' ') bytes)" >&2
        echo "  built:     $built ($size bytes), kept as ${kept#"$root"/}" >&2
        echo "Run tools/adb-helper/build.sh with a JDK $JDK_MAJOR and commit the dex with the source." >&2
        exit 1
    fi
    echo "${committed#"$root"/} is what the source builds: $size bytes, SHA-256 $built"
else
    mkdir -p "$(dirname "$committed")"
    cp "$dex" "$committed"
    echo "Built ${committed#"$root"/}: $size bytes, SHA-256 $built"
fi
