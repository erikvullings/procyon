//! The saved form: a header, then one record per entry, parents before children.

use std::fs;
use std::io::{self, BufWriter, Read as _, Write as _};
use std::path::{Path, PathBuf};

use crate::{Entry, EntryIndex, IndexedKind, NameIndex, NameIndexError};

const MAGIC: &[u8; 8] = b"PCNAMES1";

impl NameIndex {
    /// Writes the index to `file`, replacing it in one step, readable by the owner only.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn save(&self, file: &Path) -> Result<(), NameIndexError> {
        let temporary = file.with_extension("tmp");
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut out = BufWriter::new(options.open(&temporary)?);
        out.write_all(MAGIC)?;
        write_text(&mut out, &self.root.to_string_lossy())?;
        // Removed entries are left out, so the positions of the rest are counted anew.
        let mut positions = vec![0_u32; self.entries.len()];
        let mut next = 1_u32;
        for (index, entry) in self.entries.iter().enumerate().skip(1) {
            if entry.removed {
                continue;
            }
            positions[index] = next;
            next += 1;
            out.write_all(&positions[entry.parent as usize].to_le_bytes())?;
            out.write_all(&[match entry.kind {
                IndexedKind::File => 0,
                IndexedKind::Directory => 1,
                IndexedKind::Link => 2,
            }])?;
            out.write_all(&entry.size.to_le_bytes())?;
            out.write_all(&entry.modified.to_le_bytes())?;
            write_text(&mut out, &entry.name)?;
        }
        out.into_inner().map_err(|error| error.into_error())?;
        fs::rename(&temporary, file)?;
        Ok(())
    }

    /// Reads an index saved by [`Self::save`].
    ///
    /// # Errors
    /// The file cannot be read, or is not a whole index.
    pub fn load(file: &Path) -> Result<Self, NameIndexError> {
        let mut bytes = Vec::new();
        fs::File::open(file)?.read_to_end(&mut bytes)?;
        let mut rest = Reader(&bytes);
        if rest.take::<8>()? != *MAGIC {
            return Err(NameIndexError::Damaged("not a name index"));
        }
        let mut index = Self::empty(PathBuf::from(rest.text()?));
        while !rest.0.is_empty() {
            let parent = EntryIndex::from_le_bytes(rest.take()?);
            let kind = match rest.take::<1>()?[0] {
                0 => IndexedKind::File,
                1 => IndexedKind::Directory,
                2 => IndexedKind::Link,
                _ => return Err(NameIndexError::Damaged("unknown entry kind")),
            };
            let size = u64::from_le_bytes(rest.take()?);
            let modified = i64::from_le_bytes(rest.take()?);
            let name = rest.text()?;
            let position = index.entries.len();
            if parent as usize >= position {
                return Err(NameIndexError::Damaged("an entry precedes its folder"));
            }
            index.entries.push(Entry {
                parent,
                name,
                kind,
                size,
                modified,
                removed: false,
            });
            index
                .children
                .entry(parent)
                .or_default()
                .push(position as EntryIndex);
        }
        Ok(index)
    }
}

fn write_text(out: &mut impl io::Write, text: &str) -> io::Result<()> {
    let length = u16::try_from(text.len())
        .map_err(|_| io::Error::other("a name is too long to be saved"))?;
    out.write_all(&length.to_le_bytes())?;
    out.write_all(text.as_bytes())
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> Result<[u8; N], NameIndexError> {
        let (head, tail) = self
            .0
            .split_first_chunk::<N>()
            .ok_or(NameIndexError::Damaged("cut short"))?;
        self.0 = tail;
        Ok(*head)
    }

    fn text(&mut self) -> Result<String, NameIndexError> {
        let length = usize::from(u16::from_le_bytes(self.take()?));
        if length > self.0.len() {
            return Err(NameIndexError::Damaged("cut short"));
        }
        let (head, tail) = self.0.split_at(length);
        self.0 = tail;
        String::from_utf8(head.to_vec()).map_err(|_| NameIndexError::Damaged("a name is not text"))
    }
}
