//! The remote area of the application layer.

pub(crate) mod connection_facade;
pub mod discovery;
pub(crate) mod ftp;
pub(crate) mod lan_transfer;
pub mod network_browser;
pub(crate) mod network_service;
pub(crate) mod onedrive;
pub(crate) mod remote_terminal;
pub(crate) mod s3;
pub(crate) mod ssh;
pub(crate) mod ssh_config_import;
pub(crate) mod ssh_prompts;
pub(crate) mod webdav;
pub(crate) mod ws_discovery;
