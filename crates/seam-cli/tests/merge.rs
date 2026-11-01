//! `seam build --merge` (#50, D31): a hand-written pack directory is copied
//! into the output, tag files are merged, a collision is an error, and the
//! compiler's function directory is cleared of stale files.

use std::path::{Path, PathBuf};
use std::process::Command;

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("the repository")
}

fn fresh(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "seam-merge-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("time")
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("dirs");
    std::fs::write(path, text).expect("write");
}

/// Run `seam build examples/boss.seam -o <out> --merge <dirs>`; returns
/// success, stdout and stderr.
fn build(out: &Path, merges: &[&Path]) -> (bool, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_seam"));
    command
        .arg("build")
        .arg(repo().join("examples/boss.seam"))
        .arg("-o")
        .arg(out);
    for merge in merges {
        command.arg("--merge").arg(merge);
    }
    let output = command.output().expect("run seam");
    (
        output.status.success(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn a_merged_pack_is_copied_and_its_tags_are_merged() {
    let out = fresh("copy");
    let tick = repo().join("tools/packs/seam-test-tick");
    let (ok, stdout, stderr) = build(&out, &[&tick]);
    assert!(ok, "{stderr}");
    // The hand-written function is copied byte for byte, its `pack.mcmeta`
    // is not.
    let copied = out.join("data/seam_test/function/tick.mcfunction");
    assert_eq!(
        std::fs::read(&copied).expect("copied"),
        std::fs::read(tick.join("data/seam_test/function/tick.mcfunction")).expect("source")
    );
    assert!(stdout.contains("copied "), "{stdout}");
    assert!(stderr.contains("pack.mcmeta is ignored"), "{stderr}");
    let mcmeta = std::fs::read_to_string(out.join("pack.mcmeta")).expect("mcmeta");
    assert!(mcmeta.contains("compiled by seam"), "{mcmeta}");
    // A tag file at a generated path merges its `values`: the program's
    // own `tick` and the merged pack's.
    let tick_tag = std::fs::read_to_string(out.join("data/minecraft/tags/function/tick.json"))
        .expect("tick tag");
    assert!(
        tick_tag.contains("boss_fight:tick") && tick_tag.contains("seam_test:tick"),
        "{tick_tag}"
    );
    let extra = fresh("extra");
    write(
        &extra.join("data/minecraft/tags/function/load.json"),
        "{\"values\": [\"other:init\"]}\n",
    );
    let (ok, _, stderr) = build(&out, &[&tick, &extra]);
    assert!(ok, "{stderr}");
    let load_tag = std::fs::read_to_string(out.join("data/minecraft/tags/function/load.json"))
        .expect("load tag");
    assert!(
        load_tag.contains("boss_fight:load") && load_tag.contains("other:init"),
        "{load_tag}"
    );
}

#[test]
fn a_collision_with_a_generated_file_is_an_error() {
    let out = fresh("collision");
    let other = fresh("other");
    write(
        &other.join("data/boss_fight/function/load.mcfunction"),
        "say hi\n",
    );
    let (ok, _, stderr) = build(&out, &[&other]);
    assert!(!ok);
    assert!(
        stderr.contains("`data/boss_fight/function/load.mcfunction` is written by the compiler"),
        "{stderr}"
    );
    // Nothing was written before the error.
    assert!(!out.join("pack.mcmeta").exists());
    // Two merged directories may not both write one path either.
    let a = fresh("a");
    let b = fresh("b");
    write(&a.join("data/x/predicate/p.json"), "{}\n");
    write(&b.join("data/x/predicate/p.json"), "{}\n");
    let (ok, _, stderr) = build(&out, &[&a, &b]);
    assert!(!ok);
    assert!(
        stderr.contains("`data/x/predicate/p.json` is in"),
        "{stderr}"
    );
}

#[test]
fn the_function_directory_belongs_to_the_compiler() {
    let out = fresh("stale");
    write(
        &out.join("data/boss_fight/function/old_name.mcfunction"),
        "say old\n",
    );
    write(&out.join("data/boss_fight/predicate/keep.json"), "{}\n");
    let (ok, _, stderr) = build(&out, &[]);
    assert!(ok, "{stderr}");
    assert!(
        !out.join("data/boss_fight/function/old_name.mcfunction")
            .exists()
    );
    assert!(
        stderr.contains("removed 1 file(s) of an earlier build")
            && stderr.contains("data/boss_fight/function/old_name.mcfunction"),
        "{stderr}"
    );
    // Only the function directory is cleared; a second build warns of nothing.
    assert!(out.join("data/boss_fight/predicate/keep.json").exists());
    let (ok, _, stderr) = build(&out, &[]);
    assert!(ok, "{stderr}");
    assert!(!stderr.contains("removed"), "{stderr}");
}
