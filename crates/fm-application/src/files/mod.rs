//! The files area of the application layer.

#[cfg(test)]
pub(crate) mod appendable_test_provider;
pub(crate) mod archive_passwords;
#[cfg(test)]
pub(crate) mod cloud_placeholder_test_provider;
pub(crate) mod directory;
pub(crate) mod disk_usage;
pub(crate) mod disk_usage_cleanup;
pub(crate) mod disk_usage_coordinator;
pub(crate) mod disk_usage_remote;
pub(crate) mod disk_usage_saved;
pub mod download_tree;
pub(crate) mod editorconfig;
pub(crate) mod file_diff;
pub(crate) mod file_editor;
pub(crate) mod file_tags;
pub(crate) mod file_templates;
pub(crate) mod folder_filing;
pub(crate) mod folder_size;
pub(crate) mod folder_views;
pub(crate) mod git_files;
pub(crate) mod git_repository;
pub(crate) mod git_sync;
pub(crate) mod hydration;
pub(crate) mod job_registry;
pub(crate) mod link_doctor;
pub(crate) mod link_extract;
pub(crate) mod link_operation;
pub(crate) mod metadata_tokens;
pub(crate) mod music_duplicates;
pub(crate) mod new_file;
pub(crate) mod os_file_clipboard;
pub(crate) mod path_expansion;
pub(crate) mod previous_versions;
pub(crate) mod search_comparison_coordinator;
pub(crate) mod share_link;
pub(crate) mod similar_files;
pub(crate) mod snapshot_format;
pub(crate) mod snapshots;
pub(crate) mod split_combine;
pub(crate) mod split_manifest;
pub(crate) mod tree_walk;
pub(crate) mod watched_folders;
