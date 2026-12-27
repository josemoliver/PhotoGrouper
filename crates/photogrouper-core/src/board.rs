//! The user's review of the suggested groups: edits, locking, undo, and what is
//! saved (spec sections 5.3 and 13.4). Never touches files.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{
    cluster::{ClusterKind, Confidence, Parameters, Reason, cluster},
    model::{GeoPoint, Photo, PhotoId},
    naming::Naming,
};

const UNDO_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupKind {
    Suggested,
    Manual,
    Loose,
    NeedsReview,
    NotCamera,
    Screenshots,
}

impl GroupKind {
    /// Trays collect unplaced photos; they cannot be named, merged, or locked.
    pub fn is_tray(self) -> bool {
        matches!(
            self,
            Self::Loose | Self::NeedsReview | Self::NotCamera | Self::Screenshots
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Group {
    pub id: u32,
    pub kind: GroupKind,
    pub name: Option<String>,
    /// Edited by the user, so recomputing leaves it alone.
    pub locked: bool,
    pub ready: bool,
    pub photos: Vec<PhotoId>,
    pub confidence: Confidence,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Edit {
    Rename {
        group: u32,
        name: String,
    },
    Merge {
        groups: Vec<u32>,
    },
    /// The photo and everything after it start a new group.
    Split {
        group: u32,
        at: PhotoId,
    },
    Move {
        photos: Vec<PhotoId>,
        to: u32,
    },
    NewGroup {
        photos: Vec<PhotoId>,
    },
    Exclude {
        photos: Vec<PhotoId>,
        excluded: bool,
    },
    SetReady {
        group: u32,
        ready: bool,
    },
    Sensitivity {
        step: u8,
    },
    Homes {
        homes: Vec<GeoPoint>,
    },
    /// A setting rather than an edit: it is saved but not undone.
    Naming {
        naming: Naming,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct State {
    groups: Vec<Group>,
    excluded: BTreeSet<PhotoId>,
    sensitivity: u8,
    homes: Vec<GeoPoint>,
    next_id: u32,
}

/// Only user work is saved: everything else is recomputed, deterministically.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub sensitivity: u8,
    /// `None` until the user has answered the home question.
    pub homes: Option<Vec<GeoPoint>>,
    pub groups: Vec<SavedGroup>,
    pub excluded: Vec<String>,
    #[serde(default)]
    pub naming: Naming,
    /// Where group folders are created; `None` for inside the opened folder.
    #[serde(default)]
    pub destination: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedGroup {
    pub name: Option<String>,
    pub manual: bool,
    pub ready: bool,
    /// Relative path and size identify a photo across runs.
    pub photos: Vec<(String, u64)>,
}

pub struct Board {
    photos: Vec<Photo>,
    state: State,
    undo: Vec<State>,
    redo: Vec<State>,
    homes_answered: bool,
    naming: Naming,
    destination: Option<String>,
}

impl Board {
    /// Photo IDs must equal positions in `photos`.
    pub fn new(photos: Vec<Photo>, saved: &Saved) -> Self {
        let by_path: HashMap<&str, &Photo> = photos
            .iter()
            .map(|p| (p.relative_path.as_str(), p))
            .collect();
        let find = |(path, size): &(String, u64)| {
            by_path
                .get(path.as_str())
                .filter(|p| p.size_bytes == *size)
                .map(|p| p.id)
        };
        let mut state = State {
            groups: Vec::new(),
            excluded: saved
                .excluded
                .iter()
                .filter_map(|p| by_path.get(p.as_str()).map(|p| p.id))
                .collect(),
            sensitivity: if saved.sensitivity == 0 {
                3
            } else {
                saved.sensitivity.min(5)
            },
            homes: saved.homes.clone().unwrap_or_default(),
            next_id: 1,
        };
        for group in &saved.groups {
            let ids: Vec<_> = group.photos.iter().filter_map(find).collect();
            if ids.is_empty() && !group.photos.is_empty() {
                continue;
            }
            state.groups.push(Group {
                id: state.next_id,
                kind: if group.manual {
                    GroupKind::Manual
                } else {
                    GroupKind::Suggested
                },
                name: group.name.clone(),
                locked: true,
                ready: group.ready,
                photos: ids,
                confidence: Confidence::High,
                reasons: Vec::new(),
            });
            state.next_id += 1;
        }
        let mut board = Self {
            state,
            undo: Vec::new(),
            redo: Vec::new(),
            homes_answered: saved.homes.is_some(),
            naming: saved.naming,
            destination: saved.destination.clone(),
            photos,
        };
        board.recluster();
        board
    }

    pub fn photos(&self) -> &[Photo] {
        &self.photos
    }

    pub fn groups(&self) -> &[Group] {
        &self.state.groups
    }

    pub fn is_excluded(&self, photo: PhotoId) -> bool {
        self.state.excluded.contains(&photo)
    }

    pub fn sensitivity(&self) -> u8 {
        self.state.sensitivity
    }

    pub fn homes(&self) -> &[GeoPoint] {
        &self.state.homes
    }

    pub fn homes_answered(&self) -> bool {
        self.homes_answered
    }

    pub fn naming(&self) -> Naming {
        self.naming
    }

    pub fn destination(&self) -> Option<&str> {
        self.destination.as_deref()
    }

    /// Not an [`Edit`]: paths must never come from the web view.
    pub fn set_destination(&mut self, destination: Option<String>) {
        self.destination = destination;
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.undo.pop() {
            self.redo.push(std::mem::replace(&mut self.state, previous));
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.redo.pop() {
            self.undo.push(std::mem::replace(&mut self.state, next));
        }
    }

    /// Applies one edit. A rejected edit changes nothing.
    pub fn apply(&mut self, edit: Edit) -> Result<(), &'static str> {
        let before = self.state.clone();
        if let Err(error) = self.perform(edit) {
            self.state = before;
            return Err(error);
        }
        if self.state != before {
            self.undo.push(before);
            if self.undo.len() > UNDO_LIMIT {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
        Ok(())
    }

    fn perform(&mut self, edit: Edit) -> Result<(), &'static str> {
        match edit {
            Edit::Rename { group, name } => {
                let name = name.trim().to_string();
                let group = self.named_group(group)?;
                group.name = (!name.is_empty()).then_some(name);
                group.locked = true;
            }
            Edit::Merge { groups } => {
                let ids: BTreeSet<u32> = groups.into_iter().collect();
                if ids.len() < 2 {
                    return Err("choose at least two groups to merge");
                }
                for &id in &ids {
                    self.named_group(id)?;
                }
                let mut merged = Vec::new();
                let mut name = None;
                let mut target = None;
                for group in &self.state.groups {
                    if ids.contains(&group.id) {
                        target.get_or_insert(group.id);
                        name = name.or_else(|| group.name.clone());
                        merged.extend_from_slice(&group.photos);
                    }
                }
                let target = target.ok_or("group not found")?;
                self.state
                    .groups
                    .retain(|g| g.id == target || !ids.contains(&g.id));
                self.sort_photos(&mut merged);
                let group = self.named_group(target)?;
                group.photos = merged;
                group.name = name;
                lock(group);
            }
            Edit::Split { group, at } => {
                let source = self.named_group(group)?;
                let position = source
                    .photos
                    .iter()
                    .position(|&p| p == at)
                    .ok_or("that photo is not in the group")?;
                if position == 0 {
                    return Err("choose a photo after the first one");
                }
                let tail = source.photos.split_off(position);
                lock(source);
                self.add_group(tail, GroupKind::Suggested);
            }
            Edit::Move { photos, to } => {
                let photos = self.known(photos)?;
                self.named_group(to)?;
                self.take(&photos, Some(to));
                let mut list = std::mem::take(&mut self.named_group(to)?.photos);
                let present: HashSet<_> = list.iter().copied().collect();
                list.extend(photos.iter().filter(|p| !present.contains(p)));
                self.sort_photos(&mut list);
                let group = self.named_group(to)?;
                group.photos = list;
                lock(group);
            }
            Edit::NewGroup { photos } => {
                let mut photos = self.known(photos)?;
                self.take(&photos, None);
                self.sort_photos(&mut photos);
                self.add_group(photos, GroupKind::Manual);
            }
            Edit::Exclude { photos, excluded } => {
                for photo in self.known(photos)? {
                    if excluded {
                        self.state.excluded.insert(photo);
                    } else {
                        self.state.excluded.remove(&photo);
                    }
                }
            }
            Edit::SetReady { group, ready } => {
                let group = self.named_group(group)?;
                group.ready = ready;
                group.locked = true;
            }
            Edit::Sensitivity { step } => {
                if !(1..=5).contains(&step) {
                    return Err("sensitivity is 1 to 5");
                }
                self.state.sensitivity = step;
                self.recluster();
            }
            Edit::Homes { homes } => {
                self.state.homes = homes;
                self.homes_answered = true;
                self.recluster();
            }
            Edit::Naming { naming } => {
                if naming.day_starts_at > 12 {
                    return Err("the day must start before noon");
                }
                self.naming = naming;
            }
        }
        self.tidy();
        Ok(())
    }

    fn named_group(&mut self, id: u32) -> Result<&mut Group, &'static str> {
        let group = self
            .state
            .groups
            .iter_mut()
            .find(|g| g.id == id)
            .ok_or("group not found")?;
        if group.kind.is_tray() {
            return Err("that is a tray, not a group");
        }
        Ok(group)
    }

    fn known(&self, photos: Vec<PhotoId>) -> Result<Vec<PhotoId>, &'static str> {
        let ids: BTreeSet<_> = photos.into_iter().collect();
        if ids.is_empty() {
            return Err("no photos selected");
        }
        if ids.iter().any(|&p| p as usize >= self.photos.len()) {
            return Err("photo not found");
        }
        Ok(ids.into_iter().collect())
    }

    /// Removes photos from every group except `keep`, locking those it changes.
    fn take(&mut self, photos: &[PhotoId], keep: Option<u32>) {
        let taken: HashSet<_> = photos.iter().copied().collect();
        for group in &mut self.state.groups {
            if Some(group.id) == keep {
                continue;
            }
            let before = group.photos.len();
            group.photos.retain(|p| !taken.contains(p));
            if group.photos.len() != before && !group.kind.is_tray() {
                lock(group);
            }
        }
    }

    fn add_group(&mut self, photos: Vec<PhotoId>, kind: GroupKind) {
        self.state.groups.push(Group {
            id: self.state.next_id,
            kind,
            name: None,
            locked: true,
            ready: false,
            photos,
            confidence: Confidence::High,
            reasons: Vec::new(),
        });
        self.state.next_id += 1;
    }

    fn sort_photos(&self, ids: &mut [PhotoId]) {
        ids.sort_by_key(|&id| {
            let p = &self.photos[id as usize];
            (p.time.map(|t| t.utc), &p.relative_path)
        });
    }

    /// Drops emptied groups and orders by date, with trays last.
    fn tidy(&mut self) {
        let photos = &self.photos;
        self.state.groups.retain(|g| !g.photos.is_empty());
        self.state.groups.sort_by_key(|g| {
            let first = g
                .photos
                .iter()
                .filter_map(|&p| photos[p as usize].time.map(|t| t.utc))
                .min();
            let tray = match g.kind {
                GroupKind::NeedsReview => 1,
                GroupKind::Loose => 2,
                GroupKind::NotCamera => 3,
                GroupKind::Screenshots => 4,
                _ => 0,
            };
            (tray, first, g.id)
        });
    }

    /// Regroups every photo that is not in a locked group.
    fn recluster(&mut self) {
        self.state.groups.retain(|g| g.locked && !g.kind.is_tray());
        let held: HashSet<_> = self
            .state
            .groups
            .iter()
            .flat_map(|g| g.photos.iter().copied())
            .collect();
        let free: Vec<Photo> = self
            .photos
            .iter()
            .filter(|p| !held.contains(&p.id))
            .cloned()
            .collect();
        let parameters = Parameters::for_sensitivity(self.state.sensitivity);
        for found in cluster(&free, &self.state.homes, &parameters).clusters {
            let kind = match found.kind {
                ClusterKind::Suggested => GroupKind::Suggested,
                ClusterKind::Loose => GroupKind::Loose,
                ClusterKind::NeedsReview => GroupKind::NeedsReview,
                ClusterKind::NotCamera => GroupKind::NotCamera,
                ClusterKind::Screenshots => GroupKind::Screenshots,
            };
            self.state.groups.push(Group {
                id: self.state.next_id,
                kind,
                name: None,
                locked: false,
                ready: false,
                photos: found.photos,
                confidence: found.confidence,
                reasons: found.reasons,
            });
            self.state.next_id += 1;
        }
        self.tidy();
    }

    /// The board without photos that no longer exist. IDs are renumbered and
    /// the edit history, which refers to the old ones, is dropped.
    pub fn without(&self, gone: &BTreeSet<PhotoId>) -> Self {
        let mut photos: Vec<Photo> = self
            .photos
            .iter()
            .filter(|p| !gone.contains(&p.id))
            .cloned()
            .collect();
        for (id, photo) in (0..).zip(&mut photos) {
            photo.id = id;
        }
        Self::new(photos, &self.saved())
    }

    pub fn saved(&self) -> Saved {
        let key = |&id: &PhotoId| {
            let p = &self.photos[id as usize];
            (p.relative_path.clone(), p.size_bytes)
        };
        Saved {
            sensitivity: self.state.sensitivity,
            homes: self.homes_answered.then(|| self.state.homes.clone()),
            groups: self
                .state
                .groups
                .iter()
                .filter(|g| g.locked)
                .map(|g| SavedGroup {
                    name: g.name.clone(),
                    manual: g.kind == GroupKind::Manual,
                    ready: g.ready,
                    photos: g.photos.iter().map(key).collect(),
                })
                .collect(),
            excluded: self.state.excluded.iter().map(|id| key(id).0).collect(),
            naming: self.naming,
            destination: self.destination.clone(),
        }
    }
}

fn lock(group: &mut Group) {
    group.locked = true;
    // The reasons described the suggestion, which the user has now replaced.
    group.confidence = Confidence::High;
    group.reasons.clear();
}
