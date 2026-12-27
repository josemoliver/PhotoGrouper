//! The record of each organize operation (spec section 11.2): one append-only
//! JSON Lines file, flushed before any photo is touched.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, BufRead, BufReader, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

use photogrouper_core::board::Saved;
use serde::{Deserialize, Serialize};

use crate::plan::FileMove;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Planned,
    Started,
    Completed,
    Failed,
    Skipped,
    UndoStarted,
    Undone,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "record", rename_all = "snake_case")]
enum Record {
    Header {
        version: u32,
        /// Seconds since 1970.
        created: u64,
        root: PathBuf,
        /// Where the folders go, if not inside `root`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        destination: Option<PathBuf>,
        /// The review as it was, so undo can bring group names back.
        saved: Saved,
    },
    Plan(FileMove),
    /// The whole plan is written; work may begin.
    Ready,
    /// A folder about to be created.
    Folder {
        path: String,
        leaf: bool,
    },
    State {
        index: usize,
        state: State,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    UndoBegin,
    Finished,
}

/// Version 2 added `destination`; older builds must not act on such a journal.
const VERSION: u32 = 2;

pub struct Journal {
    path: PathBuf,
    pub id: String,
    pub created: u64,
    pub root: PathBuf,
    pub destination: Option<PathBuf>,
    pub saved: Saved,
    pub moves: Vec<FileMove>,
    pub states: Vec<State>,
    /// Folders this operation created, and whether photos went directly in them.
    pub folders: Vec<(String, bool)>,
    /// A run or an undo started and never finished.
    pub interrupted: bool,
    pub undoing: bool,
}

impl Journal {
    pub fn create(
        dir: &Path,
        root: &Path,
        destination: Option<&Path>,
        saved: &Saved,
        moves: &[FileMove],
    ) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default();
        let mut stamp = now.as_millis();
        let (id, path, mut file) = loop {
            let id = stamp.to_string();
            let path = dir.join(format!("{id}.jsonl"));
            match OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(file) => break (id, path, file),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => stamp += 1,
                Err(e) => return Err(e),
            }
        };
        let mut text = line(&Record::Header {
            version: if destination.is_some() { VERSION } else { 1 },
            created: now.as_secs(),
            root: root.to_path_buf(),
            destination: destination.map(Path::to_path_buf),
            saved: saved.clone(),
        })?;
        for m in moves {
            text.extend(line(&Record::Plan(m.clone()))?);
        }
        text.extend(line(&Record::Ready)?);
        file.write_all(&text)?;
        file.sync_all()?;
        Ok(Self {
            path,
            id,
            created: now.as_secs(),
            root: root.to_path_buf(),
            destination: destination.map(Path::to_path_buf),
            saved: saved.clone(),
            moves: moves.to_vec(),
            states: vec![State::Planned; moves.len()],
            folders: Vec::new(),
            interrupted: true,
            undoing: false,
        })
    }

    /// `None` if the plan was never completely written, so nothing was touched.
    pub fn load(path: &Path) -> io::Result<Option<Self>> {
        let mut journal = Self {
            path: path.to_path_buf(),
            id: path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            created: 0,
            root: PathBuf::new(),
            destination: None,
            saved: Saved::default(),
            moves: Vec::new(),
            states: Vec::new(),
            folders: Vec::new(),
            interrupted: false,
            undoing: false,
        };
        let mut ready = false;
        let (mut unreadable_plan, mut worked) = (false, false);
        for text in BufReader::new(File::open(path)?).split(b'\n') {
            let text = text?;
            // After the plan, a line cut short by a crash is harmless: each
            // record says which move it is about.
            let Ok(record) = serde_json::from_slice::<Record>(&text) else {
                unreadable_plan |= !ready && !text.is_empty();
                continue;
            };
            worked |= matches!(record, Record::State { .. } | Record::Folder { .. });
            match record {
                Record::Header {
                    version,
                    created,
                    root,
                    destination,
                    saved,
                } => {
                    if version > VERSION {
                        return Err(io::Error::new(
                            io::ErrorKind::Unsupported,
                            "written by a newer version of PhotoGrouper",
                        ));
                    }
                    journal.created = created;
                    journal.root = root;
                    journal.destination = destination;
                    journal.saved = saved;
                }
                Record::Plan(m) => {
                    journal.moves.push(m);
                    journal.states.push(State::Planned);
                }
                Record::Ready => {
                    ready = true;
                    journal.interrupted = true;
                }
                Record::Folder { path, leaf } => journal.folders.push((path, leaf)),
                Record::State { index, state, .. } => {
                    if let Some(slot) = journal.states.get_mut(index) {
                        *slot = state;
                    }
                }
                Record::UndoBegin => {
                    journal.interrupted = true;
                    journal.undoing = true;
                }
                Record::Finished => journal.interrupted = false,
            }
        }
        // Moves are numbered by their place in the plan, so a gap in it would
        // pin later records on the wrong files.
        if (ready && unreadable_plan) || (!ready && worked) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("the history file {} is damaged", path.display()),
            ));
        }
        Ok(ready.then_some(journal))
    }

    /// Newest first.
    pub fn list(dir: &Path) -> io::Result<Vec<Self>> {
        let entries = match fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut journals = Vec::new();
        for entry in entries {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "jsonl")
                && let Some(journal) = Self::load(&path)?
            {
                journals.push(journal);
            }
        }
        journals.sort_by(|a, b| (b.id.len(), &b.id).cmp(&(a.id.len(), &a.id)));
        Ok(journals)
    }

    fn append(&self, record: &Record) -> io::Result<()> {
        let mut file = OpenOptions::new()
            .append(true)
            .read(true)
            .open(&self.path)?;
        // Keep a line cut short by a crash from swallowing this one.
        let mut text = vec![b'\n'];
        text.extend(line(record)?);
        file.write_all(&text)?;
        file.sync_all()
    }

    pub fn set(&mut self, index: usize, state: State, detail: Option<String>) -> io::Result<()> {
        self.append(&Record::State {
            index,
            state,
            detail,
        })?;
        self.states[index] = state;
        Ok(())
    }

    pub fn folder(&mut self, path: &str, leaf: bool) -> io::Result<()> {
        self.append(&Record::Folder {
            path: path.to_string(),
            leaf,
        })?;
        self.folders.push((path.to_string(), leaf));
        Ok(())
    }

    pub fn begin_undo(&mut self) -> io::Result<()> {
        self.append(&Record::UndoBegin)?;
        self.interrupted = true;
        self.undoing = true;
        Ok(())
    }

    pub fn finish(&mut self) -> io::Result<()> {
        self.append(&Record::Finished)?;
        self.interrupted = false;
        Ok(())
    }

    /// The folder that `to` paths and created folders are relative to.
    pub fn target_root(&self) -> &Path {
        self.destination.as_deref().unwrap_or(&self.root)
    }

    /// Files at their new place, counting any still in flight, which may be.
    pub fn moved(&self) -> usize {
        self.states
            .iter()
            .filter(|&&s| matches!(s, State::Completed | State::Started | State::UndoStarted))
            .count()
    }
}

fn line(record: &Record) -> io::Result<Vec<u8>> {
    let mut text = serde_json::to_vec(record)?;
    text.push(b'\n');
    Ok(text)
}
