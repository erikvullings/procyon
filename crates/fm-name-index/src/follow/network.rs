//! Network drives: changes made by other computers are not reported there.

use std::path::Path;

#[cfg(target_os = "macos")]
pub(super) fn is_network(folder: &Path) -> bool {
    const MNT_LOCAL: u32 = 0x1000;
    rustix::fs::statfs(folder).is_ok_and(|system| system.f_flags & MNT_LOCAL == 0)
}

#[cfg(target_os = "linux")]
pub(super) fn is_network(folder: &Path) -> bool {
    // NFS, SMB, CIFS, SMB2 and FUSE (sshfs and the like).
    const REMOTE: [u32; 5] = [0x6969, 0x517B, 0xFF53_4D42, 0xFE53_4D42, 0x6573_5546];
    rustix::fs::statfs(folder).is_ok_and(|system| {
        // Magic numbers are 32 bits, however wide the field is on this machine.
        REMOTE.contains(&(system.f_type as u32))
    })
}

/// Only a `\\server\share` path is recognised; a mapped drive letter is not.
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub(super) fn is_network(folder: &Path) -> bool {
    use std::path::{Component, Prefix};
    matches!(
        folder.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(prefix.kind(), Prefix::UNC(..) | Prefix::VerbatimUNC(..))
    )
}
