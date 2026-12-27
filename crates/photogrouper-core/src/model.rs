use jiff::{Timestamp, civil::DateTime};
use serde::{Deserialize, Serialize};

pub type PhotoId = u32;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GeoPoint {
    pub lat: f64,
    pub lon: f64,
}

impl GeoPoint {
    /// `None` for coordinates that are out of range or exactly (0, 0).
    pub fn new(lat: f64, lon: f64) -> Option<Self> {
        let in_range = (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
        (in_range && !(lat == 0.0 && lon == 0.0)).then_some(Self { lat, lon })
    }
}

/// Where a capture time came from, best first (spec section 7.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TimeSource {
    ExifWithOffset,
    ExifLocal,
    FileName,
    FileModified,
    FileCreated,
}

impl TimeSource {
    /// File system times are too weak to place a photo automatically.
    pub fn is_reliable(self) -> bool {
        self <= Self::FileName
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CaptureTime {
    /// Wall-clock time, used for display and folder names.
    pub local: DateTime,
    /// Used for ordering and gaps.
    pub utc: Timestamp,
    pub source: TimeSource,
    pub offset_assumed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SourceKind {
    Camera,
    Screenshot,
    Received,
    Unknown,
}

impl SourceKind {
    pub fn is_from_camera(self) -> bool {
        matches!(self, Self::Camera | Self::Unknown)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Photo {
    pub id: PhotoId,
    pub relative_path: String,
    pub size_bytes: u64,
    pub kind: SourceKind,
    pub time: Option<CaptureTime>,
    pub location: Option<GeoPoint>,
    pub device: Option<String>,
    pub companions: Vec<String>,
    pub online_only: bool,
}
