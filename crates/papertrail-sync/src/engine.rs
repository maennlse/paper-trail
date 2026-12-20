// SPDX-License-Identifier: GPL-3.0-or-later
use crate::{error, Api, Config};
use fs2::FileExt;
use papertrail_core::{Settings, Store};
use papertrail_crypto::{
    digest, opaque_id, Account, Change, Changes, FolderCatalog, NoteData, Record, Revision, Secret,
    Vault, FOLDER_FORMAT,
};
use papertrail_storage::Repository;
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io,
    path::{Component, Path, PathBuf},
    time::UNIX_EPOCH,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncPhase {
    Connecting,
    CheckingServer,
    PreparingFolders,
    ScanningLocal,
    Uploading(usize),
    Fetching(usize),
    Applying(usize),
    Finishing,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SyncCounts {
    pub uploaded: usize,
    pub received: usize,
    pub conflicts: usize,
    pub deferred: usize,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Tracked {
    pub path: PathBuf,
    pub head: Option<String>,
    pub baseline: Option<NoteData>,
    pub deleted: bool,
    /// Physical basename last observed, which can differ from the synced name.
    #[serde(default)]
    pub local_filename: Option<String>,
    /// Last settings observation, not necessarily the downloaded metadata.
    #[serde(default)]
    pub observed_metadata: Option<NoteMetadata>,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct NoteMetadata {
    pub pinned: bool,
    pub language: Option<String>,
}
impl NoteMetadata {
    fn read(settings: &Settings, path: &Path) -> Self {
        Self {
            pinned: settings.pinned_notes.contains(&path.to_owned()),
            language: settings.note_language_overrides.get(path).cloned(),
        }
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct PendingConflict {
    pub operation: String,
    pub id: String,
    pub tracked: Tracked,
    pub revision: Revision,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Applying {
    pub revision: String,
    pub path: PathBuf,
    pub original: Option<String>,
    pub source: Option<PathBuf>,
    pub source_body: Option<String>,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct State {
    pub version: u32,
    pub account: Option<Account>,
    pub vault_id: String,
    pub generation: u64,
    pub cursor: u64,
    pub through: u64,
    #[serde(default)]
    pub highwater: u64,
    pub notes: BTreeMap<String, Tracked>,
    pub known: BTreeMap<String, String>,
    #[serde(default)]
    pub sequences: BTreeMap<String, u64>,
    pub outgoing: Vec<Revision>,
    pub incoming: Option<Changes>,
    #[serde(default)]
    pub applying: Option<Applying>,
    #[serde(default)]
    pub folders: BTreeMap<PathBuf, String>,
    #[serde(default)]
    pub deferred: Vec<Change>,
    #[serde(default)]
    pub relocations: BTreeSet<String>,
    #[serde(default)]
    pub catalog: Option<FolderCatalog>,
    #[serde(default)]
    pub catalog_head: Option<String>,
    #[serde(default)]
    pub catalog_draft: Option<FolderCatalog>,
    #[serde(default)]
    pub bindings: BTreeMap<String, crate::folders::Binding>,
    #[serde(default)]
    pub legacy_pending: Vec<crate::folders::LegacyNote>,
    #[serde(default)]
    pub folder_conflicts: BTreeSet<String>,
    #[serde(default)]
    pub remote_heads: BTreeMap<String, String>,
    #[serde(default)]
    pub remote_folders: BTreeMap<String, String>,
    #[serde(default)]
    pub bootstrap_pending: bool,
    #[serde(default)]
    pub conflict_copies: BTreeMap<String, String>,
    #[serde(default)]
    pub pending_conflict: Option<PendingConflict>,
}
// This local journal contains plaintext baselines to detect offline changes. It is
// private local state, never sent to the server or included in encrypted exports.
pub struct Engine {
    pub state: State,
    pub state_path: PathBuf,
    journal: RefCell<crate::journal::Journal>,
    _lock: fs::File,
    pub local: crate::local::LocalAccess,
    pub local_changed: bool,
    metadata: BTreeMap<PathBuf, NoteMetadata>,
}
pub trait Remote {
    fn check_cancelled(&self) -> io::Result<()> {
        Ok(())
    }
    fn changes(&self, cursor: u64, through: Option<u64>) -> io::Result<Changes>;
    fn upload(&self, revision: &Revision) -> io::Result<Option<u64>>;
    fn upload_checked(
        &self,
        revision: &Revision,
        _catalog_head: Option<&str>,
    ) -> io::Result<Option<u64>> {
        self.upload(revision)
    }
    fn erase_folder(&self, _request: &papertrail_crypto::Erasure) -> io::Result<()> {
        Err(error(
            "This server does not support permanent folder deletion",
        ))
    }
}
impl Remote for Api {
    fn changes(&self, c: u64, t: Option<u64>) -> io::Result<Changes> {
        self.changes(c, t)
    }
    fn upload(&self, r: &Revision) -> io::Result<Option<u64>> {
        self.upload(r)
    }
    fn upload_checked(&self, r: &Revision, head: Option<&str>) -> io::Result<Option<u64>> {
        self.upload_checked(r, head)
    }
    fn erase_folder(&self, request: &papertrail_crypto::Erasure) -> io::Result<()> {
        self.erase_folder(request)
    }
}
impl Engine {
    pub fn open(path: PathBuf) -> io::Result<Self> {
        let root = path
            .parent()
            .ok_or_else(|| error("Missing sync state directory"))?;
        fs::create_dir_all(root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
        }
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path.with_extension("lock"))?;
        lock.try_lock_exclusive()
            .map_err(|_| error("Another client is already syncing"))?;
        let (mut state, journal) = crate::journal::Journal::open(&path)?;
        // Preserve bootstrap mode for older empty journals.
        if state.cursor == 0
            && state.notes.is_empty()
            && state.applying.is_none()
            && state.incoming.is_none()
            && state.deferred.is_empty()
        {
            state.bootstrap_pending = true;
        }
        state.version = 4;
        Ok(Self {
            state,
            state_path: path,
            journal: RefCell::new(journal),
            _lock: lock,
            local: crate::local::LocalAccess::default(),
            local_changed: false,
            metadata: BTreeMap::new(),
        })
    }

    pub fn save(&self) -> io::Result<()> {
        self.journal
            .borrow_mut()
            .save(&self.state_path, &self.state)
    }

    pub fn bind(&mut self, a: &Account, v: &Vault) -> io::Result<()> {
        if self.state.account.as_ref().is_some_and(|old| old != a)
            || (!self.state.vault_id.is_empty() && self.state.vault_id != v.id)
        {
            return Err(error("This local sync journal belongs to another account/vault. Use a separate local profile and note directory"));
        }
        if v.generation < self.state.generation {
            return Err(error("Server vault envelope moved backward"));
        }
        self.state.account = Some(a.clone());
        self.state.vault_id = v.id.clone();
        self.state.generation = v.generation;
        self.save()
    }
    pub fn run(
        &mut self,
        remote: &impl Remote,
        config: &Config,
        key: &Secret,
        settings: &Settings,
        protected: &[PathBuf],
    ) -> io::Result<String> {
        let counts = self.run_with_progress(remote, config, key, settings, protected, |_| {})?;
        Ok(self.sync_message(&counts))
    }

    pub(crate) fn sync_message(&self, counts: &SyncCounts) -> String {
        format!(
            "Synced through {} · {} conflict copies · {} updates deferred (editor or folder selection)",
            self.state.cursor, counts.conflicts, counts.deferred
        )
    }

    pub(crate) fn run_with_progress(
        &mut self,
        remote: &impl Remote,
        config: &Config,
        key: &Secret,
        settings: &Settings,
        protected: &[PathBuf],
        report: impl Fn(SyncPhase),
    ) -> io::Result<SyncCounts> {
        report(SyncPhase::CheckingServer);
        self.metadata = settings
            .pinned_notes
            .iter()
            .chain(settings.note_language_overrides.keys())
            .map(|path| (path.clone(), NoteMetadata::read(settings, path)))
            .collect();
        remote.check_cancelled()?;
        // Engine owns the cross-process journal lock throughout this operation.
        // Check the remembered high-water mark before making any remote writes.
        let live = remote.changes(self.state.cursor, None)?;
        self.validate_page(&live, None)?;
        if live.through < self.state.highwater {
            return Err(error(
                "Server moved below a previously observed live checkpoint",
            ));
        }
        self.state.highwater = self.state.highwater.max(live.through);
        self.save()?;
        let mut initial = self.state.incoming.clone().unwrap_or_else(|| live.clone());
        self.validate_page(&initial, None)?;
        let deleted_before = self
            .state
            .catalog
            .as_ref()
            .map(|c| c.deleted_folders.clone())
            .unwrap_or_default();
        report(SyncPhase::PreparingFolders);
        self.prepare_folders(remote, config, key, settings, &live)?;
        if self
            .state
            .catalog
            .as_ref()
            .is_some_and(|c| c.deleted_folders != deleted_before)
        {
            // A cached page may still contain the payloads that were erased.
            self.state.incoming = None;
            initial = remote.changes(self.state.cursor, None)?;
            self.save()?;
        }
        if self.state.incoming.is_some()
            && (initial.through < self.state.through || !deleted_before.is_empty())
        {
            let latest = remote.changes(self.state.cursor, None)?;
            for (old, new) in initial.changes.iter().zip(&latest.changes) {
                if old.sequence != new.sequence
                    || (old.revision != new.revision
                        && !self.confirms_erasure(&old.revision, &new.revision, key))
                {
                    return Err(error(
                        "Server altered journaled history during folder migration",
                    ));
                }
            }
            initial = latest;
            self.state.incoming = Some(initial.clone());
            self.save()?;
        }
        let access = self.local.clone();
        remote.check_cancelled()?;
        report(SyncPhase::ScanningLocal);
        {
            let activity = access
                .lock()
                .map_err(|_| error("Local note access unavailable"))?;
            self.relocate_pending()?;
            self.check_config(config)?;
            self.recover_conflict(config)?;
            let protected: Vec<_> = protected
                .iter()
                .chain(&activity.protected)
                .cloned()
                .collect();
            self.scan(config, key, settings, &protected)?;
        }
        // Upload from the durable outbox before pulling. Retries use byte-identical
        // revisions and server-side idempotency, even if the first response was lost.
        let mut counts = SyncCounts::default();
        report(SyncPhase::Uploading(0));
        while let Some(index) = self
            .state
            .outgoing
            .iter()
            .position(|r| self.note_enabled(&r.note_id, config))
        {
            let r = self.state.outgoing[index].clone();
            remote.check_cancelled()?;
            self.check_config(config)?;
            // Finish a previously journaled page before acknowledging newer writes,
            // otherwise its stable boundary could fall below our upload checkpoint.
            if self.state.incoming.is_some() {
                break;
            }
            if let Some(sequence) = remote.upload_checked(&r, self.state.catalog_head.as_deref())? {
                self.state.through = self.state.through.max(sequence);
                self.remember(&r, sequence)?;
                let newer_remote = self
                    .state
                    .remote_heads
                    .get(&r.note_id)
                    .and_then(|id| self.state.sequences.get(id))
                    .is_some_and(|old| *old > sequence);
                if !newer_remote {
                    self.state.remote_heads.remove(&r.note_id);
                    self.state.remote_folders.remove(&r.note_id);
                }
                let newer_local = self
                    .state
                    .notes
                    .get(&r.note_id)
                    .and_then(|t| t.head.as_ref())
                    .and_then(|id| self.state.sequences.get(id))
                    .is_some_and(|old| *old > sequence);
                if !newer_local {
                    self.state.notes.get_mut(&r.note_id).unwrap().head = Some(r.id.clone());
                }
                self.state.outgoing.remove(index);
                self.save()?;
                counts.uploaded += 1;
                if counts.uploaded.is_multiple_of(32) {
                    report(SyncPhase::Uploading(counts.uploaded));
                }
            } else {
                if r.parent.is_none() {
                    return Err(error(
                        "Server rejected a new note identity; sync stopped without creating more conflict copies",
                    ));
                }
                // Preserve the encrypted pending payload under a new identity. The
                // original note then takes the server version on the pull below.
                if let Some(mut data) = r.open(key, self.account()?).map_err(error)? {
                    self.bind_note_data(&r.note_id, &mut data)?;
                    let _activity = access
                        .lock()
                        .map_err(|_| error("Local note access unavailable"))?;
                    self.relocate_pending()?;
                    self.preserve_conflict(&r.id, "upload", &data, config, key)?;
                }
                self.state.outgoing.remove(index);
                counts.conflicts += 1;
                self.save()?;
            }
        }
        // The preflight page already proves an idle replica is caught up.
        // Fetch a new snapshot when a catalog or note upload moved the boundary.
        let caught_up = !self.state.bootstrap_pending
            && initial.changes.is_empty()
            && initial.through == self.state.through;
        report(SyncPhase::Fetching(0));
        let mut first = Some(if self.state.incoming.is_some() || caught_up {
            initial
        } else {
            remote.changes(self.state.cursor, None)?
        });
        let mut boundary = None;
        remote.check_cancelled()?;
        if !self.state.deferred.is_empty() {
            report(SyncPhase::Applying(0));
        }
        self.apply_deferred(config, key, protected)?;
        loop {
            remote.check_cancelled()?;
            let page = match first.take() {
                Some(p) => p,
                None => {
                    report(SyncPhase::Fetching(counts.received));
                    remote.changes(self.state.cursor, boundary)?
                }
            };
            self.validate_page(&page, boundary)?;
            if page.changes.is_empty()
                && self.state.incoming.is_none()
                && page.next == self.state.through
            {
                break;
            }
            counts.received += page.changes.len();
            report(SyncPhase::Applying(counts.received));
            boundary = Some(page.through);
            self.state.through = self.state.through.max(page.through);
            self.state.incoming = Some(page.clone());
            self.save()?;
            for change in &page.changes {
                if !self.apply_local(change, config, key, protected)? {
                    if let Some(old) = self.state.deferred.iter().find(|old| {
                        old.sequence == change.sequence || old.revision.id == change.revision.id
                    }) {
                        if old.sequence != change.sequence || old.revision != change.revision {
                            return Err(error("Server altered a deferred revision"));
                        }
                    } else {
                        self.state.deferred.push(change.clone());
                    }
                }
            }
            self.state.cursor = page.next;
            self.state.incoming = None;
            self.save()?;
            if page.next == page.through {
                break;
            }
        }
        if self.state.bootstrap_pending {
            // A fresh replica must finish the history snapshot before publishing
            // files; otherwise a network interruption could resurrect a creation
            // whose tombstone is on the next page.
            self.state.bootstrap_pending = false;
            self.save()?;
            self.apply_deferred(config, key, protected)?;
        }
        counts.deferred = self.state.deferred.len();
        Ok(counts)
    }
    fn confirms_erasure(&self, original: &Revision, replacement: &Revision, key: &Secret) -> bool {
        if original.id != replacement.id
            || original.note_id != replacement.note_id
            || original.vault_id != replacement.vault_id
            || original.parent != replacement.parent
        {
            return false;
        }
        let Some(account) = &self.state.account else {
            return false;
        };
        matches!(replacement.open_record(key, account),
            Ok(Record::Erased { original_digest, folder_id })
                if serde_json::to_vec(original).is_ok_and(|bytes| digest(&bytes) == original_digest)
                    && self.state.catalog.as_ref().is_some_and(|c| c.deleted_folders.contains(&folder_id)))
    }
    pub(crate) fn relocate_pending(&mut self) -> io::Result<()> {
        let root = self.state_path.parent().unwrap().to_owned();
        crate::local::relocations(&root, |entries| {
            if entries.is_empty() {
                return Ok(());
            }
            for entry in entries.iter() {
                if self.state.relocations.insert(entry.id.clone()) {
                    for binding in self.state.bindings.values_mut() {
                        if let Ok(suffix) = binding.path.strip_prefix(&entry.old) {
                            binding.path = if suffix.as_os_str().is_empty() {
                                entry.new.clone()
                            } else {
                                entry.new.join(suffix)
                            };
                        }
                    }
                    for tracked in self.state.notes.values_mut() {
                        if let Ok(suffix) = tracked.path.strip_prefix(&entry.old) {
                            tracked.path = if suffix.as_os_str().is_empty() {
                                entry.new.clone()
                            } else {
                                entry.new.join(suffix)
                            };
                        }
                    }
                    if let Some(pending) = &mut self.state.pending_conflict {
                        if let Ok(suffix) = pending.tracked.path.strip_prefix(&entry.old) {
                            pending.tracked.path = entry.new.join(suffix);
                        }
                    }
                }
            }
            self.save()?;
            entries.clear();
            Ok(())
        })
    }
    fn apply_local(
        &mut self,
        change: &Change,
        c: &Config,
        key: &Secret,
        protected: &[PathBuf],
    ) -> io::Result<bool> {
        let access = self.local.clone();
        let activity = access
            .lock()
            .map_err(|_| error("Local note access unavailable"))?;
        self.relocate_pending()?;
        self.check_config(c)?;
        let protected: Vec<_> = protected
            .iter()
            .chain(&activity.protected)
            .cloned()
            .collect();
        self.apply(&change.revision, change.sequence, c, key, &protected)
    }
    fn apply_deferred(
        &mut self,
        c: &Config,
        key: &Secret,
        protected: &[PathBuf],
    ) -> io::Result<()> {
        let pending = self.state.deferred.clone();
        for change in pending {
            if self.apply_local(&change, c, key, protected)? {
                self.state
                    .deferred
                    .retain(|old| old.revision.id != change.revision.id);
                self.save()?;
            }
        }
        Ok(())
    }
    pub(crate) fn account(&self) -> io::Result<&Account> {
        self.state
            .account
            .as_ref()
            .ok_or_else(|| error("Sync account not bound"))
    }
    pub(crate) fn remember(&mut self, r: &Revision, sequence: u64) -> io::Result<()> {
        let hash = digest(&serde_json::to_vec(r).map_err(error)?);
        if self.state.known.get(&r.id).is_some_and(|h| h != &hash) {
            return Err(error("Server altered a previously observed revision"));
        }
        if self
            .state
            .sequences
            .get(&r.id)
            .is_some_and(|s| *s != sequence)
        {
            return Err(error("Server replayed a revision at a different sequence"));
        }
        if self
            .state
            .sequences
            .iter()
            .any(|(id, s)| *s == sequence && id != &r.id)
        {
            return Err(error(
                "Server reused an observed sequence for another revision",
            ));
        }
        self.state.sequences.insert(r.id.clone(), sequence);
        self.state.known.insert(r.id.clone(), hash);
        Ok(())
    }
    fn validate_page(&self, p: &Changes, boundary: Option<u64>) -> io::Result<()> {
        if p.through < self.state.through
            || p.next < self.state.cursor
            || p.next > p.through
            || boundary.is_some_and(|t| t != p.through)
        {
            return Err(error(
                "Server history/checkpoint moved backward or changed during pagination",
            ));
        }
        let mut expected = self.state.cursor;
        for c in &p.changes {
            expected += 1;
            if c.sequence != expected {
                return Err(error("Server omitted or reordered a change"));
            }
        }
        if expected != p.next || (p.changes.is_empty() && p.next != p.through) {
            return Err(error("Invalid change cursor"));
        }
        Ok(())
    }
    fn scan(
        &mut self,
        c: &Config,
        key: &Secret,
        settings: &Settings,
        protected: &[PathBuf],
    ) -> io::Result<()> {
        if self.state.incoming.is_some() || self.state.applying.is_some() {
            return Ok(());
        }
        let mut present = BTreeSet::new();
        let mut note_ids = BTreeMap::new();
        for (id, note) in &self.state.notes {
            note_ids
                .entry(note.path.clone())
                .or_insert_with(|| id.clone());
        }
        let folders: Vec<_> = self
            .state
            .bindings
            .iter()
            .filter(|(id, _)| self.folder_enabled(id, c))
            .map(|(id, b)| (id.clone(), b.path.clone()))
            .collect();
        for (folder_id, folder) in &folders {
            for entry in fs::read_dir(folder)? {
                let entry = entry?;
                // Sync only regular files, not symlinks to data outside the selection.
                if !entry.file_type()?.is_file() {
                    continue;
                }
                let path = entry.path();
                if papertrail_storage::is_note_staging_file(&path) {
                    continue;
                }
                present.insert(path.clone());
                let id = note_ids
                    .entry(path.clone())
                    .or_insert_with(opaque_id)
                    .clone();
                if self.state.outgoing.iter().any(|r| r.note_id == id) {
                    continue;
                }
                let note = Repository.load(&path)?;
                let previous = self.state.notes.get(&id);
                let physical_filename =
                    basename(&path).ok_or_else(|| error("Sync requires UTF-8 filenames"))?;
                let metadata = NoteMetadata::read(settings, &path);
                let observed_metadata = previous.and_then(|t| t.observed_metadata.as_ref());
                let baseline = previous.and_then(|t| t.baseline.as_ref());
                let data = NoteData {
                    version: FOLDER_FORMAT,
                    filename: previous
                        .filter(|t| t.local_filename.as_ref() == Some(&physical_filename))
                        .and(baseline)
                        .map(|old| old.filename.clone())
                        .unwrap_or_else(|| physical_filename.clone()),
                    folder: self
                        .state
                        .catalog
                        .as_ref()
                        .and_then(|cat| cat.folders.get(folder_id))
                        .map(|data| data.name.clone())
                        .ok_or_else(|| error("Folder catalog missing a selected folder"))?,
                    folder_id: Some(folder_id.clone()),
                    body: note.body.unwrap_or_default(),
                    modified_ms: note
                        .modified
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_millis()
                        .min(i64::MAX as u128) as i64,
                    pinned: baseline
                        .filter(|_| {
                            observed_metadata.is_some_and(|old| old.pinned == metadata.pinned)
                        })
                        .map_or(metadata.pinned, |old| old.pinned),
                    language: if observed_metadata
                        .is_some_and(|old| old.language == metadata.language)
                    {
                        baseline.and_then(|old| old.language.clone())
                    } else {
                        metadata.language.clone()
                    },
                };
                if self
                    .state
                    .deferred
                    .iter()
                    .any(|change| change.revision.note_id == id)
                {
                    continue;
                }
                // mtime alone is not a change; downloads may acquire local timestamps.
                let unchanged = previous
                    .and_then(|t| t.baseline.as_ref())
                    .is_some_and(|old| equal_note(old, &data));
                if unchanged {
                    let tracked = self.state.notes.get_mut(&id).unwrap();
                    tracked.local_filename = Some(physical_filename);
                    tracked.observed_metadata = Some(metadata);
                    continue;
                }
                let parent = previous.and_then(|t| t.head.clone());
                let r = Revision::seal(
                    key,
                    self.account()?,
                    &self.state.vault_id,
                    &id,
                    parent,
                    Some(&data),
                )
                .map_err(error)?;
                self.state.notes.insert(
                    id,
                    Tracked {
                        path,
                        head: r.parent.clone(),
                        baseline: Some(data),
                        deleted: false,
                        local_filename: Some(physical_filename),
                        observed_metadata: Some(metadata),
                    },
                );
                self.state.outgoing.push(r);
            }
        }
        let missing: Vec<_> = self
            .state
            .notes
            .iter()
            .filter(|(id, t)| {
                !t.deleted
                    && !present.contains(&t.path)
                    && !protected.contains(&t.path)
                    && self.note_enabled(id, c)
                    && !self.state.outgoing.iter().any(|r| r.note_id == **id)
            })
            .map(|(id, t)| (id.clone(), t.head.clone()))
            .collect();
        for (id, parent) in missing {
            let r = Revision::seal(
                key,
                self.account()?,
                &self.state.vault_id,
                &id,
                parent,
                None,
            )
            .map_err(error)?;
            self.state.notes.get_mut(&id).unwrap().deleted = true;
            self.state.outgoing.push(r);
        }
        self.save()
    }
    pub(crate) fn destination(
        &self,
        _c: &Config,
        data: &NoteData,
        id: &str,
    ) -> io::Result<PathBuf> {
        if !safe_name(&data.filename) {
            return Err(error("Unsafe encrypted filename"));
        }
        let folder = &self
            .state
            .bindings
            .get(
                data.folder_id
                    .as_ref()
                    .ok_or_else(|| error("Note has no stable folder ID"))?,
            )
            .ok_or_else(|| error("Map this remote folder before downloading notes"))?
            .path;
        let path = folder.join(&data.filename);
        if self.state.notes.get(id).is_some_and(|t| t.path == path) {
            return Ok(path);
        }
        if !path.exists() && !self.state.notes.values().any(|n| n.path == path) {
            return Ok(path);
        }
        let mut suffix = String::new();
        for ch in data.filename.chars() {
            if suffix.len() + ch.len_utf8() > 200 {
                break;
            }
            suffix.push(ch);
        }
        for index in 0..10000 {
            let name = if index == 0 {
                format!("{id}-{suffix}")
            } else {
                format!("{id}-{index}-{suffix}")
            };
            let path = folder.join(name);
            if !path.exists() && !self.state.notes.values().any(|n| n.path == path) {
                return Ok(path);
            }
        }
        Err(error(
            "Too many note filename collisions; no files overwritten",
        ))
    }
    pub(crate) fn write_new(&self, path: &Path, text: &str) -> io::Result<()> {
        papertrail_storage::atomic_create(path, text.as_bytes())
    }
    fn preserve_conflict(
        &mut self,
        source: &str,
        reason: &str,
        data: &NoteData,
        c: &Config,
        key: &Secret,
    ) -> io::Result<()> {
        // Include content so a genuinely new racing edit is preserved separately,
        // while retries of the same operation reuse its original random identity.
        let operation = format!(
            "{source}:{reason}:{}",
            digest(&serde_json::to_vec(data).map_err(error)?)
        );
        self.recover_conflict(c)?;
        if self.state.conflict_copies.contains_key(&operation) {
            return Ok(());
        }
        if self.state.pending_conflict.is_some() {
            return Err(error(
                "Re-enable the pending conflict's folder before creating another conflict copy",
            ));
        }
        let id = opaque_id();
        let mut data = data.clone();
        data.filename = conflict_name(&data.filename, &id);
        let path = self.destination(c, &data, &id)?;
        let revision = Revision::seal(
            key,
            self.account()?,
            &self.state.vault_id,
            &id,
            None,
            Some(&data),
        )
        .map_err(error)?;
        self.state.pending_conflict = Some(PendingConflict {
            operation,
            id,
            tracked: Tracked {
                local_filename: basename(&path),
                observed_metadata: Some(self.metadata.get(&path).cloned().unwrap_or_default()),
                path,
                head: None,
                baseline: Some(data),
                deleted: false,
            },
            revision,
        });
        // Persist identity, payload and destination BEFORE any filesystem effect.
        self.save()?;
        self.recover_conflict(c)
    }
    fn recover_conflict(&mut self, c: &Config) -> io::Result<()> {
        let Some(pending) = self.state.pending_conflict.clone() else {
            return Ok(());
        };
        let data = pending.tracked.baseline.as_ref().unwrap();
        let folder = data
            .folder_id
            .as_ref()
            .ok_or_else(|| error("Conflict recovery is missing its folder identity"))?;
        if !self.folder_enabled(folder, c) {
            // Pausing one collection must not block unrelated uploads.
            return Ok(());
        }
        if !self
            .state
            .bindings
            .get(folder)
            .is_some_and(|binding| pending.tracked.path.parent() == Some(binding.path.as_path()))
        {
            return Err(error(
                "Restore the conflict's folder mapping to finish sync recovery",
            ));
        }
        let path = &pending.tracked.path;
        if path.exists() {
            if !fs::symlink_metadata(path)?.file_type().is_file()
                || fs::read(path)? != data.body.as_bytes()
            {
                return Err(error(
                    "Conflict recovery found a changed file; no files overwritten",
                ));
            }
        } else {
            self.write_new(path, &data.body)?;
        }
        self.state.notes.insert(pending.id.clone(), pending.tracked);
        self.state.outgoing.push(pending.revision);
        self.state
            .conflict_copies
            .insert(pending.operation, pending.id);
        self.state.pending_conflict = None;
        self.local_changed = true;
        self.save()
    }
    fn apply(
        &mut self,
        r: &Revision,
        sequence: u64,
        c: &Config,
        key: &Secret,
        protected: &[PathBuf],
    ) -> io::Result<bool> {
        if r.vault_id != self.state.vault_id {
            return Err(error("Revision belongs to another vault"));
        }
        let record = r.open_record(key, self.account()?).map_err(error)?;
        if let Record::Erased {
            original_digest,
            folder_id,
        } = &record
        {
            if !self
                .state
                .catalog
                .as_ref()
                .is_some_and(|c| c.deleted_folders.contains(folder_id))
            {
                return Err(error(
                    "Erased payload has no authenticated deleted-folder marker",
                ));
            }
            if self
                .state
                .known
                .get(&r.id)
                .is_some_and(|hash| hash != original_digest)
                || self
                    .state
                    .sequences
                    .get(&r.id)
                    .is_some_and(|old| *old != sequence)
                || self
                    .state
                    .sequences
                    .iter()
                    .any(|(id, old)| *old == sequence && id != &r.id)
            {
                return Err(error("Erasure does not match previously observed history"));
            }
            self.state
                .known
                .insert(r.id.clone(), original_digest.clone());
            self.state.sequences.insert(r.id.clone(), sequence);
            self.state
                .remote_heads
                .insert(r.note_id.clone(), r.id.clone());
            // The incoming page or deferred queue is already durable. This
            // branch has no filesystem side effects, so its metadata can be
            // committed with the next checkpoint or replayed after a restart.
            return Ok(true);
        }
        let hash = digest(&serde_json::to_vec(r).map_err(error)?);
        let replay_pending = self.state.remote_heads.get(&r.note_id) == Some(&r.id)
            && self
                .state
                .deferred
                .iter()
                .any(|change| change.revision.id == r.id);
        if let Some(known) = self.state.known.get(&r.id) {
            if known != &hash {
                return Err(error("Server replayed altered known revision"));
            }
            if self.state.sequences.get(&r.id) != Some(&sequence) {
                return Err(error("Server replayed old ciphertext at a new sequence"));
            }
            if !replay_pending {
                return Ok(true);
            }
        }
        let data = match record {
            Record::FolderCatalog(catalog) => {
                if r.parent != self.state.catalog_head {
                    return Err(error("Unexpected folder catalog parent"));
                }
                if self.state.catalog.as_ref().is_some_and(|old| {
                    !old.deleted_folders.is_subset(&catalog.deleted_folders)
                        || old
                            .folders
                            .keys()
                            .any(|id| !catalog.folders.contains_key(id))
                        || old
                            .legacy_notes
                            .iter()
                            .any(|(id, folder)| catalog.legacy_notes.get(id) != Some(folder))
                }) {
                    return Err(error(
                        "Folder catalog removed an identity or rewrote confirmed legacy membership",
                    ));
                }
                self.state.catalog = Some(catalog);
                self.state.catalog_head = Some(r.id.clone());
                self.remember(r, sequence)?;
                self.save()?;
                return Ok(true);
            }
            Record::Note(mut data) => {
                self.bind_note_data(&r.note_id, &mut data)?;
                Some(data)
            }
            Record::DeletedNote => None,
            Record::Erased { .. } => unreachable!(),
        };
        let tracked = self.state.notes.get(&r.note_id).cloned();
        let folder_id = data
            .as_ref()
            .and_then(|n| n.folder_id.clone())
            .or_else(|| self.state.remote_folders.get(&r.note_id).cloned())
            .or_else(|| {
                tracked
                    .as_ref()
                    .and_then(|t| t.baseline.as_ref())
                    .and_then(|n| n.folder_id.clone())
            });
        if !replay_pending {
            let expected = self
                .state
                .remote_heads
                .get(&r.note_id)
                .cloned()
                .or_else(|| tracked.as_ref().and_then(|t| t.head.clone()));
            if r.parent != expected {
                return Err(error("Server supplied a non-descendant note revision"));
            }
        }
        if folder_id.as_ref().is_some_and(|id| {
            self.state
                .catalog
                .as_ref()
                .is_some_and(|catalog| catalog.deleted_folders.contains(id))
        }) {
            self.remember(r, sequence)?;
            self.state
                .remote_heads
                .insert(r.note_id.clone(), r.id.clone());
            self.state
                .remote_folders
                .insert(r.note_id.clone(), folder_id.unwrap());
            self.save()?;
            return Ok(true);
        }
        if self.state.bootstrap_pending
            || folder_id
                .as_ref()
                .is_some_and(|id| !self.folder_enabled(id, c))
            || tracked
                .as_ref()
                .is_some_and(|t| protected.contains(&t.path))
        {
            // Validate each link now, but retain only the latest encrypted snapshot
            // for application. A move into a selected folder can then proceed even
            // if the note's older history belonged to an unselected collection.
            self.state
                .deferred
                .retain(|old| old.revision.note_id != r.note_id || old.sequence > sequence);
            if !self
                .state
                .deferred
                .iter()
                .any(|old| old.revision.id == r.id)
            {
                self.state.deferred.push(Change {
                    sequence,
                    revision: r.clone(),
                });
            }
            self.state
                .remote_heads
                .insert(r.note_id.clone(), r.id.clone());
            if let Some(id) = &folder_id {
                self.state
                    .remote_folders
                    .insert(r.note_id.clone(), id.clone());
            }
            self.remember(r, sequence)?;
            self.save()?;
            return Ok(false);
        }
        let mut original = None;
        if let Some(t) = &tracked {
            // A local deletion can happen while an upload/fetch is in flight.
            // Keep that intent at the original ID, and preserve the remote edit
            // as a conflict copy instead of recreating the just-deleted file.
            if !t.deleted
                && t.baseline.is_some()
                && !t.path.exists()
                && self.state.applying.is_none()
                && self.note_enabled(&r.note_id, c)
            {
                if let Some(data) = &data {
                    self.preserve_conflict(&r.id, "delete", data, c, key)?;
                    let deletion = Revision::seal(
                        key,
                        self.account()?,
                        &self.state.vault_id,
                        &r.note_id,
                        Some(r.id.clone()),
                        None,
                    )
                    .map_err(error)?;
                    let tracked = self.state.notes.get_mut(&r.note_id).unwrap();
                    tracked.head = Some(r.id.clone());
                    tracked.deleted = true;
                    tracked.baseline = Some(data.clone());
                    self.state.outgoing.push(deletion);
                    self.finish_note_revision(r, sequence, folder_id.as_deref())?;
                    self.local_changed = true;
                    self.save()?;
                    return Ok(true);
                }
            }
            if t.path.exists() {
                let current = Repository.load(&t.path)?;
                // A filesystem edit racing a network fetch must never be overwritten.
                let already_applied = self.state.applying.as_ref().is_some_and(|pending| {
                    pending.revision == r.id
                        && data
                            .as_ref()
                            .is_some_and(|d| current.body.as_deref() == Some(&d.body))
                });
                if !already_applied
                    && self.note_enabled(&r.note_id, c)
                    && t.baseline
                        .as_ref()
                        .is_some_and(|b| current.body.as_deref() != Some(&b.body))
                {
                    let mut copy = t
                        .baseline
                        .clone()
                        .ok_or_else(|| error("Missing local comparison baseline"))?;
                    copy.body = current.body.clone().unwrap_or_default();
                    self.preserve_conflict(&r.id, "edit", &copy, c, key)?;
                    self.state
                        .notes
                        .get_mut(&r.note_id)
                        .unwrap()
                        .baseline
                        .as_mut()
                        .unwrap()
                        .body = current.body.clone().unwrap_or_default();
                    self.save()?;
                }
                original = Some(current);
            }
        }
        match data {
            Some(data) => {
                if !safe_name(&data.filename) {
                    return Err(error("Unsafe encrypted filename"));
                }
                let path = match self.state.applying.as_ref().filter(|a| a.revision == r.id) {
                    Some(a) => a.path.clone(),
                    None => match &tracked {
                        Some(t)
                            if t.baseline.as_ref().is_some_and(|old| {
                                old.filename != data.filename || old.folder_id != data.folder_id
                            }) =>
                        {
                            self.destination(c, &data, &r.note_id)?
                        }
                        Some(t) => t.path.clone(),
                        None => self.destination(c, &data, &r.note_id)?,
                    },
                };
                if self.state.applying.is_none() {
                    let source = tracked
                        .as_ref()
                        .filter(|t| {
                            t.path != path
                                && t.baseline
                                    .as_ref()
                                    .and_then(|n| n.folder_id.as_deref())
                                    .is_none_or(|id| self.folder_enabled(id, c))
                        })
                        .map(|t| t.path.clone());
                    self.state.applying = Some(Applying {
                        revision: r.id.clone(),
                        path: path.clone(),
                        original: if tracked.as_ref().is_some_and(|t| t.path == path) {
                            original.as_ref().and_then(|n| n.body.clone())
                        } else {
                            None
                        },
                        source,
                        source_body: original.as_ref().and_then(|n| n.body.clone()),
                    });
                    self.save()?;
                }
                if path.exists() {
                    let current = Repository.load(&path)?;
                    if current.body.as_deref() != Some(&data.body) {
                        let pending = self.state.applying.as_ref().unwrap();
                        if current.body != pending.original {
                            return Err(error(
                                "Note changed during download recovery; refusing to overwrite it",
                            ));
                        }
                        Repository.save_if_unchanged(&path, &data.body, &current)?;
                    }
                } else {
                    self.write_new(&path, &data.body)?;
                }
                let modified = UNIX_EPOCH
                    .checked_add(std::time::Duration::from_millis(
                        u64::try_from(data.modified_ms)
                            .map_err(|_| error("Invalid encrypted modification time"))?,
                    ))
                    .ok_or_else(|| error("Invalid encrypted modification time"))?;
                let file = OpenOptions::new().write(true).open(&path)?;
                file.set_times(fs::FileTimes::new().set_modified(modified))?;
                file.sync_all()?;
                if let Some(pending) = &self.state.applying {
                    if let Some(source) = pending.source.as_ref().filter(|p| p.exists()) {
                        let original = Repository.load(source)?;
                        if original.body != pending.source_body {
                            return Err(error(
                                "Source note changed during remote rename; both files preserved",
                            ));
                        }
                        Repository.delete_if_unchanged(source, &original)?;
                    }
                }
                self.state.notes.insert(
                    r.note_id.clone(),
                    Tracked {
                        local_filename: basename(&path),
                        observed_metadata: Some(
                            self.metadata.get(&path).cloned().unwrap_or_default(),
                        ),
                        path,
                        head: Some(r.id.clone()),
                        baseline: Some(data),
                        deleted: false,
                    },
                );
            }
            None => {
                if let Some(mut t) = tracked {
                    if let Some(original) = original {
                        Repository.delete_if_unchanged(&t.path, &original)?;
                    }
                    t.deleted = true;
                    t.head = Some(r.id.clone());
                    self.state.notes.insert(r.note_id.clone(), t);
                }
            }
        }
        self.state.applying = None;
        self.finish_note_revision(r, sequence, folder_id.as_deref())?;
        self.local_changed = true;
        self.save()?;
        Ok(true)
    }
    fn finish_note_revision(
        &mut self,
        r: &Revision,
        sequence: u64,
        folder: Option<&str>,
    ) -> io::Result<()> {
        self.state
            .remote_heads
            .insert(r.note_id.clone(), r.id.clone());
        if let Some(folder) = folder {
            self.state
                .remote_folders
                .insert(r.note_id.clone(), folder.into());
        }
        self.state
            .deferred
            .retain(|old| old.revision.note_id != r.note_id || old.sequence > sequence);
        self.remember(r, sequence)
    }
}
fn equal_note(a: &NoteData, b: &NoteData) -> bool {
    a.body == b.body
        && a.filename == b.filename
        && a.folder_id == b.folder_id
        && a.pinned == b.pinned
        && a.language == b.language
}
fn basename(path: &Path) -> Option<String> {
    path.file_name()?.to_str().map(str::to_owned)
}
fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() < 240
        && !name.contains(['\\', '\0'])
        && Path::new(name).components().count() == 1
        && matches!(
            Path::new(name).components().next(),
            Some(Component::Normal(_))
        )
}
fn conflict_name(name: &str, id: &str) -> String {
    let stem: String = Path::new(name)
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .take(40)
        .collect();
    format!("{stem} (conflict {}).txt", &id[..8])
}

#[cfg(test)]
mod regression_tests;
#[cfg(test)]
mod tests;
