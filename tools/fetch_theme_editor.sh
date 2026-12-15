#!/usr/bin/env bash
# Fetch the one-file Cinder theme editor from the themes site into the place the build looks for
# it (crates/flint-gui/assets/, git-ignored). If the site cannot be reached the build goes ahead
# without it and Flint opens the editor's web page instead: a warning, never a failure.
set -u
url=https://superwilso.github.io/cinder-themes/cinder-theme-editor.html
out=crates/flint-gui/assets/cinder-theme-editor.html
if curl -fsSL --connect-timeout 15 --max-time 120 -o "$out" "$url" && grep -qi '<html' "$out"; then
  ls -l "$out"
else
  rm -f "$out"
  echo "::warning::could not fetch the theme editor from $url; this build opens the editor's web page instead"
fi
exit 0
