//! Decrypting reads and encrypting writes.

use super::*;

/// Reads until `buffer` is full or the source ends.
async fn fill(reader: &mut ProviderReadStream, buffer: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buffer.len() {
        match reader.read(&mut buffer[filled..]).await? {
            0 => break,
            read => filled += read,
        }
    }
    Ok(filled)
}

/// Fails once the vault is locked, so what was opened before does not outlive the lock.
fn check_unlocked(vault: &Vault) -> io::Result<()> {
    if vault.locked.load(Ordering::Acquire) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the vault was locked",
        ));
    }
    Ok(())
}

/// The cleartext of the chunks of `reader`, which starts at chunk `number`.
pub(super) fn decrypting(
    reader: ProviderReadStream,
    header: content::Header,
    number: u64,
    skip: usize,
    vault: Arc<Vault>,
) -> ProviderReadStream {
    let state = (reader, header, number, skip, vault);
    let chunks = futures::stream::try_unfold(state, |state| async move {
        let (mut reader, header, number, skip, vault) = state;
        check_unlocked(&vault)?;
        let mut sealed = vec![0; SEALED_CHUNK_LEN];
        let read = fill(&mut reader, &mut sealed).await?;
        if read == 0 {
            return Ok(None);
        }
        let mut plain = content::decrypt_chunk(&header.key, number, &header.nonce, &sealed[..read])
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        plain.drain(..skip.min(plain.len()));
        *lock(&vault.used) = Instant::now();
        let next = (reader, header, number + 1, 0, vault);
        Ok::<_, io::Error>(Some((Cursor::new(plain), next)))
    });
    Box::pin(StreamReader::new(Box::pin(chunks)))
}

/// Encrypts what is written into chunks. The file is complete only after `shutdown`.
pub(super) struct Encrypting {
    inner: ProviderWriteStream,
    key: FileKey,
    header_nonce: [u8; 12],
    plain: Zeroizing<Vec<u8>>,
    /// Ciphertext not yet accepted by `inner`, from `sent`.
    sealed: Vec<u8>,
    sent: usize,
    chunk: u64,
    finished: bool,
    vault: Arc<Vault>,
}

impl Encrypting {
    pub(super) fn new(inner: ProviderWriteStream, vault: Arc<Vault>) -> Result<Self, VfsError> {
        let header_nonce = keys::random()?;
        let key = FileKey::from_bytes(keys::random()?);
        Ok(Self {
            inner,
            sealed: content::encrypt_header(&vault.keys, &header_nonce, &key).to_vec(),
            key,
            header_nonce,
            plain: Zeroizing::new(Vec::with_capacity(CHUNK_LEN)),
            sent: 0,
            chunk: 0,
            finished: false,
            vault,
        })
    }

    fn seal_chunk(&mut self) -> io::Result<()> {
        check_unlocked(&self.vault)?;
        let nonce = keys::random().map_err(io::Error::other)?;
        let sealed = content::encrypt_chunk(
            &self.key,
            &nonce,
            self.chunk,
            &self.header_nonce,
            &self.plain,
        );
        self.sealed.extend(sealed);
        self.plain.clear();
        self.chunk += 1;
        *lock(&self.vault.used) = Instant::now();
        Ok(())
    }

    fn poll_drain(&mut self, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.sent < self.sealed.len() {
            let written =
                ready!(Pin::new(&mut self.inner).poll_write(context, &self.sealed[self.sent..]))?;
            if written == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.sent += written;
        }
        self.sealed.clear();
        self.sent = 0;
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Encrypting {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        ready!(self.poll_drain(context))?;
        let take = buffer.len().min(CHUNK_LEN - self.plain.len());
        self.plain.extend_from_slice(&buffer[..take]);
        if self.plain.len() == CHUNK_LEN {
            self.seal_chunk()?;
        }
        Poll::Ready(Ok(take))
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        ready!(self.poll_drain(context))?;
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        if !self.finished {
            // An empty file still gets one (empty) chunk.
            if !self.plain.is_empty() || self.chunk == 0 {
                self.seal_chunk()?;
            }
            self.finished = true;
        }
        ready!(self.poll_drain(context))?;
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}
