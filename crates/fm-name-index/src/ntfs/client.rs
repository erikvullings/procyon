//! Asking the installed service.

use std::fs::OpenOptions;
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::Path;
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::thread;
use std::time::{Duration, Instant};

use fm_search_acceleration::{
    LocalPathReference, SearchAcceleration, SearchAccelerationCapabilities,
    SearchAccelerationError, SearchAccelerationPredicate, SearchAccelerationRequest,
    SearchAccelerationResult, SearchAccelerationScope,
};
use tokio_util::sync::CancellationToken;

use super::protocol::{self, Answer, Query};
use super::windows::{PIPE_NAME, owned_by_administrator, pipe_exists};

/// Read and write without the right to create further instances of the pipe.
const ACCESS: u32 = 0x0012_008b;
const ERROR_PIPE_BUSY: i32 = 231;
/// Lets the service act with our rights, to leave out what we may not list.
const SECURITY_IMPERSONATION: u32 = 0x0002_0000;
const PATIENCE: Duration = Duration::from_secs(30);

/// Searches through the name service when it is installed, and says `Unsupported` otherwise.
pub struct ServiceAccelerator(String);

impl Default for ServiceAccelerator {
    fn default() -> Self {
        Self::on(PIPE_NAME.to_owned())
    }
}

impl ServiceAccelerator {
    pub(super) fn on(pipe: String) -> Self {
        Self(pipe)
    }
}

fn ask(pipe: &str, query: &Query) -> io::Result<Answer> {
    let mut options = OpenOptions::new();
    options
        .read(true)
        .access_mode(ACCESS)
        .security_qos_flags(SECURITY_IMPERSONATION);
    let mut stream = options.open(pipe);
    // Between one client taking an instance and the next one existing.
    for _ in 0..20 {
        if !matches!(&stream, Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY)) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        stream = options.open(pipe);
    }
    let mut stream = stream?;
    if !owned_by_administrator(&stream) {
        return Err(io::Error::other("the pipe does not belong to the service"));
    }
    protocol::write(&mut stream, query)?;
    protocol::read(&mut stream, protocol::MAX_ANSWER)
}

impl SearchAcceleration for ServiceAccelerator {
    fn capabilities(&self) -> SearchAccelerationCapabilities {
        if !pipe_exists(&self.0) {
            return SearchAccelerationCapabilities::default();
        }
        SearchAccelerationCapabilities {
            supported_predicates: vec![
                SearchAccelerationPredicate::NameSubstring,
                SearchAccelerationPredicate::CaseSensitiveNameSubstring,
            ],
            supported_scopes: vec![SearchAccelerationScope::RecursiveDirectory],
        }
    }

    fn search(
        &self,
        request: &SearchAccelerationRequest,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchAccelerationResult>, SearchAccelerationError> {
        let unavailable =
            |error: io::Error| SearchAccelerationError::Unavailable(error.to_string());
        let root = std::fs::canonicalize(request.root.as_path()).map_err(unavailable)?;
        let folder = root
            .to_str()
            .map(|path| path.strip_prefix(r"\\?\").unwrap_or(path).to_owned())
            .ok_or(SearchAccelerationError::Unsupported)?;
        let query = Query {
            folder,
            name: request.name.clone(),
            case_sensitive: request.case_sensitive,
        };
        // On a thread of its own, so a service that hangs cannot hang a cancelled search.
        let (sender, answered) = channel();
        let pipe = self.0.clone();
        thread::spawn(move || {
            let _ = sender.send(ask(&pipe, &query));
        });
        let deadline = Instant::now() + PATIENCE;
        let answer = loop {
            match answered.recv_timeout(Duration::from_millis(100)) {
                Ok(answer) => break answer.map_err(unavailable)?,
                Err(RecvTimeoutError::Timeout) if cancellation.is_cancelled() => {
                    return Err(SearchAccelerationError::Cancelled);
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() < deadline => {}
                Err(_) => return Err(unavailable(io::ErrorKind::TimedOut.into())),
            }
        };
        answer
            .paths
            .ok_or(SearchAccelerationError::Unsupported)?
            .into_iter()
            .map(|path| {
                let path = LocalPathReference::new(Path::new(&path))?;
                Ok(SearchAccelerationResult {
                    is_listed_link: path.as_path().is_symlink(),
                    path,
                    is_alias: false,
                })
            })
            .collect()
    }
}
