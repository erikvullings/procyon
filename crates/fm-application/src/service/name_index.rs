//! Procyon's own file name index (task 0564).

use fm_name_index::{EXCLUDED_NAMES, FolderState, NameIndexSettings, NameIndexes};
use fm_transport_dto::{
    ConfigureNameIndexDto, NameIndexDto, NameIndexFolderDto, NameIndexStateDto,
};

use super::*;
use crate::agent::agent_host::path_from_location;

impl FileManagerService {
    /// The chosen folders and how far each index is.
    pub fn name_index(&self) -> NameIndexDto {
        name_index_dto(&self.name_indexes)
    }

    /// Chooses what to index; indexes no longer wanted are deleted.
    ///
    /// # Errors
    /// A location is not a readable local folder, or the choice cannot be saved.
    pub async fn configure_name_index(
        &self,
        request: ConfigureNameIndexDto,
    ) -> Result<NameIndexDto, ApplicationError> {
        let folders = request
            .folders
            .iter()
            .map(|location| {
                path_from_location(&location.uri).ok_or_else(|| {
                    ApplicationError::InvalidRequest("only local folders can be indexed".into())
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let settings = NameIndexSettings {
            folders,
            excluded: request.excluded,
        };
        let indexes = self.name_indexes.clone();
        // Stopping a folder waits for its thread.
        tokio::task::spawn_blocking(move || {
            indexes
                .configure(settings)
                .map(|()| name_index_dto(&indexes))
        })
        .await
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))?
        .map_err(|error| ApplicationError::InvalidRequest(error.to_string()))
    }
}

fn name_index_dto(indexes: &NameIndexes) -> NameIndexDto {
    NameIndexDto {
        folders: indexes
            .status()
            .into_iter()
            .filter_map(|folder| {
                let (state, problem) = match folder.state {
                    FolderState::Building => (NameIndexStateDto::Building, None),
                    FolderState::Ready => (NameIndexStateDto::Ready, None),
                    FolderState::Failed(problem) => (NameIndexStateDto::Failed, Some(problem)),
                };
                Some(NameIndexFolderDto {
                    location: Location::from_native_path(&folder.root).ok()?.into(),
                    state,
                    problem,
                    entries: u64::try_from(folder.entries).unwrap_or(u64::MAX),
                    bytes: folder.bytes,
                })
            })
            .collect(),
        excluded: indexes.settings().excluded,
        always_excluded: EXCLUDED_NAMES.map(str::to_owned).to_vec(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::service::service_tests::{location_dto_for, service};

    #[tokio::test]
    async fn a_chosen_folder_is_reported_until_it_is_turned_off() {
        let (dir, service) = service();
        let folder = dir.path().join("indexed");
        std::fs::create_dir(&folder).expect("folder");
        assert!(service.name_index().folders.is_empty());

        let chosen = service
            .configure_name_index(ConfigureNameIndexDto {
                folders: vec![location_dto_for(&folder)],
                excluded: vec!["skipped".to_owned()],
            })
            .await
            .expect("configure");
        assert_eq!(chosen.folders.len(), 1);
        assert_eq!(chosen.excluded, ["skipped"]);

        let off = service
            .configure_name_index(ConfigureNameIndexDto::default())
            .await
            .expect("off");
        assert!(off.folders.is_empty());
    }
}
