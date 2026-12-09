//! Getting online for the install, through NetworkManager on the installer ISO.
//! A wired connection is used as it is; Wi-Fi gets its own step.
//!
//! Wi-Fi passwords never go on a command line: the connection is written as a
//! NetworkManager keyfile (readable by root only), which is also copied to the
//! installed system so it is online on first start.

use std::net::{TcpStream, ToSocketAddrs};
use std::process::Command;
use std::time::Duration;

/// The NetworkManager keyfile the installer writes for Wi-Fi.
pub const KEYFILE: &str = "/etc/NetworkManager/system-connections/brasa-wifi.nmconnection";

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub ssid: String,
    /// Signal strength, 0 to 100.
    pub signal: u8,
    pub security: String,
    pub in_use: bool,
}

impl Network {
    pub fn secure(&self) -> bool {
        !self.security.is_empty() && self.security != "--"
    }
    /// WPA3-only networks need SAE; anything offering WPA2 uses a pre-shared key.
    pub fn key_mgmt(&self) -> &'static str {
        if self.security.contains("SAE") && !self.security.contains("WPA2") && !self.security.contains("WPA1") {
            "sae"
        } else {
            "wpa-psk"
        }
    }
}

/// Is there a working internet connection? Asks NetworkManager, then falls
/// back to reaching the NixOS package cache directly.
pub fn online() -> bool {
    if let Ok(out) = Command::new("nmcli").args(["networking", "connectivity", "check"]).output() {
        if String::from_utf8_lossy(&out.stdout).trim() == "full" {
            return true;
        }
    }
    ("cache.nixos.org", 443)
        .to_socket_addrs()
        .ok()
        .and_then(|mut a| a.next())
        .is_some_and(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(3)).is_ok())
}

/// Does the machine have a Wi-Fi card NetworkManager can use?
pub fn has_wifi() -> bool {
    Command::new("nmcli")
        .args(["-t", "-f", "TYPE", "device"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == "wifi"))
}

pub fn scan() -> Result<Vec<Network>, String> {
    let out = Command::new("nmcli")
        .args(["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list", "--rescan", "yes"])
        .output()
        .map_err(|e| format!("couldn't look for Wi-Fi networks: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(parse_list(&String::from_utf8_lossy(&out.stdout)))
}

/// Splits one line of `nmcli -t` output; fields are separated by ':' and a
/// literal ':' inside a field is written as "\:".
fn fields(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                if let Some(n) = chars.next() {
                    out.last_mut().unwrap().push(n);
                }
            }
            ':' => out.push(String::new()),
            c => out.last_mut().unwrap().push(c),
        }
    }
    out
}

/// Networks from `nmcli -t -f IN-USE,SSID,SIGNAL,SECURITY device wifi list`,
/// one entry per name (the strongest), hidden networks left out, strongest first.
pub fn parse_list(text: &str) -> Vec<Network> {
    let mut nets: Vec<Network> = Vec::new();
    for line in text.lines() {
        let f = fields(line);
        if f.len() < 4 || f[1].is_empty() {
            continue;
        }
        let net = Network { ssid: f[1].clone(), signal: f[2].parse().unwrap_or(0), security: f[3].clone(), in_use: f[0] == "*" };
        match nets.iter_mut().find(|n| n.ssid == net.ssid) {
            Some(existing) => {
                existing.in_use |= net.in_use;
                if net.signal > existing.signal {
                    existing.signal = net.signal;
                }
            }
            None => nets.push(net),
        }
    }
    nets.sort_by(|a, b| b.signal.cmp(&a.signal));
    nets
}

/// The NetworkManager keyfile for a network.
pub fn keyfile(net: &Network, password: Option<&str>) -> String {
    let mut s = format!(
        "[connection]\nid={ssid}\ntype=wifi\nautoconnect=true\n\n[wifi]\nmode=infrastructure\nssid={ssid}\n\n",
        ssid = net.ssid
    );
    if let (true, Some(pass)) = (net.secure(), password) {
        s.push_str(&format!("[wifi-security]\nkey-mgmt={}\npsk={pass}\n\n", net.key_mgmt()));
    }
    s.push_str("[ipv4]\nmethod=auto\n\n[ipv6]\nmethod=auto\n");
    s
}

/// Joins a network: writes its keyfile (root only), reloads NetworkManager and
/// brings the connection up.
pub fn connect(net: &Network, password: Option<&str>) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir_all("/etc/NetworkManager/system-connections").map_err(|e| e.to_string())?;
    std::fs::write(KEYFILE, keyfile(net, password)).map_err(|e| format!("couldn't save the network: {e}"))?;
    std::fs::set_permissions(KEYFILE, std::fs::Permissions::from_mode(0o600)).map_err(|e| e.to_string())?;
    let reload = Command::new("nmcli").args(["connection", "reload"]).output().map_err(|e| e.to_string())?;
    if !reload.status.success() {
        return Err(String::from_utf8_lossy(&reload.stderr).trim().to_string());
    }
    let up = Command::new("nmcli").args(["--wait", "30", "connection", "up", "id", &net.ssid]).output().map_err(|e| e.to_string())?;
    if !up.status.success() {
        let why = String::from_utf8_lossy(&up.stderr).to_lowercase();
        let _ = std::fs::remove_file(KEYFILE);
        let _ = Command::new("nmcli").args(["connection", "reload"]).output();
        return Err(if why.contains("secrets") || why.contains("password") || why.contains("auth") {
            "That password didn't work. Check it and try again.".into()
        } else {
            format!("Couldn't connect to {}. Move closer to the router or try again.", net.ssid)
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "*:Home network:82:WPA2\n :Home network:40:WPA2\n :Cafe\\: guest:55:\n :Neighbours 5G:30:WPA3 SAE\n ::70:WPA2\n";

    #[test]
    fn reads_networks() {
        let nets = parse_list(LIST);
        assert_eq!(nets.len(), 3, "duplicates merged, hidden network skipped");
        assert_eq!(nets[0].ssid, "Home network");
        assert!(nets[0].in_use);
        assert_eq!(nets[0].signal, 82);
        assert_eq!(nets[1].ssid, "Cafe: guest", "escaped colon kept");
        assert!(!nets[1].secure());
        assert_eq!(nets[2].key_mgmt(), "sae");
    }

    #[test]
    fn keyfile_holds_the_password_only_for_secure_networks() {
        let nets = parse_list(LIST);
        let secure = keyfile(&nets[0], Some("hunter22"));
        assert!(secure.contains("psk=hunter22") && secure.contains("key-mgmt=wpa-psk"));
        let open = keyfile(&nets[1], Some("ignored"));
        assert!(!open.contains("psk="));
        assert!(keyfile(&nets[2], Some("x")).contains("key-mgmt=sae"));
    }
}
