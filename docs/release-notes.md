# Paper Trail 0.9.0

## Highlights

- The TUI’s `:sync` window groups server setup, account and vault actions, and
  local and synced folder management. Use it in place of the old `:sync-*`,
  `:login-*`, `:folder-*`, and `:vault-*` commands.
- Sync shows its current phase. The TUI also reports the time, duration, and
  revision counts from the last successful run in the current session.
- The sync engine stores changes to its local journal in SQLite transactions,
  reducing disk writes. Idle sync skips a redundant server request, and the TUI
  does less work on redraws and autosave.
- Updated nine Rust dependencies, including SQLite and UniFFI.

On the next journal write, the client migrates the existing JSON journal to
SQLite at the same path. It preserves note IDs and sync checkpoints. Notes
continue to live as plain-text files. Back up the journal before upgrading if you
may need to return to an older client, since older clients cannot read the SQLite
journal. See the [encrypted sync guide](https://github.com/maennlse/paper-trail/blob/v0.9.0/docs/encrypted-sync.md).

Embedded Neovim requires an installed `nvim` 0.9+ executable and is not bundled.
Press F2, type `set editor neovim`, and Enter to enable it; F6 changes panes.
Personal configuration/plugins are trusted local code. Switching notes currently
resets the managed buffer's undo history. Browser policy may prevent the successful
login callback tab from closing automatically; manual close remains available.

## Downloads

- **iOS 26+, ARM64 (experimental):** `paper-trail-ios-arm64-unsigned.ipa` requires
  signing with your chosen sideloading tool before installation. It is not an
  App Store or TestFlight build. No Apple credentials are used in CI. See the
  [iOS build and sideloading guide](https://github.com/maennlse/paper-trail/blob/v0.9.0/docs/ios.md).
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
