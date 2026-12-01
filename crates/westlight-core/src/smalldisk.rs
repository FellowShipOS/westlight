//! A real full disk for tests (spec, "Testing": "Simulated full disk"):
//! the test runs again in a private user and mount namespace with a small
//! tmpfs mounted over a scratch folder, so writes fail with "No space left
//! on device" just as on a disk that has filled up. Needs no root; where
//! the system forbids unprivileged namespaces the test says so and passes
//! without running, so set WESTLIGHT_NEED_SMALL_DISK=1 to make that fail.

use std::path::{Path, PathBuf};
use std::process::Command;

const INSIDE: &str = "WESTLIGHT_SMALL_DISK";

/// Run `body` with folders on small disks of `sizes` KiB each. `test` is
/// the test's full name ("save::tests::…"), run again inside.
pub fn with_small_disks(test: &str, sizes: &[u32], body: impl FnOnce(&[PathBuf])) {
    if let Ok(dirs) = std::env::var(INSIDE) {
        let dirs: Vec<PathBuf> = dirs.split(':').map(PathBuf::from).collect();
        body(&dirs);
        return;
    }
    let base = std::env::temp_dir().join(format!("westlight-smalldisk-{}-{}", std::process::id(), test.replace("::", "-")));
    let _ = std::fs::remove_dir_all(&base);
    let dirs: Vec<PathBuf> = (0..sizes.len()).map(|i| base.join(format!("disk{i}"))).collect();
    for d in &dirs {
        std::fs::create_dir_all(d).unwrap();
    }
    let mut script = String::new();
    for (d, kib) in dirs.iter().zip(sizes) {
        script.push_str(&format!("mount -t tmpfs -o size={kib}k westlight-test '{}' || exit 77\n", d.display()));
    }
    script.push_str("exec \"$0\" --exact \"$1\" --nocapture --test-threads=1\n");
    let joined = dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(":");
    let status = Command::new("unshare")
        .args(["--user", "--map-root-user", "--mount", "sh", "-c", &script])
        .arg(std::env::current_exe().unwrap())
        .arg(test)
        .env(INSIDE, &joined)
        .status();
    let _ = std::fs::remove_dir_all(&base);
    // unshare exits 1 when namespaces are refused, the script 77 when the
    // mount is; a failed test exits 101.
    let refused = match &status {
        Ok(s) => matches!(s.code(), Some(1) | Some(77)),
        Err(_) => true,
    };
    match status {
        Ok(s) if s.success() => {}
        _ if refused && std::env::var("WESTLIGHT_NEED_SMALL_DISK").is_err() => {
            eprintln!("{test}: skipped, this system doesn't allow a private small disk (unshare --user --mount)");
        }
        other => panic!("{test} failed on the small disk: {other:?}"),
    }
}

/// Fill the disk holding `dir` with a file named `name`, so it has no room left.
pub fn fill(dir: &Path, name: &str) {
    use std::io::Write;
    let mut f = std::fs::File::create(dir.join(name)).unwrap();
    let block = [0u8; 4096];
    while f.write_all(&block).is_ok() {}
    let _ = f.sync_all();
}

/// The names in `dir`, sorted.
pub fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v
}
