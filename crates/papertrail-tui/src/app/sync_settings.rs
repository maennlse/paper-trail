// SPDX-License-Identifier: GPL-3.0-or-later
use super::{App, DiscoveryJob, Focus, PromptKind};
use crate::sync_settings::{Action as FolderAction, LocalFolderAction, Setting, SyncSettings};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use papertrail_sync::control::Command as SyncCommand;
use ratatui::{layout::Position, widgets::ListState};
use std::{io, path::PathBuf};

impl App {
    pub(crate) fn sync_settings_rows(&self, picker: &SyncSettings) -> Vec<(Setting, String)> {
        let signed_in = self.sync.signed_in();
        let folder_count = picker
            .choices
            .iter()
            .filter(|choice| choice.selected)
            .count();
        let directory = picker
            .draft
            .download_dir
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default();
        let server = if picker.draft.server.is_empty() {
            "Enter an HTTPS URL"
        } else {
            &picker.draft.server
        };
        let row = |setting, label: &str| (setting, label.to_owned());
        let mut rows = vec![
            (Setting::Server, format!("Server URL    {server}")),
            (
                Setting::DownloadDirectory,
                format!("Download directory    {directory}"),
            ),
            (
                Setting::AutoDownload,
                format!(
                    "Automatically download new folders    [{}]",
                    if picker.draft.auto_download { "x" } else { " " }
                ),
            ),
            (
                Setting::Folders,
                format!("Folders    {folder_count} selected"),
            ),
        ];
        for (index, note) in picker.legacy.iter().enumerate() {
            let assignment = picker
                .draft
                .legacy_note_mappings
                .get(&note.id)
                .and_then(|id| picker.legacy_targets.get_key_value(id))
                .map_or_else(
                    || "Choose a folder".into(),
                    |(id, name)| {
                        let short_id: String = id.chars().take(8).collect();
                        format!("{name} ({short_id})")
                    },
                );
            rows.push((
                Setting::Legacy(index),
                format!(
                    "Legacy assignment    {} / {} → {assignment}",
                    note.folder, note.filename
                ),
            ));
        }
        rows.push(row(Setting::Save, "Save Sync Configuration"));
        let signing_in = self.sync_restoring || self.device_cancel.is_some();
        if signed_in || signing_in {
            rows.push(row(Setting::SignOut, "Sign Out"));
        }
        if self.sync_unlocked || signing_in {
            rows.push(row(Setting::Lock, "Lock Vault"));
        }
        if signed_in {
            if self.sync_unlocked {
                rows.push(row(Setting::ChangePassphrase, "Change Vault Passphrase"));
            } else {
                rows.push(row(Setting::Unlock, "Unlock Vault"));
                if self.sync.vault_exists() != Some(true) {
                    rows.push(row(Setting::Create, "Create Encrypted Vault"));
                }
                rows.push(row(Setting::Recover, "Unlock with Recovery Key"));
            }
        } else {
            rows.push(row(Setting::SignIn, "Sign In with Device Code"));
            rows.push(row(Setting::Browser, "Sign In with Local Browser"));
        }
        rows.push(row(Setting::Status, "Refresh Status"));
        rows.push(row(Setting::SyncNow, "Sync Now"));
        if self.device_prompt.is_some() {
            rows.push(row(Setting::DeviceCode, "Show Verification URL and Code"));
        }
        if self.discovery_job.is_some()
            || self.sync_cancel.is_some()
            || self.device_cancel.is_some()
        {
            rows.push(row(Setting::CancelOperation, "Cancel Operation"));
        }
        rows
    }

    pub(super) fn sync_settings_key(&mut self, key: KeyEvent) -> io::Result<()> {
        let picker = self.sync_settings.as_ref().unwrap();
        if picker.show_folders {
            if picker.local_menu.is_some() {
                return self.local_folder_menu_key(key);
            }
            let busy = self.sync_job.is_some() || self.discovery_job.is_some();
            if busy
                && !picker.busy
                && !matches!(key.code, KeyCode::Esc | KeyCode::Tab | KeyCode::BackTab)
            {
                return Ok(());
            }
            return match self.sync_settings.as_mut().unwrap().key(key) {
                FolderAction::Save => self.save_sync_settings(),
                FolderAction::Cancel => {
                    self.close_sync_settings();
                    Ok(())
                }
                FolderAction::Delete(id) => self.sync_folder_operation(&id, false),
                FolderAction::Resync(id) => self.sync_folder_operation(&id, true),
                FolderAction::AcceptRemote(id) => {
                    self.check_sync_settings_idle()?;
                    self.sync_settings
                        .as_ref()
                        .unwrap()
                        .check_current(&self.sync)?;
                    self.sync.accept_remote_folder(&id, &self.settings)?;
                    let picker = self.sync_settings.as_mut().unwrap();
                    picker.refresh(&self.sync, &self.settings, false)?;
                    picker.message =
                        Some("Remote name and color will apply on the next sync".into());
                    Ok(())
                }
                FolderAction::MapFolder => {
                    let picker = self.sync_settings.as_ref().unwrap();
                    let choice = picker
                        .selected_choice()
                        .filter(|choice| choice.id.is_some())
                        .filter(|_| !picker.local_only(picker.state.selected().unwrap_or_default()))
                        .ok_or_else(|| {
                            io::Error::other("Choose a synced folder to map to a local directory")
                        })?;
                    let text = choice
                        .path
                        .as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_default();
                    self.edit_sync_setting(PromptKind::SyncFolderPath, text);
                    Ok(())
                }
                FolderAction::ManageLocal => self.show_local_folder_menu(),
                FolderAction::None => Ok(()),
            };
        }
        if key.code == KeyCode::Esc
            || (key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('c'))
        {
            self.close_sync_settings();
            return Ok(());
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(());
        }
        let rows = self.sync_settings_rows(picker);
        let picker = self.sync_settings.as_mut().unwrap();
        let index = picker.form.selected().unwrap_or(0).min(rows.len() - 1);
        let page = usize::from(picker.area.height.max(1));
        let next = match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                picker.show_folders = true;
                return Ok(());
            }
            KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right => {
                return self.activate_sync_setting(rows[index].0, false);
            }
            KeyCode::Left if matches!(rows[index].0, Setting::Legacy(_)) => {
                return self.activate_sync_setting(rows[index].0, true);
            }
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => index + 1,
            KeyCode::Home => 0,
            KeyCode::End => rows.len() - 1,
            KeyCode::PageUp => index.saturating_sub(page),
            KeyCode::PageDown => index + page,
            _ => return Ok(()),
        };
        picker.form.select(Some(next.min(rows.len() - 1)));
        Ok(())
    }

    pub(super) fn sync_settings_mouse(&mut self, event: MouseEvent) -> io::Result<()> {
        let picker = self.sync_settings.as_ref().unwrap();
        if picker.show_folders {
            if picker.local_menu.is_some() {
                return self.local_folder_menu_mouse(event);
            }
            if event.kind == MouseEventKind::Down(MouseButton::Left)
                && picker
                    .local_button
                    .contains(Position::new(event.column, event.row))
            {
                return self.show_local_folder_menu();
            }
            if picker.busy || (self.sync_job.is_none() && self.discovery_job.is_none()) {
                self.sync_settings.as_mut().unwrap().mouse(event);
            }
            return Ok(());
        }
        if !picker.area.contains(Position::new(event.column, event.row)) {
            return Ok(());
        }
        let rows = self.sync_settings_rows(picker);
        let picker = self.sync_settings.as_mut().unwrap();
        let index = picker.form.selected().unwrap_or(0);
        let next = match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let index = picker.form.offset() + usize::from(event.row - picker.area.y);
                if let Some((setting, _)) = rows.get(index) {
                    picker.form.select(Some(index));
                    return self.activate_sync_setting(*setting, false);
                }
                return Ok(());
            }
            MouseEventKind::ScrollUp => index.saturating_sub(3),
            MouseEventKind::ScrollDown => index + 3,
            _ => return Ok(()),
        };
        picker.form.select(Some(next.min(rows.len() - 1)));
        Ok(())
    }

    pub(crate) fn local_folder_actions(
        &self,
        picker: &SyncSettings,
    ) -> Vec<(LocalFolderAction, &'static str)> {
        use LocalFolderAction::*;
        let mut actions = Vec::new();
        if let Some(index) = picker.local_bookmark(&self.settings) {
            actions.push((Activate, "Show Notes in This Folder"));
            actions.push((Close, "Close Local Folder and Pause Sync"));
            actions.push((Color, "Change Folder Color…"));
            if index > 0 {
                actions.push((MoveUp, "Move Up in Sidebar"));
            }
            if index + 1 < self.settings.note_folders.len() {
                actions.push((MoveDown, "Move Down in Sidebar"));
            }
        }
        actions.push((OpenDirectory, "Open Folder by Path…"));
        actions.push((ShowAll, "Show All Notes"));
        actions
    }

    fn show_local_folder_menu(&mut self) -> io::Result<()> {
        self.check_sync_settings_idle()?;
        let picker = self.sync_settings.as_mut().unwrap();
        picker.local_menu = Some(ListState::default().with_selected(Some(0)));
        picker.message = None;
        Ok(())
    }

    fn local_folder_menu_key(&mut self, key: KeyEvent) -> io::Result<()> {
        if key.code == KeyCode::Esc
            || (key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('c'))
        {
            self.sync_settings.as_mut().unwrap().local_menu = None;
            return Ok(());
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return Ok(());
        }
        let picker = self.sync_settings.as_ref().unwrap();
        let actions = self.local_folder_actions(picker);
        let picker = self.sync_settings.as_mut().unwrap();
        let menu = picker.local_menu.as_mut().unwrap();
        let last = actions.len() - 1;
        let index = menu.selected().unwrap_or(0).min(last);
        let next = match key.code {
            KeyCode::Enter => return self.activate_local_folder_action(actions[index].0),
            KeyCode::Down | KeyCode::Char('j') => (index + 1).min(last),
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Home | KeyCode::PageUp => 0,
            KeyCode::End | KeyCode::PageDown => last,
            _ => return Ok(()),
        };
        menu.select(Some(next));
        Ok(())
    }

    fn local_folder_menu_mouse(&mut self, event: MouseEvent) -> io::Result<()> {
        let picker = self.sync_settings.as_ref().unwrap();
        if !picker.area.contains(Position::new(event.column, event.row)) {
            return Ok(());
        }
        let actions = self.local_folder_actions(picker);
        let picker = self.sync_settings.as_mut().unwrap();
        let menu = picker.local_menu.as_mut().unwrap();
        let index = menu.selected().unwrap_or(0);
        let next = match event.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                let index = menu.offset() + usize::from(event.row - picker.area.y);
                if let Some((action, _)) = actions.get(index) {
                    menu.select(Some(index));
                    return self.activate_local_folder_action(*action);
                }
                return Ok(());
            }
            MouseEventKind::ScrollUp => index.saturating_sub(3),
            MouseEventKind::ScrollDown => (index + 3).min(actions.len() - 1),
            _ => return Ok(()),
        };
        menu.select(Some(next));
        Ok(())
    }

    fn activate_local_folder_action(&mut self, action: LocalFolderAction) -> io::Result<()> {
        use LocalFolderAction::*;
        self.check_sync_settings_idle()?;
        let picker = self.sync_settings.as_ref().unwrap();
        picker.check_current(&self.sync)?;
        match action {
            OpenDirectory => self.edit_sync_setting(PromptKind::OpenLocalFolder, String::new()),
            ShowAll => {
                self.activate_folder_row(0)?;
                let picker = self.sync_settings.as_mut().unwrap();
                picker.local_menu = None;
                picker.message = Some("Showing notes from all local folders".into());
            }
            _ => {
                let (index, folder) = self.sync_local_bookmark()?;
                match action {
                    Activate => {
                        self.select_folder(index)?;
                        self.persist()?;
                        let picker = self.sync_settings.as_mut().unwrap();
                        picker.local_menu = None;
                        picker.message = Some(format!(
                            "Showing notes in {}",
                            self.settings.folder_name(&folder)
                        ));
                    }
                    Close => {
                        self.close_folder_bookmark(&folder)?;
                        let picker = self.sync_settings.as_mut().unwrap();
                        picker.local_menu = None;
                        picker.refresh_local_folders(
                            &self.sync,
                            &self.settings,
                            None,
                            Some(&folder),
                        )?;
                        picker.message = Some(self.status.clone());
                    }
                    Color => {
                        let color = self
                            .settings
                            .folder_colors
                            .get(&folder)
                            .cloned()
                            .unwrap_or_else(|| "preset-0".into());
                        self.edit_sync_setting(PromptKind::LocalFolderColor, color);
                    }
                    MoveUp | MoveDown => {
                        self.reorder_folder_bookmark(index, action == MoveUp)?;
                        let picker = self.sync_settings.as_mut().unwrap();
                        picker.refresh_local_folders(
                            &self.sync,
                            &self.settings,
                            Some(&folder),
                            None,
                        )?;
                        picker.message = Some("Sidebar folder order saved".into());
                        let picker = self.sync_settings.as_ref().unwrap();
                        let next = self
                            .local_folder_actions(picker)
                            .iter()
                            .position(|(item, _)| *item == action)
                            .unwrap_or(0);
                        self.sync_settings
                            .as_mut()
                            .unwrap()
                            .local_menu
                            .as_mut()
                            .unwrap()
                            .select(Some(next));
                    }
                    OpenDirectory | ShowAll => unreachable!(),
                }
            }
        }
        Ok(())
    }

    fn sync_local_bookmark(&self) -> io::Result<(usize, PathBuf)> {
        let index = self
            .sync_settings
            .as_ref()
            .unwrap()
            .local_bookmark(&self.settings)
            .ok_or_else(|| io::Error::other("Select an opened local folder"))?;
        Ok((index, self.settings.note_folders[index].clone()))
    }

    pub(super) fn open_local_folder_from_sync(&mut self, input: &str) -> io::Result<()> {
        self.check_sync_settings_idle()?;
        self.sync_settings
            .as_ref()
            .unwrap()
            .check_current(&self.sync)?;
        self.open_folder_bookmark(self.folder_arg(input)?)?;
        let picker = self.sync_settings.as_mut().unwrap();
        picker.local_menu = None;
        picker.refresh_local_folders(
            &self.sync,
            &self.settings,
            Some(&self.settings.notes_dir),
            None,
        )?;
        picker.message = Some("Local folder opened".into());
        Ok(())
    }

    pub(super) fn color_local_folder_from_sync(&mut self, color: &str) -> io::Result<()> {
        self.check_sync_settings_idle()?;
        self.sync_settings
            .as_ref()
            .unwrap()
            .check_current(&self.sync)?;
        let (_, folder) = self.sync_local_bookmark()?;
        self.color_folder_bookmark(folder.clone(), color)?;
        let picker = self.sync_settings.as_mut().unwrap();
        picker.refresh_local_folders(&self.sync, &self.settings, Some(&folder), None)?;
        picker.message = Some("Folder color saved".into());
        Ok(())
    }

    fn close_sync_settings(&mut self) {
        self.sync_settings = None;
        if self.discovery_job.take().is_some() {
            self.sync_status = "Authentication discovery cancelled".into();
            self.status.clone_from(&self.sync_status);
        } else {
            self.status = if self.sync_folder_deleting {
                "Sync settings closed. Confirmed deletion continues."
            } else {
                "Sync settings closed"
            }
            .into();
        }
    }

    pub(super) fn sync_settings_result(&mut self, result: io::Result<()>) -> io::Result<()> {
        if let Err(error) = result {
            if let Some(picker) = &mut self.sync_settings {
                self.status = error.to_string();
                picker.message = Some(self.status.clone());
            } else {
                return Err(error);
            }
        }
        Ok(())
    }

    pub(crate) fn activate_sync_setting(
        &mut self,
        setting: Setting,
        backwards: bool,
    ) -> io::Result<()> {
        match setting {
            Setting::Folders => {
                self.sync_settings.as_mut().unwrap().show_folders = true;
                return Ok(());
            }
            Setting::DeviceCode => {
                if self.device_prompt.is_some() {
                    self.device_details = true;
                    self.help_scroll = 0;
                    return Ok(());
                }
                return Err(io::Error::other("No device code to display"));
            }
            Setting::SignOut | Setting::Lock => {
                self.sync_settings.as_mut().unwrap().message = None;
                return self.end_sync_session(setting == Setting::SignOut);
            }
            Setting::CancelOperation => {
                if self.discovery_job.take().is_some() {
                    self.status = "Authentication discovery cancelled".into();
                } else if self.device_cancel.is_some() {
                    self.cancel_device_login();
                } else if let Some(cancel) = &self.sync_cancel {
                    cancel.cancel();
                    self.status = "Cancelling sync operation…".into();
                }
                self.sync_status.clone_from(&self.status);
                self.sync_settings.as_mut().unwrap().message = None;
                return Ok(());
            }
            _ => (),
        }
        self.check_sync_settings_idle()?;
        let picker = self.sync_settings.as_mut().unwrap();
        picker.message = None;
        match setting {
            Setting::Server => {
                let text = picker.draft.server.clone();
                self.edit_sync_setting(PromptKind::SyncServer, text);
            }
            Setting::DownloadDirectory => {
                let text = picker
                    .draft
                    .download_dir
                    .as_ref()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                self.edit_sync_setting(PromptKind::SyncDownloadDirectory, text);
            }
            Setting::AutoDownload => picker.draft.auto_download = !picker.draft.auto_download,
            Setting::Legacy(index) => {
                let id = picker.legacy[index].id.clone();
                let options: Vec<_> = std::iter::once(None)
                    .chain(picker.legacy_targets.keys().cloned().map(Some))
                    .collect();
                let current = options
                    .iter()
                    .position(|option| {
                        option.as_ref() == picker.draft.legacy_note_mappings.get(&id)
                    })
                    .unwrap_or(0);
                let next = if backwards {
                    current + options.len() - 1
                } else {
                    current + 1
                };
                if let Some(folder) = &options[next % options.len()] {
                    picker.draft.legacy_note_mappings.insert(id, folder.clone());
                } else {
                    picker.draft.legacy_note_mappings.remove(&id);
                }
            }
            Setting::Save => self.save_sync_settings()?,
            Setting::SignIn | Setting::Browser | Setting::Status | Setting::SyncNow => {
                picker.check_current(&self.sync)?;
                let Some(previous) = &picker.previous else {
                    return Err(io::Error::other("Save the sync configuration first"));
                };
                if picker.draft.server != previous.server {
                    return Err(io::Error::other("Save the edited server URL first"));
                }
                match setting {
                    Setting::SignIn => self.login_device()?,
                    Setting::Browser => self.sync_start(SyncCommand::Login)?,
                    Setting::Status => self.sync_start(SyncCommand::Status)?,
                    Setting::SyncNow => {
                        if !self.sync_unlocked {
                            return Err(io::Error::other(
                                "Sign in and unlock the vault before syncing",
                            ));
                        }
                        if picker.has_changes(previous) {
                            return Err(io::Error::other(
                                "Save the sync configuration before syncing",
                            ));
                        }
                        self.sync_now()?;
                    }
                    _ => unreachable!(),
                }
            }
            Setting::Unlock => self.start_prompt(PromptKind::Unlock),
            Setting::Create => self.start_prompt(PromptKind::CreateVault),
            Setting::Recover => self.start_prompt(PromptKind::RecoverVault),
            Setting::ChangePassphrase => self.start_prompt(PromptKind::ChangePassphrase),
            Setting::Folders
            | Setting::DeviceCode
            | Setting::CancelOperation
            | Setting::SignOut
            | Setting::Lock => unreachable!(),
        }
        Ok(())
    }

    fn edit_sync_setting(&mut self, kind: PromptKind, text: String) {
        self.start_prompt(kind);
        self.prompt.as_mut().unwrap().text = text;
    }

    pub(super) fn sync_directory(&self, text: &str) -> io::Result<PathBuf> {
        if text.trim().is_empty() {
            return Err(io::Error::other("Enter a directory path"));
        }
        let path = text
            .strip_prefix("~/")
            .map_or_else(|| PathBuf::from(text), |suffix| self.home.join(suffix));
        if path.is_absolute() {
            Ok(path)
        } else {
            Ok(std::env::current_dir()?.join(path))
        }
    }

    fn check_sync_settings_idle(&self) -> io::Result<()> {
        if self.sync_job.is_some() || self.discovery_job.is_some() || self.pending_auth.is_some() {
            return Err(io::Error::other("Wait for the current sync operation"));
        }
        Ok(())
    }

    fn save_sync_settings(&mut self) -> io::Result<()> {
        self.check_sync_settings_idle()?;
        let picker = self.sync_settings.as_ref().unwrap();
        picker.check_current(&self.sync)?;
        let previous = picker.previous.clone();
        let review_authentication = picker.review_authentication;
        let mut config = picker.configuration()?;
        if previous
            .as_ref()
            .is_some_and(|old| old.folder_mappings != config.folder_mappings)
        {
            if self.focus == Focus::Editor || self.neovim.is_some() {
                return Err(io::Error::other(
                    "Leave the editor and close embedded Neovim before changing folder mappings",
                ));
            }
            self.flush()?;
        }
        if !review_authentication
            && previous
                .as_ref()
                .is_some_and(|old| old.server == config.server)
        {
            return self.save_discovered(config, previous.as_ref());
        }
        config.discover_auth = true;
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(papertrail_sync::auth::config::prepare(config));
        });
        self.discovery_job = Some(DiscoveryJob {
            result: rx,
            previous,
        });
        self.status = "Discovering server authentication…".into();
        self.sync_status.clone_from(&self.status);
        self.sync_settings.as_mut().unwrap().message = None;
        Ok(())
    }

    fn sync_folder_operation(&mut self, id: &str, resync: bool) -> io::Result<()> {
        self.sync_settings
            .as_ref()
            .unwrap()
            .check_current(&self.sync)?;
        if self.sync_job.is_some() {
            return Err(io::Error::other("Wait for the current sync operation"));
        }
        if resync {
            self.flush()?;
            self.persist()?;
            self.sync.sync_as_new_folder(id)?;
            self.sync_settings
                .as_mut()
                .unwrap()
                .refresh(&self.sync, &self.settings, true)?;
            self.status =
                "Local files queued as a new folder. Sign in and unlock to upload them.".into();
        } else {
            if !self.sync_unlocked || !self.sync.signed_in() {
                return Err(io::Error::other(
                    "Sign in and unlock the vault before deleting from the server",
                ));
            }
            self.sync_start(SyncCommand::DeleteFolder {
                id: id.into(),
                settings: Box::new(self.settings.clone()),
            })?;
            self.sync_settings.as_mut().unwrap().busy = true;
        }
        self.sync_settings.as_mut().unwrap().message = Some(self.status.clone());
        Ok(())
    }
}
