// SPDX-License-Identifier: GPL-3.0-or-later
use crate::app::{App, Focus, PromptKind};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(crate) const NOTE_ROW_HEIGHT: usize = 2;

pub const KEYS: &str = r#"PAPER TRAIL — TERMINAL HELP

H/L or Tab/Shift-Tab   Switch panes (H/L type normally in insert mode)
j/k or arrows         Browse; highlighted notes preview automatically
Enter                 Open folder / focus editor
Click                 Select folder/note or focus a pane; position cursor
Mouse wheel           Browse lists / scroll editor or help
--no-mouse            Disable capture for native terminal text selection
/                     Search all notes (lists), or find in editor
p                     Toggle highlighted note's pin
Ctrl-N / Ctrl-S       New note / save
Ctrl-Q                Save, persist settings, and quit
Esc                   Normal mode / cancel prompt / clear list search
● marks the displayed note; * marks pinned notes (after the title).
Colored badges/text match GTK colors; cyan border marks focus.

VIM SUBSET (not a full Vim emulator)
i a I A o O           Insert / append / new line
h j k l w b 0 $       Move; gg / G jump top / bottom
v                     Visual selection; y copies, d/x cuts
x dd yy p             Delete character/line, copy line, paste
u / Ctrl-R            Undo / redo (including replacement)
/ text, n / N         Literal find, next / previous match

NOTES & FILES (: opens the prompt; Enter executes)
:w / :q               Save / save and quit; :q! discards edits and quits
:new [NAME]           Create note; :rename NAME; :move PATH or NUMBER
:pin                  Toggle pin on the current note
:delete               Type yes and Enter to confirm
:search TEXT          Search filename/title/full content across folders
:replace 'OLD' 'NEW'   Replace all literal matches (undoable)
:refresh              Rescan folders and reload the current note if clean
:saveas PATH          Save edits to a new file (never overwrites)
:refresh!             Discard current edits and rescan

FOLDERS
Sidebar All          Show notes from all opened folders
:sync → Folders → f  Open, close, color, and reorder local folders

EDITOR & DISPLAY
:set number           Or :set nonumber (TUI-only preference)
:set folder-width 7   Folder column width, 7–30; hidden below 80 columns
:set note-width 24    Note column width, 10–80; auto restores automatic sizing
:set editor neovim    Real Neovim embedded in the editor pane (nvim 0.9+)
:set editor builtin   Return to the built-in editor
:set nvim-config clean/user  Isolated defaults / your normal config/plugins
F1 / F2               Paper Trail help / command prompt, including in Neovim
F6 / Shift-F6         Next/previous pane; Neovim keeps Tab, H/L and :
:path                 Show the full highlighted folder/current note path

SYNC
:sync                 Server setup, sign-in, vault, sync status, and folders
                      Tab switches between Connection & Account and Folders
Tab / Shift-Tab       Complete commands/options/paths while : prompt is open

Paths after :move, :rename, :saveas may contain spaces
without quotes; :replace uses shell-style quoted arguments.
Autosave runs 350 ms after editing. Failed saves prevent preview switches.
On conflict, edits remain in memory and autosave pauses; :saveas preserves
a separate copy. Quit normally before closing your terminal.
External changes are checked on save. :refresh reads changes from disk.

Arrows / PgUp / PgDn / mouse wheel scroll help. Esc closes."#;

fn block(title: String, active: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .title(title)
        .border_style(Style::default().fg(if active { Color::Cyan } else { Color::DarkGray }))
}

pub fn panes(area: Rect, folder_width: u16, note_width: Option<u16>) -> [Rect; 3] {
    let folders = if area.width >= 80 {
        folder_width.clamp(7, 30)
    } else {
        0
    };
    let notes = note_width
        .map(|width| width.clamp(10, 80))
        .unwrap_or_else(|| (area.width / 4).clamp(20, 36))
        .min(area.width.saturating_sub(folders).saturating_sub(20));
    let columns = Layout::horizontal([
        Constraint::Length(folders),
        Constraint::Length(notes),
        Constraint::Min(20),
    ])
    .split(area);
    [columns[0], columns[1], columns[2]]
}

fn ellipsize(text: &str, width: usize) -> String {
    if text.width() <= width {
        return text.into();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in text.chars() {
        let size = c.width().unwrap_or(0);
        if used + size >= width {
            break;
        }
        out.push(c);
        used += size;
    }
    out.push('…');
    out
}

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if let Some(picker) = &mut app.sync_settings {
        picker.area = Rect::default();
        picker.local_button = Rect::default();
    }
    if area.width < 55 || area.height < 10 {
        app.panes = [Rect::default(); 3];
        frame.render_widget(
            Paragraph::new(
                "Please enlarge the terminal to at least 55 × 10. Ctrl-Q saves and quits.",
            ),
            area,
        );
        return;
    }
    let login_height =
        if app.device_prompt.is_some() && (app.sync_settings.is_none() || area.height >= 16) {
            5
        } else {
            0
        };
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(3), Constraint::Length(2 + login_height)])
        .split(area);
    let columns = panes(
        vertical[0],
        app.preferences.folder_width,
        app.preferences.note_width,
    );
    app.panes = columns;
    app.folders_visible = columns[0].width > 0;
    if !app.folders_visible && app.focus == Focus::Folders {
        app.focus = Focus::Notes;
    }
    render_folders(frame, app, columns[0]);
    render_notes(frame, app, columns[1]);
    let title = app
        .session
        .current
        .as_ref()
        .map(|n| {
            n.path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        })
        .unwrap_or_else(|| ":new to create a note".into());
    let dirty = if app.session.is_dirty() { " [+]" } else { "" };
    let engine = app
        .neovim
        .as_ref()
        .map(|nvim| format!("Neovim · {}", nvim.grid.mode))
        .unwrap_or_else(|| {
            if app.preferences.editor == crate::config::EditorBackend::Neovim {
                format!("Builtin (Neovim unavailable) · {:?}", app.editor.mode)
            } else {
                format!("{:?}", app.editor.mode)
            }
        });
    app.editor.area.set_block(block(
        format!("{title}{dirty} · {engine}"),
        app.focus == Focus::Editor,
    ));
    app.editor
        .area
        .set_cursor_line_style(Style::default().add_modifier(Modifier::UNDERLINED));
    app.editor
        .area
        .set_cursor_style(if app.focus == Focus::Editor {
            Style::default().add_modifier(Modifier::REVERSED)
        } else {
            Style::default()
        });
    app.editor
        .area
        .set_line_number_style(if app.preferences.hide_numbers {
            Style::default()
        } else {
            Style::default().fg(Color::DarkGray)
        });
    if app.preferences.hide_numbers {
        app.editor.area.remove_line_number();
    }
    app.editor.track_view(
        columns[2].width.saturating_sub(2),
        columns[2].height.saturating_sub(2),
    );
    if let Some(neovim) = &mut app.neovim {
        let border = block(
            format!("{title}{dirty} · {engine}"),
            app.focus == Focus::Editor,
        );
        let inner = border.inner(columns[2]);
        frame.render_widget(border, columns[2]);
        neovim.resize(inner.width, inner.height);
        neovim.render(inner, frame.buffer_mut(), app.focus == Focus::Editor);
    } else {
        frame.render_widget(&app.editor.area, columns[2]);
    }
    if let Some((config, previous)) = &app.pending_auth {
        frame.render_widget(Clear, vertical[0]);
        frame.render_widget(
            Paragraph::new(format!(
                "{}\n\nPageUp/PageDown scroll. Type yes below to accept, or Esc to reject.",
                papertrail_sync::auth::config::trust_description(previous.as_ref(), config)
            ))
            .wrap(Wrap { trim: false })
            .scroll((app.help_scroll, 0))
            .block(Block::bordered().title("Trust This Identity Provider?")),
            vertical[0],
        );
    }
    let status = if let Some(prompt) = &app.prompt {
        let prefix = match prompt.kind {
            PromptKind::Command => ":",
            PromptKind::NotesSearch | PromptKind::Find => "/",
            PromptKind::Delete => "Delete note? Type yes: ",
            PromptKind::Unlock => "Vault passphrase: ",
            PromptKind::CreateVault => "New strong vault passphrase (16+ characters): ",
            PromptKind::RecoverVault => "Recovery key: ",
            PromptKind::ChangePassphrase => "New strong vault passphrase (16+ characters): ",
            PromptKind::ConfirmRecovery => "Saved the recovery key? Type yes: ",
            PromptKind::ConfirmIssuer => "Trust the displayed identity provider? Type yes: ",
            PromptKind::SyncServer => "HTTPS server URL: ",
            PromptKind::SyncDownloadDirectory => "Download directory: ",
            PromptKind::SyncFolderPath => "Local directory for folder: ",
            PromptKind::OpenLocalFolder => "Folder path or sidebar number: ",
            PromptKind::LocalFolderColor => "Folder color (preset or #rrggbb): ",
        };
        let text = if prompt.kind.secret() {
            "•".repeat(prompt.text.chars().count())
        } else {
            prompt.text.clone()
        };
        let input = format!("{prefix}{text}");
        if matches!(
            prompt.kind,
            PromptKind::SyncServer
                | PromptKind::SyncDownloadDirectory
                | PromptKind::SyncFolderPath
                | PromptKind::OpenLocalFolder
                | PromptKind::LocalFolderColor
        ) && input.width() > usize::from(area.width)
        {
            let tail: String = text
                .chars()
                .rev()
                .scan(prefix.width() + 1, |used, ch| {
                    *used += ch.width().unwrap_or(0);
                    (*used <= usize::from(area.width)).then_some(ch)
                })
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            format!("{prefix}…{tail}")
        } else {
            input
        }
    } else {
        app.sync_progress_message()
            .unwrap_or_else(|| app.status.clone())
    };
    let footer = Layout::vertical([
        Constraint::Length(login_height),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(vertical[1]);
    if let Some(prompt) = app.device_prompt.as_ref().filter(|_| login_height > 0) {
        let uri = if prompt.verification_uri.width() > area.width.saturating_sub(4) as usize {
            "Open :sync to see the full verification URL"
        } else {
            &prompt.verification_uri
        };
        frame.render_widget(
            Paragraph::new(format!(
                "{uri}\nCode: {} · expires in {}s\nKeep editing · Ctrl-C cancels sign-in",
                prompt.user_code.as_str(),
                prompt.seconds_left()
            ))
            .wrap(Wrap { trim: false })
            .block(Block::bordered().title("Sign in on another device · :sync for details")),
            footer[0],
        );
    }
    frame.render_widget(Paragraph::new(status), footer[1]);
    let keys = match app.focus {
        Focus::Folders => "FOLDERS · j/k · Enter open · :path",
        Focus::Notes => "NOTES · j/k preview · Enter edit",
        Focus::Editor if app.neovim.is_some() => "NEOVIM · F2 app commands · F6 panes",
        Focus::Editor if app.editor.mode == crate::editor::Mode::Insert => {
            "INSERT · Esc normal · Ctrl-S save"
        }
        Focus::Editor if app.editor.mode == crate::editor::Mode::Visual => {
            "VISUAL · y copy · d cut · Esc normal"
        }
        Focus::Editor => "NORMAL · i insert · / find · : cmd",
    };
    let navigation = if app.neovim.is_some() {
        "F2 commands · F6 panes"
    } else if app.focus == Focus::Editor && app.editor.mode == crate::editor::Mode::Insert {
        "Tab panes"
    } else {
        "H/L/Tab · F1 help"
    };
    let hints = if let Some(prompt) = &app.prompt {
        if prompt.kind == PromptKind::Command {
            "COMMAND · Tab/Shift-Tab complete · Enter run · Esc cancel".into()
        } else if matches!(
            prompt.kind,
            PromptKind::SyncServer
                | PromptKind::SyncDownloadDirectory
                | PromptKind::SyncFolderPath
                | PromptKind::OpenLocalFolder
                | PromptKind::LocalFolderColor
        ) {
            let action = if matches!(
                prompt.kind,
                PromptKind::OpenLocalFolder | PromptKind::LocalFolderColor
            ) {
                "Enter apply"
            } else {
                "Enter apply to draft"
            };
            if matches!(
                prompt.kind,
                PromptKind::OpenLocalFolder | PromptKind::LocalFolderColor
            ) {
                format!("{action} · Tab complete · Ctrl-U clear · Esc back")
            } else {
                format!("{action} · Ctrl-U clear · Esc back")
            }
        } else if let Some(remember) = prompt.remember {
            format!(
                "Tab: [{}] Remember password in keyring (auto-sync) · Enter confirm · Esc cancel",
                if remember { "x" } else { " " }
            )
        } else {
            "PROMPT · Enter confirm · Esc cancel".into()
        }
    } else if app.focus == Focus::Editor && app.neovim.is_some() {
        keys.into()
    } else {
        format!("{keys} · {navigation}")
    };
    frame.render_widget(
        Paragraph::new(hints).style(Style::default().fg(Color::DarkGray)),
        footer[2],
    );
    if let Some(key) = &app.recovery_key {
        let popup = Rect::new(
            area.x + 1,
            area.y + 1,
            area.width.saturating_sub(2),
            vertical[0].height.saturating_sub(2),
        );
        frame.render_widget(Clear, popup);
        frame.render_widget(Paragraph::new(format!("Save this recovery key somewhere safe:\n\n{}\n\nIt is shown only now. Losing your passphrase, recovery key, and all unlocked devices means your notes cannot be recovered.\n\nType yes in the prompt below only after saving it. Esc cancels. Local files remain plaintext.",key.as_str())).wrap(Wrap { trim:false }).block(Block::bordered().title("Save Recovery Key")),popup);
    }
    if app.help {
        let popup = ratatui::layout::Rect::new(
            area.x + 1,
            area.y + 1,
            area.width.saturating_sub(2),
            area.height.saturating_sub(2),
        );
        frame.render_widget(Clear, popup);
        frame.render_widget(
            Paragraph::new(app.path_details.as_deref().unwrap_or(KEYS))
                .scroll((app.help_scroll, 0))
                .wrap(Wrap { trim: false })
                .block(Block::bordered().title(if app.path_details.is_some() {
                    "Full path · ↑↓/PgUp/PgDn scroll · Esc closes"
                } else {
                    "Help · ↑↓/PgUp/PgDn scroll · Esc closes"
                })),
            popup,
        );
    }
    if app.device_details {
        if let Some(prompt) = &app.device_prompt {
            let popup = Rect::new(
                area.x + 1,
                area.y + 1,
                area.width.saturating_sub(2),
                area.height.saturating_sub(2),
            );
            frame.render_widget(Clear, popup);
            frame.render_widget(Paragraph::new(format!("Open this HTTPS URL in a browser on any trusted device:\n\n{}\n\nEnter this user code:\n\n{}\n\nExpires in {} seconds. Approve only the sign-in you started.\n\nNo browser or forwarded port is needed on this SSH host. Vault unlock is a separate step. The SSH host must be trusted with your notes.\n\nEsc / Enter closes this view; Ctrl-C cancels sign-in.",prompt.verification_uri,prompt.user_code.as_str(),prompt.seconds_left())).wrap(Wrap {trim:false}).scroll((app.help_scroll,0)).block(Block::bordered().title("Device Sign-In · ↑↓/PgUp/PgDn scroll")),popup);
        }
    }
    if app.pending_auth.is_none() && app.recovery_key.is_none() && !app.device_details {
        render_sync_settings(frame, app, vertical[0]);
    }
    if let Some(prompt) = app.prompt.as_ref().filter(|p| p.completion.active) {
        let completion = &prompt.completion;
        let rows = completion.items.len().clamp(1, 5) as u16;
        let height = (rows + 2).min(vertical[0].height);
        let popup = Rect::new(
            area.x,
            vertical[0].bottom().saturating_sub(height),
            area.width,
            height,
        );
        frame.render_widget(Clear, popup);
        let border = Block::bordered().title(format!(
            "Complete · Tab/Shift-Tab cycle · Enter runs · {} matches",
            completion.items.len()
        ));
        if completion.items.is_empty() {
            frame.render_widget(
                Paragraph::new(
                    completion
                        .message
                        .as_deref()
                        .unwrap_or("No matches · edit the prefix or Esc to cancel"),
                )
                .block(border),
                popup,
            );
        } else {
            let items: Vec<_> = completion
                .items
                .iter()
                .map(|value| {
                    if prompt.kind == PromptKind::Command {
                        ListItem::new(format!(":{value}"))
                    } else {
                        ListItem::new(value.as_str())
                    }
                })
                .collect();
            let mut state = ListState::default().with_selected(completion.selected);
            frame.render_stateful_widget(
                List::new(items)
                    .block(border)
                    .highlight_symbol("› ")
                    .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
                popup,
                &mut state,
            );
        }
    }
}

pub(crate) fn folder_color(token: &str) -> Color {
    let hex = papertrail_core::colors::hex(token);
    let rgb = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or_default();
    Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

pub(crate) fn selection_style(color: Color) -> Style {
    let luminance = if let Color::Rgb(r, g, b) = color {
        let channel = |value| {
            let v = f64::from(value) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
    } else {
        0.0
    };
    Style::default()
        .bg(color)
        .fg(if luminance > 0.179 {
            Color::Rgb(0, 0, 0)
        } else {
            Color::Rgb(255, 255, 255)
        })
        .add_modifier(Modifier::BOLD)
}

fn render_folders(frame: &mut Frame, app: &mut App, area: Rect) {
    let cursor = app.folder_cursor();
    let focused = app.focus == Focus::Folders;
    let items: Vec<_> = std::iter::once(None)
        .chain(app.settings.note_folders.iter().map(Some))
        .enumerate()
        .map(|(row, path)| {
            let name = path
                .map(|path| app.settings.folder_name(path))
                .unwrap_or_else(|| "All notes".into());
            let unavailable = path.is_some_and(|path| !path.is_dir());
            let color = folder_color(
                path.and_then(|path| app.settings.folder_colors.get(path))
                    .map(String::as_str)
                    .unwrap_or(if path.is_none() {
                        "preset-11"
                    } else {
                        "preset-0"
                    }),
            );
            let selected = focused && cursor == row;
            let style = if selected {
                selection_style(color)
            } else {
                Style::default()
            };
            let accent = if selected {
                style.fg.unwrap_or(color)
            } else if unavailable {
                Color::DarkGray
            } else {
                color
            };
            let active = if let Some(path) = path {
                !app.all && *path == app.settings.notes_dir
            } else {
                app.all
            };
            let badge = path
                .map(|_| ellipsize(&papertrail_core::colors::badge(&name), 2))
                .unwrap_or_else(|| "All".into());
            let badge_style = Style::default()
                .fg(accent)
                .add_modifier(Modifier::BOLD)
                .add_modifier(if active {
                    Modifier::UNDERLINED
                } else {
                    Modifier::empty()
                });
            ListItem::new(Line::from(Span::styled(format!("[{badge}]"), badge_style))).style(style)
        })
        .collect();
    app.folder_state.select(Some(cursor));
    frame.render_stateful_widget(
        List::new(items)
            .block(block("Dirs".into(), focused))
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        area,
        &mut app.folder_state,
    );
}

fn render_notes(frame: &mut Frame, app: &mut App, area: Rect) {
    let title = format!(
        "{} notes{}",
        app.notes.len(),
        if !app.query.is_empty() {
            format!(" /{}", app.query)
        } else if app.all {
            " · All".into()
        } else {
            String::new()
        }
    );
    let border = block(title, app.focus == Focus::Notes);
    let capacity = usize::from(border.inner(area).height) / NOTE_ROW_HEIGHT;
    let selected = (!app.notes.is_empty()).then(|| app.note_index.min(app.notes.len() - 1));
    app.note_state.select(selected);
    let offset = selected.map_or(0, |index| {
        // Keep the selected two-line row in view and export the same global
        // offset for mouse hit testing.
        app.note_state
            .offset()
            .clamp(index.saturating_sub(capacity.saturating_sub(1)), index)
    });
    *app.note_state.offset_mut() = offset;
    let end = (offset + capacity).min(app.notes.len());
    let mut visible = ListState::default().with_selected(
        selected
            .filter(|_| capacity > 0)
            .map(|index| index - offset),
    );
    let notes = app.notes[offset..end]
        .iter()
        .enumerate()
        .map(|(row, note)| {
            let index = offset + row;
            let color = folder_color(
                note.path
                    .parent()
                    .and_then(|path| app.settings.folder_colors.get(path))
                    .map(String::as_str)
                    .unwrap_or("preset-0"),
            );
            let selected = app.focus == Focus::Notes && app.note_index == index;
            let style = if selected {
                selection_style(color)
            } else {
                Style::default()
            };
            let accent = if selected {
                style.fg.unwrap_or(color)
            } else {
                color
            };
            let pin = if app.settings.pinned_notes.contains(&note.path) {
                " *"
            } else {
                ""
            };
            let opened = if app
                .session
                .current
                .as_ref()
                .is_some_and(|n| n.path == note.path)
            {
                " ●"
            } else {
                ""
            };
            ListItem::new(vec![
                Line::from(Span::styled(
                    format!("{}{opened}{pin}", note.title),
                    Style::default().fg(accent),
                )),
                Line::from(Span::styled(
                    note.path
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    Style::default().fg(if selected { accent } else { Color::DarkGray }),
                )),
            ])
            .style(style)
        });
    frame.render_stateful_widget(
        List::new(notes)
            .block(border)
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        area,
        &mut visible,
    );
}

fn render_sync_settings(frame: &mut Frame, app: &mut App, area: Rect) {
    let Some(picker) = &app.sync_settings else {
        return;
    };
    if picker.show_folders {
        render_sync_folder_list(frame, app, area);
        return;
    }
    let rows = app.sync_settings_rows(picker);
    let account = if !app.sync.configured() {
        "Enter your server URL and save to get started."
    } else if !app.sync.signed_in() {
        "Signed out"
    } else if app.sync_unlocked {
        "Signed in · Vault unlocked"
    } else {
        "Signed in · Vault locked"
    };
    let progress = app.sync_progress_message();
    let status = progress
        .as_deref()
        .or(picker.message.as_deref())
        .unwrap_or(&app.sync_status);
    let last_sync = app.last_successful_sync.as_ref().map(|summary| {
        let counts = &summary.counts;
        [
            format!(
                "Last successful sync · {} · {:.2}s",
                summary.finished_at.format("%Y-%m-%d %H:%M:%S"),
                summary.duration.as_secs_f64()
            ),
            format!(
                "{} sent · {} received · {} upload conflicts · {} deferred",
                counts.uploaded, counts.received, counts.conflicts, counts.deferred
            ),
        ]
    });
    let popup = area.inner(ratatui::layout::Margin::new(1, 0));
    frame.render_widget(Clear, popup);
    let block = Block::bordered().title("Encrypted Sync · Connection & Account");
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    let summary_height = last_sync.as_ref().map_or(0, |lines| {
        if inner.height >= 8 && lines[1].width() > usize::from(inner.width) {
            3
        } else {
            2
        }
    });
    let footer_height = if inner.height < 8 { 1 } else { 2 };
    let parts = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(summary_height),
        Constraint::Min(1),
        Constraint::Length(if status.is_empty() { 0 } else { footer_height }),
        Constraint::Length(footer_height),
    ])
    .split(inner);
    frame.render_widget(Paragraph::new(account), parts[0]);
    if let Some(lines) = last_sync {
        frame.render_widget(
            Paragraph::new(lines.into_iter().map(Line::from).collect::<Vec<_>>())
                .wrap(Wrap { trim: true }),
            parts[1],
        );
    }
    frame.render_widget(Paragraph::new(status).wrap(Wrap { trim: false }), parts[3]);
    let selected = picker.form.selected().unwrap_or(0).min(rows.len() - 1);
    let controls = if matches!(rows[selected].0, crate::sync_settings::Setting::Legacy(_)) {
        "↑↓ move · ←/→ choose folder · Tab folders · Esc close"
    } else {
        "↑↓ move · Enter select · Tab folders · Esc close"
    };
    frame.render_widget(
        Paragraph::new(controls).wrap(Wrap { trim: false }),
        parts[4],
    );
    let picker = app.sync_settings.as_mut().unwrap();
    picker.area = parts[2];
    picker.form.select(Some(selected));
    frame.render_stateful_widget(
        List::new(rows.into_iter().map(|(_, label)| ListItem::new(label)))
            .highlight_symbol("› ")
            .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
        parts[2],
        &mut picker.form,
    );
}

fn render_sync_folder_list(frame: &mut Frame, app: &mut App, area: Rect) {
    let local_actions = app
        .sync_settings
        .as_ref()
        .filter(|picker| picker.local_menu.is_some())
        .map(|picker| {
            (
                app.local_folder_actions(picker),
                picker
                    .local_bookmark(&app.settings)
                    .map(|index| app.settings.folder_name(&app.settings.note_folders[index])),
            )
        });
    let Some(picker) = &mut app.sync_settings else {
        return;
    };
    let popup = area.inner(ratatui::layout::Margin::new(1, 0));
    frame.render_widget(Clear, popup);
    let title = if local_actions.is_some() {
        "Encrypted Sync · Local Folders"
    } else {
        "Encrypted Sync · Folders"
    };
    let block = Block::bordered().title(title);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);
    if let Some((actions, folder)) = local_actions {
        let parts = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(1),
            Constraint::Length(if picker.message.is_some() { 1 } else { 0 }),
            Constraint::Length(1),
        ])
        .split(inner);
        let folder = folder
            .as_deref()
            .unwrap_or("Select an opened folder for folder-specific actions");
        frame.render_widget(Paragraph::new(folder), parts[0]);
        picker.area = parts[1];
        let menu = picker.local_menu.as_mut().unwrap();
        menu.select(Some(menu.selected().unwrap_or(0).min(actions.len() - 1)));
        frame.render_stateful_widget(
            List::new(actions.into_iter().map(|(_, label)| ListItem::new(label)))
                .highlight_symbol("› ")
                .highlight_style(Style::default().add_modifier(Modifier::REVERSED)),
            parts[1],
            menu,
        );
        if let Some(message) = &picker.message {
            frame.render_widget(Paragraph::new(message.as_str()), parts[2]);
        }
        frame.render_widget(
            Paragraph::new("↑↓ move · Enter select · Esc back"),
            parts[3],
        );
        return;
    }
    if let Some(confirm) = &picker.confirmation {
        let parts = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(2),
        ])
        .split(inner);
        use crate::sync_settings::FolderOperation;
        let (text, action, color) = match confirm.operation {
            FolderOperation::Resync => (
                format!("Sync “{}” as a new folder?\n\nUploads retained local notes with fresh folder and note identities. Deleted history will not be restored. Other devices may download a separate copy.", confirm.name),
                " Sync as New Folder ",
                Color::Blue,
            ),
            FolderOperation::Delete => (
                format!("Delete “{}” from the server?\n\nPermanently deletes this folder’s synced notes and revision history. Local files and offline edits on all devices are kept.\n\nOther devices stop syncing the folder when they next connect. It will not be uploaded again automatically.\n\nServer backups are managed separately by the server operator.", confirm.name),
                " Delete from Server ",
                Color::Red,
            ),
            FolderOperation::AcceptRemote => (
                format!("Use the remote name “{}” and color on the next sync?\n\nLocal directories and notes are kept.\n\nFolder ID: {}", confirm.name, confirm.id),
                " Use Remote Name and Color ",
                Color::Blue,
            ),
        };
        frame.render_widget(
            Paragraph::new(text)
                .wrap(Wrap { trim: false })
                .scroll((confirm.scroll, 0)),
            parts[0],
        );
        let cancel = if !confirm.accept {
            Style::default().fg(Color::Black).bg(Color::White)
        } else {
            Style::default()
        };
        let accept = if confirm.accept {
            Style::default().fg(Color::White).bg(color)
        } else {
            Style::default().fg(color)
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" Cancel ", cancel),
                Span::raw("  "),
                Span::styled(action, accept),
            ])),
            parts[1],
        );
        frame.render_widget(
            Paragraph::new("Tab/←/→ choose · Enter confirm · Esc back · ↑↓ scroll")
                .wrap(Wrap { trim: false }),
            parts[2],
        );
        return;
    }
    if picker.details {
        let parts = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).split(inner);
        picker.area = parts[0];
        frame.render_widget(
            Paragraph::new(picker.description())
                .wrap(Wrap { trim: false })
                .scroll((picker.details_scroll, 0)),
            parts[0],
        );
        frame.render_widget(Paragraph::new("↑↓/PgUp/PgDn scroll · Esc back"), parts[1]);
        return;
    }
    let parts = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(3),
        Constraint::Length(if picker.message.is_some() { 2 } else { 0 }),
        Constraint::Length(2),
    ])
    .split(inner);
    picker.area = parts[0];
    let items: Vec<_> = picker
        .visible_choices()
        .iter()
        .enumerate()
        .map(|(index, choice)| {
            let color = folder_color(picker.color(index));
            let selected = picker.state.selected() == Some(index);
            let style = if selected {
                selection_style(color)
            } else {
                Style::default()
            };
            let accent = if selected {
                style.fg.unwrap_or(color)
            } else {
                color
            };
            ListItem::new(Line::from(vec![
                Span::raw(if picker.local_only(index) {
                    "[local] "
                } else if choice.selected {
                    "[x] "
                } else {
                    "[ ] "
                }),
                Span::styled(
                    format!("[{}] ", papertrail_core::colors::badge(&choice.name)),
                    Style::default().fg(accent),
                ),
                Span::raw(format!(
                    "{}{}{}",
                    choice.name,
                    if picker.local_only(index) {
                        " · Sync as New Folder (s)"
                    } else {
                        ""
                    },
                    if choice.conflict {
                        " ! metadata conflict"
                    } else {
                        ""
                    }
                )),
            ]))
            .style(style)
        })
        .collect();
    frame.render_stateful_widget(
        List::new(items)
            .highlight_symbol("› ")
            .highlight_style(Style::default().add_modifier(Modifier::BOLD)),
        parts[0],
        &mut picker.state,
    );
    let description = picker.description();
    let details = description
        .lines()
        .take(3)
        .map(|line| Line::raw(ellipsize(line, usize::from(parts[1].width))))
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(details), parts[1]);
    if let Some(message) = &picker.message {
        frame.render_widget(
            Paragraph::new(message.as_str())
                .style(Style::default().fg(Color::Yellow))
                .wrap(Wrap { trim: false }),
            parts[2],
        );
    }
    let footer = if picker.busy {
        "Deleting from server… · Esc closes settings"
    } else if picker
        .state
        .selected()
        .is_some_and(|i| picker.local_only(i))
    {
        "s sync as new folder · i details\nf Local folders · Enter save · Tab back · Esc close"
    } else {
        "Space toggle · m map · a remote · d delete · i info\nf Local folders · Enter save · Tab back · Esc close"
    };
    if !picker.busy && parts[3].height >= 2 {
        picker.local_button = Rect::new(parts[3].x, parts[3].y + 1, parts[3].width.min(15), 1);
    }
    frame.render_widget(Paragraph::new(footer).wrap(Wrap { trim: false }), parts[3]);
}
