//! Which files are photos or videos, and which travel with them (spec section 7.5).

use std::collections::BTreeMap;

/// Still formats the app supports, in order of preference as the primary file.
const PHOTO: &[&str] = &["jpg", "jpeg", "heic", "heif", "tif", "tiff", "png"];
/// A video beside a photo of the same name is part of it, as in a Live Photo;
/// on its own it is an item in its own right.
const VIDEO: &[&str] = &["mp4", "mov", "m4v", "3gp"];
const COMPANION: &[&str] = &[
    "dng", "cr2", "cr3", "nef", "arw", "orf", "rw2", "mov", "mp4", "m4v", "3gp", "xmp", "aae",
    "thm",
];

pub fn is_video(path: &str) -> bool {
    VIDEO.contains(&extension(path).as_str())
}

#[derive(Debug, Default, PartialEq)]
pub struct Pairing {
    /// Primary photo path and the files that travel with it.
    pub photos: Vec<(String, Vec<String>)>,
    /// Lone RAW files and other files that are left alone.
    pub ignored: Vec<String>,
}

/// Takes `/`-separated relative paths. Videos are primary files too.
pub fn pair(paths: &[String]) -> Pairing {
    let mut groups: BTreeMap<(String, String), Vec<&String>> = BTreeMap::new();
    let mut result = Pairing::default();
    for path in paths {
        let (dir, name) = path.rsplit_once('/').unwrap_or(("", path));
        let Some((mut stem, ext)) = name.rsplit_once('.') else {
            result.ignored.push(path.clone());
            continue;
        };
        // Sidecars may be named `IMG_1.jpg.xmp`.
        if matches!(ext.to_ascii_lowercase().as_str(), "xmp" | "aae")
            && let Some((inner, inner_ext)) = stem.rsplit_once('.')
            && (PHOTO.contains(&inner_ext.to_ascii_lowercase().as_str())
                || VIDEO.contains(&inner_ext.to_ascii_lowercase().as_str()))
        {
            stem = inner;
        }
        groups
            .entry((dir.to_lowercase(), stem.to_lowercase()))
            .or_default()
            .push(path);
    }

    for mut files in groups.into_values() {
        files.sort_by_key(|p| (rank(p), p.as_str()));
        let (mut stills, mut others): (Vec<_>, Vec<_>) =
            files.into_iter().partition(|p| rank(p).is_photo());
        if stills.is_empty() {
            (stills, others) = others.into_iter().partition(|p| is_video(p));
        }
        if stills.is_empty() {
            result.ignored.extend(others.into_iter().cloned());
            continue;
        }
        let (companions, unrelated): (Vec<_>, Vec<_>) = others
            .into_iter()
            .partition(|p| COMPANION.contains(&extension(p).as_str()));
        result.ignored.extend(unrelated.into_iter().cloned());

        // Two stills with one name stay separate photos; companions follow the first.
        let mut companions: Vec<String> = companions.into_iter().cloned().collect();
        for still in stills {
            result
                .photos
                .push((still.clone(), std::mem::take(&mut companions)));
        }
    }
    result.photos.sort();
    result.ignored.sort();
    result
}

fn extension(path: &str) -> String {
    path.rsplit_once('.')
        .map_or_else(String::new, |(_, e)| e.to_ascii_lowercase())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Rank(usize);

impl Rank {
    fn is_photo(self) -> bool {
        self.0 < PHOTO.len()
    }
}

fn rank(path: &str) -> Rank {
    let ext = extension(path);
    Rank(PHOTO.iter().position(|p| *p == ext).unwrap_or(PHOTO.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_live_photos_raw_and_sidecars() {
        let paths: Vec<String> = [
            "a/IMG_1.HEIC",
            "a/IMG_1.MOV",
            "a/IMG_1.AAE",
            "a/IMG_2.jpg",
            "a/IMG_2.CR3",
            "a/IMG_2.jpg.xmp",
            "b/IMG_1.MOV",
            "b/clip.mp4",
            "b/clip.mp4.xmp",
            "b/lone.CR3",
            "a/notes.txt",
        ]
        .map(String::from)
        .to_vec();
        let result = pair(&paths);
        assert_eq!(result.photos.len(), 4);
        assert_eq!(result.photos[0].1, ["a/IMG_1.AAE", "a/IMG_1.MOV"]);
        assert_eq!(result.photos[1].1, ["a/IMG_2.CR3", "a/IMG_2.jpg.xmp"]);
        // Videos with no photo beside them stand on their own.
        assert_eq!(result.photos[2], ("b/IMG_1.MOV".into(), Vec::new()));
        assert_eq!(result.photos[3].1, ["b/clip.mp4.xmp"]);
        assert_eq!(result.ignored, ["a/notes.txt", "b/lone.CR3"]);
    }
}
