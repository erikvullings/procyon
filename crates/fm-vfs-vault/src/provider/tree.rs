//! Finding, making and removing the ciphertext nodes of an unlocked vault.

use super::*;

impl Vault {
    pub(super) fn check_cancelled(cancellation: &CancellationToken) -> Result<(), VfsError> {
        if cancellation.is_cancelled() {
            return Err(VfsError::Cancelled);
        }
        Ok(())
    }

    /// The ciphertext folder holding the content of the directory `id`.
    pub(super) fn content_folder(&self, id: &str) -> Result<Location, VfsError> {
        let (first, second) = names::directory_path(&self.keys, id);
        child(&child(&child(&self.root, "d")?, &first)?, &second)
    }

    pub(super) fn place_in(&self, directory_id: &str, name: &str) -> Result<Place, VfsError> {
        let encrypted = names::encrypt(&self.keys, directory_id, name);
        let folder = self.content_folder(directory_id)?;
        let long = (encrypted.len() > self.threshold).then(|| encrypted.clone());
        let stored = long.as_deref().map_or(encrypted, names::shortened);
        Ok(Place {
            node: child(&folder, &stored)?,
            long,
        })
    }

    pub(super) async fn read_directory_id(
        &self,
        node: &Location,
        cancellation: &CancellationToken,
    ) -> Result<String, VfsError> {
        let bytes = read_small(&*self.files, &child(node, DIRECTORY_ID)?, cancellation).await?;
        String::from_utf8(bytes).map_err(|_| VaultError::Damaged("directory id").into())
    }

    /// The id of the directory reached through `names`.
    pub(super) async fn directory_id(
        &self,
        names: &[String],
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<String, VfsError> {
        let mut id = String::new();
        for name in names {
            Self::check_cancelled(cancellation)?;
            let place = self.place_in(&id, name)?;
            id = match self.read_directory_id(&place.node, cancellation).await {
                Ok(id) => id,
                Err(VfsError::NotFound { .. } | VfsError::NotADirectory { .. }) => {
                    return Err(
                        match probe(&*self.files, &place.node, cancellation).await? {
                            Some(_) => VfsError::NotADirectory {
                                location: location.uri.clone(),
                            },
                            None => not_found(location),
                        },
                    );
                }
                Err(error) => return Err(error),
            };
        }
        Ok(id)
    }

    /// Where `location` is, or would be; the root has no place.
    pub(super) async fn place(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Place, VfsError> {
        let mut names = segments(location)?;
        let name = names.pop().ok_or_else(|| invalid(location))?;
        let parent = self.directory_id(&names, location, cancellation).await?;
        self.place_in(&parent, &name)
    }

    /// What is stored at a place.
    pub(super) async fn node(
        &self,
        place: &Place,
        cancellation: &CancellationToken,
    ) -> Result<Option<Node>, VfsError> {
        match probe(&*self.files, &place.node, cancellation).await? {
            Some(found) => self.classify(found, &place.node, cancellation).await,
            None => Ok(None),
        }
    }

    pub(super) async fn classify(
        &self,
        found: EntrySummary,
        node: &Location,
        cancellation: &CancellationToken,
    ) -> Result<Option<Node>, VfsError> {
        if found.kind == EntryKind::File {
            return Ok(Some(Node {
                kind: NodeKind::File,
                stored: found,
            }));
        }
        if probe(&*self.files, &child(node, DIRECTORY_ID)?, cancellation)
            .await?
            .is_some()
        {
            return Ok(Some(Node {
                kind: NodeKind::Directory,
                stored: found,
            }));
        }
        for (name, kind) in [(CONTENTS, NodeKind::File), (SYMLINK, NodeKind::Symlink)] {
            if let Some(stored) = probe(&*self.files, &child(node, name)?, cancellation).await? {
                return Ok(Some(Node { kind, stored }));
            }
        }
        Ok(None)
    }

    pub(super) async fn existing(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(Place, Node), VfsError> {
        let place = self.place(location, cancellation).await?;
        let node = self
            .node(&place, cancellation)
            .await?
            .ok_or_else(|| not_found(location))?;
        Ok((place, node))
    }

    /// The underlying file holding the content of a file at `place`.
    pub(super) fn content_of(place: &Place) -> Result<Location, VfsError> {
        match place.long {
            Some(_) => child(&place.node, CONTENTS),
            None => Ok(place.node.clone()),
        }
    }

    /// Makes the folder of a shortened name, with the name it stands for.
    pub(super) async fn prepare_long(
        &self,
        place: &Place,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        let Some(full) = &place.long else {
            return Ok(());
        };
        if probe(&*self.files, &place.node, cancellation)
            .await?
            .is_none()
        {
            let (folder, name) = split(&place.node)?;
            self.files
                .create_directory(&folder, &name, cancellation.clone())
                .await?;
        }
        write_new(
            &*self.files,
            &child(&place.node, LONG_NAME)?,
            full.as_bytes(),
            true,
            cancellation,
        )
        .await
    }

    /// Removes the folder of a shortened name once its content has left it.
    pub(super) async fn drop_long(
        &self,
        place: &Place,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        if place.long.is_some() {
            self.remove_stored(&place.node, cancellation).await?;
        }
        Ok(())
    }

    pub(super) async fn remove_stored(
        &self,
        location: &Location,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        let options = RemoveOptions {
            recursive: true,
            use_trash: false,
        };
        self.files
            .remove(&reference(location.clone()), options, cancellation.clone())
            .await
    }

    pub(super) fn summary(location: Location, name: String, node: &Node) -> EntrySummary {
        let kind = match node.kind {
            NodeKind::File => EntryKind::File,
            NodeKind::Directory => EntryKind::Directory,
            NodeKind::Symlink => EntryKind::Symlink,
        };
        let extension = (kind == EntryKind::File)
            .then(|| name.rsplit_once('.'))
            .flatten()
            .filter(|(stem, _)| !stem.is_empty())
            .map(|(_, extension)| extension.to_owned());
        EntrySummary {
            id: EntryId::new(),
            hidden: name.starts_with('.'),
            location,
            name,
            kind,
            size: (kind == EntryKind::File)
                .then(|| node.stored.size.and_then(content::cleartext_size))
                .flatten(),
            modified_at: node.stored.modified_at,
            created_at: node.stored.created_at,
            read_only: node.stored.read_only,
            extension,
            mime_type: None,
            icon_key: None,
            metadata_revision: 0,
            git_status: None,
            availability: None,
            cloud_provider: None,
        }
    }

    /// Creates the folder chain `names` below `parent`, reusing what exists.
    pub(super) async fn ensure_folders(
        &self,
        parent: &Location,
        names: &[&str],
        cancellation: &CancellationToken,
    ) -> Result<Location, VfsError> {
        let mut at = parent.clone();
        for name in names {
            let next = child(&at, name)?;
            if probe(&*self.files, &next, cancellation).await?.is_none() {
                match self
                    .files
                    .create_directory(&at, name, cancellation.clone())
                    .await
                {
                    Ok(_) | Err(VfsError::AlreadyExists { .. }) => {}
                    Err(error) => return Err(error),
                }
            }
            at = next;
        }
        Ok(at)
    }

    pub(super) async fn create_content_folder(
        &self,
        id: &str,
        cancellation: &CancellationToken,
    ) -> Result<Location, VfsError> {
        let (first, second) = names::directory_path(&self.keys, id);
        self.ensure_folders(&self.root, &["d", &first, &second], cancellation)
            .await
    }

    /// Removes the content folders of the directory `id` and of every directory below it.
    pub(super) async fn remove_contents(
        &self,
        id: String,
        cancellation: &CancellationToken,
    ) -> Result<(), VfsError> {
        let mut pending = vec![id];
        while let Some(id) = pending.pop() {
            Self::check_cancelled(cancellation)?;
            let folder = self.content_folder(&id)?;
            let children = match list_all(&*self.files, &folder, cancellation).await {
                Ok(children) => children,
                Err(VfsError::NotFound { .. }) => continue,
                Err(error) => return Err(error),
            };
            for entry in children {
                if entry.kind == EntryKind::Directory {
                    match self.read_directory_id(&entry.location, cancellation).await {
                        // The root's content is never removed through a child that names it.
                        Ok(below) if !below.is_empty() => pending.push(below),
                        Ok(_) | Err(VfsError::NotFound { .. }) => {}
                        Err(error) => return Err(error),
                    }
                }
            }
            self.remove_stored(&folder, cancellation).await?;
        }
        Ok(())
    }
}

/// An underlying location as its parent and name.
pub(super) fn split(location: &Location) -> Result<(Location, String), VfsError> {
    let parent = location
        .parent()
        .ok()
        .flatten()
        .ok_or_else(|| invalid(location))?;
    let name = location.name().map_err(|_| invalid(location))?;
    Ok((parent, name))
}
