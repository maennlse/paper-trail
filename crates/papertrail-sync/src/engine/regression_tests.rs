use super::tests::{setup, Memory};
use super::*;

fn account() -> Account {
    Account {
        iss: "https://issuer.example".into(),
        sub: "alice".into(),
    }
}

#[test]
fn colliding_filenames_converge_without_renames_and_real_renames_still_sync() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut one, c1, s1) = setup(temp.path(), "one", &a, &vault);
    let (mut two, c2, s2) = setup(temp.path(), "two", &a, &vault);
    fs::write(c1.folders[0].join("same.txt"), "one").unwrap();
    fs::write(c2.folders[0].join("same.txt"), "two").unwrap();
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    let checkpoint = remote.revisions.borrow().len();
    let journal = two.state_path.clone();
    drop(two);
    let mut two = Engine::open(journal).unwrap();
    for _ in 0..5 {
        one.run(&remote, &c1, &key, &s1, &[]).unwrap();
        two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    }
    assert_eq!(remote.revisions.borrow().len(), checkpoint);
    for engine in [&one, &two] {
        assert_eq!(engine.state.notes.len(), 2);
        for tracked in engine.state.notes.values() {
            assert_eq!(tracked.baseline.as_ref().unwrap().filename, "same.txt");
        }
    }
    let (id, tracked) = two
        .state
        .notes
        .iter()
        .find(|(_, t)| t.path.file_name().unwrap() != "same.txt")
        .unwrap();
    let id = id.clone();
    let renamed = c2.folders[0].join("renamed.txt");
    fs::rename(&tracked.path, &renamed).unwrap();
    two.state.notes.get_mut(&id).unwrap().path = renamed;
    two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    assert_eq!(remote.revisions.borrow().len(), checkpoint + 1);
    assert_eq!(
        one.state.notes[&id].baseline.as_ref().unwrap().filename,
        "renamed.txt"
    );
    assert_eq!(one.state.notes[&id].path, c1.folders[0].join("renamed.txt"));
}

#[test]
fn stale_settings_after_download_do_not_revert_metadata_or_create_revisions() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut one, c1, mut s1) = setup(temp.path(), "one", &a, &vault);
    let (two, c2, mut s2) = setup(temp.path(), "two", &a, &vault);
    let path1 = c1.folders[0].join("note.txt");
    let path2 = c2.folders[0].join("note.txt");
    fs::write(&path1, "keep").unwrap();
    s1.set_pinned(&path1, true);
    s1.note_language_overrides.insert(path1, "rust".into());
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    let journal = two.state_path.clone();
    drop(two);
    for _ in 0..4 {
        let mut two = Engine::open(journal.clone()).unwrap();
        two.run(&remote, &c2, &key, &s2, &[]).unwrap();
        let data = two
            .state
            .notes
            .values()
            .next()
            .unwrap()
            .baseline
            .as_ref()
            .unwrap();
        assert!(data.pinned);
        assert_eq!(data.language.as_deref(), Some("rust"));
        assert!(two.state.outgoing.is_empty());
    }
    let checkpoint = remote.revisions.borrow().len();
    // An intentional change to one field must not revert the other stale field.
    s2.note_language_overrides.insert(path2, "python".into());
    let mut two = Engine::open(journal).unwrap();
    two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    assert_eq!(remote.revisions.borrow().len(), checkpoint + 1);
    let data = two
        .state
        .notes
        .values()
        .next()
        .unwrap()
        .baseline
        .as_ref()
        .unwrap();
    assert!(data.pinned);
    assert_eq!(data.language.as_deref(), Some("python"));
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    let checkpoint = remote.revisions.borrow().len();
    for _ in 0..3 {
        one.run(&remote, &c1, &key, &s1, &[]).unwrap();
        two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    }
    assert_eq!(remote.revisions.borrow().len(), checkpoint);
}

#[test]
fn conflict_publication_recovers_before_and_after_file_creation_without_duplicates() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut engine, config, settings) = setup(temp.path(), "device", &a, &vault);
    fs::write(config.folders[0].join("note.txt"), "original").unwrap();
    engine.run(&remote, &config, &key, &settings, &[]).unwrap();
    let mut data = engine
        .state
        .notes
        .values()
        .next()
        .unwrap()
        .baseline
        .clone()
        .unwrap();
    data.body = "unpublished edit".into();
    engine
        .preserve_conflict("source", "edit", &data, &config, &key)
        .unwrap();
    let (operation, id) = engine.state.conflict_copies.iter().next().unwrap();
    let pending = PendingConflict {
        operation: operation.clone(),
        id: id.clone(),
        tracked: engine.state.notes[id].clone(),
        revision: engine.state.outgoing.last().unwrap().clone(),
    };
    let journal = engine.state_path.clone();
    // Simulate crashes at both sides of the no-clobber file publication.
    for published in [false, true] {
        engine.state.notes.remove(&pending.id);
        engine.state.outgoing.clear();
        engine.state.conflict_copies.clear();
        engine.state.pending_conflict = Some(pending.clone());
        if !published {
            fs::remove_file(&pending.tracked.path).unwrap();
        }
        engine.save().unwrap();
        drop(engine);
        engine = Engine::open(journal.clone()).unwrap();
        engine.recover_conflict(&config).unwrap();
        engine
            .preserve_conflict("source", "edit", &data, &config, &key)
            .unwrap();
        assert_eq!(engine.state.notes.len(), 2);
        assert_eq!(engine.state.outgoing.len(), 1);
        assert_eq!(engine.state.conflict_copies.len(), 1);
        assert_eq!(engine.state.conflict_copies[&pending.operation], pending.id);
        assert_eq!(
            fs::read_to_string(&pending.tracked.path).unwrap(),
            data.body
        );
    }
    engine.run(&remote, &config, &key, &settings, &[]).unwrap();
    let checkpoint = remote.revisions.borrow().len();
    for _ in 0..3 {
        engine.run(&remote, &config, &key, &settings, &[]).unwrap();
    }
    assert_eq!(remote.revisions.borrow().len(), checkpoint);
}

#[test]
fn conflict_recovery_never_overwrites_an_edited_copy() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut engine, config, settings) = setup(temp.path(), "device", &a, &vault);
    fs::write(config.folders[0].join("note.txt"), "original").unwrap();
    engine.run(&remote, &config, &key, &settings, &[]).unwrap();
    let data = engine
        .state
        .notes
        .values()
        .next()
        .unwrap()
        .baseline
        .clone()
        .unwrap();
    engine
        .preserve_conflict("source", "edit", &data, &config, &key)
        .unwrap();
    let (operation, id) = engine.state.conflict_copies.iter().next().unwrap();
    let pending = PendingConflict {
        operation: operation.clone(),
        id: id.clone(),
        tracked: engine.state.notes[id].clone(),
        revision: engine.state.outgoing.last().unwrap().clone(),
    };
    fs::write(&pending.tracked.path, "newer external edit").unwrap();
    engine.state.pending_conflict = Some(pending.clone());
    assert!(engine.recover_conflict(&config).is_err());
    assert_eq!(
        fs::read_to_string(pending.tracked.path).unwrap(),
        "newer external edit"
    );
}

#[test]
fn rejection_of_new_id_stops_instead_of_generating_endless_conflict_copies() {
    struct RejectNotes(Memory);
    impl Remote for RejectNotes {
        fn changes(&self, cursor: u64, through: Option<u64>) -> io::Result<Changes> {
            self.0.changes(cursor, through)
        }
        fn upload(&self, revision: &Revision) -> io::Result<Option<u64>> {
            if revision.note_id == revision.vault_id {
                self.0.upload(revision)
            } else {
                Ok(None)
            }
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = RejectNotes(Memory::default());
    let (mut engine, config, settings) = setup(temp.path(), "device", &a, &vault);
    fs::write(config.folders[0].join("note.txt"), "keep").unwrap();
    for _ in 0..3 {
        let error = engine
            .run(&remote, &config, &key, &settings, &[])
            .unwrap_err();
        assert!(error.to_string().contains("rejected a new note identity"));
        assert_eq!(engine.state.notes.len(), 1);
        assert_eq!(engine.state.outgoing.len(), 1);
        assert!(engine.state.conflict_copies.is_empty());
    }
}

#[test]
fn staging_files_are_not_uploaded_but_unrelated_hidden_notes_are() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut engine, config, settings) = setup(temp.path(), "device", &a, &vault);
    fs::write(
        config.folders[0].join(".papertrail-tmp-incomplete"),
        "partial",
    )
    .unwrap();
    fs::write(config.folders[0].join(".my-note"), "keep").unwrap();
    engine.run(&remote, &config, &key, &settings, &[]).unwrap();
    assert_eq!(engine.state.notes.len(), 1);
    assert_eq!(
        engine
            .state
            .notes
            .values()
            .next()
            .unwrap()
            .baseline
            .as_ref()
            .unwrap()
            .filename,
        ".my-note"
    );
}

#[test]
fn downloaded_folder_colors_do_not_echo_or_conflict_with_the_next_remote_color() {
    let temp = tempfile::tempdir().unwrap();
    let a = account();
    let (vault, key, _) = Vault::create(&a, "long enough passphrase").unwrap();
    let remote = Memory::default();
    let (mut one, c1, mut s1) = setup(temp.path(), "one", &a, &vault);
    let (mut two, c2, mut s2) = setup(temp.path(), "two", &a, &vault);
    one.run(&remote, &c1, &key, &s1, &[]).unwrap();
    two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    for color in papertrail_core::colors::PRESETS
        .into_iter()
        .chain(["#779b82", "#cd795e"])
    {
        s1.folder_colors.insert(c1.folders[0].clone(), color.into());
        one.run(&remote, &c1, &key, &s1, &[]).unwrap();
        two.run(&remote, &c2, &key, &s2, &[]).unwrap();
        two.folder_settings(&c2, &mut s2);
        assert_eq!(
            papertrail_core::colors::hex(&s2.folder_colors[&c2.folders[0]]),
            color
        );
        // No intervening scan of the newly updated settings: the next remote
        // update must not be misclassified as concurrent with a local edit.
    }
    let checkpoint = remote.revisions.borrow().len();
    for _ in 0..3 {
        one.run(&remote, &c1, &key, &s1, &[]).unwrap();
        two.run(&remote, &c2, &key, &s2, &[]).unwrap();
    }
    assert_eq!(remote.revisions.borrow().len(), checkpoint);
}
