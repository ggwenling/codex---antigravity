//! Head/tail checkpoint digest.
//!
//! Section 6.3 of the architecture draft typed this as INTEGER. A digest of up to
//! 1KB from the head and 1KB from the tail of the scanned prefix does not fit in a
//! 64-bit integer. The column is TEXT and stores lowercase SHA-256 hex (64 chars).
//! `person` used `DefaultHasher` squeezed into i64; that value is process-unstable
//! and is not reused.

use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    path::Path,
};

pub fn head_tail_anchor(file: &mut File, position: u64) -> io::Result<String> {
    let mut bytes = [0u8; 1024];
    let length = usize::try_from(position.min(1024)).expect("1024 fits in usize");
    let mut hasher = Sha256::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut bytes[..length])?;
    hasher.update(&bytes[..length]);
    file.seek(SeekFrom::Start(
        position - u64::try_from(length).expect("length fits"),
    ))?;
    file.read_exact(&mut bytes[..length])?;
    hasher.update(&bytes[..length]);
    Ok(to_hex(&hasher.finalize()))
}

fn to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push(HEX[usize::from(byte >> 4)] as char);
        out.push(HEX[usize::from(byte & 0x0f)] as char);
    }
    out
}

/// Open a log for reading while the writer may still be appending.
///
/// On Windows, `File::open` requests `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE`,
/// so this does not take an exclusive lock. Callers that see a trailing partial JSON line
/// must rewind `byte_offset` to the last complete line.
pub fn open_shared_read(path: &Path) -> io::Result<File> {
    File::open(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn anchor_is_64_hex_chars_and_changes_when_the_tail_changes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("session.jsonl");
        let mut file = File::create(&path).unwrap();
        file.write_all(b"abcdefghijklmnopqrstuvwxyz\n").unwrap();
        file.sync_all().unwrap();
        let mut read = File::open(&path).unwrap();
        let first = head_tail_anchor(&mut read, 27).unwrap();
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|ch| ch.is_ascii_hexdigit()));
        drop(read);
        let mut file = std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap();
        file.write_all(b"more\n").unwrap();
        let mut read = File::open(&path).unwrap();
        let second = head_tail_anchor(&mut read, 32).unwrap();
        assert_ne!(first, second);
        let again = head_tail_anchor(&mut read, 32).unwrap();
        assert_eq!(second, again);
    }
}
