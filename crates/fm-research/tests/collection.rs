//! Collections on disk: updating, recovering and changing the layout.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use sendril_research::{
    Channel, ChannelDetails, Collection, CollectionSettings, CollectionWriter, Layout, RecordType,
    ResearchError, ResearchRecord, SourceKind, SourceRef, SourceState,
};

fn video(id: &str, channel: &str) -> ResearchRecord {
    let mut record = ResearchRecord::with_source_id(
        RecordType::YoutubeCaptions,
        id,
        format!("https://www.youtube.com/watch?v={id}"),
        format!("tekst van {id}"),
    );
    record.channel = Some(Channel {
        name: channel.to_owned(),
        title: Some(format!("Kanaal {channel}")),
        kind: Some("youtube".to_owned()),
    });
    record
}

fn comment(id: &str, video: &str, text: &str, channel: &str) -> ResearchRecord {
    let mut record = ResearchRecord::with_source_id(
        RecordType::YoutubeComment,
        id,
        format!("https://www.youtube.com/watch?v={video}&lc={id}"),
        text,
    );
    record.channel = Some(Channel {
        name: channel.to_owned(),
        title: None,
        kind: Some("youtube".to_owned()),
    });
    record.parent_id = Some(ResearchRecord::id_of(RecordType::YoutubeCaptions, video));
    record
}

fn combined() -> CollectionSettings {
    CollectionSettings {
        layout: Layout::Combined,
        ..CollectionSettings::default()
    }
}

/// Every line of every research file, sorted.
fn lines(folder: &Path) -> Vec<String> {
    let mut lines: Vec<String> = Collection::open(folder)
        .expect("collection")
        .files()
        .expect("files")
        .iter()
        .flat_map(|path| {
            fs::read_to_string(path)
                .expect("text")
                .lines()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .collect();
    lines.sort();
    lines
}

fn names(folder: &Path) -> Vec<String> {
    Collection::open(folder)
        .expect("collection")
        .files()
        .expect("files")
        .iter()
        .map(|path| {
            path.file_name()
                .expect("name")
                .to_string_lossy()
                .into_owned()
        })
        .collect()
}

#[test]
fn an_update_adds_only_what_is_new_and_leaves_the_rest_as_it_was() {
    let folder = tempfile::tempdir().expect("folder");
    // Two channels, mixed and out of order.
    let first = [
        video("aaaaaaaaaaa", "UC1"),
        video("bbbbbbbbbbb", "UC2"),
        comment("c1", "aaaaaaaaaaa", "Mooi!", "UC1"),
        // Another person's equal comment is another item.
        comment("c2", "aaaaaaaaaaa", "Mooi!", "UC1"),
        video("aaaaaaaaaaa", "UC1"),
    ];
    let mut writer =
        CollectionWriter::create(folder.path(), CollectionSettings::default()).expect("create");
    let report = writer.append(&first).expect("append");
    assert_eq!((report.new, report.known, report.files.len()), (4, 1, 2));
    drop(writer);
    assert_eq!(
        names(folder.path()),
        [
            "youtube-kanaal-uc1-UC1.jsonl",
            "youtube-kanaal-uc2-UC2.jsonl"
        ]
    );
    let grows = folder.path().join("youtube-kanaal-uc1-UC1.jsonl");
    let stays = folder.path().join("youtube-kanaal-uc2-UC2.jsonl");
    let old = fs::read(&grows).expect("old");
    let old_time = fs::metadata(&stays)
        .and_then(|m| m.modified())
        .expect("time");

    let mut writer = CollectionWriter::open(folder.path()).expect("open");
    let report = writer
        .append(&[
            video("bbbbbbbbbbb", "UC2"),
            video("ccccccccccc", "UC1"),
            comment("c2", "aaaaaaaaaaa", "Mooi!", "UC1"),
        ])
        .expect("append");
    assert_eq!((report.new, report.known), (1, 2));
    assert_eq!(report.files, std::slice::from_ref(&grows));
    let new = fs::read(&grows).expect("new");
    assert!(new.starts_with(&old) && new.len() > old.len());
    assert_eq!(
        fs::metadata(&stays)
            .and_then(|m| m.modified())
            .expect("time"),
        old_time
    );

    // Nothing new: no file is touched.
    let report = writer.append(&first).expect("append");
    assert_eq!((report.new, report.files.len()), (0, 0));
    assert_eq!(fs::read(&grows).expect("same"), new);
}

#[test]
fn a_lost_state_file_causes_no_duplicates() {
    let folder = tempfile::tempdir().expect("folder");
    let records = [video("aaaaaaaaaaa", "UC1"), video("bbbbbbbbbbb", "UC2")];
    CollectionWriter::create(folder.path(), CollectionSettings::default())
        .and_then(|mut writer| writer.append(&records))
        .expect("first run");
    fs::remove_file(folder.path().join("collection.json")).expect("lose it");
    assert!(matches!(
        CollectionWriter::open(folder.path()),
        Err(ResearchError::NotACollection(_))
    ));
    let mut writer =
        CollectionWriter::create(folder.path(), CollectionSettings::default()).expect("again");
    let report = writer.append(&records).expect("append");
    assert_eq!((report.new, report.known), (0, 2));
}

#[test]
fn an_export_of_another_program_is_updated_in_place() {
    let folder = tempfile::tempdir().expect("folder");
    let export = concat!(
        r#"{"id":"f9d5704d","type":"youtube_captions","title":"T","url":"https://www.youtube.com/watch?v=aaaaaaaaaaa","text":"oud","summary":null,"channel":{"name":"UC1","title":"K","desc":"lang"},"pub_date":1}"#,
        "\n",
        r#"{"id":"b97f1da3","type":"youtube_comment","url":"https://www.youtube.com/watch?v=aaaaaaaaaaa","text":"Mooi!","channel":{"name":"UC1"}}"#,
        "\n",
        r#"{"id":"77","type":"telegram_post","url":"https://t.me/s/nieuws/12","text":"post"}"#,
        "\n",
        r#"{"id":"78","type":"web_article","url":"https://news.example/a?utm_source=x","text":"stuk"}"#,
        "\nnot json\n[1,2]\n",
    );
    fs::write(folder.path().join("export.jsonl"), export).expect("export");
    let settings = CollectionSettings {
        file: Some("export.jsonl".to_owned()),
        ..combined()
    };
    let mut writer = CollectionWriter::create(folder.path(), settings).expect("create");
    let report = writer
        .append(&[
            video("aaaaaaaaaaa", "UC1"),
            comment("c1", "aaaaaaaaaaa", "Mooi!", "UC1"),
            ResearchRecord::with_source_id(
                RecordType::TelegramPost,
                "nieuws/12",
                "https://t.me/nieuws/12",
                "bewerkte post",
            ),
            ResearchRecord::article("https://news.example/a", "stuk"),
            comment("c9", "aaaaaaaaaaa", "Nieuw", "UC1"),
        ])
        .expect("append");
    assert_eq!((report.new, report.known), (1, 4));
    let text = fs::read_to_string(folder.path().join("export.jsonl")).expect("text");
    assert!(text.starts_with(export));
    assert_eq!(text.lines().count(), 7);
    assert_eq!(names(folder.path()), ["export.jsonl"]);
}

#[test]
fn an_interrupted_last_record_is_removed_or_completed() {
    for (tail, kept) in [
        // Cut inside a record; the part that is gone is collected again.
        (
            r#"{"format":"research/1","id":"youtube_captions:bbbbbbbbbbb","te"#,
            false,
        ),
        // Whole, only its newline is missing.
        (
            r#"{"format":"research/1","id":"youtube_captions:bbbbbbbbbbb","type":"youtube_captions","text":"x","url":"u"}"#,
            true,
        ),
    ] {
        let folder = tempfile::tempdir().expect("folder");
        let path = folder.path().join("records.jsonl");
        let mut writer = CollectionWriter::create(folder.path(), combined()).expect("create");
        writer.append(&[video("aaaaaaaaaaa", "UC1")]).expect("one");
        drop(writer);
        let whole = fs::read_to_string(&path).expect("whole");
        fs::write(&path, format!("{whole}{tail}")).expect("interrupt");

        let mut writer = CollectionWriter::open(folder.path()).expect("open");
        // Opening alone changes nothing.
        assert!(fs::read_to_string(&path).expect("text").ends_with(tail));
        let report = writer
            .append(&[video("bbbbbbbbbbb", "UC1"), video("ccccccccccc", "UC1")])
            .expect("append");
        assert_eq!(report.new, if kept { 1 } else { 2 });
        assert_eq!(report.repaired, std::slice::from_ref(&path));
        let text = fs::read_to_string(&path).expect("text");
        assert!(text.starts_with(&whole));
        let ids: Vec<String> = text
            .lines()
            .map(|line| {
                serde_json::from_str::<serde_json::Value>(line).expect("json")["id"]
                    .as_str()
                    .expect("id")
                    .to_owned()
            })
            .collect();
        assert_eq!(
            ids,
            [
                "youtube_captions:aaaaaaaaaaa",
                "youtube_captions:bbbbbbbbbbb",
                "youtube_captions:ccccccccccc"
            ]
        );
    }
}

#[test]
fn only_one_run_updates_a_folder_at_a_time() {
    let folder = tempfile::tempdir().expect("folder");
    let writer = CollectionWriter::create(folder.path(), combined()).expect("create");
    assert!(matches!(
        CollectionWriter::open(folder.path()),
        Err(ResearchError::Busy(_))
    ));
    Collection::open(folder.path()).expect("reading is fine");
    drop(writer);
    CollectionWriter::open(folder.path()).expect("free again");
    assert!(matches!(
        CollectionWriter::create(folder.path(), combined()),
        Err(ResearchError::AlreadyExists(_))
    ));
}

#[test]
fn the_layout_changes_both_ways_without_losing_or_doubling_records() {
    let folder = tempfile::tempdir().expect("folder");
    fs::write(
        folder.path().join("old.jsonl"),
        concat!(
            r#"{"id":"1","type":"youtube_captions","url":"https://youtu.be/ddddddddddd","text":"oud","extra":{"b":1,"a":[2]},"channel":{"name":"UC2","title":"Twee"}}"#,
            "\r\nnot json"
        ),
    )
    .expect("old");
    fs::write(folder.path().join("log.jsonl"), "{\"level\":\"info\"}\n").expect("unrelated");
    let mut writer =
        CollectionWriter::create(folder.path(), CollectionSettings::default()).expect("create");
    writer
        .append(&[
            video("aaaaaaaaaaa", "UC1"),
            video("bbbbbbbbbbb", "UC2"),
            comment("c1", "aaaaaaaaaaa", "Mooi!", "UC1"),
            ResearchRecord::article("https://news.example/a", "stuk"),
        ])
        .expect("append");
    let before: BTreeSet<String> = lines(folder.path()).into_iter().collect();
    assert_eq!(before.len(), 7);

    let report = writer.convert_layout(Layout::Combined).expect("combine");
    assert_eq!(report.records, 6);
    assert_eq!(names(folder.path()), ["log.jsonl", "records.jsonl"]);
    assert_eq!(lines(folder.path()).len(), 7);
    assert_eq!(
        lines(folder.path()).into_iter().collect::<BTreeSet<_>>(),
        before
    );
    assert_eq!(
        Collection::open(folder.path())
            .expect("open")
            .settings()
            .layout,
        Layout::Combined
    );

    // As after an interruption: a part is there twice.
    fs::copy(
        folder.path().join("records.jsonl"),
        folder.path().join("youtube-UC1.jsonl"),
    )
    .expect("copy");
    writer.convert_layout(Layout::PerSource).expect("split");
    assert_eq!(lines(folder.path()).len(), 7);
    assert_eq!(
        lines(folder.path()).into_iter().collect::<BTreeSet<_>>(),
        before
    );
    assert_eq!(
        names(folder.path()),
        [
            "log.jsonl",
            "other.jsonl",
            "web-unknown.jsonl",
            "youtube-kanaal-uc1-UC1.jsonl",
            "youtube-twee-UC2.jsonl"
        ]
    );
    let report = writer
        .append(&[video("aaaaaaaaaaa", "UC1")])
        .expect("append");
    assert_eq!(report.known, 1);
}

#[test]
fn sources_and_channels_are_remembered() {
    let folder = tempfile::tempdir().expect("folder");
    let source = SourceRef {
        kind: SourceKind::Youtube,
        address: "https://www.youtube.com/@JornLuka".to_owned(),
    };
    let state = SourceState {
        source: source.clone(),
        covered_from: Some(10),
        last_complete: Some(20),
    };
    let details = ChannelDetails {
        title: Some("Jorn Luka".to_owned()),
        subscribers: Some(119_000),
        ..ChannelDetails::default()
    };
    let mut writer = CollectionWriter::create(folder.path(), combined()).expect("create");
    writer
        .set_source(SourceState {
            covered_from: None,
            last_complete: None,
            ..state.clone()
        })
        .expect("add");
    writer.set_source(state.clone()).expect("change");
    writer
        .set_channel(SourceKind::Youtube, "UC1", details.clone())
        .expect("channel");
    writer
        .set_wanted(vec!["nl".to_owned()], true)
        .expect("wanted");

    let read = Collection::open(folder.path()).expect("open");
    assert_eq!(read.sources(), [state]);
    assert_eq!(read.channel(SourceKind::Youtube, "UC1"), Some(&details));
    assert_eq!(read.settings().languages, ["nl"]);
    assert!(read.settings().comments);

    assert!(writer.remove_source(&source).expect("remove"));
    assert!(!writer.remove_source(&source).expect("gone"));
}

#[test]
fn files_outside_the_folder_and_newer_formats_are_refused() {
    let folder = tempfile::tempdir().expect("folder");
    for file in ["../x.jsonl", "a\\x.jsonl", "C:x.jsonl", "records.txt", ""] {
        let settings = CollectionSettings {
            file: Some(file.to_owned()),
            ..combined()
        };
        assert!(
            matches!(
                CollectionWriter::create(folder.path(), settings),
                Err(ResearchError::BadSetting(_))
            ),
            "{file}"
        );
    }
    fs::write(
        folder.path().join("collection.json"),
        r#"{"format":"research-collection/9"}"#,
    )
    .expect("newer");
    assert!(matches!(
        Collection::open(folder.path()),
        Err(ResearchError::BadState { .. })
    ));
}

#[cfg(unix)]
#[test]
fn a_link_is_not_written_through() {
    let folder = tempfile::tempdir().expect("folder");
    let outside = tempfile::NamedTempFile::new().expect("outside");
    std::os::unix::fs::symlink(outside.path(), folder.path().join("records.jsonl")).expect("link");
    let mut writer = CollectionWriter::create(folder.path(), combined()).expect("create");
    assert!(matches!(
        writer.append(&[video("aaaaaaaaaaa", "UC1")]),
        Err(ResearchError::SymbolicLink(_))
    ));
    assert_eq!(fs::read(outside.path()).expect("outside"), b"");
}

/// `RESEARCH_EXPORT=/some/export.jsonl cargo test --release -p sendril-research -- --ignored`:
/// how long it takes to open a large export.
#[test]
#[ignore = "needs a large export"]
fn a_large_export_opens() {
    let path = std::env::var("RESEARCH_EXPORT").expect("RESEARCH_EXPORT");
    let folder = tempfile::tempdir().expect("folder");
    fs::copy(path, folder.path().join("records.jsonl")).expect("copy");
    let start = std::time::Instant::now();
    CollectionWriter::create(folder.path(), combined()).expect("create");
    eprintln!("opened in {:?}", start.elapsed());
}
