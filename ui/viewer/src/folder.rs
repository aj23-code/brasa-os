//! The pictures in a folder, to step through.

use std::path::{Path, PathBuf};

/// File endings the viewer opens (what the image crate decodes).
const ENDINGS: [&str; 15] = ["jpg", "jpeg", "png", "webp", "gif", "bmp", "tif", "tiff", "ico", "tga", "qoi", "pnm", "pbm", "pgm", "ppm"];

/// The same as media types, for the file chooser and the app entry.
pub const MIME_TYPES: [&str; 10] =
    ["image/jpeg", "image/png", "image/webp", "image/gif", "image/bmp", "image/tiff", "image/x-icon", "image/x-tga", "image/qoi", "image/x-portable-anymap"];

pub fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| ENDINGS.contains(&e.to_ascii_lowercase().as_str()))
}

/// The pictures in `path`'s folder, sorted by name as people read it
/// (letters ignoring case, numbers by value: 2 before 10).
pub fn pictures_beside(path: &Path) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else { return Vec::new() };
    let dir = if dir.as_os_str().is_empty() { Path::new(".") } else { dir };
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut files: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.is_file() && is_picture(p)).collect();
    files.sort_by_cached_key(|p| natural_key(&p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default()));
    // Keep the given spelling of the opened one's path, so it is found in the list.
    if let Some(name) = path.file_name() {
        if let Some(f) = files.iter_mut().find(|f| f.file_name() == Some(name)) {
            *f = path.to_path_buf();
        }
    }
    files
}

/// Runs of digits compare by value, the rest by text.
fn natural_key(name: &str) -> Vec<(String, u64)> {
    let mut key = Vec::new();
    let mut chars = name.chars().peekable();
    while chars.peek().is_some() {
        let mut word = String::new();
        while let Some(&c) = chars.peek().filter(|c| !c.is_ascii_digit()) {
            word.push(c);
            chars.next();
        }
        let mut number = String::new();
        while let Some(&c) = chars.peek().filter(|c| c.is_ascii_digit()) {
            number.push(c);
            chars.next();
        }
        key.push((word, number.parse().unwrap_or(0)));
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_pictures() {
        assert!(is_picture(Path::new("a/B.JPG")));
        assert!(is_picture(Path::new("x.webp")));
        assert!(!is_picture(Path::new("notes.txt")));
        assert!(!is_picture(Path::new("noending")));
    }

    #[test]
    fn lists_the_folder_in_reading_order() {
        let dir = std::env::temp_dir().join(format!("brasa-viewer-folder-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["img10.png", "img2.png", "Beach.jpg", "notes.txt", "apple.webp"] {
            std::fs::write(dir.join(name), b"").unwrap();
        }
        let names: Vec<String> = pictures_beside(&dir.join("img2.png")).iter().map(|p| p.file_name().unwrap().to_string_lossy().into_owned()).collect();
        assert_eq!(names, ["apple.webp", "Beach.jpg", "img2.png", "img10.png"]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
