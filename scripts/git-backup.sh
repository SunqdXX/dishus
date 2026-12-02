#!/bin/bash
# git-backup.sh LABEL: fsck the repo, then copy .git to the HDD (owner's choice, 2026-12-02).
# Keeps the newest 3 copies. Refuses to back up a repo fsck finds broken.
set -euo pipefail
cd "$(dirname "$0")/.."
DEST=/mnt/storage/dishus-git-backups
errs=$(git fsck --full 2>&1 | grep -v '^dangling' || true)
if [ -n "$errs" ]; then echo "git fsck found problems, no backup made:"; echo "$errs"; exit 1; fi
name="$(date +%Y%m%d-%H%M)-${1:-manual}.git"
mkdir -p "$DEST"
cp -a .git "$DEST/$name"
sync
git --git-dir="$DEST/$name" fsck --full 2>&1 | grep -v '^dangling' && { echo "copy is broken"; exit 1; }
ls -1d "$DEST"/*.git | sort | head -n -3 | xargs -r rm -rf
echo "fsck clean; backup: $DEST/$name ($(du -sh "$DEST/$name" | cut -f1)); kept: $(ls -1d "$DEST"/*.git | wc -l)"
