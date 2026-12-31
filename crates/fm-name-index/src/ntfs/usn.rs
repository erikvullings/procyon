//! The change journal's records (`USN_RECORD_V2`). Only which files changed is taken from them;
//! what a file is called now is read from its file record.

use super::mft::{field, number};

const HEADER: usize = 60;

/// Splits what reading the journal returns: the position to ask from next, then the numbers of
/// the files its records are about. A record of another version, or one that does not fit, is an
/// error: changes would be missed.
pub(crate) fn changed(buffer: &[u8]) -> Result<(u64, Vec<u64>), &'static str> {
    let next = u64::from_le_bytes(field(buffer, 0)?);
    let mut records = buffer.get(8..).unwrap_or_default();
    let mut files = Vec::new();
    while !records.is_empty() {
        let length = u32::from_le_bytes(field(records, 0)?) as usize;
        if u16::from_le_bytes(field(records, 4)?) != 2 {
            return Err("unknown record version");
        }
        if length < HEADER || length > records.len() {
            return Err("record cut short");
        }
        files.push(number(u64::from_le_bytes(field(records, 8)?)));
        records = &records[length..];
    }
    Ok((next, files))
}
