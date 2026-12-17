//! Replace only the currently running Mac bundle, on the same filesystem.
use semver::Version;
use std::{
    ffi::CString,
    os::unix::{ffi::OsStrExt, process::CommandExt},
    path::Path,
    process::Command,
};

const TEAM: &str = "4YJ6CF8CRP";
const ARCHIVE: &str = "Cost-Bubble-macOS.zip";
const VERIFY: &str = include_str!("../../../../scripts/verify-release-app.sh");

fn download(version: &str, asset: &str, destination: &Path, limit: &str) -> bool {
    Command::new("/usr/bin/curl")
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--connect-timeout",
            "15",
            "--max-time",
            "180",
            "--max-filesize",
            limit,
        ])
        .arg(format!(
            "https://github.com/anopows/cost-bubble/releases/download/v{version}/{asset}"
        ))
        .arg("-o")
        .arg(destination)
        .status()
        .is_ok_and(|s| s.success())
}

fn digest(text: &str) -> Option<&str> {
    let mut matches = text.lines().filter_map(|line| {
        let (hash, name) = line.split_once("  ")?;
        (name == ARCHIVE && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(hash)
    });
    let first = matches.next()?;
    matches.next().is_none().then_some(first)
}

fn verify(stage: &Path, version: &str) -> Result<(), &'static str> {
    let sums =
        std::fs::read_to_string(stage.join("SHA256SUMS.txt")).map_err(|_| "Missing checksums")?;
    let hash = digest(&sums).ok_or("Invalid checksum list")?;
    let archive = stage.join(ARCHIVE);
    let actual = Command::new("/usr/bin/shasum")
        .args(["-a", "256"])
        .arg(&archive)
        .output()
        .map_err(|_| "Checksum unavailable")?;
    if !actual.status.success()
        || String::from_utf8_lossy(&actual.stdout)
            .split_whitespace()
            .next()
            != Some(hash)
    {
        return Err("Checksum mismatch");
    }
    let unpacked = stage.join("unpacked");
    if !Command::new("/usr/bin/ditto")
        .args(["-x", "-k"])
        .arg(archive)
        .arg(&unpacked)
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err("Cannot unpack update");
    }
    let bundle = unpacked.join("Cost Bubble.app");
    let real = bundle.canonicalize().map_err(|_| "Missing app")?;
    let binary = real.join("Contents/MacOS/cost-bubble");
    if !real.starts_with(stage.canonicalize().map_err(|_| "Invalid staging folder")?)
        || bundle.is_symlink()
        || binary.canonicalize().ok().as_ref() != Some(&binary)
        || !Command::new("/bin/bash")
            .args(["-c", VERIFY, "verify"])
            .arg(&bundle)
            .args([TEAM, version])
            .status()
            .is_ok_and(|s| s.success())
        || !Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute"])
            .arg(&bundle)
            .status()
            .is_ok_and(|s| s.success())
    {
        return Err("Signature check failed");
    }
    if !Command::new(binary)
        .arg("--check-bundle")
        .status()
        .is_ok_and(|s| s.success())
    {
        return Err("App self-test failed");
    }
    Ok(())
}

// RENAME_SWAP is atomic even for non-empty bundle directories. A failed
// exchange leaves both paths untouched. Never fall back to deleting a bundle.
fn swap(a: &Path, b: &Path) -> bool {
    unsafe extern "C" {
        fn renamex_np(from: *const i8, to: *const i8, flags: u32) -> i32;
    }
    let (Ok(a), Ok(b)) = (
        CString::new(a.as_os_str().as_bytes()),
        CString::new(b.as_os_str().as_bytes()),
    ) else {
        return false;
    };
    // SAFETY: both null-terminated paths remain live for this call.
    unsafe { renamex_np(a.as_ptr(), b.as_ptr(), 0x00000002) == 0 }
}

fn replace(app: &Path, candidate: &Path) -> &'static str {
    if !swap(app, candidate) {
        return "Cannot replace app";
    }
    let mut command = Command::new(app.join("Contents/MacOS/cost-bubble"));
    // Integration tests exercise the installed binary without opening another HUD.
    #[cfg(test)]
    command.arg("--check-bundle");
    let _error = command.exec();
    if swap(app, candidate) {
        "Restart failed · Restored"
    } else {
        "Restart failed · Check backup"
    }
}

pub(super) fn install(version: &str) -> &'static str {
    install_from(super::CURRENT, version)
}

fn install_from(current: &str, version: &str) -> &'static str {
    if !Version::parse(version).is_ok_and(|v| {
        v.pre.is_empty() && v.build.is_empty() && v > Version::parse(current).unwrap()
    }) {
        return "Invalid version";
    }
    let Ok(exe) = std::env::current_exe().and_then(|p| p.canonicalize()) else {
        return "Cannot locate app";
    };
    let Some(app) = exe.ancestors().nth(3) else {
        return "Cannot locate app";
    };
    if app.extension() != Some("app".as_ref()) || exe != app.join("Contents/MacOS/cost-bubble") {
        return "Open installed app";
    }
    // Refuse to replace an app changed by another installer during download.
    use std::os::unix::fs::MetadataExt;
    let Ok(original) = exe.metadata() else {
        return "Cannot inspect app";
    };
    let Some(parent) = app.parent() else {
        return "Cannot locate app";
    };
    let Ok(stage) = tempfile::Builder::new()
        .prefix(".cost-bubble-update-")
        .tempdir_in(parent)
    else {
        return "App folder read-only";
    };
    for (asset, limit) in [("SHA256SUMS.txt", "65536"), (ARCHIVE, "268435456")] {
        if !download(version, asset, &stage.path().join(asset), limit) {
            return "Download failed";
        }
    }
    if let Err(reason) = verify(stage.path(), version) {
        return reason;
    }
    // Retain the preceding app for recovery, never the downloaded archive.
    let Ok(backup) = tempfile::Builder::new()
        .prefix(".cost-bubble-backup-")
        .tempdir_in(parent)
    else {
        return "Cannot stage backup";
    };
    let candidate = backup.path().join("Cost Bubble.app");
    if std::fs::rename(stage.path().join("unpacked/Cost Bubble.app"), &candidate).is_err() {
        return "Cannot stage app";
    }
    drop(stage);
    if !exe
        .metadata()
        .is_ok_and(|m| m.dev() == original.dev() && m.ino() == original.ino())
    {
        return "App changed · Restart";
    }
    let _ = backup.keep();
    replace(app, &candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_checksum_and_rollback() {
        let hash = "a".repeat(64);
        let line = format!("{hash}  {ARCHIVE}\n");
        assert_eq!(digest(&line), Some(hash.as_str()));
        assert!(digest(&line.repeat(2)).is_none());
        assert!(digest(&line.replace(ARCHIVE, "other.zip")).is_none());
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("old.app");
        let new = dir.path().join("new.app");
        std::fs::create_dir(&old).unwrap();
        std::fs::create_dir(&new).unwrap();
        std::fs::write(old.join("marker"), b"original").unwrap();
        assert_eq!(replace(&old, &new), "Restart failed · Restored");
        assert!(old.join("marker").exists());
    }

    // Exercise a successful process replacement without replacing the test harness.
    #[test]
    fn relaunches_staged_bundle() {
        if std::env::var_os("COST_BUBBLE_TEST_RELAUNCH").is_some() {
            let dir = tempfile::tempdir_in(std::env::current_dir().unwrap()).unwrap();
            let old = dir.path().join("old.app");
            let new = dir.path().join("new.app/Contents/MacOS");
            std::fs::create_dir(&old).unwrap();
            std::fs::create_dir_all(&new).unwrap();
            std::fs::copy("/usr/bin/true", new.join("cost-bubble")).unwrap();
            panic!("{}", replace(&old, &dir.path().join("new.app")));
        }
        let scratch = tempfile::tempdir().unwrap();
        let result = Command::new(std::env::current_exe().unwrap())
            .current_dir(scratch.path())
            .args([
                "--exact",
                "updates::mac_update::tests::relaunches_staged_bundle",
            ])
            .env("COST_BUBBLE_TEST_RELAUNCH", "1")
            .status()
            .unwrap();
        assert!(result.success());
    }

    #[test]
    #[ignore = "installs the public Mac package over a disposable test executable"]
    fn public_package() {
        const TEST: &str = "updates::mac_update::tests::public_package";
        let exe = std::env::current_exe().unwrap().canonicalize().unwrap();
        if std::env::var_os("COST_BUBBLE_TEST_PACKAGE").is_some() {
            assert!(exe.starts_with(std::env::temp_dir().canonicalize().unwrap()));
            assert!(exe.ends_with("Fixture.app/Contents/MacOS/cost-bubble"));
            panic!("{}", install_from("3.2.0", "3.3.0"));
        }
        let dir = tempfile::tempdir().unwrap();
        let bundle = dir.path().join("Fixture.app");
        let bin = bundle.join("Contents/MacOS");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bundle.join("marker"), "previous").unwrap();
        let test = bin.join("cost-bubble");
        std::fs::copy(exe, &test).unwrap();
        let result = Command::new(test)
            .args(["--exact", TEST, "--ignored", "--nocapture"])
            .env("COST_BUBBLE_TEST_PACKAGE", "1")
            .status()
            .unwrap();
        assert!(result.success());
        assert!(bundle.join("Contents/Info.plist").is_file());
        assert!(!bundle.join("marker").exists());
        assert!(std::fs::read_dir(dir.path()).unwrap().flatten().any(|f| f
            .file_name()
            .to_string_lossy()
            .starts_with(".cost-bubble-backup-")
            && f.path().join("Cost Bubble.app/marker").exists()));
    }
}
