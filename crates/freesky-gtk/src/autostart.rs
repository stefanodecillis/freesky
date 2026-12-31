//! "Start at login", as the freedesktop.org autostart folder understands it.

use std::{fs, io, path::Path};

use freesky_api::platform::APP_ID;

use crate::updates::quoted;

/// `folder` is normally `~/.config/autostart`.
pub fn set(folder: &Path, program: &Path, on: bool) -> io::Result<()> {
    let file = folder.join(format!("{APP_ID}.desktop"));
    if !on {
        return match fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        };
    }
    let program = quoted(program);
    let entry = format!("[Desktop Entry]\nType=Application\nName=FreeSky\nExec={program} --background\n");
    if fs::read_to_string(&file).is_ok_and(|current| current == entry) {
        return Ok(());
    }
    fs::create_dir_all(folder)?;
    fs::write(file, entry)
}

#[cfg(test)]
mod tests {
    use std::{os::unix::fs::PermissionsExt, process::Command, time::Duration};

    use super::*;

    #[test]
    fn the_entry_appears_and_goes() {
        let folder = std::env::temp_dir().join(format!("freesky-autostart-{}", std::process::id()));
        let file = folder.join("dev.freesky.FreeSky.desktop");
        set(&folder, Path::new("/opt/my apps/freesky"), true).unwrap();
        let entry = fs::read_to_string(&file).unwrap();
        assert!(entry.contains("Exec=\"/opt/my apps/freesky\" --background\n"), "{entry}");
        set(&folder, Path::new("/usr/bin/freesky"), false).unwrap();
        assert!(!file.exists());
        set(&folder, Path::new("/usr/bin/freesky"), false).unwrap();
        fs::remove_dir(folder).unwrap();
    }

    /// The text alone does not tell whether a desktop understands it.
    #[test]
    fn the_entry_starts_freesky_from_any_folder() {
        let root = std::env::temp_dir().join(format!("freesky-autostart-from-{}", std::process::id()));
        for name in ["my apps", "100%", "a=b", "100% a=b", "ada's $a `b` c\\d \"100%\" a=b", "two\nlines"] {
            let folder = root.join(name);
            let (program, started) = (folder.join("freesky"), folder.join("started"));
            fs::create_dir_all(&folder).unwrap();
            fs::write(&program, "#!/bin/sh\necho \"$@\" >\"$0.new\" && mv \"$0.new\" \"${0%/*}/started\"\n").unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            set(&folder, &program, true).unwrap();
            let entry = folder.join("dev.freesky.FreeSky.desktop");
            let launched = Command::new("gio").arg("launch").arg(&entry).output().unwrap();
            for _ in 0..100 {
                if started.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            let arguments = fs::read_to_string(&started).unwrap_or_else(|_| format!("not started: {launched:?}"));
            assert_eq!(arguments, "--background\n", "{name}");
        }
        fs::remove_dir_all(root).unwrap();
    }
}
