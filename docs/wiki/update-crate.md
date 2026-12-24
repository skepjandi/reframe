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
  B -->|newer| C[GET SHA256SUMS.txt and its signature]
  C -->|a trusted key signed it for this version| D[download package, size-capped, SHA-256 on the fly]
  D -->|hash equals the published one| E[Target::install]
  D -->|anything else| F[delete the download, change nothing]
  E --> G[relaunch, quit]
```

| Module | Role |
|---|---|
| `release` | `Platform` (asset names), `parse_offer`, `checksum_for`. Only the tag, the draft/prerelease flags, asset sizes and notes are read from the API JSON; the package and checksum URLs are **built** from the pinned repository and the validated `v<MAJOR.MINOR.PATCH>` tag, never copied from the response. |
| `fetch` | `Fetch` trait (open an https URL, read bytes), `get` with a size cap, and `Http` (feature `http`): `ureq` over `rustls` (`aws-lc-rs`) with the operating system's trust store (`rustls-platform-verifier`), https only, five redirects, one-hour overall timeout. |
| `apply` | `check` and `apply`: the two jobs. `apply` refuses a download longer or shorter than the published size or whose SHA-256 differs from `SHA256SUMS.txt`, and the downloaded file never outlives the call. |
| `signature` | The compiled-in public keys, the signed message and `verify`. |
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

An update is installed only when all of these hold, in this order:

1. The release data and files come over TLS from the pinned repository (certificates checked against the operating system's store).
2. The offered version is newer than the running one.
3. `SHA256SUMS.txt.sig` is an Ed25519 signature by one of the keys in `crates/update/keys/release.txt`, compiled into the app, over the text `reframe update v1`, the offered version and the exact bytes of `SHA256SUMS.txt` (`signature::signed_message`). **Nothing is downloaded before this passes.**
4. The package has the published size and the SHA-256 that file lists.

The private key is only on the owner's computer, never on GitHub. So someone who takes over the repository, its workflows or a maintainer's account can publish a release but cannot make an installed app accept it. Because the version is signed too, an old, genuinely signed release cannot be offered again as a new one. What remains: a stolen private key together with the right to publish, and holding updates back (an app simply sees no newer version). Two keys are compiled in, so a lost one can be replaced: [Store Release](./store-release.md#signing-a-release).

`aws-lc-rs` checks the signature. It is already part of the build through `rustls`. Windows Authenticode signing is a separate question and not done ([options](./store-release.md#windows-code-signing-not-decided)).


## Tests

`cargo test -p reframe-update` (no Qt, no network): version parsing and ordering, release JSON including hostile tags/sizes/JSON and the "URLs are built, not copied" rule, checksum-file parsing, refusal of a missing signature, a foreign key, a changed list and an old release under a new version before anything is downloaded, tampered/short/long downloads leave the old install intact, the Windows folder swap (replace, stale files from the manifest, user files preserved across two updates, damaged manifest, rollback after a failed move, leftovers cleanup), hostile zips (`..`, absolute, outside `Reframe/`, empty, missing executable or marker), `Target::detect` for dev builds, the state machine and the preferences throttle. The transport is faked through `Fetch`; `cargo clippy -p reframe-update --features http` compiles the real one.
