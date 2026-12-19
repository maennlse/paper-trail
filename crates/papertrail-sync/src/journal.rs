// SPDX-License-Identifier: GPL-3.0-or-later
//! Durable, incremental storage for the client sync engine.
use crate::{engine::State, error};
use papertrail_crypto::{Change, Revision};
use rusqlite::{params, Connection, OpenFlags, OptionalExtension, Statement};
use serde::{de::DeserializeOwned, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read, Seek},
    path::Path,
    time::Duration,
};

const SQLITE_HEADER: &[u8; 16] = b"SQLite format 3\0";
const SCHEMA_VERSION: u32 = 1;
const SINGLETON: &[u8] = b"";

#[derive(Default)]
pub(crate) struct Journal {
    connection: Option<Connection>,
    persisted: Option<State>,
}

enum Format {
    Missing,
    Legacy(File),
    Sqlite,
}

impl Journal {
    pub fn open(path: &Path) -> io::Result<(State, Self)> {
        match format(path)? {
            Format::Missing => Ok((State::default(), Self::default())),
            Format::Legacy(file) => Ok((read_legacy(file)?, Self::default())),
            Format::Sqlite => {
                let mut connection = connect(path)?;
                let state = read_state(&mut connection)?;
                let journal = Self {
                    connection: Some(connection),
                    persisted: Some(state.clone()),
                };
                Ok((state, journal))
            }
        }
    }

    pub fn snapshot(path: &Path) -> io::Result<Option<State>> {
        match format(path)? {
            Format::Missing => Ok(None),
            Format::Legacy(file) => read_legacy(file).map(Some),
            Format::Sqlite => read_state(&mut connect(path)?).map(Some),
        }
    }

    pub fn save(&mut self, path: &Path, state: &State) -> io::Result<()> {
        let Some(connection) = &mut self.connection else {
            // Keep the existing pathname and lock. Older clients fail closed
            // when they see SQLite in place of JSON. Until the rename succeeds,
            // they can still read the complete legacy journal.
            self.connection = Some(initialize(path, state)?);
            self.persisted = Some(state.clone());
            return Ok(());
        };

        // Take the cache before writing. If any SQL statement or commit fails,
        // the next attempt reloads the durable state instead of trusting it.
        let mut previous = match self.persisted.take() {
            Some(previous) => previous,
            None => read_state(connection)?,
        };
        let transaction = connection.transaction().map_err(error)?;
        write_changes(&transaction, state, &mut previous)?;
        transaction.commit().map_err(error)?;
        self.persisted = Some(previous);
        Ok(())
    }
}

fn format(path: &Path) -> io::Result<Format> {
    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Format::Missing),
        Err(err) => return Err(err),
    };
    let mut prefix = [0; SQLITE_HEADER.len()];
    let sqlite = match file.read_exact(&mut prefix) {
        Ok(()) => &prefix == SQLITE_HEADER,
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => false,
        Err(err) => return Err(err),
    };
    if sqlite {
        Ok(Format::Sqlite)
    } else {
        file.rewind()?;
        Ok(Format::Legacy(file))
    }
}

fn validate_version(state: State) -> io::Result<State> {
    if !matches!(state.version, 1..=4) {
        return Err(error("Unsupported sync journal version"));
    }
    Ok(state)
}

fn read_legacy(mut file: File) -> io::Result<State> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    validate_version(serde_json::from_slice(&bytes).map_err(|_| {
        error("Invalid sync journal; do not reset it without saving local notes/checkpoints")
    })?)
}

fn connect(path: &Path) -> io::Result<Connection> {
    // A snapshot may be the first opener after a crash. Allow SQLite to roll
    // back a pending transaction, but never create a database on a read.
    let connection =
        Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE).map_err(error)?;
    connection
        .busy_timeout(Duration::from_secs(2))
        .map_err(error)?;
    connection
        .pragma_update(None, "synchronous", "EXTRA")
        .map_err(error)?;
    Ok(connection)
}

fn initialize(path: &Path, state: &State) -> io::Result<Connection> {
    let root = path
        .parent()
        .ok_or_else(|| error("Missing sync state directory"))?;
    let staging = tempfile::Builder::new()
        .prefix(".papertrail-tmp-")
        .tempfile_in(root)?;
    {
        let mut connection = connect(staging.path())?;
        let transaction = connection.transaction().map_err(error)?;
        transaction
            .execute_batch(
                "CREATE TABLE journal (
                section TEXT NOT NULL,
                key BLOB NOT NULL,
                value BLOB NOT NULL,
                PRIMARY KEY (section, key)
            ) WITHOUT ROWID;",
            )
            .map_err(error)?;
        transaction
            .pragma_update(None, "user_version", SCHEMA_VERSION)
            .map_err(error)?;
        write_changes(&transaction, state, &mut State::default())?;
        transaction.commit().map_err(error)?;
        connection.close().map_err(|(_, err)| error(err))?;
    }
    staging.as_file().sync_all()?;
    staging.persist(path).map_err(|err| err.error)?;
    #[cfg(unix)]
    File::open(root)?.sync_all()?;
    connect(path)
}

// Use one field list for both directions. The full State literal below makes
// additions to the in-memory journal fail to compile until assigned storage.
macro_rules! journal_fields {
    ($($kind:ident $field:ident),+ $(,)?) => {
        fn read_state(connection: &mut Connection) -> io::Result<State> {
            let transaction = connection.transaction().map_err(error)?;
            let version: u32 = transaction.pragma_query_value(None, "user_version", |row| row.get(0)).map_err(error)?;
            if version != SCHEMA_VERSION {
                return Err(error("Unsupported SQLite sync journal schema"));
            }
            let state = {
                let mut reader = Reader {
                    rows: transaction.prepare("SELECT key, value FROM journal WHERE section = ?1").map_err(error)?,
                    value: transaction.prepare("SELECT value FROM journal WHERE section = ?1 AND key = x''").map_err(error)?,
                };
                State { $($field: reader.$kind(stringify!($field))?,)+ }
            };
            transaction.commit().map_err(error)?;
            validate_version(state)
        }

        fn write_changes(connection: &Connection, current: &State, previous: &mut State) -> io::Result<()> {
            let mut writer = Writer {
                put: connection.prepare_cached(
                    "INSERT INTO journal (section, key, value) VALUES (?1, ?2, ?3)
                     ON CONFLICT(section, key) DO UPDATE SET value = excluded.value",
                ).map_err(error)?,
                delete: connection.prepare_cached("DELETE FROM journal WHERE section = ?1 AND key = ?2").map_err(error)?,
            };
            $(writer.$kind(stringify!($field), &current.$field, &mut previous.$field)?;)+
            Ok(())
        }
    };
}

journal_fields!(
    value version,
    value account,
    value vault_id,
    value generation,
    value cursor,
    value through,
    value highwater,
    map notes,
    map known,
    map sequences,
    queue outgoing,
    value incoming,
    value applying,
    map folders,
    queue deferred,
    set relocations,
    value catalog,
    value catalog_head,
    value catalog_draft,
    map bindings,
    value legacy_pending,
    set folder_conflicts,
    map remote_heads,
    map remote_folders,
    value bootstrap_pending,
    map conflict_copies,
    value pending_conflict,
);

struct Reader<'a> {
    rows: Statement<'a>,
    value: Statement<'a>,
}

impl Reader<'_> {
    fn value<T: Default + DeserializeOwned>(&mut self, section: &str) -> io::Result<T> {
        let bytes: Option<Vec<u8>> = self
            .value
            .query_row([section], |row| row.get(0))
            .optional()
            .map_err(error)?;
        bytes
            .map(|bytes| decode(&bytes))
            .transpose()
            .map(Option::unwrap_or_default)
    }

    fn map<K: Ord + DeserializeOwned, V: DeserializeOwned>(
        &mut self,
        section: &str,
    ) -> io::Result<BTreeMap<K, V>> {
        let mut map = BTreeMap::new();
        let mut rows = self.rows.query([section]).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? {
            let key: Vec<u8> = row.get(0).map_err(error)?;
            if key.is_empty() {
                continue; // Ordered queues also store their ID order as a singleton.
            }
            let value: Vec<u8> = row.get(1).map_err(error)?;
            map.insert(decode(&key)?, decode(&value)?);
        }
        Ok(map)
    }

    fn set<T: Ord + DeserializeOwned>(&mut self, section: &str) -> io::Result<BTreeSet<T>> {
        let mut set = BTreeSet::new();
        let mut rows = self.rows.query([section]).map_err(error)?;
        while let Some(row) = rows.next().map_err(error)? {
            let key: Vec<u8> = row.get(0).map_err(error)?;
            set.insert(decode(&key)?);
        }
        Ok(set)
    }

    fn queue<T: QueueEntry + DeserializeOwned>(&mut self, section: &str) -> io::Result<Vec<T>> {
        let order: Vec<String> = self.value(section)?;
        let mut entries: BTreeMap<String, T> = self.map(section)?;
        if order.len() != entries.len() {
            return Err(error("Invalid sync journal queue"));
        }
        order
            .into_iter()
            .map(|id| {
                entries
                    .remove(&id)
                    .filter(|entry| entry.id() == id)
                    .ok_or_else(|| error("Invalid sync journal queue entry"))
            })
            .collect()
    }
}

fn decode<T: DeserializeOwned>(bytes: &[u8]) -> io::Result<T> {
    serde_json::from_slice(bytes).map_err(|_| error("Invalid sync journal entry"))
}

struct Writer<'a> {
    put: rusqlite::CachedStatement<'a>,
    delete: rusqlite::CachedStatement<'a>,
}

impl Writer<'_> {
    fn write(&mut self, section: &str, key: &[u8], value: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(value).map_err(error)?;
        self.put
            .execute(params![section, key, bytes])
            .map_err(error)?;
        Ok(())
    }

    fn remove(&mut self, section: &str, key: &impl Serialize) -> io::Result<()> {
        let bytes = serde_json::to_vec(key).map_err(error)?;
        self.delete
            .execute(params![section, bytes])
            .map_err(error)?;
        Ok(())
    }

    fn value<T: Clone + PartialEq + Serialize>(
        &mut self,
        section: &str,
        current: &T,
        previous: &mut T,
    ) -> io::Result<()> {
        if current != previous {
            self.write(section, SINGLETON, current)?;
            previous.clone_from(current);
        }
        Ok(())
    }

    fn map<K: Clone + Ord + Serialize, V: Clone + PartialEq + Serialize>(
        &mut self,
        section: &str,
        current: &BTreeMap<K, V>,
        previous: &mut BTreeMap<K, V>,
    ) -> io::Result<()> {
        if current == previous {
            return Ok(());
        }
        for key in previous.keys().filter(|key| !current.contains_key(*key)) {
            self.remove(section, key)?;
        }
        previous.retain(|key, _| current.contains_key(key));
        for (key, value) in current {
            if previous.get(key) != Some(value) {
                self.write(section, &serde_json::to_vec(key).map_err(error)?, value)?;
                previous.insert(key.clone(), value.clone());
            }
        }
        Ok(())
    }

    fn set<T: Clone + Ord + Serialize>(
        &mut self,
        section: &str,
        current: &BTreeSet<T>,
        previous: &mut BTreeSet<T>,
    ) -> io::Result<()> {
        for key in previous.difference(current) {
            self.remove(section, key)?;
        }
        for key in current.difference(previous) {
            self.write(section, &serde_json::to_vec(key).map_err(error)?, &())?;
        }
        if current != previous {
            previous.clone_from(current);
        }
        Ok(())
    }

    fn queue<T: Clone + PartialEq + QueueEntry + Serialize>(
        &mut self,
        section: &str,
        current: &[T],
        previous: &mut Vec<T>,
    ) -> io::Result<()> {
        if current == previous {
            return Ok(());
        }
        let old: BTreeMap<_, _> = previous.iter().map(|entry| (entry.id(), entry)).collect();
        let new: BTreeMap<_, _> = current.iter().map(|entry| (entry.id(), entry)).collect();
        if new.len() != current.len() {
            return Err(error("Duplicate sync journal queue entry"));
        }
        for id in old.keys().filter(|id| !new.contains_key(*id)) {
            self.remove(section, id)?;
        }
        for (id, value) in new {
            if old.get(id) != Some(&value) {
                self.write(section, &serde_json::to_vec(id).map_err(error)?, value)?;
            }
        }
        if current
            .iter()
            .map(QueueEntry::id)
            .ne(previous.iter().map(QueueEntry::id))
        {
            self.write(
                section,
                SINGLETON,
                &current.iter().map(QueueEntry::id).collect::<Vec<_>>(),
            )?;
        }
        current.clone_into(previous);
        Ok(())
    }
}

trait QueueEntry {
    fn id(&self) -> &str;
}

impl QueueEntry for Revision {
    fn id(&self) -> &str {
        &self.id
    }
}

impl QueueEntry for Change {
    fn id(&self) -> &str {
        &self.revision.id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Applying, Engine, Tracked};
    use papertrail_crypto::{Blob, Changes, NoteData};
    use std::{fs, path::PathBuf};

    fn revision(id: &str) -> Revision {
        Revision {
            version: 2,
            vault_id: "vault".into(),
            note_id: "note".into(),
            id: id.into(),
            parent: None,
            deleted: false,
            blob: Blob {
                version: 1,
                nonce: "unused".into(),
                ciphertext: "opaque test payload".into(),
            },
        }
    }

    #[test]
    fn small_checkpoint_updates_only_its_rows_and_pages() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("state.json");
        let (mut state, mut journal) = Journal::open(&path).unwrap();
        state.version = 4;
        let mut incoming = revision("incoming");
        incoming.blob.ciphertext = "a".repeat(4 * 1024 * 1024);
        state.incoming = Some(Changes {
            through: 7,
            next: 7,
            changes: vec![Change {
                sequence: 7,
                revision: incoming,
            }],
        });
        state.notes.insert(
            "note".into(),
            Tracked {
                path: PathBuf::from("notes/sample.txt"),
                head: None,
                baseline: Some(NoteData {
                    version: 2,
                    filename: "sample.txt".into(),
                    folder: "notes".into(),
                    folder_id: None,
                    body: "note".repeat(1024 * 1024),
                    modified_ms: 0,
                    pinned: false,
                    language: None,
                }),
                deleted: false,
                local_filename: None,
                observed_metadata: None,
            },
        );
        state.outgoing = vec![revision("first"), revision("second")];
        journal.save(&path, &state).unwrap();
        let before = fs::read(&path).unwrap();
        assert!(before.len() > 8 * 1024 * 1024);

        state.known.insert("first".into(), "digest".into());
        state.sequences.insert("first".into(), 1);
        state.outgoing.remove(0);
        journal.save(&path, &state).unwrap();
        let connection = journal.connection.as_ref().unwrap();
        assert_eq!(connection.total_changes(), 4);
        let page_size = connection
            .pragma_query_value(None, "page_size", |row| row.get::<_, u32>(0))
            .unwrap() as usize;
        let after = fs::read(&path).unwrap();
        assert_eq!(before.len(), after.len());
        let changed_pages = before
            .chunks(page_size)
            .zip(after.chunks(page_size))
            .filter(|(old, new)| old != new)
            .count();
        assert!(
            changed_pages * page_size <= 64 * 1024,
            "{changed_pages} database pages changed"
        );
        assert!(Journal::snapshot(&path).unwrap().unwrap() == state);

        journal.save(&path, &state).unwrap();
        assert_eq!(fs::read(path).unwrap(), after);
    }

    #[test]
    fn failed_checkpoint_rolls_back_and_reloads_the_cache_on_retry() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("state.json");
        let (mut state, mut journal) = Journal::open(&path).unwrap();
        state.version = 4;
        state.cursor = 3;
        state.through = 4;
        journal.save(&path, &state).unwrap();
        journal
            .connection
            .as_ref()
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER fail_save BEFORE INSERT ON journal
             WHEN new.section = 'through'
             BEGIN SELECT RAISE(ABORT, 'test checkpoint failure'); END;",
            )
            .unwrap();

        state.cursor = 5;
        state.through = 6;
        assert!(journal.save(&path, &state).is_err());
        let persisted = Journal::snapshot(&path).unwrap().unwrap();
        assert_eq!((persisted.cursor, persisted.through), (3, 4));
        journal
            .connection
            .as_ref()
            .unwrap()
            .execute_batch("DROP TRIGGER fail_save;")
            .unwrap();
        journal.save(&path, &state).unwrap();
        assert!(Journal::snapshot(&path).unwrap().unwrap() == state);
    }

    #[test]
    fn legacy_migration_preserves_pending_operations_and_queue_order() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("state.json");
        let file = temp.path().join("kept.txt");
        fs::write(&file, "local text").unwrap();
        let pending = Change {
            sequence: 42,
            revision: revision("incoming"),
        };
        let legacy = State {
            version: 4,
            applying: Some(Applying {
                revision: pending.revision.id.clone(),
                path: file.clone(),
                original: Some("local text".into()),
                source: None,
                source_body: None,
            }),
            incoming: Some(Changes {
                through: 42,
                next: 42,
                changes: vec![pending.clone()],
            }),
            deferred: vec![pending],
            outgoing: vec![revision("z"), revision("a")],
            ..State::default()
        };
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let engine = Engine::open(path.clone()).unwrap();
        assert!(engine.state == legacy);
        assert!(Engine::open(path.clone()).is_err());
        engine.save().unwrap();
        drop(engine);
        assert!(Engine::open(path.clone()).unwrap().state == legacy);
        assert_eq!(fs::read_to_string(file).unwrap(), "local text");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
