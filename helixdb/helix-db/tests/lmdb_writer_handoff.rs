//! Deterministic cleanup/reuse regression for the exact pinned LMDB C source.
//! The C fixture is diagnostic-only; no hooks or allocator changes reach builds.
#![cfg(unix)]

use sha2::{Digest, Sha256};
use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::TempDir;

const DEFERRED_UNLOCK: &str = "\t\t\t/* Helixir #189: txn == env->me_txn0 is reused by the next\n\t\t\t * writer. Keep ownership until spill and remap cleanup finish.\n\t\t\t */\n\t\t\tunlock_writer = (env->me_txns != NULL);";
const EARLY_UNLOCK: &str = "\t\t\t/* The writer mutex was locked in mdb_txn_begin. */\n\t\t\tif (env->me_txns)\n\t\t\t\tUNLOCK_MUTEX(env->me_wmutex);";
const FINAL_UNLOCK: &str = "\t/* Do not access the reusable root transaction after releasing its writer\n\t * mutex. A waiting writer can replace every field immediately on wakeup.\n\t * Root writers set mode=0 above, so the final free only concerns handles\n\t * that do not release this mutex (readers and nested transactions).\n\t */\n\tif (unlock_writer)\n\t\tUNLOCK_MUTEX(env->me_wmutex);\n";

fn vendor_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/lmdb-master3-sys/lmdb/libraries/liblmdb")
}

fn restored_upstream(source: &str) -> String {
    // Reintroduce precisely the upstream lifecycle for the positive control.
    // This is never linked into HelixDB. Verify the original source hash so a
    // future dependency refresh cannot silently weaken or stale the control.
    assert_eq!(source.matches("\tint unlock_writer = 0;\n").count(), 1);
    assert_eq!(source.matches(DEFERRED_UNLOCK).count(), 1);
    assert_eq!(source.matches(FINAL_UNLOCK).count(), 1);
    let original = source
        .replacen("\tint unlock_writer = 0;\n", "", 1)
        .replacen(DEFERRED_UNLOCK, EARLY_UNLOCK, 1)
        .replacen(FINAL_UNLOCK, "", 1);
    assert_eq!(
        format!("{:x}", Sha256::digest(original.as_bytes())),
        "7a60232f6c709af6b144ec24a89ce3ed4105567f8d16528d7659e4d21b0e3801",
        "positive control must match the original checksummed 0.2.5 source"
    );
    original
}

fn compile_fixture(directory: &Path, source: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let compiler = std::env::var_os("CC").unwrap_or_else(|| "cc".into());
    let binary = directory.join("handoff");
    let result = Command::new(compiler)
        .args(["-std=c11", "-O1", "-pthread"])
        .arg(format!("-DHELIXIR_LMDB_SOURCE=\"{}\"", source.display()))
        .arg("-I")
        .arg(vendor_dir())
        .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lmdb_writer_handoff.c"))
        .arg("-o")
        .arg(&binary)
        .output()?;
    assert!(
        result.status.success(),
        "C fixture compilation failed:\n{}",
        String::from_utf8_lossy(&result.stderr)
    );
    Ok(binary)
}

fn check_cases(binary: &Path, directory: &Path, expected: i32) -> Result<(), Box<dyn Error>> {
    for mode in ["commit", "abort", "commit-remap", "abort-remap"] {
        let database = directory.join(mode);
        fs::create_dir(&database)?;
        let result = Command::new(binary).arg(database).arg(mode).output()?;
        assert_eq!(
            result.status.code(),
            Some(expected),
            "mode {mode}:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        let marker = if expected == 0 {
            "ownership_ok successor_persisted"
        } else {
            "ownership_violation"
        };
        assert!(
            String::from_utf8_lossy(&result.stdout).contains(marker),
            "missing {marker} in mode {mode}"
        );
    }
    Ok(())
}

#[test]
fn lmdb_writer_handoff_positive_control_detects_upstream_reuse_bug() -> Result<(), Box<dyn Error>> {
    let directory = TempDir::new()?;
    let source = directory.path().join("upstream-mdb.c");
    fs::write(
        &source,
        restored_upstream(&fs::read_to_string(vendor_dir().join("mdb.c"))?),
    )?;
    let binary = compile_fixture(directory.path(), &source)?;
    check_cases(&binary, directory.path(), 42)
}

#[test]
fn lmdb_writer_handoff_releases_values_and_remap_state_before_reuse() -> Result<(), Box<dyn Error>>
{
    let directory = TempDir::new()?;
    let binary = compile_fixture(directory.path(), &vendor_dir().join("mdb.c"))?;
    check_cases(&binary, directory.path(), 0)
}

#[test]
fn lmdb_linked_nested_transactions_and_snapshots_survive_reopen() -> Result<(), Box<dyn Error>> {
    use heed3::{EnvOpenOptions, types::Str};

    let directory = TempDir::new()?;
    // SAFETY: This test owns the fresh directory and all transaction lifetimes;
    // no other process or environment maps these files concurrently.
    let env = unsafe {
        EnvOpenOptions::new()
            .map_size(16 * 1024 * 1024)
            .max_dbs(1)
            .open(directory.path())?
    };
    let mut parent = env.write_txn()?;
    let database = env.create_database::<Str, Str>(&mut parent, Some("lifecycle"))?;
    database.put(&mut parent, "parent", "ok")?;
    {
        let mut child = env.nested_write_txn(&mut parent)?;
        database.put(&mut child, "child_committed", "ok")?;
        child.commit()?;
    }
    {
        let mut child = env.nested_write_txn(&mut parent)?;
        database.put(&mut child, "child_aborted", "discard")?;
        child.abort();
    }
    database.put(&mut parent, "parent_after_child_abort", "ok")?;
    parent.commit()?;

    let mut parent = env.write_txn()?;
    {
        let mut child = env.nested_write_txn(&mut parent)?;
        database.put(&mut child, "child_of_aborted_parent", "discard")?;
        child.commit()?;
    }
    parent.abort();
    // Empty commit must also release the writer lock for its successor.
    env.write_txn()?.commit()?;
    let snapshot = env.read_txn()?;
    assert_eq!(database.len(&snapshot)?, 3);
    let mut successor = env.write_txn()?;
    database.put(&mut successor, "successor", "ok")?;
    successor.commit()?;
    assert_eq!(database.get(&snapshot, "successor")?, None);
    drop(snapshot);
    env.prepare_for_closing().wait();

    // SAFETY: All previous transactions and the first mapping are closed.
    let env = unsafe { EnvOpenOptions::new().max_dbs(1).open(directory.path())? };
    let reader = env.read_txn()?;
    let database = env
        .open_database::<Str, Str>(&reader, Some("lifecycle"))?
        .ok_or("lifecycle database missing after reopen")?;
    assert_eq!(database.len(&reader)?, 4);
    for key in [
        "parent",
        "child_committed",
        "parent_after_child_abort",
        "successor",
    ] {
        assert_eq!(database.get(&reader, key)?, Some("ok"));
    }
    for key in ["child_aborted", "child_of_aborted_parent"] {
        assert_eq!(database.get(&reader, key)?, None);
    }
    reader.commit()?;
    env.prepare_for_closing().wait();
    Ok(())
}
