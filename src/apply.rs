//! Write the files into the LibreQoS directory and ask for an import.

use anyhow::{Context, Result};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

/// Write bytes through a temp file and a rename. False (and no write) when the bytes are the same.
/// An existing file keeps its mode; a new file gets 0644 (LibreQoS reads it).
pub fn write_if_changed(path: &Path, bytes: &[u8]) -> Result<bool> {
    if same(path, bytes) {
        return Ok(false);
    }
    write_atomic(path, bytes)?;
    Ok(true)
}

/// True when the file holds exactly `bytes`. A different length needs no read.
fn same(path: &Path, bytes: &[u8]) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == bytes.len() as u64)
        && std::fs::read(path).is_ok_and(|old| old == bytes)
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let mode = std::fs::metadata(path).map_or(0o644, |m| m.permissions().mode() & 0o7777);
    let tmp = path.with_extension("tmp");
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(bytes)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        f.sync_all() // data on disk before the rename
    };
    write().with_context(|| format!("write {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("rename to {}", path.display()))
}

/// Copy the files that exist into `dir/<stamp>`, then keep the newest `keep` 12-digit folders.
pub fn backup(dir: &Path, files: &[&Path], stamp: u64, keep: usize) -> Result<()> {
    let new = dir.join(format!("{stamp:012}"));
    std::fs::create_dir_all(&new).with_context(|| format!("make {}", new.display()))?;
    for src in files.iter().filter(|f| f.exists()) {
        let name = src.file_name().context("backup source has no file name")?;
        std::fs::copy(src, new.join(name)).with_context(|| format!("copy {}", src.display()))?;
    }
    let mut old: Vec<_> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            let n = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
            p.is_dir() && *p != new && n.len() == 12 && n.bytes().all(|b| b.is_ascii_digit())
        })
        .collect();
    old.sort();
    // The new folder stays, so keep - 1 old ones.
    let extra = old.len().saturating_sub(keep.saturating_sub(1));
    for p in &old[..extra] {
        std::fs::remove_dir_all(p).with_context(|| format!("remove {}", p.display()))?;
    }
    Ok(())
}

/// Back up when a file changes, then write the files in list order (file name, text).
/// False (no write, no backup) when every file has the same text.
pub fn write_files(
    lqos_dir: &Path,
    files: &[(&str, &str)],
    backups: &Path,
    keep: usize,
    now: u64,
) -> Result<bool> {
    let paths: Vec<_> = files.iter().map(|(n, _)| lqos_dir.join(n)).collect();
    // Each file is read once: the changed ones are written without a second compare.
    let changed: Vec<_> = paths
        .iter()
        .zip(files)
        .filter(|(p, (_, t))| !same(p, t.as_bytes()))
        .collect();
    if changed.is_empty() {
        return Ok(false);
    }
    let all: Vec<&Path> = paths.iter().map(|p| p.as_path()).collect();
    backup(backups, &all, now, keep)?;
    for (p, (_, t)) in changed {
        write_atomic(p, t.as_bytes())?;
    }
    Ok(true)
}

/// Ask the LibreQoS scheduler to import the files.
pub fn request_import(lqos_state: &Path, now: u64, nonce: &str) -> Result<()> {
    let dir = lqos_state.join("scheduler");
    std::fs::create_dir_all(&dir).with_context(|| format!("make {}", dir.display()))?;
    // Built by hand: serde_json sorts the keys, and the field order is fixed.
    let nonce = serde_json::to_string(nonce)?;
    let json = format!(r#"{{"requested_at":{now},"nonce":{nonce},"requested_by":"lqosync"}}"#);
    write_if_changed(&dir.join("reload_request.json"), json.as_bytes())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three<'a>(n: &'a str, c: &'a str, l: &'a str) -> [(&'static str, &'a str); 3] {
        [
            ("network.json", n),
            ("ShapedDevices.csv", c),
            ("libreqos_network.json", l),
        ]
    }

    #[test]
    fn unchanged_files_write_nothing_and_make_no_backup() {
        let d = tempfile::tempdir().unwrap();
        let (lq, bk) = (d.path().join("lq"), d.path().join("bk"));
        std::fs::create_dir(&lq).unwrap();
        assert!(write_files(&lq, &three("{}", "a\n", "l"), &bk, 3, 100).unwrap());
        assert!(!write_files(&lq, &three("{}", "a\n", "l"), &bk, 3, 200).unwrap());
        // The first write had no old files, so its folder is empty; the second made none.
        let names: Vec<_> = std::fs::read_dir(&bk).unwrap().collect();
        assert_eq!(names.len(), 1);
        for f in ["network.json", "libreqos_network.json"] {
            let mode = std::fs::metadata(lq.join(f)).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o644);
        }
    }

    #[test]
    fn changed_files_back_up_old_files_first() {
        let d = tempfile::tempdir().unwrap();
        let (lq, bk) = (d.path().join("lq"), d.path().join("bk"));
        std::fs::create_dir(&lq).unwrap();
        std::fs::write(lq.join("network.json"), "old-n").unwrap();
        std::fs::write(lq.join("ShapedDevices.csv"), "old-c").unwrap();
        assert!(write_files(&lq, &three("new-n", "new-c", "new-l"), &bk, 3, 42).unwrap());
        let b = bk.join("000000000042");
        assert_eq!(
            std::fs::read_to_string(b.join("network.json")).unwrap(),
            "old-n"
        );
        assert_eq!(
            std::fs::read_to_string(b.join("ShapedDevices.csv")).unwrap(),
            "old-c"
        );
        assert_eq!(
            std::fs::read_to_string(lq.join("network.json")).unwrap(),
            "new-n"
        );
        assert_eq!(
            std::fs::read_to_string(lq.join("ShapedDevices.csv")).unwrap(),
            "new-c"
        );
    }

    #[test]
    fn third_file_change_alone_writes_and_backs_up() {
        let d = tempfile::tempdir().unwrap();
        let (lq, bk) = (d.path().join("lq"), d.path().join("bk"));
        std::fs::create_dir(&lq).unwrap();
        assert!(write_files(&lq, &three("n", "c", "l1"), &bk, 3, 1).unwrap());
        assert!(write_files(&lq, &three("n", "c", "l2"), &bk, 3, 2).unwrap());
        let b = bk.join("000000000002");
        assert_eq!(
            std::fs::read_to_string(b.join("libreqos_network.json")).unwrap(),
            "l1"
        );
        assert_eq!(
            std::fs::read_to_string(b.join("network.json")).unwrap(),
            "n"
        );
        assert_eq!(
            std::fs::read_to_string(lq.join("libreqos_network.json")).unwrap(),
            "l2"
        );
    }

    #[test]
    fn existing_mode_is_kept() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, "a").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o640)).unwrap();
        assert!(write_if_changed(&p, b"b").unwrap());
        assert_eq!(
            std::fs::metadata(&p).unwrap().permissions().mode() & 0o777,
            0o640
        );
    }

    #[test]
    fn backup_keeps_n_newest() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("x.csv");
        std::fs::write(&src, "x").unwrap();
        let bk = d.path().join("bk");
        std::fs::create_dir_all(bk.join("manual")).unwrap();
        for i in 0..5 {
            backup(&bk, &[src.as_path()], i, 3).unwrap();
        }
        let mut names: Vec<String> = std::fs::read_dir(&bk)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(
            names,
            ["000000000002", "000000000003", "000000000004", "manual"]
        );
        assert!(bk.join("000000000004/x.csv").exists());
    }

    #[test]
    fn import_request_has_exact_fields() {
        let d = tempfile::tempdir().unwrap();
        request_import(d.path(), 1700000000, "abc").unwrap();
        let t = std::fs::read_to_string(d.path().join("scheduler/reload_request.json")).unwrap();
        assert_eq!(
            t,
            r#"{"requested_at":1700000000,"nonce":"abc","requested_by":"lqosync"}"#
        );
    }
}
