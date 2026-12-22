#!/usr/bin/env bash
# Legge i file cambiati, uno per riga, e dice quali prove servono.
# Un file che non riconosce fa partire tutto.
set -euo pipefail
app=false
engine=false
while IFS= read -r file; do
  case "$file" in
    "" | *.md | .gitignore) ;;
    ui/* | src-tauri/*) app=true ;;
    *) app=true; engine=true ;;
  esac
done
echo "app=$app"
echo "engine=$engine"
