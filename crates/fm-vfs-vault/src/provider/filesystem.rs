//! The provider trait over an unlocked vault.

use super::tree::split;
use super::*;

#[async_trait]
impl FileSystemProvider for VaultProvider {
    fn id(&self) -> ProviderId {
        ProviderId::new(SCHEME)
    }

    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities::LIST
            | ProviderCapabilities::READ
            | ProviderCapabilities::WRITE
            | ProviderCapabilities::CREATE_DIRECTORY
            | ProviderCapabilities::RENAME
            | ProviderCapabilities::MOVE
            | ProviderCapabilities::DELETE
            | ProviderCapabilities::RANDOM_ACCESS
    }

    fn transfer_capabilities(&self, location: &Location) -> Result<TransferCapabilities, VfsError> {
        Ok(TransferCapabilities::from_provider_capabilities(
            TransferEndpoint::new(format!("{SCHEME}:{}", id_of(location)?)),
            self.capabilities(),
        ))
    }

    async fn list(
        &self,
        location: &Location,
        _options: ListOptions,
        cancellation: CancellationToken,
    ) -> Result<DirectoryPage, VfsError> {
        let vault = self.vault(location)?;
        let id = vault
            .directory_id(&segments(location)?, location, &cancellation)
            .await?;
        let folder = vault.content_folder(&id)?;
        let mut entries = Vec::new();
        for stored in list_all(&*vault.files, &folder, &cancellation).await? {
            Vault::check_cancelled(&cancellation)?;
            let node_location = stored.location.clone();
            let encrypted = if stored.name.ends_with(LONG_SUFFIX) {
                let long = read_small(
                    &*vault.files,
                    &child(&node_location, LONG_NAME)?,
                    &cancellation,
                )
                .await;
                match long {
                    Ok(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    Err(VfsError::NotFound { .. }) => continue,
                    Err(error) => return Err(error),
                }
            } else {
                stored.name.clone()
            };
            // Bookkeeping files and sync conflict copies have no name in this vault.
            let Ok(name) = names::decrypt(&vault.keys, &id, &encrypted) else {
                continue;
            };
            let Ok(entry_location) = location.join(&name) else {
                continue;
            };
            let Some(node) = vault
                .classify(stored, &node_location, &cancellation)
                .await?
            else {
                continue;
            };
            entries.push(Vault::summary(entry_location, name, &node));
        }
        entries.sort_by(|left, right| left.name.cmp(&right.name));
        Ok(DirectoryPage {
            total_known_entries: Some(entries.len() as u64),
            entries,
            has_more: false,
            continuation_token: None,
        })
    }

    async fn inspect(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntrySummary, VfsError> {
        let vault = self.vault(&entry.location)?;
        let (_, node) = vault.existing(&entry.location, &cancellation).await?;
        let name = entry
            .location
            .name()
            .map_err(|_| invalid(&entry.location))?;
        let mut summary = Vault::summary(entry.location.clone(), name, &node);
        summary.id = entry.id;
        Ok(summary)
    }

    async fn metadata(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<EntryMetadata, VfsError> {
        let vault = self.vault(&entry.location)?;
        vault.existing(&entry.location, &cancellation).await?;
        Ok(EntryMetadata {
            entry_id: entry.id,
            permissions: None,
            ownership: None,
            extended_attributes: Default::default(),
            checksums: Default::default(),
            image_dimensions: None,
            media: None,
            archive: None,
            plugin_fields: Default::default(),
        })
    }

    async fn file_size(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<u64, VfsError> {
        let summary = self.inspect(entry, cancellation).await?;
        if summary.kind != EntryKind::File {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        summary
            .size
            .ok_or_else(|| VaultError::Damaged("file length").into())
    }

    async fn create_directory(
        &self,
        location: &Location,
        name: &str,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let created = location
            .join(name)
            .map_err(|_| VfsError::InvalidNameCharacters)?;
        let vault = self.vault(&created)?;
        let place = vault.place(&created, &cancellation).await?;
        if probe(&*vault.files, &place.node, &cancellation)
            .await?
            .is_some()
        {
            return Err(exists_error(&created));
        }
        let id = uuid::Uuid::new_v4().to_string();
        // Content folder first: a node is never left pointing at nothing.
        let folder = vault.create_content_folder(&id, &cancellation).await?;
        self.write_content(
            &vault,
            &child(&folder, "dirid.c9r")?,
            id.as_bytes(),
            &cancellation,
        )
        .await?;
        if place.long.is_some() {
            vault.prepare_long(&place, &cancellation).await?;
        } else {
            let (parent, node_name) = split(&place.node)?;
            vault
                .files
                .create_directory(&parent, &node_name, cancellation.clone())
                .await?;
        }
        write_new(
            &*vault.files,
            &child(&place.node, DIRECTORY_ID)?,
            id.as_bytes(),
            false,
            &cancellation,
        )
        .await?;
        Ok(reference(created))
    }

    async fn rename(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.rename_node(source, destination, false, cancellation)
            .await
    }

    async fn rename_exclusive(
        &self,
        source: &EntryRef,
        destination: &Location,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        self.rename_node(source, destination, false, cancellation)
            .await
    }

    async fn commit_copy(
        &self,
        source: &EntryRef,
        temporary: &Location,
        destination: &Location,
        options: CopyCommitOptions,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let _ = source;
        self.rename_node(
            &reference(temporary.clone()),
            destination,
            options.overwrite,
            cancellation,
        )
        .await
    }

    async fn discard_copy(
        &self,
        temporary: &Location,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        let options = RemoveOptions {
            recursive: true,
            use_trash: false,
        };
        match self
            .remove(&reference(temporary.clone()), options, cancellation)
            .await
        {
            Err(VfsError::NotFound { .. }) => Ok(()),
            result => result,
        }
    }

    async fn remove(
        &self,
        entry: &EntryRef,
        options: RemoveOptions,
        cancellation: CancellationToken,
    ) -> Result<(), VfsError> {
        if options.use_trash {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::TRASH,
            });
        }
        let vault = self.vault(&entry.location)?;
        let (place, node) = vault.existing(&entry.location, &cancellation).await?;
        if node.kind == NodeKind::Directory {
            let id = vault.read_directory_id(&place.node, &cancellation).await?;
            if id.is_empty() {
                return Err(VaultError::Damaged("directory id").into());
            }
            if !options.recursive
                && !self
                    .list(
                        &entry.location,
                        ListOptions::default(),
                        cancellation.clone(),
                    )
                    .await?
                    .entries
                    .is_empty()
            {
                return Err(VfsError::Io {
                    message: "the folder is not empty".to_owned(),
                });
            }
            vault.remove_contents(id, &cancellation).await?;
        }
        vault.remove_stored(&place.node, &cancellation).await
    }

    async fn open_read(
        &self,
        entry: &EntryRef,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        self.read_range(entry, 0, None, cancellation).await
    }

    async fn read_range(
        &self,
        entry: &EntryRef,
        offset: u64,
        length: Option<u64>,
        cancellation: CancellationToken,
    ) -> Result<ProviderReadStream, VfsError> {
        let vault = self.vault(&entry.location)?;
        let (place, node) = vault.existing(&entry.location, &cancellation).await?;
        if node.kind != NodeKind::File {
            return Err(VfsError::IsADirectory {
                location: entry.location.uri.clone(),
            });
        }
        let stored = reference(Vault::content_of(&place)?);
        let size = node.stored.size.unwrap_or_default();
        let first = offset / CHUNK_LEN as u64;
        let start = HEADER_LEN as u64 + first * SEALED_CHUNK_LEN as u64;

        let mut reader = vault.files.open_read(&stored, cancellation.clone()).await?;
        let mut header = [0; HEADER_LEN];
        reader
            .read_exact(&mut header)
            .await
            .map_err(|_| VaultError::Damaged("file header"))?;
        let header = content::decrypt_header(&vault.keys, &header)?;
        if first > 0 {
            let past = start >= size;
            let ranged = vault
                .files
                .capabilities_for(&stored.location)?
                .contains(ProviderCapabilities::RANDOM_ACCESS);
            if past {
                reader = Box::pin(tokio::io::empty());
            } else if ranged {
                reader = vault
                    .files
                    .read_range(&stored, start, None, cancellation)
                    .await?;
            } else {
                let skip = start - HEADER_LEN as u64;
                tokio::io::copy(&mut (&mut reader).take(skip), &mut tokio::io::sink())
                    .await
                    .map_err(io_error)?;
            }
        }
        let plain = decrypting(
            reader,
            header,
            first,
            (offset % CHUNK_LEN as u64) as usize,
            vault,
        );
        Ok(match length {
            Some(length) => Box::pin(plain.take(length)),
            None => plain,
        })
    }

    async fn open_write(
        &self,
        destination: &Location,
        options: WriteOptions,
        cancellation: CancellationToken,
    ) -> Result<ProviderWriteStream, VfsError> {
        let vault = self.vault(destination)?;
        let place = vault.place(destination, &cancellation).await?;
        match vault.node(&place, &cancellation).await? {
            Some(node) if node.kind != NodeKind::File => return Err(exists_error(destination)),
            Some(_) if !options.overwrite => return Err(exists_error(destination)),
            _ => {}
        }
        vault.prepare_long(&place, &cancellation).await?;
        let inner = vault
            .files
            .open_write(&Vault::content_of(&place)?, options, cancellation)
            .await?;
        Ok(Box::pin(Encrypting::new(inner, vault)?))
    }

    async fn available_space(
        &self,
        location: &Location,
        cancellation: CancellationToken,
    ) -> Result<Option<u64>, VfsError> {
        let vault = self.vault(location)?;
        vault.files.available_space(&vault.root, cancellation).await
    }

    async fn same_filesystem(
        &self,
        source: &EntryRef,
        destination: &Location,
        _cancellation: CancellationToken,
    ) -> Result<bool, VfsError> {
        Ok(id_of(&source.location)? == id_of(destination)?)
    }

    async fn watch(
        &self,
        _location: &Location,
        _cancellation: CancellationToken,
    ) -> Result<fm_vfs::ProviderChangeStream, VfsError> {
        Err(VfsError::UnsupportedCapability {
            capability: ProviderCapabilities::WATCH,
        })
    }
}

impl VaultProvider {
    async fn rename_node(
        &self,
        source: &EntryRef,
        destination: &Location,
        overwrite: bool,
        cancellation: CancellationToken,
    ) -> Result<EntryRef, VfsError> {
        let vault = self.vault(&source.location)?;
        if id_of(&source.location)? != id_of(destination)? {
            return Err(VfsError::UnsupportedCapability {
                capability: ProviderCapabilities::MOVE,
            });
        }
        let (from, node) = vault.existing(&source.location, &cancellation).await?;
        let to = vault.place(destination, &cancellation).await?;
        let moved = EntryRef {
            id: source.id,
            location: destination.clone(),
        };
        if from.node == to.node {
            return Ok(moved);
        }
        // Ciphertext folders are not nested, so nothing below would stop a folder from moving
        // into itself and becoming unreachable.
        let inside = format!("{}/", source.location.uri.trim_end_matches('/'));
        if destination.uri.starts_with(&inside) {
            return Err(VfsError::PathTraversalName);
        }
        let occupant = vault.node(&to, &cancellation).await?;
        if let Some(occupant) = &occupant {
            let replaceable =
                overwrite && occupant.kind == NodeKind::File && node.kind == NodeKind::File;
            if !replaceable {
                return Err(exists_error(destination));
            }
        }
        if node.kind == NodeKind::File {
            vault.prepare_long(&to, &cancellation).await?;
            let old = Vault::content_of(&from)?;
            let new = Vault::content_of(&to)?;
            if overwrite {
                let options = CopyCommitOptions {
                    overwrite: true,
                    preserve_metadata: false,
                };
                vault
                    .files
                    .commit_copy(
                        &reference(old.clone()),
                        &old,
                        &new,
                        options,
                        cancellation.clone(),
                    )
                    .await?;
            } else {
                vault
                    .files
                    .rename(&reference(old), &new, cancellation.clone())
                    .await?;
            }
            vault.drop_long(&from, &cancellation).await?;
        } else {
            // A directory or link moves as its node folder; its content stays where its id puts it.
            vault
                .files
                .rename(
                    &reference(from.node.clone()),
                    &to.node,
                    cancellation.clone(),
                )
                .await?;
            let name_file = child(&to.node, LONG_NAME)?;
            match &to.long {
                Some(full) => {
                    write_new(
                        &*vault.files,
                        &name_file,
                        full.as_bytes(),
                        true,
                        &cancellation,
                    )
                    .await?;
                }
                None if from.long.is_some() => {
                    vault.remove_stored(&name_file, &cancellation).await?;
                }
                None => {}
            }
        }
        Ok(moved)
    }

    async fn write_content(
        &self,
        vault: &Arc<Vault>,
        at: &Location,
        content: &[u8],
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        let inner = vault
            .files
            .open_write(at, WriteOptions::default(), cancellation.clone())
            .await?;
        let mut writer = Encrypting::new(inner, vault.clone())?;
        writer.write_all(content).await.map_err(io_error)?;
        writer.shutdown().await.map_err(io_error)
    }
}
