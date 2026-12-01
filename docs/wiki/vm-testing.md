# Testing the macOS app in a virtual machine

> **Status: Implemented (manual procedure).** Used for the desktop pass that found and fixed the bugs listed in the [CHANGELOG](../../CHANGELOG.md) entry "bugs found by a full desktop test in a macOS 27 VM". The guest ran macOS 27.2, not macOS 26; nothing here says how macOS 26 behaves.

A Tart macOS VM lets an agent or a contributor drive the real macOS app with real mouse and keyboard input **without using the host desktop**: no windows open on the host, no focus changes, no pointer movement. Automated tests stay the contract ([Testing](../../AGENTS.md#testing)); this is the manual on-device check the owner would otherwise do, and the PR states what it did not show.

## What it is good for here

- The bundle: does `dist/Reframe.app` start, draw its icons and list the starter packs on a machine that has no Qt or Homebrew? (It did not: [macOS bundle](./mobile-build.md#macos-bundle).)
- Panels, menus, dialogs, the player and the timeline reached the way a user reaches them.
- Exports: every preset written by the app, read back with `ffprobe` on the host.
- Crash recovery: `kill -9` the app in the guest, start it again, open the project.
- QML warnings: run the app with its output in a log and read it (`qml:` lines are bugs).

## What it cannot show

GPU and Metal differences from the owner's Mac, audio devices (voice-over recording from a microphone was not tested), camera, full-screen, Command-key shortcuts and Home/End over VNC, other macOS versions than the guest's, phones and tablets.

## Setup

```bash
brew install cirruslabs/cli/tart                      # once
tart list                                             # reuse an existing VM; each is about 39 GB
tart clone ghcr.io/cirruslabs/macos-golden-gate-base reframe-test-vm   # only if none exists
python3 -m venv ~/.cache/tart-vm-testing/venv && ~/.cache/tart-vm-testing/venv/bin/pip install vncdotool Pillow
```

Keep 15 GB or more free on the host. Never delete a VM or an image without the owner's say-so. Stop the VM when done (`tart stop`).

## Boot headless and drive it

```bash
tart run --no-graphics --vnc-experimental --dir=share:$HOME/reframe-vm-share reframe-test-vm &
# prints vnc://:PASSWORD@127.0.0.1:PORT (one-time password; keep it out of commits and PRs)
tart exec reframe-test-vm sw_vers -productVersion     # record the guest version in the report
```

- The guest agent (`tart exec`) runs as `admin` with passwordless `sudo`.
- If the guest has no network (the host firewall can block DHCP), set a manual address: `tart exec VM sudo networksetup -setmanual Ethernet 192.168.64.51 255.255.255.0 192.168.64.1`.
- The screen is 1600x1000 points; the VNC framebuffer is 2x. Send input with [vncdotool](https://github.com/sibson/vncdotool) in points times 2.
- Find controls by name in the accessibility tree: a small Swift program (`swiftc`, run in the guest with `tart exec`) walks `AXUIElement` for the `reframe-app` process and prints role, name and frame. Qt Quick `Accessible.name` is the name; a control without one cannot be found, which is itself a finding.

The agent skill `tart-vm-testing` carries the scripts (`vm-up.sh`, `vnc.py`, `vmui.py`, `axtool.swift`) and the full list of input quirks.

## Input quirks measured on macOS 27

- Wheel buttons are inverted over VNC: if a list does not scroll, send the opposite direction before reporting a bug, then confirm the bug against the unmodified build. (The Details panel really did not scroll; the same check showed that a "file name underscore became a hyphen" report was the typing quirk below.)
- Shifted characters and capitals need Shift held. A bare key press of `_` arrives as `-`, which once looked like the app renaming `exp1_basic` to `exp1-basic`.
- Command-key chords are unreliable; use menus or the accessibility press action and say that Command shortcuts were not tested.
- A failed key combo can leave modifiers pressed: release them first in every script.
- The native Open/Save panels drop the first characters typed after `/` if typed too fast.

## Getting the build into the guest

1. Build the bundle on the host: `scripts/package-macos.sh` (needs Qt; see [Mobile Build](./mobile-build.md#macos-bundle)). It ends with a `--selftest` of the bundle.
2. Send it as a tarball: `tar -C dist -cf - Reframe.app | tart exec -i VM tar -C /Users/admin -xf -`. Copying through the shared folder breaks the framework symlinks.
3. For quick iteration, a release binary can be relinked (`install_name_tool` to `@executable_path/../Frameworks/...` for every Homebrew Qt and vendored FFmpeg path), dropped into a bundle that already has the frameworks, and re-signed ad hoc (`codesign --force --deep --sign -`). A raw `target/release/reframe-app` fails with `dyld: Library not loaded`.
4. Run it with its output in a file (`nohup open ... ` or the executable directly) and read the file after each step.

## Evidence

- A control worked if the accessibility tree, the log or a file says so. Screenshots are for the report and for your eyes; [AGENTS.md](../../AGENTS.md#testing) forbids them as automated test evidence.
- Export checks: `ffprobe -show_streams -show_format` on the host against the shared folder (codec, size, frame rate, duration, audio).
- List in the PR what was not verified, and which macOS version the guest ran.
