#!/bin/sh
# Packs the archive a Remote installs (packaging-release; design D5 of the change rust-workspace).
#
# Usage: tools/package.sh <executable> <version> [output directory]
# Environment: DRIVER_ID and DRIVER_NAME set the identifier and the English name written into the
# archive's driver.json. Until the cutover they are the pre-release values.
set -eu

exe=${1:?executable of the driver}
version=${2:?version of the build}
out=${3:-target/dist}
id=${DRIVER_ID:-androidtv_rs}
name=${DRIVER_NAME:-Android TV (Preview)}

cd "$(dirname "$0")/.."
if [ "${#version}" -gt 20 ]; then
    echo "The version $version has more than 20 characters: the Remote refuses the archive." >&2
    exit 1
fi

archive="uc-intg-androidtv-$version-aarch64.tar.gz"
stage="$out/stage"
rm -rf "$stage"
mkdir -p "$stage/bin"
cp "$exe" "$stage/bin/driver"
chmod 755 "$stage/bin/driver"
jq --arg id "$id" --arg name "$name" --arg version "$version" \
   --arg date "$(date -u +%Y-%m-%d)" \
   '.driver_id = $id | .name = {"en": $name} | .version = $version | .release_date = $date' \
   driver.json > "$stage/driver.json"
cp -R config "$stage/config"
cp LICENSE THIRD-PARTY-LICENSES.md "$stage/"
echo "$version" > "$stage/version.txt"

tar -czf "$out/$archive" -C "$stage" .
(cd "$out" && sha256sum "$archive" > uc-intg-androidtv.hash)

# Read the archive back: the Remote installs what is in it, not what was meant to be.
packed_id=$(tar -xOzf "$out/$archive" ./driver.json | jq -r .driver_id)
packed_version=$(tar -xOzf "$out/$archive" ./driver.json | jq -r .version)
[ "$packed_id" = "$id" ] || { echo "driver_id is $packed_id, not $id, in the archive" >&2; exit 1; }
[ "$packed_version" = "$version" ] || { echo "version is $packed_version, not $version, in the archive" >&2; exit 1; }
for f in ./bin/driver ./driver.json ./LICENSE ./THIRD-PARTY-LICENSES.md ./version.txt ./config/profiles/default.json ./config/apps.json; do
    tar -tzf "$out/$archive" | grep -qx "$f" || { echo "$f missing in the archive" >&2; exit 1; }
done
echo "$out/$archive"
