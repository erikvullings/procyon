//! The service's work: one tree per volume asked about, brought up to date from the journal
//! before each answer, and only what the asking account may list.

use std::collections::{HashMap, HashSet};
use std::io;
use std::path::{Component, Path, Prefix};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::mft::{self, Record};
use super::protocol::{self, Answer, Query};
use super::tree::VolumeTree;
use super::usn;
use super::windows::{PipeInstance, Volume};

const FSCTL_GET_NTFS_VOLUME_DATA: u32 = 0x0009_0064;
const FSCTL_GET_NTFS_FILE_RECORD: u32 = 0x0009_0068;
const FSCTL_READ_USN_JOURNAL: u32 = 0x0009_00bb;
const FSCTL_QUERY_USN_JOURNAL: u32 = 0x0009_00f4;
/// More matches than this are left to a walk.
const MAX_MATCHES: usize = 100_000;

/// A volume's names and how far into its journal they are. The volume is opened only while it is
/// read, so a drive can still be ejected.
struct Indexed {
    letter: char,
    journal: u64,
    next: u64,
    tree: VolumeTree,
}

fn words(values: &[u64]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

/// The eight bytes at `at` of what a call returned.
fn word(data: &[u8], at: usize) -> io::Result<u64> {
    mft::field(data, at)
        .map(u64::from_le_bytes)
        .map_err(io::Error::other)
}

/// The journal's id and the position after its last record.
fn journal(volume: &Volume) -> io::Result<(u64, u64)> {
    let mut data = [0; 80];
    let length = volume.control(FSCTL_QUERY_USN_JOURNAL, &[], &mut data)?;
    Ok((word(&data[..length], 0)?, word(&data[..length], 16)?))
}

/// How many records the file table has, and how large one is.
fn file_table(volume: &Volume) -> io::Result<(u64, usize)> {
    let mut data = [0; 128];
    let length = volume.control(FSCTL_GET_NTFS_VOLUME_DATA, &[], &mut data)?;
    let size = u32::from_le_bytes(mft::field(&data[..length], 48).map_err(io::Error::other)?);
    let records = word(&data[..length], 56)?
        .checked_div(u64::from(size))
        .ok_or_else(|| io::Error::other("file records of no size"))?;
    Ok((records, size as usize))
}

/// Reads file record `wanted`, or the nearest one in use before it.
fn read_record(
    volume: &Volume,
    buffer: &mut [u8],
    wanted: u64,
) -> io::Result<(u64, Option<Record>)> {
    let length = volume.control(FSCTL_GET_NTFS_FILE_RECORD, &words(&[wanted]), buffer)?;
    // NTFS_FILE_RECORD_OUTPUT_BUFFER: the file reference, the length, then the record.
    let number = mft::number(word(&buffer[..length], 0)?);
    let record = buffer
        .get(12..length)
        .ok_or_else(|| io::Error::other("short file record"))?;
    Ok((number, mft::record(record).map_err(io::Error::other)?))
}

impl Indexed {
    fn build(letter: char) -> io::Result<Self> {
        let volume = Volume::open(letter)?;
        // Asked first: whatever changes during the listing is read again from the journal.
        let (journal, next) = journal(&volume)?;
        let (records, size) = file_table(&volume)?;
        let mut buffer = vec![0; size + 16];
        let mut tree = VolumeTree::default();
        tree.list(records, |wanted| read_record(&volume, &mut buffer, wanted))?;
        Ok(Self {
            letter,
            journal,
            next,
            tree,
        })
    }

    /// Reads again what the journal says has changed by now. An error, such as a journal that was
    /// recreated or has dropped records not yet read, means the volume must be listed again.
    fn catch_up(&mut self) -> io::Result<()> {
        let volume = Volume::open(self.letter)?;
        let (id, end) = journal(&volume)?;
        if id != self.journal {
            return Err(io::Error::other("the journal was recreated"));
        }
        let mut buffer = vec![0; 1 << 16];
        let mut changed = HashSet::new();
        while self.next < end {
            // READ_USN_JOURNAL_DATA_V0: position, every reason and not only on close, no
            // timeout, no waiting, journal id.
            let request = words(&[self.next, u64::from(u32::MAX), 0, 0, self.journal]);
            let length = volume.control(FSCTL_READ_USN_JOURNAL, &request, &mut buffer)?;
            let (next, files) = usn::changed(&buffer[..length]).map_err(io::Error::other)?;
            changed.extend(files);
            if next == self.next {
                break;
            }
            self.next = next;
        }
        let (_, size) = file_table(&volume)?;
        let mut buffer = vec![0; size + 16];
        for file in changed {
            self.tree
                .refresh(file, |wanted| read_record(&volume, &mut buffer, wanted))?;
        }
        Ok(())
    }
}

#[derive(Default)]
struct Listed {
    /// Set once listed, so that asking never waits for that.
    ready: AtomicBool,
    indexed: Mutex<Option<Indexed>>,
}

type Slot = Arc<Listed>;

#[derive(Default)]
struct Volumes(Arc<Mutex<HashMap<char, Slot>>>);

impl Volumes {
    /// The matches, or `None` while the volume is being listed or when it cannot be answered for.
    fn search(&self, query: &Query) -> Option<Vec<String>> {
        let (letter, names) = split(&query.folder)?;
        let slot = self.slot(letter);
        if !slot.ready.load(Ordering::Acquire) {
            return None;
        }
        let mut indexed = slot.indexed.lock().unwrap_or_else(PoisonError::into_inner);
        let current = indexed.as_mut()?;
        if let Err(error) = current.catch_up() {
            eprintln!("{letter}: will be listed again: {error}");
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&letter);
            return None;
        }
        let found = current
            .tree
            .search(
                &names,
                &query.name,
                query.case_sensitive,
                MAX_MATCHES,
                &CancellationToken::new(),
            )
            .ok()?;
        Some(
            found
                .into_iter()
                .map(|path| format!(r"{letter}:\{}", path.join(r"\")))
                .collect(),
        )
    }

    /// The volume's slot, starting its listing when it has none.
    fn slot(&self, letter: char) -> Slot {
        let mut slots = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(slot) = slots.get(&letter) {
            return Arc::clone(slot);
        }
        let slot = Slot::default();
        slots.insert(letter, Arc::clone(&slot));
        let (building, all) = (Arc::clone(&slot), Arc::clone(&self.0));
        thread::spawn(move || match Indexed::build(letter) {
            Ok(built) => {
                *building
                    .indexed
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner) = Some(built);
                building.ready.store(true, Ordering::Release);
            }
            // Not NTFS, or without a change journal. Tried again at the next question.
            Err(error) => {
                eprintln!("{letter}: cannot be listed: {error}");
                all.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .remove(&letter);
            }
        });
        slot
    }
}

/// `C:\a\b` as the drive letter and the folder names.
fn split(folder: &str) -> Option<(char, Vec<&str>)> {
    let mut components = Path::new(folder).components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return None;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        return None;
    };
    // `C:name` is relative to a current folder, which the service does not share.
    if components.next() != Some(Component::RootDir) {
        return None;
    }
    let names = components
        .map(|component| match component {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some((char::from(letter).to_ascii_uppercase(), names))
}

/// Keeps the paths whose folder the current account may list, and nothing at all when it may not
/// list the folder asked about.
fn listable(folder: &str, paths: Vec<String>) -> Option<Vec<String>> {
    // Verbatim, or Windows would drop a trailing dot and check another folder.
    let list = |path: &str| std::fs::read_dir(format!(r"\\?\{path}"));
    list(folder).ok()?;
    let mut known: HashMap<String, bool> = HashMap::new();
    Some(
        paths
            .into_iter()
            .filter(|path| {
                Path::new(path)
                    .parent()
                    .and_then(Path::to_str)
                    .is_some_and(|parent| {
                        *known
                            .entry(parent.to_owned())
                            .or_insert_with(|| list(parent).is_ok())
                    })
            })
            .collect(),
    )
}

fn answer(volumes: &Volumes, mut pipe: PipeInstance) -> io::Result<()> {
    let query: Query = protocol::read(pipe.stream(), protocol::MAX_QUERY)?;
    let paths = match volumes.search(&query) {
        // The service may see every name; the asking account only what it could list itself.
        Some(paths) => pipe.as_client(|| listable(&query.folder, paths))?,
        None => None,
    };
    protocol::write(pipe.stream(), &Answer { paths })?;
    // Waits until the client has read it, so closing does not throw it away.
    pipe.stream().sync_all()
}

/// Whether `text` looks like a security identifier, and so is safe to put into a descriptor.
pub fn is_sid(text: &str) -> bool {
    text.strip_prefix("S-1-").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .chars()
                .all(|character| character.is_ascii_digit() || character == '-')
    })
}

/// Answers on `pipe` until the process ends. Only the account `user_sid`, the system and
/// elevated administrators can open it.
///
/// # Errors
/// `user_sid` is not an identifier, or the pipe could not be created: most likely the name is
/// taken.
pub fn serve(pipe: &str, user_sid: &str) -> io::Result<()> {
    if !is_sid(user_sid) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a security identifier",
        ));
    }
    // The user may read and write (0x12008b) but not create further instances of the pipe.
    let security = format!("D:P(A;;GA;;;SY)(A;;GA;;;BA)(A;;0x12008b;;;{user_sid})");
    let volumes = Arc::new(Volumes::default());
    let mut instance = PipeInstance::create(pipe, &security, true)?;
    loop {
        let connected = instance.connect();
        // The next one before this client is served, so the name never goes unanswered.
        let next = PipeInstance::create(pipe, &security, false);
        if connected.is_ok() {
            let volumes = Arc::clone(&volumes);
            let current = instance;
            thread::spawn(move || {
                // A client that went away needs nothing from us.
                let _ = answer(&volumes, current);
            });
        } else {
            drop(instance);
        }
        instance = match next {
            Ok(next) => next,
            // Every instance is taken: wait for one.
            Err(_) => loop {
                thread::sleep(Duration::from_millis(50));
                if let Ok(next) = PipeInstance::create(pipe, &security, false) {
                    break next;
                }
            },
        };
    }
}
