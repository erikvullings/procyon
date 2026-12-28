//! Keyboard-interactive login, jump hosts and certificates (task 0505) against the in-process
//! fixture.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::Ordering;

use async_trait::async_trait;
use fm_ssh::fixture::{FIXTURE_ONE_TIME_CODE, FIXTURE_PASSWORD, FIXTURE_USERNAME, SshFixture};
use fm_ssh::{
    InMemoryKnownHostsStore, KeyboardInteractiveChallenge, KeyboardInteractiveResponder,
    KnownHostsStore, MAX_JUMP_DEPTH, SshConnectTarget, SshConnectionParameters, SshCredential,
    SshError, SshHostKeyPolicy, SshJump, SshSession,
};
use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::certificate::{Builder, CertType};
use russh::keys::{Algorithm, PrivateKey};

fn params(fixture: &SshFixture, credential: SshCredential) -> SshConnectionParameters {
    SshConnectionParameters {
        target: SshConnectTarget {
            host: fixture.addr.ip().to_string(),
            port: fixture.addr.port(),
            username: FIXTURE_USERNAME.to_owned(),
        },
        credential,
        host_key_policy: SshHostKeyPolicy::RequireKnownHost,
        keepalive: None,
        jump: None,
    }
}

async fn trust(store: &InMemoryKnownHostsStore, key: &str, fixture: &SshFixture) {
    store
        .accept(key, fixture.host_key_fingerprint.clone())
        .await
        .expect("seeding a trusted fingerprint");
}

/// Answers from a script and records what it was asked.
struct Scripted {
    answers: Mutex<Vec<Option<Vec<String>>>>,
    seen: Mutex<Vec<KeyboardInteractiveChallenge>>,
}

impl Scripted {
    fn new(answers: Vec<Option<Vec<String>>>) -> Arc<Self> {
        Arc::new(Self {
            answers: Mutex::new(answers),
            seen: Mutex::new(Vec::new()),
        })
    }
}

#[async_trait]
impl KeyboardInteractiveResponder for Scripted {
    async fn respond(&self, challenge: &KeyboardInteractiveChallenge) -> Option<Vec<String>> {
        self.seen.lock().expect("seen lock").push(challenge.clone());
        let mut answers = self.answers.lock().expect("answers lock");
        if answers.is_empty() {
            None
        } else {
            answers.remove(0)
        }
    }
}

fn text(value: &str) -> Option<Vec<String>> {
    Some(vec![value.to_owned()])
}

#[tokio::test]
async fn keyboard_interactive_answers_two_rounds() {
    let fixture = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "c", &fixture).await;
    let responder = Scripted::new(vec![text(FIXTURE_PASSWORD), text(FIXTURE_ONE_TIME_CODE)]);

    let session = SshSession::connect(
        &params(
            &fixture,
            SshCredential::KeyboardInteractive(responder.clone()),
        ),
        store,
        "c",
    )
    .await
    .expect("two-round login");
    assert!(!session.is_closed());

    let seen = responder.seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0].prompts[0].text, "Password: ");
    assert!(!seen[0].prompts[0].echo, "a password is not echoed");
    assert_eq!(seen[1].name, "Second factor");
    assert!(seen[1].prompts[0].echo);
}

#[tokio::test]
async fn a_wrong_one_time_code_fails_the_login() {
    let fixture = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "c", &fixture).await;
    let responder = Scripted::new(vec![text(FIXTURE_PASSWORD), text("000000")]);
    let error = SshSession::connect(
        &params(&fixture, SshCredential::KeyboardInteractive(responder)),
        store,
        "c",
    )
    .await
    .expect_err("wrong code");
    assert_eq!(error, SshError::AuthenticationFailed);
}

#[tokio::test]
async fn cancelling_a_prompt_cancels_the_login() {
    let fixture = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "c", &fixture).await;
    let responder = Scripted::new(vec![text(FIXTURE_PASSWORD), None]);
    let error = SshSession::connect(
        &params(&fixture, SshCredential::KeyboardInteractive(responder)),
        store,
        "c",
    )
    .await
    .expect_err("cancelled");
    assert_eq!(error, SshError::Cancelled);
}

fn via(jump: &SshFixture, key: &str, next: Option<Box<SshJump>>) -> Box<SshJump> {
    let mut parameters = params(
        jump,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    parameters.jump = next;
    Box::new(SshJump {
        known_hosts_key: key.to_owned(),
        parameters,
    })
}

#[tokio::test]
async fn a_connection_runs_through_a_jump_host() {
    let jump = SshFixture::start().await;
    let target = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "jump", &jump).await;
    trust(&store, "target", &target).await;

    let mut parameters = params(
        &target,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    parameters.jump = Some(via(&jump, "jump", None));
    let session = SshSession::connect(&parameters, store, "target")
        .await
        .expect("two-hop connection");

    assert_eq!(jump.forwarded_connections.load(Ordering::SeqCst), 1);
    // The target answers over the tunnel: its own SFTP root, not the jump host's.
    std::fs::write(target.path("only-on-target.txt"), b"x").unwrap();
    let sftp = session.sftp().await.expect("sftp over the tunnel");
    assert!(sftp.try_exists("/only-on-target.txt").await.unwrap());
    assert!(!jump.path("only-on-target.txt").exists());
}

#[tokio::test]
async fn a_chain_of_two_jump_hosts_works() {
    let first = SshFixture::start().await;
    let second = SshFixture::start().await;
    let target = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "first", &first).await;
    trust(&store, "second", &second).await;
    trust(&store, "target", &target).await;

    let mut parameters = params(
        &target,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    // target <- second <- first
    parameters.jump = Some(via(&second, "second", Some(via(&first, "first", None))));
    SshSession::connect(&parameters, store, "target")
        .await
        .expect("three-hop connection");
    assert_eq!(first.forwarded_connections.load(Ordering::SeqCst), 1);
    assert_eq!(second.forwarded_connections.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn every_hop_verifies_its_own_host_key() {
    let jump = SshFixture::start().await;
    let target = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "target", &target).await;
    // The jump host is not trusted.
    let mut parameters = params(
        &target,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    parameters.jump = Some(via(&jump, "jump", None));
    let error = SshSession::connect(&parameters, store.clone(), "target")
        .await
        .expect_err("untrusted jump host");
    assert_eq!(
        error,
        SshError::HostKeyUnverified {
            fingerprint: jump.host_key_fingerprint.clone()
        }
    );

    // The jump host is trusted but the target is not.
    trust(&store, "jump", &jump).await;
    let other_store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&other_store, "jump", &jump).await;
    let error = SshSession::connect(&parameters, other_store, "target")
        .await
        .expect_err("untrusted target");
    assert_eq!(
        error,
        SshError::HostKeyUnverified {
            fingerprint: target.host_key_fingerprint.clone()
        }
    );
}

#[tokio::test]
async fn a_chain_longer_than_the_limit_is_refused() {
    let hop = SshFixture::start().await;
    let target = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    let mut chain = None;
    for _ in 0..=MAX_JUMP_DEPTH {
        chain = Some(via(&hop, "hop", chain));
    }
    let mut parameters = params(
        &target,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    parameters.jump = chain;
    let error = SshSession::connect(&parameters, store, "target")
        .await
        .expect_err("too many hops");
    assert!(error.to_string().contains("jump hosts"), "{error}");
}

#[tokio::test]
async fn a_key_with_a_certificate_authenticates() {
    let fixture = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    trust(&store, "c", &fixture).await;
    let ca = PrivateKey::random(&mut rand::rng(), Algorithm::Ed25519).unwrap();
    let key = &fixture.authorized_client_key;
    let mut builder =
        Builder::new_with_random_nonce(&mut rand::rng(), key.public_key(), 0, u64::MAX / 2)
            .unwrap();
    builder
        .cert_type(CertType::User)
        .unwrap()
        .key_id("fixture-user")
        .unwrap()
        .valid_principal(FIXTURE_USERNAME)
        .unwrap();
    let certificate = builder.sign(&ca).unwrap().to_openssh().unwrap();

    let session = SshSession::connect(
        &params(
            &fixture,
            SshCredential::PrivateKeyWithCertificate {
                key: key.to_openssh(LineEnding::LF).unwrap().to_string().into(),
                passphrase: None,
                certificate,
            },
        ),
        store,
        "c",
    )
    .await
    .expect("certificate login");
    assert!(!session.is_closed());
}

#[tokio::test]
async fn a_probe_names_the_first_hop_that_is_not_trusted_yet() {
    use fm_ssh::{HostKeyVerification, SshConnectionManager};

    let first = SshFixture::start().await;
    let second = SshFixture::start().await;
    let target = SshFixture::start().await;
    let store = Arc::new(InMemoryKnownHostsStore::new());
    let manager = SshConnectionManager::new(store.clone());
    let target_params = params(
        &target,
        SshCredential::Password(FIXTURE_PASSWORD.to_owned().into()),
    );
    // target <- second <- first
    let jump = via(&second, "second", Some(via(&first, "first", None)));

    // Nothing trusted: the outermost hop is the one to confirm.
    let probed = manager
        .probe_host_key_chain("target", &target_params.target, Some(&jump))
        .await
        .expect("probe");
    assert_eq!(probed.known_hosts_key, "first");
    assert_eq!(
        probed.verification,
        HostKeyVerification::Unverified {
            fingerprint: first.host_key_fingerprint.clone()
        }
    );

    // Trust it: the next hop is named, reached through the first.
    trust(&store, "first", &first).await;
    let probed = manager
        .probe_host_key_chain("target", &target_params.target, Some(&jump))
        .await
        .expect("probe");
    assert_eq!(probed.known_hosts_key, "second");
    assert!(matches!(
        probed.verification,
        HostKeyVerification::Unverified { .. }
    ));

    // Trust both hops: the target's own key is next.
    trust(&store, "second", &second).await;
    let probed = manager
        .probe_host_key_chain("target", &target_params.target, Some(&jump))
        .await
        .expect("probe");
    assert_eq!(probed.known_hosts_key, "target");
    assert_eq!(
        probed.verification,
        HostKeyVerification::Unverified {
            fingerprint: target.host_key_fingerprint.clone()
        }
    );
}
