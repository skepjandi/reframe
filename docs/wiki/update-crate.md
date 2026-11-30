# Update crate

> **Status: Implemented (Windows and Linux).** Crate `reframe-update` (`reframe_update`). The editor looks for a newer GitHub Release, downloads it, verifies it and replaces itself. macOS, iOS and Android ship only through their stores and update there: on those platforms `Platform::current()` is `None`, the HTTPS stack is not linked, and the Updates entry never appears. Not verified: a run of the installer on real Windows or a real AppImage (the install logic is tested on macOS with temporary folders; the HTTPS transport was run once against the real `v1.0.0` release from macOS).

## What the user sees

- **Check for updates** in the editor's menu (More actions), shown only where the install can update itself. It opens the Updates dialog: the running version, whether a newer release is published, its notes, **Install**, then **Restart now**.
- **Off until chosen.** "Check for updates when reframe starts" is a switch in the dialog, off by default. With it on, one check runs at start-up at most once a day. Nothing is sent but the HTTPS request for the latest release; there is no identifier, no version report, no telemetry ([Security](./security.md#network)).
- A newer release found while the dialog is closed shows a toast with a **View** action.
- Restarting goes through the same unsaved-changes guard as opening another project.

## How it works

```mermaid
flowchart LR
  A[GET api.github.com/.../releases/latest] --> B[parse_offer: tag, draft, sizes]
  B -->|newer| C[GET SHA256SUMS.txt]
  C --> D[download package, size-capped, SHA-256 on the fly]
  D -->|hash equals the published one| E[Target::install]
  D -->|anything else| F[delete the download, change nothing]
  E --> G[relaunch, quit]
```

| Module | Role |
|---|---|
| `release` | `Platform` (asset names), `parse_offer`, `checksum_for`. Only the tag, the draft/prerelease flags, asset sizes and notes are read from the API JSON; the package and checksum URLs are **built** from the pinned repository and the validated `v<MAJOR.MINOR.PATCH>` tag, never copied from the response. |
| `fetch` | `Fetch` trait (open an https URL, read bytes), `get` with a size cap, and `Http` (feature `http`): `ureq` over `rustls` (ring) with the operating system's trust store (`rustls-platform-verifier`), https only, five redirects, one-hour overall timeout. |
| `apply` | `check` and `apply`: the two jobs. `apply` refuses a download longer or shorter than the published size or whose SHA-256 differs from `SHA256SUMS.txt`, and the downloaded file never outlives the call. |
| `install` | `Target::detect/install/relaunch/clean_leftovers`. |
| `prefs` | `updates.json` in the app config directory: `auto_check`, `last_check`. Damaged files read as the defaults. |
| `controller` | The Qt-free state machine (`idle`, `checking`, `up_to_date`, `available`, `downloading`, `ready`, `failed`) and the JSON snapshot QML reads. |

The QObject is `Updater` in `crates/app/src/updater.rs`: `state` (the JSON), `setConfigDir`, `check`, `install`, `setAutoCheck`, `restart`. Jobs run on worker threads and publish through `qt_thread().queue`. QML is `UpdateDialog.qml` plus the menu entry in `EditorShell.qml`.

## What may update itself

| Platform | Updatable when | Installing |
|---|---|---|
| Linux x86_64 | Running as the AppImage (`$APPIMAGE` names an existing file) | The new AppImage is downloaded next to the old one and renamed over it (atomic; the running process keeps its inode). The execute bits are kept. |
| Windows x86_64 | The folder holding `reframe-app.exe` contains `reframe-package.txt` (written by `scripts/package-windows.sh`) | Windows cannot overwrite or delete the files of a running program but can rename them: every file the package (or the previous update) owns becomes `<name>.reframe-old`, the new files move in, and those backups are deleted at the next start. The exact backup paths are recorded in `.reframe-old-files`; only they are deleted, so a user file that merely ends in `.reframe-old` is safe, and an install refuses to overwrite such a file. The owned files are listed in `.reframe-files`, which each update writes; files the user put in the folder are never renamed or deleted. A failure part-way renames everything back. A build run from `target/` has no marker and is never touched. |
| Everything else | Never | Store builds and development runs report `supported: false`. |

The zip is unpacked into `<install>/.update-staging/` (same volume, so installing is a rename) after checks: entries must sit under `Reframe/`, no path may escape it, no links, at most 20 000 entries and 4 GiB unpacked, and `reframe-app.exe` and the marker must be present. A folder the user cannot write to (for example under `Program Files`) fails with the operating system's message and changes nothing.

## Trust

The download is trusted because it came over TLS from `github.com/skepjandi/reframe/releases/download/<tag>/` (certificates checked against the operating system's store) **and** its SHA-256 equals the one in the same release's `SHA256SUMS.txt`. That catches corruption, truncation and a hostile CDN or mirror. It does **not** protect against someone who can publish to the repository's releases, because they would publish matching checksums. [Security](./security.md#network) calls the update channel "signed"; a detached signature (ed25519 over `SHA256SUMS.txt`, public key compiled in, private key a CI secret) needs the owner's key and a release-workflow step and is **not** implemented. Windows Authenticode signing is likewise not done ([Store Release](./store-release.md#desktop-releases-github)).

## Tests

`cargo test -p reframe-update` (no Qt, no network): version parsing and ordering, release JSON including hostile tags/sizes/JSON and the "URLs are built, not copied" rule, checksum-file parsing, tampered/short/long downloads leave the old install intact, the Windows folder swap (replace, stale files from the manifest, user files preserved across two updates, damaged manifest, rollback after a failed move, leftovers cleanup), hostile zips (`..`, absolute, outside `Reframe/`, empty, missing executable or marker), `Target::detect` for dev builds, the state machine and the preferences throttle. The transport is faked through `Fetch`; `cargo clippy -p reframe-update --features http` compiles the real one.
