// SPDX-License-Identifier: GPL-3.0-or-later
mod sync_settings;

use crate::{
    config::{EditorBackend, Paths, Preferences},
    editor::{Editor, Mode},
    sync_settings::SyncSettings,
};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use papertrail_core::{note::sort_notes, Note, Session, Settings, Store};
use papertrail_storage::{
    startup::{check_notes_folder, prepare_startup_folder},
    Repository, SettingsFile,
};
use papertrail_sync::control::{
    Cancellation, Command as SyncCommand, Outcome, PassphraseAction, Service, SyncCompletion,
    SyncEvent, SyncPhase,
};
use ratatui::{
    layout::{Position, Rect},
    widgets::ListState,
};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    time::Instant,
};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Focus {
    Folders,
    #[default]
    Notes,
    Editor,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Command,
    NotesSearch,
    Find,
    Delete,
    Unlock,
    CreateVault,
    RecoverVault,
    ChangePassphrase,
    ConfirmRecovery,
    ConfirmIssuer,
    SyncServer,
    SyncDownloadDirectory,
    SyncFolderPath,
    OpenLocalFolder,
    LocalFolderColor,
}
impl PromptKind {
    pub fn secret(self) -> bool {
        matches!(
            self,
            Self::Unlock | Self::CreateVault | Self::RecoverVault | Self::ChangePassphrase
        )
    }
}
pub struct Prompt {
    pub kind: PromptKind,
    pub text: String,
    pub completion: crate::completion::Completion,
    pub remember: Option<bool>,
}

struct DiscoveryJob {
    result: std::sync::mpsc::Receiver<io::Result<papertrail_sync::Config>>,
    previous: Option<papertrail_sync::Config>,
}

pub struct App {
    discovery_job: Option<DiscoveryJob>,
    pub(crate) pending_auth: Option<(papertrail_sync::Config, Option<papertrail_sync::Config>)>,
    pub sync: Service,
    pub sync_job: Option<std::sync::mpsc::Receiver<io::Result<Outcome>>>,
    pub(crate) sync_restoring: bool,
    pub(crate) sync_folder_deleting: bool,
    pub sync_unlocked: bool,
    pub sync_status: String,
    sync_cancel: Option<Cancellation>,
    pub(crate) sync_events: Option<std::sync::mpsc::Receiver<SyncEvent>>,
    sync_phase: Option<SyncPhase>,
    pub(crate) last_successful_sync: Option<SyncCompletion>,
    pub sync_last: Instant,
    pub recovery_key: Option<Zeroizing<String>>,
    pub device_prompt: Option<papertrail_sync::auth::device::Prompt>,
    pub device_details: bool,
    pub(crate) device_notifications:
        Option<std::sync::mpsc::Receiver<papertrail_sync::auth::device::Prompt>>,
    pub(crate) device_cancel: Option<papertrail_sync::auth::device::Cancellation>,
    after_login: Option<SyncCommand>,
    pub settings: Settings,
    baseline: Settings,
    file: SettingsFile,
    home: PathBuf,
    preferences_path: PathBuf,
    pub preferences: Preferences,
    pub session: Session,
    pub editor: Editor,
    pub neovim: Option<crate::neovim::Neovim>,
    pub notes: Vec<Note>,
    pub note_index: usize,
    pub folder_index: usize,
    pub folder_all_selected: bool,
    pub sync_settings: Option<SyncSettings>,
    pub all: bool,
    pub focus: Focus,
    pub prompt: Option<Prompt>,
    pub query: String,
    pub find: String,
    pub status: String,
    pub help: bool,
    pub quit: bool,
    pub autosave_paused: bool,
    pub help_scroll: u16,
    pub mouse_enabled: bool,
    pub folders_visible: bool,
    pub folder_state: ListState,
    pub note_state: ListState,
    pub panes: [Rect; 3],
    pub path_details: Option<String>,
}

impl App {
    pub fn new(paths: Paths) -> io::Result<Self> {
        Self::with_startup_sync(paths, true)
    }
    pub(crate) fn with_startup_sync(paths: Paths, restore: bool) -> io::Result<Self> {
        let file = SettingsFile {
            path: paths.settings,
        };
        let mut settings = file.load(paths.default_notes.clone(), &paths.home)?;
        let baseline = settings.clone();
        if let Some(folder) = paths.folder {
            check_notes_folder(&folder)?;
            settings.add_folder(fs::canonicalize(folder)?, true);
        }
        let recovery = prepare_startup_folder(&mut settings, &paths.default_notes)?;
        let preferences_path = file.path.with_file_name("tui.json");
        let preferences = Preferences::load(&preferences_path)?;
        let mut app = Self {
            discovery_job: None,
            pending_auth: None,
            sync: if session_only_login() {
                Service::new_session_only(&file.path)
            } else {
                Service::new(&file.path)
            },
            sync_job: None,
            sync_restoring: false,
            sync_folder_deleting: false,
            sync_unlocked: false,
            sync_status: String::new(),
            sync_cancel: None,
            sync_events: None,
            sync_phase: None,
            last_successful_sync: None,
            sync_last: Instant::now(),
            recovery_key: None,
            device_prompt: None,
            device_details: false,
            device_notifications: None,
            device_cancel: None,
            after_login: None,
            folder_index: settings
                .note_folders
                .iter()
                .position(|p| *p == settings.notes_dir)
                .unwrap_or(0),
            folder_all_selected: false,
            sync_settings: None,
            settings,
            home: paths.home,
            baseline,
            file,
            preferences_path,
            preferences,
            session: Session::default(),
            editor: Editor::default(),
            neovim: None,
            notes: vec![],
            note_index: 0,
            all: false,
            focus: Focus::Notes,
            prompt: None,
            query: String::new(),
            find: String::new(),
            status: "? help | Tab panes | : commands".into(),
            help: false,
            quit: false,
            autosave_paused: false,
            help_scroll: 0,
            mouse_enabled: !paths.no_mouse,
            folders_visible: true,
            folder_state: ListState::default(),
            note_state: ListState::default(),
            panes: [Rect::default(); 3],
            path_details: None,
        };
        app.refresh()?;
        if let Some(recovery) = recovery {
            app.status = format!(
                "Folder unavailable: {}. Using {}. Use :sync → Folders → Local folders to restore access.",
                recovery.unavailable.display(),
                recovery.fallback.display()
            );
        }
        if app.preferences.editor == EditorBackend::Neovim
            && app.neovim.is_none()
            && app.session.current.is_none()
        {
            if let Err(error) = app.start_neovim(app.preferences.nvim_clean) {
                app.status = format!("{error}. Built-in editor active for this session; F2 opens Paper Trail commands");
            }
        }
        if restore && app.sync.configured() && !session_only_login() {
            app.sync_start(SyncCommand::Restore)?;
        }
        Ok(app)
    }

    pub fn refresh(&mut self) -> io::Result<()> {
        if self.focus == Focus::Notes {
            self.flush()?;
        }
        let previous = self.notes.get(self.note_index).map(|n| n.path.clone());
        let folders = if self.all || !self.query.is_empty() {
            self.settings.note_folders.clone()
        } else {
            vec![self.settings.notes_dir.clone()]
        };
        let mut notes = vec![];
        let mut unavailable = vec![];
        for folder in folders {
            match Repository.list(&folder) {
                Ok(listed) => {
                    for note in listed {
                        if self.query.is_empty()
                            || Repository.load(&note.path)?.matches(&self.query)
                        {
                            notes.push(note);
                        }
                    }
                }
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::NotFound
                            | io::ErrorKind::PermissionDenied
                            | io::ErrorKind::NotADirectory
                    ) =>
                {
                    unavailable.push(folder)
                }
                Err(e) => return Err(e),
            }
        }
        sort_notes(&mut notes, &self.settings.pinned_notes);
        notes.dedup_by(|a, b| a.path == b.path);
        self.notes = notes;
        if !unavailable.is_empty() {
            self.status = format!(
                "{} unavailable folder(s). Use :sync → Folders → Local folders to restore access",
                unavailable.len()
            );
        }
        self.reconcile_note_selection(previous.as_deref())
    }

    fn reconcile_note_selection(&mut self, previous: Option<&Path>) -> io::Result<()> {
        self.note_index = previous
            .and_then(|path| self.notes.iter().position(|note| note.path == path))
            .unwrap_or(self.note_index)
            .min(self.notes.len().saturating_sub(1));
        if self.focus == Focus::Notes {
            self.preview_selected()?;
        } else if let Some(path) = self.session.current.as_ref().map(|n| &n.path) {
            if let Some(index) = self.notes.iter().position(|n| &n.path == path) {
                self.note_index = index;
            }
        }
        Ok(())
    }

    pub fn persist(&mut self) -> io::Result<()> {
        let merged = self
            .file
            .save_merged(&self.settings, &self.baseline, &self.home)?;
        self.settings = merged.clone();
        self.baseline = merged;
        self.preferences.save(&self.preferences_path)
    }
    pub fn flush(&mut self) -> io::Result<()> {
        self.synchronize_neovim()?;
        self.flush_observed()
    }
    fn flush_observed(&mut self) -> io::Result<()> {
        let dirty = self.session.is_dirty();
        self.session.flush(&Repository)?;
        self.autosave_paused = false;
        if dirty {
            if let Some(neovim) = &mut self.neovim {
                neovim.mark_saved();
            }
        }
        Ok(())
    }
    pub fn tick(&mut self) -> io::Result<bool> {
        let mut redraw = self.poll_neovim()?;
        redraw |= self.sync_poll()?;
        if self.sync_unlocked
            && self.sync_job.is_none()
            && self.sync_settings.is_none()
            && self.prompt.is_none()
            && self.sync_last.elapsed() > std::time::Duration::from_secs(30)
        {
            self.sync_now()?;
            redraw = true;
        }
        if self.sync_blocks_input() {
            return Ok(redraw);
        }
        if !self.autosave_paused && self.session.save_due(Instant::now()) {
            if let Err(error) = self.flush_observed() {
                self.autosave_paused = true;
                return Err(error);
            }
            self.update_saved_note()?;
            self.status = "Saved".into();
            redraw = true;
        }
        Ok(redraw)
    }
    fn update_saved_note(&mut self) -> io::Result<()> {
        let Some(saved) = &self.session.current else {
            return Ok(());
        };
        let previous = self
            .notes
            .get(self.note_index)
            .map(|note| note.path.clone());
        let visible = saved.path.parent().is_some_and(|folder| {
            if self.all || !self.query.is_empty() {
                self.settings.note_folders.iter().any(|path| path == folder)
            } else {
                folder == self.settings.notes_dir
            }
        }) && (self.query.is_empty() || saved.matches(&self.query));
        self.notes.retain(|note| note.path != saved.path);
        if visible {
            let body = saved.body.as_deref().unwrap_or_default();
            let end = body
                .char_indices()
                .nth(papertrail_storage::SUMMARY_CHAR_LIMIT)
                .map_or(body.len(), |(offset, _)| offset);
            let mut summary =
                Note::from_text(saved.path.clone(), body[..end].to_owned(), saved.modified);
            summary.body = None;
            self.notes.push(summary);
        }
        sort_notes(&mut self.notes, &self.settings.pinned_notes);
        self.reconcile_note_selection(previous.as_deref())
    }

    fn sync_edit(&mut self) {
        let text = self.editor.text();
        if text != self.session.text {
            self.session.edit(text, Instant::now());
        }
    }
    fn observe_neovim(&mut self, text: String) {
        if text != self.session.text && self.session.current.is_some() {
            self.editor.set_text(&text);
            self.session.edit(text, Instant::now());
        }
    }
    fn start_neovim(&mut self, clean: bool) -> io::Result<()> {
        let path = self
            .session
            .current
            .as_ref()
            .map(|note| note.path.as_path());
        #[cfg(not(test))]
        let mut candidate = crate::neovim::Neovim::start(clean, path, &self.session.text)?;
        #[cfg(test)]
        let mut candidate = crate::neovim::Neovim::start_isolated(
            clean,
            path,
            &self.session.text,
            &self.home.join("nvim-test"),
        )?;
        if self.session.is_dirty() {
            candidate.mark_dirty()?;
        }
        self.neovim = Some(candidate);
        self.poll_neovim().map(|_| ())
    }
    fn load_neovim_note(&mut self) {
        let result = if let Some(neovim) = &mut self.neovim {
            neovim.load(
                self.session
                    .current
                    .as_ref()
                    .map(|note| note.path.as_path()),
                &self.session.text,
            )
        } else if self.preferences.editor == EditorBackend::Neovim {
            self.start_neovim(self.preferences.nvim_clean)
        } else {
            Ok(())
        };
        if let Err(error) = result {
            self.neovim = None;
            self.status = format!(
                "{error}. Text retained in the built-in editor; F2 :set editor neovim retries"
            );
        }
    }
    fn synchronize_neovim(&mut self) -> io::Result<()> {
        self.poll_neovim()?;
        if let Some(neovim) = &mut self.neovim {
            match neovim.snapshot() {
                Ok(text) => self.observe_neovim(text),
                Err(error) => {
                    // Drain anything already observed before stopping a stalled
                    // child. Do not replace the host text or write a stale copy.
                    let _ = self.poll_neovim();
                    self.neovim = None;
                    self.autosave_paused = true;
                    return Err(io::Error::other(format!("{error}. Latest observed text is retained in the built-in editor; retry the Paper Trail command or choose clean configuration")));
                }
            }
        }
        Ok(())
    }
    pub(crate) fn poll_neovim(&mut self) -> io::Result<bool> {
        let Some(neovim) = &mut self.neovim else {
            return Ok(false);
        };
        let update = neovim.poll();
        let redraw = update.redraw || !update.events.is_empty();
        let mut failed = None;
        for event in update.events {
            match event {
                crate::neovim::Event::Text(text) => {
                    if self.neovim.as_ref().and_then(|nvim| nvim.path.as_deref())
                        == self
                            .session
                            .current
                            .as_ref()
                            .map(|note| note.path.as_path())
                    {
                        self.observe_neovim(text);
                    }
                }
                crate::neovim::Event::Write(request) => {
                    let matches = self.neovim.as_ref().is_some_and(|nvim| {
                        nvim.owns_buffer(request.buffer)
                            && nvim.path.as_deref()
                                == self
                                    .session
                                    .current
                                    .as_ref()
                                    .map(|note| note.path.as_path())
                    });
                    let result = if matches && self.session.current.is_some() {
                        self.observe_neovim(request.text);
                        // :write is an explicit write even with unchanged text:
                        // still validate the host's baseline against disk.
                        if !self.session.is_dirty() {
                            self.session.edit(self.session.text.clone(), Instant::now());
                        }
                        // Do not query a Neovim that is waiting synchronously for
                        // this response. The request already carries its snapshot.
                        self.session.flush(&Repository)
                    } else {
                        Err(io::Error::other(
                            "Select the note in Paper Trail before writing it",
                        ))
                    };
                    if let Err(error) = &result {
                        self.autosave_paused = true;
                        failed = Some(error.to_string());
                    } else {
                        self.autosave_paused = false;
                    }
                    if let Some(neovim) = &mut self.neovim {
                        neovim.reply_write(request.id, result)?;
                    }
                }
            }
        }
        if update.closed {
            self.neovim = None;
            self.autosave_paused = true;
            self.focus = Focus::Notes;
            return Err(io::Error::other("Neovim closed. Latest observed edits are retained; F2 :w saves, :refresh! discards, or Enter restarts Neovim"));
        }
        if let Some(error) = failed {
            return Err(io::Error::other(error));
        }
        Ok(redraw)
    }
    pub fn paste(&mut self, text: &str) {
        if self.sync_blocks_input()
            || self.device_details
            || (self.sync_settings.is_some() && self.prompt.is_none())
        {
            return;
        }
        if let Some(prompt) = &mut self.prompt {
            prompt.completion.reset();
            // Pasting a command never executes it; require an explicit Enter.
            prompt.text.extend(text.chars().filter(|c| !c.is_control()));
        } else if self.focus == Focus::Editor && self.neovim.is_some() {
            if self.session.current.is_none() {
                self.status = "F2 then new NAME creates a note before pasting".into();
                return;
            }
            if let Some(neovim) = &mut self.neovim {
                if let Err(error) = neovim.paste(text) {
                    self.status = error.to_string();
                }
            }
        } else if self.focus == Focus::Editor
            && self.editor.mode == Mode::Insert
            && self.session.current.is_some()
        {
            self.editor.paste_text(text);
            self.sync_edit();
        }
    }
    pub fn open(&mut self, path: &Path) -> io::Result<()> {
        self.preview(path)?;
        if let Some(folder) = path.parent() {
            self.settings.add_folder(folder.to_owned(), true);
            self.folder_index = self
                .settings
                .note_folders
                .iter()
                .position(|p| p == folder)
                .unwrap_or(0);
            self.folder_all_selected = self.all;
        }
        self.focus = Focus::Editor;
        if self.neovim.is_none() && self.preferences.editor == EditorBackend::Neovim {
            if let Err(error) = self.start_neovim(self.preferences.nvim_clean) {
                self.status = format!("{error}. Built-in editor active");
            }
        }
        Ok(())
    }

    fn preview(&mut self, path: &Path) -> io::Result<()> {
        if self
            .session
            .current
            .as_ref()
            .is_some_and(|n| n.path == path)
        {
            return Ok(());
        }
        self.flush()?;
        self.session.open(&Repository, path)?;
        self.editor.set_text(&self.session.text);
        self.load_neovim_note();
        self.autosave_paused = false;
        Ok(())
    }

    fn preview_selected(&mut self) -> io::Result<()> {
        if let Some(path) = self.notes.get(self.note_index).map(|n| n.path.clone()) {
            self.preview(&path)?;
        } else {
            self.session.close(&Repository)?;
            self.editor.set_text("");
            if self.neovim.is_some() {
                self.load_neovim_note();
            }
        }
        Ok(())
    }

    pub fn select_note(&mut self, index: usize) -> io::Result<()> {
        let Some(path) = self.notes.get(index).map(|n| n.path.clone()) else {
            return Ok(());
        };
        self.preview(&path)?;
        self.note_index = index;
        Ok(())
    }

    fn select_folder(&mut self, index: usize) -> io::Result<()> {
        let Some(folder) = self.settings.note_folders.get(index).cloned() else {
            return Ok(());
        };
        check_notes_folder(&folder)?;
        self.flush()?;
        self.settings.notes_dir = folder;
        self.folder_index = index;
        self.folder_all_selected = false;
        self.all = false;
        self.query.clear();
        self.focus = Focus::Notes;
        self.editor.mode = Mode::Normal;
        self.editor.pending = None;
        self.editor.area.cancel_selection();
        self.refresh()
    }

    fn open_folder_bookmark(&mut self, folder: PathBuf) -> io::Result<()> {
        self.flush()?;
        check_notes_folder(&folder)?;
        self.settings.add_folder(fs::canonicalize(folder)?, true);
        self.folder_index = self
            .settings
            .note_folders
            .iter()
            .position(|path| *path == self.settings.notes_dir)
            .unwrap_or(0);
        self.folder_all_selected = false;
        self.all = false;
        self.query.clear();
        self.focus = Focus::Notes;
        self.refresh()?;
        self.persist()
    }

    fn close_folder_bookmark(&mut self, folder: &Path) -> io::Result<()> {
        let next = self
            .settings
            .note_folders
            .iter()
            .find(|path| path.as_path() != folder && check_notes_folder(path).is_ok())
            .cloned()
            .ok_or_else(|| io::Error::other("Cannot close the last available folder"))?;
        let cursor = self.settings.note_folders.get(self.folder_index).cloned();
        let active = self.settings.notes_dir == folder;
        self.flush()?;
        self.sync.pause_folder(folder)?;
        self.settings.remove_folder(folder);
        if cursor.as_deref() == Some(folder) {
            self.folder_index = self
                .settings
                .note_folders
                .iter()
                .position(|path| path == &next)
                .unwrap_or(0);
        } else if let Some(cursor) = cursor {
            self.folder_index = self
                .settings
                .note_folders
                .iter()
                .position(|path| path == &cursor)
                .unwrap_or(0);
        }
        if active {
            self.settings.notes_dir = next;
            self.folder_all_selected = false;
            self.focus = Focus::Notes;
        } else if self
            .session
            .current
            .as_ref()
            .is_some_and(|note| note.path.parent() == Some(folder))
        {
            self.focus = Focus::Notes;
        }
        self.refresh()?;
        self.persist()?;
        self.status =
            "Folder closed on this device. Local files are kept and sync is paused.".into();
        Ok(())
    }

    fn reorder_folder_bookmark(&mut self, index: usize, earlier: bool) -> io::Result<()> {
        let next = if earlier {
            index.saturating_sub(1)
        } else {
            (index + 1).min(self.settings.note_folders.len() - 1)
        };
        self.settings.note_folders.swap(index, next);
        self.folder_index = if self.folder_index == index {
            next
        } else if self.folder_index == next {
            index
        } else {
            self.folder_index
        };
        self.persist()
    }

    fn color_folder_bookmark(&mut self, folder: PathBuf, color: &str) -> io::Result<()> {
        if !valid_color(color) {
            return Err(io::Error::other(
                "Use a color from preset-0 through preset-11, or #rrggbb",
            ));
        }
        self.settings
            .folder_colors
            .insert(folder, color.to_ascii_lowercase());
        self.persist()
    }

    fn switch_pane(&mut self, backwards: bool) -> io::Result<()> {
        let next = match (self.focus, backwards) {
            (Focus::Folders, false) | (Focus::Editor, true) => Focus::Notes,
            (Focus::Notes, false) | (Focus::Folders, true) => Focus::Editor,
            _ if self.folders_visible => Focus::Folders,
            (Focus::Editor, false) => Focus::Notes,
            _ => Focus::Editor,
        };
        if next == Focus::Notes {
            self.preview_selected()?;
        }
        self.editor.mode = Mode::Normal;
        self.editor.pending = None;
        self.editor.area.cancel_selection();
        self.focus = next;
        Ok(())
    }

    pub fn folder_cursor(&self) -> usize {
        if self.folder_all_selected {
            0
        } else {
            self.folder_index + 1
        }
    }
    fn set_folder_cursor(&mut self, row: usize) {
        self.folder_all_selected = row == 0;
        if row > 0 {
            self.folder_index = (row - 1).min(self.settings.note_folders.len().saturating_sub(1));
        }
    }
    fn activate_folder_row(&mut self, row: usize) -> io::Result<()> {
        if row == 0 {
            self.flush()?;
            self.all = true;
            self.query.clear();
            self.folder_all_selected = true;
            self.focus = Focus::Notes;
            self.editor.mode = Mode::Normal;
            self.editor.pending = None;
            self.editor.area.cancel_selection();
            self.refresh()
        } else {
            self.select_folder(row - 1)
        }
    }

    pub fn mouse(&mut self, event: MouseEvent) -> io::Result<()> {
        if self.sync_settings.is_some() {
            if self.mouse_enabled && self.prompt.is_none() && !self.device_details {
                let result = self.sync_settings_mouse(event);
                return self.sync_settings_result(result);
            }
            return Ok(());
        }
        if self.sync_blocks_input() || self.recovery_key.is_some() || self.device_details {
            return Ok(());
        }
        if !self.mouse_enabled || self.prompt.is_some() {
            return Ok(());
        }
        let step = match event.kind {
            MouseEventKind::ScrollDown => 3,
            MouseEventKind::ScrollUp => -3,
            _ => 0,
        };
        if self.help {
            self.help_scroll = self.help_scroll.saturating_add_signed(step).min(200);
            return Ok(());
        }
        let point = Position::new(event.column, event.row);
        let Some(pane) = self.panes.iter().position(|rect| rect.contains(point)) else {
            return Ok(());
        };
        let rect = self.panes[pane];
        if pane != 2
            && self.focus == Focus::Editor
            && self.neovim.is_some()
            && event.kind == MouseEventKind::Down(MouseButton::Left)
        {
            self.synchronize_neovim()?;
        }
        if pane == 2 {
            if let Some(neovim) = &mut self.neovim {
                let inner = rect.inner(ratatui::layout::Margin::new(1, 1));
                if inner.contains(point) {
                    if matches!(
                        event.kind,
                        MouseEventKind::Down(_) | MouseEventKind::Drag(_)
                    ) {
                        self.focus = Focus::Editor;
                    }
                    neovim.mouse(
                        event.kind,
                        event.row - inner.y,
                        event.column - inner.x,
                        event.modifiers,
                    )?;
                }
                return Ok(());
            }
        }
        if step != 0 {
            match pane {
                0 => {
                    let row = self
                        .folder_cursor()
                        .saturating_add_signed(step as isize)
                        .min(self.settings.note_folders.len());
                    self.set_folder_cursor(row);
                }
                1 => {
                    self.select_note(
                        self.note_index
                            .saturating_add_signed(step as isize)
                            .min(self.notes.len().saturating_sub(1)),
                    )?;
                    self.focus = Focus::Notes;
                    self.editor.mode = Mode::Normal;
                    self.editor.area.cancel_selection();
                }
                _ => self.editor.scroll(step),
            }
        } else if event.kind == MouseEventKind::Down(MouseButton::Left) {
            let focus = [Focus::Folders, Focus::Notes, Focus::Editor][pane];
            let inner = rect.inner(ratatui::layout::Margin::new(1, 1));
            if inner.contains(point) {
                let row = usize::from(event.row - inner.y);
                match pane {
                    0 => {
                        self.activate_folder_row(self.folder_state.offset() + row)?;
                        self.focus = Focus::Folders;
                        return Ok(());
                    }
                    1 => {
                        let item = row / crate::ui::NOTE_ROW_HEIGHT;
                        if item < usize::from(inner.height) / crate::ui::NOTE_ROW_HEIGHT {
                            self.select_note(self.note_state.offset() + item)?;
                        }
                    }
                    _ => self
                        .editor
                        .click(event.row - inner.y, event.column - inner.x),
                }
            }
            if focus == Focus::Notes {
                self.preview_selected()?;
            }
            if focus != self.focus {
                self.editor.mode = Mode::Normal;
                self.editor.pending = None;
                self.editor.area.cancel_selection();
            }
            self.focus = focus;
        }
        Ok(())
    }
    pub fn current_path(&self) -> io::Result<PathBuf> {
        self.session
            .current
            .as_ref()
            .map(|n| n.path.clone())
            .ok_or_else(|| io::Error::other("Open a note first"))
    }
    fn refresh_from_disk(&mut self, discard: bool) -> io::Result<()> {
        if let Some(current) = &self.session.current {
            if discard || !self.session.is_dirty() {
                match Repository.load(&current.path) {
                    Ok(note) if discard || note.body != current.body => {
                        self.session = Session::default();
                        self.session.text = note.body.clone().unwrap_or_default();
                        self.session.current = Some(note);
                        self.autosave_paused = false;
                        self.editor.set_text(&self.session.text);
                        self.load_neovim_note();
                    }
                    Ok(_) => self.autosave_paused = false,
                    Err(error)
                        if !discard
                            && matches!(
                                error.kind(),
                                io::ErrorKind::NotFound
                                    | io::ErrorKind::PermissionDenied
                                    | io::ErrorKind::NotADirectory
                            ) =>
                    {
                        // Keep the current copy and rescan the accessible folders.
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        self.refresh()
    }
    fn new_note(&mut self, name: &str) -> io::Result<()> {
        self.flush()?;
        check_notes_folder(&self.settings.notes_dir)?;
        let mut note = Repository.create(&self.settings.notes_dir)?;
        if !name.is_empty() {
            note = Repository.rename(&note.path, name)?;
        }
        self.open(&note.path)?;
        self.refresh()?;
        self.editor.mode = Mode::Insert;
        if let Some(neovim) = &mut self.neovim {
            neovim.input("i")?;
        }
        Ok(())
    }
    pub(crate) fn start_prompt(&mut self, kind: PromptKind) {
        self.prompt = Some(Prompt {
            kind,
            text: String::new(),
            completion: crate::completion::Completion::default(),
            remember: (matches!(
                kind,
                PromptKind::Unlock | PromptKind::CreateVault | PromptKind::ChangePassphrase
            ) && !session_only_login())
            .then_some(false),
        });
    }
    fn finish(&mut self, force: bool) -> io::Result<()> {
        if !force {
            self.flush()?;
            self.persist()?;
        }
        if let Some(cancel) = &self.device_cancel {
            cancel.cancel();
        }
        self.quit = true;
        Ok(())
    }
    pub fn key(&mut self, key: KeyEvent) -> io::Result<()> {
        self.poll_neovim()?;
        if self.device_cancel.is_some()
            && key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('c')
        {
            self.cancel_device_login();
            return Ok(());
        }
        if self.device_details {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
                return self.finish(false);
            }
            match key.code {
                KeyCode::Esc | KeyCode::Enter => {
                    self.device_details = false;
                    self.help_scroll = 0;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    self.help_scroll = (self.help_scroll + 1).min(200)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.help_scroll = self.help_scroll.saturating_sub(1)
                }
                KeyCode::PageDown => self.help_scroll = (self.help_scroll + 10).min(200),
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
                _ => (),
            }
            return Ok(());
        }
        if self.sync_settings.is_some() {
            if self.prompt.is_some() {
                let result = self.prompt_key(key);
                return self.sync_settings_result(result);
            }
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('q') {
                return self.finish(false);
            }
            let result = self.sync_settings_key(key);
            return self.sync_settings_result(result);
        }
        if self.sync_blocks_input() {
            self.status = "Sync operation running; editing temporarily paused".into();
            return Ok(());
        }
        if self.help {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    self.help_scroll = (self.help_scroll + 1).min(200)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.help_scroll = self.help_scroll.saturating_sub(1)
                }
                KeyCode::PageDown => self.help_scroll = (self.help_scroll + 10).min(200),
                KeyCode::PageUp => self.help_scroll = self.help_scroll.saturating_sub(10),
                KeyCode::Home => self.help_scroll = 0,
                _ => {
                    self.help = false;
                    self.help_scroll = 0;
                    self.path_details = None;
                }
            }
            return Ok(());
        }
        if self.prompt.is_some() {
            return self.prompt_key(key);
        }
        if key.code == KeyCode::F(1) && key.modifiers.is_empty() {
            self.help = true;
            return Ok(());
        }
        if key.code == KeyCode::F(2) && key.modifiers.is_empty() {
            if let Some(neovim) = &mut self.neovim {
                // This is also the recovery shortcut when the child/queue is
                // stalled. Never prevent opening host commands on an RPC error.
                let _ = neovim.input("<Esc>");
            }
            self.start_prompt(PromptKind::Command);
            return Ok(());
        }
        if key.code == KeyCode::F(6)
            && !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SUPER)
        {
            self.synchronize_neovim()?;
            return self.switch_pane(key.modifiers.contains(KeyModifiers::SHIFT));
        }
        if self.focus == Focus::Editor {
            if let Some(neovim) = &mut self.neovim {
                if self.session.current.is_none() {
                    self.status = "F2 then new NAME creates a note".into();
                    return Ok(());
                }
                return neovim.key(key);
            }
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            match key.code {
                KeyCode::Char('q') => return self.finish(false),
                KeyCode::Char('s') => {
                    self.flush()?;
                    self.persist()?;
                    self.status = "Saved".into();
                    return Ok(());
                }
                KeyCode::Char('n') => return self.new_note(""),
                KeyCode::Char('c') => {
                    self.editor.mode = Mode::Normal;
                    self.editor.area.cancel_selection();
                    self.status = "Use :q to save and quit, or :q! to discard".into();
                    return Ok(());
                }
                _ => (),
            }
        }
        let typing = self.focus == Focus::Editor && self.editor.mode == Mode::Insert;
        if !typing {
            match key.code {
                KeyCode::Char('H' | 'L') => {
                    return self.switch_pane(key.code == KeyCode::Char('H'))
                }
                KeyCode::Char(':') => {
                    self.start_prompt(PromptKind::Command);
                    return Ok(());
                }
                KeyCode::Char('/') => {
                    self.start_prompt(if self.focus == Focus::Editor {
                        PromptKind::Find
                    } else {
                        PromptKind::NotesSearch
                    });
                    return Ok(());
                }
                KeyCode::Char('?') => {
                    self.help = true;
                    return Ok(());
                }
                _ => (),
            }
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                self.switch_pane(key.code == KeyCode::BackTab)?;
            }
            _ if self.focus == Focus::Editor => {
                if self.session.current.is_none() {
                    self.status = ":new to create a note".into();
                    return Ok(());
                }
                if !typing && matches!(key.code, KeyCode::Char('n' | 'N')) {
                    let forward = key.code == KeyCode::Char('n');
                    if !self.find.is_empty() && !self.editor.find(&self.find, forward) {
                        self.status = "No match".into();
                    }
                } else {
                    self.editor.key(key);
                    self.sync_edit();
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if self.focus == Focus::Folders {
                    self.set_folder_cursor(
                        (self.folder_cursor() + 1).min(self.settings.note_folders.len()),
                    );
                } else {
                    self.select_note(
                        (self.note_index + 1).min(self.notes.len().saturating_sub(1)),
                    )?;
                }
            }
            KeyCode::Up | KeyCode::Char('k') => {
                if self.focus == Focus::Folders {
                    self.set_folder_cursor(self.folder_cursor().saturating_sub(1));
                } else {
                    self.select_note(self.note_index.saturating_sub(1))?;
                }
            }
            KeyCode::Enter => {
                if self.focus == Focus::Folders {
                    self.activate_folder_row(self.folder_cursor())?;
                } else if let Some(path) = self.notes.get(self.note_index).map(|n| n.path.clone()) {
                    self.open(&path)?;
                }
            }
            KeyCode::Char('p') => {
                if let Some(path) = self.notes.get(self.note_index).map(|n| n.path.clone()) {
                    self.pin(&path)?;
                }
            }
            KeyCode::Esc => {
                self.query.clear();
                self.refresh()?;
            }
            _ => (),
        }
        Ok(())
    }
    fn prompt_key(&mut self, key: KeyEvent) -> io::Result<()> {
        if self
            .prompt
            .as_ref()
            .is_some_and(|p| p.kind == PromptKind::ConfirmIssuer)
        {
            match key.code {
                KeyCode::PageDown => {
                    self.help_scroll = self.help_scroll.saturating_add(5);
                    return Ok(());
                }
                KeyCode::PageUp => {
                    self.help_scroll = self.help_scroll.saturating_sub(5);
                    return Ok(());
                }
                _ => (),
            }
        }
        if key.code == KeyCode::Esc {
            if self.pending_auth.take().is_some() {
                self.sync_status = "Identity provider approval cancelled".into();
                self.status.clone_from(&self.sync_status);
            }
            if let Some(prompt) = &mut self.prompt {
                if prompt.kind.secret() {
                    prompt.text.zeroize();
                }
            }
            if self.recovery_key.take().is_some() {
                self.sync_start(SyncCommand::Lock)?;
            }
            self.prompt = None;
            return Ok(());
        }
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            let prompt = self.prompt.as_mut().unwrap();
            let backwards = key.code == KeyCode::BackTab;
            let folder_count = self.settings.note_folders.len();
            match prompt.kind {
                PromptKind::Command => prompt.completion.cycle(
                    &mut prompt.text,
                    backwards,
                    folder_count,
                    &std::env::current_dir()?,
                    &self.home,
                )?,
                PromptKind::OpenLocalFolder => {
                    let cwd = std::env::current_dir()?;
                    prompt
                        .completion
                        .cycle_with(&mut prompt.text, backwards, |value| {
                            crate::completion::folders(value, folder_count, &cwd, &self.home)
                        })?;
                }
                PromptKind::LocalFolderColor => {
                    prompt
                        .completion
                        .cycle_with(&mut prompt.text, backwards, |value| {
                            Ok(crate::completion::colors(value))
                        })?
                }
                _ => {
                    if let Some(remember) = &mut prompt.remember {
                        *remember = !*remember;
                    }
                }
            }
            return Ok(());
        }
        if key.code == KeyCode::Enter {
            let prompt = self.prompt.take().unwrap();
            match prompt.kind {
                PromptKind::Command => self.command(&prompt.text)?,
                PromptKind::NotesSearch => {
                    self.query = prompt.text;
                    self.focus = Focus::Notes;
                    self.refresh()?;
                }
                PromptKind::Find => {
                    self.find = prompt.text;
                    if !self.editor.find(&self.find, true) {
                        self.status = "No match".into();
                    }
                }
                PromptKind::Delete => {
                    if prompt.text == "yes" {
                        self.flush()?;
                        let path = self.current_path()?;
                        Repository.delete(&path)?;
                        self.session.discard_deleted(&path);
                        self.settings.delete_note(&path);
                        self.editor.set_text("");
                        if self.neovim.is_some() {
                            self.load_neovim_note();
                        }
                        self.focus = Focus::Notes;
                        self.persist()?;
                        self.refresh()?;
                    }
                }
                PromptKind::Unlock
                | PromptKind::CreateVault
                | PromptKind::RecoverVault
                | PromptKind::ChangePassphrase => {
                    let secret = Zeroizing::new(prompt.text);
                    let command = if prompt.kind == PromptKind::RecoverVault {
                        SyncCommand::Recover(secret)
                    } else {
                        SyncCommand::Passphrase {
                            action: match prompt.kind {
                                PromptKind::Unlock => PassphraseAction::Unlock,
                                PromptKind::CreateVault => PassphraseAction::Create,
                                _ => PassphraseAction::Change,
                            },
                            passphrase: secret,
                            remember: prompt.remember.unwrap_or(false),
                        }
                    };
                    self.sync_start(command)?;
                }
                PromptKind::ConfirmRecovery => {
                    self.recovery_key = None;
                    self.sync_start(if prompt.text == "yes" {
                        SyncCommand::ConfirmRecovery
                    } else {
                        SyncCommand::Lock
                    })?;
                }
                PromptKind::SyncServer => {
                    let settings = self.sync_settings.as_mut().unwrap();
                    settings.draft.server = prompt.text.trim().into();
                    settings.review_authentication = true;
                }
                PromptKind::SyncDownloadDirectory => {
                    let path = self.sync_directory(&prompt.text)?;
                    self.sync_settings.as_mut().unwrap().draft.download_dir = Some(path);
                }
                PromptKind::SyncFolderPath => {
                    let path = fs::canonicalize(self.sync_directory(&prompt.text)?)?;
                    check_notes_folder(&path)?;
                    self.sync_settings.as_mut().unwrap().map_folder(path)?;
                }
                PromptKind::OpenLocalFolder => self.open_local_folder_from_sync(&prompt.text)?,
                PromptKind::LocalFolderColor => self.color_local_folder_from_sync(&prompt.text)?,
                PromptKind::ConfirmIssuer => {
                    if let Some((config, previous)) = self.pending_auth.take() {
                        if prompt.text == "yes" {
                            self.save_discovered(config, previous.as_ref())?;
                        } else {
                            self.sync_status = "Identity provider approval declined".into();
                            self.status.clone_from(&self.sync_status);
                        }
                    }
                }
            }
        } else if let Some(prompt) = &mut self.prompt {
            match key.code {
                KeyCode::Char(c)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    prompt.completion.reset();
                    prompt.text.push(c)
                }
                KeyCode::Char('u')
                    if key.modifiers == KeyModifiers::CONTROL
                        && matches!(
                            prompt.kind,
                            PromptKind::SyncServer
                                | PromptKind::SyncDownloadDirectory
                                | PromptKind::SyncFolderPath
                                | PromptKind::OpenLocalFolder
                                | PromptKind::LocalFolderColor
                        ) =>
                {
                    prompt.text.clear()
                }
                KeyCode::Backspace => {
                    prompt.completion.reset();
                    prompt.text.pop();
                }
                _ => (),
            }
        }
        Ok(())
    }
    fn pin(&mut self, path: &Path) -> io::Result<()> {
        self.settings
            .set_pinned(path, !self.settings.pinned_notes.contains(&path.to_owned()));
        self.persist()?;
        self.refresh()
    }
    pub fn command(&mut self, input: &str) -> io::Result<()> {
        let (command, arg) = input
            .trim()
            .split_once(char::is_whitespace)
            .unwrap_or((input.trim(), ""));
        let arg = arg.trim();
        if command.is_empty() {
            return Ok(());
        }
        if !crate::completion::COMMANDS
            .iter()
            .any(|entry| entry.trim_end() == command)
        {
            return Err(io::Error::other(format!(
                "Unknown command: {command}. F1 for help"
            )));
        }
        if command == "sync" {
            if !arg.is_empty() {
                return Err(io::Error::other("Use :sync without arguments"));
            }
            self.sync_settings = Some(SyncSettings::open(&self.sync, &self.settings)?);
            self.help = false;
            self.path_details = None;
            return Ok(());
        }
        match command {
            "q" | "q!" => return self.finish(command == "q!"),
            "w" => {
                self.flush()?;
                self.persist()?;
                self.status = "Saved".into();
                return Ok(());
            }
            "refresh!" => return self.refresh_from_disk(true),
            _ => (),
        }
        self.synchronize_neovim()?;
        match command {
            "new" => self.new_note(arg)?,
            "rename" => {
                if arg.is_empty() {
                    return Err(io::Error::other("Usage: :rename NAME"));
                }
                self.flush()?;
                let old = self.current_path()?;
                let note = Repository.rename(&old, arg)?;
                self.sync.relocate(&old, &note.path)?;
                self.settings.rename_note(&old, &note.path);
                self.session.current = Some(note);
                self.load_neovim_note();
                self.persist()?;
                self.refresh()?;
            }
            "move" => {
                self.flush()?;
                let folder = self.folder_arg(arg)?;
                check_notes_folder(&folder)?;
                let old = self.current_path()?;
                let note = Repository.move_note(&old, &folder)?;
                self.sync.relocate(&old, &note.path)?;
                self.settings.rename_note(&old, &note.path);
                self.session.current = Some(note.clone());
                self.open(&note.path)?;
                self.load_neovim_note();
                self.persist()?;
                self.refresh()?;
            }
            "pin" => {
                let path = self.current_path()?;
                self.pin(&path)?;
            }
            "delete" => {
                self.current_path()?;
                self.start_prompt(PromptKind::Delete);
            }
            "refresh" => self.refresh_from_disk(false)?,
            "search" => {
                self.query = arg.to_owned();
                self.focus = Focus::Notes;
                self.refresh()?;
            }
            "saveas" => self.save_as(arg)?,
            "replace" => {
                let parts = shell_words::split(arg).map_err(io::Error::other)?;
                if parts.len() != 2 || parts[0].is_empty() {
                    return Err(io::Error::other(
                        "Usage: :replace 'find text' 'replacement' (all literal matches)",
                    ));
                }
                self.current_path()?;
                let text = self.editor.text().replace(&parts[0], &parts[1]);
                if let Some(neovim) = &mut self.neovim {
                    neovim.replace(&text)?;
                } else {
                    self.editor.replace_text(&text);
                    self.sync_edit();
                }
            }
            "set" => {
                match arg {
                    "editor neovim" => {
                        self.flush()?;
                        if self.neovim.is_none() { self.start_neovim(self.preferences.nvim_clean)?; }
                        self.preferences.editor = EditorBackend::Neovim;
                        self.status = "Embedded Neovim enabled. F2: Paper Trail commands · F6: panes; : belongs to Neovim in the editor".into();
                    }
                    "editor builtin" => {
                        self.flush()?;
                        self.neovim = None;
                        self.preferences.editor = EditorBackend::Builtin;
                        self.status = "Built-in editor enabled".into();
                    }
                    "nvim-config clean" | "nvim-config user" => {
                        let clean = arg == "nvim-config clean";
                        self.flush()?;
                        if self.neovim.is_some() { self.start_neovim(clean)?; }
                        self.preferences.nvim_clean = clean;
                    }
                    "number" => self.preferences.hide_numbers = false,
                    "nonumber" => self.preferences.hide_numbers = true,
                    _ if arg.starts_with("folder-width ") => {
                        self.preferences.folder_width = arg[13..]
                            .trim()
                            .parse::<u16>()
                            .ok()
                            .filter(|n| (7..=30).contains(n))
                            .ok_or_else(|| {
                                io::Error::other("Use :set folder-width 7 through 30")
                            })?;
                    }
                    _ if arg.starts_with("note-width ") => {
                        let width = arg[11..].trim();
                        self.preferences.note_width = if width == "auto" {
                            None
                        } else {
                            Some(width.parse::<u16>().ok()
                                .filter(|n| (10..=80).contains(n))
                                .ok_or_else(|| io::Error::other(
                                    "Use :set note-width 10 through 80, or auto",
                                ))?)
                        };
                    }
                    _ => {
                        return Err(io::Error::other(
                            "Use :set editor builtin/neovim, nvim-config clean/user, number/nonumber, folder-width N (7–30), or note-width N (10–80)/auto",
                        ))
                    }
                }
                self.preferences.save(&self.preferences_path)?;
            }
            "path" => {
                self.status = if self.focus == Focus::Folders && self.folder_all_selected {
                    format!(
                        "All notes across bookmarked folders:\n{}",
                        self.settings
                            .note_folders
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\n")
                    )
                } else if self.focus == Focus::Folders {
                    self.settings
                        .note_folders
                        .get(self.folder_index)
                        .unwrap_or(&self.settings.notes_dir)
                        .display()
                        .to_string()
                } else {
                    self.current_path()
                        .unwrap_or_else(|_| self.settings.notes_dir.clone())
                        .display()
                        .to_string()
                };
                self.path_details = Some(self.status.clone());
                self.help_scroll = 0;
                self.help = true;
            }
            _ => {
                return Err(io::Error::other(format!(
                    "Unknown command: {command}. F1 for help"
                )))
            }
        }
        Ok(())
    }

    fn sync_start(&mut self, command: SyncCommand) -> io::Result<()> {
        if (self.discovery_job.is_some() || self.pending_auth.is_some())
            && !matches!(&command, SyncCommand::Lock | SyncCommand::Logout)
        {
            return Err(io::Error::other(
                "Finish or cancel authentication discovery first",
            ));
        }
        if self.sync_job.is_some() {
            return Err(io::Error::other("Sync operation already running"));
        }
        // Lock/sign-out must remain available even if a local note cannot save.
        // They do not discard the editor buffer or change plaintext note files.
        if !matches!(&command, SyncCommand::Lock | SyncCommand::Logout) {
            if matches!(&command, SyncCommand::Sync { .. }) {
                self.poll_neovim()?;
                self.flush_observed()?;
            } else {
                self.flush()?;
            }
            self.persist()?;
        }
        let message = match &command {
            SyncCommand::DeviceLogin { .. } => "Requesting a device login code…",
            SyncCommand::Login => "Opening the system browser for sign-in…",
            SyncCommand::DeleteFolder { .. } => {
                "Deleting folder from server… Local files are kept."
            }
            _ => "Sync operation running…",
        };
        self.sync_restoring = matches!(&command, SyncCommand::Restore);
        self.sync_folder_deleting = matches!(&command, SyncCommand::DeleteFolder { .. });
        let cancel = Cancellation::default();
        self.sync_cancel = (!matches!(
            &command,
            SyncCommand::Lock | SyncCommand::Logout | SyncCommand::DeleteFolder { .. }
        ))
        .then(|| cancel.clone());
        self.sync_job = Some(if matches!(&command, SyncCommand::Sync { .. }) {
            let (events, receiver) = std::sync::mpsc::channel();
            self.sync_events = Some(receiver);
            self.sync_phase = Some(SyncPhase::Connecting);
            self.sync.submit_observed(command, cancel, move |event| {
                let _ = events.send(event);
            })
        } else {
            self.sync.submit_cancellable(command, cancel)
        });
        self.sync_last = Instant::now();
        self.status = message.into();
        self.sync_status.clone_from(&self.status);
        Ok(())
    }
    pub(crate) fn sync_progress_message(&self) -> Option<String> {
        let phase = self.sync_phase?;
        if self
            .sync_cancel
            .as_ref()
            .is_some_and(Cancellation::is_cancelled)
        {
            return Some("Cancelling sync…".into());
        }
        Some(match phase {
            SyncPhase::Connecting => "Connecting to sync server…".into(),
            SyncPhase::CheckingServer => "Checking server for changes…".into(),
            SyncPhase::PreparingFolders => "Syncing folder metadata…".into(),
            SyncPhase::ScanningLocal => "Scanning local files…".into(),
            SyncPhase::Uploading(0) => "Uploading local changes…".into(),
            SyncPhase::Uploading(count) => format!("Uploading local changes… {count} uploaded"),
            SyncPhase::Fetching(0) => "Fetching remote changes…".into(),
            SyncPhase::Fetching(count) => format!("Fetching remote changes… {count} received"),
            SyncPhase::Applying(0) => "Applying deferred changes…".into(),
            SyncPhase::Applying(count) => format!("Applying remote changes… {count} received"),
            SyncPhase::Finishing => "Saving sync settings and metadata…".into(),
        })
    }
    fn sync_blocks_input(&self) -> bool {
        self.sync_job.is_some() && self.device_cancel.is_none() && !self.sync_restoring
    }
    pub(crate) fn login_device(&mut self) -> io::Result<()> {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = papertrail_sync::auth::device::Cancellation::default();
        // SSH/headless sessions must not wait for a desktop keyring unlock prompt.
        self.sync_start(SyncCommand::DeviceLogin {
            notifications: tx,
            cancel: cancel.clone(),
            session_only: session_only_login(),
        })?;
        self.device_cancel = Some(cancel);
        self.device_notifications = Some(rx);
        self.device_prompt = None;
        self.device_details = false;
        Ok(())
    }
    fn end_sync_session(&mut self, sign_out: bool) -> io::Result<()> {
        self.sync_unlocked = false;
        self.recovery_key = None;
        let command = if sign_out {
            SyncCommand::Logout
        } else {
            SyncCommand::Lock
        };
        if self.sync_job.is_none() {
            return self.sync_start(command);
        }
        if self.device_cancel.is_some() {
            self.cancel_device_login();
        }
        self.after_login = Some(command);
        self.status = if sign_out {
            "Finishing the current sync operation, then signing out…"
        } else {
            "Finishing the current sync operation, then locking…"
        }
        .into();
        self.sync_status.clone_from(&self.status);
        Ok(())
    }

    fn cancel_device_login(&mut self) {
        if let Some(cancel) = &self.device_cancel {
            self.status = if cancel.cancel() {
                "Cancelling device sign-in… Editing remains available."
            } else {
                "Sign-in is already approved and finishing. Use Sign Out in :sync to clear the session."
            }
            .into();
        } else {
            self.status = "No device sign-in is running".into();
        }
        self.device_prompt = None;
        self.device_details = false;
        self.sync_status.clone_from(&self.status);
    }
    fn sync_now(&mut self) -> io::Result<()> {
        self.sync_start(SyncCommand::Sync {
            settings: Box::new(self.settings.clone()),
            protected: self
                .session
                .current
                .as_ref()
                .filter(|_| self.focus == Focus::Editor || self.neovim.is_some())
                .map(|n| vec![n.path.clone()])
                .unwrap_or_default(),
        })
    }
    fn sync_poll(&mut self) -> io::Result<bool> {
        // Do not replace a command/secret prompt the user is currently typing.
        let discovered = self
            .discovery_job
            .as_ref()
            .filter(|_| self.prompt.is_none() && !self.device_details)
            .and_then(|job| match job.result.try_recv() {
                Ok(result) => Some(result),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                Err(_) => Some(Err(io::Error::other(
                    "Authentication discovery worker disconnected",
                ))),
            });
        let mut redraw = discovered.is_some();
        if let Some(result) = discovered {
            let previous = self.discovery_job.take().unwrap().previous;
            let result = result.and_then(|config| self.confirm_discovered(config, previous));
            self.sync_settings_result(result)?;
            self.sync_status.clone_from(&self.status);
        }
        if let Some(rx) = &self.device_notifications {
            while let Ok(prompt) = rx.try_recv() {
                if self
                    .device_cancel
                    .as_ref()
                    .is_some_and(|cancel| !cancel.is_cancelled())
                    && prompt.expires_at > Instant::now()
                {
                    if self.device_prompt.is_none() && self.sync_settings.is_some() {
                        self.device_details = true;
                        self.help_scroll = 0;
                    }
                    self.device_prompt = Some(prompt);
                    redraw = true;
                }
            }
        }
        let result = self.sync_job.as_ref().and_then(|rx| match rx.try_recv() {
            Ok(result) => Some(result),
            Err(std::sync::mpsc::TryRecvError::Empty) => None,
            Err(_) => Some(Err(io::Error::other("Sync worker disconnected"))),
        });
        if let Some(events) = &self.sync_events {
            for event in events.try_iter() {
                match event {
                    SyncEvent::Progress(phase) => {
                        redraw |= self.sync_phase != Some(phase);
                        self.sync_phase = Some(phase);
                    }
                    SyncEvent::Completed(summary) => {
                        self.last_successful_sync = Some(summary);
                        redraw = true;
                    }
                }
            }
        }
        let Some(result) = result else {
            return Ok(redraw);
        };
        self.sync_job = None;
        self.sync_cancel = None;
        self.sync_events = None;
        self.sync_phase = None;
        let folder_operation = std::mem::take(&mut self.sync_folder_deleting);
        self.sync_restoring = false;
        let device = self.device_cancel.take();
        self.device_notifications = None;
        self.device_prompt = None;
        self.device_details = false;
        self.sync_last = Instant::now();
        let after_login = self.after_login.take();
        let mut refresh_folders = folder_operation;
        match result {
            Ok(result) => {
                refresh_folders |= result.synced;
                let was_unlocked = self.sync_unlocked;
                self.sync_unlocked = result.unlocked && after_login.is_none();
                self.status = result.message;
                if let Some(warning) = &result.warning {
                    self.status.push_str(&format!(". {warning}"));
                }
                if result.synced {
                    self.settings = self
                        .file
                        .load(self.settings.notes_dir.clone(), &self.home)?;
                    self.baseline = self.settings.clone();
                    if self.focus != Focus::Editor
                        && self.neovim.is_none()
                        && !self.session.is_dirty()
                    {
                        self.session = Session::default();
                    }
                    self.refresh()?;
                }
                if let Some(key) = result.recovery {
                    self.recovery_key = Some(key);
                    self.start_prompt(PromptKind::ConfirmRecovery);
                } else if result.unlocked
                    && !was_unlocked
                    && device.is_none()
                    && after_login.is_none()
                    && result.warning.is_none()
                    && self.prompt.is_none()
                    && self.sync_settings.is_none()
                {
                    self.sync_now()?;
                }
            }
            Err(e) => {
                if device.is_none() && !folder_operation {
                    self.sync_unlocked = self.sync.unlocked() && after_login.is_none();
                }
                self.status = if device.as_ref().is_some_and(|cancel| cancel.is_cancelled()) {
                    "Device sign-in cancelled".into()
                } else {
                    e.to_string()
                };
            }
        }
        self.sync_status.clone_from(&self.status);
        if refresh_folders {
            if let Some(picker) = &mut self.sync_settings {
                picker.busy = false;
                picker.message = Some(self.status.clone());
                if let Err(error) = picker.refresh(&self.sync, &self.settings, false) {
                    self.status = error.to_string();
                    picker.message = Some(self.status.clone());
                }
            }
        }
        if let Some(command) = after_login {
            self.sync_start(command)?;
        }
        Ok(true)
    }
    pub(crate) fn confirm_discovered(
        &mut self,
        config: papertrail_sync::Config,
        previous: Option<papertrail_sync::Config>,
    ) -> io::Result<()> {
        if papertrail_sync::auth::config::needs_confirmation(previous.as_ref(), &config) {
            self.pending_auth = Some((config, previous));
            self.help = false;
            self.device_details = false;
            self.path_details = None;
            self.help_scroll = 0;
            self.start_prompt(PromptKind::ConfirmIssuer);
        } else {
            self.save_discovered(config, previous.as_ref())?;
        }
        Ok(())
    }
    fn save_discovered(
        &mut self,
        config: papertrail_sync::Config,
        previous: Option<&papertrail_sync::Config>,
    ) -> io::Result<()> {
        if self.sync.saved_config()?.as_ref() != previous {
            return Err(io::Error::other(
                "Sync configuration changed during discovery. Close and reopen :sync",
            ));
        }
        let mappings_changed =
            previous.is_some_and(|old| old.folder_mappings != config.folder_mappings);
        self.sync.configure(config)?;
        if mappings_changed {
            self.session = Session::default();
        }
        self.sync_unlocked = self.sync.unlocked();
        self.status = "Sync configuration saved".into();
        self.sync_status.clone_from(&self.status);
        if let Some(picker) = &mut self.sync_settings {
            let mut fresh = SyncSettings::open(&self.sync, &self.settings)?;
            fresh.show_folders = picker.show_folders;
            fresh.form = picker.form;
            fresh.state.select(picker.state.selected());
            fresh.message = Some(self.status.clone());
            *picker = fresh;
        }
        Ok(())
    }
    fn folder_arg(&self, arg: &str) -> io::Result<PathBuf> {
        if arg.is_empty() {
            return Err(io::Error::other(
                "Specify a folder path or its sidebar number",
            ));
        }
        if let Ok(index) = arg.parse::<usize>() {
            if index == 0 {
                return Err(io::Error::other("Folder numbers start at 1"));
            }
            return self
                .settings
                .note_folders
                .get(index.saturating_sub(1))
                .cloned()
                .ok_or_else(|| io::Error::other("Folder number out of range"));
        }
        let expanded = if let Some(suffix) = arg.strip_prefix("~/") {
            self.home.join(suffix)
        } else {
            PathBuf::from(arg)
        };
        Ok(expanded)
    }
    fn save_as(&mut self, arg: &str) -> io::Result<()> {
        if arg.is_empty() {
            return Err(io::Error::other("Usage: :saveas PATH (must not exist)"));
        }
        let path = if let Some(suffix) = arg.strip_prefix("~/") {
            self.home.join(suffix)
        } else {
            PathBuf::from(arg)
        };
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        check_notes_folder(parent)?;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)?;
        file.write_all(self.session.text.as_bytes())?;
        file.sync_all()?;
        let path = fs::canonicalize(path)?;
        self.session = Session::default();
        self.open(&path)?;
        self.refresh()?;
        self.status = format!("Saved a new copy: {}", path.display());
        Ok(())
    }
}

impl Drop for App {
    fn drop(&mut self) {
        if let Some(cancel) = &self.device_cancel {
            cancel.cancel();
        }
    }
}

fn session_only_login() -> bool {
    let ssh = std::env::var_os("SSH_CONNECTION").is_some() || std::env::var_os("SSH_TTY").is_some();
    let graphical = !cfg!(target_os = "linux")
        || std::env::var_os("DISPLAY").is_some()
        || std::env::var_os("WAYLAND_DISPLAY").is_some();
    ssh || !graphical
}

fn valid_color(value: &str) -> bool {
    value
        .strip_prefix("preset-")
        .and_then(|v| v.parse::<u8>().ok())
        .is_some_and(|v| v < 12)
        || (value.len() == 7
            && value.starts_with('#')
            && value[1..].bytes().all(|c| c.is_ascii_hexdigit()))
}
