//! Two-level clustering: sessions, then activities (spec section 8).
//! Deterministic for identical input and settings.

use std::collections::{BTreeMap, BTreeSet};

use jiff::{ToSpan, civil::Date};
use serde::{Deserialize, Serialize};

use crate::{
    geo::distance_km,
    model::{GeoPoint, Photo, PhotoId, SourceKind, TimeSource},
};

const ADAPT_FACTOR: f64 = 8.0;
const JOIN_LIMIT: f64 = 1.5;
const MARGIN: (f64, f64) = (1.2, 1.8);
const MAX_SPEED_KMH: f64 = 900.0;
const MAX_TRAVEL_SPEED_KMH: f64 = 150.0;
const BURST_SECONDS: i64 = 120;
const MAX_OPEN_SESSIONS: usize = 8;
const NEARBY_WINDOW: usize = 20;
const AMBIGUOUS_COST: f64 = 0.25;
const INFER_SECONDS: i64 = 30 * 60;

/// Parameters changed together by the sensitivity control (spec section 8.6).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Parameters {
    pub t0_hours: f64,
    pub d0_km: f64,
    /// Zero turns trip merging off.
    pub trip_gap_hours: f64,
    pub trip_radius_km: f64,
    pub home_radius_km: f64,
}

impl Parameters {
    /// Step 1 gives the fewest groups, 5 the most; 3 is the default.
    pub fn for_sensitivity(step: u8) -> Self {
        let (t0_hours, d0_km, trip_gap_hours, trip_radius_km, home_radius_km) = match step {
            0 | 1 => (12.0, 10.0, 60.0, 150.0, 40.0),
            2 => (8.0, 5.0, 48.0, 100.0, 40.0),
            3 => (4.0, 2.0, 36.0, 50.0, 30.0),
            4 => (2.0, 1.0, 20.0, 25.0, 20.0),
            _ => (1.0, 0.3, 0.0, 0.0, 10.0),
        };
        Self {
            t0_hours,
            d0_km,
            trip_gap_hours,
            trip_radius_km,
            home_radius_km,
        }
    }
}

impl Default for Parameters {
    fn default() -> Self {
        Self::for_sensitivity(3)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClusterKind {
    Suggested,
    Loose,
    NeedsReview,
    NotCamera,
    Screenshots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Reason {
    CloseBoundary,
    FewLocations { located: usize, total: usize },
    WeakTimes,
    VerySmall,
    LongSpan,
    ImpossibleTravel,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cluster {
    pub kind: ClusterKind,
    /// In capture order.
    pub photos: Vec<PhotoId>,
    pub confidence: Confidence,
    pub reasons: Vec<Reason>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Clustering {
    /// Suggested activities in time order, then the trays.
    pub clusters: Vec<Cluster>,
    /// Pairs of cluster indexes the user might want to merge.
    pub merge_suggestions: Vec<(usize, usize)>,
    /// Locations borrowed from neighbours. Never written to files.
    pub inferred_locations: BTreeMap<PhotoId, GeoPoint>,
}

#[derive(Clone, Copy)]
struct Shot<'a> {
    photo: &'a Photo,
    second: i64,
    date: Date,
}

#[derive(Default)]
struct Session<'a> {
    shots: Vec<Shot<'a>>,
    close_boundary: bool,
    impossible: bool,
}

impl<'a> Session<'a> {
    fn start(&self) -> i64 {
        self.shots[0].second
    }

    fn end(&self) -> i64 {
        self.shots[self.shots.len() - 1].second
    }

    fn recent_located(&self) -> impl Iterator<Item = (GeoPoint, i64)> + '_ {
        self.shots
            .iter()
            .rev()
            .filter_map(|s| Some((s.photo.location?, s.second)))
            .take(NEARBY_WINDOW)
    }

    fn first_location(&self) -> Option<GeoPoint> {
        self.shots.iter().find_map(|s| s.photo.location)
    }

    fn last_location(&self) -> Option<GeoPoint> {
        self.shots.iter().rev().find_map(|s| s.photo.location)
    }

    /// The adaptive time allowance, in hours.
    fn time_allowance(&self, t0: f64) -> f64 {
        let start = self.shots.len().saturating_sub(NEARBY_WINDOW + 1);
        let mut gaps: Vec<i64> = self.shots[start..]
            .windows(2)
            .map(|w| w[1].second - w[0].second)
            .collect();
        if gaps.len() < 5 {
            return t0;
        }
        gaps.sort_unstable();
        let median_hours = gaps[gaps.len() / 2] as f64 / 3600.0;
        (ADAPT_FACTOR * median_hours).clamp(0.5 * t0, 2.0 * t0)
    }

    /// Speed of steady, one-direction travel over the last few points.
    fn travel_speed_kmh(&self, min_distance_km: f64) -> Option<f64> {
        let recent: Vec<_> = self.recent_located().take(6).collect();
        if recent.len() < 3 {
            return None;
        }
        let path: f64 = recent.windows(2).map(|w| distance_km(w[0].0, w[1].0)).sum();
        let (newest, oldest) = (recent[0], recent[recent.len() - 1]);
        let net = distance_km(newest.0, oldest.0);
        let hours = (newest.1 - oldest.1) as f64 / 3600.0;
        (hours > 0.0 && net >= min_distance_km && net >= 0.8 * path)
            .then(|| (net / hours).min(MAX_TRAVEL_SPEED_KMH))
    }

    /// `Err` when reaching the shot from this session would be impossible.
    fn cost(&self, shot: Shot, p: &Parameters) -> Result<f64, ()> {
        let last = self.shots[self.shots.len() - 1];
        let hours = (shot.second - last.second).max(0) as f64 / 3600.0;
        let distance = shot.photo.location.and_then(|here| {
            self.recent_located()
                .map(|(there, _)| distance_km(here, there))
                .min_by(f64::total_cmp)
        });
        if let (Some(here), Some(there)) = (shot.photo.location, self.last_location())
            && too_fast(distance_km(here, there), shot.second - last.second)
        {
            return Err(());
        }
        let same_device = shot.photo.device.is_some() && shot.photo.device == last.photo.device;
        if same_device && shot.second - last.second <= BURST_SECONDS {
            return Ok(0.0);
        }
        let allowance_km = self
            .travel_speed_kmh(p.d0_km / 2.0)
            .map_or(p.d0_km, |speed| p.d0_km.max(speed * hours * 1.5));
        Ok(hours / self.time_allowance(p.t0_hours) + distance.map_or(0.0, |d| d / allowance_km))
    }
}

fn too_fast(km: f64, seconds: i64) -> bool {
    km > 5.0 && km / (seconds.max(60) as f64 / 3600.0) > MAX_SPEED_KMH
}

/// `homes` are the user's confirmed home areas; may be empty.
pub fn cluster(photos: &[Photo], homes: &[GeoPoint], p: &Parameters) -> Clustering {
    let mut shots = Vec::new();
    let mut review = Vec::new();
    let mut not_camera = Vec::new();
    let mut screenshots = Vec::new();
    for photo in photos {
        match photo.time {
            _ if photo.kind == SourceKind::Screenshot => screenshots.push(photo),
            _ if !photo.kind.is_from_camera() => not_camera.push(photo),
            Some(time) if time.source.is_reliable() => shots.push(Shot {
                photo,
                second: time.utc.as_second(),
                date: time.local.date(),
            }),
            _ => review.push(photo.id),
        }
    }
    shots.sort_by_key(|s| (s.second, &s.photo.relative_path));

    let (sessions, ambiguous) = build_sessions(&shots, p);
    review.extend(ambiguous);

    let mut result = Clustering::default();
    let groups = build_activities(&sessions, homes, p);
    let mut loose = Vec::new();
    let mut kept: Vec<(usize, Vec<Shot>)> = Vec::new();
    for (index, members) in groups.iter().enumerate() {
        let mut all: Vec<Shot> = members
            .iter()
            .flat_map(|&s| sessions[s].shots.iter().copied())
            .collect();
        all.sort_by_key(|s| (s.second, &s.photo.relative_path));
        if all.len() == 1 {
            loose.push(all[0].photo.id);
            continue;
        }
        let reasons = reasons(&all, members.iter().map(|&s| &sessions[s]));
        let confidence = match reasons.as_slice() {
            [] => Confidence::High,
            [one] if *one != Reason::ImpossibleTravel => Confidence::Medium,
            _ => Confidence::Low,
        };
        result.clusters.push(Cluster {
            kind: ClusterKind::Suggested,
            photos: all.iter().map(|s| s.photo.id).collect(),
            confidence,
            reasons,
        });
        kept.push((index, all));
    }

    // Offer a merge where a missing location is the only thing keeping two groups apart.
    for (i, pair) in kept.windows(2).enumerate() {
        let (before, after) = (&pair[0].1, &pair[1].1);
        let unlocated = |shots: &[Shot]| shots.iter().all(|s| s.photo.location.is_none());
        let gap_hours = (after[0].second - before[before.len() - 1].second) as f64 / 3600.0;
        if (unlocated(before) || unlocated(after)) && (0.0..=p.trip_gap_hours).contains(&gap_hours)
        {
            result.merge_suggestions.push((i, i + 1));
        }
    }

    infer_locations(&sessions, p, &mut result.inferred_locations);

    let in_order = |mut photos: Vec<&Photo>| -> Vec<PhotoId> {
        photos.sort_by_key(|p| (p.time.map(|t| t.utc), &p.relative_path));
        photos.iter().map(|p| p.id).collect()
    };
    for (kind, ids) in [
        (ClusterKind::Loose, loose),
        (ClusterKind::NeedsReview, review),
        (ClusterKind::NotCamera, in_order(not_camera)),
        (ClusterKind::Screenshots, in_order(screenshots)),
    ] {
        if !ids.is_empty() {
            result.clusters.push(Cluster {
                kind,
                photos: ids,
                confidence: Confidence::Low,
                reasons: Vec::new(),
            });
        }
    }
    result
}

/// Level 1. Several sessions may be open at once, so that two people shooting
/// in different places at the same time are kept apart.
fn build_sessions<'a>(shots: &[Shot<'a>], p: &Parameters) -> (Vec<Session<'a>>, Vec<PhotoId>) {
    let mut sessions: Vec<Session> = Vec::new();
    let mut open: Vec<usize> = Vec::new();
    let mut ambiguous = Vec::new();

    for &shot in shots {
        open.retain(|&s| (shot.second - sessions[s].end()) as f64 <= 2.0 * p.t0_hours * 3600.0);

        let mut candidates = Vec::new();
        let mut impossible = false;
        for &s in &open {
            match sessions[s].cost(shot, p) {
                Ok(cost) => candidates.push((cost, s)),
                Err(()) => impossible = true,
            }
        }
        let device = &shot.photo.device;
        candidates.sort_by(|a, b| {
            let other_device = |s: usize| {
                sessions[s]
                    .shots
                    .last()
                    .is_none_or(|l| l.photo.device != *device)
            };
            a.0.total_cmp(&b.0)
                .then_with(|| other_device(a.1).cmp(&other_device(b.1)))
                .then_with(|| a.1.cmp(&b.1))
        });

        // Without a location, two equally good sessions in different places cannot be told apart.
        if shot.photo.location.is_none() && candidates.len() > 1 {
            let (best, second) = (candidates[0], candidates[1]);
            let places = (
                sessions[best.1].last_location(),
                sessions[second.1].last_location(),
            );
            if let (Some(a), Some(b)) = places
                && second.0 <= JOIN_LIMIT
                && second.0 - best.0 < AMBIGUOUS_COST
                && distance_km(a, b) > p.d0_km
            {
                ambiguous.push(shot.photo.id);
                continue;
            }
        }

        match candidates.first() {
            Some(&(cost, s)) if cost <= JOIN_LIMIT => {
                sessions[s].close_boundary |= cost >= MARGIN.0;
                sessions[s].shots.push(shot);
            }
            best => {
                let close = best.filter(|(cost, _)| *cost <= MARGIN.1);
                if let Some(&(_, s)) = close {
                    sessions[s].close_boundary = true;
                }
                // Impossible travel at the same moment is normal for two people;
                // only flag it when one device appears to have done it.
                let conflict = impossible
                    && open.iter().any(|&s| {
                        sessions[s]
                            .shots
                            .last()
                            .is_some_and(|l| l.photo.device == *device)
                    });
                if open.len() == MAX_OPEN_SESSIONS {
                    open.remove(0);
                }
                open.push(sessions.len());
                sessions.push(Session {
                    shots: vec![shot],
                    close_boundary: close.is_some(),
                    impossible: conflict,
                });
            }
        }
    }
    (sessions, ambiguous)
}

/// Level 2. Returns groups of session indexes.
///
/// A trip is a chain of sessions away from home that spans at least two
/// calendar days. Within one day, only sessions at the same place merge.
fn build_activities(sessions: &[Session], homes: &[GeoPoint], p: &Parameters) -> Vec<Vec<usize>> {
    let at_home = |point: GeoPoint| {
        homes
            .iter()
            .any(|h| distance_km(*h, point) <= p.home_radius_km)
    };
    let home_times: BTreeSet<i64> = sessions
        .iter()
        .filter(|s| s.first_location().is_some_and(at_home))
        .map(|s| s.start())
        .collect();

    let mut parent: Vec<usize> = (0..sessions.len()).collect();
    fn root(parent: &mut [usize], mut i: usize) -> usize {
        while parent[i] != i {
            parent[i] = parent[parent[i]];
            i = parent[i];
        }
        i
    }

    // Trip chains: link each away session to the latest compatible earlier one.
    let away = |s: &Session| {
        s.first_location()
            .is_some_and(|l| homes.is_empty() || !at_home(l))
    };
    let mut links = Vec::new();
    let mut chain: Vec<usize> = (0..sessions.len()).collect();
    for (b, session) in sessions.iter().enumerate() {
        if p.trip_gap_hours <= 0.0 || !away(session) {
            continue;
        }
        let here = session.first_location();
        let previous = (0..b).rev().find(|&a| {
            let earlier = &sessions[a];
            let (Some(there), Some(here)) = (earlier.last_location(), here) else {
                return false;
            };
            let gap = session.start() - earlier.end();
            let km = distance_km(there, here);
            away(earlier)
                && gap as f64 <= p.trip_gap_hours * 3600.0
                && !too_fast(km, gap)
                // Overlapping sessions leave no time for a return home in between.
                && (gap < 0
                    || home_times
                        .range(earlier.end()..=session.start())
                        .next()
                        .is_none())
                // With no known home, only nearby sessions count as one trip.
                && (!homes.is_empty() || km <= p.trip_radius_km)
        });
        if let Some(a) = previous {
            links.push((a, b));
            let (ra, rb) = (root(&mut chain, a), root(&mut chain, b));
            chain[rb] = ra;
        }
    }
    let mut chain_dates: BTreeMap<usize, (Date, Date)> = BTreeMap::new();
    for (i, session) in sessions.iter().enumerate() {
        let (first, last) = (
            session.shots[0].date,
            session.shots[session.shots.len() - 1].date,
        );
        let dates = chain_dates
            .entry(root(&mut chain, i))
            .or_insert((first, last));
        *dates = (dates.0.min(first), dates.1.max(last));
    }
    for (a, b) in links {
        let (first, last) = chain_dates[&root(&mut chain, a)];
        if first != last {
            let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
            parent[rb] = ra;
        }
    }

    // Same day, same place.
    for b in 0..sessions.len() {
        for a in (0..b).rev() {
            let (earlier, later) = (&sessions[a], &sessions[b]);
            let gap = later.start() - earlier.end();
            let near = matches!(
                (earlier.last_location(), later.first_location()),
                (Some(x), Some(y)) if distance_km(x, y) <= p.d0_km
            );
            if near
                && gap as f64 <= 2.0 * p.t0_hours * 3600.0
                && earlier.shots[earlier.shots.len() - 1].date == later.shots[0].date
            {
                let (ra, rb) = (root(&mut parent, a), root(&mut parent, b));
                parent[rb] = ra;
                break;
            }
        }
    }

    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..sessions.len() {
        groups.entry(root(&mut parent, i)).or_default().push(i);
    }
    let mut groups: Vec<_> = groups.into_values().collect();
    groups.sort_by_key(|g| (g.iter().map(|&s| sessions[s].start()).min(), g[0]));
    groups
}

fn reasons<'a, 'b: 'a>(
    shots: &[Shot],
    sessions: impl Iterator<Item = &'a Session<'b>>,
) -> Vec<Reason> {
    let mut found = BTreeSet::new();
    for session in sessions {
        if session.close_boundary {
            found.insert(Reason::CloseBoundary);
        }
        if session.impossible {
            found.insert(Reason::ImpossibleTravel);
        }
    }
    let located = shots.iter().filter(|s| s.photo.location.is_some()).count();
    if located * 2 < shots.len() {
        found.insert(Reason::FewLocations {
            located,
            total: shots.len(),
        });
    }
    if shots.iter().any(|s| {
        s.photo
            .time
            .is_some_and(|t| t.source >= TimeSource::FileName)
    }) {
        found.insert(Reason::WeakTimes);
    }
    if shots.len() <= 2 {
        found.insert(Reason::VerySmall);
    }
    let first = shots.iter().map(|s| s.date).min().expect("non-empty group");
    if shots.iter().any(|s| {
        first
            .checked_add(14.days())
            .is_ok_and(|limit| s.date > limit)
    }) {
        found.insert(Reason::LongSpan);
    }
    found.into_iter().collect()
}

fn infer_locations(sessions: &[Session], p: &Parameters, out: &mut BTreeMap<PhotoId, GeoPoint>) {
    for session in sessions {
        let shots = &session.shots;
        let mut before: Option<&Shot> = None;
        for (i, shot) in shots.iter().enumerate() {
            if shot.photo.location.is_some() {
                before = Some(shot);
                continue;
            }
            let after = shots[i + 1..].iter().find(|s| s.photo.location.is_some());
            let (Some(a), Some(b)) = (before, after) else {
                continue;
            };
            let (Some(x), Some(y)) = (a.photo.location, b.photo.location) else {
                continue;
            };
            if b.second - a.second <= INFER_SECONDS && distance_km(x, y) <= p.d0_km {
                let nearest = if shot.second - a.second <= b.second - shot.second {
                    x
                } else {
                    y
                };
                out.insert(shot.photo.id, nearest);
            }
        }
    }
}
