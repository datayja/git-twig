# Changelog

This log starts with one consolidated entry for the feature set available in
v0.3.0, including features introduced in earlier releases. Future entries will
describe changes from this baseline after they are implemented and verified.

## Unreleased

## [0.9.0] — 2026-12-09

`git twig new --no-track -b ...` and `--track -b ...` now stay on the native
copy-on-write path, the npm package works across repeated runs under `pnpm`
without build scripts, and every protocol model in `specs/` now passes
inductive proofs in `spock 0.14`.

### Changed

- `git twig new --no-track -b <branch> <path> [<commit>]` and the same form with
  `--track` now use native CoW; before, either flag delegated the whole creation
  to stock Git. Git still creates the branch and applies the flag, so the
  upstream is what `git worktree add` leaves. The flag must come before `-b`;
  after the branch name, or with `--detach` (which Git refuses), creation
  delegates as before. Issue #18 (datayja).
- Protocol models in `specs/` now target `spock 0.14` and include inductive
  proofs verified with `spock prove` in CI (including an unbounded layout
  adoption proof across arbitrary checkout counts).

### Fixed

- The `git-twig` npm package no longer replaces `bin/git-twig.js` with the
  native binary on install or first run, and no longer runs a `postinstall`
  script. `pnpm` bakes `node bin/git-twig.js` into its shim at install time,
  so overwriting the launcher broke every run after the first. The launcher now
  always spawns the bundled platform binary through Node and is never mutated.
  Issue #17 (nunnsy).

## [0.8.0] — 2026-12-08

The `git-twig` npm package now publishes directly from the GitHub Actions
release pipeline through npm trusted publishing, with Sigstore provenance. The
`git-twig` CLI itself is unchanged from 0.7.0.

### Changed

- The release workflow's `npm` job no longer passes `registry-url` to
  `actions/setup-node`, which left a literal `_authToken=${NODE_AUTH_TOKEN}` in
  `.npmrc` and turned npm OIDC token exchange failures into `404 Not Found`. It
  also passes `--loglevel=verbose` to `npm publish` so OIDC errors print
  directly, and adds a `workflow_dispatch` `verify-npm-oidc` job to check npm
  trusted publishing before tagging without publishing.

## [0.7.0] — 2026-12-08

Interrupts, failing hooks and concurrent writers no longer leave staging or a
half-installed worktree behind unannounced, and `git twig new` matches
`git worktree add` across over 100 compared creation forms. Linux release
binaries are static and run on any distribution, `adopt` works in submodules,
and on macOS a worktree beside untracked trees takes seconds, not minutes.

### Added

- `git twig adopt` works in a Git submodule. Its linked worktrees move into
  the layout, and on macOS can be compacted, while the submodule's own checkout
  stays where its superproject keeps it; asking to move that checkout is
  refused. Worktrees that contain submodules are still refused. Issue #15
  (paralin).
- A drop-in parity suite runs over 100 creation forms through both
  `git worktree add` and `git twig new` on identical clones and compares
  everything a caller can observe: exit status and Git's messages, refs,
  upstreams, reflogs and configuration, the worktree registry and metadata,
  each checkout's files, HEAD, index format and status, anything left beside
  the repository, and what the post-checkout hook saw. Each form also states
  whether Twig must clone it natively or delegate it. It runs on macOS, Linux
  and Windows.
- `specs/` models how creation, adoption, compaction and index installation
  behave under interrupts, crashes and concurrent writers, with
  [spock](https://spock.leostera.dev). Each fix below that came from a model
  keeps a model of the old design, which must still find the bug. CI checks
  the models, and [semguard](https://semguard.leostera.dev) checks the code
  against its packs and two project rules: no `create_dir_all` and no
  replacing rename in Twig's own code, unless the line says why.

### Changed

- Linux release archives, the Homebrew formula and the npm package's Linux
  binaries now come from static musl builds (`x86_64-unknown-linux-musl` and
  `aarch64-unknown-linux-musl`), so they run on any distribution instead of only
  hosts with a compatible glibc. Release builds assert each Linux archive is
  statically linked, the rebuild workflow repairs either architecture, and one
  target list drives the formula, Scoop, npm and rebuild scripts. The static
  binary creates worktrees 3–6% slower than glibc's: on Linux XFS, built from
  one commit and run in five paired rounds, the Linux kernel took 9.68 s
  instead of 9.15 s, OpenClaw 13.11 s instead of 12.59 s and Pulumi docs
  2.91 s instead of 2.83 s. What Twig shares is the same. Raw runs are in
  `bench/results/libc-comparison/2026-12-08`. Issue #16 (nunnsy).
- Website: the twig mark sprouts when the page opens. The stem grows, the
  leaves unfurl from the bottom up, and the face opens its eyes. Afterwards it
  blinks and sways now and then, only while it is on screen, and drawing
  nothing in between. With reduced motion it appears whole and still. The page
  also starts lower instead of against the top edge.

### Fixed

- macOS: untracked and ignored files inside tracked directories are no longer
  copied into staging and deleted again. A directory is cloned whole only when
  everything in it is tracked; the directories leading to untracked entries are
  cloned file by file, and every clean directory beside them is still cloned
  whole. With nested worktrees and their `node_modules` under a tracked
  `.claude/`, creating a worktree went from over 10 minutes to about 5 s in the
  report, and from 7.1 s to 1.0 s in our reproduction. A clean repository pays
  one extra pass over its tracked directories: about 1 s on Kibana's 136k
  files. Issue #12 (luigiplr).
- A read error while verifying shared files is retried once before creation
  falls back to stock Git. On macOS disk images, reading a freshly cloned file
  occasionally failed with an error macOS does not define ("Unknown error:
  999"), and three benchmark creates fell back to stock Git without sharing.
- Creating a worktree in a repository with `worktree.useRelativePaths` set no
  longer fails. While registering, `git worktree add` upgrades the repository
  format to version 1 and records `extensions.relativeworktrees`; the
  post-registration checkout recheck read that write as a policy change, so the
  first creation in such a repository was left registered but empty, with its
  staging retained. Later creations worked only because the format had already
  migrated. The recheck now exempts those two registration writes, and any other
  extension change still fails it. Issue #14.
- Twig builds for musl Linux targets, such as Nix `pkgsStatic` and Alpine
  builds. musl declares `ioctl`'s request as `int` where glibc uses
  `unsigned long`, and the deduplication request was typed for glibc only.
  Rust's musl also has no `renameat2` wrapper, so the binary did not link;
  adoption now makes the system call directly, which also links against glibc
  older than 2.28. CI builds a static binary for both musl architectures and
  runs the whole suite with it, natively, on XFS. Issue #13 (wito-dev).
- The post-checkout hook runs as `git worktree add` runs it. A relative
  `core.hooksPath`, such as husky's generated and ignored `.husky/_`, now names
  the source checkout's directory, as in Git; Twig looked in the new worktree,
  where the hook usually does not exist, and silently ran nothing. The hook
  also no longer sees `GIT_DIR` set: with it, Git commands the hook ran from a
  subdirectory took that subdirectory for the top of the worktree. `GIT_PREFIX`
  is the caller's, as in Git. Hooks configured with `hook.<name>.event` use
  stock Git.
- New worktrees carry what Git's checkout leaves: `ORIG_HEAD`, the
  "reset: moving to HEAD" reflog entry, the index's cache tree, and the index
  format Git chooses. With `feature.manyFiles` or `index.version=4`, Twig's
  worktrees kept index version 2 for good, and without the cache tree their
  first status and commit rebuilt it. Each step takes about 10 ms on a
  21,000-file repository.
- When Git refuses to register a worktree after Twig has staged it (a
  registered but missing destination, an ambiguous start point, an upstream two
  remotes claim), the staged files are removed instead of kept, so retrying
  does not leave one staged tree per attempt. The same holds when Twig falls
  back to stock Git, as on Linux filesystems without reflinks: its staging is
  removed before Git starts, even if Git then fails. `--detach` at an ambiguous name
  shows Git's warning, as stock Git does.
- Interrupting `git twig new` once Git starts registering no longer leaves
  anything behind unannounced. Twig stopped deferring signals there, so Ctrl+C
  while Git registered left staging behind, and one while files moved in left
  a registered, half-installed worktree, both silently. Now a signal while Git
  registers removes staging when Git leaves no checkout; one later lets the
  worktree finish and says so; and one while post-checkout runs stops Twig
  waiting, as it stops Git, and takes staging with it. Twig still terminates by
  the signal.
- Windows: Ctrl+C and Ctrl+Break while `git twig new` prepares remove its
  staging. Windows had no deferral, so any interrupt there left staging behind.
- A failing post-checkout hook no longer leaves staging behind. The worktree
  is complete and kept, as Git keeps it, so staging held nothing to inspect.
- Installing staged files and the index never replaces what someone else
  wrote. Files moved in with a check, then a plain rename, so one written in
  between was overwritten; they now move with a rename that refuses an
  occupied path, wherever the filesystem has one (not NFS or FUSE, where Twig
  still checks first). The index is installed through `index.lock`, as Git
  writes it, so an editor's `git status` in the new worktree can neither lose its
  index to Twig's nor replace Twig's with one it read before.
- Interrupting `git twig adopt` no longer leaves checkouts parked in
  `.twig/adopt-*` without a word. A signal while checkouts move finishes or
  rolls back the layout, as an error would, and says which; one later stops
  APFS compaction between files and skips sharing, saying so.
- Twig no longer recreates a Git directory that `git twig adopt` has moved
  away. It created its state directory with every missing parent, so a
  concurrent `git twig new` could recreate main's Git directory: its lock then
  excluded nothing, and the directory blocked adoption's rollback.
- APFS compaction refuses to retire an original written after verification
  with the same size. It checked only the file's identity and size, so that
  write was deleted with the original; it now checks the modification time too.
- Rebuilding a release's Linux archive wrote a `SHA256SUMS` without the Windows
  zip, naming each archive by its path in the build directory, so
  `sha256sum -c SHA256SUMS` failed on the downloads. It now lists every archive
  by its file name. Issue #16 (nunnsy).
- CI now runs Linux's test that the kernel rejects bytes changed after Twig
  compared them, and macOS's exFAT staging test. Both were ignored by default,
  and no CI step selected them. Third-party GitHub Actions are pinned to
  commits.

## [0.6.0] — 2026-11-24

Windows support: native sharing on ReFS and Dev Drive, `adopt`, Scoop and
npm installs. New worktrees are ready sooner, because their first `git status`
no longer rehashes every file. `adopt` reorganizes existing worktrees into one
layout, with offline compaction on macOS.

### Added

- Windows: native copy-on-write on ReFS and Dev Drive volumes through block
  cloning, with every shared byte verified as on macOS and Linux. NTFS volumes
  delegate to stock Git after one volume query. Builds on issue #4 (mateo-m)
  and PR #3 (InventingMaya). See RFD0027.
- Windows: `git twig adopt` layout moves, `--prepare` and in-place `--dedupe`
  on ReFS, holding both files locked against writers from comparison until
  sharing. Files open for writing or mapped are skipped.
- Windows: repositories with deep paths clone natively. Twig's staging is
  about 45 characters deeper than the worktree, so Git refused files there
  that it writes fine at the destination, and Twig fell back to stock Git.
  Git in staging now allows long paths. Without `core.longpaths`, a worktree
  with paths of 248 characters or more is left to Git.
- Windows: files smaller than one cluster are written rather than block
  cloned, because cloning cannot share a partial cluster and would move both
  the donor and the copy out of ReFS's resident storage into clusters of
  their own. In-place dedupe leaves such files alone.
- Windows CI on NTFS and a ReFS Dev Drive with native cloning required, and
  a Windows `.zip` in each release with its SHA-256.
- npm: `npm install -g git-twig` on macOS (arm64, x64), Linux (x64, arm64,
  glibc) and Windows (x64). One package carries every release binary; nothing
  is downloaded at install time, and on macOS and Linux the command becomes the
  native binary, so Node does not start for each run.
- Linux arm64 (`aarch64-unknown-linux-gnu`) release archives, also installed
  by the Homebrew formula on ARM Linux.
- Homebrew, Scoop and npm installs say how to onboard a coding agent: ask it to
  run `git twig skill` and follow it. The website offers `npm i -g git-twig`
  beside the onboarding prompt.
- Windows install with Scoop: `scoop bucket add git-twig
  https://github.com/leostera/git-twig`, then `scoop install git-twig/git-twig`.
  The release binary links the C runtime statically, so it runs without the
  Visual C++ Redistributable.
- Converted files are shared: under `core.autocrlf=true` (the Git for Windows
  default), `eol=crlf`, `ident` or `working-tree-encoding`, a donor file is kept
  when it equals the bytes `git archive` produces for it. See RFD0028.
- `core.symlinks=false` repositories no longer fall back: Git writes symlink
  entries as plain files while every other file stays shared.
- `twig-real-bench --filesystem windows-dev-drive` measures space on fresh
  ReFS Dev Drives, counting the distinct clusters files reference, because
  ReFS volume free space moves by hundreds of MiB on its own.
- Optional offline APFS compaction during adoption: `--compact` previews and
  applies verified native CoW replacements with supported target metadata and
  index contents preserved. Interactive use requires explicit saved/closed-tree
  confirmation; automation requires `--compact --offline --yes`. `--move-only`
  disables sharing. Old copies are retired only after verification with a native
  busy-file guard; failures retain both copies and a recovery journal. This is
  not safe live deduplication or a measured physical-space claim.
- `git twig adopt` discovers registered worktrees, previews a sibling layout and
  asks before relocating the original clone and linked checkouts. A single
  `--worktrees-dir` option selects a root; omitted roots are prompted and saved
  per repository after success. An optional target adopts only one checkout.
- `adopt --dry-run` previews without writes; noninteractive application requires
  `--yes` with an explicit or saved root. Atomic no-overwrite moves preserve
  dirty/staged/ignored work, repair Git links and retain a recovery journal.
  Cross-device, locked, colliding and submodule layouts are refused.
- After adoption, `git twig new -b <branch>` can use the saved root without an
  explicit destination. Linux attempts in-place sharing after relocation; move-only
  macOS adoption reports sharing unchanged. Explicit v0.5 `--prepare`/`--dedupe` modes remain
  sharing-only and never replace live files.

### Changed

- Shared files are read once, not twice. The stat data of every verified file
  is recorded in the installed index, so the first `git status` in a new
  worktree no longer rehashes every file. Verification itself is unchanged
  ([RFD0024](docs/rfds/RFD0024-verified-index-reuse.md)). Issue #9 (dsfaccini).
- Files under automatic text detection that `git archive` certifies also have
  their stat data recorded, so converted checkouts skip the rehash too.
- README benchmark times include each new worktree's first `git status`, and
  their multipliers use the same totals. Issue #8 (dsfaccini).
- README benchmarks compare `git worktree` and Twig on macOS APFS, Linux XFS,
  Btrfs and Windows Dev Drive side by side, from 0.6.0 raw runs on each platform.
- On Linux, large inventories are cloned on up to eight threads.
- A donor with deleted tracked files, or tracked paths replaced by a symlink,
  directory or other entry, no longer disables sharing for the whole worktree.
  Git writes those paths and the remaining files are still shared.
- Clone normalization skips `chmod` for files that already have checkout
  permissions.
- The bundled skill (`git twig skill`) covers Windows adoption and dedupe,
  shared converted files, identity-only includes, LFS and partial clones,
  which options use stock Git, what happens when the revision moves, the trace
  lines that prove native sharing, and how a client creation hook reports its
  path. Help, the manual and the skill name ReFS and Dev Drives.
- Website: it opens on the visitor's OS, with a Windows switch; the chart reads
  the README's 0.6.0 results and the headline shows its largest saving; and
  `/llms.txt` onboards Windows.

### Fixed

- `adopt` on a layout that is already adopted says nothing moved, rather than
  "Layout adopted".
- macOS: files in a new worktree inherit ACL entries from the destination's
  parent, as files Git writes do. Whole-directory clones kept each donor file's
  own ACL; staging that inherited an ACL now clones file by file.
- `git twig new` briefly creates its metadata bootstrap in `.twig/` beside the
  destination, instead of a `.git-twig-stage-*` folder, and removes `.twig/`
  once it is empty.
- Adoption and compaction no longer leave a `.twig-adopt-*` or `.twig-compact-*`
  folder beside the checkouts after every run. Compaction recovery lives in
  `.git/twigs/compact`. Adoption parks checkouts in one `.twig/` folder beside
  the main clone, because main and its Git directory move through it. Both are
  removed once nothing needs recovering, and kept only after a failure.
- `adopt` lists each checkout once, shows destinations relative to the root,
  and no longer previews compaction for macOS `--yes` runs, which only move.
- `git twig remove` deletes worktrees whose absolute paths exceed the system
  limit (1024 bytes on macOS). Git unregistered them, failed with "File name
  too long" and left the directory behind. Twig finishes deleting only the
  checkout Git has just unregistered, so Git's checks for changes and locks
  still apply.
- macOS offline compaction no longer reports its primitives unavailable when
  an indexer such as Spotlight briefly opens the capability probe's files.
- SIGINT, SIGTERM or SIGHUP before registration removes this invocation's
  staging, which bulk directory clones can briefly fill with ignored files, and
  starts no stock Git fallback. Later interrupts still retain staging; SIGKILL
  cannot be handled. Issue #10 (dsfaccini).
- A revision that moves while Twig verifies its clones no longer registers the
  moved commit: `--detach` registers the verified commit, and `-b` delegates to
  stock Git before registering if its start point moved. Issue #7 (dsfaccini).
- Conditional config includes (`includeIf`) no longer force stock Git when the
  included files set only identity, signing, remote, credential or alias
  settings, which never change checkout bytes. Includes that set anything else,
  include further files, or use relative paths still delegate. From issue #4
  (mateo-m).
- Windows: a repository on a volume mounted at a folder, rather than a drive
  letter, now clones natively. Twig asked which volume held the mount point
  itself and sent every creation to stock Git. Adoption no longer refuses a
  main checkout directly under such a folder.
- `core.eol=native` is CRLF in Git for Windows; `text` paths are no longer left
  with LF line endings there.
- Probe atomic no-overwrite directory renames before relocating any worktree.
  Drivers such as NTFS-3g that reject the primitive are refused without moving
  user data; there is no overwrite-prone ordinary-rename fallback.
- Blobless partial clones no longer fetch one blob per file. Tree listings stop
  asking for blob sizes, and a target that needs blobs written by Git is left
  to stock Git, which fetches absent blobs in one batch.
- On macOS, new worktrees no longer inherit the donor's extended attributes
  (including quarantine) or BSD flags such as hidden and immutable.
- A branch name Git would refuse (already existing or invalid) is refused before
  any checkout is staged, so a mistyped command no longer retains a full clone.
- Repositories with a separate Git directory, including submodules, share from
  the checkout Twig runs in rather than always delegating to Git.
- Staging is removed even when a tracked path is too long under the staging
  prefix, or (exFAT) when `._name` companion files vanish during removal.
- Immutable donor files, tracked or ignored, no longer force a fallback and
  leave undeletable staging that retained ignored bytes under Git metadata.

## [0.5.0] — 2026-11-17

Share unchanged files across revisions and more checkout policies, and inspect
existing worktrees with experimental adoption tools.

### Added

- Bounded same-filesystem donor selection across target revisions, while keeping
  private raw-byte verification and source indexes unchanged.
- Git-written builtin ident/encoding exceptions without losing other sharing.
- Verified NUL-bearing blobs stay shared under automatic CRLF policies; forced
  text conversion and dirty donor bytes still go through Git.
- Branch tracking setup no longer appears as a conversion-policy change.
- Gitlink directories no longer disable sharing for other files. Initialized
  donor submodules are never copied or recursively checked out.
- Conversion rules on symlinks/gitlinks do not disable unrelated sharing, and
  core.symlinks=false only delegates when the target has symlink entries.
- Agent skill guidance for choosing a checkout, creating task branches, and
  asking before cleanup, without requiring client-specific lifecycle hooks.

### Verification and benchmarks

- Differential revision/donor cases, dirty/staged source preservation, private
  writes, concurrent creators and deterministic interruption/race coverage.
- Linux filesystem coverage includes native XFS/Btrfs, tested OverlayFS layouts,
  NTFS drivers and portable-filesystem fallback subsets.
- Frozen checkout campaigns across XFS, Btrfs and default/case-sensitive APFS,
  with separate timing/allocation observations and retained failed/unstable points.
- Generated README tables for the frozen v0.5 candidate against stock Git and
  source-built v0.4; the website compares only stock Git with the latest candidate.
  Synthetic workload results remain separate from historical real-repository
  benchmarks; no blanket speedup or adoption-space-savings claim.

### Experimental

- `git twig adopt` inspects matching current tracked bytes in existing linked
  worktrees without restoring HEAD or changing the index/registration. Default
  mode and `--dry-run` are read-only; `--prepare` retains private verified clones.
- Linux `adopt --dedupe` shares identical ranges in place through FIDEDUPERANGE,
  preserving inode identity and open-writer/mapping behavior. Native XFS/Btrfs
  tests include stale-comparison rejection, private writes and dirty/staged data.
  APFS live replacement remains unsupported; preparation is not compaction, and
  reported logical/kernel bytes are not measured exclusive allocation savings.
- Adoption candidates must be tracked in both checkouts; ignored/untracked donor
  files are excluded even when the target tracks the same path.
- `adopt --prepare` rejects filesystems that cannot enforce private scratch
  permissions before writing candidate contents, retaining only an empty directory.
- Linux adoption CI independently probes cloning and deduplication, including
  safe refusal on unsupported filesystems and OverlayFS lower-layer restrictions.
  exFAT/VFAT coverage remains a regular-file portable subset, not POSIX parity.

External filters on regular files, sparse checkout, conditional config includes and
relative attribute-file configuration remain conservative whole-request fallbacks.

## [0.4.0] — 2026-11-17

### Fixed

- Reduce regular-file verification overhead by batching unfiltered Git blob hashes
  of private clones instead of inflating target blobs through a pipe (#5).
- Clarify that private staging is retained only if creation fails; successful
  creation still removes its owned staging directory.

- Distinguish absent attributes from literal filter names such as `unset` and
  `unspecified`; these filters can no longer bypass native eligibility checks.
- Verify private clone bytes against raw target blobs rather than trusting a
  normalized clean-filter/index comparison.
- Resolve attributes from the target index, not dirty, staged or untracked
  source attribute files. Recheck policy before registration and installation;
  retain partial state on a post-registration policy change.
- Delegate before staging when copied worktree configuration contains relative
  includes whose resolution would change in the new worktree; keep consistent
  ordinary worktree overrides and absolute includes eligible.

### Added

- Bounded parallel raw hashing for large file inventories, with length-based
  rejection of oversized dirty donors and opt-in verification phase timings.

- Native coverage for supported identity-checkout policies, including
  `text=auto eol=lf` and applicable `core.autocrlf=input` configurations.
- Hybrid creation: Git writes files requiring line-ending conversion or whose
  candidate bytes differ; other verified files retain copy-on-write sharing.
- Trace counts for verified file clones and Git-written paths.
- Specific fallback reasons for unsupported requests, configuration, hooks and
  destinations; attribute refusals name the escaped path, attribute and value.
- Differential and failure tests for line endings, literal attribute values,
  attribute precedence, dirty policies, mapped donors, private writes, SHA-256
  repositories, unusual paths and policy changes during creation.
- CI coverage for the minimum supported Git 2.40 on macOS and Linux.
External filters, ident expansion, working-tree encodings, conditional config
includes and relative attribute-file configuration remain conservative
whole-request fallbacks. Other-revision cloning, braiding and re-sharing are
not included.

## [0.3.0] — 2026-11-16

### Worktree creation

- `git twig new` creates ordinary Git linked worktrees with native copy-on-write
  file sharing on macOS/APFS and Linux Btrfs or reflink-enabled XFS.
- Native creation supports explicit new branches (`-b`) and detached worktrees
  (`--detach`) at the source checkout's current `HEAD`.
- Git owns worktree registration, branch validation and shared repository data.
  Native creation runs the post-checkout hook after installation.
- Private clones use Git-based verification against the requested commit;
  uncommitted changes and untracked or ignored files are not intentionally
  inherited. Writes do not modify source files; source hardlinks are never used.
- macOS clones tracked subtrees in bulk and prunes unrelated entries. Linux
  clones tracked regular files individually. Executable modes and symlinks are
  handled as Git checkout entries.
- Existing destinations are not overwritten. Owned staging lives under the
  common Git directory in `twigs/staging`; successful operations clean their
  staging, while failed or interrupted attempts retain it for inspection.

### Commands and agent support

- `new` is the creation command. `add` is rejected with guidance to use `new`.
- `list`, `remove`, `move`, `lock`, `unlock`, `prune` and `repair` delegate to Git.
  Machine-readable listing is available through `list --porcelain [-z]`.
- `git twig skill` prints bundled agent instructions without requiring a checkout.
- Short help, subcommand help and `--version` work outside a repository.
- `TWIG_TRACE=1` reports native backend selection or fallback.
- The website serves agent setup instructions at
  <https://twig.leostera.dev/llms.txt> and provides a copyable onboarding prompt.

### Installation

- One `git-twig` Cargo package contains the CLI and Rust library.
- Homebrew and GitHub release archives provide macOS arm64/x86_64 and Linux
  x86_64 binaries. Homebrew and archives include the `git-twig(1)` manual.
- Requires Git 2.40+; building from source requires Rust 1.95+.

### Compatibility limits

- Native CoW requires source, destination and common Git metadata on the same
  supported filesystem. Other revisions, unsupported options/filesystems and
  unsupported checkout semantics delegate to `git worktree`.
- Native coverage excludes conversion attributes such as `text=auto eol=lf`,
  non-false `core.autocrlf`, sparse checkouts, submodules and certain hooks.
  This is not full native coverage of Git's checkout behavior.
- Failed installation can leave a partial registered worktree; inspect retained
  state before retrying. There is no automatic repair or sweep of old staging.
- JSON listing, commit/integration queues and re-sharing existing worktrees are
  not available in this release. macOS binaries are not signed or notarized.

[0.9.0]: https://github.com/leostera/git-twig/releases/tag/v0.9.0
[0.8.0]: https://github.com/leostera/git-twig/releases/tag/v0.8.0
[0.7.0]: https://github.com/leostera/git-twig/releases/tag/v0.7.0
[0.6.0]: https://github.com/leostera/git-twig/releases/tag/v0.6.0
[0.5.0]: https://github.com/leostera/git-twig/releases/tag/v0.5.0
[0.4.0]: https://github.com/leostera/git-twig/releases/tag/v0.4.0
[0.3.0]: https://github.com/leostera/git-twig/releases/tag/v0.3.0
