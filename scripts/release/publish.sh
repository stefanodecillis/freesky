#!/usr/bin/env bash
# Puts a release on GitHub: publish.sh FOLDER NOTES. Needs FREESKY_VERSION, FREESKY_CHANNEL, GITHUB_SHA, GH_REPO, GH_TOKEN.
#
# Nobody sees it before every file is there. Then the feed of the nightly versions is renewed, also by a stable
# version, so that those who follow it get the finished one, too. It lies in a release of its own called "nightly".
set -euo pipefail
folder=$1 notes=$2 tag=v$FREESKY_VERSION
kept_nightlies=10

files=(FreeSky.dmg FreeSky-macos.zip appcast.xml freesky-linux-x86_64.tar.gz freesky-linux-aarch64.tar.gz
  latest-linux.json latest-linux.json.sig install.sh SHA256SUMS)
for file in "${files[@]}"; do [[ -s $folder/$file ]] || { echo "::error::$file is missing."; exit 1; }; done

# A second try begins again, but never touches what people already have.
if draft=$(gh release view "$tag" --json isDraft --jq .isDraft 2>/dev/null); then
  [[ $draft == true ]] || { echo "::error::$tag is out already."; exit 1; }
  gh release delete "$tag" --yes
fi
case $FREESKY_CHANNEL in
  stable) title="FreeSky $FREESKY_VERSION" kind=(--latest) ;;
  nightly) title="Nightly $FREESKY_VERSION" kind=(--prerelease --latest=false) ;;
  *) echo "::error::$FREESKY_CHANNEL is never published."; exit 1 ;;
esac
gh release create "$tag" --draft --target "$GITHUB_SHA" --title "$title" --notes-file "$notes" "${kind[@]}" "$folder"/*
gh release edit "$tag" --draft=false "${kind[@]}"

gh release view nightly >/dev/null 2>&1 ||
  gh release create nightly --prerelease --latest=false --target "$GITHUB_SHA" --title "Feed of the nightly versions" \
    --notes "FreeSky looks here for new nightly versions. To download one, choose the newest below that is called Nightly."
gh release upload nightly --clobber "$folder"/{appcast.xml,latest-linux.json,latest-linux.json.sig}

gh release list --limit 200 --json tagName,isPrerelease,createdAt \
  --jq "[.[] | select(.isPrerelease and (.tagName | test(\"-nightly[.]\")))] | sort_by(.createdAt) | reverse | .[$kept_nightlies:][].tagName" |
  while read -r old; do gh release delete "$old" --cleanup-tag --yes; done
echo "$title: https://github.com/$GH_REPO/releases/tag/$tag" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
