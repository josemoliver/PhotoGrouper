//! Runs, resumes, and undoes a plan (spec sections 10 and 11). The only code
//! that moves photos.

use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::atomic::Ordering::Relaxed,
};

use photogrouper_core::board::{Saved, SavedGroup};

use crate::{
    fsops::{FileSystem, Stat, same_volume},
    journal::{Journal, State},
    library::Progress,
    plan::{FileMove, resolve},
};

/// Stop after this many failures in a row: a full or unplugged drive should not
/// produce thousands of them.
const FAILURE_LIMIT: usize = 5;

const UNSETTLED: &str = "Stopped: a file may be in both places. Resume or undo to settle it.";

#[derive(Debug, Default, PartialEq)]
pub struct Report {
    pub done: usize,
    /// Files left where they were, and why.
    pub problems: Vec<(String, String)>,
    /// Why the run ended early; it can be resumed or undone.
    pub stopped: Option<String>,
}

/// Holds off a second copy of the app while files are moving.
pub fn lock(dir: &Path) -> io::Result<File> {
    std::fs::create_dir_all(dir)?;
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    std::os::windows::fs::OpenOptionsExt::share_mode(&mut options, 0);
    options.open(dir.join("lock"))
}

fn matches(stat: Option<Stat>, m: &FileMove) -> bool {
    stat.is_some_and(|s| !s.is_dir && s.size == m.size && s.modified == m.modified)
}

/// Whether the file now at the destination is the one that was planned. Another
/// drive's file system may round the modified time, by up to two seconds.
fn arrived(journal: &Journal, stat: Option<Stat>, m: &FileMove) -> bool {
    if same_volume(&journal.root, journal.target_root()) {
        return matches(stat, m);
    }
    stat.is_some_and(|s| {
        !s.is_dir && s.size == m.size && s.modified.abs_diff(m.modified) <= 2_000_000_000
    })
}

/// The temporary name a copy has until it is verified. The operation's ID
/// marks it as ours to remove.
fn partial(target: &Path, id: &str) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(format!(".{id}.pg-partial"));
    name.into()
}

/// Why a file was not moved.
enum Failure {
    /// It is where it was.
    Failed(io::Error),
    /// It may now be in both places, so the move stays open to be settled.
    Unsettled(io::Error),
}

impl From<io::Error> for Failure {
    fn from(error: io::Error) -> Self {
        Self::Failed(error)
    }
}

/// Renames within a drive. Across drives: copy, verify, and only then remove
/// the original (spec section 10.4).
fn transfer(fs: &impl FileSystem, id: &str, from: &Path, to: &Path) -> Result<(), Failure> {
    match fs.move_file(from, to) {
        Err(e) if e.kind() == io::ErrorKind::CrossesDevices => {}
        other => return Ok(other?),
    }
    // Copying would download it.
    if fs.stat(from)?.is_some_and(|s| s.online_only) {
        return Err(io::Error::other("Online only; download it first").into());
    }
    let temporary = partial(to, id);
    let copied = fs.copy_new(from, &temporary).and_then(|()| {
        if fs.hash(from)? == fs.hash(&temporary)? {
            fs.move_file(&temporary, to)
        } else {
            Err(io::Error::other("the copy did not match the original"))
        }
    });
    if let Err(error) = copied {
        // The original is untouched; only our unfinished copy goes.
        let _ = fs.remove_file(&temporary);
        return Err(error.into());
    }
    let Err(error) = fs.remove_file(from) else {
        return Ok(());
    };
    // The copy is spare only if the original is certainly still there.
    let folder_there = || {
        from.parent()
            .is_some_and(|p| matches!(fs.stat(p), Ok(Some(_))))
    };
    match fs.stat(from) {
        // Another program took it away, so ours may be the only copy.
        Ok(None) if folder_there() => Ok(()),
        // Do not leave the photo in two places.
        Ok(Some(_)) if fs.remove_file(to).is_ok() => Err(Failure::Failed(error)),
        _ => Err(Failure::Unsettled(error)),
    }
}

/// Without both folders, a file that cannot be seen cannot be called missing.
fn available(fs: &impl FileSystem, journal: &Journal) -> io::Result<()> {
    for folder in [journal.root.as_path(), journal.target_root()] {
        if !matches!(fs.stat(folder), Ok(Some(s)) if s.is_dir || s.is_link) {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                format!(
                    "{} is not available. Reconnect its drive and try again.",
                    folder.display()
                ),
            ));
        }
    }
    Ok(())
}

/// Creates the missing folders above a target, journaling each one first.
fn make_folders(fs: &impl FileSystem, journal: &mut Journal, folder: &str) -> io::Result<()> {
    let root = journal.target_root().to_path_buf();
    let ends = folder
        .match_indices('/')
        .map(|(i, _)| i)
        .chain([folder.len()]);
    for end in ends {
        let part = &folder[..end];
        let path = resolve(&root, part);
        match fs.stat(&path)? {
            Some(s) if s.is_dir && !s.is_link => {}
            Some(_) => return Err(io::Error::other("the destination is not a folder")),
            None => {
                journal.folder(part, end == folder.len())?;
                fs.create_dir(&path)?;
            }
        }
    }
    Ok(())
}

/// Moves every file still marked `Planned`.
pub fn run(fs: &impl FileSystem, journal: &mut Journal, progress: &Progress) -> io::Result<Report> {
    let mut report = Report::default();
    // Includes failures from before an interruption, so that a companion never
    // moves without its photo.
    let mut broken: HashSet<u32> = journal
        .moves
        .iter()
        .zip(&journal.states)
        .filter(|(_, s)| matches!(s, State::Failed | State::Skipped))
        .map(|(m, _)| m.set)
        .collect();
    // Sets with a file already moved, which cancelling must not split.
    let mut begun: HashSet<u32> = journal
        .moves
        .iter()
        .zip(&journal.states)
        .filter(|&(_, &s)| s == State::Completed)
        .map(|(m, _)| m.set)
        .collect();
    let mut failures = 0;
    progress.total.store(journal.moves.len(), Relaxed);

    if !matches!(fs.stat(journal.target_root()), Ok(Some(s)) if s.is_dir || s.is_link) {
        report.stopped = Some("The destination folder is not available.".into());
        return Ok(report);
    }

    for index in 0..journal.moves.len() {
        progress.done.store(index, Relaxed);
        if journal.states[index] != State::Planned {
            continue;
        }
        let m = journal.moves[index].clone();
        if progress.cancel.load(Relaxed) && !begun.contains(&m.set) {
            report.stopped = Some("Cancelled.".into());
            break;
        }
        let from = resolve(&journal.root, &m.from);
        let to = resolve(journal.target_root(), &m.to);

        let skip = if broken.contains(&m.set) {
            Some("The photo it belongs to was not moved")
        } else if !matches!(fs.stat(&from), Ok(found) if matches(found, &m)) {
            Some("Changed or removed since the preview")
        } else if !matches!(fs.stat(&to), Ok(None)) {
            Some("A file now exists at the destination")
        } else {
            None
        };
        if let Some(reason) = skip {
            // A drive that has gone makes every file look removed. Stop, leaving
            // the rest planned so that the move can be resumed.
            if let Err(gone) = available(fs, journal) {
                report.stopped = Some(gone.to_string());
                break;
            }
            journal.set(index, State::Skipped, Some(reason.into()))?;
            report.problems.push((m.from, reason.into()));
            broken.insert(m.set);
            continue;
        }

        let folder = m.to.rsplit_once('/').map_or("", |(folder, _)| folder);
        let moved = make_folders(fs, journal, folder)
            .and_then(|()| journal.set(index, State::Started, None))
            .map_err(Failure::Failed)
            .and_then(|()| transfer(fs, &journal.id, &from, &to));
        match moved {
            Ok(()) => {
                // The file has moved, so record that even if the check below
                // is unhappy: undo must know where it is.
                journal.set(index, State::Completed, None)?;
                report.done += 1;
                begun.insert(m.set);
                failures = 0;
                if !matches!(fs.stat(&to), Ok(Some(found)) if found.size == m.size) {
                    let reason = "Moved, but could not be verified".to_string();
                    report.problems.push((m.to, reason));
                }
            }
            Err(Failure::Unsettled(error)) => {
                report.problems.push((m.from, error.to_string()));
                report.stopped = Some(UNSETTLED.into());
                break;
            }
            Err(Failure::Failed(error)) => {
                // Left unrecorded, for resume to settle: it also clears away an
                // unfinished copy.
                if let Err(gone) = available(fs, journal) {
                    report.stopped = Some(gone.to_string());
                    break;
                }
                journal.set(index, State::Failed, Some(error.to_string()))?;
                report.problems.push((m.from, error.to_string()));
                broken.insert(m.set);
                failures += 1;
                if failures == FAILURE_LIMIT {
                    report.stopped =
                        Some("Stopped after several failures in a row. Check the drive.".into());
                    break;
                }
            }
        }
    }

    if report.stopped.is_none() {
        remove_empty(fs, journal);
        journal.finish()?;
    }
    Ok(report)
}

/// Whether any existing part of `folder` is a link or a file, which could lead
/// a move somewhere else.
fn diverted(fs: &impl FileSystem, root: &Path, folder: &str) -> bool {
    let mut path = root.to_path_buf();
    for part in folder.split('/').filter(|p| !p.is_empty()) {
        path.push(part);
        match fs.stat(&path) {
            Ok(Some(s)) if s.is_dir && !s.is_link => {}
            Ok(None) => return false,
            _ => return true,
        }
    }
    false
}

fn folder_of(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// Why a moved file cannot go back.
fn cannot_return(fs: &impl FileSystem, journal: &Journal, m: &FileMove) -> Option<&'static str> {
    let from = resolve(&journal.root, &m.from);
    let to = resolve(journal.target_root(), &m.to);
    if diverted(fs, journal.target_root(), folder_of(&m.to))
        || diverted(fs, &journal.root, folder_of(&m.from))
    {
        Some("A folder on the way is now a link or a file")
    } else if !matches!(fs.stat(&to), Ok(found) if arrived(journal, found, m)) {
        Some("Changed, renamed, or removed since it was moved")
    } else if !matches!(fs.stat(&from), Ok(None)) {
        Some("Another file is now at the original place")
    } else {
        None
    }
}

/// Moves completed files back, newest first. A photo and its companions go back
/// together or stay together.
pub fn undo(
    fs: &impl FileSystem,
    journal: &mut Journal,
    progress: &Progress,
) -> io::Result<Report> {
    let mut report = Report::default();
    available(fs, journal)?;
    journal.begin_undo()?;
    progress.total.store(journal.moved(), Relaxed);

    // A set's files are listed together, the photo first.
    let mut sets: Vec<Vec<usize>> = Vec::new();
    for (index, m) in journal.moves.iter().enumerate() {
        match sets.last_mut() {
            Some(set) if journal.moves[set[0]].set == m.set => set.push(index),
            _ => sets.push(vec![index]),
        }
    }

    for set in sets.iter().rev() {
        let reasons: Vec<_> = set
            .iter()
            .filter(|&&i| journal.states[i] == State::Completed)
            .map(|&i| (i, cannot_return(fs, journal, &journal.moves[i])))
            .collect();
        if reasons.is_empty() {
            continue;
        }
        if progress.cancel.load(Relaxed) {
            report.stopped = Some("Cancelled.".into());
            return Ok(report);
        }
        if reasons.iter().any(|(_, reason)| reason.is_some())
            && let Err(gone) = available(fs, journal)
        {
            report.stopped = Some(gone.to_string());
            return Ok(report);
        }
        // A companion that has gone from its new place holds nothing back.
        let mut held = reasons.iter().any(|&(i, reason)| {
            let there = resolve(journal.target_root(), &journal.moves[i].to);
            reason.is_some() && (i == set[0] || !matches!(fs.stat(&there), Ok(None)))
        });
        for (index, reason) in reasons {
            progress.done.fetch_add(1, Relaxed);
            let m = journal.moves[index].clone();
            let together = held.then_some("Left with the file it belongs with");
            if let Some(reason) = reason.or(together) {
                report.problems.push((m.to, reason.into()));
                continue;
            }
            let from = resolve(&journal.root, &m.from);
            let to = resolve(journal.target_root(), &m.to);
            journal.set(index, State::UndoStarted, None)?;
            // The original folder may have been tidied away since.
            let restored = restore_folders(fs, &journal.root, folder_of(&m.from))
                .map_err(Failure::Failed)
                .and_then(|()| transfer(fs, &journal.id, &to, &from));
            match restored {
                Ok(()) => {
                    journal.set(index, State::Undone, None)?;
                    report.done += 1;
                }
                Err(Failure::Failed(error)) => {
                    if let Err(gone) = available(fs, journal) {
                        report.stopped = Some(gone.to_string());
                        return Ok(report);
                    }
                    journal.set(index, State::Completed, Some(error.to_string()))?;
                    report.problems.push((m.to, error.to_string()));
                    held |= index == set[0];
                }
                Err(Failure::Unsettled(error)) => {
                    report.problems.push((m.to, error.to_string()));
                    report.stopped = Some(UNSETTLED.into());
                    return Ok(report);
                }
            }
        }
    }
    remove_empty(fs, journal);
    journal.finish()?;
    Ok(report)
}

fn restore_folders(fs: &impl FileSystem, root: &Path, folder: &str) -> io::Result<()> {
    let mut path = root.to_path_buf();
    for part in folder.split('/').filter(|p| !p.is_empty()) {
        path.push(part);
        if fs.stat(&path)?.is_none() {
            fs.create_dir(&path)?;
        }
    }
    Ok(())
}

/// Only folders this operation created, and only if empty.
fn remove_empty(fs: &impl FileSystem, journal: &Journal) {
    for (folder, _) in journal.folders.iter().rev() {
        // Fails, harmlessly, when the folder has anything in it.
        let _ = fs.remove_empty_dir(&resolve(journal.target_root(), folder));
    }
}

/// What to do with a photo found complete in both places, which happens when a
/// copy across drives stopped before the original was removed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Both {
    /// Carry on in the direction that was interrupted.
    Finish,
    /// Keep the original place.
    Revert,
    Keep,
}

/// Settles moves that were in flight when the app stopped, by looking at what
/// is on disk. It removes only our unfinished copies and, when asked, the
/// spare one of two identical files.
pub fn reconcile(fs: &impl FileSystem, journal: &mut Journal, both: Both) -> io::Result<Report> {
    let mut report = Report::default();
    for index in 0..journal.moves.len() {
        let state = journal.states[index];
        if !matches!(state, State::Started | State::UndoStarted) {
            continue;
        }
        available(fs, journal)?;
        let m = journal.moves[index].clone();
        let from = resolve(&journal.root, &m.from);
        let to = resolve(journal.target_root(), &m.to);
        let undoing = state == State::UndoStarted;
        let unfinished = partial(if undoing { &from } else { &to }, &journal.id);
        if fs.stat(&unfinished)?.is_some() {
            fs.remove_file(&unfinished)?;
        }

        let source = fs.stat(&from)?;
        let target = fs.stat(&to)?;
        let at_source = arrived(journal, source, &m) && target.is_none();
        let at_target = arrived(journal, target, &m) && source.is_none();
        // Comparing an online-only file would download it.
        let local = |stat: Option<Stat>| stat.is_some_and(|s| !s.online_only);
        let twice = arrived(journal, source, &m)
            && arrived(journal, target, &m)
            && local(source)
            && local(target)
            && fs.hash(&from)? == fs.hash(&to)?;
        let back = if undoing {
            State::Undone
        } else {
            State::Planned
        };
        let (next, problem) = if at_source {
            (back, None)
        } else if at_target {
            (State::Completed, None)
        } else if twice && both != Both::Keep {
            // While undoing, either choice means finishing the way back.
            if undoing || both == Both::Revert {
                fs.remove_file(&to)?;
                (back, None)
            } else {
                fs.remove_file(&from)?;
                (State::Completed, None)
            }
        } else {
            let problem = match (source, target) {
                (None, None) => "Not found at either place",
                (Some(_), Some(_)) => "A file is at both places; both were kept",
                _ => "The file changed; it was left alone",
            };
            (State::Failed, Some(problem.to_string()))
        };
        if let Some(problem) = &problem {
            report.problems.push((m.from.clone(), problem.clone()));
        }
        journal.set(index, next, problem)?;
    }
    Ok(report)
}

/// Stops offering to finish an operation. With a drive missing, moves in flight
/// are left for a later undo to settle.
pub fn dismiss(fs: &impl FileSystem, journal: &mut Journal) -> io::Result<Report> {
    let report = if available(fs, journal).is_ok() {
        reconcile(fs, journal, Both::Keep)?
    } else {
        Report::default()
    };
    journal.finish()?;
    Ok(report)
}

/// Continues whichever direction was interrupted.
pub fn resume(
    fs: &impl FileSystem,
    journal: &mut Journal,
    progress: &Progress,
) -> io::Result<Report> {
    let mut found = reconcile(fs, journal, Both::Finish)?;
    let mut report = if journal.undoing {
        undo(fs, journal, progress)?
    } else {
        run(fs, journal, progress)?
    };
    found.problems.append(&mut report.problems);
    report.problems = found.problems;
    Ok(report)
}

/// Folders inside `root` that were created by organizing and still hold its
/// photos. Later scans skip them (FR-SCAN-06).
pub fn organized_folders(journals: &[Journal], root: &Path) -> Vec<String> {
    let inside = format!(
        "{}/",
        root.to_string_lossy()
            .replace('\\', "/")
            .trim_end_matches('/')
            .to_lowercase()
    );
    journals
        .iter()
        .flat_map(|journal| {
            journal
                .folders
                .iter()
                .filter(|(folder, leaf)| {
                    let prefix = format!("{folder}/");
                    *leaf
                        && journal
                            .moves
                            .iter()
                            .zip(&journal.states)
                            .any(|(m, &s)| s == State::Completed && m.to.starts_with(&prefix))
                })
                .filter_map(|(folder, _)| {
                    let full = resolve(journal.target_root(), folder)
                        .to_string_lossy()
                        .replace('\\', "/");
                    let relative = full.to_lowercase().starts_with(&inside);
                    relative.then(|| full.chars().skip(inside.chars().count()).collect())
                })
        })
        .collect()
}

/// The review to save once a journal has been undone, wholly or partly, whether
/// in one go or after an interruption.
pub fn names_to_restore(current: &Saved, journal: &Journal) -> Option<Saved> {
    journal.undoing.then(|| restore_review(current, journal))
}

/// Puts back the groups whose photos an undo returned, keeping later edits.
pub fn restore_review(current: &Saved, journal: &Journal) -> Saved {
    let returned: HashSet<&str> = journal
        .moves
        .iter()
        .zip(&journal.states)
        .filter(|&(_, &s)| s == State::Undone)
        .map(|(m, _)| m.from.as_str())
        .collect();
    let mut saved = current.clone();
    for group in &mut saved.groups {
        group.photos.retain(|(p, _)| !returned.contains(p.as_str()));
    }
    saved.groups.retain(|g| !g.photos.is_empty());
    saved
        .groups
        .extend(journal.saved.groups.iter().filter_map(|group| {
            let photos: Vec<_> = group
                .photos
                .iter()
                .filter(|(p, _)| returned.contains(p.as_str()))
                .cloned()
                .collect();
            (!photos.is_empty()).then(|| SavedGroup {
                photos,
                ..group.clone()
            })
        }));
    saved
}
