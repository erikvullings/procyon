use super::{
    Endpoint, LaunchSecret, WorkerConfig, launch_identity, read_launch_identity,
    write_launch_identity,
};

#[test]
fn a_running_worker_is_reused_only_for_the_same_launch_identity() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let executable = directory.path().join("worker");
    std::fs::write(&executable, b"worker v1").expect("executable");
    let pack = directory.path().join("pack");
    let first = launch_identity(&executable, None, Some(&pack));
    write_launch_identity(directory.path(), &first).expect("identity written");

    assert_eq!(
        read_launch_identity(directory.path()).as_deref(),
        Some(first.as_str())
    );
    assert_eq!(launch_identity(&executable, None, Some(&pack)), first);
    let other_pack = directory.path().join("other-pack");
    assert_ne!(launch_identity(&executable, None, Some(&other_pack)), first);
    std::fs::write(&executable, b"worker version two, longer").expect("rebuilt executable");
    assert_ne!(launch_identity(&executable, None, Some(&pack)), first);
}
use std::path::Path;
use std::time::Duration;

#[tokio::test]
async fn attached_connector_joins_a_running_worker_and_never_launches_one() {
    let root = tempfile::tempdir().expect("temporary runtime root");
    let runtime = root.path().join("worker-runtime");
    let connector = super::WorkerConnector::attached(&runtime);
    assert!(connector.is_attached());

    let absent = connector.connect().await.expect_err("no worker is running");
    assert!(matches!(
        absent,
        super::ClientError::Io(ref error) if error.kind() == std::io::ErrorKind::NotFound
    ));
    assert!(
        !runtime.exists(),
        "attaching must not create the desktop runtime directory"
    );

    super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
    let secret = LaunchSecret::generate();
    super::write_secret_file(&runtime.join("launch.secret"), &secret).expect("secret file");
    let endpoint = Endpoint::for_runtime_directory(&runtime);
    let server =
        tokio::spawn(super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret)).run());
    for _ in 0..200 {
        if endpoint.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    let client = connector.connect().await.expect("join the running worker");
    assert_eq!(client.protocol_version(), 1);
    assert!(
        !runtime.join("launch.lock").exists(),
        "attaching must not take the desktop launch lock"
    );
    client.shutdown(Duration::from_millis(100)).await.unwrap();
    server.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_running_worker_kept_busy_by_another_client_is_reused_not_failed() {
    let root = tempfile::tempdir().expect("temporary runtime root");
    let runtime = root.path().join("worker-runtime");
    let executable = root.path().join("worker");
    std::fs::write(&executable, b"worker").expect("executable");
    let pack = root.path().join("pack");
    let connector = super::WorkerConnector::desktop(&runtime, &executable)
        .with_developer_model_pack_resolver(std::sync::Arc::new({
            let pack = pack.clone();
            move || Ok(Some(pack.clone()))
        }));
    super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
    let secret = LaunchSecret::generate();
    super::write_secret_file(&runtime.join("launch.secret"), &secret).expect("secret file");
    let endpoint = Endpoint::for_runtime_directory(&runtime);
    let server = tokio::spawn(
        super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone())).run(),
    );
    for _ in 0..200 {
        if endpoint.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    // No launch identity was recorded, so the running worker does not match and must be
    // retired; the second client keeps it busy, so the retire is refused.
    let first = super::WorkerClient::connect(&endpoint, secret.clone())
        .await
        .expect("first client");
    let second = super::WorkerClient::connect(&endpoint, secret)
        .await
        .expect("second client");
    let kept = connector
        .reuse_existing_client(second, "identity")
        .await
        .expect("a busy worker is reused, not failed")
        .expect("the running worker is kept");
    drop(kept);
    // The dropped connection closes asynchronously; retry until the worker is alone.
    let mut attempts = 0;
    while let Err(super::ClientError::ShutdownBlocked { .. }) =
        first.shutdown(Duration::from_millis(100)).await
    {
        attempts += 1;
        assert!(attempts < 200, "the dropped client never disconnected");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    server.await.unwrap().unwrap();
}

struct TestTextEmbedder {
    identity: super::embedding::EmbeddingModelIdentity,
    vector: Vec<f32>,
}

impl super::ingestion::EmbeddingProvider for TestTextEmbedder {
    fn identity(&self) -> &super::embedding::EmbeddingModelIdentity {
        &self.identity
    }

    fn embed(
        &self,
        inputs: &[String],
        _cancellation: &super::CancellationToken,
    ) -> Result<Vec<Vec<f32>>, super::embedding::EmbeddingError> {
        Ok(inputs.iter().map(|_| self.vector.clone()).collect())
    }
}

#[tokio::test]
async fn local_text_embeddings_use_the_active_model_and_role_without_an_index() {
    let root = tempfile::tempdir().expect("temporary root");
    let runtime = root.path().join("runtime");
    super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
    let endpoint = Endpoint::for_runtime_directory(&runtime);
    let secret = LaunchSecret::generate();
    let identity = super::embedding::EmbeddingModelIdentity {
        model_id: "example".into(),
        model_revision: "revision".into(),
        tokenizer: "tokenizer".into(),
        dimensions: 2,
        max_input_tokens: 512,
    };
    let server = tokio::spawn(
        super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone()))
            .with_text_embeddings(
                "fixture/1",
                std::sync::Arc::new(TestTextEmbedder {
                    identity: identity.clone(),
                    vector: vec![1.0, 0.0],
                }),
                std::sync::Arc::new(TestTextEmbedder {
                    identity,
                    vector: vec![0.0, 1.0],
                }),
            )
            .run(),
    );
    for _ in 0..200 {
        if endpoint.exists() {
            break;
        }
        if server.is_finished() {
            panic!("worker stopped before connecting: {:?}", server.await);
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let client = super::WorkerClient::connect(&endpoint, secret)
        .await
        .expect("connect worker");
    let (model, vectors) = client
        .text_embeddings(&[], false, "")
        .await
        .expect("active model identity");
    assert!(vectors.is_empty());
    let inputs = ["receipt".to_owned()];
    assert_eq!(
        client
            .text_embeddings(&inputs, true, &model)
            .await
            .unwrap()
            .1,
        vec![vec![1.0, 0.0]]
    );
    assert_eq!(
        client
            .text_embeddings(&inputs, false, &model)
            .await
            .unwrap()
            .1,
        vec![vec![0.0, 1.0]]
    );
    assert!(
        client
            .text_embeddings(&inputs, true, "old-model")
            .await
            .is_err()
    );
    assert!(
        client
            .text_embeddings(&vec!["receipt".to_owned(); 33], true, &model)
            .await
            .is_err()
    );
    client.shutdown(Duration::from_millis(100)).await.unwrap();
    server.await.unwrap().unwrap();
}

#[cfg(feature = "zvec")]
async fn spawn_photo_worker(
    backend: Option<std::sync::Arc<dyn super::photo_ipc::WorkerPhotoBackend>>,
) -> (
    tempfile::TempDir,
    tokio::task::JoinHandle<Result<(), super::ServerError>>,
    super::WorkerClient,
) {
    let root = tempfile::tempdir().expect("temporary root");
    let runtime = root.path().join("runtime");
    super::ensure_runtime_directory(&runtime).expect("owner-only runtime directory");
    let endpoint = Endpoint::for_runtime_directory(&runtime);
    let secret = LaunchSecret::generate();
    let mut server = super::WorkerServer::new(WorkerConfig::new(endpoint.clone(), secret.clone()));
    if let Some(backend) = backend {
        server = server.with_photo_vectors(backend);
    }
    let server = tokio::spawn(server.run());
    for _ in 0..200 {
        if endpoint.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let client = super::WorkerClient::connect(&endpoint, secret)
        .await
        .expect("connect worker");
    (root, server, client)
}

#[cfg(feature = "zvec")]
#[tokio::test]
async fn photo_vectors_embed_search_status_and_delete_over_ipc_by_opaque_id() {
    use fm_semantic_protocol::v1::photo_vector_request::Operation;
    use fm_semantic_protocol::v1::photo_vector_response::Result as Outcome;
    let data = tempfile::tempdir().expect("data");
    let service = crate::photo_vectors::tests::service(data.path());
    let (_root, server, client) = spawn_photo_worker(Some(std::sync::Arc::new(service))).await;
    assert!(client.supports(fm_semantic_protocol::v1::Capability::PhotoVectors));
    let scope = || super::IngestionScope::new("device-local", "library");
    for (id, content) in [("p-red", "red"), ("p-blue", "blue")] {
        let outcome = client
            .photo_vectors(
                scope(),
                Operation::Embed(fm_semantic_protocol::v1::PhotoEmbed {
                    photo_id: id.to_owned(),
                    media_type: "image/jpeg".to_owned(),
                    content: content.as_bytes().to_vec(),
                    modified_at_ms: 1,
                }),
            )
            .await
            .expect("embed");
        assert!(matches!(outcome, Outcome::Embedded(_)));
    }
    let Outcome::Results(results) = client
        .photo_vectors(
            scope(),
            Operation::Search(fm_semantic_protocol::v1::PhotoSearch {
                query: "red".to_owned(),
                maximum_results: 5,
            }),
        )
        .await
        .expect("search")
    else {
        panic!("expected results");
    };
    assert_eq!(
        results.hits.first().map(|hit| hit.photo_id.as_str()),
        Some("p-red")
    );
    let Outcome::Status(status) = client
        .photo_vectors(
            scope(),
            Operation::Status(fm_semantic_protocol::v1::PhotoStatusQuery {}),
        )
        .await
        .expect("status")
    else {
        panic!("expected status");
    };
    assert_eq!((status.stored, status.dimensions), (2, 4));
    assert!(status.images);
    // Caption text goes in a scope of its own and never shows in image search.
    let text_scope = || super::IngestionScope::new("device-local", "library-captions");
    let outcome = client
        .photo_vectors(
            text_scope(),
            Operation::TextEmbed(fm_semantic_protocol::v1::PhotoTextEmbed {
                photo_id: "p-green".to_owned(),
                text: "green".to_owned(),
            }),
        )
        .await
        .expect("text embed");
    assert!(matches!(outcome, Outcome::Embedded(_)));
    let Outcome::Results(text_hits) = client
        .photo_vectors(
            text_scope(),
            Operation::Search(fm_semantic_protocol::v1::PhotoSearch {
                query: "green".to_owned(),
                maximum_results: 5,
            }),
        )
        .await
        .expect("text search")
    else {
        panic!("expected results");
    };
    assert_eq!(text_hits.hits.len(), 1);
    assert_eq!(text_hits.hits[0].photo_id, "p-green");
    // Neighbours and label scores work on stored vectors by opaque id (task 0433).
    let Outcome::Results(near) = client
        .photo_vectors(
            scope(),
            Operation::Neighbours(fm_semantic_protocol::v1::PhotoNeighbours {
                photo_id: "p-red".to_owned(),
                maximum_results: 5,
            }),
        )
        .await
        .expect("neighbours")
    else {
        panic!("expected results");
    };
    assert_eq!(near.hits.len(), 1);
    assert_eq!(near.hits[0].photo_id, "p-blue");
    let Outcome::LabelScores(scored) = client
        .photo_vectors(
            scope(),
            Operation::LabelScores(fm_semantic_protocol::v1::PhotoLabelScores {
                photo_ids: vec!["p-red".to_owned(), "unknown".to_owned()],
                labels: vec!["red".to_owned(), "blue".to_owned()],
            }),
        )
        .await
        .expect("label scores")
    else {
        panic!("expected label scores");
    };
    assert_eq!(scored.rows.len(), 1);
    assert!(scored.rows[0].scores[0] > scored.rows[0].scores[1]);
    let Outcome::Deleted(deleted) = client
        .photo_vectors(
            scope(),
            Operation::Delete(fm_semantic_protocol::v1::PhotoDelete {
                photo_ids: vec!["p-red".to_owned(), "unknown".to_owned()],
            }),
        )
        .await
        .expect("delete")
    else {
        panic!("expected deletion");
    };
    assert_eq!(deleted.removed, 1);
    // Oversized content is refused with a typed error.
    let refused = client
        .photo_vectors(
            scope(),
            Operation::Embed(fm_semantic_protocol::v1::PhotoEmbed {
                photo_id: "big".to_owned(),
                media_type: "image/jpeg".to_owned(),
                content: vec![0; crate::photo_vectors::MAX_PHOTO_BYTES + 1],
                modified_at_ms: 1,
            }),
        )
        .await;
    assert!(refused.is_err());
    client.shutdown(Duration::from_millis(100)).await.unwrap();
    server.await.unwrap().unwrap();
}

#[cfg(feature = "zvec")]
#[tokio::test]
async fn a_worker_without_a_gemma_image_backend_does_not_advertise_photo_vectors() {
    use fm_semantic_protocol::v1::photo_vector_request::Operation;
    let (_root, server, client) = spawn_photo_worker(None).await;
    assert!(!client.supports(fm_semantic_protocol::v1::Capability::PhotoVectors));
    assert!(matches!(
        client
            .photo_vectors(
                super::IngestionScope::new("device-local", "library"),
                Operation::Status(fm_semantic_protocol::v1::PhotoStatusQuery {}),
            )
            .await,
        Err(super::ClientError::CapabilityUnavailable { .. })
    ));
    client.shutdown(Duration::from_millis(100)).await.unwrap();
    server.await.unwrap().unwrap();
}

#[test]
fn authenticated_sessions_default_to_the_ipc_connection_lifetime() {
    let config = WorkerConfig::new(
        Endpoint::for_runtime_directory(Path::new("runtime")),
        LaunchSecret::from_bytes([1; 32]),
    );
    assert_eq!(config.session_lifetime, None);

    let expiring = config.with_session_lifetime(Duration::from_secs(60));
    assert_eq!(expiring.session_lifetime, Some(Duration::from_secs(60)));
}
