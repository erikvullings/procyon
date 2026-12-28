use super::*;

fn put16(bytes: &mut [u8], at: usize, value: u16) {
    bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn put64(bytes: &mut [u8], at: usize, value: u64) {
    bytes[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A 64-bit little-endian ELF with `.text` and the section name table.
fn elf_fixture() -> Vec<u8> {
    let names = b"\0.text\0.shstrtab\0";
    let mut bytes = vec![0; 64 + 32 + 3 * 64];
    bytes[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    put16(&mut bytes, 16, 2);
    put16(&mut bytes, 18, 183);
    put32(&mut bytes, 20, 1);
    put64(&mut bytes, 24, 0x1000);
    put64(&mut bytes, 40, 96);
    put16(&mut bytes, 52, 64);
    put16(&mut bytes, 58, 64);
    put16(&mut bytes, 60, 3);
    put16(&mut bytes, 62, 2);
    bytes[64..64 + names.len()].copy_from_slice(names);
    for (index, name, kind, offset, size) in [(1, 1, 1, 64, 4), (2, 7, 3, 64, names.len())] {
        let at = 96 + index * 64;
        put32(&mut bytes, at, name);
        put32(&mut bytes, at + 4, kind);
        put64(&mut bytes, at + 24, offset);
        put64(&mut bytes, at + 32, size as u64);
    }
    bytes
}

/// A 64-bit ARM Mach-O program with a build version and a code signature.
fn mach_fixture() -> Vec<u8> {
    let mut bytes = vec![0; 32 + 24 + 16 + 8];
    put32(&mut bytes, 0, 0xfeed_facf);
    put32(&mut bytes, 4, 0x0100_000c);
    put32(&mut bytes, 12, 2);
    put32(&mut bytes, 16, 2);
    put32(&mut bytes, 20, 40);
    put32(&mut bytes, 32, 0x32);
    put32(&mut bytes, 36, 24);
    put32(&mut bytes, 40, 1);
    put32(&mut bytes, 44, 0x000d_0100);
    put32(&mut bytes, 56, 0x1d);
    put32(&mut bytes, 60, 16);
    put32(&mut bytes, 64, 72);
    put32(&mut bytes, 68, 8);
    bytes
}

/// A 64-bit x86 DLL header without sections.
fn pe_fixture() -> Vec<u8> {
    let mut bytes = vec![0; 0x200];
    bytes[..2].copy_from_slice(b"MZ");
    put32(&mut bytes, 0x3c, 0x40);
    bytes[0x40..0x44].copy_from_slice(b"PE\0\0");
    put16(&mut bytes, 0x44, 0x8664);
    put16(&mut bytes, 0x54, 112 + 16 * 8);
    put16(&mut bytes, 0x56, 0x2022);
    put16(&mut bytes, 0x58, 0x20b);
    put32(&mut bytes, 0x58 + 32, 0x1000);
    put32(&mut bytes, 0x58 + 36, 0x200);
    put16(&mut bytes, 0x58 + 68, 3);
    put32(&mut bytes, 0x58 + 108, 16);
    bytes
}

fn fact(info: &ExecutableInfo, field: FactField) -> Option<&str> {
    info.facts
        .iter()
        .find(|(found, _)| *found == field)
        .map(|(_, value)| value.as_str())
}

#[test]
fn reads_elf_mach_o_and_pe_headers() {
    let elf = read_binary(&elf_fixture()).expect("ELF");
    assert_eq!(elf.format, "ELF 64-bit");
    assert_eq!(elf.kind, Some(BinaryKind::Executable));
    assert_eq!(elf.architectures[0].entry, Some(0x1000));
    assert_eq!(elf.architectures[0].sections[0].name, ".text");

    let mach = read_binary(&mach_fixture()).expect("Mach-O");
    assert_eq!(mach.architectures[0].name, "arm64");
    assert_eq!(mach.architectures[0].signed, Some(true));
    assert_eq!(fact(&mach, FactField::MinimumSystem), Some("13.1"));

    let pe = read_binary(&pe_fixture()).expect("PE");
    assert_eq!(pe.format, "PE32+");
    assert_eq!(pe.kind, Some(BinaryKind::Library));
    assert_eq!(pe.architectures[0].name, "x86-64");
    assert_eq!(pe.architectures[0].signed, Some(false));
    assert_eq!(fact(&pe, FactField::Subsystem), Some("Windows console"));
}

#[test]
fn refuses_other_files_and_java_classes() {
    for bytes in [&b"plain text"[..], b"", b"\xca\xfe\xba\xbe\0\0\0\x41more"] {
        assert_eq!(read_binary(bytes), Err(ExecutableError::Unreadable));
    }
}

const PLIST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>Widget</string>
<key>CFBundleIdentifier</key><string>com.example.widget</string>
<key>CFBundleShortVersionString</key><string>2.1</string>
<key>CFBundleExecutable</key><string>../../evil</string>
</dict></plist>"#;

#[test]
fn reads_a_property_list_without_following_a_path_in_it() {
    let bundle = read_info_plist(PLIST.as_bytes()).expect("plist");
    assert_eq!(fact(&bundle.info, FactField::Name), Some("Widget"));
    assert_eq!(fact(&bundle.info, FactField::Version), Some("2.1"));
    assert_eq!(bundle.executable, None);
}

#[test]
fn a_deeply_nested_or_huge_property_list_does_not_crash() {
    let depth = 17_000;
    let nested = format!(
        "<plist><dict><key>a</key>{}{}</dict></plist>",
        "<array>".repeat(depth),
        "</array>".repeat(depth)
    );
    let _ = read_info_plist(nested.as_bytes());
    assert!(read_info_plist(&vec![b' '; 1 << 20]).is_err());
}

fn chunk(kind: u16, header: u16, body: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend(kind.to_le_bytes());
    bytes.extend(header.to_le_bytes());
    bytes.extend(u32::try_from(8 + body.len()).expect("small").to_le_bytes());
    bytes.extend(body);
    bytes
}

/// A minimal compiled manifest: `manifest` with a package, version name and code.
fn manifest_fixture() -> Vec<u8> {
    let strings = [
        "manifest",
        "package",
        "versionName",
        "versionCode",
        "com.example.app",
        "1.4",
    ];
    let mut data = Vec::new();
    let mut offsets = Vec::new();
    for text in strings {
        offsets.extend(u32::try_from(data.len()).expect("small").to_le_bytes());
        data.extend(u16::try_from(text.len()).expect("small").to_le_bytes());
        data.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        data.extend([0, 0]);
    }
    let mut pool = Vec::new();
    for value in [6_u32, 0, 0, 28 + 24, 0] {
        pool.extend(value.to_le_bytes());
    }
    pool.extend(offsets);
    pool.extend(data);

    let mut element = Vec::new();
    for value in [0_u32, u32::MAX, u32::MAX, 0] {
        element.extend(value.to_le_bytes());
    }
    for value in [20_u16, 20, 3, 0, 0, 0] {
        element.extend(value.to_le_bytes());
    }
    for (name, kind, value) in [(1_u32, 3_u8, 4_u32), (2, 3, 5), (3, 0x10, 14)] {
        element.extend(u32::MAX.to_le_bytes());
        element.extend(name.to_le_bytes());
        element.extend(u32::MAX.to_le_bytes());
        element.extend([8, 0, 0, kind]);
        element.extend(value.to_le_bytes());
    }

    let mut body = chunk(0x0001, 28, &pool);
    body.extend(chunk(0x0102, 16, &element));
    chunk(0x0003, 8, &body)
}

#[test]
fn reads_a_compiled_android_manifest() {
    let info = read_android_manifest(&manifest_fixture()).expect("manifest");
    assert_eq!(fact(&info, FactField::Identifier), Some("com.example.app"));
    assert_eq!(fact(&info, FactField::Version), Some("1.4"));
    assert_eq!(fact(&info, FactField::Build), Some("14"));
}

#[test]
fn damaged_files_never_panic() {
    // The test binary itself is a real file of this platform.
    let own = std::fs::read(std::env::current_exe().expect("path")).expect("read");
    for length in [64, 4096, 100_000, own.len() / 2] {
        let _ = read_binary(&own[..length.min(own.len())]);
    }
    for original in [
        elf_fixture(),
        mach_fixture(),
        pe_fixture(),
        manifest_fixture(),
    ] {
        for position in 0..original.len() {
            for value in [0x00, 0x7f, 0xff] {
                let mut damaged = original.clone();
                damaged[position] = value;
                let _ = read_binary(&damaged);
                let _ = read_android_manifest(&damaged);
            }
        }
    }
}

/// A binary property list: a dictionary whose one value is `objects[0]`, which may refer to the
/// objects after it (numbered from 2).
fn binary_plist(objects: &[Vec<u8>]) -> Vec<u8> {
    let mut all = vec![vec![0xd1, 1, 2], vec![0x51, b'k']];
    all.extend_from_slice(objects);
    let mut bytes = b"bplist00".to_vec();
    let mut offsets = Vec::new();
    for object in all {
        offsets.extend(u32::try_from(bytes.len()).expect("small").to_be_bytes());
        bytes.extend(object);
    }
    let table = bytes.len() as u64;
    bytes.extend(&offsets);
    bytes.extend([0, 0, 0, 0, 0, 0, 4, 1]);
    bytes.extend((offsets.len() as u64 / 4).to_be_bytes());
    bytes.extend(0_u64.to_be_bytes());
    bytes.extend(table.to_be_bytes());
    bytes
}

#[test]
fn a_binary_property_list_cannot_expand_shared_objects_without_bound() {
    let array = |target: u8| [vec![0xae], vec![target; 14]].concat();
    let mut nested: Vec<Vec<u8>> = (3..9).map(array).collect();
    nested.push(vec![0x10, 0]);
    assert_eq!(
        read_info_plist(&binary_plist(&nested)),
        Err(ExecutableError::Unreadable)
    );
    let strings = [vec![0xaf, 0x11, 0x07, 0xd0], vec![3; 2000]].concat();
    let text = [vec![0x5f, 0x11, 0x0f, 0xa0], vec![b'a'; 4000]].concat();
    assert_eq!(
        read_info_plist(&binary_plist(&[strings, text])),
        Err(ExecutableError::Unreadable)
    );
    assert!(read_info_plist(&binary_plist(&[vec![0x10, 0]])).is_ok());
}

#[test]
fn many_mach_o_segments_claiming_many_sections_are_read_quickly() {
    const SEGMENTS: usize = 16_000;
    const SECTIONS: usize = 5_000;
    let mut bytes = vec![0; 32 + SEGMENTS * 72 + SECTIONS * 80];
    put32(&mut bytes, 0, 0xfeed_facf);
    put32(&mut bytes, 4, 0x0100_000c);
    put32(&mut bytes, 12, 2);
    put32(&mut bytes, 16, SEGMENTS as u32);
    put32(&mut bytes, 20, (SEGMENTS * 72) as u32);
    for segment in 0..SEGMENTS {
        let at = 32 + segment * 72;
        put32(&mut bytes, at, 0x19);
        put32(&mut bytes, at + 4, 72);
        put32(&mut bytes, at + 64, SECTIONS as u32);
    }
    let started = std::time::Instant::now();
    let info = read_binary(&bytes).expect("Mach-O");
    assert!(started.elapsed() < std::time::Duration::from_secs(2));
    // Names among the bytes read as headers need not be text, so not all of the 100 are listed.
    let listed = info.architectures[0].sections.len();
    assert!(listed > 0 && listed <= 100, "{listed}");
}

#[test]
fn a_manifest_is_only_looked_for_among_the_first_elements() {
    let fixture = manifest_fixture();
    let pool_size = u32::from_le_bytes(fixture[12..16].try_into().expect("size")) as usize;
    let (pool, element) = fixture[8..].split_at(pool_size);
    let mut other = element.to_vec();
    put32(&mut other, 20, 1);
    let mut body = pool.to_vec();
    body.extend(other.repeat(10_000));
    body.extend(element);
    assert_eq!(
        read_android_manifest(&chunk(0x0003, 8, &body)),
        Err(ExecutableError::Unreadable)
    );
}
