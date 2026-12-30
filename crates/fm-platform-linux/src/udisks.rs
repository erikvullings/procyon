//! Removable volumes and eject through UDisks2 (task 0496).
//!
//! What the service reports is read into a [`Snapshot`]; which volumes may be ejected and what
//! that takes is decided from the snapshot alone.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// A drive with something mounted here is the system's, however removable it claims to be (a
/// computer that boots from a stick).
const SYSTEM_MOUNTS: &[&str] = &["/", "/boot", "/boot/efi", "/efi", "/usr", "/var", "/home"];

/// A block device: a partition, a whole disk or an unlocked encrypted volume.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Block {
    /// D-Bus object path.
    pub(crate) object: String,
    /// The drive it is on.
    pub(crate) drive: Option<String>,
    /// For an unlocked encrypted volume, the block that holds the encrypted data.
    pub(crate) backing: Option<String>,
    /// UDisks2 `HintSystem`.
    pub(crate) system: bool,
    pub(crate) mount_points: Vec<PathBuf>,
}

/// A physical drive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Drive {
    pub(crate) removable: bool,
    pub(crate) ejectable: bool,
    pub(crate) can_power_off: bool,
    /// `usb`, `sdio` or empty.
    pub(crate) bus: String,
}

impl Drive {
    fn external(&self) -> bool {
        self.removable || self.ejectable || matches!(self.bus.as_str(), "usb" | "sdio")
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Snapshot {
    pub(crate) blocks: Vec<Block>,
    pub(crate) drives: BTreeMap<String, Drive>,
}

/// The steps that eject one volume's drive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EjectPlan {
    /// File systems to unmount: everything mounted from the drive.
    pub(crate) unmount: Vec<String>,
    /// Encrypted blocks to lock afterwards.
    pub(crate) lock: Vec<String>,
    pub(crate) drive: String,
    /// Eject the medium.
    pub(crate) eject: bool,
    /// Then switch the drive off.
    pub(crate) power_off: bool,
}

impl Snapshot {
    fn drive_of<'a>(&'a self, block: &'a Block) -> Option<&'a str> {
        block.drive.as_deref().or_else(|| {
            let backing = block.backing.as_deref()?;
            self.blocks
                .iter()
                .find(|other| other.object == backing)?
                .drive
                .as_deref()
        })
    }

    /// Drives that may be ejected.
    fn external_drives(&self) -> BTreeSet<&str> {
        let protected: BTreeSet<&str> = self
            .blocks
            .iter()
            .filter(|block| {
                block.system && !block.mount_points.is_empty()
                    || block.mount_points.iter().any(|point| {
                        SYSTEM_MOUNTS
                            .iter()
                            .any(|system| point == Path::new(system))
                    })
            })
            .filter_map(|block| self.drive_of(block))
            .collect();
        self.drives
            .iter()
            .filter(|(object, drive)| drive.external() && !protected.contains(object.as_str()))
            .map(|(object, _)| object.as_str())
            .collect()
    }

    /// The mount points of every volume that may be ejected.
    pub(crate) fn ejectable_mounts(&self) -> BTreeSet<PathBuf> {
        let drives = self.external_drives();
        self.blocks
            .iter()
            .filter(|block| {
                self.drive_of(block)
                    .is_some_and(|drive| drives.contains(drive))
            })
            .flat_map(|block| block.mount_points.iter().cloned())
            .collect()
    }

    /// How to eject the volume mounted at `mount_point`, when it may be ejected.
    pub(crate) fn plan(&self, mount_point: &Path) -> Option<EjectPlan> {
        let drives = self.external_drives();
        let drive = self
            .blocks
            .iter()
            .find(|block| block.mount_points.iter().any(|point| point == mount_point))
            .and_then(|block| self.drive_of(block))
            .filter(|drive| drives.contains(drive))?;
        let mounted: Vec<&Block> = self
            .blocks
            .iter()
            .filter(|block| self.drive_of(block) == Some(drive) && !block.mount_points.is_empty())
            .collect();
        let properties = self.drives.get(drive)?;
        Some(EjectPlan {
            unmount: mounted.iter().map(|block| block.object.clone()).collect(),
            lock: mounted
                .iter()
                .filter_map(|block| block.backing.clone())
                .collect(),
            drive: drive.to_owned(),
            eject: properties.ejectable,
            power_off: properties.can_power_off,
        })
    }
}

#[cfg(target_os = "linux")]
pub(crate) use bus::{eject, snapshot};

#[cfg(target_os = "linux")]
mod bus {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    use zbus::blocking::Connection;
    use zbus::zvariant::{ObjectPath, OwnedObjectPath, OwnedValue, Value};

    use super::{Block, Drive, Path, PathBuf, Snapshot};

    const SERVICE: &str = "org.freedesktop.UDisks2";
    const BLOCK: &str = "org.freedesktop.UDisks2.Block";
    const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
    const FILESYSTEM: &str = "org.freedesktop.UDisks2.Filesystem";
    const ENCRYPTED: &str = "org.freedesktop.UDisks2.Encrypted";

    type Properties = HashMap<String, OwnedValue>;
    type Objects = HashMap<OwnedObjectPath, HashMap<String, Properties>>;

    fn flag(properties: &Properties, name: &str) -> bool {
        properties
            .get(name)
            .and_then(|value| value.downcast_ref::<bool>().ok())
            .unwrap_or_default()
    }

    /// An object reference; UDisks2 says "none" with `/`.
    fn reference(properties: &Properties, name: &str) -> Option<String> {
        let path = properties
            .get(name)?
            .downcast_ref::<ObjectPath<'_>>()
            .ok()?;
        (path.as_str() != "/").then(|| path.as_str().to_owned())
    }

    fn mount_points(properties: &Properties) -> Vec<PathBuf> {
        properties
            .get("MountPoints")
            .and_then(|value| value.try_clone().ok())
            .and_then(|value| Vec::<Vec<u8>>::try_from(value).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|mut bytes| {
                // NUL-terminated byte strings.
                bytes.retain(|&byte| byte != 0);
                PathBuf::from(OsString::from_vec(bytes))
            })
            .collect()
    }

    fn read(connection: &Connection) -> zbus::Result<Snapshot> {
        let reply = connection.call_method(
            Some(SERVICE),
            "/org/freedesktop/UDisks2",
            Some("org.freedesktop.DBus.ObjectManager"),
            "GetManagedObjects",
            &(),
        )?;
        let objects: Objects = reply.body().deserialize()?;
        let mut snapshot = Snapshot::default();
        for (object, interfaces) in objects {
            let object = object.as_str().to_owned();
            if let Some(drive) = interfaces.get(DRIVE) {
                snapshot.drives.insert(
                    object.clone(),
                    Drive {
                        removable: flag(drive, "Removable"),
                        ejectable: flag(drive, "Ejectable"),
                        can_power_off: flag(drive, "CanPowerOff"),
                        bus: drive
                            .get("ConnectionBus")
                            .and_then(|value| value.downcast_ref::<&str>().ok())
                            .unwrap_or_default()
                            .to_owned(),
                    },
                );
            }
            if let Some(block) = interfaces.get(BLOCK) {
                snapshot.blocks.push(Block {
                    drive: reference(block, "Drive"),
                    backing: reference(block, "CryptoBackingDevice"),
                    system: flag(block, "HintSystem"),
                    mount_points: interfaces
                        .get(FILESYSTEM)
                        .map(mount_points)
                        .unwrap_or_default(),
                    object,
                });
            }
        }
        Ok(snapshot)
    }

    /// D-Bus calls run on a thread of their own, clear of any async runtime of the caller.
    fn on_own_thread<T: Send>(work: impl FnOnce() -> zbus::Result<T> + Send) -> zbus::Result<T> {
        std::thread::scope(|scope| {
            scope
                .spawn(work)
                .join()
                .unwrap_or_else(|_| Err(zbus::Error::Failure("the D-Bus call failed".into())))
        })
    }

    /// What UDisks2 reports now.
    pub(crate) fn snapshot() -> zbus::Result<Snapshot> {
        on_own_thread(|| read(&Connection::system()?))
    }

    fn call(
        connection: &Connection,
        object: &str,
        interface: &str,
        method: &str,
    ) -> zbus::Result<()> {
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        connection
            .call_method(Some(SERVICE), object, Some(interface), method, &(options,))
            .map(drop)
    }

    /// Ejects the drive of the volume at `mount_point`. `Ok(false)` when it may not be ejected.
    pub(crate) fn eject(mount_point: &Path) -> zbus::Result<bool> {
        on_own_thread(|| {
            let connection = Connection::system()?;
            let Some(plan) = read(&connection)?.plan(mount_point) else {
                return Ok(false);
            };
            // A busy file system refuses here, before anything was switched off.
            for object in &plan.unmount {
                call(&connection, object, FILESYSTEM, "Unmount")?;
            }
            for object in &plan.lock {
                call(&connection, object, ENCRYPTED, "Lock")?;
            }
            if plan.eject {
                call(&connection, &plan.drive, DRIVE, "Eject")?;
            }
            if plan.power_off {
                // Everything is unmounted, so a drive that stays powered is still safe to pull.
                let _ = call(&connection, &plan.drive, DRIVE, "PowerOff");
            }
            Ok(true)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(object: &str, drive: Option<&str>, mounts: &[&str]) -> Block {
        Block {
            object: object.into(),
            drive: drive.map(str::to_owned),
            mount_points: mounts.iter().map(PathBuf::from).collect(),
            ..Block::default()
        }
    }

    fn usb() -> Drive {
        Drive {
            ejectable: false,
            can_power_off: true,
            bus: "usb".into(),
            ..Drive::default()
        }
    }

    fn snapshot() -> Snapshot {
        Snapshot {
            blocks: vec![
                block("sda1", Some("internal"), &["/"]),
                block("sda2", Some("internal"), &["/data"]),
                block("sdb1", Some("stick"), &["/media/a"]),
                block("sdb2", Some("stick"), &["/media/b"]),
                block("sdb3", Some("stick"), &[]),
                // An unlocked encrypted partition on another stick.
                block("sdc1", Some("vault"), &[]),
                Block {
                    backing: Some("sdc1".into()),
                    ..block("dm-0", None, &["/media/secret"])
                },
            ],
            drives: BTreeMap::from([
                ("internal".into(), Drive::default()),
                ("stick".into(), usb()),
                ("vault".into(), usb()),
            ]),
        }
    }

    #[test]
    fn only_volumes_on_external_drives_are_ejectable() {
        assert_eq!(
            snapshot().ejectable_mounts(),
            ["/media/a", "/media/b", "/media/secret"]
                .map(PathBuf::from)
                .into()
        );
        assert_eq!(snapshot().plan(Path::new("/data")), None);
        assert_eq!(snapshot().plan(Path::new("/nowhere")), None);
    }

    #[test]
    fn ejecting_unmounts_everything_on_the_drive() {
        let plan = snapshot().plan(Path::new("/media/b")).expect("plan");

        assert_eq!(plan.unmount, ["sdb1", "sdb2"]);
        assert!(plan.lock.is_empty());
        assert_eq!(
            (plan.drive.as_str(), plan.eject, plan.power_off),
            ("stick", false, true)
        );
    }

    #[test]
    fn an_encrypted_volume_is_unmounted_then_locked() {
        let plan = snapshot().plan(Path::new("/media/secret")).expect("plan");

        assert_eq!(plan.unmount, ["dm-0"]);
        assert_eq!(plan.lock, ["sdc1"]);
        assert_eq!(plan.drive, "vault");
    }

    #[test]
    fn a_removable_drive_holding_the_system_is_never_ejected() {
        let mut snapshot = snapshot();
        snapshot.blocks[0].drive = Some("stick".into());

        assert!(!snapshot.ejectable_mounts().contains(Path::new("/media/a")));
        assert_eq!(snapshot.plan(Path::new("/media/a")), None);
    }
}
