// SPDX-License-Identifier: GPL-3.0-or-later
//! Device-local selection drafts, plus separately confirmed server operations.
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use papertrail_core::Settings;
use papertrail_storage::startup::check_notes_folder;
use papertrail_sync::{
    control::Service,
    folders::{FolderChoice, LegacyNote},
    same_directory, Config,
};
use ratatui::{
    layout::{Position, Rect},
    widgets::ListState,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
};

pub enum Action {
    None,
    Save,
    Cancel,
    Delete(String),
    Resync(String),
    AcceptRemote(String),
    MapFolder,
    ManageLocal,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FolderOperation {
    Delete,
    Resync,
    AcceptRemote,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Server,
    DownloadDirectory,
    AutoDownload,
    Folders,
    Legacy(usize),
    Save,
    SignIn,
    Browser,
    SignOut,
    Unlock,
    Lock,
    Create,
    Recover,
    ChangePassphrase,
    Status,
    SyncNow,
    DeviceCode,
    CancelOperation,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LocalFolderAction {
    OpenDirectory,
    Activate,
    Close,
    Color,
    MoveUp,
    MoveDown,
    ShowAll,
}

pub struct Confirmation {
    pub id: String,
    pub name: String,
    pub operation: FolderOperation,
    pub accept: bool,
    pub scroll: u16,
}

pub struct SyncSettings {
    pub choices: Vec<FolderChoice>,
    pub confirmation: Option<Confirmation>,
    pub busy: bool,
    pub message: Option<String>,
    pub state: ListState,
    pub area: Rect,
    pub details: bool,
    pub details_scroll: u16,
    colors: Vec<String>,
    restartable: BTreeSet<String>,
    published: BTreeSet<String>,
    pub show_folders: bool,
    pub review_authentication: bool,
    pub form: ListState,
    pub local_menu: Option<ListState>,
    pub local_button: Rect,
    pub legacy: Vec<LegacyNote>,
    pub legacy_targets: BTreeMap<String, String>,
    pub draft: Config,
    pub previous: Option<Config>,
    original_choices: Vec<FolderChoice>,
}
impl SyncSettings {
    pub fn open(service: &Service, settings: &Settings) -> io::Result<Self> {
        let previous = service.saved_config()?;
        let mut draft = previous.clone().unwrap_or_else(|| Config {
            folders: vec![settings.notes_dir.clone()],
            ..Config::default()
        });
        draft.download_dir = draft.download_root().ok();
        let mut choices = service.folder_choices(settings)?;
        if previous.is_none() {
            for choice in &mut choices {
                choice.selected = choice
                    .path
                    .as_ref()
                    .is_some_and(|path| same_directory(path, &settings.notes_dir));
            }
        }
        let snapshot = service.snapshot()?;
        let catalog = snapshot
            .as_ref()
            .and_then(|state| state.catalog.as_ref().or(state.catalog_draft.as_ref()));
        let mut colors: Vec<String> = choices
            .iter()
            .map(|choice| {
                choice
                    .path
                    .as_ref()
                    .and_then(|path| {
                        settings.folder_colors.get(path).or_else(|| {
                            settings
                                .folder_colors
                                .iter()
                                .find(|(alias, _)| same_directory(alias, path))
                                .map(|(_, color)| color)
                        })
                    })
                    .or_else(|| {
                        choice.id.as_ref().and_then(|id| {
                            catalog
                                .and_then(|catalog| catalog.folders.get(id))
                                .map(|folder| &folder.color)
                        })
                    })
                    .cloned()
                    .unwrap_or_else(|| "preset-0".into())
            })
            .collect();
        let mut restartable = BTreeSet::new();
        let mut published = BTreeSet::new();
        if let Some(state) = &snapshot {
            if let Some(catalog) = &state.catalog {
                for (id, data) in &catalog.folders {
                    if catalog.deleted_folders.contains(id) {
                        let Some(binding) = state.bindings.get(id).filter(|b| {
                            b.path.is_dir()
                                && settings
                                    .note_folders
                                    .iter()
                                    .any(|p| same_directory(p, &b.path))
                        }) else {
                            continue;
                        };
                        choices.push(FolderChoice {
                            id: Some(id.clone()),
                            path: Some(binding.path.clone()),
                            name: data.name.clone(),
                            selected: false,
                            conflict: false,
                            stored_path: None,
                        });
                        colors.push(data.color.clone());
                        restartable.insert(id.clone());
                    } else {
                        published.insert(id.clone());
                    }
                }
            }
        }
        let mut legacy_targets = BTreeMap::new();
        if let Some(state) = &snapshot {
            let catalogs = || state.catalog.iter().chain(&state.catalog_draft);
            for (id, folder) in catalogs().flat_map(|catalog| &catalog.folders) {
                if !catalogs().any(|catalog| catalog.deleted_folders.contains(id)) {
                    legacy_targets
                        .entry(id.clone())
                        .or_insert_with(|| folder.name.clone());
                }
            }
        }
        Ok(Self {
            original_choices: choices.clone(),
            choices,
            restartable,
            published,
            confirmation: None,
            busy: false,
            message: None,
            state: ListState::default().with_selected(Some(0)),
            area: Rect::default(),
            details: false,
            details_scroll: 0,
            colors,
            show_folders: false,
            review_authentication: false,
            form: ListState::default().with_selected(Some(0)),
            local_menu: None,
            local_button: Rect::default(),
            legacy: snapshot
                .map(|state| state.legacy_pending)
                .unwrap_or_default(),
            legacy_targets,
            draft,
            previous,
        })
    }
    pub fn color(&self, index: usize) -> &str {
        self.colors
            .get(index)
            .map(String::as_str)
            .unwrap_or("preset-0")
    }
    pub fn visible_choices(&self) -> &[FolderChoice] {
        &self.choices
    }
    pub fn local_only(&self, index: usize) -> bool {
        self.choices
            .get(index)
            .and_then(|c| c.id.as_ref())
            .is_some_and(|id| self.restartable.contains(id))
    }
    pub fn check_current(&self, service: &Service) -> io::Result<()> {
        if service.saved_config()? != self.previous {
            return Err(io::Error::other(
                "Sync configuration changed. Close and reopen :sync to reload it",
            ));
        }
        Ok(())
    }
    /// Reconcile remote operations without discarding the user's other toggles.
    pub fn refresh(
        &mut self,
        service: &Service,
        settings: &Settings,
        resynced: bool,
    ) -> io::Result<()> {
        let path = resynced
            .then(|| {
                self.selected_choice()
                    .and_then(|choice| choice.path.clone())
            })
            .flatten();
        if !resynced {
            self.check_current(service)?;
        }
        self.rebuild(service, settings, path.as_deref())
    }

    pub fn refresh_local_folders(
        &mut self,
        service: &Service,
        settings: &Settings,
        selected: Option<&Path>,
        closed: Option<&Path>,
    ) -> io::Result<()> {
        if let Some(path) = closed {
            // Closing a bookmark also pauses its saved sync selection. Drop
            // edits touching that directory before rebasing the rest of the draft.
            for (choice, original) in self.choices.iter_mut().zip(&self.original_choices) {
                if [&choice.path, &original.path]
                    .into_iter()
                    .flatten()
                    .any(|candidate| same_directory(candidate, path))
                {
                    *choice = original.clone();
                }
            }
        } else {
            self.check_current(service)?;
        }
        self.rebuild(service, settings, selected)
    }

    fn rebuild(
        &mut self,
        service: &Service,
        settings: &Settings,
        selected: Option<&Path>,
    ) -> io::Result<()> {
        let mut fresh = Self::open(service, settings)?;
        for choice in &mut fresh.choices {
            if choice
                .id
                .as_ref()
                .is_some_and(|id| fresh.restartable.contains(id))
            {
                continue;
            }
            if let Some((old, original)) =
                self.choices
                    .iter()
                    .zip(&self.original_choices)
                    .find(|(_, original)| {
                        (choice.id.is_some() && original.id == choice.id)
                            || (original.id.is_none()
                                && original
                                    .path
                                    .as_ref()
                                    .zip(choice.path.as_ref())
                                    .is_some_and(|(a, b)| same_directory(a, b)))
                    })
            {
                if old.selected != original.selected {
                    choice.selected = old.selected;
                }
                if old.path != original.path {
                    if let (Some(id), Some(path)) = (&choice.id, &old.path) {
                        fresh.draft.folder_mappings.insert(id.clone(), path.clone());
                    }
                    choice.path.clone_from(&old.path);
                }
            }
        }
        fresh.draft.server.clone_from(&self.draft.server);
        fresh.draft.auto_download = self.draft.auto_download;
        fresh
            .draft
            .download_dir
            .clone_from(&self.draft.download_dir);
        fresh
            .draft
            .legacy_note_mappings
            .clone_from(&self.draft.legacy_note_mappings);
        fresh.show_folders = self.show_folders;
        fresh.review_authentication = self.review_authentication;
        fresh.form = self.form;
        fresh.local_menu = self.local_menu;
        fresh.state.select(
            self.state
                .selected()
                .map(|i| i.min(fresh.visible_choices().len().saturating_sub(1))),
        );
        if let Some(index) = selected.and_then(|path| {
            fresh.original_choices.iter().position(|choice| {
                choice
                    .path
                    .as_ref()
                    .is_some_and(|p| same_directory(p, path))
            })
        }) {
            fresh.state.select(Some(index));
        }
        fresh.area = self.area;
        fresh.message = self.message.clone();
        *self = fresh;
        Ok(())
    }
    fn request_operation(&mut self, operation: FolderOperation) {
        let Some(choice) = self
            .state
            .selected()
            .and_then(|i| self.visible_choices().get(i))
        else {
            return;
        };
        let Some(id) = &choice.id else {
            self.message = Some("This folder has not been published to the server".into());
            return;
        };
        if operation == FolderOperation::Resync && !self.restartable.contains(id) {
            self.message =
                Some("This folder already has a sync identity; use Space to select it".into());
            return;
        }
        if operation == FolderOperation::Delete && self.restartable.contains(id) {
            self.message = Some("This folder is local only; use s to Sync as New Folder".into());
            return;
        }
        if operation == FolderOperation::Delete && !self.published.contains(id) {
            self.message = Some("This folder has not been published to the server".into());
            return;
        }
        if operation == FolderOperation::AcceptRemote && !choice.conflict {
            self.message = Some("This folder has no name or color conflict".into());
            return;
        }
        self.confirmation = Some(Confirmation {
            id: id.clone(),
            name: choice.name.clone(),
            operation,
            accept: false,
            scroll: 0,
        });
    }
    pub fn description(&self) -> String {
        let Some(choice) = self
            .state
            .selected()
            .and_then(|index| self.visible_choices().get(index))
        else {
            return String::new();
        };
        let path = choice
            .path
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| {
                format!(
                    "Automatic download under {}",
                    self.draft
                        .download_root()
                        .map(|root| root.display().to_string())
                        .unwrap_or_default()
                )
            });
        if choice
            .id
            .as_ref()
            .is_some_and(|id| self.restartable.contains(id))
        {
            return format!("{} · Local only\nLocal: {path}\nUse s to Sync as New Folder. The deleted identity and history cannot be restored.", choice.name);
        }
        format!(
            "{}\nLocal: {path}\nID: {}{}{}",
            choice.name,
            choice
                .id
                .as_deref()
                .unwrap_or("Local folder · registered on next sync"),
            if choice.conflict {
                "\nMetadata conflict: press a to review the remote name and color."
            } else {
                ""
            },
            choice
                .stored_path
                .as_ref()
                .map(|p| format!(
                    "\nCurrent directory: {} (mapping change pending)",
                    p.display()
                ))
                .unwrap_or_default()
        )
    }
    fn move_by(&mut self, delta: isize) {
        self.state.select(Some(
            self.state
                .selected()
                .unwrap_or(0)
                .saturating_add_signed(delta)
                .min(self.visible_choices().len().saturating_sub(1)),
        ));
    }
    fn toggle(&mut self) {
        if self.state.selected().is_some_and(|i| self.local_only(i)) {
            self.message =
                Some("Use s to Sync as New Folder; the deleted identity cannot be reused".into());
            return;
        }
        if let Some(choice) = self
            .state
            .selected()
            .and_then(|index| self.choices.get_mut(index))
        {
            choice.selected = !choice.selected;
        }
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if self.busy {
            // Closing is safe: the confirmed remote operation still completes.
            return if key.code == KeyCode::Esc
                || (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
            {
                Action::Cancel
            } else {
                Action::None
            };
        }
        if let Some(confirm) = &mut self.confirmation {
            match key.code {
                KeyCode::Esc => self.confirmation = None,
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.confirmation = None
                }
                KeyCode::Tab | KeyCode::BackTab | KeyCode::Left | KeyCode::Right => {
                    confirm.accept = !confirm.accept
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    confirm.scroll = confirm.scroll.saturating_add(1)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    confirm.scroll = confirm.scroll.saturating_sub(1)
                }
                KeyCode::PageDown => confirm.scroll = confirm.scroll.saturating_add(5),
                KeyCode::PageUp => confirm.scroll = confirm.scroll.saturating_sub(5),
                KeyCode::Enter => {
                    let confirm = self.confirmation.take().unwrap();
                    if confirm.accept {
                        return match confirm.operation {
                            FolderOperation::Resync => Action::Resync(confirm.id),
                            FolderOperation::Delete => Action::Delete(confirm.id),
                            FolderOperation::AcceptRemote => Action::AcceptRemote(confirm.id),
                        };
                    }
                }
                _ => (),
            }
            return Action::None;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            return if key.code == KeyCode::Char('c') {
                Action::Cancel
            } else {
                Action::None
            };
        }
        if self.details {
            match key.code {
                KeyCode::Esc | KeyCode::Enter | KeyCode::Char('i') => self.details = false,
                KeyCode::Down | KeyCode::Char('j') => {
                    self.details_scroll = self.details_scroll.saturating_add(1)
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    self.details_scroll = self.details_scroll.saturating_sub(1)
                }
                KeyCode::PageDown => self.details_scroll = self.details_scroll.saturating_add(5),
                KeyCode::PageUp => self.details_scroll = self.details_scroll.saturating_sub(5),
                KeyCode::Home => self.details_scroll = 0,
                _ => (),
            }
            return Action::None;
        }
        match key.code {
            KeyCode::Esc => return Action::Cancel,
            KeyCode::Enter => return Action::Save,
            KeyCode::Char('d') | KeyCode::Delete => self.request_operation(FolderOperation::Delete),
            KeyCode::Char('s') => self.request_operation(FolderOperation::Resync),
            KeyCode::Char('a') => self.request_operation(FolderOperation::AcceptRemote),
            KeyCode::Char('m') => return Action::MapFolder,
            KeyCode::Char('f') => return Action::ManageLocal,
            KeyCode::Tab | KeyCode::BackTab => self.show_folders = false,
            KeyCode::Char(' ') => self.toggle(),
            KeyCode::Char('i') => {
                self.details = true;
                self.details_scroll = 0;
            }
            KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
            KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
            KeyCode::PageDown => self.move_by(self.area.height.max(1) as isize),
            KeyCode::PageUp => self.move_by(-(self.area.height.max(1) as isize)),
            KeyCode::Home => self.state.select(Some(0)),
            KeyCode::End => self
                .state
                .select(Some(self.visible_choices().len().saturating_sub(1))),
            _ => (),
        }
        Action::None
    }
    pub fn mouse(&mut self, event: MouseEvent) {
        if self.busy {
            return;
        }
        if let Some(confirm) = &mut self.confirmation {
            match event.kind {
                MouseEventKind::ScrollDown => confirm.scroll = confirm.scroll.saturating_add(3),
                MouseEventKind::ScrollUp => confirm.scroll = confirm.scroll.saturating_sub(3),
                _ => (),
            }
            return;
        }
        if !self.area.contains(Position::new(event.column, event.row)) {
            return;
        }
        if self.details {
            match event.kind {
                MouseEventKind::ScrollDown => {
                    self.details_scroll = self.details_scroll.saturating_add(3)
                }
                MouseEventKind::ScrollUp => {
                    self.details_scroll = self.details_scroll.saturating_sub(3)
                }
                _ => (),
            }
            return;
        }
        match event.kind {
            MouseEventKind::ScrollDown => self.move_by(3),
            MouseEventKind::ScrollUp => self.move_by(-3),
            MouseEventKind::Down(MouseButton::Left) => {
                let index = self.state.offset() + usize::from(event.row - self.area.y);
                if index < self.visible_choices().len() {
                    self.state.select(Some(index));
                    self.toggle();
                }
            }
            _ => (),
        }
    }
    pub fn selected_choice(&self) -> Option<&FolderChoice> {
        self.state
            .selected()
            .and_then(|index| self.choices.get(index))
    }

    pub fn local_bookmark(&self, settings: &Settings) -> Option<usize> {
        let path = self
            .original_choices
            .get(self.state.selected()?)?
            .path
            .as_ref()?;
        settings
            .note_folders
            .iter()
            .position(|bookmark| same_directory(bookmark, path))
    }

    pub fn map_folder(&mut self, path: PathBuf) -> io::Result<()> {
        let index = self
            .state
            .selected()
            .filter(|index| !self.local_only(*index));
        let choice = index
            .and_then(|index| self.choices.get_mut(index))
            .filter(|choice| choice.id.is_some())
            .ok_or_else(|| {
                io::Error::other("Choose a synced folder to map to a local directory")
            })?;
        self.draft
            .folder_mappings
            .insert(choice.id.clone().unwrap(), path.clone());
        choice.path = Some(path);
        choice.selected = true;
        Ok(())
    }

    pub fn has_changes(&self, previous: &Config) -> bool {
        self.review_authentication
            || self.draft.server != previous.server
            || self.draft.auto_download != previous.auto_download
            || self.draft.download_dir != previous.download_root().ok()
            || self.draft.folder_mappings != previous.folder_mappings
            || self.draft.legacy_note_mappings != previous.legacy_note_mappings
            || self
                .choices
                .iter()
                .zip(&self.original_choices)
                .any(|(choice, original)| choice.selected != original.selected)
    }

    pub fn configuration(&self) -> io::Result<Config> {
        let mut config = self.draft.clone();
        if !papertrail_sync::https(&config.server) {
            return Err(io::Error::other("Enter a valid HTTPS sync server URL"));
        }
        // Keep a valid download-only configuration even if every upload is unchecked.
        config.download_dir = Some(config.download_root()?);
        let mut selected_paths = Vec::new();
        for (choice, original) in self.choices.iter().zip(&self.original_choices) {
            if choice.path != original.path {
                if let Some(old) = &original.path {
                    config.folders.retain(|folder| !same_directory(folder, old));
                }
            }
            let selected = choice.selected
                && !choice
                    .id
                    .as_ref()
                    .is_some_and(|id| self.restartable.contains(id));
            if let Some(id) = &choice.id {
                if selected {
                    config.selected_folders.insert(id.clone());
                    config.excluded_folders.remove(id);
                } else {
                    config.selected_folders.remove(id);
                    config.excluded_folders.insert(id.clone());
                }
            }
            if let Some(path) = &choice.path {
                if selected {
                    selected_paths.push((path, choice.id.is_none()));
                } else {
                    config
                        .folders
                        .retain(|folder| !same_directory(folder, path));
                }
            }
        }
        for (path, is_local) in selected_paths {
            if config
                .folders
                .iter()
                .any(|folder| same_directory(folder, path))
            {
                continue;
            }
            let path = if is_local {
                let path = fs::canonicalize(path)?;
                check_notes_folder(&path)?;
                path
            } else {
                path.clone()
            };
            config.folders.push(path);
        }
        Ok(config)
    }
}
