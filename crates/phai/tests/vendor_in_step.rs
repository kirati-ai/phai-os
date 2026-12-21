//! vendor/ holds the crates of Phai's other repositories that Phai OS builds with, so a fork of phai-os alone
//! compiles with tools/fork-setup.sh (vendor/README.md). The mother repositories are the source of truth: when they
//! sit beside phai-os (the owner's machine), `tools/vendor-sync.sh --check` must say vendor/ is in step with their HEAD and that no manifest
//! reaches a crate a fork would not have. A fork without them (or with fork-setup's copies) has nothing to compare: it passes.

use std::path::Path;
use std::process::Command;

#[test]
fn vendor_is_in_step_with_the_mother_repositories() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let garden = root.join("..");
    let mothers = ["phai-studio", "phai-phs", "phai-sql"];
    if let Some(missing) = mothers.iter().find(|m| !garden.join(m).join(".git").exists()) {
        eprintln!("vendor_in_step: {missing} is not beside phai-os (a fork): vendor/ is what was cloned, nothing to compare");
        return;
    }
    let out = match Command::new("sh").arg("tools/vendor-sync.sh").arg("--check").current_dir(&root).output() {
        Ok(out) => out,
        // Windows without Git's sh on PATH: the check cannot run here, and must not pass as if it had.
        Err(e) => panic!("vendor_in_step: sh tools/vendor-sync.sh --check could not start ({e}); run it from Git Bash"),
    };
    assert!(
        out.status.success(),
        "vendor/ is not in step with the mother repositories (run sh tools/vendor-sync.sh and commit vendor/):\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
