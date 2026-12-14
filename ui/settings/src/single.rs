//! One Settings window: starting `brasa-settings sound` while Settings is
//! open hands "sound" to the open window, which switches to that page, and
//! exits. (The bar also brings the open window to the front.)
//!
//! The open window listens on `$XDG_RUNTIME_DIR/brasa-settings.sock`.

use std::io::Write;
use std::path::PathBuf;

use futures::stream::{BoxStream, StreamExt};

fn socket() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("brasa-settings.sock")
}

/// Hand a page to the open window. False when no window is open.
pub fn hand_over(page: &str) -> bool {
    std::os::unix::net::UnixStream::connect(socket()).and_then(|mut s| s.write_all(page.as_bytes())).is_ok()
}

/// Pages asked for by later starts, as they come.
pub fn requests() -> BoxStream<'static, String> {
    let path = socket();
    // Left over from a window that didn't close cleanly.
    let _ = std::fs::remove_file(&path);
    let listener = match tokio::net::UnixListener::bind(&path) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("brasa-settings: can't listen for other starts: {e}");
            return futures::stream::pending().boxed();
        }
    };
    futures::stream::unfold(listener, |listener| async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { continue };
            let mut page = String::new();
            if tokio::io::AsyncReadExt::read_to_string(&mut stream, &mut page).await.is_ok() && page.len() < 64 {
                return Some((page.trim().to_string(), listener));
            }
        }
    })
    .boxed()
}
