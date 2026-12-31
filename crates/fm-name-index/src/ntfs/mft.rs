//! Records of the master file table, as `FSCTL_GET_NTFS_FILE_RECORD` returns them: the only
//! place that holds every name of a file, hard links included.

/// The record of a volume's root folder.
pub(crate) const ROOT: u64 = 5;

const IN_USE: u16 = 1;
const DIRECTORY: u16 = 2;
const ATTRIBUTE_LIST: u32 = 0x20;
const FILE_NAME: u32 = 0x30;
const END: u32 = 0xFFFF_FFFF;
/// The namespace of a short 8.3 alias, which is not a name of its own.
const SHORT_NAME: u8 = 2;

/// A file reference without its sequence number.
pub(crate) fn number(reference: u64) -> u64 {
    reference & 0xFFFF_FFFF_FFFF
}

/// One name a file goes by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) parent: u64,
    pub(crate) name: Box<str>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Record {
    /// Set when this record only continues the one of another file.
    pub(crate) base: Option<u64>,
    pub(crate) directory: bool,
    pub(crate) links: Vec<Link>,
    /// The other records that hold parts of this file.
    pub(crate) extensions: Vec<u64>,
    /// The list of those records is itself stored elsewhere, so they are not known here.
    pub(crate) partial: bool,
}

/// What a record says, or `None` when it is not in use.
pub(crate) fn record(bytes: &[u8]) -> Result<Option<Record>, &'static str> {
    if bytes.get(..4) != Some(b"FILE") {
        return Err("not a file record");
    }
    let flags = u16::from_le_bytes(field(bytes, 22)?);
    if flags & IN_USE == 0 {
        return Ok(None);
    }
    let base = number(u64::from_le_bytes(field(bytes, 32)?));
    let mut record = Record {
        base: (base != 0).then_some(base),
        directory: flags & DIRECTORY != 0,
        ..Record::default()
    };
    let mut at = usize::from(u16::from_le_bytes(field(bytes, 20)?));
    loop {
        let kind = u32::from_le_bytes(field(bytes, at)?);
        if kind == END {
            return Ok(Some(record));
        }
        let length = u32::from_le_bytes(field(bytes, at + 4)?) as usize;
        let attribute = bytes
            .get(at..at.saturating_add(length))
            .filter(|attribute| attribute.len() >= 24)
            .ok_or("attribute cut short")?;
        let resident = attribute[8] == 0;
        match kind {
            FILE_NAME => record.links.extend(link(value(attribute)?)?),
            ATTRIBUTE_LIST if resident => {
                record.extensions = extensions(value(attribute)?)?;
            }
            ATTRIBUTE_LIST => record.partial = true,
            _ => {}
        }
        at += length;
    }
}

/// The contents of a resident attribute.
fn value(attribute: &[u8]) -> Result<&[u8], &'static str> {
    let length = u32::from_le_bytes(field(attribute, 16)?) as usize;
    let offset = usize::from(u16::from_le_bytes(field(attribute, 20)?));
    attribute
        .get(offset..offset.saturating_add(length))
        .ok_or("value outside its attribute")
}

fn link(value: &[u8]) -> Result<Option<Link>, &'static str> {
    let [length, namespace] = field(value, 64)?;
    if namespace == SHORT_NAME {
        return Ok(None);
    }
    let name = value
        .get(66..66 + usize::from(length) * 2)
        .ok_or("name cut short")?;
    let units: Vec<u16> = name
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    Ok(Some(Link {
        parent: number(u64::from_le_bytes(field(value, 0)?)),
        name: String::from_utf16_lossy(&units).into(),
    }))
}

fn extensions(mut list: &[u8]) -> Result<Vec<u64>, &'static str> {
    let mut records = Vec::new();
    while !list.is_empty() {
        let length = usize::from(u16::from_le_bytes(field(list, 4)?));
        let file = number(u64::from_le_bytes(field(list, 16)?));
        if length < 24 || length > list.len() {
            return Err("list entry cut short");
        }
        if !records.contains(&file) {
            records.push(file);
        }
        list = &list[length..];
    }
    Ok(records)
}

pub(crate) fn field<const N: usize>(bytes: &[u8], at: usize) -> Result<[u8; N], &'static str> {
    bytes
        .get(at..at.saturating_add(N))
        .and_then(|field| field.try_into().ok())
        .ok_or("record cut short")
}
