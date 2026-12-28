use std::io::{Cursor, Read};
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use super::{LanShares, ShareInfo};

const LOOPBACK: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);
const MINUTE: Duration = Duration::from_secs(60);

fn folder() -> tempfile::TempDir {
    let root = tempfile::tempdir().expect("temp dir");
    std::fs::write(root.path().join("a <b>.txt"), "hello").expect("file");
    std::fs::write(root.path().join("secret.txt"), "secret").expect("file");
    std::fs::create_dir_all(root.path().join("photos/deep")).expect("folders");
    std::fs::write(root.path().join("photos/deep/one.txt"), "one").expect("file");
    #[cfg(unix)]
    std::os::unix::fs::symlink(
        root.path().join("secret.txt"),
        root.path().join("photos/link.txt"),
    )
    .expect("link");
    root
}

async fn shared(shares: &LanShares, root: &tempfile::TempDir) -> ShareInfo {
    let paths = vec![root.path().join("a <b>.txt"), root.path().join("photos")];
    shares
        .start_on(LOOPBACK, paths, MINUTE)
        .await
        .expect("a share")
}

async fn status(url: String) -> u16 {
    reqwest::get(url)
        .await
        .expect("a response")
        .status()
        .as_u16()
}

#[tokio::test]
async fn serves_the_shared_items_and_nothing_else() {
    let root = folder();
    let shares = LanShares::default();
    let share = shared(&shares, &root).await;

    let index = reqwest::get(&share.url).await.expect("index");
    let index = index.text().await.expect("text");
    assert!(index.contains("a &lt;b&gt;.txt"), "{index}");
    assert!(index.contains("photos.zip"), "{index}");
    assert!(!index.contains("secret"), "{index}");

    let file = reqwest::get(format!("{}0", share.url)).await.expect("file");
    assert_eq!(file.headers()["content-length"], "5");
    assert_eq!(file.text().await.expect("text"), "hello");

    for other in ["2", "secret.txt", "..%2Fsecret.txt", "0/../../secret.txt"] {
        assert_ne!(
            status(format!("{}{other}", share.url)).await,
            200,
            "{other}"
        );
    }
    let (start, token) = share
        .url
        .trim_end_matches('/')
        .rsplit_once('/')
        .expect("token");
    assert_eq!(token.len(), 32);
    assert_eq!(status(format!("{start}/{}/", "0".repeat(32))).await, 404);
    assert_eq!(status(format!("{start}/{}/0", &token[..31])).await, 404);
    assert!(share.qr_svg.contains("<svg"), "{}", share.qr_svg);
}

#[tokio::test]
async fn a_folder_arrives_as_a_zip_without_its_links() {
    let root = folder();
    let shares = LanShares::default();
    let share = shared(&shares, &root).await;

    let bytes = reqwest::get(format!("{}1", share.url))
        .await
        .expect("zip")
        .bytes()
        .await
        .expect("bytes");
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("a zip");
    let names: Vec<String> = zip
        .file_names()
        .map(|name| name.expect("a name").into_owned())
        .collect();
    assert!(!names.iter().any(|name| name.contains("link")), "{names:?}");
    let mut text = String::new();
    zip.by_name("photos/deep/one.txt")
        .expect("the file")
        .read_to_string(&mut text)
        .expect("text");
    assert_eq!(text, "one");
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_that_cannot_be_read_whole_is_not_a_finished_download() {
    use std::os::unix::fs::PermissionsExt as _;

    let root = folder();
    let locked = root.path().join("photos/deep/one.txt");
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).expect("lock");
    if std::fs::File::open(&locked).is_ok() {
        return; // Running as root, which reads anything.
    }
    let shares = LanShares::default();
    let share = shared(&shares, &root).await;

    let response = reqwest::get(format!("{}1", share.url)).await;

    let whole = match response {
        Ok(response) => response.bytes().await.is_ok(),
        Err(_) => false,
    };
    assert!(!whole);
}

#[tokio::test]
async fn a_stopped_or_expired_share_is_gone() {
    let root = folder();
    let shares = LanShares::default();
    let stopped = shared(&shares, &root).await;
    let brief = shares
        .start_on(
            LOOPBACK,
            vec![root.path().join("secret.txt")],
            Duration::from_millis(100),
        )
        .await
        .expect("a share");

    shares.stop(stopped.id);
    tokio::time::sleep(Duration::from_millis(400)).await;

    for share in [stopped, brief] {
        let answer = reqwest::get(format!("{}0", share.url)).await;
        assert!(
            answer.map_or(true, |response| response.status().as_u16() == 404),
            "{}",
            share.url
        );
    }
    assert!(shares.list().is_empty());
}

#[tokio::test]
async fn refuses_what_cannot_be_shared() {
    let root = folder();
    let shares = LanShares::default();
    let file = root.path().join("secret.txt");
    for (paths, lifetime) in [
        (vec![], MINUTE),
        (vec![root.path().join("missing")], MINUTE),
        (vec![file.clone()], Duration::ZERO),
        (vec![file.clone()], MINUTE * 60 * 24),
    ] {
        assert!(shares.start_on(LOOPBACK, paths, lifetime).await.is_err());
    }
    #[cfg(unix)]
    assert!(
        shares
            .start_on(LOOPBACK, vec![root.path().join("photos/link.txt")], MINUTE)
            .await
            .is_err()
    );
}
