//! Safety checks for installing alongside another system: can this partition be
//! shrunk, and how small may it get? Refuses whenever it can't be sure.
//!
//! Supported: NTFS (Windows) through `ntfsresize`, and ext4 through `e2fsck` and
//! `resize2fs`. Everything else is refused for now.

use std::process::Command;

use crate::probe::{Partition, GIB};

/// The other system keeps its used space plus this much room to keep working.
pub fn headroom(current_size: u64) -> u64 {
    (current_size / 10).max(10 * GIB)
}

/// The smallest size the partition may be shrunk to, or why it can't be shrunk.
pub fn smallest_size(p: &Partition) -> Result<u64, String> {
    let used = match p.fstype.as_str() {
        "BitLocker" => return Err(bitlocker()),
        "ntfs" => {
            let out = run("ntfsresize", &["--info", &p.path])?;
            ntfs_used(&out.0, out.1)?
        }
        "ext4" => {
            let check = run("e2fsck", &["-fn", &p.path])?;
            if !check.1 {
                return Err(format!(
                    "The filesystem on {} has errors. Repair it from the system that uses it, then try again.",
                    p.path
                ));
            }
            let block = run("dumpe2fs", &["-h", &p.path])?;
            let estimate = run("resize2fs", &["-P", &p.path])?;
            ext4_used(&estimate.0, &block.0)?
        }
        "" => return Err("This partition has no filesystem Brasa recognises, so it can't be shrunk safely.".into()),
        other => return Err(format!("Brasa can't shrink {other} partitions yet. Free up space from that system first, or install on another disk.")),
    };
    let keep = used + headroom(p.size);
    if keep >= p.size {
        return Err("This partition doesn't have enough unused space to shrink.".into());
    }
    Ok(keep)
}

fn bitlocker() -> String {
    "This Windows partition is encrypted with BitLocker. In Windows, turn BitLocker off (or suspend it), then restart into the installer.".into()
}

fn run(cmd: &str, args: &[&str]) -> Result<(String, bool), String> {
    let out = Command::new(cmd).args(args).output().map_err(|e| format!("couldn't run {cmd}: {e}"))?;
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    Ok((text, out.status.success()))
}

/// Reads `ntfsresize --info`. It refuses hibernated and unclean volumes itself;
/// those refusals are turned into plain instructions.
pub fn ntfs_used(output: &str, ok: bool) -> Result<u64, String> {
    let lower = output.to_lowercase();
    if lower.contains("hibernat") || lower.contains("fast restart") || lower.contains("fast startup") {
        return Err("Windows is hibernated or uses Fast Startup. In Windows, turn off Fast Startup (Power Options), shut down fully, then restart into the installer.".into());
    }
    if lower.contains("bitlocker") {
        return Err(bitlocker());
    }
    if !ok || lower.contains("chkdsk") || lower.contains("inconsistent") {
        return Err("Windows reports this partition needs checking. In Windows, run \"chkdsk /f\" on it, restart twice, then try again.".into());
    }
    // "You might resize at 61234567890 bytes or 61235 MB (freeing ...)."
    output
        .lines()
        .find_map(|l| l.split("You might resize at ").nth(1))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .ok_or_else(|| "Couldn't tell how much of this Windows partition is in use.".into())
}

/// Reads `resize2fs -P` (blocks) and `dumpe2fs -h` (block size).
pub fn ext4_used(estimate: &str, header: &str) -> Result<u64, String> {
    let blocks = estimate
        .lines()
        .find_map(|l| l.split("Estimated minimum size of the filesystem:").nth(1))
        .and_then(|n| n.trim().parse::<u64>().ok())
        .ok_or("Couldn't tell how much of this Linux partition is in use.")?;
    let block_size = header
        .lines()
        .find_map(|l| l.strip_prefix("Block size:"))
        .and_then(|n| n.trim().parse::<u64>().ok())
        .ok_or("Couldn't read this Linux partition's block size.")?;
    Ok(blocks * block_size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NTFS_OK: &str = "ntfsresize v2022.10.3 (libntfs-3g)\nDevice name        : /dev/vda3\nNTFS volume version: 3.1\nCluster size       : 4096 bytes\nCurrent volume size: 500000002560 bytes (500000 MB)\nCurrent device size: 500000000000 bytes (500000 MB)\nChecking filesystem consistency ...\nAccounting clusters ...\nSpace in use       : 61235 MB (12.2%)\nCollecting resizing constraints ...\nYou might resize at 61234567890 bytes or 61235 MB (freeing 438765 MB).\n";

    #[test]
    fn reads_ntfs_used_space() {
        assert_eq!(ntfs_used(NTFS_OK, true).unwrap(), 61_234_567_890);
    }

    #[test]
    fn refuses_hibernated_windows() {
        let out = "The NTFS partition is in an unsafe state. Please resume and shutdown\nWindows fully (no hibernation or fast restarting), or mount the volume\nread-only with the 'ro' mount option.\n";
        let err = ntfs_used(out, false).unwrap_err();
        assert!(err.contains("Fast Startup"), "{err}");
    }

    #[test]
    fn refuses_volumes_needing_chkdsk() {
        let out = "NTFS is inconsistent. Run chkdsk /f on Windows then reboot it TWICE!\n";
        assert!(ntfs_used(out, false).unwrap_err().contains("chkdsk"));
    }

    #[test]
    fn reads_ext4_used_space() {
        let est = "resize2fs 1.47.1 (20-May-2024)\nEstimated minimum size of the filesystem: 2621440\n";
        let hdr = "Filesystem volume name:   <none>\nBlock size:               4096\n";
        assert_eq!(ext4_used(est, hdr).unwrap(), 2_621_440 * 4096);
    }

    #[test]
    fn other_system_keeps_room() {
        assert_eq!(headroom(50 * GIB), 10 * GIB);
        assert_eq!(headroom(500 * GIB), 50 * GIB);
    }

    #[test]
    fn bitlocker_is_refused_without_running_anything() {
        let p = Partition { path: "/dev/x".into(), number: 3, start: 0, size: 100 * GIB, fstype: "BitLocker".into(), label: String::new(), type_name: String::new() };
        assert!(smallest_size(&p).unwrap_err().contains("BitLocker"));
    }
}
