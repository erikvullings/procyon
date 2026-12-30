//! Mounted volumes from `/proc/self/mountinfo` (task 0496).

use std::path::PathBuf;

use fm_platform::MountedVolume;

/// Filesystem types that are kernel plumbing or containers' layers, never a place to browse.
const PSEUDO_FILESYSTEMS: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "tmpfs",
    "cgroup",
    "cgroup2",
    "pstore",
    "bpf",
    "debugfs",
    "tracefs",
    "securityfs",
    "configfs",
    "fusectl",
    "mqueue",
    "hugetlbfs",
    "autofs",
    "binfmt_misc",
    "overlay",
    "squashfs",
    "ramfs",
    "efivarfs",
    "nsfs",
    "rpc_pipefs",
    "fuse.gvfsd-fuse",
    "fuse.portal",
    "fuse.snapfuse",
];

/// Mount points that hold system state, not user data.
const SYSTEM_PREFIXES: &[&str] = &[
    "/proc",
    "/sys",
    "/dev",
    "/run/credentials",
    "/snap",
    "/var/lib",
];

/// Undoes mountinfo's octal escapes (`\040` is a space, `\011` a tab, `\134` a backslash).
fn unescape(field: &str) -> String {
    let bytes = field.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let octal = bytes
            .get(index + 1..index + 4)
            .filter(|_| bytes[index] == b'\\')
            .and_then(|digits| std::str::from_utf8(digits).ok())
            .and_then(|digits| u8::from_str_radix(digits, 8).ok());
        match octal {
            Some(byte) => {
                out.push(byte);
                index += 4;
            }
            None => {
                out.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Every mount point in `/proc/self/mountinfo`, pseudo filesystems included: the volume
/// "top directories" the trash spec talks about.
#[must_use]
pub fn mount_points(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|line| line.split_once(" - ")?.0.split(' ').nth(4).map(unescape))
        .map(PathBuf::from)
        .collect()
}

/// Parses the body of `/proc/self/mountinfo` into user-visible volumes.
#[must_use]
pub fn parse_mountinfo(text: &str) -> Vec<MountedVolume> {
    let mut seen = std::collections::BTreeSet::new();
    let mut volumes = Vec::new();
    for line in text.lines() {
        // `id parent maj:min root mount-point options [optional…] - fstype source super-options`
        let Some((before, after)) = line.split_once(" - ") else {
            continue;
        };
        let fields: Vec<_> = before.split(' ').collect();
        let Some(mount_point) = fields.get(4).map(|field| unescape(field)) else {
            continue;
        };
        let Some(filesystem) = after.split(' ').next() else {
            continue;
        };
        if PSEUDO_FILESYSTEMS.contains(&filesystem)
            || SYSTEM_PREFIXES.iter().any(|prefix| {
                mount_point == *prefix || mount_point.starts_with(&format!("{prefix}/"))
            })
            || !seen.insert(mount_point.clone())
        {
            continue;
        }
        let name = if mount_point == "/" {
            "Computer".to_owned()
        } else {
            mount_point
                .rsplit('/')
                .next()
                .filter(|name| !name.is_empty())
                .unwrap_or(&mount_point)
                .to_owned()
        };
        volumes.push(MountedVolume {
            name,
            mount_point: PathBuf::from(mount_point),
            ejectable: false,
        });
    }
    volumes
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
23 22 0:5 / /dev rw,nosuid shared:2 - devtmpfs devtmpfs rw
24 22 0:21 / /proc rw,relatime - proc proc rw
25 22 0:22 / /sys rw - sysfs sysfs rw
26 22 0:23 / /run rw - tmpfs tmpfs rw
27 22 8:3 / /home rw,relatime - ext4 /dev/sda3 rw
28 22 8:17 / /run/media/me/USB\\040STICK rw - vfat /dev/sdb1 rw
29 22 0:50 / /var/lib/docker/overlay2/x/merged rw - overlay overlay rw
30 22 8:3 / /home rw,relatime - ext4 /dev/sda3 rw
31 22 0:60 / /snap/core/1 ro - squashfs /dev/loop0 ro
32 22 0:70 / /mnt/share rw - cifs //nas/share rw
garbage line
";

    #[test]
    fn keeps_real_volumes_and_drops_pseudo_and_duplicate_ones() {
        let volumes = parse_mountinfo(SAMPLE);

        let points: Vec<_> = volumes
            .iter()
            .map(|v| v.mount_point.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            points,
            ["/", "/home", "/run/media/me/USB STICK", "/mnt/share"]
        );
        assert_eq!(volumes[0].name, "Computer");
        assert_eq!(volumes[2].name, "USB STICK");
    }

    #[test]
    fn mount_points_keep_every_mount() {
        let points = mount_points(SAMPLE);

        assert!(points.contains(&PathBuf::from("/proc")));
        assert!(points.contains(&PathBuf::from("/run/media/me/USB STICK")));
        assert_eq!(points.len(), 11);
    }

    #[test]
    fn octal_escapes_decode_to_bytes() {
        assert_eq!(unescape("a\\040b\\011c\\134d"), "a b\tc\\d");
        assert_eq!(unescape("plain"), "plain");
        assert_eq!(unescape("trailing\\04"), "trailing\\04");
    }
}
