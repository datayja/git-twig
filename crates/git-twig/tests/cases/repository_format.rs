//! `git worktree add` upgrades the repository format when worktree.useRelativePaths
//! is set. The post-registration policy recheck must tolerate that write, or the
//! first creation in such a repository fails after registering an empty worktree.
use super::*;

#[test]
fn relative_worktree_format_upgrade_keeps_the_first_creation() -> Result<()> {
    let f = Fixture::new()?;
    if !cow_available(&f)? || !relative_paths_supported()? {
        return Ok(());
    }
    git(&f.source, &["config", "worktree.useRelativePaths", "true"])?;
    // Git only migrates a format version 0 repository, so this first create is the
    // one that records the extension.
    let output = checked(f.add()?)?;
    native(&output);
    assert_eq!(
        String::from_utf8(
            git(
                &f.source,
                &["config", "--get", "core.repositoryformatversion"]
            )?
            .stdout
        )?,
        "1\n"
    );
    assert_eq!(
        String::from_utf8(
            git(
                &f.source,
                &["config", "--get", "extensions.relativeworktrees"]
            )?
            .stdout
        )?,
        "true\n"
    );
    assert_eq!(fs::read(f.destination().join("hello.txt"))?, b"hello\n");
    clean(&f.destination())?;
    assert!(f.stages()?.is_empty());
    f.assert_no_sibling_stages()
}

/// Git learned worktree.useRelativePaths in 2.48. Older Git ignores the setting
/// and never upgrades the format, so it has nothing for this test to observe.
fn relative_paths_supported() -> Result<bool> {
    let help = std::process::Command::new("git")
        .args(["worktree", "add", "-h"])
        .output()?;
    Ok([help.stdout, help.stderr]
        .iter()
        .any(|text| String::from_utf8_lossy(text).contains("relative-paths")))
}
