//! About: which Brasa this is and what it runs on.

use iced::widget::{column, row};
use iced::{Alignment, Element};
use kindling::metrics::text as type_scale;
use kindling::{space, styled, Look};

use crate::ui;

#[derive(Default)]
pub struct Page {
    about: services::system::About,
    storage: String,
    kernel: String,
}

/// "1 TB, 820 GB free" for the disk holding `/`.
fn storage() -> String {
    let Ok(path) = std::ffi::CString::new("/") else { return String::new() };
    let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a valid path and a zeroed struct for the kernel to fill.
    if unsafe { libc::statvfs(path.as_ptr(), &mut s) } != 0 {
        return String::new();
    }
    let block = s.f_frsize as u64;
    format!("{}, {} free", size(s.f_blocks as u64 * block), size(s.f_bavail as u64 * block))
}

/// Bytes in decimal units, as disks are sold.
fn size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 1000.0 {
        format!("{:.1} TB", gb / 1000.0)
    } else {
        format!("{gb:.0} GB")
    }
}

impl Page {
    pub fn load() -> Page {
        Page {
            about: services::system::about(),
            storage: storage(),
            kernel: std::fs::read_to_string("/proc/sys/kernel/osrelease").map(|s| format!("Linux {}", s.trim())).unwrap_or_default(),
        }
    }

    pub fn view<M: 'static>(&self, look: Look) -> Element<'_, M> {
        let p = look.theme.palette();
        let a = &self.about;
        let heading = row![
            kindling::mark(72.0),
            column![styled(a.name.as_str(), type_scale::TITLE_1), styled(a.version.as_str(), type_scale::BODY).color(p.text.secondary)].spacing(space::XS),
        ]
        .spacing(space::LG)
        .align_y(Alignment::Center);
        column![
            ui::title("About"),
            ui::card(look, heading),
            ui::card(look, ui::facts(look, vec![
                ("Computer name", a.computer.clone()),
                ("Processor", a.processor.clone()),
                ("Memory", a.memory.clone()),
                ("Storage", self.storage.clone()),
                ("System", self.kernel.clone()),
            ])),
        ]
        .spacing(space::LG)
        .into()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sizes_read_like_a_label() {
        assert_eq!(super::size(512_110_190_592), "512 GB");
        assert_eq!(super::size(2_000_398_934_016), "2.0 TB");
    }
}
