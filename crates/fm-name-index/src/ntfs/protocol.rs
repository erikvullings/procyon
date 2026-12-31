//! What goes over the pipe: a length in four bytes, then that much JSON.

use std::io::{self, Read, Write};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

pub(crate) const MAX_QUERY: usize = 64 * 1024;
pub(crate) const MAX_ANSWER: usize = 64 * 1024 * 1024;

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Query {
    /// A canonical folder, `C:\...`.
    pub(crate) folder: String,
    pub(crate) name: String,
    pub(crate) case_sensitive: bool,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Answer {
    /// `None` when the service cannot answer for the folder in full.
    pub(crate) paths: Option<Vec<String>>,
}

pub(crate) fn write(to: &mut impl Write, message: &impl Serialize) -> io::Result<()> {
    let body = serde_json::to_vec(message)?;
    let length = u32::try_from(body.len()).map_err(io::Error::other)?;
    to.write_all(&length.to_le_bytes())?;
    to.write_all(&body)?;
    to.flush()
}

pub(crate) fn read<T: DeserializeOwned>(from: &mut impl Read, limit: usize) -> io::Result<T> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let length = u32::from_le_bytes(length) as usize;
    if length > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "message too long",
        ));
    }
    let mut body = vec![0; length];
    from.read_exact(&mut body)?;
    Ok(serde_json::from_slice(&body)?)
}
