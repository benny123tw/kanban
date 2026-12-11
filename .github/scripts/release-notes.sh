#!/usr/bin/env bash
# Writes the release notes for TAG to OUT with git-cliff. A release candidate lists the changes
# since the previous version tag in its history, and a release those since the previous release,
# so its notes gather every candidate's changes. TAG must be in the history of HEAD.
set -euo pipefail

tag=$1
out=$2
if [[ ! "$tag" =~ ^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]]; then
    echo "::error::Tag $tag is not vX.Y.Z or vX.Y.Z-rc.N."
    exit 1
fi

if [[ "$tag" == *-rc.* ]]; then
    kind='^v[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$'
else
    kind='^v[0-9]+\.[0-9]+\.[0-9]+$'
fi
# Tags on TAG's own commit are left out, or a candidate tagged on the same commit as the one
# before it would list nothing.
previous=$(git -c versionsort.suffix=-rc. tag --list 'v*' --merged "$tag" --no-contains "$tag" \
    --sort=-v:refname | grep -E "$kind" | head -n 1 || true)

# git-cliff keeps one tag per commit, so it is shown only these two, and takes the commits from the
# first commit when there is no previous tag.
pattern="^(${tag//./\\.}${previous:+|${previous//./\\.}})\$"
listed=$(git cliff --tag-pattern "$pattern" --latest --context | jq '[.[].commits | length] | add // 0')
git cliff --tag-pattern "$pattern" --latest --strip all --output "$out"
if ((listed == 0)); then
    echo "::error::No conventional commits since ${previous:-the first commit} for $tag."
    exit 1
fi
