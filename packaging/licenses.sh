#!/bin/sh
# Rewrites THIRD-PARTY-LICENSES.txt. Run this after changing the libraries.
# Needs: cargo install cargo-about --locked --features cli
set -eu
cd "$(dirname "$0")/.."
out=THIRD-PARTY-LICENSES.txt
cargo about generate --locked -c packaging/about.toml -o "$out" packaging/about.hbs

# Fonts that come inside the libraries, with notices of their own.
source_of() {
    cargo metadata --locked --format-version 1 | python3 -c '
import json, os, sys
for p in json.load(sys.stdin)["packages"]:
    if p["name"] == sys.argv[1]: print(os.path.dirname(p["manifest_path"]))' "$1"
}
fonts=$(source_of epaint_default_fonts)/fonts
line="================================================================================"
for f in Hack-Regular.txt emoji-icon-font-mit-license.txt UFL.txt OFL.txt; do
    case $f in
        Hack*) what="Font: Hack" ;;
        emoji*) what="Font: emoji-icon-font, and egui-icons, which is made from it" ;;
        UFL*) what="Font: Ubuntu Light. Copyright 2011 Canonical Ltd." ;;
        OFL*) what="Fonts: Noto Emoji. Copyright 2013 Google Inc.
       Cantarell (Linux only). Copyright 2009-2011 Understanding Limited,
       2010-2011 Jakub Steiner." ;;
    esac
    printf '\n%s\n%s\n\n' "$line" "$what" >> "$out"
    tr -d '\r' < "$fonts/$f" >> "$out"
done
