//! What the machine has: disks and their partitions (from `lsblk`), free space,
//! and the CPU and GPU (from /proc and /sys). Read-only.

use serde::{Deserialize, Deserializer};
use std::process::Command;

pub const GIB: u64 = 1024 * 1024 * 1024;
/// Smallest space Brasa will install into.
pub const MIN_INSTALL: u64 = 40 * GIB;
/// GPT keeps the first 1 MiB and the last 1 MiB (backup table) out of use.
const GPT_RESERVED: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub path: String,
    pub size: u64,
    pub model: String,
    pub serial: String,
    pub removable: bool,
    pub partitions: Vec<Partition>,
    /// Holds the running installer (the USB stick): never offered as a target.
    pub is_boot_medium: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    pub path: String,
    /// Partition number on its disk (1-based).
    pub number: u32,
    /// Byte offset from the start of the disk.
    pub start: u64,
    pub size: u64,
    pub fstype: String,
    pub label: String,
    pub type_name: String,
}

impl Partition {
    pub fn end(&self) -> u64 {
        self.start + self.size
    }
    pub fn is_esp(&self) -> bool {
        self.type_name.eq_ignore_ascii_case("EFI System")
    }
    /// What it probably is, for people: "Windows", "Linux", "EFI system".
    pub fn describe(&self) -> String {
        match self.fstype.as_str() {
            _ if self.is_esp() => "EFI system".into(),
            "ntfs" => "Windows".into(),
            "BitLocker" => "Windows (BitLocker)".into(),
            "ext4" | "btrfs" | "xfs" => "Linux".into(),
            "" => "Unformatted".into(),
            other => other.to_string(),
        }
    }
}

/// A gap of unused space on a disk.
#[derive(Clone, Debug, PartialEq)]
pub struct FreeSpace {
    pub start: u64,
    pub size: u64,
}

impl Disk {
    pub fn name(&self) -> String {
        let model = if self.model.is_empty() { "Disk" } else { &self.model };
        format!("{} ({}, {})", model, self.path, human(self.size))
    }

    /// Unused gaps big enough to install into.
    pub fn free_space(&self) -> Vec<FreeSpace> {
        let mut parts: Vec<&Partition> = self.partitions.iter().collect();
        parts.sort_by_key(|p| p.start);
        let mut gaps = Vec::new();
        let mut cursor = GPT_RESERVED;
        for p in parts {
            if p.start > cursor {
                gaps.push(FreeSpace { start: cursor, size: p.start - cursor });
            }
            cursor = cursor.max(p.end());
        }
        let end = self.size.saturating_sub(GPT_RESERVED);
        if end > cursor {
            gaps.push(FreeSpace { start: cursor, size: end - cursor });
        }
        gaps.retain(|g| g.size >= MIN_INSTALL);
        gaps
    }

    pub fn esp(&self) -> Option<&Partition> {
        self.partitions.iter().find(|p| p.is_esp())
    }
}

/// "512 GB" style sizes (decimal, as disks are sold).
pub fn human(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else if gb >= 10.0 {
        format!("{gb:.0} GB")
    } else {
        format!("{gb:.1} GB")
    }
}

// --- lsblk --------------------------------------------------------------

#[derive(Deserialize)]
struct Lsblk {
    blockdevices: Vec<Dev>,
}

#[derive(Deserialize, Clone)]
struct Dev {
    path: String,
    #[serde(default)]
    size: u64,
    #[serde(rename = "type")]
    kind: String,
    fstype: Option<String>,
    model: Option<String>,
    serial: Option<String>,
    #[serde(deserialize_with = "flag", default)]
    rm: bool,
    #[serde(deserialize_with = "flag", default)]
    ro: bool,
    parttypename: Option<String>,
    label: Option<String>,
    #[serde(default)]
    mountpoints: Vec<Option<String>>,
    /// Partition start in 512-byte sectors.
    start: Option<u64>,
    partn: Option<u32>,
    #[serde(default)]
    children: Vec<Dev>,
}

/// lsblk prints flags as true/false or "0"/"1" depending on its version.
fn flag<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum F {
        B(bool),
        S(String),
        N(u8),
    }
    Ok(match F::deserialize(d)? {
        F::B(b) => b,
        F::S(s) => s == "1" || s == "true",
        F::N(n) => n == 1,
    })
}

/// The columns `parse_lsblk` expects.
pub const LSBLK_ARGS: [&str; 4] = [
    "--json",
    "--bytes",
    "--output",
    "PATH,SIZE,TYPE,FSTYPE,MODEL,SERIAL,RM,RO,PARTTYPENAME,LABEL,MOUNTPOINTS,START,PARTN",
];

pub fn parse_lsblk(json: &str) -> Result<Vec<Disk>, String> {
    let parsed: Lsblk = serde_json::from_str(json).map_err(|e| format!("couldn't read disk list: {e}"))?;
    let mut disks = Vec::new();
    for d in parsed.blockdevices {
        if d.kind != "disk" || d.ro || d.size == 0 {
            continue;
        }
        let mounted = |dev: &Dev| dev.mountpoints.iter().flatten().any(|m| m.starts_with("/iso") || m == "/run/rootfsbase" || m == "/");
        let is_boot_medium = mounted(&d) || d.children.iter().any(|c| mounted(c));
        let partitions = d
            .children
            .iter()
            .filter(|c| c.kind == "part")
            .map(|c| Partition {
                path: c.path.clone(),
                number: c.partn.unwrap_or(0),
                start: c.start.unwrap_or(0) * 512,
                size: c.size,
                fstype: c.fstype.clone().unwrap_or_default(),
                label: c.label.clone().unwrap_or_default(),
                type_name: c.parttypename.clone().unwrap_or_default(),
            })
            .collect();
        disks.push(Disk {
            path: d.path,
            size: d.size,
            model: d.model.unwrap_or_default().trim().to_string(),
            serial: d.serial.unwrap_or_default().trim().to_string(),
            removable: d.rm,
            partitions,
            is_boot_medium,
        });
    }
    Ok(disks)
}

pub fn disks() -> Result<Vec<Disk>, String> {
    let out = Command::new("lsblk").args(LSBLK_ARGS).output().map_err(|e| format!("couldn't run lsblk: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    parse_lsblk(&String::from_utf8_lossy(&out.stdout))
}

// --- CPU and GPU ----------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hardware {
    pub cpu: String,
    pub cpu_maker: CpuMaker,
    pub gpus: Vec<Gpu>,
}

/// Who made the processor: it picks the microcode updates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CpuMaker {
    Amd,
    Intel,
    #[default]
    Other,
}

impl CpuMaker {
    /// From /proc/cpuinfo's vendor_id.
    pub fn from_vendor_id(id: &str) -> Self {
        match id.trim() {
            "AuthenticAMD" => CpuMaker::Amd,
            "GenuineIntel" => CpuMaker::Intel,
            _ => CpuMaker::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gpu {
    Amd,
    Intel,
    Nvidia,
    Other,
}

impl Gpu {
    pub fn name(self) -> &'static str {
        match self {
            Gpu::Amd => "AMD graphics",
            Gpu::Intel => "Intel graphics",
            Gpu::Nvidia => "NVIDIA graphics",
            Gpu::Other => "Other graphics",
        }
    }
    /// Whether Brasa ships drivers for it (NVIDIA since the nvidia module).
    pub fn supported(self) -> bool {
        true
    }
}

pub fn hardware() -> Hardware {
    let cpuinfo = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    let field = |name: &str| cpuinfo.lines().find(|l| l.starts_with(name)).and_then(|l| l.split(':').nth(1)).unwrap_or("").trim().to_string();
    let cpu = field("model name");
    let cpu_maker = CpuMaker::from_vendor_id(&field("vendor_id"));
    let mut gpus = Vec::new();
    if let Ok(entries) = std::fs::read_dir("/sys/bus/pci/devices") {
        for e in entries.flatten() {
            let class = std::fs::read_to_string(e.path().join("class")).unwrap_or_default();
            // PCI class 0x03xxxx is a display controller.
            if !class.trim().starts_with("0x03") {
                continue;
            }
            let vendor = std::fs::read_to_string(e.path().join("vendor")).unwrap_or_default();
            let gpu = match vendor.trim() {
                "0x1002" => Gpu::Amd,
                "0x8086" => Gpu::Intel,
                "0x10de" => Gpu::Nvidia,
                _ => Gpu::Other,
            };
            if !gpus.contains(&gpu) {
                gpus.push(gpu);
            }
        }
    }
    Hardware { cpu, cpu_maker, gpus }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"blockdevices":[
      {"path":"/dev/nvme0n1","size":1000204886016,"type":"disk","fstype":null,"model":"Samsung SSD 990 PRO 1TB ","serial":"S6Z","rm":false,"ro":false,"parttypename":null,"label":null,"mountpoints":[null],"start":null,"partn":null,
       "children":[
        {"path":"/dev/nvme0n1p1","size":104857600,"type":"part","fstype":"vfat","model":null,"serial":null,"rm":false,"ro":false,"parttypename":"EFI System","label":"SYSTEM","mountpoints":[null],"start":2048,"partn":1},
        {"path":"/dev/nvme0n1p2","size":16777216,"type":"part","fstype":null,"model":null,"serial":null,"rm":false,"ro":false,"parttypename":"Microsoft reserved","label":null,"mountpoints":[null],"start":206848,"partn":2},
        {"path":"/dev/nvme0n1p3","size":500000000000,"type":"part","fstype":"ntfs","model":null,"serial":null,"rm":false,"ro":false,"parttypename":"Microsoft basic data","label":"Windows","mountpoints":[null],"start":239616,"partn":3}
       ]},
      {"path":"/dev/sda","size":31000000000,"type":"disk","fstype":"iso9660","model":"USB Stick","serial":"U1","rm":"1","ro":"0","parttypename":null,"label":"BRASA","mountpoints":["/iso"],"start":null,"partn":null},
      {"path":"/dev/sr0","size":1073741312,"type":"rom","fstype":null,"model":"DVD","serial":null,"rm":true,"ro":true,"parttypename":null,"label":null,"mountpoints":[null],"start":null,"partn":null}
    ]}"#;

    #[test]
    fn reads_disks_and_skips_roms() {
        let disks = parse_lsblk(SAMPLE).unwrap();
        assert_eq!(disks.len(), 2);
        let nvme = &disks[0];
        assert_eq!(nvme.model, "Samsung SSD 990 PRO 1TB");
        assert_eq!(nvme.partitions.len(), 3);
        assert_eq!(nvme.partitions[0].start, 2048 * 512);
        assert!(nvme.esp().is_some());
        assert_eq!(nvme.partitions[2].describe(), "Windows");
        assert!(!nvme.is_boot_medium);
        assert!(disks[1].is_boot_medium, "the USB stick running the installer");
        assert!(disks[1].removable, "old-style \"1\" flags parse");
    }

    #[test]
    fn finds_free_space_after_windows() {
        let disks = parse_lsblk(SAMPLE).unwrap();
        let gaps = disks[0].free_space();
        assert_eq!(gaps.len(), 1);
        assert!(gaps[0].size > 400 * GIB && gaps[0].size < 500 * GIB);
    }

    #[test]
    fn empty_disk_is_one_big_gap() {
        let d = Disk { path: "/dev/vda".into(), size: 64 * GIB, model: String::new(), serial: String::new(), removable: false, partitions: vec![], is_boot_medium: false };
        assert_eq!(d.free_space().len(), 1);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(1_000_204_886_016), "1.0 TB");
        assert_eq!(human(500_000_000_000), "500 GB");
    }
}
