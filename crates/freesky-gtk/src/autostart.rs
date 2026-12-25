//! "Start at login", as the freedesktop.org autostart folder understands it.

use std::{fs, io, path::Path};

use freesky_api::platform::APP_ID;

/// `folder` is normally `~/.config/autostart`.
pub fn set(folder: &Path, program: &Path, on: bool) -> io::Result<()> {
    let file = folder.join(format!("{APP_ID}.desktop"));
    if !on {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    // Inside quotes the specification reserves these four, and % everywhere.
    let mut path = String::new();
    for c in program.to_string_lossy().chars() {
        match c {
            '"' | '`' | '$' | '\\' => path.extend(['\\', '\\', c]),
            '%' => path.push_str("%%"),
            c => path.push(c),
        }
    }
    let entry = format!("[Desktop Entry]\nType=Application\nName=FreeSky\nExec=\"{path}\" --background\n");
    if fs::read_to_string(&file).is_ok_and(|current| current == entry) {
        return Ok(());
    }
    fs::create_dir_all(folder)?;
    fs::write(file, entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_appears_and_goes() {
        let folder = std::env::temp_dir().join(format!("freesky-autostart-{}", std::process::id()));
        let file = folder.join("io.github.freesky.FreeSky.desktop");
        set(&folder, Path::new("/opt/my apps/100%/freesky"), true).unwrap();
        let entry = fs::read_to_string(&file).unwrap();
        assert!(entry.contains("Exec=\"/opt/my apps/100%%/freesky\" --background\n"), "{entry}");
        set(&folder, Path::new("/usr/bin/freesky"), false).unwrap();
        assert!(!file.exists());
        set(&folder, Path::new("/usr/bin/freesky"), false).unwrap();
        fs::remove_dir(folder).unwrap();
    }
}
