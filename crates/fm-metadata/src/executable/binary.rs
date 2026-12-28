//! PE, ELF and Mach-O headers, through `goblin`.

use goblin::mach::{Mach, MachO, SingleArch};
use goblin::pe::options::{ParseMode, ParseOptions};

use super::{
    Architecture, BinaryKind, ExecutableError, ExecutableInfo, FactField, MAX_SECTIONS, Section,
    clean, push,
};

/// Most images of a universal binary.
const MAX_ARCHES: usize = 16;

/// Whether `head`, the first bytes of a file, announces a PE, ELF or Mach-O binary.
#[must_use]
pub fn is_executable_magic(head: &[u8]) -> bool {
    head.starts_with(b"MZ")
        || head.starts_with(b"\x7fELF")
        || [
            [0xfe, 0xed, 0xfa, 0xce],
            [0xfe, 0xed, 0xfa, 0xcf],
            [0xce, 0xfa, 0xed, 0xfe],
            [0xcf, 0xfa, 0xed, 0xfe],
            [0xca, 0xfe, 0xba, 0xbe],
        ]
        .iter()
        .any(|magic| head.starts_with(magic))
}

/// Reads the headers of a PE, ELF or Mach-O file.
///
/// # Errors
/// The file is none of those, or too damaged to read.
pub fn read_binary(bytes: &[u8]) -> Result<ExecutableInfo, ExecutableError> {
    if bytes.starts_with(b"MZ") {
        pe(bytes)
    } else if bytes.starts_with(b"\x7fELF") {
        elf(bytes)
    } else if is_executable_magic(bytes) {
        mach(bytes)
    } else {
        Err(ExecutableError::Unreadable)
    }
}

fn pe(bytes: &[u8]) -> Result<ExecutableInfo, ExecutableError> {
    let options = ParseOptions::default().with_parse_mode(ParseMode::Permissive);
    let pe = goblin::pe::PE::parse_with_opts(bytes, &options)
        .map_err(|_| ExecutableError::Unreadable)?;
    let machine = pe.header.coff_header.machine;
    let name = match machine {
        0x14c => "x86".to_owned(),
        0x8664 => "x86-64".to_owned(),
        0xaa64 => "ARM64".to_owned(),
        0x1c0 | 0x1c4 => "ARM".to_owned(),
        0x5064 => "RISC-V 64".to_owned(),
        0x200 => "IA-64".to_owned(),
        other => format!("0x{other:04x}"),
    };
    let mut facts = Vec::new();
    if let Some(version) = pe
        .resource_data
        .as_ref()
        .and_then(|resources| resources.version_info.as_ref())
    {
        let strings = &version.string_info;
        push(
            &mut facts,
            FactField::Name,
            strings.product_name().as_deref(),
        );
        push(
            &mut facts,
            FactField::Description,
            strings.file_description().as_deref(),
        );
        push(
            &mut facts,
            FactField::Version,
            strings.product_version().as_deref(),
        );
        push(
            &mut facts,
            FactField::Build,
            strings.file_version().as_deref(),
        );
        push(
            &mut facts,
            FactField::Company,
            strings.company_name().as_deref(),
        );
        push(
            &mut facts,
            FactField::Copyright,
            strings.legal_copyright().as_deref(),
        );
    }
    let subsystem = pe
        .header
        .optional_header
        .map(|header| header.windows_fields.subsystem);
    let subsystem = match subsystem {
        Some(1) => Some("Native"),
        Some(2) => Some("Windows GUI"),
        Some(3) => Some("Windows console"),
        Some(10..=13) => Some("EFI"),
        _ => None,
    };
    push(&mut facts, FactField::Subsystem, subsystem);
    Ok(ExecutableInfo {
        format: if pe.is_64 { "PE32+" } else { "PE32" }.to_owned(),
        kind: Some(if pe.is_lib {
            BinaryKind::Library
        } else {
            BinaryKind::Executable
        }),
        architectures: vec![Architecture {
            name,
            bits: if pe.is_64 { 64 } else { 32 },
            entry: (pe.entry != 0).then_some(u64::from(pe.entry)),
            signed: Some(!pe.certificates.is_empty()),
            sections: pe
                .sections
                .iter()
                .take(MAX_SECTIONS)
                .map(|section| Section {
                    name: clean(section.name().unwrap_or("?")).unwrap_or_default(),
                    size: u64::from(section.size_of_raw_data),
                })
                .collect(),
        }],
        facts,
        signed: None,
    })
}

fn elf(bytes: &[u8]) -> Result<ExecutableInfo, ExecutableError> {
    use goblin::elf::header::{ET_DYN, ET_EXEC, ET_REL, machine_to_str};

    let elf = goblin::elf::Elf::parse(bytes).map_err(|_| ExecutableError::Unreadable)?;
    let kind = match elf.header.e_type {
        ET_EXEC => Some(BinaryKind::Executable),
        // A position-independent program is also `ET_DYN`; it names an interpreter.
        ET_DYN if elf.interpreter.is_some() => Some(BinaryKind::Executable),
        ET_DYN => Some(BinaryKind::Library),
        ET_REL => Some(BinaryKind::Object),
        _ => None,
    };
    let bits = if elf.is_64 { 64 } else { 32 };
    Ok(ExecutableInfo {
        format: format!("ELF {bits}-bit"),
        kind,
        architectures: vec![Architecture {
            name: machine_to_str(elf.header.e_machine).to_owned(),
            bits,
            entry: (elf.entry != 0).then_some(elf.entry),
            signed: None,
            sections: elf
                .section_headers
                .iter()
                .filter_map(|header| {
                    let name = clean(elf.shdr_strtab.get_at(header.sh_name)?)?;
                    Some(Section {
                        name,
                        size: header.sh_size,
                    })
                })
                .take(MAX_SECTIONS)
                .collect(),
        }],
        facts: Vec::new(),
        signed: None,
    })
}

fn mach_image(image: &MachO<'_>) -> Architecture {
    use goblin::mach::constants::cputype::get_arch_name_from_types;
    use goblin::mach::load_command::CommandVariant;

    let name = get_arch_name_from_types(image.header.cputype(), image.header.cpusubtype())
        .map_or_else(
            || format!("0x{:08x}", image.header.cputype()),
            str::to_owned,
        );
    let mut sections = Vec::new();
    // One section at a time: `Segment::sections` reads all a segment claims, and every segment
    // may claim the whole file.
    let mut read = 0;
    'segments: for segment in &image.segments {
        for listed in segment {
            let Ok((section, _)) = listed else {
                break;
            };
            if read >= MAX_SECTIONS {
                break 'segments;
            }
            read += 1;
            if let Ok(name) = section.name() {
                sections.push(Section {
                    name: clean(name).unwrap_or_default(),
                    size: section.size,
                });
            }
        }
    }
    Architecture {
        name,
        bits: if image.is_64 { 64 } else { 32 },
        entry: (image.entry != 0).then_some(image.entry),
        signed: Some(
            image
                .load_commands
                .iter()
                .any(|command| matches!(command.command, CommandVariant::CodeSignature(_))),
        ),
        sections,
    }
}

/// The oldest macOS or iOS version the image names, as `major.minor`.
fn minimum_system(image: &MachO<'_>) -> Option<String> {
    use goblin::mach::load_command::CommandVariant;

    let packed = image
        .load_commands
        .iter()
        .find_map(|command| match command.command {
            CommandVariant::BuildVersion(build) => Some(build.minos),
            CommandVariant::VersionMinMacosx(minimum)
            | CommandVariant::VersionMinIphoneos(minimum) => Some(minimum.version),
            _ => None,
        })?;
    Some(format!("{}.{}", packed >> 16, (packed >> 8) & 0xff))
}

fn mach_kind(filetype: u32) -> Option<BinaryKind> {
    use goblin::mach::header::{MH_BUNDLE, MH_DYLIB, MH_EXECUTE, MH_OBJECT};

    match filetype {
        MH_EXECUTE => Some(BinaryKind::Executable),
        MH_DYLIB | MH_BUNDLE => Some(BinaryKind::Library),
        MH_OBJECT => Some(BinaryKind::Object),
        _ => None,
    }
}

fn mach(bytes: &[u8]) -> Result<ExecutableInfo, ExecutableError> {
    // A Java class file shares the universal magic; its "image count" is a version number.
    if bytes.starts_with(&[0xca, 0xfe, 0xba, 0xbe])
        && bytes
            .get(4..8)
            .and_then(|count| count.try_into().ok())
            .map(u32::from_be_bytes)
            .is_none_or(|count| count as usize > MAX_ARCHES)
    {
        return Err(ExecutableError::Unreadable);
    }
    let mut images = Vec::new();
    let universal = match Mach::parse(bytes).map_err(|_| ExecutableError::Unreadable)? {
        Mach::Binary(image) => {
            images.push(image);
            false
        }
        Mach::Fat(fat) => {
            for index in 0..fat.narches.min(MAX_ARCHES) {
                if let Ok(SingleArch::MachO(image)) = fat.get(index) {
                    images.push(image);
                }
            }
            true
        }
    };
    let first = images.first().ok_or(ExecutableError::Unreadable)?;
    let mut facts = Vec::new();
    push(
        &mut facts,
        FactField::MinimumSystem,
        minimum_system(first).as_deref(),
    );
    Ok(ExecutableInfo {
        format: if universal {
            "Mach-O universal"
        } else {
            "Mach-O"
        }
        .to_owned(),
        kind: mach_kind(first.header.filetype),
        architectures: images.iter().map(mach_image).collect(),
        facts,
        signed: None,
    })
}
