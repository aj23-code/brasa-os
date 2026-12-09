//! What networking hardware the machine has, read from /sys, so the menu bar
//! only shows Wi-Fi, Bluetooth and wired icons on machines that have them.
//! Checked every second, so a USB Wi-Fi or Bluetooth adapter appears when
//! plugged in and disappears when removed.

use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    /// A wireless network card exists.
    pub wifi: bool,
    /// A Bluetooth adapter exists.
    pub bluetooth: bool,
    /// A physical wired network card exists.
    pub ethernet: bool,
    /// A wired card has a cable plugged in with a link.
    pub ethernet_linked: bool,
}

pub fn detect() -> Hardware {
    detect_in(Path::new("/sys/class"))
}

fn detect_in(sys_class: &Path) -> Hardware {
    let mut hw = Hardware::default();

    // Bluetooth adapters appear as /sys/class/bluetooth/hci0, hci1, ...
    if let Ok(entries) = fs::read_dir(sys_class.join("bluetooth")) {
        hw.bluetooth = entries.flatten().any(|e| e.file_name().to_string_lossy().starts_with("hci"));
    }

    if let Ok(entries) = fs::read_dir(sys_class.join("net")) {
        for entry in entries.flatten() {
            let nic = entry.path();
            // Only real hardware has a `device` link; this skips loopback,
            // bridges, VPNs, containers and other virtual interfaces.
            if !nic.join("device").exists() {
                continue;
            }
            if nic.join("wireless").exists() || nic.join("phy80211").exists() {
                hw.wifi = true;
                continue;
            }
            // Type 1 is Ethernet (ARPHRD_ETHER).
            let is_ether = fs::read_to_string(nic.join("type")).map(|t| t.trim() == "1").unwrap_or(false);
            if is_ether {
                hw.ethernet = true;
                let carrier = fs::read_to_string(nic.join("carrier")).map(|c| c.trim() == "1").unwrap_or(false);
                hw.ethernet_linked |= carrier;
            }
        }
    }
    hw
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nic(root: &Path, name: &str, kind: &str, physical: bool, wireless: bool, carrier: &str) {
        let dir = root.join("net").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("type"), kind).unwrap();
        fs::write(dir.join("carrier"), carrier).unwrap();
        if physical {
            fs::create_dir_all(dir.join("device")).unwrap();
        }
        if wireless {
            fs::create_dir_all(dir.join("wireless")).unwrap();
        }
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("kindling-hw-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn desktop_with_only_a_wired_card() {
        let root = scratch("wired");
        nic(&root, "lo", "772", false, false, "1");
        nic(&root, "enp5s0", "1", true, false, "1");
        nic(&root, "docker0", "1", false, false, "0");
        let hw = detect_in(&root);
        assert_eq!(hw, Hardware { wifi: false, bluetooth: false, ethernet: true, ethernet_linked: true });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn laptop_with_wifi_bluetooth_and_unplugged_ethernet() {
        let root = scratch("laptop");
        nic(&root, "wlan0", "1", true, true, "1");
        nic(&root, "enp0s31f6", "1", true, false, "0");
        fs::create_dir_all(root.join("bluetooth").join("hci0")).unwrap();
        let hw = detect_in(&root);
        assert_eq!(hw, Hardware { wifi: true, bluetooth: true, ethernet: true, ethernet_linked: false });
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn nothing_present() {
        let root = scratch("empty");
        assert_eq!(detect_in(&root), Hardware::default());
        fs::remove_dir_all(root).unwrap();
    }
}
