//! Turns the choices made in the installer into an install plan: the exact
//! commands to run, in order, and a plain-language summary for the Review step.
//! Pure: nothing here touches a disk, so every plan can be tested.

use crate::probe::{human, CpuMaker, Disk, FreeSpace, Gpu, Partition, GIB};

/// Where the Brasa source sits on the installer ISO (used by the automated
/// VM tests, which install the ISO's own Brasa rather than a release).
pub const SOURCE: &str = "/etc/brasa-source";
/// The GitHub repository (owner/name) Brasa's releases come from, on the ISO.
pub const REPOSITORY_FILE: &str = "/etc/brasa-repository";
/// Stands for the release in the PC's flake until the newest is looked up.
const RELEASE: &str = "@RELEASE@";

/// Which Brasa the new PC runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source {
    /// The newest release on GitHub, which it then follows (Settings > Updates).
    Release,
    /// The ISO's own copy (the automated VM tests: what's being tested may
    /// not be released yet). Such a PC doesn't follow releases.
    Local,
}
const ROOT_LABEL: &str = "brasa-root";
const BOOT_LABEL: &str = "brasa-boot";
const ESP_TYPE: &str = "C12A7328-F81F-11D2-BA4B-00A0C93EC93B";
const XBOOTLDR_TYPE: &str = "BC13C2FF-59E6-4262-A352-B275FD6F7172";
const ROOT_TYPE: &str = "4F68BCE3-E8CD-4DB1-96E7-FBCAF984B709";
const MIB: u64 = 1024 * 1024;
const BOOT_SIZE: u64 = GIB;
/// An existing EFI partition this big can hold Brasa's boot files directly.
const ESP_BIG_ENOUGH: u64 = 512 * MIB;

#[derive(Clone, Debug, PartialEq)]
pub enum Target {
    /// Wipe the disk and give all of it to Brasa.
    Erase { disk: Disk },
    /// Install into unused space; nothing else changes.
    FreeSpace { disk: Disk, gap: FreeSpace },
    /// Shrink another system's partition to `new_size` and install in the space freed.
    Alongside { disk: Disk, partition: Partition, new_size: u64 },
}

impl Target {
    pub fn disk(&self) -> &Disk {
        match self {
            Target::Erase { disk } | Target::FreeSpace { disk, .. } | Target::Alongside { disk, .. } => disk,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Choices {
    pub gaming: bool,
    pub dev: bool,
    pub target: Target,
    /// Disk encryption passphrase, if encryption was chosen.
    pub encrypt: Option<String>,
    pub username: String,
    pub password: String,
    pub hostname: String,
    pub timezone: String,
    pub locale: String,
    pub keyboard: String,
    pub gpus: Vec<Gpu>,
    pub cpu_maker: CpuMaker,
    /// Joined a Wi-Fi network in the installer: copy it to the new system.
    pub wifi: bool,
    pub source: Source,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Step {
    /// What the person sees while it runs.
    pub label: String,
    pub program: String,
    pub args: Vec<String>,
    /// Fed to the program's input (passphrases, sfdisk scripts, file contents).
    pub stdin: Option<String>,
    /// Hide the input from logs (passwords).
    pub secret: bool,
}

impl Step {
    fn new(label: &str, program: &str, args: &[&str]) -> Self {
        Step { label: label.into(), program: program.into(), args: args.iter().map(|a| a.to_string()).collect(), stdin: None, secret: false }
    }
    fn input(mut self, text: impl Into<String>) -> Self {
        self.stdin = Some(text.into());
        self
    }
    fn secret(mut self) -> Self {
        self.secret = true;
        self
    }
    /// The command line, for the log and dry runs.
    pub fn command_line(&self) -> String {
        let mut s = self.program.clone();
        for a in &self.args {
            s.push(' ');
            s.push_str(a);
        }
        if self.stdin.is_some() {
            s.push_str(if self.secret { "  < (hidden)" } else { "  < (input)" });
        }
        s
    }
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub steps: Vec<Step>,
    /// Plain-language lines for the Review step.
    pub summary: Vec<String>,
    /// Lines naming exactly what will be erased or shrunk.
    pub warnings: Vec<String>,
}

pub fn validate_username(name: &str) -> Result<(), String> {
    let ok_start = name.chars().next().is_some_and(|c| c.is_ascii_lowercase() || c == '_');
    let ok_rest = name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
    if name.is_empty() {
        Err("Enter a user name.".into())
    } else if name.len() > 32 || !ok_start || !ok_rest {
        Err("Use lowercase letters, digits, - and _, starting with a letter (32 characters at most).".into())
    } else if ["root", "nobody", "nixbld"].contains(&name) {
        Err("That name is reserved by the system. Pick another.".into())
    } else {
        Ok(())
    }
}

fn align_up(bytes: u64) -> u64 {
    bytes.div_ceil(MIB) * MIB
}

fn sectors(bytes: u64) -> u64 {
    bytes / 512
}

fn by_label(label: &str) -> String {
    format!("/dev/disk/by-partlabel/{label}")
}

/// How the boot files are laid out.
#[derive(Clone, Debug, PartialEq)]
enum Boot {
    /// A new EFI partition, mounted at /boot.
    NewEsp,
    /// The disk's existing EFI partition is big enough: mount it at /boot, never format it.
    SharedEsp(String),
    /// The existing EFI partition is too small (Windows makes 100 MB ones): add a
    /// 1 GB XBOOTLDR partition at /boot and mount the EFI partition at /efi.
    Xbootldr { esp: String },
}

fn boot_layout(target: &Target) -> Result<Boot, String> {
    match target {
        Target::Erase { .. } => Ok(Boot::NewEsp),
        Target::FreeSpace { disk, .. } | Target::Alongside { disk, .. } => match disk.esp() {
            None => Err(format!(
                "{} has no EFI system partition. Brasa needs a UEFI system; erase the disk or install on another one.",
                disk.path
            )),
            Some(esp) if esp.size >= ESP_BIG_ENOUGH => Ok(Boot::SharedEsp(esp.path.clone())),
            Some(esp) => Ok(Boot::Xbootldr { esp: esp.path.clone() }),
        },
    }
}

/// The PC's own flake, /etc/brasa/flake.nix: the Brasa it runs (a release,
/// filled in during the install, or the ISO's copy) and its modules.
fn pc_flake(c: &Choices) -> String {
    let url = match c.source {
        Source::Release => format!("github:{{repository}}/{RELEASE}"),
        Source::Local => "path:./source".to_string(),
    };
    let mut modules = vec!["./configuration.nix", "./hardware.nix"];
    // Drivers and microcode for what the installer found: a module per maker.
    if c.gpus.contains(&Gpu::Amd) || c.cpu_maker == CpuMaker::Amd {
        modules.push("brasa.nixosModules.amd");
    }
    if c.gpus.contains(&Gpu::Intel) || c.cpu_maker == CpuMaker::Intel {
        modules.push("brasa.nixosModules.intel");
    }
    if c.gpus.contains(&Gpu::Nvidia) {
        modules.push("brasa.nixosModules.nvidia");
    }
    let mut s = String::from("# This PC's Brasa, written by the Brasa installer.\n");
    match c.source {
        Source::Release => s.push_str("# The release it runs: Settings > Updates moves it to the newest one.\n"),
        Source::Local => s.push_str("# Built from a copy of Brasa (a test install): it doesn't follow releases.\n"),
    }
    s.push_str("# This PC's own settings are in configuration.nix.\n{\n");
    s.push_str(&format!("  inputs.brasa.url = \"{url}\";\n\n"));
    s.push_str("  outputs = { brasa, ... }: {\n");
    s.push_str("    nixosConfigurations.local = brasa.lib.mkSystem {\n");
    s.push_str(&format!("      modules = [ {} ];\n", modules.join(" ")));
    s.push_str("    };\n  };\n}\n");
    s
}

/// This PC's settings, /etc/brasa/configuration.nix.
fn configuration(c: &Choices, boot: &Boot) -> String {
    let mut s = String::from("# This PC's settings, written by the Brasa installer. Change editions in Settings, or edit here and rebuild.\n{ ... }:\n{\n");
    s.push_str(&format!("  networking.hostName = \"{}\";\n", c.hostname));
    s.push_str(&format!("  brasa.user = \"{}\";\n", c.username));
    s.push_str(&format!("  brasa.gaming.enable = {};\n", c.gaming));
    s.push_str(&format!("  brasa.dev.enable = {};\n\n", c.dev));
    // No time.timeZone: the zone is /etc/localtime (set below), so Settings
    // can change it later (timedated can't while NixOS sets it).
    s.push_str(&format!("  i18n.defaultLocale = \"{}\";\n", c.locale));
    s.push_str(&format!("  services.xserver.xkb.layout = \"{}\";\n", c.keyboard));
    s.push_str("  console.useXkbConfig = true;\n");
    if let Boot::Xbootldr { .. } = boot {
        s.push_str("\n  # The EFI partition is shared and small; boot files live on /boot (XBOOTLDR).\n");
        s.push_str("  boot.loader.efi.efiSysMountPoint = \"/efi\";\n");
        s.push_str("  boot.loader.systemd-boot.xbootldrMountPoint = \"/boot\";\n");
    }
    s.push_str("}\n");
    s
}

pub fn plan(c: &Choices) -> Result<Plan, String> {
    validate_username(&c.username)?;
    if c.password.is_empty() {
        return Err("Enter a password.".into());
    }
    let boot = boot_layout(&c.target)?;
    let disk = c.target.disk().clone();
    let mut steps = Vec::new();
    let mut summary = Vec::new();
    let mut warnings = Vec::new();

    let editions = match (c.gaming, c.dev) {
        (true, true) => "Blaze and Forge (gaming and developer tools)",
        (true, false) => "Blaze (gaming)",
        (false, true) => "Forge (developer tools)",
        (false, false) => "Brasa desktop",
    };
    summary.push(format!("Edition: {editions}"));

    // 1. Make room.
    let gap = match &c.target {
        Target::Erase { disk } => {
            warnings.push(format!("Everything on {} will be erased.", disk.name()));
            summary.push(format!("Disk: all of {}", disk.name()));
            let script = format!(
                "label: gpt\nsize={}, type={ESP_TYPE}, name=\"{BOOT_LABEL}\"\ntype={ROOT_TYPE}, name=\"{ROOT_LABEL}\"\n",
                sectors(BOOT_SIZE)
            );
            steps.push(Step::new("Partitioning the disk", "sfdisk", &["--wipe", "always", "--wipe-partitions", "always", &disk.path]).input(script));
            None
        }
        Target::FreeSpace { gap, .. } => {
            summary.push(format!("Disk: {} of free space on {}", human(gap.size), disk.name()));
            Some(gap.clone())
        }
        Target::Alongside { partition, new_size, .. } => {
            let freed = partition.size - new_size;
            warnings.push(format!(
                "{} ({}) on {} will shrink from {} to {}.",
                partition.path,
                partition.describe(),
                disk.path,
                human(partition.size),
                human(*new_size)
            ));
            summary.push(format!("Disk: {} freed from {} ({})", human(freed), partition.path, partition.describe()));
            // Leave the filesystem a little smaller than its partition.
            let fs_size = new_size - 16 * MIB;
            match partition.fstype.as_str() {
                "ntfs" => {
                    let size = fs_size.to_string();
                    steps.push(Step::new("Shrinking Windows", "ntfsresize", &["--size", &size, &partition.path]).input("y\n"));
                }
                "ext4" => {
                    steps.push(Step::new("Checking the Linux partition", "e2fsck", &["-fy", &partition.path]));
                    let size = format!("{}K", fs_size / 1024);
                    steps.push(Step::new("Shrinking the Linux partition", "resize2fs", &[&partition.path, &size]));
                }
                other => return Err(format!("Brasa can't shrink {other} partitions yet.")),
            }
            let number = partition.number.to_string();
            steps.push(
                Step::new("Updating the partition table", "sfdisk", &["--no-reread", "-N", &number, &disk.path])
                    .input(format!(", {}\n", sectors(*new_size))),
            );
            let start = align_up(partition.start + new_size);
            Some(FreeSpace { start, size: partition.end().saturating_sub(start) })
        }
    };

    // 2. Create Brasa's partitions in the gap (free space and alongside).
    if let Some(gap) = gap {
        let start = align_up(gap.start);
        let end = gap.start + gap.size;
        let mut script = String::new();
        let mut root_start = start;
        if let Boot::Xbootldr { .. } = boot {
            script.push_str(&format!(
                "start={}, size={}, type={XBOOTLDR_TYPE}, name=\"{BOOT_LABEL}\"\n",
                sectors(start),
                sectors(BOOT_SIZE)
            ));
            root_start = start + BOOT_SIZE;
        }
        let root_size = (end - root_start) / MIB * MIB;
        script.push_str(&format!("start={}, size={}, type={ROOT_TYPE}, name=\"{ROOT_LABEL}\"\n", sectors(root_start), sectors(root_size)));
        steps.push(Step::new("Adding Brasa's partitions", "sfdisk", &["--append", &disk.path]).input(script));
    }
    steps.push(Step::new("Waiting for the new partitions", "udevadm", &["settle"]));

    // 3. Filesystems.
    let new_boot = matches!(boot, Boot::NewEsp | Boot::Xbootldr { .. });
    if new_boot {
        steps.push(Step::new("Formatting the boot partition", "mkfs.fat", &["-F", "32", "-n", "BRASABOOT", &by_label(BOOT_LABEL)]));
    }
    let root_dev = if let Some(pass) = &c.encrypt {
        summary.push("Encryption: on (passphrase at every start)".into());
        steps.push(
            Step::new("Encrypting the disk", "cryptsetup", &["luksFormat", "--batch-mode", "--type", "luks2", "--key-file", "-", &by_label(ROOT_LABEL)])
                .input(pass.clone())
                .secret(),
        );
        steps.push(
            Step::new("Unlocking the disk", "cryptsetup", &["open", "--key-file", "-", &by_label(ROOT_LABEL), "cryptroot"])
                .input(pass.clone())
                .secret(),
        );
        "/dev/mapper/cryptroot".to_string()
    } else {
        summary.push("Encryption: off".into());
        by_label(ROOT_LABEL)
    };
    steps.push(Step::new("Formatting Brasa's partition", "mkfs.ext4", &["-F", "-L", "brasa", &root_dev]));

    // 4. Mount.
    steps.push(Step::new("Mounting", "mkdir", &["-p", "/mnt"]));
    steps.push(Step::new("Mounting", "mount", &[&root_dev, "/mnt"]));
    steps.push(Step::new("Mounting", "mkdir", &["-p", "/mnt/boot"]));
    match &boot {
        Boot::NewEsp => steps.push(Step::new("Mounting", "mount", &["-o", "umask=077", &by_label(BOOT_LABEL), "/mnt/boot"])),
        Boot::SharedEsp(esp) => steps.push(Step::new("Mounting", "mount", &["-o", "umask=077", esp, "/mnt/boot"])),
        Boot::Xbootldr { esp } => {
            steps.push(Step::new("Mounting", "mount", &["-o", "umask=077", &by_label(BOOT_LABEL), "/mnt/boot"]));
            steps.push(Step::new("Mounting", "mkdir", &["-p", "/mnt/efi"]));
            steps.push(Step::new("Mounting", "mount", &["-o", "umask=077", esp, "/mnt/efi"]));
        }
    }

    // 5. Configuration: this PC's own flake (the Brasa it runs) and settings.
    steps.push(Step::new("Writing this PC's settings", "mkdir", &["-p", "/mnt/etc/brasa"]));
    if c.source == Source::Local {
        // The ISO's copy is a link into its read-only store: copy the files
        // themselves (-L), as ordinary writable files. The flake names it by
        // a relative path (Nix won't take an input through a link).
        let contents = format!("{SOURCE}/.");
        steps.push(Step::new("Copying Brasa", "mkdir", &["-p", "/mnt/etc/brasa/source"]));
        steps.push(Step::new("Copying Brasa", "cp", &["-rL", "--no-preserve=mode,ownership", &contents, "/mnt/etc/brasa/source"]));
    }
    if c.wifi {
        // So the installed system is online on first start, on the same network.
        steps.push(Step::new("Saving your Wi-Fi network", "mkdir", &["-p", "/mnt/etc/NetworkManager/system-connections"]));
        steps.push(Step::new("Saving your Wi-Fi network", "install", &["-m", "600", crate::net::KEYFILE, "/mnt/etc/NetworkManager/system-connections/"]));
    }
    steps.push(Step::new("Writing this PC's settings", "tee", &["/mnt/etc/brasa/flake.nix"]).input(pc_flake(c)));
    if c.source == Source::Release {
        // The newest release, from the repository named on the ISO.
        let script = format!(
            "repo=$(cat {REPOSITORY_FILE}) && \
             tag=$(curl -fsSL --max-time 60 https://api.github.com/repos/$repo/releases/latest | jq -r '.tag_name // empty') && \
             [ -n \"$tag\" ] && sed -i \"s|{{repository}}/{RELEASE}|$repo/$tag|\" /mnt/etc/brasa/flake.nix"
        );
        steps.push(Step::new("Finding the newest Brasa", "sh", &["-c", &script]));
    }
    steps.push(Step::new("Writing this PC's settings", "tee", &["/mnt/etc/brasa/configuration.nix"]).input(configuration(c, &boot)));
    steps.push(Step::new(
        "Detecting hardware",
        "sh",
        &["-c", "nixos-generate-config --root /mnt --show-hardware-config > /mnt/etc/brasa/hardware.nix"],
    ));

    // 6. Install, set the password, tidy up.
    // Lock the PC's flake first: nixos-install would otherwise write
    // flake.lock between reading the flake and building it, and the two
    // wouldn't match.
    steps.push(Step::new(
        "Installing Brasa (downloading packages)",
        "nix",
        &["--extra-experimental-features", "nix-command flakes", "flake", "lock", "path:/mnt/etc/brasa"],
    ));
    steps.push(Step::new(
        "Installing Brasa (downloading packages)",
        "nixos-install",
        &["--flake", "/mnt/etc/brasa#local", "--no-root-passwd", "--no-channel-copy"],
    ));
    // The time zone, as a link timedated (Settings > Date & time) can change.
    steps.push(Step::new("Setting the time zone", "ln", &["-sfn", &format!("/etc/zoneinfo/{}", c.timezone), "/mnt/etc/localtime"]));
    steps.push(Step::new("Creating your account", "nixos-enter", &["--root", "/mnt", "-c", "chpasswd"]).input(format!("{}:{}\n", c.username, c.password)).secret());
    steps.push(Step::new("Finishing", "umount", &["-R", "/mnt"]));
    if c.encrypt.is_some() {
        steps.push(Step::new("Finishing", "cryptsetup", &["close", "cryptroot"]));
    }

    summary.push(format!("Account: {} on \"{}\"", c.username, c.hostname));
    summary.push(format!("Time zone: {}  ·  Language: {}  ·  Keyboard: {}", c.timezone, c.locale, c.keyboard));
    Ok(Plan { steps, summary, warnings })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::probe::Disk;

    fn disk(parts: Vec<Partition>) -> Disk {
        Disk { path: "/dev/vda".into(), size: 500 * GIB, model: "QEMU HARDDISK".into(), serial: "t".into(), removable: false, partitions: parts, is_boot_medium: false }
    }

    fn part(n: u32, start: u64, size: u64, fstype: &str, type_name: &str) -> Partition {
        Partition { path: format!("/dev/vda{n}"), number: n, start, size, fstype: fstype.into(), label: String::new(), type_name: type_name.into() }
    }

    #[test]
    fn drivers_follow_the_hardware() {
        // An Intel processor with an NVIDIA card: Intel microcode and NVIDIA's
        // driver, nothing from AMD.
        let mut c = choices(Target::Erase { disk: disk(vec![]) });
        c.gpus = vec![Gpu::Nvidia];
        c.cpu_maker = CpuMaker::Intel;
        let flake = pc_flake(&c);
        assert!(flake.contains("brasa.nixosModules.intel"));
        assert!(flake.contains("brasa.nixosModules.nvidia"));
        assert!(!flake.contains("brasa.nixosModules.amd"));
        // An AMD processor with an NVIDIA card: AMD's microcode too.
        c.cpu_maker = CpuMaker::Amd;
        let flake = pc_flake(&c);
        assert!(flake.contains("brasa.nixosModules.amd") && flake.contains("brasa.nixosModules.nvidia"));
        assert!(Gpu::Nvidia.supported());
        assert_eq!(CpuMaker::from_vendor_id(" GenuineIntel"), CpuMaker::Intel);
    }

    fn choices(target: Target) -> Choices {
        Choices {
            gaming: true,
            dev: false,
            target,
            encrypt: None,
            username: "alex".into(),
            password: "s3cret pass".into(),
            hostname: "brasa".into(),
            timezone: "Europe/London".into(),
            locale: "en_GB.UTF-8".into(),
            keyboard: "gb".into(),
            gpus: vec![Gpu::Amd],
            cpu_maker: CpuMaker::Amd,
            wifi: false,
            source: Source::Release,
        }
    }

    fn windows_disk(esp_size: u64) -> Disk {
        disk(vec![
            part(1, MIB, esp_size, "vfat", "EFI System"),
            part(2, MIB + esp_size, 16 * MIB, "", "Microsoft reserved"),
            part(3, 200 * MIB, 400 * GIB, "ntfs", "Microsoft basic data"),
        ])
    }

    #[test]
    fn erase_wipes_and_creates_gpt() {
        let p = plan(&choices(Target::Erase { disk: disk(vec![]) })).unwrap();
        let first = &p.steps[0];
        assert_eq!(first.program, "sfdisk");
        assert!(first.args.contains(&"--wipe".to_string()));
        assert!(first.stdin.as_ref().unwrap().starts_with("label: gpt"));
        assert!(p.warnings[0].contains("erased"));
        assert!(p.steps.iter().any(|s| s.program == "mkfs.fat"));
    }

    #[test]
    fn secrets_never_appear_on_command_lines() {
        let mut c = choices(Target::Erase { disk: disk(vec![]) });
        c.encrypt = Some("disk phrase".into());
        let p = plan(&c).unwrap();
        for s in &p.steps {
            let line = s.command_line();
            assert!(!line.contains("disk phrase") && !line.contains("s3cret"), "leaked in: {line}");
            if s.stdin.as_deref().is_some_and(|i| i.contains("disk phrase") || i.contains("s3cret")) {
                assert!(s.secret, "{} carries a secret but isn't marked secret", s.label);
            }
        }
        assert!(p.steps.iter().any(|s| s.args.contains(&"luksFormat".to_string())));
    }

    #[test]
    fn alongside_shrinks_the_filesystem_before_the_partition() {
        let d = windows_disk(100 * MIB);
        let ntfs = d.partitions[2].clone();
        let p = plan(&choices(Target::Alongside { disk: d, partition: ntfs, new_size: 150 * GIB })).unwrap();
        let fs = p.steps.iter().position(|s| s.program == "ntfsresize").unwrap();
        let table = p.steps.iter().position(|s| s.args.contains(&"-N".to_string())).unwrap();
        assert!(fs < table, "filesystem must shrink before its partition");
        assert!(p.warnings[0].contains("shrink"));
        // Windows' 100 MB EFI partition is too small: an XBOOTLDR partition is added
        // and the EFI partition is mounted, never formatted.
        assert!(p.steps.iter().any(|s| s.stdin.as_deref().is_some_and(|i| i.contains(XBOOTLDR_TYPE))));
        assert!(p.steps.iter().any(|s| s.args == ["-o", "umask=077", "/dev/vda1", "/mnt/efi"]));
        assert!(!p.steps.iter().any(|s| s.program == "mkfs.fat" && s.args.contains(&"/dev/vda1".to_string())));
    }

    #[test]
    fn a_big_efi_partition_is_shared_not_formatted() {
        let d = windows_disk(GIB);
        let gap = FreeSpace { start: 401 * GIB, size: 90 * GIB };
        let p = plan(&choices(Target::FreeSpace { disk: d, gap })).unwrap();
        assert!(!p.steps.iter().any(|s| s.program == "mkfs.fat"));
        assert!(p.steps.iter().any(|s| s.args == ["-o", "umask=077", "/dev/vda1", "/mnt/boot"]));
    }

    #[test]
    fn settings_carry_the_choices() {
        let p = plan(&choices(Target::Erase { disk: disk(vec![]) })).unwrap();
        let written = |name: &str| p.steps.iter().find(|s| s.program == "tee" && s.args[0].ends_with(name)).unwrap().stdin.clone().unwrap();
        let settings = written("configuration.nix");
        assert!(settings.contains("brasa.gaming.enable = true;"));
        assert!(settings.contains("brasa.dev.enable = false;"));
        assert!(settings.contains("brasa.user = \"alex\";"));
        // The time zone is a link Settings can change, not part of the settings.
        assert!(!settings.contains("time.timeZone"));
        let zone = p.steps.iter().find(|s| s.program == "ln").unwrap();
        assert_eq!(zone.args, ["-sfn", "/etc/zoneinfo/Europe/London", "/mnt/etc/localtime"]);
        // The PC's flake follows a release, filled in by a later step, and
        // brings AMD's drivers for an AMD graphics card.
        let flake = written("flake.nix");
        assert!(flake.contains("inputs.brasa.url = \"github:{repository}/@RELEASE@\";"));
        assert!(flake.contains("brasa.nixosModules.amd"));
        let tee = p.steps.iter().position(|s| s.args[0].ends_with("flake.nix")).unwrap();
        let newest = p.steps.iter().position(|s| s.label == "Finding the newest Brasa").unwrap();
        let install = p.steps.iter().position(|s| s.program == "nixos-install").unwrap();
        assert!(tee < newest && newest < install);
        let lock = p.steps.iter().position(|s| s.args.contains(&"lock".to_string())).unwrap();
        assert!(newest < lock && lock < install);
        assert!(p.steps[newest].args[1].contains("/etc/brasa-repository"));
    }

    #[test]
    fn test_installs_use_the_isos_copy() {
        let mut c = choices(Target::Erase { disk: disk(vec![]) });
        c.source = Source::Local;
        let p = plan(&c).unwrap();
        let flake = p.steps.iter().find(|s| s.args.first().is_some_and(|a| a.ends_with("flake.nix"))).unwrap().stdin.clone().unwrap();
        assert!(flake.contains("inputs.brasa.url = \"path:./source\";"));
        assert!(!p.steps.iter().any(|s| s.label == "Finding the newest Brasa"));
        assert!(p.steps.iter().any(|s| s.program == "cp" && s.args.last().unwrap() == "/mnt/etc/brasa/source"));
    }

    #[test]
    fn no_efi_partition_means_no_side_by_side() {
        let d = disk(vec![part(1, MIB, 200 * GIB, "ntfs", "Microsoft basic data")]);
        let gap = FreeSpace { start: 201 * GIB, size: 100 * GIB };
        assert!(plan(&choices(Target::FreeSpace { disk: d, gap })).unwrap_err().contains("UEFI"));
    }

    #[test]
    fn wifi_network_is_carried_over_only_when_used() {
        let wired = plan(&choices(Target::Erase { disk: disk(vec![]) })).unwrap();
        assert!(!wired.steps.iter().any(|s| s.args.iter().any(|a| a.contains("brasa-wifi"))));
        let mut c = choices(Target::Erase { disk: disk(vec![]) });
        c.wifi = true;
        let p = plan(&c).unwrap();
        let copy = p.steps.iter().position(|s| s.args.iter().any(|a| a.contains("brasa-wifi"))).unwrap();
        let install = p.steps.iter().position(|s| s.program == "nixos-install").unwrap();
        assert!(copy < install);
        assert!(p.steps[copy].args.contains(&"600".to_string()), "keyfile stays root-only");
    }

    #[test]
    fn user_names() {
        assert!(validate_username("alex").is_ok());
        assert!(validate_username("Alex").is_err());
        assert!(validate_username("root").is_err());
        assert!(validate_username("").is_err());
    }
}
