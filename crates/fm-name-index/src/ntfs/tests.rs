use std::io;

use tokio_util::sync::CancellationToken;

use super::mft::{self, Link, ROOT, Record};
use super::protocol::{self, Answer, Query};
use super::tree::{NoAnswer, VolumeTree};
use super::usn;

/// A resident attribute as NTFS lays it out.
fn attribute(kind: u32, value: &[u8]) -> Vec<u8> {
    let length = (24 + value.len()).next_multiple_of(8);
    let mut attribute = vec![0; length];
    attribute[0..4].copy_from_slice(&kind.to_le_bytes());
    attribute[4..8].copy_from_slice(&(length as u32).to_le_bytes());
    attribute[16..20].copy_from_slice(&(value.len() as u32).to_le_bytes());
    attribute[20..22].copy_from_slice(&24_u16.to_le_bytes());
    attribute[24..24 + value.len()].copy_from_slice(value);
    attribute
}

fn file_name(parent: u64, name: &str, namespace: u8) -> Vec<u8> {
    let units: Vec<u16> = name.encode_utf16().collect();
    let mut value = vec![0; 66];
    // With a sequence number, which is not part of the record number.
    value[0..8].copy_from_slice(&(parent | 7 << 48).to_le_bytes());
    value[64] = units.len() as u8;
    value[65] = namespace;
    value.extend(units.into_iter().flat_map(u16::to_le_bytes));
    attribute(0x30, &value)
}

fn file_record(flags: u16, base: u64, attributes: &[Vec<u8>]) -> Vec<u8> {
    let mut record = vec![0; 56];
    record[0..4].copy_from_slice(b"FILE");
    record[20..22].copy_from_slice(&56_u16.to_le_bytes());
    record[22..24].copy_from_slice(&flags.to_le_bytes());
    record[32..40].copy_from_slice(&base.to_le_bytes());
    record.extend(attributes.concat());
    record.extend(u32::MAX.to_le_bytes());
    record.resize(1024, 0);
    record
}

fn link(parent: u64, name: &str) -> Link {
    Link {
        parent,
        name: name.into(),
    }
}

fn file(links: &[(u64, &str)]) -> Record {
    Record {
        links: links
            .iter()
            .map(|&(parent, name)| link(parent, name))
            .collect(),
        ..Record::default()
    }
}

fn folder(parent: u64, name: &str) -> Record {
    Record {
        directory: true,
        ..file(&[(parent, name)])
    }
}

#[test]
fn a_record_gives_every_name_but_the_short_alias() {
    let mut entry = vec![0; 32];
    entry[4..6].copy_from_slice(&32_u16.to_le_bytes());
    entry[16..24].copy_from_slice(&(40_u64 | 3 << 48).to_le_bytes());
    let bytes = file_record(
        1,
        0,
        &[
            attribute(0x20, &entry),
            file_name(5, "Grüße.txt", 1),
            file_name(5, "GRE~1.TXT", 2),
            file_name(21, "link.txt", 0),
        ],
    );

    let found = mft::record(&bytes).expect("parse").expect("in use");

    assert_eq!(found.links, [link(5, "Grüße.txt"), link(21, "link.txt")]);
    assert_eq!(found.extensions, [40]);
    assert!(found.base.is_none() && !found.directory && !found.partial);
}

#[test]
fn unused_records_say_nothing_and_damaged_ones_are_refused() {
    let named = file_record(3, 0, &[file_name(5, "a", 1)]);
    assert_eq!(mft::record(&file_record(0, 0, &[])), Ok(None));
    assert!(mft::record(&named[..80]).is_err());
    assert!(mft::record(&[0; 1024]).is_err());
    let mut endless = named;
    endless[60..64].copy_from_slice(&0_u32.to_le_bytes());
    assert!(mft::record(&endless).is_err());
}

#[test]
fn the_journal_says_which_files_changed() {
    let mut record = vec![0; 64];
    record[0..4].copy_from_slice(&64_u32.to_le_bytes());
    record[4..6].copy_from_slice(&2_u16.to_le_bytes());
    record[8..16].copy_from_slice(&(22_u64 | 9 << 48).to_le_bytes());
    let mut buffer = 4711_u64.to_le_bytes().to_vec();
    buffer.extend(&record);

    assert_eq!(usn::changed(&buffer), Ok((4711, vec![22])));
    assert!(usn::changed(&buffer[..40]).is_err());
    buffer[12] = 3;
    assert!(usn::changed(&buffer).is_err());
}

fn tree() -> VolumeTree {
    let mut tree = VolumeTree::default();
    for (number, record) in [
        (20, folder(ROOT, "Users")),
        (21, folder(20, "me")),
        (22, file(&[(21, "Report.txt")])),
        (23, file(&[(ROOT, "report-elsewhere.txt")])),
        (6, file(&[(ROOT, "$report-system")])),
        (24, file(&[(999, "report-orphan.txt")])),
    ] {
        tree.add(number, record);
    }
    tree
}

fn search(
    tree: &VolumeTree,
    folder: &[&str],
    case_sensitive: bool,
) -> Result<Vec<String>, NoAnswer> {
    let mut paths: Vec<String> = tree
        .search(
            folder,
            "report",
            case_sensitive,
            10,
            &CancellationToken::new(),
        )?
        .into_iter()
        .map(|names| names.join("/"))
        .collect();
    paths.sort();
    Ok(paths)
}

/// A volume's records, read as `FSCTL_GET_NTFS_FILE_RECORD` hands them out.
fn volume(records: Vec<(u64, Record)>) -> impl FnMut(u64) -> io::Result<(u64, Option<Record>)> {
    let mut records: std::collections::BTreeMap<u64, Record> = records.into_iter().collect();
    move |at| {
        let found = records.range(..=at).next_back().map(|(&number, _)| number);
        Ok(found.map_or((0, None), |number| (number, records.remove(&number))))
    }
}

#[test]
fn listing_takes_names_from_every_record_of_a_file() {
    let mut tree = VolumeTree::default();
    let continuation = Record {
        base: Some(30),
        ..file(&[(ROOT, "report-second-link")])
    };
    tree.list(
        100,
        volume(vec![
            (30, file(&[(ROOT, "report-first-link")])),
            (90, continuation),
        ]),
    )
    .expect("list");

    assert_eq!(
        search(&tree, &[], false).expect("answer"),
        ["report-first-link", "report-second-link"]
    );
}

#[test]
fn a_search_stays_below_its_folder() {
    let tree = tree();

    assert_eq!(
        search(&tree, &["users"], false).expect("answer"),
        ["Users/me/Report.txt"]
    );
    assert_eq!(
        search(&tree, &[], false).expect("answer"),
        ["Users/me/Report.txt", "report-elsewhere.txt"]
    );
    assert_eq!(
        search(&tree, &["Users"], true).expect("answer"),
        Vec::<String>::new()
    );
    assert_eq!(
        search(&tree, &["nowhere"], false),
        Err(NoAnswer::UnknownFolder)
    );
}

#[test]
fn a_changed_file_is_read_again() {
    let mut tree = tree();
    // The folder moved: its file comes along.
    tree.refresh(21, volume(vec![(21, folder(ROOT, "moved"))]))
        .expect("refresh");
    assert_eq!(
        search(&tree, &["moved"], false).expect("answer"),
        ["moved/Report.txt"]
    );

    // A second link, then both gone.
    let linked = file(&[(21, "Report.txt"), (ROOT, "report-link")]);
    tree.refresh(22, volume(vec![(22, linked)]))
        .expect("refresh");
    assert_eq!(search(&tree, &[], false).expect("answer").len(), 3);
    tree.refresh(22, volume(vec![(20, folder(ROOT, "Users"))]))
        .expect("refresh");
    assert_eq!(
        search(&tree, &[], false).expect("answer"),
        ["report-elsewhere.txt"]
    );
}

#[test]
fn more_matches_than_allowed_is_no_answer() {
    let tree = tree();

    assert_eq!(
        tree.search(&[], "report", false, 1, &CancellationToken::new()),
        Err(NoAnswer::TooMany)
    );
}

#[test]
fn a_message_comes_back_as_sent_and_a_long_one_is_refused() {
    let query = Query {
        folder: r"C:\code".to_owned(),
        name: "report".to_owned(),
        case_sensitive: false,
    };
    let mut wire = Vec::new();
    protocol::write(&mut wire, &query).expect("write");

    let back: Query = protocol::read(&mut wire.as_slice(), protocol::MAX_QUERY).expect("read");
    assert_eq!(back, query);
    assert!(protocol::read::<Query>(&mut wire.as_slice(), 4).is_err());
}

#[test]
fn an_answer_comes_back_as_sent() {
    let answer = Answer {
        paths: Some(vec![r"C:\code\report.txt".to_owned()]),
    };
    let mut wire = Vec::new();
    protocol::write(&mut wire, &answer).expect("write");

    let back: Answer = protocol::read(&mut wire.as_slice(), protocol::MAX_ANSWER).expect("read");
    assert_eq!(back, answer);
}

/// Listing a volume needs an elevated process, as CI's Windows runner is; elsewhere this does
/// nothing.
#[cfg(windows)]
#[test]
fn the_service_finds_files_and_follows_the_journal() {
    use std::time::{Duration, Instant};

    use fm_search_acceleration::{
        LocalPathReference, SearchAcceleration, SearchAccelerationRequest, SearchAccelerationScope,
    };

    if std::fs::File::open(r"\\.\C:").is_err() {
        eprintln!("not elevated: skipped");
        return;
    }
    let pipe = format!(r"\\.\pipe\procyon-name-test-{}", std::process::id());
    let user = super::windows::current_user_sid().expect("sid");
    let served = pipe.clone();
    std::thread::spawn(move || super::server::serve(&served, &user).expect("serve"));

    let folder = tempfile::tempdir().expect("folder");
    let client = super::ServiceAccelerator::on(pipe);
    let request = SearchAccelerationRequest {
        root: LocalPathReference::new(folder.path()).expect("absolute"),
        name: "zebra".to_owned(),
        case_sensitive: false,
        scope: SearchAccelerationScope::RecursiveDirectory,
    };
    let found = |wanted: usize| {
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            let results = client.search(&request, &CancellationToken::new());
            if results.as_ref().is_ok_and(|found| found.len() == wanted) {
                return;
            }
            assert!(Instant::now() < deadline, "{results:?}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };

    std::fs::write(folder.path().join("zebra-1.txt"), b"x").expect("file");
    found(1);
    std::fs::write(folder.path().join("zebra-2.txt"), b"x").expect("file");
    found(2);
    std::fs::hard_link(
        folder.path().join("zebra-2.txt"),
        folder.path().join("zebra-3.txt"),
    )
    .expect("hard link");
    found(3);
    std::fs::remove_file(folder.path().join("zebra-1.txt")).expect("remove");
    found(2);
}
