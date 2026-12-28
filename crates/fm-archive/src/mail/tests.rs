use std::io::Write as _;

use super::*;

pub(crate) const EML: &str = concat!(
    "From: =?utf-8?q?Ren=C3=A9e?= <renee@example.com>\r\n",
    "To: Bo <bo@example.com>, team@example.com\r\n",
    "Cc: copy@example.com\r\n",
    "Subject: =?utf-8?b?UXVhcnRlcmx5IHJlcG9ydA==?=\r\n",
    "Date: Tue, 1 Dec 2026 10:30:00 +0100\r\n",
    "MIME-Version: 1.0\r\n",
    "Content-Type: multipart/mixed; boundary=\"outer\"\r\n",
    "\r\n",
    "--outer\r\n",
    "Content-Type: multipart/alternative; boundary=inner\r\n",
    "\r\n",
    "--inner\r\n",
    "Content-Type: text/plain; charset=iso-8859-1\r\n",
    "Content-Transfer-Encoding: quoted-printable\r\n",
    "\r\n",
    "Caf=E9 numbers attached.\r\n",
    "--inner\r\n",
    "Content-Type: text/html; charset=utf-8\r\n",
    "\r\n",
    "<p>Numbers <img src=\"cid:chart\"></p>\r\n",
    "--inner--\r\n",
    "--outer\r\n",
    "Content-Type: image/png\r\n",
    "Content-ID: <chart>\r\n",
    "Content-Transfer-Encoding: base64\r\n",
    "\r\n",
    "iVBORw0K\r\n",
    "--outer\r\n",
    "Content-Type: text/csv; name=ignored.csv\r\n",
    "Content-Disposition: attachment; filename=\"../../etc/figures.csv\"\r\n",
    "\r\n",
    "a,b\r\n1,2\r\n",
    "--outer\r\n",
    "Content-Type: message/rfc822\r\n",
    "\r\n",
    "Subject: Earlier\r\n\r\nold text\r\n",
    "--outer--\r\n",
);

#[test]
fn reads_headers_bodies_and_attachments_of_a_mime_message() {
    let mail = read_mail(EML.as_bytes()).expect("mail");
    assert_eq!(mail.subject.as_deref(), Some("Quarterly report"));
    assert_eq!(mail.from.as_deref(), Some("Renée <renee@example.com>"));
    assert_eq!(
        mail.to.as_deref(),
        Some("Bo <bo@example.com>, team@example.com")
    );
    assert_eq!(mail.cc.as_deref(), Some("copy@example.com"));
    assert_eq!(
        mail.date.map(|date| date.to_rfc3339()).as_deref(),
        Some("2026-12-01T09:30:00+00:00")
    );
    assert_eq!(mail.text.as_deref(), Some("Café numbers attached."));
    assert!(
        mail.html
            .as_deref()
            .is_some_and(|html| html.contains("cid:chart"))
    );
    let names: Vec<&str> = mail
        .attachments
        .iter()
        .map(|item| item.name.as_str())
        .collect();
    assert_eq!(names, ["image.png", "figures.csv", "Earlier.eml"]);
    assert_eq!(mail.attachments[0].content_id.as_deref(), Some("chart"));
    assert_eq!(mail.attachments[0].data, b"\x89PNG\r\n");
    assert_eq!(mail.attachments[1].data, b"a,b\r\n1,2");
}

#[test]
fn attachment_names_cannot_leave_their_folder_or_repeat() {
    for (given, expected) in [
        ("../../a.txt", "a.txt"),
        ("C:\\Windows\\evil.exe", "evil.exe"),
        ("..", "attachment"),
        ("", "attachment"),
        ("a!b#c?.txt", "a_b_c_.txt"),
        ("CON.txt", "_CON.txt"),
        ("com1", "_com1"),
        ("gpj\u{202e}.exe", "gpj_.exe"),
        (".hidden. ", "hidden"),
    ] {
        assert_eq!(safe_name(given), expected, "{given}");
    }
    let long = format!("{}.pdf", "é".repeat(300));
    let cut = safe_name(&long);
    assert!(cut.len() <= MAX_NAME_BYTES && cut.ends_with(".pdf"));
    let mut taken = HashSet::new();
    assert_eq!(unique_name("a.txt", &mut taken), "a.txt");
    assert_eq!(unique_name("A.txt", &mut taken), "A (2).txt");
}

#[test]
fn hostile_nesting_and_part_counts_are_bounded() {
    let nested = "Content-Type: message/rfc822\n\n".repeat(200_000);
    let _ = read_mail(format!("Subject: x\n{nested}").as_bytes());

    let mut multipart = String::from("Subject: x\n");
    for depth in 0..50_000 {
        multipart += &format!("Content-Type: multipart/mixed; boundary=b{depth}\n\n--b{depth}\n");
    }
    let mail = read_mail(multipart.as_bytes()).expect("mail");
    assert!(mail.attachments.len() <= 1);

    let many = format!(
        "Subject: x\nContent-Type: multipart/mixed; boundary=b\n\n{}",
        "--b\n\nx\n".repeat(5_000)
    );
    let mail = read_mail(many.as_bytes()).expect("mail");
    assert!(mail.attachments.len() <= MAX_PARTS && mail.truncated);
}

#[test]
fn other_files_are_not_mail() {
    assert_eq!(read_mail(b"just some notes\n"), Err(MailError::NotMail));
    assert_eq!(read_mail(b""), Err(MailError::NotMail));
    assert_eq!(read_mail(MSG_MAGIC), Err(MailError::NotMail));
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// A small Outlook item with one attachment.
pub(crate) fn msg_fixture() -> Vec<u8> {
    let mut file =
        cfb::CompoundFile::create(std::io::Cursor::new(Vec::new())).expect("compound file");
    let write =
        |file: &mut cfb::CompoundFile<std::io::Cursor<Vec<u8>>>, path: &str, bytes: &[u8]| {
            file.create_stream(path)
                .expect("stream")
                .write_all(bytes)
                .expect("write");
        };
    let mut properties = vec![0; 32];
    properties.extend(0x0039_0040_u32.to_le_bytes());
    properties.extend([0; 4]);
    // 2026-12-01T09:30:00Z as a FILETIME.
    let ticks: u64 = (11_644_473_600 + 1_796_117_400) * 10_000_000;
    properties.extend(ticks.to_le_bytes());
    write(&mut file, "/__properties_version1.0", &properties);
    for (property, text) in [
        ("0037", "Lunch on Friday"),
        ("0C1A", "Ada"),
        ("5D01", "ada@example.com"),
        ("0E04", "Bo"),
        ("1000", "See the menu."),
    ] {
        write(
            &mut file,
            &format!("/__substg1.0_{property}001F"),
            &utf16(text),
        );
    }
    write(&mut file, "/__substg1.0_10130102", b"<p>See the menu.</p>");
    let storage = "/__attach_version1.0_#00000000";
    file.create_storage(storage).expect("storage");
    write(
        &mut file,
        &format!("{storage}/__substg1.0_3707001F"),
        &utf16("..\\menu.txt"),
    );
    write(
        &mut file,
        &format!("{storage}/__substg1.0_37010102"),
        b"soup",
    );
    file.flush().expect("flush");
    file.into_inner().into_inner()
}

#[test]
fn reads_an_outlook_item() {
    let mail = read_mail(&msg_fixture()).expect("mail");
    assert_eq!(mail.subject.as_deref(), Some("Lunch on Friday"));
    assert_eq!(mail.from.as_deref(), Some("Ada <ada@example.com>"));
    assert_eq!(mail.to.as_deref(), Some("Bo"));
    assert_eq!(
        mail.date.map(|date| date.to_rfc3339()).as_deref(),
        Some("2026-12-01T09:30:00+00:00")
    );
    assert_eq!(mail.html.as_deref(), Some("<p>See the menu.</p>"));
    assert_eq!(mail.attachments[0].name, "menu.txt");
    assert_eq!(mail.attachments[0].data, b"soup");
}

#[test]
fn damaged_files_never_panic() {
    for original in [msg_fixture(), EML.as_bytes().to_vec()] {
        for position in 0..original.len() {
            let mut damaged = original.clone();
            damaged[position] ^= 0xff;
            let _ = read_mail(&damaged);
        }
        for length in (0..original.len()).step_by(7) {
            let _ = read_mail(&original[..length]);
        }
    }
}
