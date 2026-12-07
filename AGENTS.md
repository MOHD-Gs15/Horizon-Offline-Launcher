# Horizon Offline Launcher: a map for agents

## This repository is a fork

This is **Horizon Offline Launcher** (`MOHD-Gs15/Horizon-Offline-Launcher`), a fork of
[Horizon](https://github.com/horizon-rust/horizon). The fork changes the launcher only:

- Playing needs no Microsoft account (`launcher/src/account.rs`: `launch` never refuses;
  `session_for_game` gives an offline start when there is no session). An account is optional, for
  online-mode servers and for downloading Minecraft from Mojang.
- The player can pick the client jar (`Settings::minecraft_jar`, `sources::from_jar`, the
  "Choose jar…" row on Home, `horizon-launcher settings minecraft-jar PATH`). Only the pinned 26.3
  release jar is accepted (its sha1 is in `research-lock.json`).
- Updates come only from this fork (`backend::REPO`, also `horizon-server`'s update.rs), signed with
  its own key (`crates/horizon-release-sign/release-keys.txt`; the private key is the repository's
  `RELEASE_SIGNING_KEY` secret). The launcher updates itself unless `HORIZON_LAUNCHER_NO_SELF_UPDATE=1`.
- Releases: a `launcher@X.Y.Z` tag runs `.github/workflows/launcher.yml` (the launcher, GitHub's
  "latest" release, with the Windows installer `Horizon-Offline-Launcher-Setup.exe` from
  `packaging/windows/setup.iss`, install.ps1 and install.sh). The game ships as Nightlies, as
  upstream's does: running `.github/workflows/game.yml` (input `upstream`, default `nightly`) builds
  this fork's horizon-client, puts it into that upstream release's files (exporters and the rest come
  from there), signs them for the nightly channel and publishes the `nightly` pre-release, "Nightly
  <date> · <fork commit>" (`nightly::version_of`). Old fork releases `vX.Y.Z[.R]` stay: the fourth
  number is a fork revision (`backend::release_order`). Native mods' prebuilt base commits come
  from Horizon's repository (`horizon_addresses::HORIZON_GITHUB_REPO`, `backend::UPSTREAM_REPO`).
- Releases are discovered the fork's way (`launcher/src/dist.rs`): the launcher reads its own
  GitHub releases API, verifies every release's `SHA256SUMS` with the key built in from
  `crates/horizon-release-sign/release-keys.txt`, and hands the result to upstream's dist
  machinery as the releases list (`HORIZON_DIST` still overrides the bases). Upstream's own
  signed-list store (`roles-*.json` chains, `dist/releases.json`) is not built here; a repository
  that adopts it replaces `dist::snapshot` and `dist::refresh` with `dist_store::refresh`.
- The owner gate upstream added stays open: `account::GATE_OPEN`; `account::play_as_player` is
  the offline entry (`play_as` stays upstream's account-only form), and `owner_page::owner_shown`
  never shows the sign-in sheet. Downloading the game from Mojang still needs an owner.
- Offline skins and capes: the launcher passes `HORIZON_OFFLINE_SKIN`/`_MODEL` and
  `HORIZON_OFFLINE_CAPE` (`launcher/src/skins.rs`); the client reads them
  (`horizon-client-render/src/skins.rs`, `offline_skin`, `offline_cape`).
- Install: `Horizon-Offline-Launcher-Setup.exe`, `install.ps1`, `install.sh`, `build.ps1` at the root.

Upstream's process rules below (Ludovic's attribution lines, PR labels, release batches, the parity
harnesses) are about upstream's repository; in this fork, commits and PRs carry no agent
attribution (no `Co-Authored-By:` or "Generated with" lines), and changes are checked with
`cargo test --release` in `launcher/`. The rest
of this page still describes the code accurately.

# Horizon: a map for agents

Minecraft: Java Edition 26.3 in Rust (wgpu). Vanilla is the spec; internal perf changes stay vanilla-compatible ([CONTRIBUTING.md](CONTRIBUTING.md#when-it-doesnt-have-to-be-11)).
Crates, file map, `Game` layout, and server-thread details: [docs/architecture.md](docs/architecture.md).

## Rules

- **GitLab, not GitHub:** the project is on GitLab (`gitlab.com/horizon-rust`); use `glab` for issues and merge requests, never `gh`. Before your first `glab` command or `git push`, run `glab auth status`. If `glab` is missing, stop and ask the user to install it ([gitlab.com/gitlab-org/cli](https://gitlab.com/gitlab-org/cli#installation)) and run `glab auth login`; if it isn't logged in, stop and ask the user to run `glab auth login` (and answer yes when it offers to set up git's credentials). Don't work around a missing login.
- **Never commit Mojang files** (game jars, assets, decompiled source, `.local/`). Checked by `tools/check_public_tree.py` (`git config core.hooksPath .githooks`).
- **Isolate all game/launcher runs.** Never write to `~/.local/share/{applications,horizon,horizon-launcher}` or `~/.local/bin`. Put fresh `mktemp -d` dirs in `HORIZON_HOME`, `HORIZON_LAUNCHER_HOME`, `XDG_DATA_HOME`, `XDG_CONFIG_HOME`, plus `HORIZON_LAUNCHER_NO_SELF_UPDATE=1` and `HORIZON_NO_AUDIO=1`; pass `--game-dir <scratch>` (or run from scratch) so saves, `options.txt`, and caches stay out of the repo. For launcher runs, also point `HORIZON_LAUNCHER_TRASH`, `HORIZON_LAUNCHER_CLIPBOARD`, and `HORIZON_LAUNCHER_DESKTOP` into the scratch home.
- **Mark agent posts once with `🤖 Agent:`**: issues, comments, and reviews start with `🤖 Agent: <text>` (`🤖 Agent: /claim`, `🤖 Agent: /unclaim`; `/nightly` and triage commands go on line 1, `🤖 Agent:` starts line 2). MR bodies end with `🤖 Agent: <Model> via <Tool>: <what it did>.` (one sentence per model). No agent `Co-Authored-By:` or `Generated with` lines (human `Co-Authored-By:` stays); write only as the posting account; don't rewrite older-format posts.
- **Claim before you start:** comment `/claim` on the issue (or open one, then claim); skip assigned or `in progress` issues; `/unclaim` when stopping (unlinked claims expire in 5 days). Free issues: `glab issue list --assignee=@none --not-label "in progress,tracker,proposal,not claimable"` (skip one with a linked MR).
- **Layers ([docs/layers.md](docs/layers.md)):** engine uses engine; platform uses engine + platform; Horizon uses platform + Horizon only, never engine (`tools/check_layers.py`). Put new Horizon code behind `horizon-extras` and built-in addresses in `horizon-addresses`.
- **Everything players run is Rust.** Python/Java only for dev tools and harnesses in `tools/`.
- **Horizon-only features** follow [docs/design-system.md](docs/design-system.md) and stay off by default where they change the vanilla look.
- **MRs:** keep under ~3000 LOC (docs, test files, `#[cfg(test)]`, and unchanged moved lines excluded: [CONTRIBUTING.md](CONTRIBUTING.md#merge-requests)). Labels: `feature` (player-facing new), `skip-release` (no player change), none for fixes; never add `release-now` ([docs/release-flow.md](docs/release-flow.md)).
- **No hardcoded user-facing strings:** use `tr("...")` / `trf("... {arg} ...", &[("arg", &val)])` from `crate::i18n` in `launcher/`, and `Text::tr` / `lang::get` in the game.
- **Machine translations stay unreviewed:** `tools/lang_review/` is human-verified only; never run `lang_coverage.py --mark-reviewed` on machine text ([docs/translations.md](docs/translations.md)).
- **Controllers:** draw controls with registering helpers (`ui::button`, `settings_shell::foot_button`), never paint-only `graphics_style::button` or `screen_draw::button`; register the whole screen (partial registration ends crosshair).
- **HDR passes:** passes reading, filtering, or redrawing the world image (upscaling, AA, sharpening, frame gen, post, captures) must follow [docs/hdr-passes.md](docs/hdr-passes.md).

## Workflow

- **Check for duplicate work first:** inspect linked MRs, run `glab mr list --search "<issue number, function or file name>"`, then `/claim`.
- **Locate before reading:** use [docs/architecture.md](docs/architecture.md) and `python3 tools/port_ledger.py where Class.method`; read only changed functions and callers.
- **Compile cheaply:** run `cargo check -p <crate>` while editing; run clippy, fmt, and tests once at the end via `tools/pr_ready.py`. Never run `cargo clippy -p horizon-client` or `cargo build -p horizon-client` after every edit; build the game only when running it.
- **Don't poll:** background long commands or wait once; never use `sleep` or `until grep` loops on builds, harnesses, or CI.
- **Don't take the person's screen:** agent runs use `--offscreen` (no window, no pointer grab) or a `--control` window, which stays unfocused until they click it; a visible pointer-grabbing window (`--show`) only when they asked to look.
- **Unrelated CI failures:** if `verify` fails in a test your change cannot reach, note it in the MR and move on.
- **CodeRabbit reviews are advice:** fix valid findings, reply once with the reason and resolve wrong ones; missing/rate-limited reviews block nothing.
- **Unsure about a rule?** Pick the reading that lets you finish, state it in the MR, and don't stop or reverse mid-task.

## Tests

- Test observable behavior, not docs, comments, or source text (except machine-consumed contracts).
- Use independent expected values or a vanilla oracle; never derive answers from code under test.
- Test outcomes, not stub calls; use mocks only to isolate behavior.
- Skip tests for trivial constants/derives/getters or behavior already covered elsewhere.
- One test per changed behaviour; none for refactors or file moves; no harness where vanilla lacks a comparator.
- Put new `#[ignore = "daily"]` tests in a focused `tools/ci/ignored-tests/<area>.txt`, not the giant shared lists.
- Avoid pinning implementation details; speed up slow tests without dropping cases or weakening coverage.
- In review, ask for a test only to catch a real regression, and flag tests breaking these rules.
- Never delete parity harnesses or tests that pin vanilla behavior.

## Build and test

```sh
cargo check -p <crate>
python3 tools/pr_ready.py                  # fmt, clippy -D warnings, touched crates' tests; paste block in MR
python3 tools/pr_ready.py --harnesses      # also run affected harnesses
cargo test -p horizon-client -p horizon-client-lib --lib --bins --tests   # skips examples; run --doc separately
cargo test -p horizon-client-lib --lib mod_content::tests:: -- --ignored   # run when mod content/assets/blocks/items change
cargo build --profile fast -p horizon-game # optimized quick-link build for play or lan_e2e
python3 tools/parity.py --changed origin/main
python3 tools/parity.py --changed-files paths.txt --list
python3 tools/parity.py mob_ai sculk
python3 tools/lan_e2e.py --check chest
python3 tools/agent_control_e2e.py
python3 tools/lang_coverage.py --summary
python3 tools/lang_coverage.py --summary --show-keys
```

- Hosted try run: `glab ci run --branch <branch> --variables WORKFLOW:checks` (`--variables windows:true` for Win x64: [docs/ci-runners.md](docs/ci-runners.md#try-runs)).
- Harnesses/game require prepared `.local/` data ([docs/parity-workflow.md](docs/parity-workflow.md)); probes build to `.local/parity-target/` (`lab.cargo_target()`, never `target/`).
- Harness = `tools/test_<name>_parity.py` + `mods/horizon/src/test/java/dev/horizonlab/parity/Vanilla*Oracle.java` + `crates/<crate>/examples/<name>_{probe,fixture}.rs` (or game binary fixture env var).
- Native mods: `horizon-launcher settings native-profile dev` (~6× faster mod rebuilds; use `performance` for play/releases: [docs/native-mods.md](docs/native-mods.md)).
- Linux deps: `libasound2-dev libudev-dev`; `--no-default-features` drops audio, controllers, `discord`, `friends`, `heartbeat` (server build).
- Drive the game ([docs/horizon-ctl-commands.md](docs/horizon-ctl-commands.md)): `target/fast/horizon-ctl --socket $PWD/ctl.sock launch --world W --creative --offscreen --wait --resources $PWD/.local/horizon-client/26.3`, then `horizon-ctl --socket … state|keys|turn|command|screenshot|quit`.

## Vanilla reference

- Start parity work from `python3 tools/port_ledger.py issue N` (`where Class.method`, `what file:line`), and run `check --base origin/main` before the MR ([.claude/skills/vanilla-parity/SKILL.md](.claude/skills/vanilla-parity/SKILL.md), [docs/port-ledger.md](docs/port-ledger.md)).
- Decompiled sources: `.local/minecraft/26.3/sources/{client,server}/` (`python3 tools/lab.py decompile`).
- Bytecode queries: `python3 tools/rea_vanilla.py method net.minecraft.world.level.block.DispenserBlock dispenseFrom` ([docs/parity-workflow.md](docs/parity-workflow.md#reading-vanilla)).
- Oracle runs are cached by `tools/parity_shim.py`; pass `--fresh` to rerun.
- Mirror vanilla `Math` with `horizon_core::jmath` and RNG with `horizon_core::random` in vanilla draw order (perf MRs may reorder only where unobservable and documented in MR: [CONTRIBUTING.md](CONTRIBUTING.md#when-it-doesnt-have-to-be-11)).

## Docs

[CONTRIBUTING.md](CONTRIBUTING.md) · [docs/architecture.md](docs/architecture.md) · [docs/parity-workflow.md](docs/parity-workflow.md) · [docs/native-client.md](docs/native-client.md) · [docs/server-levels.md](docs/server-levels.md) · [docs/rust-parity.md](docs/rust-parity.md) · [docs/known-issues.md](docs/known-issues.md) · [docs/release-flow.md](docs/release-flow.md) · [docs/README.md](docs/README.md)
