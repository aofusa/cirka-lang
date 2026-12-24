//! The crash marker (docs/design/cirkalang/lsp.md §6).
//!
//! A panic in the front end ends the process (the profiles abort on a
//! panic). The client starts the server again and sends the same text,
//! which would end it again, until the client gives up. So before each
//! analysis the server writes the URI and a hash of the text to a marker
//! file, and removes it after. A server that finds a marker when it starts
//! does not analyze that text of that document again: it reports that the
//! analysis crashed, and analyzes the document again when its text changes.

use std::path::{Path, PathBuf};

/// The name of the marker file in the directory of the host.
pub const FILE: &str = "analysis-in-progress";

/// The 64-bit FNV-1a hash of `text`: the same in every process and
/// version of the server.
pub fn hash(text: &str) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in text.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// A document and its text, by hash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    pub uri: String,
    pub hash: u64,
}

impl Marker {
    pub fn new(uri: &str, text: &str) -> Marker {
        Marker {
            uri: uri.to_string(),
            hash: hash(text),
        }
    }

    fn path(dir: &Path) -> PathBuf {
        dir.join(FILE)
    }

    /// Records that the analysis of this text starts. A marker that cannot
    /// be written is no marker: the analysis goes on.
    pub fn write(&self, dir: &Path) {
        let _ = std::fs::create_dir_all(dir);
        let _ = std::fs::write(Self::path(dir), format!("{:016x}\n{}", self.hash, self.uri));
    }

    /// Records that the analysis ended.
    pub fn clear(dir: &Path) {
        let _ = std::fs::remove_file(Self::path(dir));
    }

    /// The marker that a server left when it stopped during an analysis,
    /// removed from `dir`.
    pub fn take(dir: &Path) -> Option<Marker> {
        let text = std::fs::read_to_string(Self::path(dir)).ok()?;
        Self::clear(dir);
        let (h, uri) = text.split_once('\n')?;
        Some(Marker {
            uri: uri.to_string(),
            hash: u64::from_str_radix(h, 16).ok()?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_is_read_back_once() {
        let dir = std::env::temp_dir().join(format!("cirka-lsp-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Marker::take(&dir), None);
        let m = Marker::new("file:///a/b.cirka", "text");
        m.write(&dir);
        assert_eq!(Marker::take(&dir), Some(m.clone()));
        assert_eq!(Marker::take(&dir), None);
        m.write(&dir);
        Marker::clear(&dir);
        assert_eq!(Marker::take(&dir), None);
        std::fs::write(dir.join(FILE), "not a marker").unwrap();
        assert_eq!(Marker::take(&dir), None);
        assert!(!dir.join(FILE).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_hash_is_fixed() {
        assert_eq!(hash(""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(hash("a"), 0xaf63_dc4c_8601_ec8c);
        assert_ne!(hash("ab"), hash("ba"));
    }
}
