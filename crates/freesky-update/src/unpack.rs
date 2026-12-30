//! Takes an archive apart. It is signed by then, and still only plain files and folders get out of it.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Component, Path, PathBuf},
};

use flate2::read::GzDecoder;
use tar::{Archive, EntryType};

/// Many times what a version takes, so that a small file cannot fill the disk.
const MOST_BYTES: u64 = 2 << 30;

fn refused(what: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, what)
}

/// Everything lies in one folder, which stays outside, so that unpacking it by hand makes no mess.
fn inside(path: &Path) -> io::Result<PathBuf> {
    let mut parts = path.components();
    let all_plain = path.components().all(|part| matches!(part, Component::Normal(_)));
    match parts.next() {
        Some(_) if all_plain => Ok(parts.as_path().to_path_buf()),
        _ => Err(refused("a file wants to lie outside of the folder")),
    }
}

/// `into` must not exist yet. If this fails, what is in it is worth nothing.
pub(crate) fn unpack(archive: &Path, into: &Path) -> io::Result<()> {
    fs::create_dir_all(into)?;
    // One byte more, to notice that there is one.
    let mut archive = Archive::new(GzDecoder::new(File::open(archive)?).take(MOST_BYTES + 1));
    let mut bytes = 0;
    for entry in archive.entries()? {
        let mut entry = entry?;
        let place = into.join(inside(&entry.path()?)?);
        bytes += entry.size();
        if bytes > MOST_BYTES {
            return Err(refused("it is far too large"));
        }
        match entry.header().entry_type() {
            EntryType::Directory => fs::create_dir_all(place)?,
            EntryType::Regular => {
                if let Some(folder) = place.parent() {
                    fs::create_dir_all(folder)?;
                }
                let mode = if entry.header().mode()? & 0o100 == 0 { 0o644 } else { 0o755 };
                // Nothing may be there twice.
                let mut file = File::options().write(true).create_new(true).mode(mode).open(place)?;
                if io::copy(&mut entry, &mut file)? != entry.size() {
                    return Err(refused("it ends in the middle of a file"));
                }
            }
            _ => return Err(refused("there is something other than files and folders in it")),
        }
    }
    // The end says whether everything has arrived as it was packed.
    io::copy(&mut archive.into_inner(), &mut io::sink())?;
    let program = fs::metadata(into.join("bin/freesky")).map_err(|_| refused("the program is missing"))?;
    if !program.is_file() || program.permissions().mode() & 0o100 == 0 {
        return Err(refused("the program cannot be started"));
    }
    // It gets its name after this. A computer that loses its power must not find empty files behind it.
    Ok(rustix::fs::syncfs(File::open(into)?)?)
}

#[cfg(test)]
pub(crate) mod tests {
    use flate2::{Compression, write::GzEncoder};
    use tar::{Builder, Header};

    use super::*;

    pub struct Entry<'a> {
        pub path: &'a str,
        pub kind: EntryType,
        pub mode: u32,
        pub content: &'a [u8],
    }

    pub fn file<'a>(path: &'a str, mode: u32, content: &'a [u8]) -> Entry<'a> {
        Entry { path, kind: EntryType::Regular, mode, content }
    }

    /// Also what no honest program would write.
    pub fn archive(entries: &[Entry]) -> Vec<u8> {
        let mut builder = Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
        for entry in entries {
            let mut header = Header::new_ustar();
            header.as_mut_bytes()[..entry.path.len()].copy_from_slice(entry.path.as_bytes());
            header.set_entry_type(entry.kind);
            header.set_mode(entry.mode);
            if matches!(entry.kind, EntryType::Symlink | EntryType::Link) {
                header.set_link_name("/etc/passwd").unwrap();
            }
            header.set_size(entry.content.len() as u64);
            header.set_cksum();
            builder.append(&header, entry.content).unwrap();
        }
        builder.into_inner().unwrap().finish().unwrap()
    }

    fn unpacked(content: &[u8]) -> (tempfile::TempDir, io::Result<()>) {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.tar.gz"), content).unwrap();
        let result = unpack(&dir.path().join("a.tar.gz"), &dir.path().join("in/new"));
        (dir, result)
    }

    const PROGRAM: Entry =
        Entry { path: "freesky/bin/freesky", kind: EntryType::Regular, mode: 0o755, content: b"run" };

    #[test]
    fn files_and_folders_come_out_and_only_programs_can_be_run() {
        let folder = Entry { path: "freesky/share/", kind: EntryType::Directory, mode: 0o777, content: b"" };
        let odd = file("freesky/share/notes", 0o4666, b"hello");
        let (dir, result) = unpacked(&archive(&[folder, PROGRAM, odd]));
        result.unwrap();
        let mode =
            |path: &str| fs::metadata(dir.path().join("in/new").join(path)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(fs::read(dir.path().join("in/new/share/notes")).unwrap(), b"hello");
        assert_eq!((mode("bin/freesky") & 0o700, mode("share/notes") & 0o7700), (0o700, 0o600));
    }

    #[test]
    fn nothing_gets_out_of_the_folder_and_nothing_odd_gets_in() {
        for path in ["freesky/../../evil", "/freesky/evil", "../evil", "freesky/share/../../../evil", "./freesky/evil"]
        {
            let (dir, result) = unpacked(&archive(&[PROGRAM, file(path, 0o644, b"evil")]));
            assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidData, "{path}");
            assert!(!dir.path().join("evil").exists() && !dir.path().join("in/evil").exists());
        }
        for kind in [
            EntryType::Symlink,
            EntryType::Link,
            EntryType::Fifo,
            EntryType::Char,
            EntryType::Block,
            EntryType::Continuous,
        ] {
            let odd = Entry { path: "freesky/lib/odd", kind, mode: 0o644, content: b"" };
            let (dir, result) = unpacked(&archive(&[PROGRAM, odd]));
            assert_eq!(result.unwrap_err().kind(), ErrorKind::InvalidData, "{kind:?}");
            assert!(fs::symlink_metadata(dir.path().join("in/new/lib/odd")).is_err());
        }
        let twice = unpacked(&archive(&[PROGRAM, PROGRAM])).1;
        assert_eq!(twice.unwrap_err().kind(), ErrorKind::AlreadyExists);
    }

    #[test]
    fn half_an_archive_is_none() {
        let whole = archive(&[PROGRAM, file("freesky/share/notes", 0o644, &[7; 100_000])]);
        for end in [0, 10, whole.len() / 2, whole.len() - 9] {
            assert!(unpacked(&whole[..end]).1.is_err(), "{end} of {}", whole.len());
        }
        assert!(unpacked(b"<html>Welcome</html>").1.is_err());
        assert!(unpacked(&archive(&[file("freesky/share/notes", 0o644, b"")])).1.is_err(), "no program");
        assert!(unpacked(&archive(&[file("freesky/bin/freesky", 0o644, b"")])).1.is_err(), "cannot be started");
    }
}
