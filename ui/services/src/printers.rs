//! Printers, through CUPS's own command-line tools (lpstat, lpinfo, lpadmin,
//! lpoptions, lp, cancel, cupsenable), run in the C locale so their output
//! reads the same everywhere.
//!
//! Printers are added driverless (IPP Everywhere, `-m everywhere`), which
//! covers nearly every network printer of the last decade. USB printers
//! aren't offered yet (they need ipp-usb; see modules/desktop/base.nix). Adding, removing and resuming need CUPS's admin
//! group (wheel on Brasa); when CUPS refuses, the same command runs again
//! through pkexec, so Brasa's admin prompt asks for an administrator's
//! password. Choosing your default printer and cancelling your own jobs need
//! nothing.

use std::process::Command;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    Printing,
    /// Stopped by CUPS (an error, or paused); new jobs wait.
    Stopped(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Printer {
    /// The queue's name (what CUPS and apps call it).
    pub queue: String,
    /// The name people see (its description, else the queue's name).
    pub name: String,
    pub state: State,
    /// This person's default.
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Job {
    /// CUPS's job id, as `cancel` takes it ("Office-12").
    pub id: String,
    pub queue: String,
    pub owner: String,
    pub title: String,
    pub size: String,
}

/// A printer found on the network or plugged in, not yet added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub uri: String,
    pub name: String,
    /// "Network" or "USB".
    pub kind: String,
}

fn run(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .output()
        .map_err(|e| format!("{program} isn't available: {e}"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err.lines().last().unwrap_or("it failed").trim().to_string())
    }
}

/// Runs an admin command, through the admin prompt when CUPS refuses it.
fn run_admin(program: &str, args: &[&str]) -> Result<String, String> {
    match run(program, args) {
        Ok(out) => Ok(out),
        Err(e) if refused(&e) => {
            let path = which(program).unwrap_or_else(|| program.to_string());
            let mut all = vec![path.as_str()];
            all.extend_from_slice(args);
            run("pkexec", &all).map_err(|e| {
                if e.contains("dismissed") || e.contains("Not authorized") || e.contains("126") {
                    "An administrator's password is needed for that.".to_string()
                } else {
                    e
                }
            })
        }
        Err(e) => Err(e),
    }
}

fn refused(err: &str) -> bool {
    let e = err.to_lowercase();
    e.contains("forbidden") || e.contains("not authorized") || e.contains("not allowed") || e.contains("unauthorized")
}

fn which(program: &str) -> Option<String> {
    std::env::var_os("PATH")?
        .to_str()?
        .split(':')
        .map(|dir| format!("{dir}/{program}"))
        .find(|p| std::path::Path::new(p).exists())
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(f).await.expect("printer task")
}

/// The printers added to this computer, the person's default first.
pub async fn printers() -> Vec<Printer> {
    blocking(|| {
        let states = run("lpstat", &["-l", "-p"]).unwrap_or_default();
        let default = run("lpstat", &["-d"]).unwrap_or_default();
        let mut list = parse_printers(&states, default_of(&default).as_deref());
        list.sort_by_key(|p| (!p.default, p.name.to_lowercase()));
        list
    })
    .await
}

/// Jobs waiting or printing, on every printer.
pub async fn jobs() -> Vec<Job> {
    blocking(|| {
        let queues = parse_printers(&run("lpstat", &["-l", "-p"]).unwrap_or_default(), None);
        // lpq has the titles but cuts owners to 7 letters; lpstat has them whole.
        let owners = parse_owners(&run("lpstat", &["-o"]).unwrap_or_default());
        let mut jobs: Vec<Job> = queues.iter().flat_map(|p| parse_lpq(&p.queue, &run("lpq", &["-P", &p.queue]).unwrap_or_default())).collect();
        for j in &mut jobs {
            if let Some((_, o)) = owners.iter().find(|(id, _)| *id == j.id) {
                j.owner = o.clone();
            }
        }
        jobs
    })
    .await
}

/// Looks for printers (a few seconds): on the network and plugged in.
pub async fn find() -> Vec<Found> {
    blocking(|| parse_lpinfo(&run("lpinfo", &["--timeout", "5", "-l", "-v"]).unwrap_or_default())).await
}

/// Adds a printer, driverless. `name` becomes its description.
pub async fn add(uri: String, name: String) -> Result<String, String> {
    blocking(move || {
        let queue = queue_name(&name);
        run_admin("lpadmin", &["-p", &queue, "-E", "-v", &uri, "-m", "everywhere", "-D", &name]).map_err(|e| {
            if e.to_lowercase().contains("everywhere") || e.contains("Unable to") || e.contains("driver") {
                format!("{name} needs a driver Brasa doesn't include yet ({e}).")
            } else {
                e
            }
        })?;
        Ok(queue)
    })
    .await
}

/// Adds a printer by its address, named after the model it reports (else
/// the address).
pub async fn add_by_address(uri: String, address: String) -> Result<String, String> {
    let queue = add(uri, address.clone()).await?;
    blocking(move || {
        let options = run("lpoptions", &["-p", &queue]).unwrap_or_default();
        if let Some(model) = make_and_model(&options) {
            let _ = run_admin("lpadmin", &["-p", &queue, "-D", &model]);
            return Ok(model);
        }
        Ok(address)
    })
    .await
}

/// `printer-make-and-model='HP LaserJet M110w'` from `lpoptions -p`.
fn make_and_model(options: &str) -> Option<String> {
    let rest = options.split("printer-make-and-model=").nth(1)?;
    let model = if let Some(r) = rest.strip_prefix('\'') {
        r.split('\'').next()?.to_string()
    } else {
        // Unquoted: spaces inside are escaped with a backslash.
        let mut out = String::new();
        let mut chars = rest.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => out.extend(chars.next()),
                ' ' => break,
                c => out.push(c),
            }
        }
        out
    };
    // CUPS names its driverless driver after the model: "Model - IPP Everywhere".
    let model = model.trim().trim_end_matches(" - IPP Everywhere").trim_end_matches(", driverless").trim().to_string();
    (!model.is_empty() && model != "Unknown").then_some(model)
}

/// `lpstat -o`: "QUEUE-ID OWNER SIZE DATE...".
fn parse_owners(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(|l| {
        let mut w = l.split_whitespace();
        Some((w.next()?.to_string(), w.next()?.to_string()))
    }).collect()
}

/// The address someone typed ("192.168.1.20", "printer.local" or a full
/// ipp:// address) as a printer address.
pub fn address_uri(typed: &str) -> Option<String> {
    let t = typed.trim();
    if t.is_empty() || t.contains(char::is_whitespace) {
        return None;
    }
    if t.contains("://") {
        return Some(t.to_string());
    }
    Some(format!("ipp://{t}/ipp/print"))
}

pub async fn remove(queue: String) -> Result<(), String> {
    blocking(move || run_admin("lpadmin", &["-x", &queue]).map(|_| ())).await
}

/// Makes it this person's default (no admin rights needed).
pub async fn make_default(queue: String) -> Result<(), String> {
    blocking(move || run("lpoptions", &["-d", &queue]).map(|_| ())).await
}

/// Starts a stopped printer again.
pub async fn resume(queue: String) -> Result<(), String> {
    blocking(move || {
        run_admin("cupsenable", &[&queue])?;
        let _ = run_admin("cupsaccept", &[&queue]);
        Ok(())
    })
    .await
}

pub async fn cancel(id: String) -> Result<(), String> {
    blocking(move || run_admin("cancel", &[&id]).map(|_| ())).await
}

/// Prints Brasa's test page (`pkgs/brasa-test-page.nix`; `BRASA_CUPS_TESTPAGE`
/// points elsewhere).
pub async fn test_page(queue: String) -> Result<(), String> {
    blocking(move || {
        let page = std::env::var("BRASA_CUPS_TESTPAGE").unwrap_or_else(|_| "/run/current-system/sw/share/brasa/test-page.pdf".into());
        run("lp", &["-d", &queue, "-t", "Test page", &page]).map(|_| ())
    })
    .await
}

fn default_of(lpstat_d: &str) -> Option<String> {
    lpstat_d.lines().find_map(|l| l.strip_prefix("system default destination: ").map(|d| d.trim().to_string()))
}

/// `lpstat -l -p`: "printer NAME is idle.  enabled since ...", then indented
/// details, among them "Description: ..." and, when stopped, the reason.
fn parse_printers(text: &str, default: Option<&str>) -> Vec<Printer> {
    let mut list: Vec<Printer> = Vec::new();
    let mut reason_next = false;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("printer ") {
            reason_next = false;
            let Some((queue, rest)) = rest.split_once(' ') else { continue };
            let state = if rest.contains("disabled") || rest.starts_with("is stopped") {
                reason_next = true;
                State::Stopped(String::new())
            } else if rest.starts_with("now printing") {
                State::Printing
            } else {
                State::Idle
            };
            list.push(Printer { queue: queue.into(), name: queue.replace('_', " "), state, default: default == Some(queue) });
        } else if let Some(p) = list.last_mut() {
            let t = line.trim();
            if let Some(d) = t.strip_prefix("Description:") {
                if !d.trim().is_empty() {
                    p.name = d.trim().to_string();
                }
            } else if reason_next && !t.is_empty() && !t.contains(':') {
                // The first indented line after a stopped printer is why.
                if let State::Stopped(r) = &mut p.state {
                    if r.is_empty() {
                        *r = t.to_string();
                    }
                }
                reason_next = false;
            }
        }
    }
    list
}

/// `lpq -P QUEUE`: a header, then "RANK OWNER JOB FILE(S)... SIZE bytes".
fn parse_lpq(queue: &str, text: &str) -> Vec<Job> {
    text.lines()
        .skip_while(|l| !l.starts_with("Rank"))
        .skip(1)
        .filter_map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            if w.len() < 6 || w[w.len() - 1] != "bytes" {
                return None;
            }
            let bytes: u64 = w[w.len() - 2].parse().ok()?;
            Some(Job {
                id: format!("{queue}-{}", w[2]),
                queue: queue.into(),
                owner: w[1].into(),
                title: w[3..w.len() - 2].join(" "),
                size: readable_size(bytes),
            })
        })
        .collect()
}

fn readable_size(bytes: u64) -> String {
    match bytes {
        b if b >= 1_000_000 => format!("{:.1} MB", b as f64 / 1e6),
        b if b >= 1_000 => format!("{} KB", b / 1_000),
        b => format!("{b} bytes"),
    }
}

/// `lpinfo -l -v`: blocks of "Device: uri = ...", "class = ...",
/// "info = ...", "make-and-model = ...". Only devices with an address.
fn parse_lpinfo(text: &str) -> Vec<Found> {
    let mut found: Vec<Found> = Vec::new();
    let mut cur: Option<(String, String, String, String)> = None; // uri, class, info, model
    let flush = |c: Option<(String, String, String, String)>, found: &mut Vec<Found>| {
        if let Some((uri, class, info, model)) = c {
            if !uri.contains("://") {
                return;
            }
            let scheme = uri.split("://").next().unwrap_or("");
            // Raw sockets, LPD and plain USB need a driver; driverless
            // printers show up under ipp/ipps/dnssd.
            if !matches!(scheme, "ipp" | "ipps" | "dnssd") {
                return;
            }
            let model = if model == "Unknown" { String::new() } else { model };
            let name = if !info.is_empty() && info != "Unknown" { info } else if !model.is_empty() { model } else { uri.clone() };
            let kind = if class == "direct" { "USB" } else { "Network" };
            if !found.iter().any(|f| f.name == name) {
                found.push(Found { uri, name, kind: kind.into() });
            }
        }
    };
    for line in text.lines() {
        let t = line.trim();
        if let Some(uri) = t.strip_prefix("Device: uri = ") {
            flush(cur.take(), &mut found);
            cur = Some((uri.to_string(), String::new(), String::new(), String::new()));
        } else if let Some(c) = cur.as_mut() {
            if let Some(v) = t.strip_prefix("class = ") {
                c.1 = v.into();
            } else if let Some(v) = t.strip_prefix("info = ") {
                c.2 = v.into();
            } else if let Some(v) = t.strip_prefix("make-and-model = ") {
                c.3 = v.into();
            }
        }
    }
    flush(cur.take(), &mut found);
    found
}

/// A CUPS queue name from a printer's name: letters, digits, - and _.
pub fn queue_name(name: &str) -> String {
    let mut q: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '_' }).collect();
    while q.contains("__") {
        q = q.replace("__", "_");
    }
    let q = q.trim_matches('_').chars().take(100).collect::<String>();
    if q.is_empty() { "Printer".into() } else { q }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_printers() {
        let text = "printer Office is idle.  enabled since Thu 17 Dec 2026\n\tForm mounted:\n\tDescription: Office LaserJet\n\tAlerts: none\nprinter Lab_Ink disabled since Thu 17 Dec 2026 -\n\tPaused\n\tDescription:\n";
        let list = parse_printers(text, Some("Office"));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0], Printer { queue: "Office".into(), name: "Office LaserJet".into(), state: State::Idle, default: true });
        assert_eq!(list[1].name, "Lab Ink");
        assert_eq!(list[1].state, State::Stopped("Paused".into()));
        assert_eq!(default_of("system default destination: Office\n").as_deref(), Some("Office"));
        assert_eq!(default_of("no system default destination\n"), None);
    }

    #[test]
    fn reads_jobs() {
        let text = "Office is ready and printing\nRank    Owner   Job     File(s)                         Total Size\nactive  marz    12      Tax return 2026.pdf             204800 bytes\n1st     guest   13      notes                           512 bytes\n";
        let jobs = parse_lpq("Office", text);
        assert_eq!(jobs.len(), 2);
        assert_eq!(jobs[0].id, "Office-12");
        assert_eq!(jobs[0].title, "Tax return 2026.pdf");
        assert_eq!(jobs[0].size, "204 KB");
        assert_eq!(jobs[1].owner, "guest");
    }

    #[test]
    fn reads_found_printers() {
        let text = "Device: uri = socket\n        class = network\n        info = AppSocket/HP JetDirect\nDevice: uri = dnssd://Office%20LaserJet._ipp._tcp.local/?uuid=1\n        class = network\n        info = Office LaserJet\n        make-and-model = HP LaserJet M110w\nDevice: uri = usb://Canon/G3010?serial=1\n        class = direct\n        info = Unknown\n        make-and-model = Canon G3010 series\nDevice: uri = socket://10.0.0.9\n        class = network\n        info = Raw\n";
        let f = parse_lpinfo(text);
        assert_eq!(f.len(), 1);
        assert_eq!(f[0].name, "Office LaserJet");
        assert_eq!(f[0].kind, "Network");
    }

    #[test]
    fn reads_models_and_owners() {
        let o = "copies=1 device-uri=ipp://localhost:8631/ipp/print printer-make-and-model='Brasa Test Printer' printer-type=0";
        assert_eq!(make_and_model(o).as_deref(), Some("Brasa Test Printer"));
        assert_eq!(make_and_model("printer-make-and-model=Office\\ Jet copies=1").as_deref(), Some("Office Jet"));
        assert_eq!(make_and_model("copies=1"), None);
        assert_eq!(make_and_model("printer-make-and-model='Test Printer - IPP Everywhere'").as_deref(), Some("Test Printer"));
        let owners = parse_owners("Office-12 brasauser 15360 Thu 17 Dec 2026\n");
        assert_eq!(owners, vec![("Office-12".to_string(), "brasauser".to_string())]);
    }

    #[test]
    fn names_and_addresses() {
        assert_eq!(queue_name("HP LaserJet M110w (Office)"), "HP_LaserJet_M110w_Office");
        assert_eq!(queue_name("   "), "Printer");
        assert_eq!(address_uri("192.168.1.20").as_deref(), Some("ipp://192.168.1.20/ipp/print"));
        assert_eq!(address_uri("ipps://p.local/ipp/print").as_deref(), Some("ipps://p.local/ipp/print"));
        assert_eq!(address_uri("two words"), None);
    }
}
