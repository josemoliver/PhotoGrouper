//! Read-only metadata extraction (spec section 7).

use std::{
    fs::File,
    io::{self, Read},
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
};

use jiff::{Timestamp, civil::DateTime};
use nom_exif::{
    EntryValue, Error, Exif, ExifTag, MediaKind, MediaParser, MediaSource, TrackInfo, TrackInfoTag,
};
use photogrouper_core::{companion::is_video, model::GeoPoint};

#[derive(Debug, Default, Clone, PartialEq)]
pub struct RawMetadata {
    pub local: Option<DateTime>,
    pub offset_seconds: Option<i32>,
    pub gps_utc: Option<Timestamp>,
    pub location: Option<GeoPoint>,
    pub device: Option<String>,
    pub dimensions: Option<(u32, u32)>,
    /// A video's recording instant when the file gives no local offset.
    pub video_utc: Option<Timestamp>,
    /// The EXIF user comment reads "Screenshot".
    pub marked_screenshot: bool,
}

/// A file with no EXIF is not an error. A damaged or unrecognised one is.
pub fn read(parser: &mut MediaParser, path: &Path) -> Result<RawMetadata, String> {
    if is_video(&path.to_string_lossy()) {
        return read_video(parser, path);
    }
    let png = png_dimensions(path).map_err(|e| e.to_string())?;
    // A panic on one malformed file must not end the scan.
    let exif = catch_unwind(AssertUnwindSafe(|| parse(parser, path)));
    let mut raw = match exif {
        Ok(Ok(Some(exif))) => extract(&exif),
        Ok(Ok(None)) => RawMetadata::default(),
        Ok(Err(Error::ExifNotFound)) => RawMetadata::default(),
        Ok(Err(_)) if png.is_some() => RawMetadata::default(),
        Ok(Err(error)) => return Err(error.to_string()),
        Err(_) => {
            *parser = MediaParser::new();
            return Err("the metadata reader failed on this file".into());
        }
    };
    raw.dimensions = raw.dimensions.or(png);
    Ok(raw)
}

fn parse(parser: &mut MediaParser, path: &Path) -> Result<Option<Exif>, Error> {
    let source = MediaSource::open(path)?;
    if !matches!(source.kind(), MediaKind::Image) {
        return Err(Error::UnsupportedFormat);
    }
    Ok(Some(parser.parse_exif(source)?.into()))
}

fn read_video(parser: &mut MediaParser, path: &Path) -> Result<RawMetadata, String> {
    let info = catch_unwind(AssertUnwindSafe(|| {
        parser.parse_track(MediaSource::open(path)?)
    }));
    match info {
        Ok(Ok(info)) => Ok(extract_video(&info)),
        Ok(Err(Error::TrackNotFound)) => Ok(RawMetadata::default()),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => {
            *parser = MediaParser::new();
            Err("the metadata reader failed on this file".into())
        }
    }
}

fn extract_video(info: &TrackInfo) -> RawMetadata {
    let text = |tag| {
        info.get(tag)
            .and_then(EntryValue::as_str)
            .map(clean)
            .filter(|s| !s.is_empty())
    };
    let device = match (text(TrackInfoTag::Make), text(TrackInfoTag::Model)) {
        (Some(make), Some(model)) if !model.starts_with(&make) => Some(format!("{make} {model}")),
        (make, model) => model.or(make),
    };
    let location = info
        .gps_info()
        .and_then(|gps| GeoPoint::new(gps.latitude_decimal()?, gps.longitude_decimal()?));
    let mut raw = RawMetadata {
        location,
        device,
        ..Default::default()
    };
    // The movie header holds UTC. iPhones add the local time with its offset.
    if let Some(time) = info
        .get(TrackInfoTag::CreateDate)
        .and_then(EntryValue::as_datetime)
        .and_then(|t| t.aware())
    {
        let offset = time.offset().local_minus_utc();
        if offset == 0 {
            raw.video_utc = Timestamp::from_second(time.timestamp()).ok();
        } else {
            raw.local = time
                .naive_local()
                .to_string()
                .replace(' ', "T")
                .parse()
                .ok();
            raw.offset_seconds = Some(offset);
        }
    }
    raw
}

fn extract(exif: &Exif) -> RawMetadata {
    let text = |tag| exif.get(tag).and_then(EntryValue::as_str).map(clean);
    let number = |tag| {
        exif.get(tag)
            .and_then(EntryValue::try_as_integer)
            .and_then(|v| u32::try_from(v).ok())
    };

    let make = text(ExifTag::Make).filter(|s| !s.is_empty());
    let model = text(ExifTag::Model).filter(|s| !s.is_empty());
    let device = match (make, model) {
        (Some(make), Some(model)) if !model.starts_with(&make) => Some(format!("{make} {model}")),
        (make, model) => model.or(make),
    };
    let location = exif
        .gps_info()
        .and_then(|gps| GeoPoint::new(gps.latitude_decimal()?, gps.longitude_decimal()?));
    let dimensions = number(ExifTag::ExifImageWidth)
        .zip(number(ExifTag::ExifImageHeight))
        .or_else(|| number(ExifTag::ImageWidth).zip(number(ExifTag::ImageHeight)));

    RawMetadata {
        local: exif.get(ExifTag::DateTimeOriginal).and_then(local_time),
        offset_seconds: text(ExifTag::OffsetTimeOriginal)
            .as_deref()
            .and_then(parse_offset),
        gps_utc: gps_time(exif),
        location,
        device,
        dimensions,
        video_utc: None,
        marked_screenshot: exif.get(ExifTag::UserComment).is_some_and(says_screenshot),
    }
}

fn clean(s: &str) -> String {
    s.trim_matches(|c: char| c == '\0' || c.is_whitespace())
        .to_string()
}

/// A user comment is usually raw bytes: an eight-byte character set name, then
/// the text, which may be UTF-16.
fn says_screenshot(value: &EntryValue) -> bool {
    let text = match (value.as_str(), value.as_undefined()) {
        (Some(text), _) => text.to_string(),
        (None, Some(bytes)) => {
            let body = bytes.get(8..).unwrap_or_default();
            // Dropping the zero bytes reads UTF-16 in either byte order.
            body.iter()
                .filter(|&&b| b != 0)
                .map(|&b| char::from(b))
                .collect()
        }
        (None, None) => return false,
    };
    clean(&text).eq_ignore_ascii_case("screenshot")
}

fn local_time(value: &EntryValue) -> Option<DateTime> {
    if let Some(parsed) = value.as_datetime() {
        return parsed
            .into_naive()
            .format("%Y-%m-%dT%H:%M:%S")
            .to_string()
            .parse()
            .ok();
    }
    DateTime::strptime("%Y:%m:%d %H:%M:%S", clean(value.as_str()?)).ok()
}

/// `+05:30` or `-04:00`.
fn parse_offset(s: &str) -> Option<i32> {
    let sign = match s.get(..1)? {
        "+" => 1,
        "-" => -1,
        _ => return None,
    };
    let (hours, minutes) = s.get(1..)?.split_once(':')?;
    let (hours, minutes): (i32, i32) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours <= 14 && minutes < 60).then_some(sign * (hours * 3600 + minutes * 60))
}

fn gps_time(exif: &Exif) -> Option<Timestamp> {
    let date = clean(exif.get(ExifTag::GPSDateStamp)?.as_str()?);
    let time = exif.get(ExifTag::GPSTimeStamp)?.as_urational_slice()?;
    let [h, m, s] = time else { return None };
    let (h, m, s) = (h.to_f64()?, m.to_f64()?, s.to_f64()?);
    let text = format!(
        "{date} {:02}:{:02}:{:02} +0000",
        h as u32, m as u32, s as u32
    );
    Timestamp::strptime("%Y:%m:%d %H:%M:%S %z", text).ok()
}

/// PNG files often carry no EXIF, but the size is needed to spot screenshots.
fn png_dimensions(path: &Path) -> io::Result<Option<(u32, u32)>> {
    let mut header = [0u8; 24];
    let mut file = File::open(path)?;
    match file.read_exact(&mut header) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    if &header[..8] != b"\x89PNG\r\n\x1a\n" || &header[12..16] != b"IHDR" {
        return Ok(None);
    }
    let word =
        |i: usize| u32::from_be_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
    Ok(Some((word(16), word(20))))
}
