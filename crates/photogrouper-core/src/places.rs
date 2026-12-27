//! Significant places and the home proposal (spec section 8.3).

use std::collections::{BTreeSet, HashMap};

use crate::{geo::distance_km, model::GeoPoint, model::Photo};

const EPS_KM: f64 = 0.2;
const MIN_POINTS: usize = 4;
const MIN_HOME_DAYS: usize = 5;

/// Points closer together than this are treated as one weighted point, so that
/// thousands of photos taken in one spot stay cheap to cluster.
const SNAP_DEGREES: f64 = 0.0002;

/// DBSCAN over coordinates with a grid index. Returns a place index per point,
/// or `None` for noise.
pub fn dbscan(input: &[GeoPoint]) -> Vec<Option<usize>> {
    let mut snapped: HashMap<(i64, i64), usize> = HashMap::new();
    let mut points: Vec<GeoPoint> = Vec::new();
    let mut weights: Vec<usize> = Vec::new();
    let index: Vec<usize> = input
        .iter()
        .map(|p| {
            let key = (
                (p.lat / SNAP_DEGREES).round() as i64,
                (p.lon / SNAP_DEGREES).round() as i64,
            );
            let i = *snapped.entry(key).or_insert_with(|| {
                points.push(*p);
                weights.push(0);
                points.len() - 1
            });
            weights[i] += 1;
            i
        })
        .collect();
    let weight = |ids: &[usize]| ids.iter().map(|&i| weights[i]).sum::<usize>();
    // Cells are at least EPS_KM tall; longitude cells widen away from the equator.
    let lat_step = EPS_KM / 110.0;
    let cell = |p: &GeoPoint| {
        let row = (p.lat / lat_step).floor() as i64;
        let widest = ((row.abs() + 2) as f64 * lat_step).min(89.0).to_radians();
        let col = (p.lon * widest.cos() / lat_step).floor() as i64;
        (row, col)
    };
    let mut grid: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (i, p) in points.iter().enumerate() {
        grid.entry(cell(p)).or_default().push(i);
    }
    let neighbours = |i: usize| -> Vec<usize> {
        let p = points[i];
        let row = cell(&p).0;
        let mut found = Vec::new();
        for r in row - 1..=row + 1 {
            let widest = ((r.abs() + 2) as f64 * lat_step).min(89.0).to_radians();
            let col = (p.lon * widest.cos() / lat_step).floor() as i64;
            for c in col - 1..=col + 1 {
                if let Some(ids) = grid.get(&(r, c)) {
                    found.extend(
                        ids.iter()
                            .copied()
                            .filter(|&j| distance_km(p, points[j]) <= EPS_KM),
                    );
                }
            }
        }
        found
    };

    let mut labels = vec![None; points.len()];
    let mut visited = vec![false; points.len()];
    let mut next = 0;
    for i in 0..points.len() {
        if visited[i] {
            continue;
        }
        visited[i] = true;
        let seeds = neighbours(i);
        if weight(&seeds) < MIN_POINTS {
            continue;
        }
        labels[i] = Some(next);
        let mut queue = seeds;
        while let Some(j) = queue.pop() {
            labels[j].get_or_insert(next);
            if !visited[j] {
                visited[j] = true;
                let more = neighbours(j);
                if weight(&more) >= MIN_POINTS {
                    queue.extend(
                        more.into_iter()
                            .filter(|&k| !visited[k] || labels[k].is_none()),
                    );
                }
            }
        }
        next += 1;
    }
    index.into_iter().map(|i| labels[i]).collect()
}

/// The place photographed on the most distinct days, with that day count.
pub fn propose_home(photos: &[Photo]) -> Option<(GeoPoint, usize)> {
    let located: Vec<_> = photos
        .iter()
        .filter(|p| p.kind.is_from_camera())
        .filter_map(|p| Some((p.location?, p.time?.local.date())))
        .collect();
    let points: Vec<_> = located.iter().map(|(p, _)| *p).collect();

    let mut places: HashMap<usize, (BTreeSet<_>, f64, f64, usize)> = HashMap::new();
    for (label, (point, date)) in dbscan(&points).into_iter().zip(&located) {
        let Some(label) = label else { continue };
        let place = places.entry(label).or_default();
        place.0.insert(*date);
        place.1 += point.lat;
        place.2 += point.lon;
        place.3 += 1;
    }
    places
        .into_iter()
        .max_by_key(|(label, place)| (place.0.len(), place.3, usize::MAX - label))
        .filter(|(_, place)| place.0.len() >= MIN_HOME_DAYS)
        .map(|(_, (days, lat, lon, n))| {
            (
                GeoPoint {
                    lat: lat / n as f64,
                    lon: lon / n as f64,
                },
                days.len(),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_distant_groups_and_marks_noise() {
        let mut points = Vec::new();
        for i in 0..5 {
            points.push(GeoPoint {
                lat: 18.4 + f64::from(i) * 0.0001,
                lon: -66.0,
            });
            points.push(GeoPoint {
                lat: 40.0 + f64::from(i) * 0.0001,
                lon: -74.0,
            });
        }
        points.push(GeoPoint {
            lat: 0.0,
            lon: 10.0,
        });
        let labels = dbscan(&points);
        assert_eq!(labels[0], labels[2]);
        assert_ne!(labels[0], labels[1]);
        assert_eq!(labels[10], None);
    }
}
