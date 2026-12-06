# RFD0013 — Staging lifecycle and repository-independent help

- Status: implementation snapshot
- Author: leostera
- Date: 2026-11-16

## Decision and motivation

Keep materialized staging under the common Git directory in `twigs/staging`, not
beside user worktrees. Remove only this invocation's staging once the worktree
is complete, whatever its post-checkout hook then does (amended; first kept
after a failing hook), when falling back to Git (amended; first only once the
fallback succeeded), after SIGHUP, SIGINT or SIGTERM before registration
(amended; Ctrl+C and Ctrl+Break on Windows too), and after Git refuses
registration without leaving a checkout (amended; drop-in parity).
Retain other failed or interrupted operations for diagnosis, and say so.
Existing leftovers are never discovered or deleted automatically.

Provide short help before repository discovery. Git itself intercepts top-level
`git twig --help` for a man-page lookup: install a manual with Homebrew and binary
archives, and document `git twig -h` as the portable form, including Cargo installs.
Subcommand help, particularly `git twig add --help`, works outside a checkout.

## Staging contract

Git registration still occurs only after verification. Staging and destination
must be on the same filesystem before attempting a native install; otherwise
use Git before registration rather than fail halfway through a cross-device move.

A private, empty bootstrap directory briefly inherits the destination parent's
GID, setgid and default ACL, then moves into the operation's private Git-metadata
container before materialization. The bootstrap is a private `stage-<id>`
directory in `.twig/` beside the destination, removed with `.twig/` once empty
(amended; it was first a `.git-twig-stage-*` sibling). `.twig/` passes on what
the destination's parent passes on, as every level below it does. The bootstrap
is never the destination itself: while that exists empty, a concurrent creation
hands it to Git, which accepts an empty directory, and both would own it. On macOS, staging
that inherited an ACL clones file by file rather than whole directories, since a
directory clone keeps each donor file's own ACL while a new file inherits its
directory's, as Git's files do. This preserves the Linux inheritance contract
in [RFD0012](RFD0012-linux-correctness-and-measurement.md), without attempting to
reconstruct ACLs or chown into groups unavailable to the invoking user. Mode
probes and the checkout data live under that inherited directory. The outer
container and every bootstrap are exclusively created, never reused.

Success cleanup is explicit, not an unconditional Drop action. Post-registration
failure retains its worktree and staging. A failing post-checkout hook keeps the
worktree and its exit status, as Git does, but the worktree is complete, so
staging holds nothing to inspect and goes (amended; first retained, unannounced).
Moving staged files into the destination never replaces a path that appeared
there after Git created it, where the filesystem refuses an occupied destination
atomically (APFS, ReFS, NTFS, XFS, Btrfs, ext4). Elsewhere, such as NFS or FUSE,
Twig checks just before a plain rename, which a racing writer can still beat
(amended; first checked, then renamed everywhere). The staged index moves into
the new worktree's Git directory through `index.lock`, which Twig creates
exclusively, as any Git writer does, on every filesystem: another Git there,
such as an editor's status, neither has its index replaced nor replaces Twig's
with one it read before (amended; first checked, then renamed;
specs/index_install.spock). When Git refuses
registration (a registered but missing destination, an ambiguous start point,
an upstream two remotes claim, a branch name another one blocks) and its own
cleanup leaves no destination, nothing refers to the staged files and Git's
message explains the refusal: they are removed, so a tool that retries does not
keep one staged tree per attempt (amended; first retained like any failure). Cleanup failure
warns with the retained path but does not turn an otherwise successful creation
into a failure. No glob, stale-PID sweep, or deletion of a previously existing
path is part of cleanup. A crash during bootstrap relocation can retain an empty
`.twig/stage-<id>` beside the destination; diagnostics/cleanup remain scoped to
the current invocation when it is still running.

Native creation defers SIGHUP, SIGINT and SIGTERM, and on Windows Ctrl+C and
Ctrl+Break (amended; Windows first had no deferral), until the worktree is
complete or Twig stops (amended; first until registration started).
Bulk APFS directory clones ([RFD0010](RFD0010-bulk-directory-cloning.md)) briefly
hold ignored and untracked files until pruning, and nothing refers to staging
before registration. A deferred signal therefore stops work at the next check
(before verification, fallback or registration), removes this invocation's
staging, and terminates by that signal; Git children in the foreground process
group fail on the same interrupt. Neither registration nor stock-Git fallback
starts after it. A signal while Git registers stops Git too; when Git leaves no
checkout, staging goes as before registration, otherwise Twig names what Git
left and the retained staging. A signal while Twig installs the staged files
lets installation finish or, when its Git children fail on the same interrupt,
stops with the error that names the partial worktree; Twig then terminates by
that signal. One after the worktree is complete skips the post-checkout hook,
says so, removes staging and terminates by it. One while the hook runs stops
Twig waiting for it, as it ends Git, and Twig removes staging, which holds the
hook's shim, says the worktree is complete and terminates by it; the hook may
still be running, as Git leaves it (amended; the dispositions first returned
just before registration, so a signal from then on leaked staging or left a
half-installed worktree without a word; specs/staging_lifecycle.spock). Ignored
or already handled signals are left alone. SIGKILL cannot be handled and retains
staging like any other crash. On Windows, a process started with Ctrl+C ignored
keeps ignoring it, and termination exits with STATUS_CONTROL_C_EXIT.

## Help and documentation

Bundle `git-twig.1` and install it from both Homebrew source and stable archives.
Cargo does not install manual pages; its users use `git twig -h` or the binary's
`git-twig --help`. Short help explains supported commands and common add options;
Git's manual remains authoritative for the full delegated worktree option set.
Document `git -C main twig add -b feat/x ../feat-x HEAD` and make the same-checkout
HEAD requirement explicit. This does not create a new fast path for older commits.

## Validation

Test native success cleanup, successful fallback cleanup, removal on SIGINT and
SIGTERM before and during registration, a complete worktree and no staging after
a signal once installed or while the hook runs, Windows console interrupts, private retained staging on
native failure, no staging after a failing hook,
linked-source common-directory placement, concurrent creators, restrictive umasks
and Linux setgid inheritance. Preserve existing cross-filesystem and
byte-verification tests. Drive help through the real `git` external-command
dispatcher outside a repository, not only the binary. Check manual packaging,
generated formula installation and package contents.

## Alternatives and limits

Leaving successful staging behind is simpler but creates unbounded user-visible
clutter. Moving it without accounting for filesystem and inherited metadata can
break otherwise valid checkouts. Directly creating under Git metadata changes
Linux GID/default-ACL inheritance. Copying ACLs and chowning introduces additional
platform-specific failure modes. A short private bootstrap is the smaller change.

This is not general crash recovery or a cleanup command for old artifacts. No
benchmark speedup or compatibility expansion is claimed by this lifecycle change.
