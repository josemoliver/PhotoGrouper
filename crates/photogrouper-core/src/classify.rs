//! Camera, screenshot, or received image (spec section 7.4).

use crate::model::SourceKind;

const SCREEN_SIZES: &[(u32, u32)] = &[
    (750, 1334),
    (828, 1792),
    (1080, 1920),
    (1080, 2340),
    (1080, 2400),
    (1125, 2436),
    (1170, 2532),
    (1179, 2556),
    (1206, 2622),
    (1242, 2688),
    (1284, 2778),
    (1290, 2796),
    (1320, 2868),
    (1440, 2560),
    (1440, 3120),
    (2160, 3840),
    (1600, 2560),
    (1200, 1920),
];

/// What "screenshot" is called in file names: English, Spanish, Portuguese,
/// French and German.
const NAMES: &[&str] = &[
    "screenshot",
    "screen shot",
    "captura de pantalla",
    "captura de tela",
    "captura de ecr\u{e3}",
    "capture d'\u{e9}cran",
    "capture d\u{2019}\u{e9}cran",
    "bildschirmfoto",
];

pub struct Clues<'a> {
    /// Relative to the opened folder, `/`-separated.
    pub path: &'a str,
    /// The opened folder's own name.
    pub root_name: &'a str,
    pub has_camera: bool,
    pub dimensions: Option<(u32, u32)>,
    /// The file records neither when nor where it was made.
    pub untagged: bool,
    /// The EXIF user comment reads "Screenshot", as iPhones and iPads write it.
    pub marked: bool,
}

pub fn classify(clues: &Clues) -> SourceKind {
    let &Clues {
        path,
        root_name,
        has_camera,
        dimensions,
        untagged,
        marked,
    } = clues;
    let (folders, file_name) = path.rsplit_once('/').unwrap_or(("", path));
    let name = file_name.to_lowercase();
    let recording = [
        "screenrecord",
        "screen_record",
        "screen recording",
        "rpreplay",
    ];
    if marked
        || NAMES.iter().any(|known| name.starts_with(known))
        || recording.iter().any(|start| name.starts_with(start))
        // A camera photo someone named "screenshot" still says when or where it was taken.
        || (untagged && NAMES.iter().any(|known| name.contains(known)))
    {
        return SourceKind::Screenshot;
    }
    if has_camera {
        return SourceKind::Camera;
    }
    // Below the camera check: a photograph filed in such a folder stays a photograph.
    let mut folder_names = folders.split('/').chain([root_name]);
    if folder_names.any(|folder| folder.eq_ignore_ascii_case("screenshots")) {
        return SourceKind::Screenshot;
    }
    if (name.starts_with("img-") || name.starts_with("vid-")) && name.contains("-wa") {
        return SourceKind::Received;
    }
    let Some((w, h)) = dimensions else {
        return SourceKind::Unknown;
    };
    let (short, long) = (w.min(h), w.max(h));
    if name.ends_with(".png") && SCREEN_SIZES.contains(&(short, long)) {
        SourceKind::Screenshot
    } else if long <= 1600 {
        SourceKind::Received
    } else {
        SourceKind::Unknown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clues(path: &str) -> Clues<'_> {
        Clues {
            path,
            root_name: "Pictures",
            has_camera: false,
            dimensions: None,
            untagged: true,
            marked: false,
        }
    }

    #[test]
    fn labels_common_cases() {
        let camera = Clues {
            has_camera: true,
            ..clues("IMG_1.jpg")
        };
        assert_eq!(classify(&camera), SourceKind::Camera);
        let phone_png = Clues {
            dimensions: Some((1170, 2532)),
            ..clues("IMG_2.PNG")
        };
        assert_eq!(classify(&phone_png), SourceKind::Screenshot);
        assert_eq!(
            classify(&clues("IMG-20240101-WA0001.jpg")),
            SourceKind::Received
        );
        let scan = Clues {
            dimensions: Some((4000, 3000)),
            ..clues("scan.tif")
        };
        assert_eq!(classify(&scan), SourceKind::Unknown);
    }

    #[test]
    fn screenshot_in_the_name_counts_only_without_date_and_location() {
        let name = "Copy of Screenshot 4.jpg";
        assert_eq!(classify(&clues(name)), SourceKind::Screenshot);
        let tagged = Clues {
            untagged: false,
            ..clues(name)
        };
        assert_eq!(classify(&tagged), SourceKind::Unknown);
        let camera = Clues {
            has_camera: true,
            ..tagged
        };
        assert_eq!(classify(&camera), SourceKind::Camera);
    }

    #[test]
    fn other_languages_are_recognised() {
        for name in [
            "Captura de Pantalla 2025-01-02 a la(s) 10.00.00.png",
            "Capture d\u{2019}\u{c9}cran 2025.png",
            "Bildschirmfoto 2025.png",
        ] {
            assert_eq!(classify(&clues(name)), SourceKind::Screenshot, "{name}");
        }
    }

    #[test]
    fn a_screenshots_folder_counts_unless_a_camera_took_it() {
        for path in ["Screenshots/a.jpg", "phone/screenshots/2025/a.jpg"] {
            assert_eq!(classify(&clues(path)), SourceKind::Screenshot, "{path}");
            let camera = Clues {
                has_camera: true,
                ..clues(path)
            };
            assert_eq!(classify(&camera), SourceKind::Camera, "{path}");
        }
        let opened = Clues {
            root_name: "Screenshots",
            ..clues("a.jpg")
        };
        assert_eq!(classify(&opened), SourceKind::Screenshot);
    }
}
