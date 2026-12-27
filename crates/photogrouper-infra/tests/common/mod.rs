//! Writes tiny JPEG files that carry chosen EXIF values.

use std::{fs, path::Path};

#[derive(Default)]
pub struct Exif<'a> {
    pub model: Option<&'a str>,
    /// In EXIF form: `2025:06:13 17:00:00`.
    pub taken: Option<&'a str>,
    pub offset: Option<&'a str>,
    /// Whole degrees and minutes, positive north and west.
    pub north_west: Option<((u32, u32), (u32, u32))>,
}

enum Value {
    Ascii(String),
    Long(u32),
    Rationals(Vec<(u32, u32)>),
}

/// Lays out one directory, placing values longer than four bytes after it.
fn directory(start: u32, entries: &[(u16, Value)]) -> Vec<u8> {
    let data_start = start + 2 + entries.len() as u32 * 12 + 4;
    let mut head = (entries.len() as u16).to_le_bytes().to_vec();
    let mut data: Vec<u8> = Vec::new();
    for (tag, value) in entries {
        let (kind, count, mut bytes) = match value {
            Value::Ascii(s) => (2u16, s.len() as u32 + 1, [s.as_bytes(), &[0]].concat()),
            Value::Long(v) => (4, 1, v.to_le_bytes().to_vec()),
            Value::Rationals(r) => (
                5,
                r.len() as u32,
                r.iter()
                    .flat_map(|(n, d)| [n.to_le_bytes(), d.to_le_bytes()].concat())
                    .collect(),
            ),
        };
        head.extend(tag.to_le_bytes());
        head.extend(kind.to_le_bytes());
        head.extend(count.to_le_bytes());
        if bytes.len() <= 4 {
            bytes.resize(4, 0);
            head.extend(bytes);
        } else {
            head.extend((data_start + data.len() as u32).to_le_bytes());
            data.extend(bytes);
        }
    }
    head.extend(0u32.to_le_bytes());
    head.extend(data);
    head
}

pub fn write_jpeg(path: &Path, exif: &Exif) {
    let mut sub = Vec::new();
    if let Some(taken) = exif.taken {
        sub.push((0x9003, Value::Ascii(taken.into())));
    }
    if let Some(offset) = exif.offset {
        sub.push((0x9011, Value::Ascii(offset.into())));
    }
    let mut gps = Vec::new();
    if let Some((lat, lon)) = exif.north_west {
        let dms = |(d, m): (u32, u32)| Value::Rationals(vec![(d, 1), (m, 1), (0, 1)]);
        gps = vec![
            (0x0001, Value::Ascii("N".into())),
            (0x0002, dms(lat)),
            (0x0003, Value::Ascii("W".into())),
            (0x0004, dms(lon)),
        ];
    }

    let root = |sub_at: u32, gps_at: u32| {
        let mut entries = Vec::new();
        if let Some(model) = exif.model {
            entries.push((0x0110, Value::Ascii(model.into())));
        }
        entries.push((0x8769, Value::Long(sub_at)));
        if !gps.is_empty() {
            entries.push((0x8825, Value::Long(gps_at)));
        }
        directory(8, &entries)
    };
    let sub_at = 8 + root(0, 0).len() as u32;
    let sub_bytes = directory(sub_at, &sub);
    let gps_at = sub_at + sub_bytes.len() as u32;

    let mut tiff = b"II\x2a\x00\x08\x00\x00\x00".to_vec();
    tiff.extend(root(sub_at, gps_at));
    tiff.extend(sub_bytes);
    if !gps.is_empty() {
        tiff.extend(directory(gps_at, &gps));
    }

    let mut jpeg = vec![0xff, 0xd8, 0xff, 0xe1];
    jpeg.extend((tiff.len() as u16 + 8).to_be_bytes());
    jpeg.extend(b"Exif\0\0");
    jpeg.extend(tiff);
    jpeg.extend([0xff, 0xd9]);
    // Real photos are never this small, and the reader expects a minimum header.
    jpeg.resize(jpeg.len().max(512), 0);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, jpeg).unwrap();
}

fn atom(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = (body.len() as u32 + 8).to_be_bytes().to_vec();
    out.extend(kind);
    out.extend(body);
    out
}

/// The smallest MP4 an Android phone's metadata can be read from: a movie
/// header holding the UTC time, and the location in `udta/©xyz`.
#[allow(dead_code)]
pub fn write_mp4(path: &Path, unix_seconds: u64, iso6709: &str) {
    // MP4 counts from 1904.
    let time = (unix_seconds + 2_082_844_800) as u32;
    let mut header = vec![0u8; 4];
    for word in [time, time, 1000, 5000] {
        header.extend(word.to_be_bytes());
    }
    header.extend([0u8; 76]);
    header.extend(2u32.to_be_bytes());

    let mut place = (iso6709.len() as u16).to_be_bytes().to_vec();
    place.extend([0x15, 0xc7]);
    place.extend(iso6709.bytes());

    let mut movie = atom(b"mvhd", &header);
    movie.extend(atom(b"udta", &atom(b"\xa9xyz", &place)));
    let mut file = atom(b"ftyp", b"isom\0\0\x02\0isomiso2mp41");
    file.extend(atom(b"moov", &movie));
    file.extend(atom(b"mdat", &[0; 512]));
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, file).unwrap();
}
