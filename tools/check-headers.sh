#!/bin/sh
# Checks that every Rust source file under crates/ carries the MPL-2.0 header that CONTRIBUTING.md
# prescribes, or is generated code. Prints each file that has neither and fails if there is one.
#
# Usage: tools/check-headers.sh [directory]   (default: crates)
set -eu

dir=${1:-crates}
missing=0
for file in $(find "$dir" -name '*.rs' -type f | sort); do
    if ! head -n 20 "$file" | grep -q -e ':license: MPL-2.0' -e '@generated'; then
        echo "missing MPL-2.0 header: $file"
        missing=1
    fi
done
if [ "$missing" -ne 0 ]; then
    echo "Add the header from CONTRIBUTING.md to the files above." >&2
    exit 1
fi
