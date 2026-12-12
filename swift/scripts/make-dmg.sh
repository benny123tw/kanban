#!/usr/bin/env bash
set -euo pipefail

app=$1
codesign --verify --strict "$app"
version=$(plutil -extract CFBundleShortVersionString raw -o - "$app/Contents/Info.plist")
out_dir=$(dirname "$app")
dmg="$out_dir/Kanban-$version.dmg"
scripts=$(cd "$(dirname "$0")" && pwd)
resources=$(cd "$scripts/../Resources" && pwd)
requirements="$scripts/dmgbuild-requirements.txt"

# dmgbuild writes the window layout into .DS_Store directly, so packaging needs no Finder session.
# smoke-dmg.sh reads the layout back with the same environment.
venv="$out_dir/dmgbuild-venv"
stamp="$venv/requirements.sha256"
wanted=$(shasum -a 256 "$requirements" | cut -d' ' -f1)
if [[ ! -f "$stamp" || $(cat "$stamp") != "$wanted" ]] ||
    ! "$venv/bin/python" -c 'import dmgbuild, ds_store, mac_alias' 2> /dev/null; then
    if ! python3 -c 'import sys; sys.exit(sys.version_info < (3, 11))'; then
        echo "dmgbuild needs Python 3.11 or later; python3 is $(python3 --version 2>&1)." >&2
        exit 1
    fi
    rm -rf "$venv"
    python3 -m venv "$venv"
    "$venv/bin/python" -m pip install --quiet --disable-pip-version-check --require-hashes --only-binary=:all: -r "$requirements"
    echo "$wanted" > "$stamp"
fi

stage=$(cd "$(mktemp -d "$out_dir/dmg.XXXXXXXX")" && pwd -P)
# dmgbuild attaches a writable image under $stage; an interrupted run can leave it attached.
stage_images() {
    hdiutil info | STAGE="$stage/" awk '
        /^image-path/ { sub(/^image-path[[:space:]]*:[[:space:]]*/, ""); found = (index($0, ENVIRON["STAGE"]) == 1) }
        found && /^\/dev\/disk[0-9]+[[:space:]]/ { print $1; found = 0 }'
}
detach_stage_images() {
    local device
    for device in $(stage_images); do
        hdiutil detach -quiet "$device" || hdiutil detach -quiet -force "$device" || true
    done
    [[ -z "$(stage_images)" ]]
}
cleanup() {
    if detach_stage_images; then
        rm -rf "$stage"
    else
        printf 'Could not detach %s; left %s in place.\n' "$(stage_images | paste -sd ' ' -)" "$stage" >&2
    fi
}
trap cleanup EXIT

# hdiutil sometimes fails with "Resource busy" on hosted macOS runners; a retry clears it.
# dmgbuild's own detach backoff is capped so three attempts stay well inside the CI job's time limit.
for attempt in 1 2 3; do
    if "$venv/bin/python" -m dmgbuild --detach-retries 5 -s "$scripts/dmg-settings.py" \
        -D app="$app" -D resources="$resources" \
        Kanban "$stage/Kanban.dmg" > "$stage/dmgbuild.log" 2>&1; then
        break
    fi
    echo "dmgbuild attempt $attempt failed:" >&2
    cat "$stage/dmgbuild.log" >&2
    if ! detach_stage_images; then
        echo "dmgbuild left its image attached." >&2
        exit 1
    fi
    if ((attempt == 3)); then
        echo "dmgbuild failed three times." >&2
        exit 1
    fi
    sleep 5
done
hdiutil verify "$stage/Kanban.dmg" > "$stage/verify.log" 2>&1 || { cat "$stage/verify.log" >&2; exit 1; }
mv -f "$stage/Kanban.dmg" "$dmg"
echo "$dmg"
