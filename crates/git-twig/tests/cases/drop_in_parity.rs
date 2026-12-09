//! Drop-in parity with `git worktree add`, form by form.
//!
//! Every case runs `git worktree add ARGS` in one clone and `git twig new ARGS`
//! in an identical twin, then compares everything a caller can observe: the
//! exit status and Git's messages, refs, upstreams and reflogs, local
//! configuration, the worktree registry and each worktree's metadata, every new
//! checkout's files, HEAD, index and status, what else appeared beside the
//! repository, and what the post-checkout hook saw. The forms are the ones
//! tools use and the edge cases around them.
//!
//! Each case also names the route Twig must take. A native form that silently
//! starts delegating keeps its results but loses its savings, so it fails here;
//! a delegated form must never be cloned natively.
use super::*;
use anyhow::Context;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    /// Cloned by Twig wherever the filesystem can clone.
    Native,
    /// Handed to stock Git unchanged.
    Stock,
    /// Depends on the platform, for example on case-insensitive refs.
    Either,
}

type Prepare = fn(&Path) -> Result<()>;

struct Case {
    label: &'static str,
    /// Where both commands run, relative to each twin's root.
    cwd: &'static str,
    /// `{side}` is the twin's root and `{sha}`/`{short}` the seeded HEAD.
    args: Vec<&'static str>,
    route: Route,
    /// Runs in each twin's repository before the command.
    prepare: Option<Prepare>,
    env: Vec<(&'static str, &'static str)>,
    bare: bool,
}

fn case(label: &'static str, args: &[&'static str], route: Route) -> Case {
    Case {
        label,
        cwd: "repo",
        args: args.to_vec(),
        route,
        prepare: None,
        env: Vec::new(),
        bare: false,
    }
}

impl Case {
    fn prepared(mut self, prepare: Prepare) -> Self {
        self.prepare = Some(prepare);
        self
    }
    fn from(mut self, cwd: &'static str) -> Self {
        self.cwd = cwd;
        self
    }
    fn env(mut self, key: &'static str, value: &'static str) -> Self {
        self.env.push((key, value));
        self
    }
    fn bare(mut self) -> Self {
        self.bare = true;
        self
    }
}

/// The repository both twins clone: two commits, a nested tree, an executable,
/// a symlink and a name with a space; an annotated and a lightweight tag; a
/// branch behind HEAD and one that only the remote will have.
fn seed(f: &Fixture) -> Result<()> {
    let source = &f.source;
    fs::create_dir_all(source.join("dir/nested"))?;
    fs::write(source.join("dir/a.txt"), "a\n")?;
    fs::write(source.join("dir/nested/b.txt"), "b\n")?;
    fs::write(source.join("space name.txt"), "space\n")?;
    fs::write(source.join("run.sh"), "#!/bin/sh\necho run\n")?;
    git(source, &["add", "."])?;
    git(source, &["update-index", "--chmod=+x", "run.sh"])?;
    git(source, &["tag", "-a", "v1", "-m", "v1"])?;
    git(source, &["branch", "existing"])?;
    git(source, &["commit", "-m", "tree"])?;
    commit_symlink(f, "link", "dir/a.txt")?;
    git(source, &["tag", "light"])?;
    git(source, &["branch", "remote-only"])?;
    Ok(())
}

/// A clone with its own identity and a local branch tracking `origin/existing`.
fn twin(f: &Fixture, side: &Path, bare: bool) -> Result<PathBuf> {
    fs::create_dir(side)?;
    let repo = side.join("repo");
    let mut clone = vec!["clone", "--quiet"];
    if bare {
        clone.push("--bare");
    }
    let origin = f.source.to_str().context("origin path")?;
    let destination = repo.to_str().context("twin path")?;
    clone.extend([origin, destination]);
    git(side, &clone)?;
    git(&repo, &["config", "user.name", "Twin"])?;
    git(&repo, &["config", "user.email", "twin@example.invalid"])?;
    if !bare {
        git(&repo, &["branch", "--quiet", "existing", "origin/existing"])?;
    }
    Ok(repo)
}

/// Commits with fixed dates, so both twins create the same commit.
fn commit_fixed(repo: &Path, message: &str) -> Result<()> {
    checked(
        command("git", repo)
            .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
            .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
            .args(["commit", "--quiet", "-m", message])
            .output()?,
    )?;
    Ok(())
}

fn run(command: Command) -> Result<Output> {
    #[cfg(unix)]
    return bounded_output(command);
    #[cfg(not(unix))]
    {
        let mut command = command;
        Ok(command.output()?)
    }
}

fn native_required() -> bool {
    cfg!(target_os = "macos") || std::env::var_os("TWIG_TEST_REQUIRE_NATIVE").is_some()
}

/// Runs one case on both twins and returns what differs.
fn differences(case: &Case) -> Result<Vec<String>> {
    let f = Fixture::new()?;
    seed(&f)?;
    let sha = text(git(&f.source, &["rev-parse", "HEAD"])?.stdout);
    let short = text(git(&f.source, &["rev-parse", "--short", "HEAD"])?.stdout);
    let mut seen = Vec::new();
    for side in ["stock", "twig"] {
        let root = f.root.join(side);
        let repo = twin(&f, &root, case.bare)?;
        if let Some(prepare) = case.prepare {
            prepare(&repo).with_context(|| format!("preparing the {side} twin"))?;
        }
        let side_text = root.to_str().context("twin path")?;
        let args: Vec<String> = case
            .args
            .iter()
            .map(|arg| {
                arg.replace("{side}", side_text)
                    .replace("{sha}", &sha)
                    .replace("{short}", &short)
            })
            .collect();
        let mut command = if side == "stock" {
            let mut stock = super::command("git", &root.join(case.cwd));
            stock.args(["worktree", "add"]);
            stock
        } else {
            let mut twig = super::command(env!("CARGO_BIN_EXE_git-twig"), &root.join(case.cwd));
            twig.arg("new");
            twig
        };
        command.args(&args);
        for (key, value) in &case.env {
            command.env(key, value.replace("{side}", side_text));
        }
        let output = run(command)?;
        seen.push((root, observe(&f, side, &output, case.bare)?, output));
    }
    let (_, stock, _) = &seen[0];
    let (twig_root, twig, output) = &seen[1];
    let mut differences = Vec::new();
    for key in stock.keys().chain(twig.keys()).collect::<BTreeSet<_>>() {
        let (expected, actual) = (stock.get(key), twig.get(key));
        if expected != actual {
            differences.push(format!(
                "{key}\n      git:  {}\n      twig: {}",
                show(expected),
                show(actual)
            ));
        }
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let native = stderr.contains("CoW: verified tracked files");
    let reason = stderr
        .lines()
        .find(|line| line.starts_with("git-twig: stock Git"))
        .unwrap_or("no reason given");
    match case.route {
        Route::Stock if native => differences.push("cloned natively; must use stock Git".into()),
        Route::Native if !native && native_required() => {
            differences.push(format!("used stock Git: {reason}"))
        }
        _ => {}
    }
    let common = common_dir(&twig_root.join("repo"))?;
    let stages = match fs::read_dir(common.join("twigs/staging")) {
        Ok(entries) => entries.count(),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => 0,
        Err(error) => return Err(error.into()),
    };
    // No form leaves staging behind: Git's own outcomes, refusals and
    // failing hooks included. specs/staging_lifecycle.spock.
    if stages != 0 {
        differences.push(format!("retained {stages} staging directories"));
    }
    Ok(differences)
}

fn show(value: Option<&String>) -> String {
    value.map_or("(absent)".into(), |value| {
        value.replace('\n', "\n            ")
    })
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8_lossy(&bytes).trim_end().to_string()
}

fn common_dir(repo: &Path) -> Result<PathBuf> {
    Ok(PathBuf::from(text(
        git(
            repo,
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?
        .stdout,
    )))
}

/// Everything observable about one twin after the command, keyed for diffing.
fn observe(
    f: &Fixture,
    side: &str,
    output: &Output,
    bare: bool,
) -> Result<BTreeMap<String, String>> {
    let root = f.root.join(side);
    let repo = root.join("repo");
    let common = common_dir(&repo)?;
    let normal = |bytes: &[u8]| normalize(&String::from_utf8_lossy(bytes), &root);
    let mut seen = BTreeMap::new();
    seen.insert("exit".into(), format!("{:?}", output.status.code()));
    // Git's own diagnostics, once each: Twig may resolve a revision more than once.
    let messages: BTreeSet<String> = String::from_utf8_lossy(&output.stderr)
        .lines()
        .filter(|line| {
            ["fatal:", "error:", "warning:", "hint:"]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .map(|line| normalize(line, &root))
        .collect();
    seen.insert(
        "messages".into(),
        messages.into_iter().collect::<Vec<_>>().join("\n"),
    );
    let refs = git(
        &repo,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname) %(upstream) %(symref)",
        ],
    )?;
    seen.insert("refs".into(), normal(&refs.stdout));
    seen.insert(
        "config".into(),
        normal(&git(&repo, &["config", "--local", "--list"])?.stdout),
    );
    let registry = git(&repo, &["worktree", "list", "--porcelain", "-z"])?.stdout;
    seen.insert("registry".into(), normal(&registry).replace('\0', "\n"));
    if !bare {
        let status = git(
            &repo,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--ignored",
            ],
        )?;
        seen.insert("source status".into(), normal(&status.stdout));
    }
    reflogs(&common, &common.join("logs"), &mut seen)?;
    let admin = common.join("worktrees");
    if admin.is_dir() {
        for entry in sorted(&admin)? {
            let name = entry.file_name().unwrap().to_string_lossy().into_owned();
            let mut files: Vec<String> = sorted(&entry)?
                .iter()
                .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
                .filter(|file| file != "index")
                .collect();
            files.sort();
            seen.insert(format!("admin {name}"), files.join(" "));
            for file in [
                "gitdir",
                "locked",
                "HEAD",
                "ORIG_HEAD",
                "commondir",
                "config.worktree",
            ] {
                if let Ok(bytes) = fs::read(entry.join(file)) {
                    seen.insert(format!("admin {name}/{file}"), normal(&bytes));
                }
            }
            if let Ok(index) = fs::read(entry.join("index")) {
                seen.insert(format!("admin {name}/index"), index_shape(&index));
            }
            reflogs(&common, &entry.join("logs"), &mut seen)?;
        }
    }
    for block in registry
        .split(|byte| *byte == 0)
        .collect::<Vec<_>>()
        .split(|line| line.is_empty())
        .skip(1)
    {
        let Some(path) = block
            .iter()
            .find_map(|line| line.strip_prefix(b"worktree "))
            .map(|path| PathBuf::from(String::from_utf8_lossy(path).into_owned()))
        else {
            continue;
        };
        if !path.join(".git").exists() {
            continue;
        }
        let key = normalize(&path.to_string_lossy(), &root);
        seen.insert(format!("{key} .git"), normal(&fs::read(path.join(".git"))?));
        seen.insert(format!("{key} files"), checkout_files(&path)?.join("\n"));
        // An orphan worktree's HEAD names an unborn branch.
        let head = command("git", &path)
            .args(["rev-parse", "--verify", "--quiet", "HEAD"])
            .output()?
            .stdout;
        let symbolic = command("git", &path)
            .args(["symbolic-ref", "-q", "HEAD"])
            .output()?
            .stdout;
        seen.insert(format!("{key} HEAD"), normal(&[head, symbolic].concat()));
        seen.insert(
            format!("{key} index"),
            normal(&git(&path, &["ls-files", "--stage", "-v"])?.stdout),
        );
        let status = git(
            &path,
            &[
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--ignored",
            ],
        )?;
        seen.insert(format!("{key} status"), normal(&status.stdout));
    }
    seen.insert(
        "beside the repository".into(),
        tree(&root, &common)?.join("\n"),
    );
    if let Ok(log) = fs::read(root.join("hook.log")) {
        seen.insert("post-checkout hook".into(), normal(&log));
    }
    Ok(seen)
}

/// An index file's format: version, entry count, the extensions it carries,
/// and whether its trailing checksum is skipped (`index.skipHash`). SHA-1 only.
fn index_shape(index: &[u8]) -> String {
    let word = |at: usize| u32::from_be_bytes(index[at..at + 4].try_into().unwrap());
    let (version, count) = (word(4), word(8));
    let mut at = 12;
    for _ in 0..count {
        let flags = u16::from_be_bytes(index[at + 60..at + 62].try_into().unwrap());
        let header = if version >= 3 && flags & 0x4000 != 0 {
            64
        } else {
            62
        };
        let name = at + header;
        if version == 4 {
            // A varint prefix-strip length, then the NUL-terminated suffix.
            let mut varint = name;
            while index[varint] & 0x80 != 0 {
                varint += 1;
            }
            let nul = index[varint + 1..].iter().position(|b| *b == 0).unwrap();
            at = varint + 1 + nul + 1;
        } else {
            let length = index[name..].iter().position(|b| *b == 0).unwrap();
            at += (header + length + 8) & !7;
        }
    }
    let trailer = index.len() - 20;
    let mut extensions = Vec::new();
    while at + 8 <= trailer {
        extensions.push(String::from_utf8_lossy(&index[at..at + 4]).into_owned());
        at += 8 + word(at + 4) as usize;
    }
    let skipped = index[trailer..].iter().all(|b| *b == 0);
    format!(
        "version {version}, {count} entries, extensions {extensions:?}, checksum skipped {skipped}"
    )
}

/// Replaces this twin's root, in either separator style and as an MSYS
/// shell prints it (`/c/...`), with `<twin>`.
fn normalize(text: &str, root: &Path) -> String {
    let native = root.to_string_lossy();
    let forward = native.replace('\\', "/");
    let mut text = text
        .replace(native.as_ref(), "<twin>")
        .replace(&forward, "<twin>");
    if let [drive, b':', b'/', ..] = forward.as_bytes() {
        let msys = format!("/{}{}", drive.to_ascii_lowercase() as char, &forward[2..]);
        text = text.replace(&msys, "<twin>");
    }
    text
}

fn sorted(directory: &Path) -> Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = fs::read_dir(directory)?
        .map(|entry| Ok(entry?.path()))
        .collect::<Result<_>>()?;
    entries.sort();
    Ok(entries)
}

/// Reflog entries without their timestamps and identities.
fn reflogs(common: &Path, directory: &Path, seen: &mut BTreeMap<String, String>) -> Result<()> {
    if !directory.is_dir() {
        return Ok(());
    }
    for entry in sorted(directory)? {
        if entry.is_dir() {
            reflogs(common, &entry, seen)?;
            continue;
        }
        let entries: Vec<String> = fs::read_to_string(&entry)?
            .lines()
            .map(|line| {
                let (update, message) = line.split_once('\t').unwrap_or((line, ""));
                let ids: Vec<&str> = update.split(' ').take(2).collect();
                format!("{} {message}", ids.join(" "))
            })
            .collect();
        let name = entry
            .strip_prefix(common)?
            .to_string_lossy()
            .replace('\\', "/");
        seen.insert(format!("reflog {name}"), entries.join("\n"));
    }
    Ok(())
}

/// Kind, executable bit, length and FNV-1a hash of every checkout entry.
fn checkout_files(root: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in sorted(&directory)? {
            let name = entry
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            if name == ".git" {
                continue;
            }
            let kind = fs::symlink_metadata(&entry)?;
            if kind.file_type().is_symlink() {
                files.push(format!("{name} -> {}", fs::read_link(&entry)?.display()));
            } else if kind.is_dir() {
                files.push(format!("{name}/"));
                pending.push(entry);
            } else {
                #[cfg(unix)]
                let executable = {
                    use std::os::unix::fs::PermissionsExt;
                    kind.permissions().mode() & 0o111 != 0
                };
                #[cfg(not(unix))]
                let executable = false;
                let bytes = fs::read(&entry)?;
                let hash = bytes.iter().fold(0xcbf29ce484222325_u64, |hash, byte| {
                    (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
                });
                files.push(format!("{name} {executable} {} {hash:016x}", bytes.len()));
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Paths beside the repository: created parents, checkouts, and anything a
/// command left behind, such as Twig's `.twig` folder.
fn tree(root: &Path, common: &Path) -> Result<Vec<String>> {
    let mut paths = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        for entry in sorted(&directory)? {
            if entry == common || entry.file_name().is_some_and(|name| name == ".git") {
                continue;
            }
            let name = entry
                .strip_prefix(root)?
                .to_string_lossy()
                .replace('\\', "/");
            let kind = fs::symlink_metadata(&entry)?;
            if kind.is_dir() {
                paths.push(format!("{name}/"));
                pending.push(entry);
            } else {
                paths.push(name);
            }
        }
    }
    paths.sort();
    Ok(paths)
}

fn check(cases: Vec<Case>) -> Result<()> {
    let total = cases.len();
    let mut failures = Vec::new();
    for case in &cases {
        for difference in differences(case).with_context(|| case.label)? {
            failures.push(format!("{}: {difference}", case.label));
        }
    }
    ensure!(
        failures.is_empty(),
        "{} differences from git worktree add across {total} forms:\n{}",
        failures.len(),
        failures.join("\n")
    );
    Ok(())
}

fn git_help_mentions(command: &[&str], option: &str) -> bool {
    Command::new("git")
        .args(command)
        .arg("-h")
        .output()
        .is_ok_and(|help| {
            [help.stdout, help.stderr]
                .iter()
                .any(|text| String::from_utf8_lossy(text).contains(option))
        })
}

#[test]
fn native_forms_match_git() -> Result<()> {
    use Route::Native;
    check(vec![
        case("-b BR DIR", &["-b", "x", "../w"], Native),
        case("-b BR DIR HEAD", &["-b", "x", "../w", "HEAD"], Native),
        case(
            "-b from a local branch",
            &["-b", "x", "../w", "main"],
            Native,
        ),
        case(
            "-b from a remote branch",
            &["-b", "x", "../w", "origin/main"],
            Native,
        ),
        case(
            "--no-track -b from a remote branch",
            &["--no-track", "-b", "x", "../w", "origin/main"],
            Native,
        ),
        case(
            "--track -b from a remote branch",
            &["--track", "-b", "x", "../w", "origin/main"],
            Native,
        ),
        case(
            "--track -b from a local branch",
            &["--track", "-b", "x", "../w", "main"],
            Native,
        ),
        case(
            "--track -b from a commit (Git refuses)",
            &["--track", "-b", "x", "../w", "{sha}"],
            Native,
        ),
        case(
            "-b from an older branch",
            &["-b", "x", "../w", "existing"],
            Native,
        ),
        case("-b from HEAD~1", &["-b", "x", "../w", "HEAD~1"], Native),
        case(
            "-b from an annotated tag",
            &["-b", "x", "../w", "v1"],
            Native,
        ),
        case(
            "-b from a peeled tag",
            &["-b", "x", "../w", "v1^{commit}"],
            Native,
        ),
        case(
            "-b from a lightweight tag",
            &["-b", "x", "../w", "light"],
            Native,
        ),
        case(
            "-b from a full commit ID",
            &["-b", "x", "../w", "{sha}"],
            Native,
        ),
        case(
            "-b from a short commit ID",
            &["-b", "x", "../w", "{short}"],
            Native,
        ),
        case(
            "-b with a nested branch name",
            &["-b", "feat/deep/x", "../w"],
            Native,
        ),
        case(
            "-b with a Unicode branch name",
            &["-b", "x-ü", "../w"],
            Native,
        ),
        case("--detach DIR", &["--detach", "../w"], Native),
        case("-d DIR", &["-d", "../w"], Native),
        case(
            "--detach at a branch",
            &["--detach", "../w", "existing"],
            Native,
        ),
        case(
            "--detach at an annotated tag",
            &["--detach", "../w", "v1"],
            Native,
        ),
        case(
            "--detach at a commit ID",
            &["--detach", "../w", "{sha}"],
            Native,
        ),
        case(
            "--detach at a remote branch",
            &["--detach", "../w", "origin/main"],
            Native,
        ),
        case(
            "--detach at an ambiguous name",
            &["--detach", "../w", "twin"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["tag", "twin", "HEAD~1"])?;
            git(repo, &["branch", "twin", "HEAD"])?;
            Ok(())
        }),
        case("absolute destination", &["-b", "x", "{side}/w"], Native),
        case(
            "destination with spaces and Unicode",
            &["-b", "x", "../w ü ñ"],
            Native,
        ),
        case(
            "decomposed Unicode destination",
            &["-b", "x", "../wu\u{308}"],
            Native,
        ),
        case(
            "destination with a trailing slash",
            &["-b", "x", "../w/"],
            Native,
        ),
        case("destination ending in /.", &["-b", "x", "../w/."], Native),
        case(
            "destination inside the checkout",
            &["-b", "x", "dir/w"],
            Native,
        ),
        case("destination inside .git", &["-b", "x", ".git/w"], Native),
        case(
            "destination named like a worktree",
            &["-b", "x", "../o2/w"],
            Native,
        )
        .prepared(|repo| {
            fs::create_dir_all(repo.join("../o1"))?;
            fs::create_dir_all(repo.join("../o2"))?;
            git(
                repo,
                &["worktree", "add", "--quiet", "-b", "first", "../o1/w"],
            )?;
            Ok(())
        }),
        case("beside a prunable worktree", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(
                repo,
                &["worktree", "add", "--quiet", "-b", "gone", "../gone"],
            )?;
            fs::remove_dir_all(repo.join("../gone"))?;
            Ok(())
        }),
        case("from a subdirectory", &["-b", "x", "../../w"], Native).from("repo/dir"),
        case("from a linked worktree", &["-b", "x", "../w"], Native)
            .from("linked")
            .prepared(|repo| {
                git(
                    repo,
                    &["worktree", "add", "--quiet", "-b", "linked", "../linked"],
                )?;
                Ok(())
            }),
        case("from a detached checkout", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["checkout", "--quiet", "--detach", "HEAD~1"])?;
            Ok(())
        }),
        case(
            "-b from the previous branch @{-1}",
            &["-b", "x", "../w", "@{-1}"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["checkout", "--quiet", "existing"])?;
            git(repo, &["checkout", "--quiet", "main"])?;
            Ok(())
        }),
        #[cfg(unix)]
        case(
            "through a symlinked parent",
            &["-b", "x", "../alias/w"],
            Native,
        )
        .prepared(|repo| {
            fs::create_dir(repo.join("../real"))?;
            std::os::unix::fs::symlink("real", repo.join("../alias"))?;
            Ok(())
        }),
    ])
}

#[test]
fn configured_repositories_match_git() -> Result<()> {
    use Route::{Native, Stock};
    check(vec![
        case("worktree.useRelativePaths", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["config", "worktree.useRelativePaths", "true"])?;
            Ok(())
        }),
        case(
            "worktree.useRelativePaths --detach",
            &["--detach", "../w"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "worktree.useRelativePaths", "true"])?;
            Ok(())
        }),
        case(
            "branch.autoSetupMerge=always",
            &["-b", "x", "../w", "existing"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "branch.autoSetupMerge", "always"])?;
            Ok(())
        }),
        case(
            "branch.autoSetupMerge=false",
            &["-b", "x", "../w", "origin/main"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "branch.autoSetupMerge", "false"])?;
            Ok(())
        }),
        case(
            "branch.autoSetupMerge=inherit",
            &["-b", "x", "../w", "main"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "branch.autoSetupMerge", "inherit"])?;
            Ok(())
        }),
        case(
            "branch.autoSetupMerge=simple",
            &["-b", "x", "../w", "origin/main"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "branch.autoSetupMerge", "simple"])?;
            Ok(())
        }),
        case(
            "branch.autoSetupRebase=always",
            &["-b", "x", "../w", "origin/main"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "branch.autoSetupRebase", "always"])?;
            Ok(())
        }),
        case(
            "git -c configuration",
            &["-b", "x", "../w", "existing"],
            Native,
        )
        .env("GIT_CONFIG_PARAMETERS", "'branch.autosetupmerge'='always'"),
        case(
            "GIT_CONFIG_COUNT configuration",
            &["-b", "x", "../w", "existing"],
            Native,
        )
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "branch.autoSetupMerge")
        .env("GIT_CONFIG_VALUE_0", "always"),
        case("extensions.worktreeConfig", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["config", "extensions.worktreeConfig", "true"])?;
            git(repo, &["config", "--worktree", "color.ui", "never"])?;
            Ok(())
        }),
        case("feature.manyFiles", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["config", "feature.manyFiles", "true"])?;
            Ok(())
        }),
        case("index.version=4", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["config", "index.version", "4"])?;
            Ok(())
        }),
        case("core.logAllRefUpdates=false", &["-b", "x", "../w"], Native).prepared(|repo| {
            git(repo, &["config", "core.logAllRefUpdates", "false"])?;
            Ok(())
        }),
        case(
            "core.warnAmbiguousRefs=false",
            &["-b", "x", "../w", "twin"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["config", "core.warnAmbiguousRefs", "false"])?;
            git(repo, &["tag", "twin", "HEAD~1"])?;
            git(repo, &["branch", "twin", "HEAD"])?;
            Ok(())
        }),
        case("sparse checkout", &["-b", "x", "../w"], Stock).prepared(|repo| {
            git(repo, &["sparse-checkout", "set", "dir"])?;
            Ok(())
        }),
        case("worktree.guessRemote", &["../remote-only"], Stock).prepared(|repo| {
            git(repo, &["config", "worktree.guessRemote", "true"])?;
            Ok(())
        }),
    ])
}

#[test]
fn delegated_forms_match_git() -> Result<()> {
    use Route::Stock;
    let mut cases = vec![
        case("DIR infers a branch", &["../w"], Stock),
        case("DIR with an existing branch", &["../w", "existing"], Stock),
        case(
            "DIR with a remote-only branch",
            &["../w", "remote-only"],
            Stock,
        ),
        case(
            "--guess-remote DIR",
            &["--guess-remote", "../remote-only"],
            Stock,
        ),
        case(
            "--no-guess-remote DIR",
            &["--no-guess-remote", "../remote-only"],
            Stock,
        ),
        case(
            "-b BR --no-track (the flag after the branch)",
            &["-b", "x", "--no-track", "../w", "origin/main"],
            Stock,
        ),
        case(
            "--no-track --detach",
            &["--no-track", "--detach", "../w", "origin/main"],
            Stock,
        ),
        case(
            "-- before the path",
            &["-b", "x", "--", "../w", "origin/main"],
            Stock,
        ),
        case("options after the path", &["../w", "-b", "x"], Stock),
        case(
            "-B with a new branch",
            &["-B", "x", "../w", "origin/main"],
            Stock,
        ),
        case(
            "-B resets an existing branch",
            &["-B", "existing", "../w", "main"],
            Stock,
        ),
        case(
            "--no-checkout",
            &["--no-checkout", "-b", "x", "../w"],
            Stock,
        ),
        case("--checkout", &["--checkout", "-b", "x", "../w"], Stock),
        case("-f", &["-f", "-b", "x", "../w"], Stock),
        case("--quiet", &["--quiet", "-b", "x", "../w"], Stock),
        case("--lock", &["--lock", "-b", "x", "../w"], Stock),
        case(
            "--lock --reason",
            &["--lock", "--reason", "agent", "-b", "x", "../w"],
            Stock,
        ),
        case(
            "-b from a commit search",
            &["-b", "x", "../w", ":/seed"],
            Stock,
        ),
        case(
            "-b from a merge base",
            &["-b", "x", "../w", "main...existing"],
            Stock,
        ),
        case(
            "--detach at - (the previous branch)",
            &["--detach", "../w", "-"],
            Stock,
        )
        .prepared(|repo| {
            git(repo, &["checkout", "--quiet", "existing"])?;
            git(repo, &["checkout", "--quiet", "main"])?;
            Ok(())
        }),
        case(
            "missing parent directories",
            &["-b", "x", "../p/q/w"],
            Stock,
        ),
        case("an empty existing directory", &["-b", "x", "../w"], Stock).prepared(|repo| {
            fs::create_dir(repo.join("../w"))?;
            Ok(())
        }),
        case("GIT_DIR", &["-b", "x", "../w"], Stock).env("GIT_DIR", "{side}/repo/.git"),
        case("GIT_DIR and GIT_WORK_TREE", &["-b", "x", "../w"], Stock)
            .env("GIT_DIR", "{side}/repo/.git")
            .env("GIT_WORK_TREE", "{side}/repo"),
        case("from inside .git", &["-b", "x", "../../w"], Stock).from("repo/.git"),
        case("bare repository -b", &["-b", "x", "../w", "main"], Stock).bare(),
        case(
            "bare repository --detach",
            &["--detach", "../w", "main"],
            Stock,
        )
        .bare(),
    ];
    if git_help_mentions(&["worktree", "add"], "--orphan") {
        cases.push(case("--orphan", &["--orphan", "-b", "x", "../w"], Stock));
    }
    if git_help_mentions(&["worktree", "add"], "relative-paths") {
        cases.push(case(
            "--relative-paths",
            &["--relative-paths", "-b", "x", "../w"],
            Stock,
        ));
        cases.push(case(
            "--no-relative-paths",
            &["--no-relative-paths", "-b", "x", "../w"],
            Stock,
        ));
    }
    check(cases)
}

/// Git refuses these. Twig must refuse them the same way and keep no staging,
/// whether it noticed before staging or Git refused registration afterwards.
#[test]
fn refusals_match_git_and_leave_nothing_behind() -> Result<()> {
    use Route::{Either, Native, Stock};
    // Symlink destinations are added on Unix only.
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut cases = vec![
        case("-b an existing branch", &["-b", "existing", "../w"], Stock),
        case("-b an invalid branch name", &["-b", "a..b", "../w"], Stock),
        case("-b HEAD", &["-b", "HEAD", "../w"], Stock),
        case(
            "-b @{-1} without a previous branch",
            &["-b", "@{-1}", "../w"],
            Stock,
        ),
        case(
            "-b with a case-colliding name",
            &["-b", "Existing", "../w"],
            Either,
        ),
        case(
            "a revision that does not exist",
            &["-b", "x", "../w", "nope"],
            Stock,
        ),
        case(
            "a tree, not a commit",
            &["-b", "x", "../w", "HEAD^{tree}"],
            Stock,
        ),
        case(
            "--detach at a revision that does not exist",
            &["--detach", "../w", "nope"],
            Stock,
        ),
        case("a branch checked out elsewhere", &["../w", "main"], Stock),
        case("a non-empty destination", &["-b", "x", "../w"], Stock).prepared(|repo| {
            fs::create_dir(repo.join("../w"))?;
            fs::write(repo.join("../w/keep"), "keep\n")?;
            Ok(())
        }),
        case("a file destination", &["-b", "x", "../w"], Stock).prepared(|repo| {
            fs::write(repo.join("../w"), "file\n")?;
            Ok(())
        }),
        case(
            "a destination under a file",
            &["-b", "x", "../w/inner"],
            Stock,
        )
        .prepared(|repo| {
            fs::write(repo.join("../w"), "file\n")?;
            Ok(())
        }),
        case("the checkout itself", &["-b", "x", "."], Stock),
        case("an unborn HEAD", &["-b", "x", "../w"], Stock).prepared(|repo| {
            git(repo, &["checkout", "--quiet", "--orphan", "unborn"])?;
            Ok(())
        }),
        case(
            "a registered, missing destination",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["worktree", "add", "--quiet", "-b", "old", "../w"])?;
            fs::remove_dir_all(repo.join("../w"))?;
            Ok(())
        }),
        case(
            "a locked, missing destination",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            git(
                repo,
                &["worktree", "add", "--quiet", "--lock", "-b", "old", "../w"],
            )?;
            fs::remove_dir_all(repo.join("../w"))?;
            Ok(())
        }),
        case(
            "--detach at a registered, missing destination",
            &["--detach", "../w"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["worktree", "add", "--quiet", "-b", "old", "../w"])?;
            fs::remove_dir_all(repo.join("../w"))?;
            Ok(())
        }),
        case(
            "-b from an ambiguous name",
            &["-b", "x", "../w", "twin"],
            Native,
        )
        .prepared(|repo| {
            git(repo, &["tag", "twin", "HEAD~1"])?;
            git(repo, &["branch", "twin", "HEAD"])?;
            Ok(())
        }),
        case(
            "an upstream two remotes claim",
            &["-b", "x", "../w", "origin/main"],
            Native,
        )
        .prepared(|repo| {
            let url = text(git(repo, &["remote", "get-url", "origin"])?.stdout);
            git(repo, &["remote", "add", "mirror", &url])?;
            git(
                repo,
                &[
                    "config",
                    "remote.mirror.fetch",
                    "+refs/heads/*:refs/remotes/origin/*",
                ],
            )?;
            Ok(())
        }),
    ];
    #[cfg(unix)]
    cases.extend([
        case("a symlink to a directory", &["-b", "x", "../w"], Stock).prepared(|repo| {
            fs::create_dir(repo.join("../target"))?;
            std::os::unix::fs::symlink("target", repo.join("../w"))?;
            Ok(())
        }),
        case("a dangling symlink", &["-b", "x", "../w"], Stock).prepared(|repo| {
            std::os::unix::fs::symlink("missing", repo.join("../w"))?;
            Ok(())
        }),
    ]);
    check(cases)
}

/// Records what the hook sees, beside the twin: arguments, directory, Git's
/// environment, the repository it finds from a subdirectory, and ORIG_HEAD.
const LOGGING_HOOK: &str = r#"#!/bin/sh
out="$(git rev-parse --path-format=absolute --git-common-dir)/../../hook.log"
{
  echo "argv: $*"
  echo "cwd: $(pwd -P)"
  env | grep '^GIT_' | sort
  echo "toplevel: $(git rev-parse --show-toplevel)"
  echo "from dir: $(cd dir && git rev-parse --show-toplevel --show-prefix | tr '\n' ' ')"
  echo "status: $(git status --porcelain | wc -l | tr -d ' ')"
  echo "ORIG_HEAD: $(git rev-parse --verify --quiet ORIG_HEAD)"
} >> "$out"
"#;

/// Git for Windows runs any hook file, through its own `sh`.
fn install_hook(directory: &Path, body: &str) -> Result<()> {
    fs::create_dir_all(directory)?;
    let hook = directory.join("post-checkout");
    fs::write(&hook, body)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// A path as a hook's shell takes it: forward slashes, which `sh -c` does not
/// read as escapes.
fn shell_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn logging_hook(repo: &Path) -> Result<()> {
    install_hook(&repo.join(".git/hooks"), LOGGING_HOOK)
}

#[test]
fn post_checkout_hooks_match_git() -> Result<()> {
    use Route::{Native, Stock};
    let mut cases = vec![
        case("-b", &["-b", "x", "../w"], Native).prepared(logging_hook),
        case("--detach", &["--detach", "../w"], Native).prepared(logging_hook),
        case("from a subdirectory", &["-b", "x", "../../w"], Native)
            .from("repo/dir")
            .prepared(logging_hook),
        case("from a linked worktree", &["-b", "x", "../w"], Native)
            .from("linked")
            .prepared(|repo| {
                git(
                    repo,
                    &["worktree", "add", "--quiet", "-b", "linked", "../linked"],
                )?;
                logging_hook(repo)
            }),
        case("with git -c configuration", &["-b", "x", "../w"], Native)
            .env("GIT_CONFIG_PARAMETERS", "'color.ui'='never'")
            .prepared(logging_hook),
        case("absolute core.hooksPath", &["-b", "x", "../w"], Native).prepared(|repo| {
            let hooks = repo.join("../hooks");
            install_hook(&hooks, LOGGING_HOOK)?;
            git(repo, &["config", "core.hooksPath", &shell_path(&hooks)])?;
            Ok(())
        }),
        // A relative core.hooksPath names the source checkout's directory, as
        // husky's generated, ignored `.husky/_` relies on.
        case(
            "tracked relative core.hooksPath",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            install_hook(&repo.join("hooks"), LOGGING_HOOK)?;
            git(repo, &["add", "hooks"])?;
            commit_fixed(repo, "hooks")?;
            git(repo, &["config", "core.hooksPath", "hooks"])?;
            Ok(())
        }),
        case(
            "untracked relative core.hooksPath",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            install_hook(&repo.join("hooks"), LOGGING_HOOK)?;
            git(repo, &["config", "core.hooksPath", "hooks"])?;
            Ok(())
        }),
        case("a hook that fails", &["-b", "x", "../w"], Native).prepared(|repo| {
            install_hook(
                &repo.join(".git/hooks"),
                &format!("{LOGGING_HOOK}exit 23\n"),
            )
        }),
        case(
            "a hook that edits the checkout",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            let body = format!("{LOGGING_HOOK}echo edited >> dir/a.txt\necho new > untracked\n");
            install_hook(&repo.join(".git/hooks"), &body)
        }),
    ];
    // Executable bits and `#!`-less scripts matter only where Git execs hooks.
    #[cfg(unix)]
    cases.extend([
        case(
            "a hook that is not executable",
            &["-b", "x", "../w"],
            Native,
        )
        .prepared(|repo| {
            use std::os::unix::fs::PermissionsExt;
            logging_hook(repo)?;
            let hook = repo.join(".git/hooks/post-checkout");
            fs::set_permissions(hook, fs::Permissions::from_mode(0o644))?;
            Ok(())
        }),
        case("a hook without a #! line", &["-b", "x", "../w"], Native).prepared(|repo| {
            let body = LOGGING_HOOK.trim_start_matches("#!/bin/sh\n");
            install_hook(&repo.join(".git/hooks"), body)
        }),
    ]);
    if config_hooks_supported()? {
        cases.push(
            case("a configured hook", &["-b", "x", "../w"], Stock).prepared(|repo| {
                let hook = repo.join("../configured-hook");
                install_hook(&hook, LOGGING_HOOK)?;
                let command = shell_path(&hook.join("post-checkout"));
                git(repo, &["config", "hook.logging.command", &command])?;
                git(repo, &["config", "hook.logging.event", "post-checkout"])?;
                Ok(())
            }),
        );
    }
    check(cases)
}

/// Whether this Git runs hooks named in configuration (`hook.<name>.command`).
fn config_hooks_supported() -> Result<bool> {
    let f = Fixture::new()?;
    let output = command("git", &f.source)
        .args([
            "-c",
            "hook.probe.command=echo configured-hook-ran",
            "-c",
            "hook.probe.event=post-checkout",
            "hook",
            "run",
            "--ignore-missing",
            "post-checkout",
        ])
        .output()?;
    Ok([output.stdout, output.stderr]
        .iter()
        .any(|text| String::from_utf8_lossy(text).contains("configured-hook-ran")))
}
