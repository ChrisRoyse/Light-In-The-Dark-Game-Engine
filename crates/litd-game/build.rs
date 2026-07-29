use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn main() {
    require_windows_target("litd-game");
    embed_git_commit();
}

fn require_windows_target(package: &str) {
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        panic!(
            "LITD_WINDOWS_PLATFORM_REQUIRED: {package} supports native Windows only; requested target_os={target_os}"
        );
    }
}

fn embed_git_commit() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("litd-game must live under <repo>/crates/litd-game");
    let commit = git_output(repo_root, &["rev-parse", "HEAD"]);
    assert!(
        is_sha1(&commit),
        "git commit must be a full 40-character SHA-1, got '{commit}'"
    );
    let git_head = git_output(repo_root, &["rev-parse", "--git-path", "HEAD"]);
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed={git_head}");
    if let Some(head_ref) = git_output_optional(repo_root, &["symbolic-ref", "-q", "HEAD"]) {
        let ref_path = git_output(repo_root, &["rev-parse", "--git-path", &head_ref]);
        println!("cargo::rerun-if-changed={ref_path}");
    }
    println!("cargo::rustc-env=LITD_BUILD_GIT_COMMIT={commit}");
}

fn git_output(repo_root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo_root)
        .output()
        .unwrap_or_else(|error| panic!("failed to run git {}: {error}", args.join(" ")));
    if !output.status.success() {
        panic!(
            "git {} failed with status {}: {}",
            args.join(" "),
            output.status,
            String::from_utf8_lossy(&output.stderr)
        );
    }
    String::from_utf8(output.stdout)
        .expect("git output must be utf-8")
        .trim()
        .to_string()
}

fn git_output_optional(repo_root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(repo_root)
        .output()
        .ok()?;
    output.status.success().then(|| {
        String::from_utf8(output.stdout)
            .expect("git output must be utf-8")
            .trim()
            .to_string()
    })
}

fn is_sha1(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}
