# 0454 Cloud-only OneDrive files through the OneDrive API, on unmetered networks only

Status: open
Priority: medium
Subsystem: backend
Depends on: 0444, 0424, 0425

## Context
Since 0444, thumbnails and semantic indexing skip cloud-only files in a synced folder, so they
get no thumbnail and are not indexed. Files in the local OneDrive sync folder
(`~/Library/CloudStorage/OneDrive-…` on macOS, `%UserProfile%\OneDrive…` on Windows) are also
reachable through the OneDrive web API when a OneDrive connection exists (0110). The photo job
(0425) already uses that API's reduced copies (0424) and keeps the bytes in memory. Doing the
same for cloud-only files in the sync folder gives thumbnails and index entries without
hydrating the file: the SSD does not fill up. Asking for a reduced copy, not the original, keeps
the network cost low too.

iCloud Drive has no public API, so iCloud placeholders stay skipped.

## Design
- **Sync-root resolver:** maps a local placeholder location to an `onedrive://` item. It finds
  the sync roots and their account and drive from the OneDrive client's settings (macOS:
  `~/Library/Group Containers/UBF8T346G9.OneDriveStandaloneSuite/` and the `CloudStorage`
  folder name; Windows: `HKCU\Software\Microsoft\OneDrive\Accounts\*\ScopeIdToMountPointPathCache`
  and `UserFolder`). A path relative to the root becomes `root:/relative/path`. SharePoint
  libraries synced as separate roots map to their own drive. With no matching connected account
  the resolver returns nothing, and the file stays skipped as today.
- **Reduced copies, never the original:**
  - **Thumbnail:** the OneDrive API's thumbnail at the size the grid asks for (0424's
    `ProviderPreview`).
  - **Image and video indexing (image vectors, captions):** the `large` thumbnail (about 1600 px)
    or `c{N}x{N}` at the embedder's input size. The image model scales down to a few hundred px
    anyway, so nothing is lost.
  - **Documents (PDF, Office, text):** text needs the content, and a thumbnail is only a picture
    of page one. Index the page-one picture as an image vector and record the text part as
    skipped (`OnlineOnly`). Download the full content into memory (never to disk) only under an
    opt-in "Index cloud documents up to N MB" setting, off by default.
- **Network gate:** this work runs only on an unmetered network, meaning home or office Wi-Fi or
  wired LAN. It does not run on a phone hotspot, a cellular connection or Low Data Mode, and it
  pauses when the network changes to one of those mid-job. Reads come from the OS:
  - macOS: `NWPathMonitor` `isExpensive` (true on an iPhone hotspot or cellular) and
    `isConstrained` (Low Data Mode).
  - Windows: `NetworkInformation.GetInternetConnectionProfile().GetConnectionCost()`,
    `NetworkCostType::Unrestricted` and not `Roaming`/`OverDataLimit`.
  - Linux: the NetworkManager `Metered` property (`GUESS_YES` counts as metered).
  - Unknown state counts as metered (fail safe).

  The gate is a small host-provided seam (`NetworkCost: Unmetered | Metered | Unknown`, plus a
  change stream) used by every background network job: this task, the photo annotation job
  (0425/0426), the OneDrive `/delta` sync and semantic model downloads. A job the user starts
  explicitly (open, copy) ignores it. In the browser host the gate reports the server machine's
  network.
- Jobs paused by the gate show "Waiting for Wi-Fi or LAN (metered connection)" and resume on
  their own. A setting "Allow background cloud work on metered networks" (off) overrides it.

## Acceptance Criteria
- A cloud-only photo in the local OneDrive folder gets a thumbnail and an image vector, and
  `open_read` on the local placeholder is never called (counting test double, as in 0444).
- Bytes fetched per photo are bounded by the requested thumbnail size (test asserts the request
  names a size and no `/content` call is made).
- Documents: page-one image vector only by default; full text only with the opt-in, under its
  size cap, in memory.
- With `NetworkCost::Metered` or `Unknown`, no OneDrive API request is made by this task, the
  photo job or delta sync; switching to `Unmetered` resumes them. Tests use a fake gate.
- Placeholders without a connected matching account, and all iCloud placeholders, stay skipped
  with `OnlineOnly`.
- Verified by hand on macOS with a real OneDrive Files On-Demand folder and an iPhone hotspot,
  and on Windows with a connection set as metered.

## Out of scope
- iCloud Drive (no API), Dropbox and Google Drive (possible later through their APIs).
