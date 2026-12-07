#!/usr/bin/env bash
# Applies the Horizon Offline Launcher's side of the December 2026 upstream sync
# (upstream main d6a032a7, GitLab) onto a merge you start from upstream's tree.
#
# Run INSIDE your clone of MOHD-Gs15/Horizon-Offline-Launcher, on branch main,
# after `git fetch upstream main` (upstream = https://gitlab.com/horizon-rust/horizon.git).
set -euo pipefail

UPSTREAM_REF="${1:-upstream/main}"

# 1. Start the merge; its conflicts don't matter — step 3 replaces the content.
git merge --no-ff --no-commit "$UPSTREAM_REF" 2>/dev/null || true

# 2. Take upstream's whole tree into the index and working copy.
git checkout "$UPSTREAM_REF" -- .

# 3. Overlay this fork's files (the resolved merge, 57 files).
tar xzf fork-overlay-sync-1.5.0.tar.gz --exclude=apply-sync.sh --exclude=SYNC.md \
    --exclude=fork-deletions.txt --exclude=push-sync.sh

# 4. Delete the files this fork removes (upstream's workflows it doesn't run).
while read -r f; do git rm -q --cached "$f" 2>/dev/null || true; rm -f "$f"; done < fork-deletions.txt

# 5. Commit the merge: both parents recorded, this fork's content throughout.
git add -A
git commit -m "Merge Horizon upstream main (d6a032a7) into the offline fork

Takes every upstream improvement since the last sync (41f822b6, 2026-11-06,
through 2026-12-06 on GitLab, ~30k commits): the signed releases-list
distribution (dist v2), the launcher UI split into per-page files, data
location and relocation, the new mod SDK cache and signed registry,
developer offline capabilities, socks5 proxies, refreshed docs and
translations, and the December relicense (LGPL-3.0-or-later).

Keeps the fork's offline changes, re-wired where upstream moved them:
the owner gate stays open (GATE_OPEN), offline names and skins, the
player's own jar, releases from this repository only (dist.rs bridges
upstream's list format onto this repository's signed releases), this
fork's release keys, CI, installer, docs and README."

# 6. Bump the fork's launcher version (the convention after each sync).
sed -i '0,/^version = "1.4.0"/s//version = "1.5.0"/' launcher/Cargo.toml
git add launcher/Cargo.toml
git commit -m "Launcher 1.5.0: the version after this upstream sync"

echo
echo "Merged. Verify with:"
echo "  cargo check --manifest-path launcher/Cargo.toml"
echo "  cargo test  --manifest-path launcher/Cargo.toml"
echo "Then push: git push origin main"
