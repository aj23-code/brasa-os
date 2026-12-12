//! brasa-status: what Brasa's status menus see, and their actions, from a terminal.
//!
//!   brasa-status                     print network, Bluetooth, sound, battery, media
//!   brasa-status join <network>      join a Wi-Fi network (saved or open)
//!   brasa-status join <network> <password>
//!   brasa-status disconnect          disconnect Wi-Fi
//!   brasa-status wifi on|off
//!   brasa-status volume <0-100>
//!   brasa-status mute on|off
//!   brasa-status output <id>         make an output the default
//!
//! Handy for checking the services where the bar can't be clicked (the test VM).

use brasa_services::{bluetooth, media, network, power, sound};

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        [] => {
            print().await;
            Ok(())
        }
        ["join", ssid, rest @ ..] => join(ssid, rest.first().copied()).await,
        ["disconnect"] => match network::snapshot().await.wifi.first() {
            Some(radio) => network::disconnect(radio.device.clone()).await.map_err(|e| e.to_string()),
            None => Err("no Wi-Fi card".into()),
        },
        ["wifi", on] => network::set_wifi_enabled(*on == "on").await.map_err(|e| e.to_string()),
        ["volume", v] => match v.parse::<f32>() {
            Ok(v) => {
                sound::set_volume(v / 100.0).await;
                Ok(())
            }
            Err(_) => Err("volume is a number from 0 to 100".into()),
        },
        ["mute", on] => {
            sound::set_muted(*on == "on").await;
            Ok(())
        }
        ["output", id] => match id.parse() {
            Ok(id) => {
                sound::set_default(id).await;
                Ok(())
            }
            Err(_) => Err("output id is a number (see brasa-status)".into()),
        },
        _ => Err("usage: brasa-status [join NETWORK [PASSWORD] | disconnect | wifi on|off | volume 0-100 | mute on|off | output ID]".into()),
    };
    if let Err(e) = result {
        eprintln!("brasa-status: {e}");
        std::process::exit(1);
    }
}

async fn join(ssid: &str, password: Option<&str>) -> Result<(), String> {
    let state = network::snapshot().await;
    let radio = state.wifi.first().ok_or("no Wi-Fi card")?;
    let net = radio.networks.iter().find(|n| n.ssid == ssid).cloned().ok_or_else(|| format!("{ssid:?} is not in range"))?;
    let device = radio.device.clone();
    let outcome = match password {
        Some(p) => network::join_with_password(device, net, p.to_string()).await,
        None => network::join(device, net).await,
    };
    match outcome.map_err(|e| e.to_string())? {
        network::Join::Connected => Ok(()),
        network::Join::NeedsPassword => Err(format!("{ssid:?} needs a password: brasa-status join {ssid:?} PASSWORD")),
        network::Join::NeedsSettings => Err(format!("{ssid:?} needs more than a password; use the network settings")),
        network::Join::WrongPassword => Err(format!("{ssid:?} turned the password down")),
        network::Join::Failed => Err(format!("could not join {ssid:?}")),
    }
}

async fn print() {
    let n = network::snapshot().await;
    println!("Network{}", if n.available { "" } else { " (NetworkManager not running)" });
    for w in &n.wired {
        println!("  wired {}: {:?}, cable {}", w.interface, w.link, if w.carrier { "in" } else { "out" });
    }
    println!("  Wi-Fi {}", if n.wifi_enabled { "on" } else { "off" });
    for r in &n.wifi {
        println!("  radio {}: {:?}", r.interface, r.link);
        for net in &r.networks {
            let mut tags = Vec::new();
            if net.active {
                tags.push("connected");
            }
            if net.saved {
                tags.push("saved");
            }
            if net.secured {
                tags.push(match net.security {
                    network::Security::Wpa3 => "WPA3",
                    network::Security::Other => "secured (settings)",
                    _ => "secured",
                });
            }
            println!("    {:3}%  {}  {}", net.strength, net.ssid, tags.join(", "));
        }
    }
    let b = bluetooth::snapshot().await;
    match (b.available, b.powered) {
        (false, _) => println!("Bluetooth: no adapter"),
        (true, powered) => {
            println!("Bluetooth {}", if powered { "on" } else { "off" });
            for d in &b.devices {
                println!("  {} {}{}", d.name, if d.connected { "connected" } else { "" }, d.battery.map(|p| format!(" {p}%")).unwrap_or_default());
            }
        }
    }
    let s = sound::snapshot().await;
    if s.available {
        println!("Sound {:.0}%{}", s.volume * 100.0, if s.muted { " (muted)" } else { "" });
        for o in &s.outputs {
            println!("  {} {:4} {}", if o.default { "*" } else { " " }, o.id, o.name);
        }
    } else {
        println!("Sound: no output");
    }
    let p = power::snapshot().await;
    match &p.battery {
        Some(bat) => println!("Battery {}%{}", bat.percent, if bat.charging { " charging" } else { "" }),
        None => println!("Battery: none"),
    }
    if let Some(profile) = &p.profile {
        println!("Power mode {profile} (of {})", p.profiles.join(", "));
    }
    match media::snapshot().await.player {
        Some(m) => println!("Media: {} - {} ({}, {})", m.title, m.artist, m.app, if m.playing { "playing" } else { "paused" }),
        None => println!("Media: nothing playing"),
    }
}
