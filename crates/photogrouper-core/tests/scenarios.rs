//! The clustering scenarios of spec section 17.3.

use jiff::{civil::DateTime, tz::TimeZone};
use photogrouper_core::{
    cluster::{ClusterKind, Clustering, Confidence, Parameters, cluster},
    model::{CaptureTime, GeoPoint, Photo, SourceKind, TimeSource},
};

const HOME: GeoPoint = GeoPoint {
    lat: 18.40,
    lon: -66.06,
};

/// A point the given number of kilometres north of home.
fn km(north: f64) -> Option<GeoPoint> {
    Some(GeoPoint {
        lat: HOME.lat + north / 111.19,
        lon: HOME.lon,
    })
}

#[derive(Default)]
struct Library(Vec<Photo>);

impl Library {
    fn shot(&mut self, local: &str, offset_hours: i32, at: Option<GeoPoint>, device: &str) {
        let local: DateTime = local.parse().unwrap();
        let as_utc = local
            .to_zoned_datetime(TimeZone::UTC)
            .unwrap()
            .timestamp()
            .as_second();
        let utc = jiff::Timestamp::from_second(as_utc - i64::from(offset_hours) * 3600).unwrap();
        let id = self.0.len() as u32;
        self.0.push(Photo {
            id,
            relative_path: format!("{id:05}.jpg"),
            size_bytes: 1,
            kind: SourceKind::Camera,
            time: Some(CaptureTime {
                local,
                utc,
                source: TimeSource::ExifWithOffset,
                offset_assumed: false,
            }),
            location: at,
            device: Some(device.into()),
            companions: Vec::new(),
            online_only: false,
        });
    }

    /// `count` photos, `every` minutes apart.
    fn burst(&mut self, start: &str, count: u32, every: i64, at: Option<GeoPoint>, device: &str) {
        let start: DateTime = start.parse().unwrap();
        for i in 0..count {
            let t = start
                .checked_add(jiff::Span::new().minutes(i64::from(i) * every))
                .unwrap();
            self.shot(&t.to_string(), -4, at, device);
        }
    }

    fn run(&self) -> Clustering {
        cluster(&self.0, &[HOME], &Parameters::default())
    }
}

fn sizes(result: &Clustering) -> Vec<usize> {
    result
        .clusters
        .iter()
        .filter(|c| c.kind == ClusterKind::Suggested)
        .map(|c| c.photos.len())
        .collect()
}

#[test]
fn s01_camping_weekend_is_one_activity() {
    let mut lib = Library::default();
    lib.burst("2025-06-13T17:00:00", 10, 15, km(80.0), "phone");
    lib.burst("2025-06-14T09:00:00", 10, 30, km(80.8), "phone");
    lib.burst("2025-06-15T10:00:00", 10, 10, km(80.3), "phone");
    assert_eq!(sizes(&lib.run()), [30]);
}

#[test]
fn s02_touring_vacation_is_one_activity() {
    let mut lib = Library::default();
    for day in 0..10 {
        let city = km(500.0 + f64::from(day / 3) * 200.0);
        lib.burst(
            &format!("2025-07-{:02}T10:00:00", day + 1),
            6,
            20,
            city,
            "phone",
        );
        lib.burst(
            &format!("2025-07-{:02}T19:00:00", day + 1),
            4,
            10,
            city,
            "phone",
        );
    }
    assert_eq!(sizes(&lib.run()), [100]);
}

#[test]
fn s03_game_and_dinner_far_apart_are_two() {
    let mut lib = Library::default();
    lib.burst("2025-06-21T09:00:00", 10, 12, km(35.0), "phone");
    lib.burst("2025-06-21T17:00:00", 8, 30, km(75.0), "phone");
    assert_eq!(sizes(&lib.run()), [10, 8]);
}

#[test]
fn s04_same_park_on_two_weekends_is_two() {
    let mut lib = Library::default();
    lib.burst("2025-05-03T10:00:00", 10, 5, km(45.0), "phone");
    lib.burst("2025-05-10T10:00:00", 10, 5, km(45.0), "phone");
    assert_eq!(sizes(&lib.run()), [10, 10]);
}

#[test]
fn s05_two_evenings_at_home_are_two() {
    let mut lib = Library::default();
    lib.burst("2025-05-03T19:00:00", 5, 5, km(0.0), "phone");
    lib.burst("2025-05-04T19:00:00", 5, 5, km(0.0), "phone");
    assert_eq!(sizes(&lib.run()), [5, 5]);
}

#[test]
fn s06_two_phones_far_apart_at_once_are_not_mixed() {
    let mut lib = Library::default();
    for i in 0..10 {
        lib.shot(&format!("2025-08-02T10:{:02}:00", i * 4), -4, km(60.0), "a");
        lib.shot(
            &format!("2025-08-02T10:{:02}:00", i * 4 + 2),
            -4,
            km(160.0),
            "b",
        );
    }
    let result = lib.run();
    assert_eq!(sizes(&result), [10, 10]);
    for c in &result.clusters {
        let devices: std::collections::BTreeSet<_> = c
            .photos
            .iter()
            .map(|&id| lib.0[id as usize].device.clone())
            .collect();
        assert_eq!(devices.len(), 1);
    }
}

#[test]
fn s07_all_day_hike_is_one() {
    let mut lib = Library::default();
    for i in 0..31u32 {
        let t = format!("2025-09-06T{:02}:{:02}:00", 8 + i / 3, (i % 3) * 20);
        lib.shot(&t, -4, km(50.0 + f64::from(i) * 0.5), "phone");
    }
    assert_eq!(sizes(&lib.run()), [31]);
}

#[test]
fn s08_camera_without_gps_joins_the_phone_event() {
    let mut lib = Library::default();
    lib.burst("2025-10-04T14:00:00", 10, 10, km(20.0), "phone");
    lib.burst("2025-10-04T14:05:00", 9, 10, None, "camera");
    let result = lib.run();
    assert_eq!(sizes(&result), [19]);
    assert!(!result.inferred_locations.is_empty());
}

#[test]
fn s09_long_haul_flight_keeps_one_trip_in_order() {
    let mut lib = Library::default();
    for i in 0..5 {
        lib.shot(&format!("2025-03-01T08:{i:02}:00"), -4, km(100.0), "phone");
    }
    // Ten hours later, far away and five time zones ahead.
    let far = Some(GeoPoint {
        lat: 40.4,
        lon: -3.7,
    });
    for i in 0..5 {
        lib.shot(&format!("2025-03-01T23:{i:02}:00"), 1, far, "phone");
        lib.shot(&format!("2025-03-02T10:{i:02}:00"), 1, far, "phone");
    }
    let result = lib.run();
    assert_eq!(sizes(&result), [15]);
    assert_eq!(result.clusters[0].photos[..5], [0, 1, 2, 3, 4]);
}

#[test]
fn s10_without_gps_time_groups_have_at_most_medium_confidence() {
    let mut lib = Library::default();
    lib.burst("2025-04-05T10:00:00", 10, 5, None, "camera");
    lib.burst("2025-04-12T10:00:00", 10, 5, None, "camera");
    let result = lib.run();
    assert_eq!(sizes(&result), [10, 10]);
    assert!(
        result
            .clusters
            .iter()
            .all(|c| c.confidence <= Confidence::Medium)
    );
}

#[test]
fn every_photo_appears_exactly_once_and_results_repeat() {
    let mut lib = Library::default();
    lib.burst("2025-04-05T10:00:00", 10, 5, km(5.0), "a");
    lib.burst("2025-04-05T10:02:00", 5, 90, None, "b");
    lib.shot("2025-08-01T10:00:00", -4, None, "a");
    lib.0[3].time = None;
    lib.0[4].kind = SourceKind::Screenshot;
    for step in 1..=5 {
        let params = Parameters::for_sensitivity(step);
        let result = cluster(&lib.0, &[HOME], &params);
        let mut ids: Vec<_> = result
            .clusters
            .iter()
            .flat_map(|c| c.photos.clone())
            .collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..lib.0.len() as u32).collect::<Vec<_>>());
        let mut reversed = lib.0.clone();
        reversed.reverse();
        assert_eq!(
            cluster(&reversed, &[HOME], &params).clusters.len(),
            result.clusters.len()
        );
    }
}

/// Regression: looking for a return home between two sessions that overlap
/// in time used to panic.
#[test]
fn overlapping_sessions_a_few_kilometres_apart_do_not_panic() {
    let mut lib = Library::default();
    // The check is only made when some photos were taken at home.
    lib.burst("2025-07-01T10:00:00", 2, 5, km(0.0), "a");
    for i in 0..10 {
        let minute = i * 4;
        lib.shot(&format!("2025-08-02T10:{minute:02}:00"), -4, km(60.0), "a");
        lib.shot(
            &format!("2025-08-02T10:{:02}:00", minute + 2),
            -4,
            km(64.5),
            "b",
        );
    }
    let total: usize = sizes(&lib.run()).iter().sum();
    assert_eq!(total, 22);
}
