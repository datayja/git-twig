//! Native CoW materialization with Git-owned linked-worktree bookkeeping.
mod adopt;
mod archive;
mod checkout;
#[cfg(target_os = "macos")]
mod compact;
mod donor;
#[cfg(unix)]
mod file_bytes;
mod index;
mod native;
mod objects;
mod registry;
mod remove;
mod rename;
mod sharing;
mod signals;
mod snapshot;
mod staging;
mod tree;
#[cfg(windows)]
mod windows;

use anyhow::{Context, Result, bail, ensure};
use std::{
    env,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};
use tree::{Entry, Kind};

/// Execute supported creation requests natively; delegate everything else to Git.
pub fn run(cwd: &Path, args: &[OsString]) -> Result<i32> {
    if args.first().is_some_and(|arg| arg == "adopt") {
        return adopt::run(cwd, &args[1..]);
    }
    if args.first().is_some_and(|arg| arg == "remove") {
        return remove::run(cwd, args);
    }
    ensure!(
        args.first().is_none_or(|arg| arg != "add"),
        "\'add\' has been removed; use \'git twig new\'"
    );
    // A remembered root supplies a destination only when one was omitted.
    // Both native preparation and fallback consume Git worktree arguments.
    let mut git_args = adopt::creation_args(cwd, args)?;
    if git_args.first().is_some_and(|arg| arg == "new") {
        git_args[0] = "add".into();
    }
    let args = &git_args;
    let mut staging = staging::Staging::default();
    let result = run_request(cwd, args, &mut staging);
    // A deferred signal stops creation before registration or fallback, so nothing refers
    // to this staging. Remove it: bulk directory clones can hold ignored files.
    if let Some(signal) = signals::resume() {
        staging.cleanup("interrupted before registration");
        signals::raise(signal);
    }
    if matches!(result, Ok(0)) {
        staging.cleanup("command succeeded");
    }
    result
}

fn run_request(cwd: &Path, args: &[OsString], staging: &mut staging::Staging) -> Result<i32> {
    if let Some(request) = AddRequest::parse(args) {
        signals::defer();
        match prepare(cwd, &request, staging) {
            Ok(prepared) => return install(cwd, args, &request, prepared, staging),
            Err(error) => {
                ensure!(signals::resume().is_none(), "interrupted before fallback");
                trace(&format!("stock Git: {error:#}"));
                // Nothing was registered and nothing refers to this staging:
                // free it before Git writes its own checkout, whatever Git does.
                staging.cleanup("falling back to stock Git");
            }
        }
    } else if args.first().is_some_and(|arg| arg == "add") {
        trace(
            "stock Git: creation options require Git; native creation supports -b (after --track or --no-track) or --detach, a destination, and an optional revision",
        );
    }
    stock(cwd, args)
}

fn stock(cwd: &Path, args: &[OsString]) -> Result<i32> {
    Ok(git(cwd)
        .arg("worktree")
        .args(args)
        .status()?
        .code()
        .unwrap_or(1))
}

fn trace(message: &str) {
    if env::var_os("TWIG_TRACE").is_some() {
        // Prefix every line: a delegation reason may quote Git's own
        // multi-line error, which must not read as this command's.
        for line in message.trim_end().lines() {
            eprintln!("git-twig: {line}");
        }
    }
}

#[derive(Debug)]
struct AddRequest {
    branch: Option<OsString>,
    destination: PathBuf,
    revision: OsString,
    detach: bool,
}

impl AddRequest {
    fn parse(args: &[OsString]) -> Option<Self> {
        if args.first()? != "add" {
            return None;
        }
        let mut index = 1;
        let mut branch = None;
        // Git creates the branch from these arguments, so it applies the flag itself.
        let track = matches!(args.get(index)?.to_str(), Some("--track" | "--no-track"));
        index += usize::from(track);
        // With --detach Git refuses a tracking flag: leave that refusal to Git.
        let detach = !track && matches!(args.get(index)?.to_str(), Some("--detach" | "-d"));
        if args.get(index)? == "-b" {
            let name = args.get(index + 1)?;
            if name.is_empty() || name.to_string_lossy().starts_with('-') {
                return None;
            }
            branch = Some(name.clone());
            index += 2;
        } else if detach {
            index += 1;
        } else {
            // Without a branch, Git infers one from the path: delegate to Git.
            return None;
        }
        let destination = args.get(index)?;
        if destination.is_empty() || destination.to_string_lossy().starts_with('-') {
            return None;
        }
        index += 1;
        let revision = args.get(index).cloned().unwrap_or_else(|| "HEAD".into());
        if revision.to_str().is_none()
            || revision.to_string_lossy().starts_with('-')
            || args.len() > index + 1
        {
            return None;
        }
        Some(Self {
            branch,
            destination: destination.into(),
            revision,
            detach,
        })
    }
}

fn resolve_commit(root: &Path, revision: &OsString) -> Result<String> {
    Ok(resolve_commit_noting(root, revision)?.0)
}

/// The commit, and Git's warnings while naming it, such as an ambiguous refname.
fn resolve_commit_noting(root: &Path, revision: &OsString) -> Result<(String, Vec<u8>)> {
    let output = checked(
        git(root)
            .arg("rev-parse")
            .arg("--verify")
            .arg(format!("{}^{{commit}}", revision.to_string_lossy())),
    )?;
    Ok((text(output.stdout)?, output.stderr))
}

struct Prepared {
    root: PathBuf,
    destination: PathBuf,
    stage: PathBuf,
    commit: String,
    /// What Git said resolving the revision. Detached registration names the
    /// commit, so Git cannot repeat it; stock `git worktree add` would.
    warnings: Vec<u8>,
    entries: Vec<Entry>,
    policy: checkout::Policy,
}

fn prepare(cwd: &Path, request: &AddRequest, staging: &mut staging::Staging) -> Result<Prepared> {
    let started = std::time::Instant::now();
    ensure!(
        cfg!(any(target_os = "macos", target_os = "linux", windows)),
        "native CoW is supported only on macOS, Linux and Windows"
    );
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_COMMON_DIR",
        "GIT_ATTR_SOURCE",
        "GIT_REPLACE_REF_BASE",
    ] {
        ensure!(
            env::var_os(key).is_none(),
            "environment override {key} requires stock Git"
        );
    }
    let root = output_path(checked(git(cwd).args(["rev-parse", "--show-toplevel"]))?.stdout)?;
    let (commit, warnings) = resolve_commit_noting(&root, &request.revision)?;
    if let Some(branch) = &request.branch {
        ensure_new_branch(&root, branch)?;
    }
    ensure!(
        !config_true(&root, "core.sparseCheckout")
            && !config_true(&root, "core.sparseCheckoutCone"),
        "sparse checkout requires stock Git"
    );
    let destination = if request.destination.is_absolute() {
        request.destination.clone()
    } else {
        cwd.join(&request.destination)
    };
    ensure!(
        !destination.try_exists()? && fs::symlink_metadata(&destination).is_err(),
        "destination already exists: {:?}",
        destination
    );
    let parent = destination.parent().context("destination has no parent")?;
    ensure!(
        parent.is_dir(),
        "destination parent does not exist: {parent:?}"
    );
    let parent = native::canonicalize(parent)?;
    let destination = parent.join(destination.file_name().context("destination has no name")?);
    objects::ensure_literal_objects(&root)?;
    checkout::ensure_relocatable_worktree_config(&root)?;
    // Blob sizes bound verification work, but asking for them would fetch every
    // absent blob of a partial clone one at a time.
    let lazy = objects::fetches_lazily(&root)?;
    let listing = if lazy { "-rz" } else { "-rlz" };
    let entries = tree::parse(
        &checked(git(&root).args(["ls-tree", listing, "--full-tree", &commit]))?.stdout,
    )?;
    // Reference/index hooks run while Git registers or initializes the worktree.
    // They may themselves call Twig: never hold our registrar lock across them.
    let hook = output_path(checked(git(&root).args(["rev-parse", "--git-path", "hooks"]))?.stdout)?;
    let configured_hooks = git(&root)
        .args(["config", "--get-regexp", r"^hook\..*\.event$"])
        .output()?;
    let hooks = root.join(hook);
    // Git runs configured hooks through its own runner, with the new
    // worktree's GIT_DIR exported; `git worktree add` runs them without it.
    ensure!(
        !configured_hooks
            .stdout
            .split(|byte| byte.is_ascii_whitespace())
            .any(|word| word == b"post-checkout"),
        "configured post-checkout hooks require stock Git"
    );
    for event in ["reference-transaction", "post-index-change"] {
        let configured = configured_hooks
            .stdout
            .split(|byte| byte.is_ascii_whitespace())
            .any(|word| word == event.as_bytes());
        ensure!(
            !configured && fs::symlink_metadata(hooks.join(event)).is_err(),
            "{event} hook requires stock Git to avoid reentrant registration locks"
        );
    }
    #[cfg(windows)]
    windows::ensure_block_cloning(&parent)?;
    #[cfg(windows)]
    windows::ensure_paths_fit(
        config_true(&root, "core.longpaths"),
        &destination,
        entries.iter().map(|entry| entry.path.as_path()),
    )?;
    let stage = staging.create(&root, &destination)?;
    let data = stage.join("data");
    fs::create_dir(&data)?;
    let index = stage.join("index");
    let checkout = checkout::Checkout::new(&root, &data, &index)?;
    checkout.initialize(&commit)?;
    let policy = checkout.policy(&entries)?;
    let modes = native::FileModes::new(&stage)?;
    // Listing peer Git metadata must share the registrar lock: another Twig may
    // otherwise be between creating its worktree directory and writing commondir.
    let mut donor = {
        let _registration_lock = lock_registration(&root)?;
        donor::choose(&root, &parent, &entries)?
    };
    if !policy.native_symlinks {
        donor.candidates.retain(|entry| entry.kind != Kind::Symlink);
    }
    trace(&format!(
        "donor: {:?}, {} matching target paths",
        donor.root,
        donor.candidates.len()
    ));
    let snapshot_started = std::time::Instant::now();
    let directories = snapshot::materialize(&donor.root, &data, &donor.candidates, &modes)?;
    let snapshot_elapsed = snapshot_started.elapsed();
    #[cfg(target_os = "macos")]
    trace(&format!("APFS directory clones: {directories}"));
    #[cfg(not(target_os = "macos"))]
    let _ = directories;
    ensure!(
        signals::received().is_none(),
        "interrupted before verification"
    );
    let verification_started = std::time::Instant::now();
    let certified = checkout.repair(&root, &commit, &entries, &policy, lazy)?;
    checkout.record(&commit, &entries, &certified)?;
    trace(&format!(
        "native preparation: snapshot {:.3}s; raw verification/repair {:.3}s; total {:.3}s",
        snapshot_elapsed.as_secs_f64(),
        verification_started.elapsed().as_secs_f64(),
        started.elapsed().as_secs_f64()
    ));
    Ok(Prepared {
        root,
        destination,
        stage,
        commit,
        warnings,
        entries,
        policy,
    })
}

/// Git refuses an invalid or existing branch before registering anything. Leave
/// that refusal to Git now, rather than discover it after staging a checkout
/// that failure handling would then retain.
fn ensure_new_branch(root: &Path, branch: &OsString) -> Result<()> {
    let name = git(root)
        .args(["check-ref-format", "--branch"])
        .arg(branch)
        .output()?;
    ensure!(name.status.success(), "branch name {branch:?} is not valid");
    let reference = format!("refs/heads/{}", text(name.stdout)?);
    let exists = git(root)
        .args(["show-ref", "--verify", "--quiet", &reference])
        .status()?
        .success();
    ensure!(!exists, "branch {branch:?} already exists");
    Ok(())
}

fn install(
    cwd: &Path,
    args: &[OsString],
    request: &AddRequest,
    prepared: Prepared,
    staging: &mut staging::Staging,
) -> Result<i32> {
    // Git enumerates peer worktree metadata while registering. Serialize Twig registrars
    // so none observes a peer between mkdir and writing commondir/HEAD.
    let registration_lock = lock_registration(&prepared.root)?;
    let data = prepared.stage.join("data");
    let index = prepared.stage.join("index");
    prepared.policy.ensure_same(
        &checkout::Checkout::new(&prepared.root, &data, &index)?.policy(&prepared.entries)?,
    )?;
    // Checked before any fallback below, so an interrupt never starts one.
    // Signals stay deferred until the worktree is complete or Twig stops: an
    // interrupt never leaves a half-installed worktree or staging unannounced.
    // specs/staging_lifecycle.spock.
    ensure!(
        signals::received().is_none(),
        "interrupted before registration"
    );
    // The requested revision may name a ref that moved after preparation resolved it.
    let mut register = git(cwd);
    register.args(["worktree", "add", "--no-checkout"]);
    if request.detach {
        use std::io::Write;
        let _ = std::io::stderr().write_all(&prepared.warnings);
        register
            .arg("--detach")
            .arg(&request.destination)
            .arg(&prepared.commit);
    } else if resolve_commit(&prepared.root, &request.revision)
        .is_ok_and(|commit| commit == prepared.commit)
    {
        // Git needs the start point as named to set up upstream tracking for the branch.
        // The ref can still move before Git resolves it; finish_install rejects that.
        register.args(&args[1..]);
    } else {
        drop(registration_lock);
        trace("stock Git: requested revision moved during native preparation");
        staging.cleanup("falling back to stock Git");
        return stock(cwd, args);
    }
    #[cfg(target_os = "macos")]
    trace("APFS CoW: verified tracked files");
    #[cfg(target_os = "linux")]
    trace("Linux reflink CoW: verified tracked files");
    #[cfg(windows)]
    trace("Windows block clone CoW: verified tracked files");
    // Preserve Git's branch validation and registration. No fallback after this mutation.
    let status = register.status()?;
    if !status.success() {
        // Git refused (or was interrupted), and its own cleanup left no
        // checkout: nothing refers to this staging, as before registration.
        // A registered or partial destination keeps it for inspection.
        if fs::symlink_metadata(&prepared.destination).is_err() {
            staging.cleanup("Git refused registration");
        } else {
            eprintln!(
                "git-twig: Git left {} behind; staging retained at {}",
                prepared.destination.display(),
                prepared.stage.display()
            );
            // `run` removes staging on a deferred signal, which only holds
            // while nothing refers to it.
            if let Some(signal) = signals::resume() {
                signals::raise(signal);
            }
        }
        return Ok(status.code().unwrap_or(1));
    }
    let installed = finish_install(&prepared).with_context(|| {
        format!(
            "partial worktree retained at {}; staging retained at {}; inspect before retrying",
            prepared.destination.display(),
            prepared.stage.display()
        )
    });
    if let Err(error) = installed {
        // The partial worktree keeps its staging, so `run` must not treat a
        // later signal as one before registration.
        if let Some(signal) = signals::resume() {
            eprintln!("git-twig: interrupted: {error:#}");
            signals::raise(signal);
        }
        return Err(error);
    }
    // The worktree is complete; staging holds nothing left to inspect, hook
    // or no hook, so it goes whatever post-checkout does. It holds the hook's
    // shim until then, so signals stay deferred and post-checkout stops
    // waiting for the hook at one, as Git dies at one.
    // Do not hold the registry lock across user hooks (which may invoke Twig again).
    drop(registration_lock);
    let hooked = signals::received()
        .is_none()
        .then(|| post_checkout(cwd, &prepared));
    staging.cleanup("worktree complete");
    if let Some(signal) = signals::resume() {
        let destination = prepared.destination.display();
        match hooked {
            None => eprintln!(
                "git-twig: interrupted after creating {destination}; post-checkout hook not run"
            ),
            Some(_) => eprintln!(
                "git-twig: interrupted while post-checkout ran; {destination} is complete"
            ),
        }
        signals::raise(signal);
    }
    hooked.unwrap_or(Ok(0))
}

/// Runs post-checkout as `git worktree add` does: the hook Git finds from the
/// source checkout (a relative core.hooksPath, like husky's, names the
/// source's directory), with zero/target/1 arguments, in the new worktree,
/// with GIT_DIR and GIT_WORK_TREE unset and the caller's GIT_PREFIX. Plain
/// `git hook run` there would look in the new worktree and export its
/// GIT_DIR, which misleads Git commands the hook runs from a subdirectory.
/// Git still runs it, through a shim that restores that environment.
fn post_checkout(cwd: &Path, prepared: &Prepared) -> Result<i32> {
    let zero = "0".repeat(prepared.commit.len());
    let run = [
        "hook",
        "run",
        "--ignore-missing",
        "post-checkout",
        "--",
        &zero,
        &prepared.commit,
        "1",
    ];
    let found = output_path(
        checked(git(&prepared.root).args(["rev-parse", "--git-path", "hooks/post-checkout"]))?
            .stdout,
    )?;
    let hook = prepared.root.join(found);
    let Some(runnable) = runnable_hook(&hook) else {
        if fs::symlink_metadata(&hook).is_err() {
            return Ok(0);
        }
        // Not executable: Git skips it with a hint naming it as found from
        // the source checkout, exactly as `git worktree add` reports it.
        return Ok(git(&prepared.root).args(run).status()?.code().unwrap_or(1));
    };
    let prefix = text(checked(git(cwd).args(["rev-parse", "--show-prefix"]))?.stdout)?;
    let shims = prepared
        .stage
        .parent()
        .context("staging has no container")?
        .join("hooks");
    fs::create_dir(&shims)?;
    let shim = shims.join("post-checkout");
    fs::write(&shim, POST_CHECKOUT_SHIM)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&shim, fs::Permissions::from_mode(0o700))?;
    }
    let mut command = git(&prepared.destination);
    command
        .arg("-c")
        .arg(format!("core.hooksPath={}", shims.display()))
        .args(run)
        .env("GIT_TWIG_HOOK", runnable)
        .env("GIT_TWIG_PREFIX", prefix);
    // `-c` extends GIT_CONFIG_PARAMETERS; the shim restores the caller's.
    match env::var_os("GIT_CONFIG_PARAMETERS") {
        Some(parameters) => command.env("GIT_TWIG_CONFIG_PARAMETERS", parameters),
        None => command.env_remove("GIT_TWIG_CONFIG_PARAMETERS"),
    };
    wait_unless_interrupted(command)
}

/// Waits for `command` until a deferred signal arrives, then stops waiting
/// and leaves it running, as Git leaves a hook when a signal ends Git. Polls
/// from 1 ms, doubling to 10 ms: a hook's end is seen at most 10 ms late.
fn wait_unless_interrupted(mut command: Command) -> Result<i32> {
    let mut child = command.spawn()?;
    let mut pause = std::time::Duration::from_millis(1);
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(status.code().unwrap_or(1));
        }
        ensure!(signals::received().is_none(), "interrupted");
        std::thread::sleep(pause);
        pause = (pause * 2).min(std::time::Duration::from_millis(10));
    }
}

const POST_CHECKOUT_SHIM: &str = r#"#!/bin/sh
# git-twig: run post-checkout with the environment `git worktree add` gives it.
hook=$GIT_TWIG_HOOK
GIT_PREFIX=$GIT_TWIG_PREFIX
export GIT_PREFIX
if test -n "${GIT_TWIG_CONFIG_PARAMETERS+set}"
then
	GIT_CONFIG_PARAMETERS=$GIT_TWIG_CONFIG_PARAMETERS
	export GIT_CONFIG_PARAMETERS
else
	unset GIT_CONFIG_PARAMETERS
fi
unset GIT_DIR GIT_WORK_TREE GIT_TWIG_HOOK GIT_TWIG_PREFIX GIT_TWIG_CONFIG_PARAMETERS
exec "$hook" "$@"
"#;

/// The hook Git would run at this path, as it decides: executable on Unix;
/// on Windows any file, or the path with `.exe`. The shim's `sh` takes
/// forward slashes.
fn runnable_hook(hook: &Path) -> Option<OsString> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(hook.as_os_str().as_bytes()).ok()?;
        // SAFETY: a NUL-terminated path; access only reads it.
        let executable = unsafe { libc::access(path.as_ptr(), libc::X_OK) } == 0;
        (executable && hook.is_file()).then(|| hook.as_os_str().to_owned())
    }
    #[cfg(windows)]
    {
        let exe = hook.with_extension("exe");
        [hook, exe.as_path()]
            .into_iter()
            .find(|path| path.is_file())
            .map(|path| path.to_string_lossy().replace('\\', "/").into())
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = hook;
        None
    }
}

/// The one Twig folder beside checkouts, `<parent>/.twig`, for work that
/// cannot live in Git metadata because it moves checkouts themselves. It must
/// be a directory, not a link, that only this user can change: whoever can
/// write to it could swap what Twig parks there.
fn state_folder(parent: &Path) -> Result<PathBuf> {
    let folder = parent.join(".twig");
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    match builder.create(&folder) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
        result => result.with_context(|| format!("cannot create {folder:?}"))?,
    }
    let metadata = fs::symlink_metadata(&folder)?;
    ensure!(metadata.is_dir(), "{folder:?} is not a directory");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid has no preconditions.
        let user = unsafe { libc::geteuid() };
        ensure!(
            metadata.uid() == user && metadata.mode() & 0o022 == 0,
            "{folder:?} must be owned by this user and writable by no one else"
        );
    }
    Ok(folder)
}

fn state_directory(root: &Path) -> Result<PathBuf> {
    let common_dir = output_path(
        checked(git(root).args(["rev-parse", "--path-format=absolute", "--git-common-dir"]))?
            .stdout,
    )?;
    let state_dir = common_dir.join("twigs");
    ensure_directory(&state_dir)?;
    Ok(state_dir)
}

/// Create `path` unless it exists, never its parents. Twig's state lives in a
/// Git directory that adoption may move after Git named it; recreating that
/// directory would give a second registration lock that excludes nothing, and
/// a folder that blocks adoption's rollback. specs/adopt_layout.spock.
fn ensure_directory(path: &Path) -> Result<()> {
    match fs::create_dir(path) {
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        result => result.with_context(|| format!("cannot create {}", path.display())),
    }
}

fn lock_registration(root: &Path) -> Result<fs::File> {
    let state_dir = state_directory(root)?;
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(state_dir.join("registration.lock"))?;
    lock.lock()
        .context("cannot lock Git worktree registration")?;
    Ok(lock)
}

fn finish_install(prepared: &Prepared) -> Result<()> {
    // The ref may have moved while staging; never install files for a different HEAD.
    let actual = text(checked(git(&prepared.destination).args(["rev-parse", "HEAD"]))?.stdout)?;
    ensure!(
        actual == prepared.commit,
        "destination HEAD moved during creation"
    );
    let data = prepared.stage.join("data");
    let index = prepared.stage.join("index");
    prepared.policy.ensure_same(
        &checkout::Checkout::new(&prepared.destination, &data, &index)?
            .policy(&prepared.entries)?,
    )?;
    for entry in fs::read_dir(&data)? {
        let entry = entry?;
        let target = prepared.destination.join(entry.file_name());
        // No-replace, not check-then-rename: whatever appears in the
        // destination after Git creates it is never overwritten.
        rename::exclusive_where_supported(&entry.path(), &target)
            .context("destination changed during installation")?;
    }
    // The staged index already records what verification read. Installing it,
    // rather than building an empty one, spares the first status a second read.
    let git_dir = output_path(
        checked(git(&prepared.destination).args(["rev-parse", "--absolute-git-dir"]))?.stdout,
    )?;
    // Git's protocol: only whoever holds index.lock writes the index. Hold it,
    // so another Git in the new worktree (an editor's status) neither has its
    // index replaced nor replaces this one with what it read before.
    // specs/index_install.spock.
    // Created exclusively, as Git creates it, which every filesystem supports.
    let lock = git_dir.join("index.lock");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&lock)
        .context("destination index changed during installation: another Git holds index.lock")?;
    // semguard: -no-replacing-rename -- replaces only the lock file created just above
    if let Err(error) = fs::rename(&index, &lock) {
        let _ = fs::remove_file(&lock);
        return Err(error).context("cannot install the index");
    }
    if fs::symlink_metadata(git_dir.join("index")).is_ok() {
        // semguard: -no-replacing-rename -- back to the private staging path it just left
        fs::rename(&lock, &index).with_context(|| {
            format!(
                "destination index changed during installation; once no Git runs there, remove {}",
                lock.display()
            )
        })?;
        bail!("destination index changed during installation");
    }
    // semguard: -no-replacing-rename -- Git's protocol lets index.lock's holder replace the index
    fs::rename(&lock, git_dir.join("index"))?;
    // Moving a top-level entry changes its own ctime. Git rehashes only those.
    checked(git(&prepared.destination).args([
        "-c",
        "submodule.recurse=false",
        "update-index",
        "-q",
        "--refresh",
    ]))?;
    // Git's checkout is `reset --hard`, which also records ORIG_HEAD and a
    // "reset: moving to HEAD" reflog entry. A soft reset writes exactly those.
    checked(git(&prepared.destination).args(["reset", "--soft", "HEAD"]))?;
    trace(&format!("shared repository: {}", prepared.root.display()));
    Ok(())
}

fn config_true(root: &Path, key: &str) -> bool {
    git(root)
        .args(["config", "--bool", "--get", key])
        .output()
        .is_ok_and(|result| result.stdout == b"true\n")
}

fn git(cwd: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(cwd);
    command
}

/// Drain Git output while feeding input, so large batches cannot fill both pipes.
fn checked_with_input(command: &mut Command, input: Vec<u8>) -> Result<Output> {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut stdin = child.stdin.take().context("missing Git input pipe")?;
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output();
    let written = writer
        .join()
        .map_err(|_| anyhow::anyhow!("Git input writer panicked"))?;
    let output = output?;
    ensure!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    written?;
    Ok(output)
}

fn checked(command: &mut Command) -> Result<Output> {
    let output = command.output().context("cannot execute Git")?;
    ensure!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(output)
}

fn text(mut bytes: Vec<u8>) -> Result<String> {
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok(String::from_utf8(bytes)?)
}

fn output_path(mut bytes: Vec<u8>) -> Result<PathBuf> {
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
    }
    Ok(native::git_path(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(words: &[&str]) -> bool {
        AddRequest::parse(&words.iter().map(OsString::from).collect::<Vec<_>>()).is_some()
    }
    #[test]
    fn parses_only_the_supported_subset() {
        assert!(parse(&["add", "-b", "feature", "../feature"]));
        assert!(parse(&["add", "--detach", "../feature", "HEAD"]));
        assert!(parse(&["add", "-d", "../feature", "HEAD~1"]));
        assert!(parse(&["add", "--no-track", "-b", "a", "b", "origin/main"]));
        assert!(parse(&["add", "--track", "-b", "a", "b", "origin/main"]));
        for words in [
            vec!["add"],
            vec!["add", "-b"],
            vec!["add", "-B", "a", "b"],
            vec!["add", "-b", "a", "b", "HEAD", "extra"],
            vec!["list"],
            vec!["add", "-b", "a", "--help"],
            vec!["add", "--no-track"],
            vec!["add", "--no-track", "--detach", "b"],
            vec!["add", "--no-track", "--track", "-b", "a", "b"],
            vec!["add", "-b", "a", "--no-track", "b"],
        ] {
            assert!(!parse(&words));
        }
    }
}
