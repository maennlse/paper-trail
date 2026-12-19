# Paper Trail TUI

`paper-trail-tui` is a Ratatui terminal frontend sharing Paper Trail's portable
core and filesystem storage. It needs no GTK, Python, Rust installation, network
service, or third-party runtime libraries on the destination machine.
The built-in editor is the default. Optional embedded Neovim requires an installed
`nvim` executable (0.9+); it is not bundled or needed for built-in editing.

## Run

Download the archive for your OS and CPU from GitHub Releases, or the
**Standalone TUI** workflow's artifacts for development builds. Check its SHA-256
checksum and extract it. Linux/macOS archives retain
the executable permission. Run in an interactive terminal:

```sh
./paper-trail-tui
./paper-trail-tui --notes-dir /path/to/existing/notes
./paper-trail-tui --config /path/to/paper-trail/settings.json
```

On Windows, use `paper-trail-tui.exe` in Windows Terminal or another terminal with
ANSI/VT support. Paths passed as CLI arguments need normal shell quoting when
they contain spaces. `--help` and `--version` work without an interactive terminal.

The first run creates only the default notes directory. Explicit folders must
already exist. Without `--config`, the TUI prefers existing native desktop
settings, then existing Linux Flatpak settings, then native defaults. Native
config locations follow the platform (XDG on Linux, Application Support on macOS,
and the roaming application-data directory on Windows). If both native and
Flatpak settings exist, use `--config` to select Flatpak explicitly.

## Embedded Neovim (optional)

![Real Neovim embedded alongside Paper Trail folders and notes](../data/screenshots/tui-neovim.png)

To put **real Neovim inside the editor pane**, open the Paper Trail command prompt
with **F2**, type `set editor neovim`, and press Enter. Folder and note columns stay
visible. The choice is saved in the profile's `tui.json`; existing profiles continue
using the built-in editor until you opt in.

- In the Neovim pane, `:`, `/`, Tab, H/L, Ctrl combinations, counts, registers,
  macros, undo/redo, completion and syntax highlighting belong to Neovim—not the
  built-in Vim-style emulation.
- **F2** opens Paper Trail commands from any pane; **F6 / Shift-F6** changes panes.
  Type commands after the displayed `:` without adding another colon. For example,
  F2 → `sync` → Enter opens Encrypted Sync; F2 → `q` saves and quits the app.
- Mouse input and bracketed paste are forwarded to Neovim inside its pane.
  `--no-mouse` is still respected. Resizing the terminal resizes the embedded UI.
- Normal Neovim configuration/plugins load by default. For predictable defaults,
  use F2 → `set nvim-config clean`; restore your configuration with
  `set nvim-config user`. Changing that option restarts the child after saving.
  Neovim settings such as line numbers, wrapping, and its colorscheme come from
  Neovim; Paper Trail's corresponding built-in-editor settings do not override them.
- F2 → `set editor builtin` saves and returns to the self-contained editor.
  Missing/unresponsive Neovim produces an actionable error, not a silent switch.
  At startup failure, text remains available in the built-in editor for that session;
  the saved preference is not overwritten.

### Saving and safety

The selected note is a Neovim **`acwrite` buffer**. Its `:write` / `:wq` goes through
Paper Trail's existing conditional filesystem adapter, so another editor's changes
cannot be overwritten merely by using `:w!`. Standard `BufWritePre`/`BufWritePost`
hooks run for Neovim's manual writes. Background autosave stays host-driven and does
not run Neovim's write hooks or interrupt Insert mode. Use F2 → `saveas PATH` for a
new recovery copy; writing the managed buffer to another filename through Neovim
is rejected. Local files, encrypted formats, account binding and vault keys do not
change. Sync protects the active managed buffer even while focus is in a sidebar.

Paper Trail mirrors real buffer changes independently. If the Neovim child exits
or crashes, latest **observed** text is retained, automatic saving pauses, and focus
returns to Notes. Enter restarts Neovim; F2 → `w` saves, `saveas PATH` preserves a
copy, or `refresh!` explicitly discards pending edits. Neovim's `:q`/`:q!` closes the
editor child, not Paper Trail; it does not silently discard the host's retained text.
Use Paper Trail's F2 → `q!` when you explicitly want to discard and quit the app.

Only the selected note is managed by Paper Trail. Navigating/reloading creates a
fresh managed buffer (undo history is not retained across note switches). Help and
plugin buffers can be displayed, but other files opened directly inside Neovim are
not automatically adopted as Paper Trail notes. Use the sidebars for note selection.
Do not override the managed buffer's `buftype`/`BufWriteCmd` if you rely on the host's
save protections. GUI-specific UI extensions, terminal clipboard escape protocols,
and every possible plugin interaction are not emulated by the single-grid frontend.

Your Neovim configuration/plugins are **trusted local code**, with normal filesystem
and process access; they are not sandboxed. They can see plaintext notes just as an
external editor can. The private stdio bridge sends note text/UI input, **not OAuth
tokens, vault keys, or passphrases**. Managed buffers disable swap files and the child
uses `-i NONE` to avoid shared ShaDa history; Paper Trail handles note saving/recovery.
User plugins may still write their own caches or launch programs. Clean mode avoids
loading personal configuration/plugins.

## Keys and editing (built-in editor)

Three panes show folders, notes, and the editor. **H / L** switches panes left/right;
**Tab / Shift-Tab** also works. In insert mode, H and L remain typed characters.
Use **j/k** or arrows to browse: the highlighted note is immediately previewed
without moving keyboard focus. **Enter** focuses the editor; the note is already
loaded. Pending edits are saved before a different note is shown, and a failed
save leaves the original note, selection, and edits intact.

The folder column defaults to **7 terminal cells**, configurable with
`:set folder-width 7` through `:set folder-width 30`. Existing custom widths are preserved;
`:path` opens a wrapping, scrollable full-path dialog. Below 80 columns the folder
pane hides automatically; pane navigation skips it. Open `:sync`, press Tab
for **Folders**, then press **f** for local folder actions.

The note column uses automatic sizing by default. Set a fixed width with
`:set note-width N` (10–80 terminal cells), or restore automatic sizing with
`:set note-width auto`. The preference is saved in `tui.json`; on narrow terminals
the rendered width shrinks as needed to leave at least 20 cells for the editor.

The folder column shows only **[All]** and GTK-style two-letter badges, without
numbers, leading markers, or full names. The active folder badge is underlined.
All stays first and does not change folder numbers used by
the **Open Folder by Path** prompt or `:move NUMBER`. `:path` shows full folder information.
No special icon font is needed.
Folder badges and note titles use GTK's exact shared RGB presets and custom
colors, including in All/search views. Focused rows use the folder color with
contrasting text. Exact color matching needs a true-color terminal; the overall
terminal background/theme is unchanged.

Note rows show the title, then the filename only on an aligned second line.
After the title, **●** marks the displayed note and **\*** marks a pinned note.
Colored highlighting marks the focused list selection, and a cyan border identifies keyboard focus. A contextual footer shows
navigation/editing shortcuts and editor mode.

**Mouse support** is enabled by default: single-click notes to preview, click a
folder to open it while keeping focus in Folders, click panes to focus, and click editor text to position the
cursor. The wheel browses lists or scrolls the editor/help under the pointer.
Editor hit testing accounts for scroll position, line numbers, tabs, and wide
characters. Start with `--no-mouse` to retain native terminal mouse selection;
terminals that support it also permit Shift-drag to bypass application capture.
Mouse capture is released before external editing and when the TUI exits.

**?** shows scrollable help. List **/** searches filenames, titles, and full note bodies
across saved folders; **Esc** clears the filter. **p** toggles a selected note's pin.

The default built-in editor uses a practical Vim-style subset, **not full Vim compatibility**:

| Keys                            | Action                                       |
| ------------------------------- | -------------------------------------------- |
| `i`, `a`, `I`, `A`              | Insert / append at cursor or line boundary   |
| `o`, `O`                        | Insert a line below / above                  |
| `Esc`                           | Return to normal mode                        |
| `h j k l`, `w b`, `0 $`, `gg G` | Cursor movement                              |
| `v`, then movement              | Visual selection                             |
| `y`, `d` / `x` in visual mode   | Copy / cut selection                         |
| `x`, `dd`, `yy`, `p`            | Delete character/line, copy line text, paste |
| `u`, `Ctrl-R`                   | Undo / redo                                  |
| `/`, `n`, `N` in editor         | Literal find, next / previous match          |
| `Ctrl-N`, `Ctrl-S`, `Ctrl-Q`    | New note, save, save and quit                |

Counts, macros, registers, Vim plugins, and system-clipboard integration are not
implemented. Copy/paste uses an internal editor register; terminal bracketed
paste is supported in insert mode. Long lines scroll horizontally rather than
soft-wrap. Syntax highlighting and desktop-only features such as printing are
not part of this frontend.

## Commands

Press **:** in built-in normal mode, or **F2** from either editor, type a command,
then **Enter**. **Esc** cancels, and **F1** opens Paper Trail help. `:` inside
the Neovim pane belongs to Neovim.

**Tab / Shift-Tab** completes commands and `:set` options. `:move` completes
directory paths and saved folder numbers, and `:saveas` completes files and
directories. In `:sync`, the local folder prompts also complete folders,
saved folder numbers, and preset colors. Paths with
spaces or Unicode and `~/` home paths are supported. A unique directory can be
completed further with another Tab. Suggestions appear above the prompt and
never execute a command; Enter is still required. Typing, pasting, or Backspace
starts a new completion cycle. Tab switches panes only when no prompt is open.

Open `:sync` to configure the server, sign in, manage the vault, or run sync.
Press Tab for **Folders** and **f** to manage local folders. The sidebar’s
**All** row shows notes from every opened folder.

| Command                                      | Action                                                            |
| -------------------------------------------- | ----------------------------------------------------------------- |
| `:w`, `:q`                            | Save / save and quit; failed saves prevent quitting               |
| `:q!`                                        | Explicitly discard pending edits and quit                         |
| `:new [NAME]`, `:rename NAME`                | Create / rename a note                                            |
| `:move PATH` or `:move NUMBER`               | Move into an existing folder                                      |
| `:sync`                                      | Open the sync and folder management window                         |
| `:search TEXT`                               | Search across opened folders                                      |
| `:pin`                                       | Toggle the current note's pin                                     |
| `:delete`                                    | Delete current note after typing `yes` and Enter                  |
| `:replace 'OLD' 'NEW'`                       | Undoable replacement of all literal matches                       |
| `:refresh`                                   | Rescan folders and reload the current note if clean               |
| `:saveas PATH`                               | Save pending text into a new file, never overwrite                |
| `:refresh!`                                   | Discard current edits and rescan                |
| `:set number`, `:set nonumber`               | TUI-only line-number preference                                   |
| `:set folder-width N`                        | TUI-only folder width, 7–30 terminal cells                        |
| `:set note-width N` or `auto`                | TUI-only note width, 10–80 cells, or automatic sizing             |
| `:set editor builtin/neovim`                 | Choose the built-in or embedded Neovim editor                     |
| `:set nvim-config clean/user`                | Choose Neovim defaults or personal config/plugins                 |
| `:path`                                      | Show the full highlighted folder/current note path                |

Paths after `:move`, `:rename`, and `:saveas` can contain spaces without
quotes. `:replace` arguments use shell-style quotes. Moves and renames resolve
filename collisions without overwriting another note. Deletion permanently
removes the file, rather than using a desktop trash service.

## Shared data and safety

### Device-code sign-in (including SSH)

Open `:sync`, select **Server URL**, enter your HTTPS sync server, and choose
**Save Sync Configuration**. Review the server and identity-provider URLs, then
type `yes` to trust the issuer. Use PageUp/PageDown to scroll the trust details.
Esc rejects the issuer. During discovery, **Cancel Operation** or Esc discards
the pending result. To review discovery for a saved profile, open **Server URL**,
confirm the URL with Enter, and save again.

Existing legacy profiles remain usable without resetting accounts or vaults.
New setup accepts only the HTTPS server URL; manual issuer/client/scopes arguments
are rejected. Servers must provide `/v1/auth/config`.
Discovery failures never silently replace saved values. An unchanged accepted issuer
needs no new confirmation; a change stops authentication/sync and requires reviewing
setup. Existing journal-bound identities require a separate profile and notes
directory, not an issuer/account migration. Non-interactive shared-client calls
reject unconfirmed changes. See [configuration ownership and precedence](encrypted-sync.md#configuration-ownership-and-precedence).

Choose **Sign In with Device Code** for OAuth Device Authorization (RFC 8628).
Open the displayed HTTPS verification URL on another trusted device, enter the
short-lived code, and approve the sign-in you started. Esc returns to Encrypted
Sync, where **Show Verification URL and Code** reopens the instructions. Use
**Cancel Operation** or Ctrl-C to cancel. You can close the window and continue
editing while authorization is pending. Codes disappear on cancellation,
completion, denial, or expiry.

For example, allocate a terminal when connecting remotely:

```sh
ssh -t HOST '/path/to/paper-trail-tui --no-mouse'
```

Configure the public native client to allow the **Device Authorization** grant
(`urn:ietf:params:oauth:grant-type:device_code`), plus Refresh Token for
`offline_access`. Keep the same issuer, client ID and API-audience scopes. No client
secret, callback listener, forwarded port or browser installation is needed on the
SSH host. Choose **Sign In with Local Browser** for browser/PKCE sign-in on
the TUI host. GTK's Sign In uses browser/PKCE. An issuer without a discovered device
authorization endpoint produces an actionable error, not a browser fallback.

SSH sessions (detected by `SSH_CONNECTION`/`SSH_TTY`) and Linux terminals without
`DISPLAY`/`WAYLAND_DISPLAY` keep tokens in memory only. They do not read, write or
delete desktop-keyring credentials, including on refresh/sign-out, so no hidden
keyring-unlock prompt is required. Other graphical sessions still use platform
secure storage when available, with memory-only fallback and no plaintext token file.
In a graphical session, Tab in the masked create/unlock/change-passphrase prompt
toggles **Remember password in keyring** (off by default). Remembered passwords
use Secret Service on Linux, visible in Seahorse. Anyone with access to your
unlocked keyring can unlock sync. Subsequent launches restore login, unlock the
vault, and sync automatically. **Lock Vault** pauses auto-unlock until the next launch.
**Sign Out** removes both the saved login and password. SSH/headless sessions do not
offer this option. See [remembered credentials](encrypted-sync.md#user-flow).

After approving device sign-in, choose **Unlock Vault** and enter your
passphrase in the masked terminal prompt. **Never enter that passphrase on the
provider's verification page.** The SSH host must be trusted: it holds the plaintext working
files and the vault key in memory after unlock. Cancellation stops client polling,
not the provider's open approval page. An in-flight HTTPS call may take up to its
timeout to finish. If approval/identity validation has already committed, the UI
says cancellation is too late. Choose **Sign Out** to clear that session.

Choose **Create Encrypted Vault** on the first device and save the recovery key.
Once the vault is unlocked, choose **Sync Now** or check **Refresh Status**.
The sync window and terminal status bar show the current phase while a run is
active. The sync window also shows the time, duration, and revision counts of
the last successful run during this TUI session.
Local files remain plaintext. See [encrypted sync](encrypted-sync.md) for setup
and limitations.

In **Encrypted Sync**, select **Folders** or press Tab. Use arrows or `j`/`k`
to move, and Space or a mouse click to toggle a folder. Enter saves the whole
configuration. Tab returns to **Connection & Account** with your draft intact.
Esc or Ctrl-C closes the window and discards unsaved choices. Use PageUp/PageDown
to scroll the list and `i` to see the full name, path, and ID.
Both bookmarked local folders and known remote folders appear. Unselecting keeps
local and remote notes; selecting a remote-only folder uses its existing mapping
or the configured download root. Unchecking every folder is supported without
resetting the vault, journal, or mappings. Automatic sync pauses while this dialog
is open; saving a stale configuration is rejected instead of overwriting changes
from another frontend. Editor contents are never replaced by selection changes.
Highlight an opened folder in **Folders** and press **`f`** or click **Local
folders**. From that menu you can show its notes, close it on this device, change
its color, or move it in the sidebar. You can also open a folder by path or show
notes from all opened folders. Local folder actions take effect immediately.
Closing a folder keeps its files and pauses sync on this device. To resume sync,
reopen the folder and check it in **Folders**.

For a published folder, **`d` or Delete** opens **Delete from Server** confirmation
(sign in and unlock first). **Cancel is selected by default**: use Tab/Left/Right
to choose the destructive action, then Enter. Up/Down, PageUp/PageDown and the mouse
wheel scroll the warning on small terminals. This permanently erases server note
content/history while keeping local files and offline edits on every device.
The retained deleted-folder marker prevents automatic re-upload. Server backups
are managed separately; upgrade the server and clients before using deletion.

Retained local folders whose previous sync identity was deleted stay in the normal
list marked **local**, without a checkbox. Select one and press **`s`** to confirm
**Sync as New Folder**; this assigns fresh folder/note identities and does not
restore erased history. Server-only deletion markers and unavailable local
directories are hidden. There is no separate tombstone list or tab.

Both operations keep the picker open and preserve other unsaved selections.
While deletion runs, toggling and Save are paused; errors appear inside the picker.
Esc may close the picker, but **does not cancel a confirmed deletion or undo a
confirmed resync**. Those operations take effect independently of saving/cancelling
the selection draft. Automatic sync resumes after the picker closes.

In **Folders**, press `m` on a synced folder to choose its local directory.
Press `a` to review and accept a conflicting remote name and color. The
**Connection & Account** section has the default download directory and the
automatic download setting. When an ambiguous legacy assignment needs review,
select its row and use Left/Right to choose the destination folder, then save.
Empty folders sync too. Directory scans remain non-recursive.

Notes, bookmarks, pins, folder colors, and language overrides share the desktop
format. TUI preferences live in `tui.json` alongside the selected settings file;
desktop window/layout preferences are not changed by TUI commands. Settings
updates preserve unknown fields, merge unrelated concurrent changes, and reject
conflicting changes. After a settings conflict, restart to reload preferences;
save any pending text first.

Both frontends check note contents before autosaving. If another client changed
the file, the save is blocked, pending text remains in memory, and TUI autosave
pauses. Use `:saveas PATH` for a separate copy or `:refresh!` to discard your edits
explicitly. Cooperating Paper Trail writers use advisory lockfiles beneath
`.papertrail-locks/`; those directories are not notes. Unrelated editors do not
honor these locks: content checks detect existing changes, but cannot prevent an
external write racing the final filesystem operation. Avoid editing the same
note simultaneously in unrelated programs.

Autosave runs after 350 ms of inactivity and updates the saved note in the list.
Use `:refresh` to rescan for files changed outside Paper Trail. Quit normally before
closing a terminal.
On a terminal error or Unix termination signal, terminal state is restored and
pending text is saved if possible. If a save fails, the TUI attempts a separate
recovery file under the platform's local data directory, `paper-trail/recovery/`,
and prints its path. Forced termination (`SIGKILL`, a power failure, or killing a
Windows process) cannot guarantee recovery of edits not yet autosaved.

## Build and distribution

```sh
cargo run --locked --bin paper-trail-tui
cargo test --locked -p papertrail-core -p papertrail-storage -p papertrail-tui
cargo build --release --locked --bin paper-trail-tui
```

Building the TUI requires Rust 1.89 or newer. Its dependency graph excludes
GTK/GLib. The six-target CI matrix builds,
tests, verifies linkage, and packages:

| OS      | Architectures | Linking                                                                     |
| ------- | ------------- | --------------------------------------------------------------------------- |
| Linux   | x86_64, ARM64 | Fully static musl; no ELF interpreter or shared-library dependencies        |
| Windows | x86_64, ARM64 | Static Rust dependencies and C runtime; built-in Windows system DLLs remain |
| macOS   | x86_64, ARM64 | Static Rust dependencies; Apple system libraries remain dynamically linked  |

macOS does not support fully static executables. Artifacts are not signed or
notarized; OS download-security prompts can apply. Build on an older supported
macOS SDK/deployment target if compatibility with older macOS versions is needed.

For a static Linux build, install the musl compiler and Rust target, then run:

```sh
rustup target add x86_64-unknown-linux-musl
cargo build --release --locked --target x86_64-unknown-linux-musl --bin paper-trail-tui
python3 build-aux/package_tui.py x86_64-unknown-linux-musl
```

Windows MSVC builds use `RUSTFLAGS="-C target-feature=+crt-static"` with an explicit
`--target`. `build-aux/package_tui.py` rejects dynamically linked Linux builds,
Windows artifacts importing the dynamic MSVC/UCRT runtime, and non-system macOS
dependencies. Python is build tooling only; it is not included in the executable.
