use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::ClientError;
#[cfg(unix)]
use crate::Endpoint;
use crate::connector::*;

#[cfg(unix)]
use std::os::unix::ffi::OsStrExt as _;

#[test]
pub(crate) fn developer_ocr_launch_uses_only_the_host_resolver() {
    let directory = tempfile::tempdir().expect("directory");
    let executable = directory.path().join("ocrmypdf");
    std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");
    let selected = Arc::new(std::sync::Mutex::new(None::<PathBuf>));
    let current = Arc::clone(&selected);
    let resolver: DeveloperOcrExecutableResolver =
        Arc::new(move || current.lock().expect("selection").clone());

    let mut disabled = std::process::Command::new("worker");
    configure_developer_ocr(&mut disabled, &resolver);
    assert!(disabled.get_args().next().is_none());
    assert!(disabled.get_envs().any(|(key, value)| {
        key == fm_semantic_docling::OCRMYPDF_ENABLED_ENV && value.is_none()
    }));

    *selected.lock().expect("selection") = Some(executable.clone());
    let mut enabled = std::process::Command::new("worker");
    configure_developer_ocr(&mut enabled, &resolver);
    assert_eq!(
        enabled.get_args().collect::<Vec<_>>(),
        vec![
            std::ffi::OsStr::new("--ocrmypdf-executable"),
            executable.as_os_str()
        ]
    );

    *selected.lock().expect("selection") = Some(directory.path().join("missing"));
    let mut stale = std::process::Command::new("worker");
    configure_developer_ocr(&mut stale, &resolver);
    assert!(stale.get_args().next().is_none());
}

#[test]
pub(crate) fn ocr_retention_directory_is_set_only_for_an_absolute_existing_directory() {
    let directory = tempfile::tempdir().expect("directory");
    let variable = std::ffi::OsStr::new(fm_semantic_docling::OCRMYPDF_RETAIN_DIR_ENV);

    let mut enabled = std::process::Command::new("worker");
    configure_ocr_retention(&mut enabled, Some(directory.path().to_owned()));
    assert!(
        enabled
            .get_envs()
            .any(|(key, value)| key == variable && value == Some(directory.path().as_os_str()))
    );

    for rejected in [
        None,
        Some(PathBuf::from("relative")),
        Some(directory.path().join("missing")),
    ] {
        let mut command = std::process::Command::new("worker");
        configure_ocr_retention(&mut command, rejected);
        assert!(
            command
                .get_envs()
                .any(|(key, value)| key == variable && value.is_none()),
            "an inherited value must be removed"
        );
    }
}

#[cfg(unix)]
#[test]
pub(crate) fn long_runtime_directories_use_a_short_per_user_socket_path() {
    let runtime = Path::new("/Users/qualification-user/qualification-profiles")
        .join("procyon-semantic-alpha/Library/Application Support/procyon/semantic/worker-runtime");

    let Endpoint::Unix(path) = Endpoint::for_runtime_directory(&runtime);

    assert!(path.as_os_str().as_bytes().len() <= 96);
    assert!(path.starts_with("/tmp"));
    assert_eq!(path.file_name().unwrap(), "worker.sock");
    assert_eq!(
        Endpoint::for_runtime_directory(&runtime),
        Endpoint::for_runtime_directory(&runtime)
    );
}

#[test]
pub(crate) fn managed_launch_passes_a_discovered_ocrmypdf_executable_as_a_fixed_argument() {
    let directory = tempfile::tempdir().expect("directory");
    let data = directory.path().join("data");
    let model = directory.path().join("model-pack");
    let executable = directory.path().join("ocrmypdf");
    std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");

    let launch = ManagedWorkerLaunch::new(
        directory.path().join("worker"),
        data.clone(),
        directory.path().join("native"),
        model.clone(),
    )
    .with_ocrmypdf_executable(Some(executable.clone()));
    assert_eq!(
        launch.ocrmypdf_executable.as_deref(),
        Some(executable.as_path())
    );

    let arguments = managed_launch_arguments(&launch);
    assert_eq!(
        arguments,
        vec![
            std::ffi::OsString::from("--semantic-data-dir"),
            data.into_os_string(),
            std::ffi::OsString::from("--semantic-model-pack"),
            model.into_os_string(),
            std::ffi::OsString::from("--ocrmypdf-executable"),
            executable.into_os_string(),
        ]
    );
}

#[test]
pub(crate) fn managed_launch_omits_ocr_argument_when_no_executable_is_supplied() {
    let directory = tempfile::tempdir().expect("directory");
    let launch = ManagedWorkerLaunch::new(
        directory.path().join("worker"),
        directory.path().join("data"),
        directory.path().join("native"),
        directory.path().join("model-pack"),
    );
    assert!(launch.ocrmypdf_executable.is_none());
    let arguments = managed_launch_arguments(&launch);
    assert!(
        !arguments
            .iter()
            .any(|argument| argument == "--ocrmypdf-executable"),
        "{arguments:?}"
    );
}

#[cfg(feature = "gemma-launch")]
#[test]
pub(crate) fn managed_gemma_launch_passes_five_original_files_and_refuses_missing_files() {
    use crate::gemma_launch::{GEMMA_FORCE_CPU_FLAG, GemmaMedia, GemmaNativeFiles};
    let directory = tempfile::tempdir().unwrap();
    let files = GemmaNativeFiles::from_directory(directory.path());
    for path in [
        &files.weights,
        &files.tokenizer,
        &files.config,
        &files.visual_processor,
        &files.audio_processor,
    ] {
        std::fs::write(path, b"original").unwrap();
    }
    let launch = ManagedWorkerLaunch::new_gemma(
        directory.path().join("worker"),
        directory.path().join("data"),
        directory.path().to_owned(),
        files,
        512,
        GemmaMedia {
            images: true,
            audio: false,
            video: true,
        },
    );
    let worker = directory.path().join("worker");
    std::fs::write(&worker, b"worker").unwrap();
    std::fs::create_dir_all(directory.path().join("data")).unwrap();
    let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
    let resolved = resolve_managed_worker(&resolver).unwrap();
    let arguments = managed_launch_arguments(&resolved);
    assert!(arguments.iter().any(|arg| arg == "--gemma-weights"));
    assert!(arguments.iter().any(|arg| arg == "--gemma-video"));
    assert!(!arguments.iter().any(|arg| arg == "--semantic-model-pack"));
    assert!(!arguments.iter().any(|arg| arg == "--gemma-cpu-images"));
    assert!(!arguments.iter().any(|arg| arg == GEMMA_FORCE_CPU_FLAG));
    let unset = resolved.clone().with_host_cpu_override(None);
    assert!(
        !managed_launch_arguments(&unset)
            .iter()
            .any(|arg| arg == GEMMA_FORCE_CPU_FLAG)
    );
    let forced = resolved
        .clone()
        .with_host_cpu_override(Some(std::ffi::OsStr::new("1")));
    assert!(
        managed_launch_arguments(&forced)
            .iter()
            .any(|arg| arg == GEMMA_FORCE_CPU_FLAG)
    );
    #[cfg(feature = "developer-bundle")]
    {
        let cpu_arguments =
            managed_launch_arguments(&resolved.clone().with_development_cpu_images());
        assert!(cpu_arguments.iter().any(|arg| arg == "--gemma-cpu-images"));
    }
    std::fs::remove_file(directory.path().join("tokenizer.json")).unwrap();
    assert!(matches!(
        resolve_managed_worker(&resolver),
        Err(ClientError::InvalidManagedComponents(_))
    ));
    for invalid in [PathBuf::from("relative"), directory.path().to_owned()] {
        let mut invalid_launch = resolved.clone();
        let ManagedModel::Gemma { files, .. } = &mut invalid_launch.model else {
            unreachable!()
        };
        files.weights = invalid;
        let bad: ManagedWorkerResolver = Arc::new(move || Ok(invalid_launch.clone()));
        assert!(matches!(
            resolve_managed_worker(&bad),
            Err(ClientError::InvalidManagedComponents(_))
        ));
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(
            directory.path().join("config.json"),
            directory.path().join("link"),
        )
        .unwrap();
        let mut invalid_launch = resolved.clone();
        let ManagedModel::Gemma { files, .. } = &mut invalid_launch.model else {
            unreachable!()
        };
        files.config = directory.path().join("link");
        let bad: ManagedWorkerResolver = Arc::new(move || Ok(invalid_launch.clone()));
        assert!(matches!(
            resolve_managed_worker(&bad),
            Err(ClientError::InvalidManagedComponents(_))
        ));
    }
}

#[test]
pub(crate) fn a_relative_or_missing_ocr_executable_is_dropped_before_launch() {
    let directory = tempfile::tempdir().expect("directory");
    // Relative paths never reach the worker.
    assert!(sanitize_ocrmypdf_executable(Some(PathBuf::from("ocrmypdf"))).is_none());
    // Absent absolute paths never reach the worker.
    assert!(sanitize_ocrmypdf_executable(Some(directory.path().join("absent"))).is_none());
    // A directory is not a runnable executable.
    assert!(sanitize_ocrmypdf_executable(Some(directory.path().to_owned())).is_none());
    // An absolute regular file is kept verbatim.
    let executable = directory.path().join("ocrmypdf");
    std::fs::write(&executable, b"#!/bin/sh\n").expect("executable");
    assert_eq!(
        sanitize_ocrmypdf_executable(Some(executable.clone())),
        Some(executable)
    );
}

#[test]
pub(crate) fn resolve_managed_worker_drops_a_stale_ocr_executable_but_keeps_the_launch() {
    let directory = tempfile::tempdir().expect("directory");
    let worker = directory.path().join("worker");
    std::fs::write(&worker, b"worker").expect("worker");
    let model = directory.path().join("model-pack");
    std::fs::write(&model, b"pack").expect("model");
    let native = directory.path().join("native");
    std::fs::create_dir_all(&native).expect("native");
    let data = directory.path().join("data");
    std::fs::create_dir_all(&data).expect("data");
    let stale = directory.path().join("was-uninstalled");

    let launch = ManagedWorkerLaunch {
        executable: worker,
        data_directory: data,
        native_library_directory: native,
        model: ManagedModel::Pack(model),
        ocrmypdf_executable: Some(stale),
        face_models: None,
        ocr_retention_directory: Some(directory.path().join("removed-retention")),
        #[cfg(feature = "gemma-launch")]
        development_cpu_images: false,
        #[cfg(feature = "gemma-launch")]
        forced_cpu: false,
    };
    let resolver: ManagedWorkerResolver = Arc::new(move || Ok(launch.clone()));
    let resolved = resolve_managed_worker(&resolver).expect("launch");
    assert!(resolved.ocrmypdf_executable.is_none());
    assert!(resolved.ocr_retention_directory.is_none());
}

#[test]
pub(crate) fn only_absolute_existing_host_resolved_model_packs_reach_the_worker() {
    let directory = tempfile::tempdir().expect("directory");
    let pack = directory.path().join("model-pack");
    std::fs::write(&pack, b"pack").expect("pack");

    let installed = pack.clone();
    assert_eq!(
        resolve_developer_model_pack(Some(
            &(Arc::new(move || Ok(Some(installed.clone()))) as DeveloperModelPackResolver)
        ))
        .unwrap(),
        Some(pack)
    );
    assert!(resolve_developer_model_pack(None).unwrap().is_none());
    assert!(
        resolve_developer_model_pack(Some(&(Arc::new(|| Ok(None)) as DeveloperModelPackResolver)))
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        resolve_developer_model_pack(Some(
            &(Arc::new(|| Ok(Some(PathBuf::from("relative/model-pack"))))
                as DeveloperModelPackResolver)
        )),
        Err(ClientError::InvalidDeveloperModelPack(_))
    ));
    let absent = directory.path().join("absent");
    assert!(matches!(
        resolve_developer_model_pack(Some(
            &(Arc::new(move || Ok(Some(absent.clone()))) as DeveloperModelPackResolver)
        )),
        Err(ClientError::InvalidDeveloperModelPack(_))
    ));
    let as_directory = directory.path().to_owned();
    assert!(matches!(
        resolve_developer_model_pack(Some(
            &(Arc::new(move || Ok(Some(as_directory.clone()))) as DeveloperModelPackResolver)
        )),
        Err(ClientError::InvalidDeveloperModelPack(_))
    ));
    assert!(matches!(
        resolve_developer_model_pack(Some(
            &(Arc::new(|| Err("durable state is unreadable".to_owned()))
                as DeveloperModelPackResolver)
        )),
        Err(ClientError::InvalidDeveloperModelPack(message))
            if message == "durable state is unreadable"
    ));
}

#[test]
pub(crate) fn developer_native_library_directory_is_first_in_the_child_search_path() {
    let Some(variable) = developer_library_path_variable() else {
        return;
    };
    let directory = Path::new("catalog-native-library");
    let mut command = std::process::Command::new("worker");
    configure_developer_native_library(&mut command, directory).expect("child environment");
    let value = command
        .get_envs()
        .find_map(|(key, value)| {
            (key == variable).then(|| value.expect("configured environment value").to_owned())
        })
        .expect("native-library environment");

    assert_eq!(
        std::env::split_paths(&value).next().as_deref(),
        Some(directory)
    );
}
