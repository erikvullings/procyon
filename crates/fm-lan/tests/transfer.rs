//! Two devices on the loopback interface.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use fm_lan::{
    ConflictPolicy, DeviceIdentity, Fingerprint, IncomingOffer, LanError, Node, Peers, Progress,
    Source,
};
use tokio::sync::mpsc::Receiver;
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

#[derive(Default)]
struct Known(Mutex<HashSet<Fingerprint>>);

impl Peers for Known {
    fn is_paired(&self, fingerprint: Fingerprint) -> bool {
        self.0.lock().expect("peers").contains(&fingerprint)
    }

    fn paired(&self, _: Uuid, _: &str, fingerprint: Fingerprint) {
        self.0.lock().expect("peers").insert(fingerprint);
    }
}

#[derive(Default)]
struct Count(AtomicU64);

impl Progress for Count {
    fn advanced(&self, _: &str, bytes: u64) {
        self.0.fetch_add(bytes, Ordering::Relaxed);
    }
}

/// Cancels once enough has passed, as a broken connection would.
struct StopAfter(u64, AtomicU64, CancellationToken);

impl Progress for StopAfter {
    fn advanced(&self, _: &str, bytes: u64) {
        if self.1.fetch_add(bytes, Ordering::Relaxed) + bytes >= self.0 {
            self.2.cancel();
        }
    }
}

struct Device {
    node: Node,
    offers: Receiver<IncomingOffer>,
    identity: DeviceIdentity,
    address: SocketAddr,
}

fn device(name: &str) -> Device {
    let identity = DeviceIdentity::generate().expect("identity");
    let (node, offers) = Node::start(
        SocketAddr::from((Ipv4Addr::LOCALHOST, 0)),
        identity.clone(),
        name,
        Arc::new(Known::default()),
    )
    .expect("node");
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, node.port().expect("port")));
    Device {
        node,
        offers,
        identity,
        address,
    }
}

async fn paired() -> (Device, Device) {
    let (sender, receiver) = (device("sender"), device("receiver"));
    let code = receiver.node.open_pairing();
    let (_, name) = sender
        .node
        .pair(receiver.address, code.digits())
        .await
        .expect("pair");
    assert_eq!(name, "receiver");
    (sender, receiver)
}

fn write(path: &Path, content: &[u8]) {
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, content).expect("file");
}

/// Sends and lets the receiver accept into `into`.
async fn exchange(
    sender: &Device,
    receiver: &mut Device,
    transfer: Uuid,
    source: &Source,
    into: &Path,
    policy: ConflictPolicy,
) -> (
    Result<fm_lan::Sent, LanError>,
    Option<Result<fm_lan::Received, LanError>>,
    u64,
) {
    let sending = Count::default();
    let cancellation = CancellationToken::new();
    let send = sender.node.send(
        receiver.address,
        receiver.identity.fingerprint(),
        transfer,
        source,
        &sending,
        &cancellation,
    );
    let receive = async {
        let offer = receiver.offers.recv().await?;
        let count = Count::default();
        Some(
            offer
                .accept(into, policy, &count, &CancellationToken::new())
                .await,
        )
    };
    let (sent, received) = tokio::join!(send, receive);
    (sent, received, sending.0.load(Ordering::Relaxed))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_arrives_as_it_was_and_nothing_is_overwritten() {
    let (sender, mut receiver) = paired().await;
    let (from, into) = (
        tempfile::tempdir().expect("from"),
        tempfile::tempdir().expect("into"),
    );
    let big = vec![7_u8; 3 * 1024 * 1024 + 11];
    write(&from.path().join("trip/a.bin"), &big);
    write(&from.path().join("trip/deep/b.txt"), b"two");
    std::fs::create_dir_all(from.path().join("trip/empty")).expect("empty");
    write(&into.path().join("trip/a.bin"), b"mine");
    let source = Source::scan(&[from.path().join("trip")]).expect("source");

    let (sent, received, progressed) = exchange(
        &sender,
        &mut receiver,
        Uuid::new_v4(),
        &source,
        into.path(),
        ConflictPolicy::KeepBoth,
    )
    .await;

    assert_eq!(sent.expect("sent").files, 2);
    assert_eq!(received.expect("offer").expect("received").files.len(), 2);
    assert_eq!(progressed, source.manifest().total_bytes());
    let read = |name: &str| std::fs::read(into.path().join(name)).expect("read");
    assert_eq!(read("trip/a.bin"), b"mine");
    assert_eq!(read("trip/a (2).bin"), big);
    assert_eq!(read("trip/deep/b.txt"), b"two");
    assert!(into.path().join("trip/empty").is_dir());
    let left: Vec<_> = std::fs::read_dir(into.path())
        .expect("list")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    assert_eq!(left, ["trip"], "no staging folder is left");
}

#[tokio::test(flavor = "multi_thread")]
async fn skipping_and_replacing_follow_the_receivers_choice() {
    let (sender, mut receiver) = paired().await;
    let (from, into) = (
        tempfile::tempdir().expect("from"),
        tempfile::tempdir().expect("into"),
    );
    write(&from.path().join("note"), b"new");
    write(&into.path().join("note"), b"old");
    let source = Source::scan(&[from.path().join("note")]).expect("source");

    for (policy, expected, files) in [
        (ConflictPolicy::Skip, b"old", 0),
        (ConflictPolicy::Replace, b"new", 1),
    ] {
        let (sent, ..) = exchange(
            &sender,
            &mut receiver,
            Uuid::new_v4(),
            &source,
            into.path(),
            policy,
        )
        .await;
        assert_eq!(sent.expect("sent").files, files);
        assert_eq!(
            std::fs::read(into.path().join("note")).expect("read"),
            expected
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_broken_transfer_continues_where_it_stopped() {
    let (sender, mut receiver) = paired().await;
    let (from, into) = (
        tempfile::tempdir().expect("from"),
        tempfile::tempdir().expect("into"),
    );
    let content: Vec<u8> = (0..8 * 1024 * 1024_u32).map(|n| n as u8).collect();
    write(&from.path().join("big"), &content);
    let source = Source::scan(&[from.path().join("big")]).expect("source");
    let transfer = Uuid::new_v4();
    let cancel = CancellationToken::new();
    let stop = StopAfter(4 * 1024 * 1024, AtomicU64::new(0), cancel.clone());

    let send = async {
        let result = sender
            .node
            .send(
                receiver.address,
                receiver.identity.fingerprint(),
                transfer,
                &source,
                &stop,
                &cancel,
            )
            .await;
        assert!(matches!(result, Err(LanError::Cancelled)), "{result:?}");
    };
    let receive = async {
        let offer = receiver.offers.recv().await.expect("offer");
        offer
            .accept(
                into.path(),
                ConflictPolicy::KeepBoth,
                &Count::default(),
                &CancellationToken::new(),
            )
            .await
    };
    let (_, received) = tokio::join!(send, receive);
    assert!(received.is_err());
    assert!(
        !into.path().join("big").exists(),
        "nothing half-written in place"
    );

    let (sent, ..) = exchange(
        &sender,
        &mut receiver,
        transfer,
        &source,
        into.path(),
        ConflictPolicy::KeepBoth,
    )
    .await;

    assert_eq!(sent.expect("sent").files, 1);
    assert_eq!(
        std::fs::read(into.path().join("big")).expect("read"),
        content
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_wrong_codes_and_declined_offers_get_nothing() {
    let (stranger, mut receiver) = (device("stranger"), device("receiver"));
    let code = receiver.node.open_pairing();
    let wrong = if code.digits() == "000000" {
        "000001"
    } else {
        "000000"
    };
    let refused = stranger.node.pair(receiver.address, wrong).await;
    assert!(
        matches!(refused, Err(LanError::PairingRefused)),
        "{refused:?}"
    );
    let used_up = stranger.node.pair(receiver.address, code.digits()).await;
    assert!(
        matches!(used_up, Err(LanError::PairingRefused)),
        "{used_up:?}"
    );

    let from = tempfile::tempdir().expect("from");
    write(&from.path().join("note"), b"x");
    let source = Source::scan(&[from.path().join("note")]).expect("source");
    let unpaired = stranger
        .node
        .send(
            receiver.address,
            receiver.identity.fingerprint(),
            Uuid::new_v4(),
            &source,
            &Count::default(),
            &CancellationToken::new(),
        )
        .await;
    assert!(matches!(unpaired, Err(LanError::NotPaired)), "{unpaired:?}");

    let code = receiver.node.open_pairing();
    stranger
        .node
        .pair(receiver.address, code.digits())
        .await
        .expect("pair");
    let cancel = CancellationToken::new();
    let count = Count::default();
    let send = stranger.node.send(
        receiver.address,
        receiver.identity.fingerprint(),
        Uuid::new_v4(),
        &source,
        &count,
        &cancel,
    );
    let decline = async {
        receiver.offers.recv().await.expect("offer").decline().await;
    };
    let (sent, ()) = tokio::join!(send, decline);
    assert!(matches!(sent, Err(LanError::Declined)), "{sent:?}");
    stranger.node.stop();
    receiver.node.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn continuing_does_not_duplicate_files_that_already_arrived() {
    let (sender, mut receiver) = paired().await;
    let (from, into) = (
        tempfile::tempdir().expect("from"),
        tempfile::tempdir().expect("into"),
    );
    let big: Vec<u8> = (0..8 * 1024 * 1024_u32).map(|n| n as u8).collect();
    write(&from.path().join("a"), b"first");
    write(&from.path().join("b"), &big);
    let source = Source::scan(&[from.path().join("a"), from.path().join("b")]).expect("source");
    let transfer = Uuid::new_v4();
    let cancel = CancellationToken::new();
    let stop = StopAfter(4 * 1024 * 1024, AtomicU64::new(0), cancel.clone());

    let send = async {
        sender
            .node
            .send(
                receiver.address,
                receiver.identity.fingerprint(),
                transfer,
                &source,
                &stop,
                &cancel,
            )
            .await
    };
    let receive = async {
        let offer = receiver.offers.recv().await.expect("offer");
        offer
            .accept(
                into.path(),
                ConflictPolicy::KeepBoth,
                &Count::default(),
                &CancellationToken::new(),
            )
            .await
    };
    let (sent, received) = tokio::join!(send, receive);
    assert!(sent.is_err() && received.is_err());
    assert!(into.path().join("a").exists(), "the first file had arrived");

    let (sent, received, _) = exchange(
        &sender,
        &mut receiver,
        transfer,
        &source,
        into.path(),
        ConflictPolicy::KeepBoth,
    )
    .await;

    assert_eq!(sent.expect("sent").files, 2);
    assert_eq!(received.expect("offer").expect("received").files.len(), 2);
    let mut left: Vec<_> = std::fs::read_dir(into.path())
        .expect("list")
        .map(|entry| entry.expect("entry").file_name())
        .collect();
    left.sort();
    assert_eq!(left, ["a", "b"]);
}
