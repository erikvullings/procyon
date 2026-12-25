//! Earlier copies the operating system keeps outside the folder itself (task 0534): Time Machine
//! backups and local APFS snapshots on macOS, shadow copies and File History on Windows.
//!
//! Finding the sources is platform code; matching a path inside them is plain file system and
//! string work, kept separate so it is tested on every platform.

use std::{
    io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};

use crate::snapshots::{SnapshotKind, SnapshotVersion, copy_at, newest_first, snapshot_versions};

/// Unmounts the local snapshots this process mounted, on shutdown. A mounted snapshot cannot be
/// purged, so none should outlive its use. One with a file still open stays mounted.
pub fn release_mounted_snapshots() {
    #[cfg(target_os = "macos")]
    macos::release_own();
    #[cfg(windows)]
    crate::local_shadows::release();
}

/// Every copy of `path` on this machine: snapshot folders plus what the system keeps.
///
/// Looking up macOS local snapshots mounts them read-only, without administrator rights. They are
/// unmounted an hour after the last lookup, or by [`release_mounted_snapshots`].
pub fn all_versions(path: &Path) -> io::Result<Vec<SnapshotVersion>> {
    let mut versions = snapshot_versions(path)?;
    versions.extend(system_versions(path));
    newest_first(&mut versions);
    Ok(versions)
}

#[cfg(target_os = "macos")]
fn system_versions(path: &Path) -> Vec<SnapshotVersion> {
    macos::versions(path)
}

#[cfg(windows)]
fn system_versions(path: &Path) -> Vec<SnapshotVersion> {
    windows::versions(path)
}

#[cfg(not(any(target_os = "macos", windows)))]
fn system_versions(_path: &Path) -> Vec<SnapshotVersion> {
    Vec::new()
}

/// `2026-01-02-030405`, the way macOS names backups and snapshots, in local time.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn backup_time(name: &str) -> Option<DateTime<Utc>> {
    let stamp = name
        .trim_start_matches("com.apple.TimeMachine.")
        .trim_end_matches(".local")
        .trim_end_matches(".backup");
    let naive = NaiveDateTime::parse_from_str(stamp, "%Y-%m-%d-%H%M%S").ok()?;
    Local
        .from_local_datetime(&naive)
        .earliest()
        .map(|time| time.with_timezone(&Utc))
}

/// The copies of `relative` (a path below its volume) in the given Time Machine backups. Each
/// backup holds one folder per volume; the boot volume's data is `Data` or `<name> - Data`.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn time_machine_versions(
    backups: &[PathBuf],
    volume_name: Option<&str>,
    relative: &Path,
) -> Vec<SnapshotVersion> {
    let preferred = |name: &str| match volume_name {
        Some(volume) => name == volume,
        None => name == "Data" || name.ends_with(" - Data"),
    };
    backups
        .iter()
        .filter_map(|backup| {
            let name = backup.file_name()?.to_string_lossy().into_owned();
            let mut volumes: Vec<PathBuf> = std::fs::read_dir(backup)
                .ok()?
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.is_dir())
                .collect();
            volumes.sort_by_key(|volume| {
                let folder = volume.file_name().unwrap_or_default().to_string_lossy();
                (!preferred(&folder), volume.clone())
            });
            volumes.iter().find_map(|volume| {
                copy_at(
                    SnapshotKind::TimeMachine,
                    name.trim_end_matches(".backup").to_owned(),
                    backup_time(&name),
                    volume.join(relative),
                )
            })
        })
        .collect()
}

/// The copies File History keeps of a file: `name (2026_01_02 10_00_00 UTC).ext` in `folder`,
/// the folder that mirrors the file's own.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn file_history_versions(folder: &Path, file_name: &str) -> Vec<SnapshotVersion> {
    let (stem, extension) = match file_name.rsplit_once('.') {
        Some((stem, extension)) if !stem.is_empty() => (stem, format!(".{extension}")),
        _ => (file_name, String::new()),
    };
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            let stamp = name
                .strip_prefix(stem)?
                .strip_prefix(" (")?
                .strip_suffix(extension.as_str())?
                .strip_suffix(" UTC)")?;
            let time = NaiveDateTime::parse_from_str(stamp, "%Y_%m_%d %H_%M_%S")
                .ok()?
                .and_utc();
            copy_at(
                SnapshotKind::FileHistory,
                stamp.replace('_', "-"),
                Some(time),
                entry.path(),
            )
        })
        .collect()
}

/// The folder holding File History's copies, from the text of its `Config1.xml`. Windows names it
/// below the target in `TargetBackupStorePath`: `FileHistory\<user>\<PC>\Data` on a drive,
/// `<user>\<PC>\Data` on a network share.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn file_history_data_folder(config: &str) -> Option<String> {
    let tag = |name: &str| {
        let start = config.find(&format!("<{name}>"))? + name.len() + 2;
        let end = start + config[start..].find(&format!("</{name}>"))?;
        Some(unescape_xml(config[start..end].trim()))
    };
    let target = tag("TargetUrl")?;
    let store = match tag("TargetBackupStorePath") {
        Some(store) => store,
        None => format!(
            "FileHistory\\{}\\{}\\Data",
            tag("UserName")?,
            tag("PCName")?
        ),
    };
    Some(format!("{}\\{store}", target.trim_end_matches('\\')))
}

/// The five predefined XML entities, which a folder or user name may need.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn unescape_xml(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

/// The snapshot names in a `SRV_SNAPSHOT_ARRAY`: three counts, then NUL-separated UTF-16
/// `@GMT-YYYY.MM.DD-HH.MM.SS` strings.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn shadow_copy_names(buffer: &[u8]) -> Vec<String> {
    let Some(strings) = buffer.get(12..) else {
        return Vec::new();
    };
    let units: Vec<u16> = strings
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    units
        .split(|&unit| unit == 0)
        .map(String::from_utf16_lossy)
        .filter(|name| shadow_copy_time(name).is_some())
        .collect()
}

#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn shadow_copy_time(name: &str) -> Option<DateTime<Utc>> {
    NaiveDateTime::parse_from_str(name, "@GMT-%Y.%m.%d-%H.%M.%S")
        .ok()
        .map(|naive| naive.and_utc())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        os::unix::fs::MetadataExt,
        path::{Path, PathBuf},
        process::Command,
        sync::{Mutex, Once, PoisonError},
        time::{Duration, Instant},
    };

    /// How long a mounted snapshot is kept for browsing after the last lookup.
    const IDLE_LIMIT: Duration = Duration::from_secs(60 * 60);
    /// Held while mounting or unmounting, so the idle release cannot undo a running lookup.
    static LAST_LOOKUP: Mutex<Option<Instant>> = Mutex::new(None);
    static IDLE_RELEASE: Once = Once::new();

    use super::{backup_time, time_machine_versions};
    use crate::snapshots::{SnapshotKind, SnapshotVersion, copy_at};

    pub(super) fn versions(path: &Path) -> Vec<SnapshotVersion> {
        let Some((path, volume)) = locate(path) else {
            return Vec::new();
        };
        // `/Users/...` reaches the data volume through a firmlink, so it has no mount prefix.
        let Ok(relative) = path
            .strip_prefix(&volume)
            .or_else(|_| path.strip_prefix("/"))
        else {
            return Vec::new();
        };
        let mut versions = local_snapshots(&volume, relative);
        let backups: Vec<PathBuf> = output("/usr/bin/tmutil", &["listbackups".as_ref()])
            .map(|list| list.lines().map(PathBuf::from).collect())
            .unwrap_or_default();
        let volume_name = volume.strip_prefix("/Volumes").ok().and_then(Path::to_str);
        versions.extend(time_machine_versions(&backups, volume_name, relative));
        versions
    }

    /// The real path (`/tmp` is a link) and the mount point of the volume holding it.
    fn locate(path: &Path) -> Option<(PathBuf, PathBuf)> {
        let parent = path.parent()?.canonicalize().ok()?;
        let path = parent.join(path.file_name()?);
        let report = output("/bin/df", &["-P".as_ref(), parent.as_os_str()])?;
        // `<device> <blocks> <used> <free> <capacity>% <mount point>`; the last may hold spaces.
        let line = report.lines().nth(1)?;
        let mount = line.split_once("% ")?.1;
        Some((path, PathBuf::from(mount.trim())))
    }

    fn local_snapshots(volume: &Path, relative: &Path) -> Vec<SnapshotVersion> {
        let Some(list) = output(
            "/usr/bin/tmutil",
            &["listlocalsnapshots".as_ref(), volume.as_os_str()],
        ) else {
            return Vec::new();
        };
        let mut last_lookup = LAST_LOOKUP.lock().unwrap_or_else(PoisonError::into_inner);
        *last_lookup = Some(Instant::now());
        release_abandoned(&mounts_directory());
        let own = own_mounts();
        IDLE_RELEASE.call_once(release_when_idle);
        list.lines()
            .filter(|name| name.starts_with("com.apple.TimeMachine."))
            .filter_map(|name| {
                let mounted = mount(volume, name, &own.join(name))?;
                copy_at(
                    SnapshotKind::LocalSnapshot,
                    name.trim_start_matches("com.apple.TimeMachine.")
                        .trim_end_matches(".local")
                        .to_owned(),
                    backup_time(name),
                    mounted.join(relative),
                )
            })
            .collect()
    }

    fn mounts_directory() -> PathBuf {
        std::env::temp_dir().join("procyon-snapshots")
    }

    fn own_mounts() -> PathBuf {
        mounts_directory().join(std::process::id().to_string())
    }

    pub(super) fn release_own() {
        let _lookup = LAST_LOOKUP.lock().unwrap_or_else(PoisonError::into_inner);
        release(&own_mounts());
    }

    fn release_when_idle() {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(Duration::from_secs(5 * 60));
                let mut last_lookup = LAST_LOOKUP.lock().unwrap_or_else(PoisonError::into_inner);
                if last_lookup.is_some_and(|at| at.elapsed() >= IDLE_LIMIT) {
                    release(&own_mounts());
                    *last_lookup = None;
                }
            }
        });
    }

    fn release(mounts: &Path) {
        for snapshot in std::fs::read_dir(mounts).into_iter().flatten().flatten() {
            let _ = Command::new("/sbin/umount").arg(snapshot.path()).status();
            // Refused while still mounted, which leaves it for a later try.
            let _ = std::fs::remove_dir(snapshot.path());
        }
        let _ = std::fs::remove_dir(mounts);
    }

    /// Mounts a snapshot read-only, or returns where this process already has it.
    fn mount(volume: &Path, snapshot: &str, at: &Path) -> Option<PathBuf> {
        std::fs::create_dir_all(at).ok()?;
        let device = |path: &Path| std::fs::metadata(path).ok().map(|found| found.dev());
        if device(at) != at.parent().and_then(device) {
            return Some(at.to_owned());
        }
        let mounted = Command::new("/sbin/mount_apfs")
            .args(["-o", "rdonly,nobrowse", "-s", snapshot])
            .args([volume, at])
            .status()
            .is_ok_and(|status| status.success());
        if !mounted {
            let _ = std::fs::remove_dir(at);
        }
        mounted.then(|| at.to_owned())
    }

    /// Unmounts what earlier runs left behind, so their snapshots can be purged again.
    fn release_abandoned(mounts: &Path) {
        let Ok(owners) = std::fs::read_dir(mounts) else {
            return;
        };
        for owner in owners.flatten() {
            let pid = owner.file_name();
            let running = Command::new("/bin/kill")
                .arg("-0")
                .arg(&pid)
                .stderr(std::process::Stdio::null())
                .status()
                .is_ok_and(|status| status.success());
            if !running {
                release(&owner.path());
            }
        }
    }

    fn output(program: &str, arguments: &[&std::ffi::OsStr]) -> Option<String> {
        let output = Command::new(program).args(arguments).output().ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }
}

#[cfg(windows)]
mod windows {
    use std::{
        fs::OpenOptions,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
        path::{Component, Path, PathBuf, Prefix},
    };

    use windows_sys::Wdk::Storage::FileSystem::NtFsControlFile;
    use windows_sys::Win32::{
        Foundation::{STATUS_BUFFER_OVERFLOW, STATUS_SUCCESS},
        Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS,
        System::IO::IO_STATUS_BLOCK,
    };

    use super::{file_history_data_folder, file_history_versions, shadow_copy_names};
    use crate::snapshots::{SnapshotKind, SnapshotVersion, copy_at};

    const FSCTL_SRV_ENUMERATE_SNAPSHOTS: u32 = 0x0014_4064;

    pub(super) fn versions(path: &Path) -> Vec<SnapshotVersion> {
        let mut versions = shadow_copies(path);
        versions.extend(file_history(path));
        versions
    }

    /// The network share holding `path` and the path below it.
    fn share_of(path: &Path) -> Option<(PathBuf, PathBuf)> {
        let mut components = path.components();
        let Component::Prefix(prefix) = components.next()? else {
            return None;
        };
        let share = match prefix.kind() {
            Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => {
                PathBuf::from(format!(r"\\{}\{}", server.to_str()?, share.to_str()?))
            }
            _ => return None,
        };
        Some((share, below(components)))
    }

    fn below<'a>(components: impl Iterator<Item = Component<'a>>) -> PathBuf {
        components
            .filter(|component| !matches!(component, Component::RootDir))
            .collect()
    }

    fn shadow_copies(path: &Path) -> Vec<SnapshotVersion> {
        let mut components = path.components();
        if let Some(Component::Prefix(prefix)) = components.next()
            && let Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) = prefix.kind()
        {
            return crate::local_shadows::versions(char::from(letter), &below(components));
        }
        let Some((share, relative)) = share_of(path) else {
            return Vec::new();
        };
        let Some(buffer) = enumerate_snapshots(&share) else {
            return Vec::new();
        };
        shadow_copy_names(&buffer)
            .into_iter()
            .filter_map(|name| {
                let candidate = share.join(&name).join(&relative);
                let time = super::shadow_copy_time(&name);
                copy_at(
                    SnapshotKind::ShadowCopy,
                    name.trim_start_matches("@GMT-").to_owned(),
                    time,
                    candidate,
                )
            })
            .collect()
    }

    /// Asks the share's server for its snapshots: once for the size needed, then for the names.
    ///
    /// `NtFsControlFile`, not `DeviceIoControl`: the code belongs to the network filesystem, which
    /// `DeviceIoControl` would send as a device request that a share refuses.
    #[allow(unsafe_code)]
    fn enumerate_snapshots(share: &Path) -> Option<Vec<u8>> {
        let folder = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(share)
            .ok()?;
        let mut size = 16_usize;
        for _ in 0..2 {
            let mut buffer = vec![0_u8; size];
            let mut outcome = IO_STATUS_BLOCK::default();
            // SAFETY: the handle is synchronous and open for the duration of the call, so the
            // request has finished on return; `outcome` and the `buffer.len()` bytes of `buffer`
            // are writable, and there is no event, callback or input.
            let status = unsafe {
                NtFsControlFile(
                    folder.as_raw_handle(),
                    std::ptr::null_mut(),
                    None,
                    std::ptr::null(),
                    &raw mut outcome,
                    FSCTL_SRV_ENUMERATE_SNAPSHOTS,
                    std::ptr::null(),
                    0,
                    buffer.as_mut_ptr().cast(),
                    u32::try_from(buffer.len()).ok()?,
                )
            };
            if status != STATUS_SUCCESS && status != STATUS_BUFFER_OVERFLOW {
                return None;
            }
            let needed = u32::from_le_bytes(buffer.get(8..12)?.try_into().ok()?) as usize + 12;
            if needed <= buffer.len() {
                return Some(buffer);
            }
            size = needed;
        }
        None
    }

    fn file_history(path: &Path) -> Vec<SnapshotVersion> {
        let Some(local) = std::env::var_os("LOCALAPPDATA") else {
            return Vec::new();
        };
        let config =
            PathBuf::from(local).join(r"Microsoft\Windows\FileHistory\Configuration\Config1.xml");
        file_history_in(&config, path)
    }

    /// The copies of `path` that the File History configured by `config` keeps.
    pub(super) fn file_history_in(config: &Path, path: &Path) -> Vec<SnapshotVersion> {
        let Some(data) = std::fs::read_to_string(config)
            .ok()
            .and_then(|text| file_history_data_folder(&text))
        else {
            return Vec::new();
        };
        let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
            return Vec::new();
        };
        // `C:\Users\me` is mirrored as `<data>\C\Users\me`.
        let mut mirrored = PathBuf::from(data);
        for component in parent.components() {
            match component {
                Component::Prefix(prefix) => match prefix.kind() {
                    Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                        mirrored.push(char::from(letter).to_string());
                    }
                    _ => return Vec::new(),
                },
                Component::Normal(part) => mirrored.push(part),
                _ => {}
            }
        }
        file_history_versions(&mirrored, &name.to_string_lossy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, content: &str) {
        std::fs::create_dir_all(path.parent().expect("parent")).expect("directories");
        std::fs::write(path, content).expect("file");
    }

    #[test]
    fn time_machine_copies_come_from_the_data_volume_of_each_backup() {
        let store = tempfile::tempdir().expect("store");
        let first = store.path().join("2026-01-02-030405.backup");
        let second = store.path().join("2026-02-03-040506.backup");
        write(&first.join("Macintosh HD - Data/Users/me/a.txt"), "one");
        write(&second.join("Data/Users/me/a.txt"), "two!");
        write(&second.join("Another/Users/me/a.txt"), "wrong volume");
        let gone = store.path().join("2026-03-04-050607.backup");

        let versions =
            time_machine_versions(&[first, second, gone], None, Path::new("Users/me/a.txt"));

        let seen: Vec<_> = versions
            .iter()
            .map(|version| (version.snapshot.as_str(), version.size))
            .collect();
        assert_eq!(seen, [("2026-01-02-030405", 3), ("2026-02-03-040506", 4)]);
        assert!(versions[0].snapshot_time < versions[1].snapshot_time);
    }

    #[test]
    fn file_history_copies_are_matched_by_name_and_extension() {
        let folder = tempfile::tempdir().expect("folder");
        for name in [
            "report (2026_01_02 10_00_00 UTC).txt",
            "report (2026_01_03 11_30_00 UTC).txt",
            "report (2026_01_03 11_30_00 UTC).md",
            "report (draft).txt",
            "other (2026_01_02 10_00_00 UTC).txt",
        ] {
            write(&folder.path().join(name), name);
        }

        let mut versions = file_history_versions(folder.path(), "report.txt");
        newest_first(&mut versions);

        let seen: Vec<_> = versions
            .iter()
            .map(|version| version.snapshot.as_str())
            .collect();
        assert_eq!(seen, ["2026-01-03 11-30-00", "2026-01-02 10-00-00"]);
    }

    #[test]
    fn the_file_history_folder_is_read_from_its_configuration() {
        let config = "<DataProtectionUserConfig><UserName>me</UserName><PCName>BOX</PCName>\
             <Target><TargetUrl>E:\\</TargetUrl></Target></DataProtectionUserConfig>";

        assert_eq!(
            file_history_data_folder(config).as_deref(),
            Some("E:\\FileHistory\\me\\BOX\\Data")
        );
        assert_eq!(file_history_data_folder("<x/>"), None);
    }

    #[test]
    fn the_file_history_store_is_the_one_windows_names() {
        let network = "<DataProtectionUserConfig><UserName>A &amp; B</UserName>\
             <PCName>BOX</PCName><Target><TargetUrl>\\\\nas\\history\\</TargetUrl>\
             <TargetBackupStorePath>A &amp; B\\BOX\\Data</TargetBackupStorePath>\
             </Target></DataProtectionUserConfig>";

        assert_eq!(
            file_history_data_folder(network).as_deref(),
            Some("\\\\nas\\history\\A & B\\BOX\\Data")
        );
    }

    /// The whole lookup, over a File History laid out in a temporary folder.
    #[cfg(windows)]
    #[test]
    fn file_history_copies_of_a_local_file_are_found_on_the_target() {
        let target = tempfile::tempdir().expect("target");
        let config = target.path().join("Config1.xml");
        write(
            &config,
            &format!(
                "<DataProtectionUserConfig><Target><TargetUrl>{}</TargetUrl>\
                 <TargetBackupStorePath>me\\BOX\\Data</TargetBackupStorePath></Target>\
                 </DataProtectionUserConfig>",
                target.path().display()
            ),
        );
        write(
            &target
                .path()
                .join(r"me\BOX\Data\C\Users\me\report (2026_01_02 10_00_00 UTC).txt"),
            "then",
        );

        let versions = windows::file_history_in(&config, Path::new(r"C:\Users\me\report.txt"));

        assert_eq!(versions.len(), 1, "{versions:?}");
        assert_eq!(versions[0].kind, SnapshotKind::FileHistory);
        assert_eq!(
            std::fs::read_to_string(&versions[0].path).expect("copy"),
            "then"
        );
    }

    #[test]
    fn shadow_copy_names_are_read_from_the_snapshot_array() {
        let mut buffer = vec![0_u8; 12];
        for unit in "@GMT-2026.01.02-10.00.00\0@GMT-2026.01.03-11.00.00\0\0".encode_utf16() {
            buffer.extend_from_slice(&unit.to_le_bytes());
        }

        assert_eq!(
            shadow_copy_names(&buffer),
            ["@GMT-2026.01.02-10.00.00", "@GMT-2026.01.03-11.00.00"]
        );
        assert!(shadow_copy_names(&[0; 4]).is_empty());
    }

    /// A network share of a folder on this machine, removed again when dropped.
    #[cfg(windows)]
    struct Share(String);

    #[cfg(windows)]
    impl Share {
        fn new(folder: &Path) -> Self {
            let name = format!("procyon-test-{}", std::process::id());
            let shared = std::process::Command::new("net")
                .arg("share")
                .arg(format!("{name}={}", folder.display()))
                .output()
                .expect("run net share");
            assert!(
                shared.status.success(),
                "{}",
                String::from_utf8_lossy(&shared.stderr)
            );
            Self(name)
        }

        fn path(&self) -> PathBuf {
            PathBuf::from(format!(r"\\localhost\{}", self.0))
        }
    }

    #[cfg(windows)]
    impl Drop for Share {
        fn drop(&mut self) {
            let _ = std::process::Command::new("net")
                .args(["share", &self.0, "/delete", "/y"])
                .output();
        }
    }

    /// A real shadow copy, taken and looked up (task 0534). Needs an elevated process on a
    /// Windows Server, which CI's Windows runner is; skips elsewhere.
    #[cfg(windows)]
    #[test]
    fn a_real_shadow_copy_holds_the_earlier_content() {
        if std::env::var_os("PROCYON_TEST_SHADOW_COPY").is_none() {
            println!("skipped: PROCYON_TEST_SHADOW_COPY is not set");
            return;
        }
        let folder = tempfile::tempdir().expect("folder");
        let file = folder.path().join("report.txt");
        write(&file, "before");
        let share = Share::new(folder.path());
        let drive: String = file.to_string_lossy().chars().take(2).collect();
        let created = std::process::Command::new("vssadmin")
            .args(["create", "shadow", &format!("/for={drive}")])
            .output()
            .expect("run vssadmin");
        assert!(
            created.status.success(),
            "{}",
            String::from_utf8_lossy(&created.stdout)
        );
        write(&file, "after, and longer");

        let versions = all_versions(&file).expect("lookup");

        let copy = versions
            .iter()
            .find(|version| {
                version.kind == SnapshotKind::ShadowCopy
                    && std::fs::read_to_string(&version.path).is_ok_and(|text| text == "before")
            })
            .unwrap_or_else(|| panic!("no shadow copy with the earlier content: {versions:?}"));
        // The application works with locations, which a device path cannot be.
        fm_domain::Location::from_native_path(&copy.path).expect("an ordinary path");

        release_mounted_snapshots();
        assert!(!copy.path.exists(), "the link is still there");

        // A network share goes the other way: its server is asked for previous versions.
        let shared = all_versions(&share.path().join("report.txt")).expect("lookup on the share");
        assert!(
            shared.iter().any(|version| {
                version.kind == SnapshotKind::ShadowCopy
                    && std::fs::read_to_string(&version.path).is_ok_and(|text| text == "before")
            }),
            "no shadow copy with the earlier content on the share: {shared:?}"
        );
    }

    /// Manual check against this machine's real snapshots and backups:
    /// `tmutil localsnapshot`, then
    /// `PROCYON_VERSIONS_PATH=<file> cargo test -p fm-vfs-local --lib real_system -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a file that a real snapshot holds"]
    fn real_system_versions_are_listed() {
        let path = std::env::var_os("PROCYON_VERSIONS_PATH").expect("PROCYON_VERSIONS_PATH");

        let versions = all_versions(Path::new(&path)).expect("lookup");

        for version in &versions {
            println!(
                "{:?} {} {} {}",
                version.kind,
                version.snapshot,
                version.size,
                version.path.display()
            );
        }
        assert!(!versions.is_empty());

        release_mounted_snapshots();
        assert!(
            versions
                .iter()
                .filter(|version| version.kind == SnapshotKind::LocalSnapshot)
                .all(|version| !version.path.exists()),
            "still mounted"
        );
    }
}
