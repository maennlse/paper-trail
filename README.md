# Paper Trail

![Paper Trail logo](data/icons/io.github.maennlse.paper-trail.svg)

**Your notes. Plain text. Desktop, terminal, or iOS.**

[![Release](https://img.shields.io/github/v/release/maennlse/paper-trail)](https://github.com/maennlse/paper-trail/releases/latest)
[![Build](https://github.com/maennlse/paper-trail/actions/workflows/rust.yml/badge.svg)](https://github.com/maennlse/paper-trail/actions/workflows/rust.yml)
[![Standalone TUI](https://github.com/maennlse/paper-trail/actions/workflows/tui.yml/badge.svg)](https://github.com/maennlse/paper-trail/actions/workflows/tui.yml)
[![iOS build](https://github.com/maennlse/paper-trail/actions/workflows/ios.yml/badge.svg)](https://github.com/maennlse/paper-trail/actions/workflows/ios.yml)
[![Lint](https://github.com/maennlse/paper-trail/actions/workflows/super-linter.yml/badge.svg)](https://github.com/maennlse/paper-trail/actions/workflows/super-linter.yml)
[![Built with Rust](https://img.shields.io/badge/built_with-Rust-dea584?logo=rust)](https://www.rust-lang.org/)
[![TUI platforms: Linux, Windows, macOS](https://img.shields.io/badge/TUI-Linux%20%C2%B7%20Windows%20%C2%B7%20macOS-4c8eda)](docs/tui.md)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](https://www.gnu.org/licenses/gpl-3.0.html)

Paper Trail is a local-first note app written in Rust, with a native GNOME desktop
app, a portable terminal client, and an experimental native iOS client.
Your notes stay in ordinary text files.
Optional client-side end-to-end encrypted sync uses a separately deployed server;
the server does not hold the decryption key. Local-only use needs no account.

> [!IMPORTANT]
> This project is completely vibe coded.

## Make room for your thoughts

- **Keep it simple.** Create, search, edit, and autosave plain-text notes.
- **Stay organized.** Multiple folders, pinned notes, folder colors, and search
  across folders.
- **Keep control.** Safe renames and moves, atomic saves, and conflict detection
  when desktop and terminal share notes.
- **Feel at home.** Native desktop dialogs, light/dark appearance, fonts, zoom,
  find/replace, and printing.
- **Work from the terminal.** Built-in Vim-style editing or optional embedded
  [real Neovim](docs/tui.md#embedded-neovim-optional), your external editor, instant
  previews, mouse navigation, and command completion—without GTK.

## See it in action

### Native GNOME desktop

![Paper Trail desktop showing colored folders, pinned notes, and the plain-text editor](data/screenshots/gtk-editor.png)

### Terminal client

![Paper Trail TUI showing matching folder colors, All notes, and an editor preview](data/screenshots/tui.png)

Open `:sync` to configure the server, sign in, unlock the vault, or run sync.
Press Tab within the window to open the
[interactive sync-folder checklist](data/screenshots/tui-sync-folders.png).
Use Space or click to toggle a folder and Enter to save.

Screenshots show the actual applications with isolated demonstration notes.

### Native iOS client · experimental

<img src="data/screenshots/ios-library.png" alt="Paper Trail on iPhone showing colored folders and pinned notes" width="280"> <img src="data/screenshots/ios-editor.png" alt="Paper Trail Runestone editor on iPhone with find, share, and local-save status" width="280">

The iOS app uses a Runestone editor with find, a colored folder rail, pinned notes,
native swipe actions, note moves, and native sharing. Separate local-save and sync
feedback keeps persistence status clear. Real simulator captures are exported by the
[Unsigned iOS workflow](https://github.com/maennlse/paper-trail/actions/workflows/ios.yml)
in its `paper-trail-ios-screenshots` artifact;
see [screenshot capture instructions](docs/ios.md#readme-screenshots).

## Get Paper Trail

[**Download the latest release →**](https://github.com/maennlse/paper-trail/releases/latest)

| Experience            | Platforms                              | Download               |
| --------------------- | -------------------------------------- | ---------------------- |
| Desktop · recommended | Linux x86_64                           | Flatpak bundle         |
| Desktop · native      | Linux x86_64                           | GTK executable archive |
| Terminal              | Linux, Windows, macOS · x86_64 & ARM64 | Standalone archive     |

Every release includes documentation and SHA-256 checksums. Native GTK downloads
need compatible system libraries; Flatpak installs its separate GNOME runtime as
needed. TUI downloads need no GTK, Python, or Rust installation.

[Desktop installation guide](docs/desktop-release.md) ·
[Terminal guide & keybindings](docs/tui.md)

### Experimental iOS client

A native iOS 26+ SwiftUI client shares the Rust core through UniFFI. Build an
**unsigned IPA** using the manual **Unsigned iOS** GitHub Actions workflow, then
sign/install it with a sideloading tool such as iLoader. No Apple signing
credentials are needed in CI. See the [iOS build and sideloading guide](docs/ios.md).
Tagged releases include `paper-trail-ios-arm64-unsigned.ipa`; simulator apps
remain available only as CI artifacts.

## Plain files, lasting notes

New notes are UTF-8 `.txt` files, stored in `~/Documents/Paper Trail` by default.
Choose another local folder whenever you like. Existing regular files, including
extensionless notes, work too; existing notes and settings need no conversion.

If a saved folder becomes unavailable, Paper Trail retains its bookmark and
metadata and lets you restore access. It does not move or delete your notes.

## Build local downloads

```sh
python3 build-aux/build_local.py
```

Choose Desktop, TUI, Server, or all supported components, then confirm the build.
The interactive helper writes archives and checksums to a fresh directory under
`dist/local/`, without installing tools or overwriting earlier output.

For unattended builds:

```sh
python3 build-aux/build_local.py --components tui,server --non-interactive
```

Native builds are clearly labeled; verified standalone packages require the
matching toolchain. See [local build options and prerequisites](docs/building.md#local-build-artifacts-interactive).

## Explore further

- [Build, run, and test from source](docs/building.md)
- [Encrypted sync, server setup, and security boundaries](docs/encrypted-sync.md)
- [Short sync architecture note](docs/sync-architecture.md)
- [Terminal usage and standalone targets](docs/tui.md)
- [Release process](docs/releases.md)
- [Report an issue](https://github.com/maennlse/paper-trail/issues)
