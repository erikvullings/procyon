# SFTP download throughput (task 0504)

Date: 2026-12-20. Machine: one Apple-silicon Mac, everything on loopback.

## Setup

- Server: the system OpenSSH `sshd` (user-run, port 2299, key login, `internal sftp-server`).
- Latency: a small TCP proxy (`proxy.py`, asyncio) that delays each chunk by half the round trip in
  each direction, keeping throughput unlimited. RTT 0 means no proxy. This models delay only, not
  loss or a bandwidth cap; `tc netem` was not available on macOS.
- File: 256 MiB random data (not the 1 GiB in the task: the slowest case would have taken minutes
  per run). One run per cell, no averaging, so differences under about 10 % are noise.
- Clients: Procyon (`cargo run --release -p fm-vfs-sftp --example bench_download`, which reads
  through `SftpFileSystemProvider::open_read`), OpenSSH `sftp get`, and `rsync -e ssh`.
- Only downloads were measured. Uploads, a real remote server and 1 GiB files were not.

## Results (MiB/s, higher is better)

| RTT | Procyon before 0504 (calculated) | Procyon, pipelined reads, 2 MiB window | Procyon, pipelined reads, 32 MiB window | OpenSSH `sftp` | `rsync -e ssh` |
| --- | --- | --- | --- | --- | --- |
| 0 ms | not measured | 430 | not re-measured | 423 | 235 |
| 30 ms | about 1 (one 32 KiB block per round trip) | 29.7 | 265 | 43.6 | 45.7 |
| 100 ms | about 0.3 | 9.4 | 88.7 | 15.0 | 15.8 |

"Before" is arithmetic (block size / RTT), not a run: the old reader was replaced before the
benchmark existed.

## What the numbers say

- Pipelining alone reached 68 % of OpenSSH at 30 ms and 63 % at 100 ms, short of the target
  (within 20 %).
- Both OpenSSH and Procyon were then limited by the SSH channel window (2 MiB), which allows one
  window per round trip: 2 MiB / 0.03 s is about 66 MiB/s at best. Raising Procyon's window to
  32 MiB (`fm-ssh`, `CHANNEL_WINDOW`) removed that cap. At 30 ms the proxy and the CPU are the
  limit, so 265 MiB/s is not a network figure.
- OpenSSH's client could match this with a larger window too; the comparison shows what the
  defaults do, not what the protocol allows.
- Memory: a larger window lets a server send up to 32 MiB per channel before we read it; the
  reader keeps at most 64 requests of up to 255 KiB in flight.
