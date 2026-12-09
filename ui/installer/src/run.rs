//! Runs an install plan step by step and reports progress.
//!
//! It only ever touches disks on the Brasa installer ISO (which carries the
//! MARKER file). Anywhere else, such as a development machine or the desktop
//! test VM, it runs in practice mode: every step is shown, nothing is executed.

use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use iced::futures::channel::mpsc;
use iced::futures::Stream;

use crate::plan::Plan;

pub const MARKER: &str = "/etc/brasa-installer";

pub fn on_installer_iso() -> bool {
    std::path::Path::new(MARKER).exists()
}

#[derive(Clone, Debug)]
pub enum Event {
    Step(usize, String),
    Log(String),
    Done,
    Failed(String),
}

/// Where the full install log is kept, for troubleshooting.
pub const LOG_FILE: &str = "/tmp/brasa-install.log";

pub fn run(plan: Plan, practice: bool) -> impl Stream<Item = Event> {
    let (ui, rx) = mpsc::unbounded::<Event>();
    // Every event also goes to the log file and to stderr (the system journal).
    let (tx, events) = std::sync::mpsc::channel::<Event>();
    thread::spawn(move || {
        let mut file = std::fs::OpenOptions::new().create(true).append(true).open(LOG_FILE).ok();
        for event in events {
            let line = match &event {
                Event::Step(i, label) => format!("== step {}: {label}", i + 1),
                Event::Log(l) => l.clone(),
                Event::Done => "== done".into(),
                Event::Failed(e) => format!("== failed: {e}"),
            };
            eprintln!("brasa-installer: {line}");
            if let Some(f) = file.as_mut() {
                let _ = writeln!(f, "{line}");
            }
            let _ = ui.unbounded_send(event);
        }
    });
    thread::spawn(move || {
        for (i, step) in plan.steps.iter().enumerate() {
            let _ = tx.send(Event::Step(i, step.label.clone()));
            let _ = tx.send(Event::Log(format!("$ {}", step.command_line())));
            if practice {
                thread::sleep(Duration::from_millis(350));
                continue;
            }
            let mut child = match Command::new(&step.program)
                .args(&step.args)
                .stdin(if step.stdin.is_some() { Stdio::piped() } else { Stdio::null() })
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    let _ = tx.send(Event::Failed(format!("{}: couldn't start {}: {e}", step.label, step.program)));
                    return;
                }
            };
            if let (Some(input), Some(mut pipe)) = (&step.stdin, child.stdin.take()) {
                let _ = pipe.write_all(input.as_bytes());
            }
            // Stream output lines into the log as they come.
            let mut readers = Vec::new();
            for out in [child.stdout.take().map(|o| Box::new(o) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|e| Box::new(e) as Box<dyn std::io::Read + Send>)].into_iter().flatten() {
                let tx = tx.clone();
                readers.push(thread::spawn(move || {
                    for line in BufReader::new(out).lines().map_while(Result::ok) {
                        let _ = tx.send(Event::Log(line));
                    }
                }));
            }
            let status = child.wait();
            for r in readers {
                let _ = r.join();
            }
            match status {
                Ok(s) if s.success() => {}
                Ok(s) => {
                    // The kernel often says why (filesystems, disks), so add its last words.
                    if let Ok(out) = Command::new("dmesg").output() {
                        let text = String::from_utf8_lossy(&out.stdout);
                        let lines: Vec<&str> = text.lines().collect();
                        let _ = tx.send(Event::Log("--- last kernel messages ---".into()));
                        for l in &lines[lines.len().saturating_sub(12)..] {
                            let _ = tx.send(Event::Log(l.to_string()));
                        }
                    }
                    let _ = tx.send(Event::Failed(format!("{} failed ({s}). Nothing after this step was done; see the log.", step.label)));
                    return;
                }
                Err(e) => {
                    let _ = tx.send(Event::Failed(format!("{}: {e}", step.label)));
                    return;
                }
            }
        }
        let _ = tx.send(Event::Done);
    });
    rx
}
