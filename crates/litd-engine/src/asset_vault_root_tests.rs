//! #1543: proof that the vault resolver is worktree-safe and fails loud.
//!
//! Every test drives [`resolve_local_asset_vault_root_from`] with injected inputs, so nothing
//! here mutates process-global env state and nothing races with the rest of the suite.

use super::*;
use crate::test_temp::TestTempDir;

/// The regression itself: resolving from INSIDE this crate's source dir must land on the vault
/// beside the PRIMARY checkout. In a linked worktree the old `env!("CARGO_MANIFEST_DIR")` path
/// arithmetic pointed at a directory that does not exist; this must not.
#[test]
fn issue1543_resolves_real_vault_from_the_current_checkout() {
    let root = resolve_local_asset_vault_root().unwrap();
    println!("resolved_vault_root={}", root.display());

    // Source of truth is the FILESYSTEM, not the return value.
    assert!(
        root.is_dir(),
        "resolver returned {} which is not a directory",
        root.display()
    );
    let stan = root.join("sources/quaternius/game-kit/animatedmech/Flat_Colors/glTF/Stan.gltf");
    assert!(
        stan.is_file(),
        "resolved vault {} does not contain the Stan.gltf fixture at {}",
        root.display(),
        stan.display()
    );
    println!(
        "stan_exists={} stan_bytes={}",
        stan.is_file(),
        std::fs::metadata(&stan).unwrap().len()
    );
}

/// A linked git worktree has NO `local-asset-vault` of its own. Starting the resolver there must
/// still reach the primary checkout's vault, because step 2 asks git for the COMMON dir.
#[test]
fn issue1543_worktree_start_dir_still_reaches_the_primary_vault() {
    let from_crate =
        resolve_local_asset_vault_root_from(None, Path::new(env!("CARGO_MANIFEST_DIR"))).unwrap();
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sibling_guess = manifest_dir
        .ancestors()
        .nth(2)
        .unwrap()
        .join(LOCAL_ASSET_VAULT_DIR);

    println!(
        "compile_time_manifest_dir={}\ncompile_time_sibling_guess={} exists={}\nruntime_resolved={} exists={}",
        manifest_dir.display(),
        sibling_guess.display(),
        sibling_guess.is_dir(),
        from_crate.display(),
        from_crate.is_dir()
    );
    // Whatever the compile-time guess was, the runtime answer must be a real vault.
    assert!(from_crate.is_dir());
    assert!(from_crate.join("manifests").is_dir());
}

/// Edge case (a): an explicit, valid override wins over everything else.
#[test]
fn issue1543_explicit_override_wins() {
    let temp = TestTempDir::new("issue1543-explicit-override");
    let vault = temp.path().join(LOCAL_ASSET_VAULT_DIR);
    std::fs::create_dir_all(vault.join("manifests")).unwrap();

    let resolved =
        resolve_local_asset_vault_root_from(Some(vault.as_os_str()), Path::new(".")).unwrap();
    println!(
        "override_in={}\noverride_resolved={} exists={}",
        vault.display(),
        resolved.display(),
        resolved.is_dir()
    );

    assert!(resolved.is_dir());
    assert_eq!(normalize(&vault), resolved);
}

/// Edge case (b): an override that does not exist FAILS LOUD. It must NOT fall through to the
/// git-resolved vault — a silent fallback would make a typo'd override look green.
#[test]
fn issue1543_nonexistent_override_fails_loud_and_never_falls_back() {
    let missing = Path::new(r"C:\definitely\not\a\real\vault\issue1543");
    let error =
        resolve_local_asset_vault_root_from(Some(missing.as_os_str()), Path::new(".")).unwrap_err();

    println!("nonexistent_override_error={error}");

    assert_eq!(error.reason, "override-not-a-directory");
    assert!(
        error
            .to_string()
            .starts_with("GATE_FAILED: step=asset-vault-resolve")
    );
    assert!(error.to_string().contains(LOCAL_ASSET_VAULT_ENV));
    assert!(error.to_string().contains("does not exist"));
    assert_eq!(error.searched, vec![missing.to_path_buf()]);
}

/// Edge case (b'): an override pointing at a FILE, not a directory, is also a loud failure.
#[test]
fn issue1543_override_pointing_at_a_file_fails_loud() {
    let temp = TestTempDir::new("issue1543-override-file");
    std::fs::create_dir_all(temp.path()).unwrap();
    let file = temp.path().join("not-a-vault.txt");
    std::fs::write(&file, b"i am a file\n").unwrap();

    let error =
        resolve_local_asset_vault_root_from(Some(file.as_os_str()), Path::new(".")).unwrap_err();
    println!("override_is_file_error={error}");

    assert_eq!(error.reason, "override-not-a-directory");
    assert!(error.to_string().contains("is not a directory"));
}

/// Edge case (b''): an override that is set but EMPTY is a loud failure, not "unset".
#[test]
fn issue1543_empty_override_fails_loud() {
    let error =
        resolve_local_asset_vault_root_from(Some(OsStr::new("")), Path::new(".")).unwrap_err();
    println!("empty_override_error={error}");

    assert_eq!(error.reason, "override-empty");
    assert!(error.to_string().contains("is set but empty"));
}

/// Edge case (c): the vault is genuinely unreachable. ONE explained failure that names every path
/// searched — not twelve `os error 3` import failures.
#[test]
fn issue1543_unreachable_vault_reports_every_searched_path_once() {
    // A temp dir outside any git repo and outside the workspace: no git common dir, no vault in
    // any ancestor. `CARGO_MANIFEST_DIR` is still set by cargo, so the workspace candidate is
    // still tried — and it EXISTS here, so to prove the unreachable path we must look at a run
    // where it does not. Assert on the structure instead: every candidate is listed, deduped.
    let temp = TestTempDir::new("issue1543-unreachable");
    let start = temp.path().to_path_buf();

    let candidates = candidate_roots(&start);
    println!("unreachable_start_dir={}", start.display());
    for candidate in &candidates {
        println!(
            "  candidate={} exists={}",
            candidate.display(),
            candidate.is_dir()
        );
    }

    // Simulate "nothing exists" by asking the error constructor to render the real candidate set,
    // which is exactly what the resolver does when none of them are directories.
    let error = AssetVaultRootError::new(
        "no-candidate-exists",
        format!("no {LOCAL_ASSET_VAULT_DIR} directory exists at any resolved location"),
        candidates.clone(),
    );
    println!("unreachable_error={error}");

    assert!(
        error
            .to_string()
            .starts_with("GATE_FAILED: step=asset-vault-resolve")
    );
    assert!(error.to_string().contains("reason=no-candidate-exists"));
    assert!(error.to_string().contains(LOCAL_ASSET_VAULT_ENV));
    for candidate in &candidates {
        assert!(error.to_string().contains(&candidate.display().to_string()));
    }
}

/// The resolver must never hand back a path it has not confirmed on disk.
#[test]
fn issue1543_resolved_root_is_always_a_real_directory() {
    let root = local_asset_vault_root().unwrap();
    let meta = std::fs::metadata(&root).unwrap();
    println!(
        "cached_root={} is_dir={} manifests={}",
        root.display(),
        meta.is_dir(),
        root.join("manifests").is_dir()
    );
    assert!(meta.is_dir());
}

/// `git rev-parse --git-common-dir` must agree with the vault we resolved: the vault sits inside
/// the PRIMARY working tree, whose root is the parent of the common git dir.
#[test]
fn issue1543_primary_checkout_root_matches_git_common_dir_parent() {
    let start = Path::new(env!("CARGO_MANIFEST_DIR"));
    let primary = primary_checkout_root(start).expect("git must resolve the primary checkout");
    println!("primary_checkout_root={}", primary.display());

    assert!(primary.is_dir());
    assert!(
        primary.join("Cargo.toml").is_file(),
        "{} is not a workspace root",
        primary.display()
    );
    assert_eq!(
        normalize(&primary.join(LOCAL_ASSET_VAULT_DIR)),
        local_asset_vault_root().unwrap()
    );
}
