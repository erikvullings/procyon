# Performance benchmarks

End-to-end timings of what a person does, not of single functions (those are the criterion benches
in `crates/*/benches`).

## Method

```bash
cargo build --release -p fm-server -p fm-cli
node scripts/benchmark-host.mjs
```

The script starts a release `fm-server` on loopback, builds its fixtures in a temporary directory,
takes the median of three runs and removes everything afterwards. Listing is timed until the last
page arrives over HTTP, so it excludes drawing. Copies are compared with `cp -R` (`robocopy` on
Windows) of the same tree on the same volume. Files are in the page cache. On APFS Procyon may clone a
file where `cp -R` (without `-c`) writes it out, which favours Procyon. The temporary folder is not
in the Spotlight index, so the search time includes asking it, getting nothing and walking.

## Results: http host, 2026-12-30

macOS (Darwin 27.3.0), Apple M4 Max, 128 GiB, internal APFS disk. A development machine with other
programs running, so treat differences under about 20% as noise.

| Scenario | Procyon | Native copy |
| --- | --- | --- |
| List 1,000 entries: first page / all | 6 ms / 10 ms | |
| List 10,000 entries: first page / all | 50 ms / 94 ms | |
| List 100,000 entries: first page / all | 574 ms / 974 ms | |
| Server memory after listing 100,000 | 167 MiB | |
| Copy 10,000 small files in 100 folders | 5.9 s | 5.9 s |
| Copy one 4 GiB file | 2.3 s | 0.8 s |
| Name search over 100,000 entries (one match, whole folder) | 247 ms | |

The small-file row was 28.2 s until [task 0563](../TASKS/0563-small-file-copy-overhead.md) (2026-12-31) and was
measured again afterwards, on its own; the other rows are from the earlier run. `cp -R` itself varied between
4.1 and 5.9 s across runs. The machine runs Microsoft Defender, which inspects a new file the first time it is
opened; most of the gain comes from not opening copied files again.

## Name index (task 0564), 2026-12-31

`cargo nextest run --release -p fm-name-index measure --run-ignored only --no-capture`, one run,
the same Mac. The first row walks a real developer tree (`NAME_INDEX_ROOT`); the others are a
made-up table of 20 names to a folder, so they measure the table and not the disk.

| Index | Build | Saved | Load | Search |
|---|---|---|---|---|
| 659,400 real entries | 15.6 s | 29 MB | 40 ms | 15 ms |
| 1,000,000 made up | not measured | 49 MB | 62 ms | 18 ms |
| 4,000,000 made up | not measured | 198 MB | 248 ms | 70 ms |

Catching up the real tree after loading took 81 ms (nothing had changed). The made-up run, both
sizes, peaked at 929 MB of memory.

## Not measured yet

- The packaged desktop app: first paint, fully listed, sort and filter, and the WebView's memory.
- Finder and File Explorer, which need timing by hand.
- Trashing 20,000 files: the script will not fill the user's Trash.
- A CI job that keeps these numbers from regressing.
