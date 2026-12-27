//! Offline place names for suggested group names (spec section 9.6). The data
//! is GeoNames, CC BY 4.0; see `data/NOTICE.md`.

use std::{collections::HashMap, sync::OnceLock};

use photogrouper_core::{
    cluster::Parameters,
    geo::distance_km,
    model::{GeoPoint, Photo},
    naming::{Naming, date_span},
};

/// Further than this from any town, a photo gets no place name.
const MAX_DISTANCE_KM: f64 = 50.0;

struct Town {
    at: GeoPoint,
    name: &'static str,
    /// Roughly how far from its centre people still use the name.
    reach_km: f64,
}

/// Towns bucketed into one-degree cells.
struct Towns(HashMap<(i16, i16), Vec<Town>>);

fn cell(lat: f64, lon: f64) -> (i16, i16) {
    (lat.floor() as i16, lon.floor() as i16)
}

fn towns() -> &'static Towns {
    static TOWNS: OnceLock<Towns> = OnceLock::new();
    TOWNS.get_or_init(|| {
        let mut cells: HashMap<_, Vec<Town>> = HashMap::new();
        for line in include_str!("../data/cities.tsv").lines() {
            let mut fields = line.split('\t');
            let (Some(lat), Some(lon), Some(name)) = (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            let people: f64 = fields.next().and_then(|p| p.parse().ok()).unwrap_or(0.0);
            let (Ok(lat), Ok(lon)) = (lat.parse(), lon.parse()) else {
                continue;
            };
            cells.entry(cell(lat, lon)).or_default().push(Town {
                at: GeoPoint { lat, lon },
                name,
                reach_km: (people.sqrt() / 80.0).max(1.0),
            });
        }
        Towns(cells)
    })
}

/// The town a photo would most likely be named after: the closest once each
/// town's size is allowed for, so a city wins over one of its neighbourhoods.
pub fn nearest(point: GeoPoint) -> Option<&'static str> {
    let (row, column) = cell(point.lat, point.lon);
    // A degree of longitude shrinks towards the poles.
    let width = 111.0 * point.lat.to_radians().cos();
    let reach = (MAX_DISTANCE_KM / width.max(1.0)).ceil().min(180.0) as i16;
    let mut best: Option<(f64, &'static str)> = None;
    for lat in row - 1..=row + 1 {
        for lon in column - reach..=column + reach {
            // Wrap around the date line.
            let lon = (lon + 180).rem_euclid(360) - 180;
            for town in towns().0.get(&(lat, lon)).into_iter().flatten() {
                let km = distance_km(point, town.at);
                // The extra distance keeps a village's marker from beating everything.
                let score = (km + 1.5) / town.reach_km;
                if km <= MAX_DISTANCE_KM && best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, town.name));
                }
            }
        }
    }
    best.map(|(_, name)| name)
}

/// The most frequent place among a group's photos, as "Trip to …" when the
/// group covers several days away from every home. `places` is indexed by
/// photo ID.
pub fn suggest_name(
    photos: &[&Photo],
    places: &[Option<&'static str>],
    homes: &[GeoPoint],
) -> Option<String> {
    let mut counts: HashMap<&str, (usize, usize)> = HashMap::new();
    for (order, photo) in photos.iter().enumerate() {
        if let Some(name) = places.get(photo.id as usize).copied().flatten() {
            counts.entry(name).or_insert((0, order)).0 += 1;
        }
    }
    // Ties go to the place visited first.
    let (name, _) = counts
        .into_iter()
        .max_by_key(|&(_, (count, first))| (count, std::cmp::Reverse(first)))?;

    let span = date_span(photos.iter().copied(), &Naming::default());
    let several_days = span.is_some_and(|(first, last)| first != last);
    let radius = Parameters::default().home_radius_km;
    let away = !homes.is_empty()
        && photos
            .iter()
            .filter_map(|p| p.location)
            .all(|at| homes.iter().all(|&home| distance_km(home, at) > radius));
    Some(if several_days && away {
        format!("Trip to {name}")
    } else {
        name.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(lat: f64, lon: f64) -> GeoPoint {
        GeoPoint { lat, lon }
    }

    #[test]
    fn finds_towns_and_leaves_open_sea_unnamed() {
        assert_eq!(nearest(at(18.4663, -66.1057)), Some("San Juan"));
        assert_eq!(nearest(at(48.8566, 2.3522)), Some("Paris"));
        // Closer to a small neighbourhood's marker than to the city's.
        assert_eq!(nearest(at(18.4163, -66.0640)), Some("San Juan"));
        // A small town on its own keeps its name.
        assert_eq!(nearest(at(18.3000, -65.3000)), Some("Culebra"));
        assert_eq!(nearest(at(30.0, -45.0)), None);
    }
}
