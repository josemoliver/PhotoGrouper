//! Folder names and date prefixes (spec sections 9.6 and 9.6.1).

use std::collections::BTreeSet;

use jiff::civil::{Date, DateTime};
use serde::{Deserialize, Serialize};

use crate::model::Photo;

/// Longest folder name, in characters, before the date prefix.
const MAX_NAME: usize = 80;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RangeStyle {
    #[default]
    Short,
    Full,
    StartOnly,
}

/// Which folders sit above each group's own folder.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Layout {
    #[default]
    YearFolder,
    Folder,
    YearMonthFolder,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Naming {
    pub layout: Layout,
    pub date_prefix: bool,
    pub range: RangeStyle,
    /// Photos before this hour count toward the previous day; 0 turns it off.
    pub day_starts_at: u8,
}

impl Default for Naming {
    fn default() -> Self {
        Self {
            layout: Layout::YearFolder,
            date_prefix: true,
            range: RangeStyle::Short,
            day_starts_at: 4,
        }
    }
}

/// The first and last day the photos cover. `None` if no time is reliable.
pub fn date_span<'a>(
    photos: impl Iterator<Item = &'a Photo>,
    naming: &Naming,
) -> Option<(Date, Date)> {
    let times: Vec<DateTime> = photos
        .filter_map(|p| p.time.filter(|t| t.source.is_reliable()))
        .map(|t| t.local)
        .collect();
    let dates: BTreeSet<Date> = times.iter().map(|t| t.date()).collect();
    let days: BTreeSet<Date> = times
        .iter()
        .map(|t| match t.date().yesterday() {
            Ok(before) if (t.hour() as u8) < naming.day_starts_at && dates.contains(&before) => {
                before
            }
            _ => t.date(),
        })
        .collect();
    Some((*days.first()?, *days.last()?))
}

pub fn prefix((first, last): (Date, Date), style: RangeStyle) -> String {
    if first == last || style == RangeStyle::StartOnly {
        first.to_string()
    } else if style == RangeStyle::Short && first.year() == last.year() {
        format!("{first}_to_{:02}-{:02}", last.month(), last.day())
    } else {
        format!("{first}_to_{last}")
    }
}

/// Makes a single, valid Windows folder name out of what the user typed.
pub fn sanitize(name: &str) -> String {
    let replaced: String = name
        .chars()
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*' => '-',
            c if c.is_control() => '-',
            c => c,
        })
        .take(MAX_NAME)
        .collect();
    let trimmed = replaced.trim().trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "Untitled".into();
    }
    let stem = trimmed.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_ascii_uppercase();
    let reserved = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (upper.len() == 4
            && (upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.ends_with(|c: char| c.is_ascii_digit()));
    if reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// The path the layout asks for, `/`-separated. Year and month are the first
/// day's; with no reliable date there is neither.
pub fn folder_path(name: Option<&str>, span: Option<(Date, Date)>, naming: &Naming) -> String {
    let name = sanitize(name.unwrap_or("Untitled"));
    let Some(span) = span else {
        return name;
    };
    let folder = if naming.date_prefix {
        format!("{} {name}", prefix(span, naming.range))
    } else {
        name
    };
    let first = span.0;
    match naming.layout {
        Layout::YearFolder => format!("{}/{folder}", first.year()),
        Layout::Folder => folder,
        Layout::YearMonthFolder => format!("{}/{:02}/{folder}", first.year(), first.month()),
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;
    use crate::model::{CaptureTime, SourceKind, TimeSource};

    fn photo(local: &str) -> Photo {
        let local: DateTime = local.parse().unwrap();
        Photo {
            id: 0,
            relative_path: "a.jpg".into(),
            size_bytes: 1,
            kind: SourceKind::Camera,
            time: Some(CaptureTime {
                local,
                utc: jiff::Timestamp::UNIX_EPOCH,
                source: TimeSource::ExifLocal,
                offset_assumed: true,
            }),
            location: None,
            device: None,
            companions: Vec::new(),
            online_only: false,
        }
    }

    #[test]
    fn prefixes_match_the_spec_table() {
        let same = (date(2026, 12, 24), date(2026, 12, 27));
        let across = (date(2026, 12, 30), date(2027, 1, 2));
        assert_eq!(prefix(same, RangeStyle::Short), "2026-12-24_to_12-27");
        assert_eq!(prefix(same, RangeStyle::Full), "2026-12-24_to_2026-12-27");
        assert_eq!(prefix(same, RangeStyle::StartOnly), "2026-12-24");
        assert_eq!(
            prefix(across, RangeStyle::Short),
            "2026-12-30_to_2027-01-02"
        );
        assert_eq!(prefix(across, RangeStyle::StartOnly), "2026-12-30");
    }

    #[test]
    fn a_party_past_midnight_is_one_day() {
        let photos = [photo("2026-12-24T23:00:00"), photo("2026-12-25T00:30:00")];
        let naming = Naming::default();
        assert_eq!(
            folder_path(
                Some("Christmas Eve"),
                date_span(photos.iter(), &naming),
                &naming
            ),
            "2026/2026-12-24 Christmas Eve"
        );
        let off = Naming {
            day_starts_at: 0,
            ..naming
        };
        assert_eq!(
            date_span(photos.iter(), &off),
            Some((date(2026, 12, 24), date(2026, 12, 25)))
        );
        // Alone, an early photo keeps its own date.
        assert_eq!(
            date_span(photos[1..].iter(), &naming),
            Some((date(2026, 12, 25), date(2026, 12, 25)))
        );
    }

    #[test]
    fn unreliable_dates_give_no_prefix() {
        let mut p = photo("2026-12-24T10:00:00");
        p.time.as_mut().unwrap().source = TimeSource::FileModified;
        let naming = Naming::default();
        assert_eq!(date_span([p].iter(), &naming), None);
        assert_eq!(folder_path(Some("Trip"), None, &naming), "Trip");
    }

    #[test]
    fn layouts_choose_the_folders_above() {
        let span = Some((date(2026, 6, 30), date(2026, 7, 1)));
        let path = |layout, date_prefix| {
            let naming = Naming {
                layout,
                date_prefix,
                ..Naming::default()
            };
            folder_path(Some("Trip"), span, &naming)
        };
        assert_eq!(
            path(Layout::YearFolder, true),
            "2026/2026-06-30_to_07-01 Trip"
        );
        assert_eq!(path(Layout::Folder, true), "2026-06-30_to_07-01 Trip");
        assert_eq!(
            path(Layout::YearMonthFolder, true),
            "2026/06/2026-06-30_to_07-01 Trip"
        );
        assert_eq!(path(Layout::YearMonthFolder, false), "2026/06/Trip");
        assert_eq!(path(Layout::Folder, false), "Trip");
    }

    #[test]
    fn names_are_made_safe() {
        assert_eq!(sanitize("a/b: c?"), "a-b- c-");
        assert_eq!(sanitize(".."), "Untitled");
        assert_eq!(sanitize(" Beach day. "), "Beach day");
        assert_eq!(sanitize("con"), "_con");
        assert_eq!(sanitize("COM1.old"), "_COM1.old");
        assert_eq!(sanitize("Comet"), "Comet");
    }
}
