# Paper Trail 0.8.2

## Highlights

- Crash-safe conflict-copy publication reuses the same identity after interruptions.
  Rejection of a fresh note ID stops sync instead of recursively generating copies.
- Local filename collisions, stale pin/language settings, and internal staging
  files no longer cause unnecessary uploads or repeated sync revisions.
- iOS uses the same twelve folder-color presets as GTK and TUI, preserves custom
  colors, and honors successive remote color updates without false conflicts.
- Native Liquid Glass add-folder and sync buttons in the iOS sidebar; background
  sync no longer adds progress text above the note list.
- Independent edit/disconnect icon buttons in iOS Preferences. Disconnecting now
  requires confirmation and never deletes local files or remote notes.
- Native drag-and-drop on iOS folder badges without visible handles; long-press
  menus and accessible Move Up/Down reordering remain available.
- Correct iOS bundle version metadata and packaging checks for both device and
  simulator apps. All platforms use the unified release version 0.8.2.

The local sync journal upgrades to **version 4** without resetting note IDs or
checkpoints. Older clients cannot reopen an upgraded local profile. Back up notes
and sync journals before upgrading; existing duplicate/conflict copies are not
automatically deleted. Plain-text files remain authoritative; no Automerge or
replacement note database is introduced.

Sync is experimental and has not had an independent security audit. Local working
files and comparison baselines remain plaintext. **Upgrade the server and all clients
before using permanent folder deletion.** The server upgrades SQLite schema 1 to 2;
older server binaries then refuse to open it. After erasure, legacy/stale clients
fail closed instead of resurrecting data. Existing vault passphrases and recovery
keys remain valid. Deletion retains encrypted catalog metadata and content-free
history receipts; independent server backups and previously downloaded copies are
not erased. See [encrypted sync setup and security boundaries](https://github.com/maennlse/paper-trail/blob/v0.8.2/docs/encrypted-sync.md).

Embedded Neovim requires an installed `nvim` 0.9+ executable and is not bundled.
Press F2, type `set editor neovim`, and Enter to enable it; F6 changes panes.
Personal configuration/plugins are trusted local code. Switching notes currently
resets the managed buffer's undo history. Browser policy may prevent the successful
login callback tab from closing automatically; manual close remains available.

## Downloads

- **iOS 26+, ARM64 (experimental):** `paper-trail-ios-arm64-unsigned.ipa` requires
  signing with your chosen sideloading tool before installation. It is not an
  App Store or TestFlight build. No Apple credentials are used in CI. See the
  [iOS build and sideloading guide](https://github.com/maennlse/paper-trail/blob/v0.8.2/docs/ios.md).
- **GTK desktop, Linux x86_64/aarch64:** `paper-trail-gtk-linux-ARCH.flatpak` is the
  recommended download (replace `ARCH` with `x86_64` or `aarch64`). Flatpak installs the separate GNOME runtime from Flathub
  as needed; the bundle does not include the runtime for offline installation.
- **Native GTK, Linux x86_64/aarch64:** `paper-trail-gtk-linux-ARCH.tar.gz` requires
  compatible GTK/libadwaita/GtkSourceView and glibc libraries. It is not static.
  The archive includes installation guidance and exact build/dependency details.
- **TUI:** choose `paper-trail-tui-<target>.tar.gz` (Linux/macOS) or `.zip`
  (Windows), for x86_64 or ARM64. Linux builds are fully static musl executables.
  Windows builds use the static C runtime plus Windows system DLLs. macOS builds
  link only Apple system libraries dynamically. No GTK, Python, or Rust install
  is needed for built-in TUI editing; external editing and optional embedded Neovim
  require a separate editor executable.
- **Sync server:** choose `paper-trail-server-<target>.tar.gz` (Linux/macOS) or
  `.zip` (Windows), for the same six x86_64/ARM64 targets as the TUI. Linux builds
  are fully static; Windows uses the static CRT and system DLLs; macOS uses only
  Apple system libraries dynamically. SQLite and cryptography are bundled, but an
  OIDC provider and HTTPS reverse proxy must be configured separately. Each archive
  includes deployment guidance and no credentials or database.

Documentation is included in the archives. `SHA256SUMS` and per-asset `.sha256`
files are attached. macOS/Windows binaries are not signed or notarized.

## Changes
