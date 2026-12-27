//! Effective capture time (spec section 7.3).

use jiff::{Timestamp, ToSpan, civil::DateTime, tz::TimeZone};

use crate::model::{CaptureTime, TimeSource};

pub struct TimeInputs<'a> {
    pub exif_local: Option<DateTime>,
    pub exif_offset_seconds: Option<i32>,
    pub gps_utc: Option<Timestamp>,
    pub file_name: &'a str,
    pub modified: Option<Timestamp>,
    pub created: Option<Timestamp>,
    /// Zone at the photo's coordinates, if it has any.
    pub location_zone: Option<TimeZone>,
    /// The computer's zone, used when nothing better exists.
    pub default_zone: TimeZone,
    pub now: Timestamp,
}

pub fn resolve(i: &TimeInputs) -> Option<CaptureTime> {
    let plausible = |local: DateTime| {
        let latest = i
            .now
            .to_zoned_datetime(TimeZone::UTC)
            .datetime()
            .checked_add(1.day());
        local.year() >= 1990 && latest.is_ok_and(|latest| local <= latest)
    };

    if let Some(local) = i.exif_local.filter(|l| plausible(*l)) {
        if let Some(offset) = i.exif_offset_seconds
            && let Some(utc) = utc_with_offset(local, offset)
        {
            return Some(time(local, utc, TimeSource::ExifWithOffset, false));
        }
        if let Some(utc) = i.gps_utc.filter(|gps| gps_agrees(local, *gps)) {
            return Some(time(local, utc, TimeSource::ExifWithOffset, false));
        }
        return in_zone(i, local, TimeSource::ExifLocal);
    }

    if let Some((local, is_utc)) = from_file_name(i.file_name).filter(|(l, _)| plausible(*l)) {
        if is_utc {
            let utc = local.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp();
            let zone = i
                .location_zone
                .clone()
                .unwrap_or_else(|| i.default_zone.clone());
            let shown = utc.to_zoned_datetime(zone).datetime();
            return Some(time(
                shown,
                utc,
                TimeSource::FileName,
                i.location_zone.is_none(),
            ));
        }
        return in_zone(i, local, TimeSource::FileName);
    }

    [
        (i.modified, TimeSource::FileModified),
        (i.created, TimeSource::FileCreated),
    ]
    .into_iter()
    .filter_map(|(stamp, source)| Some((stamp?, source)))
    .map(|(utc, source)| {
        time(
            utc.to_zoned_datetime(i.default_zone.clone()).datetime(),
            utc,
            source,
            true,
        )
    })
    .find(|t| plausible(t.local))
}

fn time(local: DateTime, utc: Timestamp, source: TimeSource, offset_assumed: bool) -> CaptureTime {
    CaptureTime {
        local,
        utc,
        source,
        offset_assumed,
    }
}

fn in_zone(i: &TimeInputs, local: DateTime, source: TimeSource) -> Option<CaptureTime> {
    let zone = i
        .location_zone
        .clone()
        .unwrap_or_else(|| i.default_zone.clone());
    let utc = local.to_zoned_datetime(zone).ok()?.timestamp();
    Some(time(local, utc, source, i.location_zone.is_none()))
}

pub fn utc_with_offset(local: DateTime, offset_seconds: i32) -> Option<Timestamp> {
    let as_utc = local.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp();
    Timestamp::from_second(as_utc.as_second() - i64::from(offset_seconds)).ok()
}

/// GPS time confirms local time when they differ by a real-world UTC offset.
fn gps_agrees(local: DateTime, gps: Timestamp) -> bool {
    let Ok(as_utc) = local.to_zoned_datetime(TimeZone::UTC) else {
        return false;
    };
    let diff = as_utc.timestamp().as_second() - gps.as_second();
    let residual = diff.rem_euclid(900);
    (-12 * 3600..=14 * 3600).contains(&diff) && residual.min(900 - residual) <= 120
}

/// Parses names such as `IMG_20240315_142233` or `Screenshot_2024-03-15-14-22-33`.
/// The flag is true when the name is known to hold UTC (Pixel `PXL_` files).
pub fn from_file_name(name: &str) -> Option<(DateTime, bool)> {
    let bytes = name.as_bytes();
    for start in 0..bytes.len() {
        if start > 0 && bytes[start - 1].is_ascii_digit() {
            continue;
        }
        let mut pos = start;
        let Some(year) = digits(bytes, &mut pos, 4) else {
            continue;
        };
        if !(1990..=2099).contains(&year) {
            continue;
        }
        let dashed = bytes.get(pos) == Some(&b'-');
        pos += usize::from(dashed);
        let Some(month) = digits(bytes, &mut pos, 2) else {
            continue;
        };
        if dashed {
            if bytes.get(pos) != Some(&b'-') {
                continue;
            }
            pos += 1;
        }
        let Some(day) = digits(bytes, &mut pos, 2) else {
            continue;
        };

        // A clock time is optional; date-only names are placed at noon.
        let clock = read_clock(bytes, pos);
        if clock.is_none() && bytes.get(pos).is_some_and(u8::is_ascii_digit) {
            continue;
        }
        let (hour, minute, second) = clock.unwrap_or((12, 0, 0));
        if let Ok(value) =
            DateTime::new(year as i16, month as i8, day as i8, hour, minute, second, 0)
        {
            let is_utc = name.starts_with("PXL_") && clock.is_some();
            return Some((value, is_utc));
        }
    }
    None
}

fn read_clock(bytes: &[u8], mut pos: usize) -> Option<(i8, i8, i8)> {
    let separator = |b: Option<&u8>| matches!(b, Some(b'_' | b'-' | b'.' | b' '));
    if !separator(bytes.get(pos)) {
        return None;
    }
    pos += 1;
    let hour = digits(bytes, &mut pos, 2)?;
    pos += usize::from(separator(bytes.get(pos)));
    let minute = digits(bytes, &mut pos, 2)?;
    pos += usize::from(separator(bytes.get(pos)));
    let second = digits(bytes, &mut pos, 2)?;
    (hour < 24 && minute < 60 && second < 60).then_some((hour as i8, minute as i8, second as i8))
}

fn digits(bytes: &[u8], pos: &mut usize, count: usize) -> Option<u32> {
    let slice = bytes.get(*pos..*pos + count)?;
    let value = slice.iter().try_fold(0, |acc, b| {
        b.is_ascii_digit().then(|| acc * 10 + u32::from(b - b'0'))
    })?;
    *pos += count;
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::datetime;

    fn inputs(file_name: &str) -> TimeInputs<'_> {
        TimeInputs {
            exif_local: None,
            exif_offset_seconds: None,
            gps_utc: None,
            file_name,
            modified: Some("2025-05-05T10:00:00Z".parse().unwrap()),
            created: None,
            location_zone: None,
            default_zone: TimeZone::UTC,
            now: "2026-12-24T00:00:00Z".parse().unwrap(),
        }
    }

    #[test]
    fn exif_offset_wins() {
        let mut i = inputs("IMG_20200101_000000.jpg");
        i.exif_local = Some(datetime(2024, 3, 15, 14, 0, 0, 0));
        i.exif_offset_seconds = Some(-4 * 3600);
        let t = resolve(&i).unwrap();
        assert_eq!(t.source, TimeSource::ExifWithOffset);
        assert_eq!(t.utc.to_string(), "2024-03-15T18:00:00Z");
    }

    #[test]
    fn gps_time_supplies_the_offset() {
        let mut i = inputs("a.jpg");
        i.exif_local = Some(datetime(2024, 3, 15, 14, 0, 30, 0));
        i.gps_utc = Some("2024-03-15T18:00:00Z".parse().unwrap());
        assert_eq!(resolve(&i).unwrap().source, TimeSource::ExifWithOffset);
    }

    #[test]
    fn local_exif_uses_the_zone_at_the_location() {
        let mut i = inputs("a.jpg");
        i.exif_local = Some(datetime(2024, 1, 15, 12, 0, 0, 0));
        i.location_zone = Some(TimeZone::get("America/New_York").unwrap());
        let t = resolve(&i).unwrap();
        assert_eq!(t.utc.to_string(), "2024-01-15T17:00:00Z");
        assert!(!t.offset_assumed);
    }

    #[test]
    fn file_name_then_file_time() {
        let t = resolve(&inputs("Screenshot_2024-03-15-14-22-33.png")).unwrap();
        assert_eq!(t.local, datetime(2024, 3, 15, 14, 22, 33, 0));
        let t = resolve(&inputs("holiday.jpg")).unwrap();
        assert_eq!(t.source, TimeSource::FileModified);
    }

    #[test]
    fn implausible_dates_are_ignored() {
        let mut i = inputs("a.jpg");
        i.exif_local = Some(datetime(1970, 1, 1, 0, 0, 0, 0));
        assert_eq!(resolve(&i).unwrap().source, TimeSource::FileModified);
    }

    #[test]
    fn file_name_patterns() {
        let parse = |n| from_file_name(n).map(|(d, utc)| (d.to_string(), utc));
        assert_eq!(
            parse("IMG_20240315_142233.jpg"),
            Some(("2024-03-15T14:22:33".into(), false))
        );
        assert_eq!(
            parse("PXL_20240315_142233123.jpg"),
            Some(("2024-03-15T14:22:33".into(), true))
        );
        assert_eq!(
            parse("IMG-20240315-WA0007.jpg"),
            Some(("2024-03-15T12:00:00".into(), false))
        );
        assert_eq!(parse("DSC_0042.jpg"), None);
        assert_eq!(parse("123456789012.jpg"), None);
    }
}
