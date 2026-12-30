//! The Linux adapter against the desktop's own tools (task 0496). `scripts/test-linux-desktop.sh`
//! runs these in a private D-Bus session with a second volume; elsewhere they skip.
#![cfg(target_os = "linux")]

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use fm_platform::PlatformAdapter;
use fm_platform_linux::LinuxPlatformAdapter;

/// The scratch directory holding the session's XDG directories, set by the script.
struct Desktop {
    root: PathBuf,
    volume: PathBuf,
}

/// `None` outside the script, so a developer's own trash and settings are never touched.
fn desktop() -> Option<Desktop> {
    let root = PathBuf::from(std::env::var_os("PROCYON_TEST_LINUX_DESKTOP")?);
    for variable in ["XDG_DATA_HOME", "XDG_CONFIG_HOME"] {
        let value = PathBuf::from(std::env::var_os(variable).expect(variable));
        assert!(
            value.starts_with(&root),
            "{variable} must be under {root:?}"
        );
    }
    let volume = std::env::var_os("PROCYON_TEST_LINUX_VOLUME").expect("second volume");
    Some(Desktop {
        root,
        volume: PathBuf::from(volume),
    })
}

fn output(program: &str, args: &[&OsStr]) -> String {
    let output = Command::new(program)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("{program} is required: {error}"));
    assert!(
        output.status.success(),
        "{program} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn gio_listing() -> String {
    output("gio", &["trash".as_ref(), "--list".as_ref()])
}

/// The `trash:///…` URI that `gio` gives the item deleted from `original`.
fn gio_uri_of(original: &Path) -> Option<String> {
    let original = original.to_str().expect("UTF-8 path");
    gio_listing().lines().find_map(|line| {
        let (uri, path) = line.split_once('\t')?;
        (path == original).then(|| uri.to_owned())
    })
}

/// Waits for another process to produce something.
fn eventually<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(value) = probe() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn contents(path: &Path) -> Option<String> {
    fs::read_to_string(path)
        .ok()
        .filter(|text| text.ends_with('\n'))
}

/// A shell script that records its first argument and working directory into `record`.
fn recorder(script: &Path, record: &Path) {
    let body = format!(
        "#!/bin/sh\nprintf '%s\\n%s\\n' \"$1\" \"$PWD\" > '{}'\n",
        record.display()
    );
    fs::write(script, body).expect("script");
    fs::set_permissions(script, fs::Permissions::from_mode(0o755)).expect("executable");
}

#[test]
fn a_deleted_file_is_in_the_system_trash_and_the_system_can_restore_it() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let file = folder.path().join("report final.txt");
    fs::write(&file, "content").expect("file");

    LinuxPlatformAdapter::new().trash(&file).expect("trashed");

    assert!(!file.exists());
    let uri = eventually("gio to list the file", || gio_uri_of(&file));
    // KDE reads the same freedesktop records; trash-cli is an independent reader of them.
    assert!(output("trash-list", &[]).contains(file.to_str().expect("UTF-8 path")));
    output(
        "gio",
        &["trash".as_ref(), "--restore".as_ref(), uri.as_ref()],
    );
    assert_eq!(fs::read_to_string(&file).expect("restored"), "content");
}

#[test]
fn two_files_with_one_name_both_survive_in_the_trash() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let [first, second] = ["a", "b"].map(|name| folder.path().join(name).join("same.txt"));
    for file in [&first, &second] {
        fs::create_dir(file.parent().expect("parent")).expect("folder");
        fs::write(file, file.to_str().expect("UTF-8 path")).expect("file");
        LinuxPlatformAdapter::new().trash(file).expect("trashed");
    }

    for file in [&first, &second] {
        let uri = eventually("gio to list both", || gio_uri_of(file));
        output(
            "gio",
            &["trash".as_ref(), "--restore".as_ref(), uri.as_ref()],
        );
        assert_eq!(
            fs::read_to_string(file).expect("restored"),
            file.to_str().expect("UTF-8 path")
        );
    }
}

#[test]
fn a_file_on_another_volume_is_trashed_on_that_volume() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.volume).expect("folder");
    let file = folder.path().join("on the stick.txt");
    fs::write(&file, "content").expect("file");
    let uid = rustix::process::getuid().as_raw();

    let trashed = LinuxPlatformAdapter::new()
        .trash_with_restore_location(&file)
        .expect("trashed")
        .expect("location");

    let volume_trash = desktop.volume.join(format!(".Trash-{uid}"));
    assert!(trashed.starts_with(&volume_trash), "{trashed:?}");
    let uri = eventually("gio to list the file", || gio_uri_of(&file));
    output(
        "gio",
        &["trash".as_ref(), "--restore".as_ref(), uri.as_ref()],
    );
    assert_eq!(fs::read_to_string(&file).expect("restored"), "content");
}

#[test]
fn the_volume_list_shows_the_second_volume_and_no_system_mounts() {
    let Some(desktop) = desktop() else { return };
    let adapter = LinuxPlatformAdapter::new();

    let volumes = adapter.mounted_volumes().expect("volumes");

    let listed = volumes
        .iter()
        .find(|volume| volume.mount_point == desktop.volume)
        .unwrap_or_else(|| panic!("the second volume is missing from {volumes:?}"));
    assert!(
        adapter
            .volume_capacity(&listed.mount_point)
            .is_ok_and(|capacity| capacity.available_bytes > 0)
    );
    for system in ["/proc", "/sys", "/snap"] {
        assert!(
            !volumes
                .iter()
                .any(|volume| volume.mount_point.starts_with(system)),
            "{system} listed in {volumes:?}"
        );
    }
}

#[test]
fn the_trash_view_lists_the_system_trash_and_purging_empties_it() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let file = folder.path().join("purge me.txt");
    fs::write(&file, "content").expect("file");
    let adapter = LinuxPlatformAdapter::new();
    adapter.trash(&file).expect("trashed");

    let item = PlatformAdapter::list_trash(&adapter)
        .expect("listed")
        .into_iter()
        .find(|item| item.original_path.as_deref() == Some(&file))
        .expect("the trashed file");
    let purged = PlatformAdapter::purge_trash(&adapter, std::slice::from_ref(&item.trashed_path));
    assert_eq!(purged.expect("purged"), 1);

    assert!(!item.trashed_path.exists());
    eventually("gio to drop the file", || {
        gio_uri_of(&file).is_none().then_some(())
    });
}

#[test]
fn a_comment_is_the_attribute_other_file_managers_read() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let file = folder.path().join("noted.txt");
    fs::write(&file, "content").expect("file");

    LinuxPlatformAdapter::new()
        .set_spotlight_comment(&file, Some("reviewed"))
        .expect("set");

    let info = output(
        "gio",
        &[
            "info".as_ref(),
            "-a".as_ref(),
            "xattr::xdg.comment".as_ref(),
            file.as_os_str(),
        ],
    );
    assert!(info.contains("reviewed"), "{info}");
}

#[test]
fn a_text_file_gets_an_icon_from_the_installed_theme() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let file = folder.path().join("note.txt");
    fs::write(&file, "plain text\n").expect("file");

    let png = LinuxPlatformAdapter::new().file_icon(&file).expect("icon");

    assert!(png.starts_with(b"\x89PNG"), "{} bytes", png.len());
}

/// Kills the stand-in file manager when the test ends, however it ends.
struct FileManager(Child);

impl Drop for FileManager {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn reveal_asks_the_file_manager_to_select_the_file() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let file = folder.path().join("it's here.txt");
    fs::write(&file, "content").expect("file");
    let record = folder.path().join("shown");
    let ready = folder.path().join("ready");
    let _service = FileManager(
        Command::new("/usr/bin/python3")
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/file_manager1.py"))
            .args([&record, &ready])
            .spawn()
            .expect("python3 with python3-gi"),
    );
    eventually("the file manager service", || contents(&ready));

    LinuxPlatformAdapter::new()
        .reveal_in_file_manager(&file)
        .expect("revealed");

    let shown = eventually("ShowItems", || contents(&record));
    assert!(shown.starts_with("file://"), "{shown}");
    assert!(shown.trim_end().ends_with("/it%27s%20here.txt"), "{shown}");
}

#[test]
fn open_starts_the_registered_application() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let script = folder.path().join("viewer.sh");
    let record = folder.path().join("opened");
    recorder(&script, &record);
    let applications = desktop.root.join("data/applications");
    fs::create_dir_all(&applications).expect("applications");
    fs::write(
        applications.join("procyon-test.desktop"),
        format!(
            "[Desktop Entry]\nType=Application\nName=Procyon test\nExec={} %f\nMimeType=text/plain;\n",
            script.display()
        ),
    )
    .expect("desktop entry");
    fs::write(
        desktop.root.join("config/mimeapps.list"),
        "[Default Applications]\ntext/plain=procyon-test.desktop\n",
    )
    .expect("default application");
    let file = folder.path().join("note.txt");
    fs::write(&file, "plain text\n").expect("file");

    LinuxPlatformAdapter::new()
        .open_with_default_application(&file)
        .expect("opened");

    let opened = eventually("the application", || contents(&record));
    assert_eq!(opened.lines().next(), file.to_str());
}

#[test]
fn a_terminal_starts_in_the_folder() {
    let Some(desktop) = desktop() else { return };
    let folder = tempfile::tempdir_in(&desktop.root).expect("folder");
    let script = folder.path().join("terminal.sh");
    let record = folder.path().join("started");
    recorder(&script, &record);
    let file = folder.path().join("in here.txt");
    fs::write(&file, "content").expect("file");

    LinuxPlatformAdapter::new()
        .open_terminal(&file, script.to_str())
        .expect("started");

    let started = eventually("the terminal", || contents(&record));
    assert_eq!(started.lines().nth(1), folder.path().to_str());
}
