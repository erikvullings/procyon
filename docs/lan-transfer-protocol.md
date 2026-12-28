# Local-network transfer protocol, version 1

Sends files between two computers running Procyon (desktop), task 0453. Implementation:
`crates/fm-lan`; host side: `crates/fm-application/src/remote/lan_transfer.rs`.

## Scope and threats

Off until switched on. Only loopback, private, link-local and IPv6 unique-local addresses are
accepted and connected to. Assumed: others on the network can read, change and forge packets and
announcements. Not covered: malware already running as the person, on either computer.

## Discovery

DNS-SD service `_procyon._udp.local.` with TXT `id` (device UUID) and `name`. It is a hint only:
nothing is trusted because of an announcement.

## Transport

QUIC with TLS 1.3, ALPN `procyon-lan`. Both sides present a self-signed certificate that the
device keeps; TLS proves possession of its key. A device is identified by the SHA-256 of that
certificate. No certificate authority is involved. One bidirectional stream per connection.

## Messages

`u32` big-endian length, then JSON with a `type` field. At most 16 KiB from a device that is not
paired (32 MiB from a paired one, for the file list). File contents follow as raw bytes.

Every connection starts with `hello {version, deviceId, name}`. Another version is answered with
`refused {reason: "version"}`.

## Pairing

The device being paired with shows six digits, valid for two minutes and for **one attempt**.

1. `pair {exchange}`: SPAKE2 (Ed25519 group) message of the initiator, code as password.
2. `pairReply {deviceId, name, exchange, proof}`: proof = HMAC-SHA256(key, "procyon-lan responder"
   ‖ initiator certificate hash ‖ responder certificate hash).
3. `pairProof {proof}`: the same with "procyon-lan initiator".
4. `paired`. Each side stores the other's id, name and certificate hash.

The certificate hashes are those each side saw in TLS, so a device in the middle cannot relay the
proofs. A wrong code gives no offline test of other codes.

## Transfer

The sender checks the receiver's certificate hash before sending anything; the receiver refuses
offers from unpaired certificates (`refused {reason: "notPaired"}`).

1. `offer {transfer, manifest}`: entries `{path: [name, …], kind: "folder" | "file", size}`,
   folders before their contents.
2. The receiver's person accepts (choosing a folder and what happens to taken names) or declines:
   `accepted` / `refused {reason: "declined"}`.
3. Per file: `file {index}` → `resume {offset, skip}` → the bytes from `offset` →
   `checksum {sha256}` of the whole file → `stored {intact}`. A damaged file is sent once more.
4. `finished` → `completed`.

A sender uses the same `transfer` id for the same selection to the same device, so sending again
after a broken connection continues. For a file that had already been placed the receiver answers
`resume` with the whole size, checks the sender's checksum against it, and does not copy it again.
A receiver takes one attempt at a transfer at a time, and refuses `finished` while files are
missing.

Folders merge with folders that are there; the conflict choice applies to files. A file where a
folder is needed fails the transfer.

## Receiving safely

- Each name is one plain file name valid on macOS, Windows and Linux: no separators, `..`,
  control characters, `:*?"<>|`, trailing dot or space, Windows device names, or the staging prefix
  `.procyon-incoming-`.
- At most 100 000 entries and 64 levels; no name twice (compared without case).
- Exactly the declared number of bytes is read for each file.
- Files arrive in `.procyon-incoming-<sender>-<transfer>` inside the chosen folder and are moved
  into place after the checksum. Symbolic links in the way are refused.
- "Keep both" and "skip" never overwrite (a hard link, or on file systems without them a newly created file,
  either of which fails on a taken name).

## Trust

A paired device whose offers are always accepted can create any new file below the chosen folder,
including hidden ones; it can never overwrite. Do not choose a home folder for that.

The private key and paired devices are in `lan.json` in the settings folder, readable by the
person only (on Windows through the profile's permissions). Settings export leaves it out.

## Limits of version 1

- No free-space check before accepting.
- File times and permissions are not carried.
- A staging folder of an abandoned transfer stays until deleted by hand.
- A stranger can use up a shown pairing code (the person asks for a new one).
