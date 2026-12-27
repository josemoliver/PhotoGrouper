//! Read-only report: shows how a folder would be grouped. Changes nothing.

use std::{path::PathBuf, process::ExitCode, time::Instant};

use photogrouper_core::{
    cluster::{ClusterKind, Parameters, Reason, cluster},
    model::{GeoPoint, Photo},
    places::propose_home,
};
use photogrouper_infra::{library::load, scan::ScanOptions};

const USAGE: &str = "usage: photogrouper-cli <folder> [options]
  --sensitivity <1-5>   1 = fewest, largest groups; 5 = many small groups (default 3)
  --home <lat,lon>      a home location; may be repeated (default: detected)
  --no-home             do not detect a home
  --no-subfolders       only the folder itself";

struct Arguments {
    folder: PathBuf,
    sensitivity: u8,
    homes: Vec<GeoPoint>,
    detect_home: bool,
    options: ScanOptions,
}

fn arguments() -> Option<Arguments> {
    let mut args = std::env::args_os().skip(1);
    let mut folder = None;
    let mut out = Arguments {
        folder: PathBuf::new(),
        sensitivity: 3,
        homes: Vec::new(),
        detect_home: true,
        options: ScanOptions::default(),
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--sensitivity") => {
                out.sensitivity = args
                    .next()?
                    .to_str()?
                    .parse()
                    .ok()
                    .filter(|s| (1..=5).contains(s))?;
            }
            Some("--home") => {
                let value = args.next()?;
                let (lat, lon) = value.to_str()?.split_once(',')?;
                out.homes.push(GeoPoint::new(
                    lat.trim().parse().ok()?,
                    lon.trim().parse().ok()?,
                )?);
            }
            Some("--no-home") => out.detect_home = false,
            Some("--no-subfolders") => out.options.include_subfolders = false,
            Some(flag) if flag.starts_with("--") => return None,
            _ if folder.is_none() => folder = Some(PathBuf::from(arg)),
            _ => return None,
        }
    }
    out.folder = folder?;
    Some(out)
}

fn main() -> ExitCode {
    let Some(mut args) = arguments() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    let started = Instant::now();
    let library = match load(&args.folder, &args.options) {
        Ok(library) => library,
        Err(error) => {
            eprintln!("Could not read {}: {error}", args.folder.display());
            return ExitCode::FAILURE;
        }
    };
    let scanned = started.elapsed();

    if args.homes.is_empty()
        && args.detect_home
        && let Some((home, days)) = propose_home(&library.photos)
    {
        println!(
            "Home detected from {days} days of photos at {:.3},{:.3}",
            home.lat, home.lon
        );
        args.homes.push(home);
    }
    if args.homes.is_empty() {
        println!("No home location: trip detection is limited.");
    }

    let clustering_started = Instant::now();
    let result = cluster(
        &library.photos,
        &args.homes,
        &Parameters::for_sensitivity(args.sensitivity),
    );
    let clustered = clustering_started.elapsed();

    let located = library
        .photos
        .iter()
        .filter(|p| p.location.is_some())
        .count();
    let online = library.photos.iter().filter(|p| p.online_only).count();
    println!(
        "{} photos ({located} with a location, {online} online-only and not read), {} other files, {} errors",
        library.photos.len(),
        library.ignored.len(),
        library.errors.len()
    );
    println!(
        "Scan {:.1} s, grouping {:.2} s\n",
        scanned.as_secs_f64(),
        clustered.as_secs_f64()
    );

    // Photo IDs are positions in `library.photos`.
    let photo = |id: u32| -> &Photo { &library.photos[id as usize] };
    for (number, group) in result.clusters.iter().enumerate() {
        let dates: Vec<_> = group
            .photos
            .iter()
            .filter_map(|&id| photo(id).time.map(|t| t.local.date()))
            .collect();
        let range = match (dates.iter().min(), dates.iter().max()) {
            (Some(a), Some(b)) if a == b => a.to_string(),
            (Some(a), Some(b)) => format!("{a} to {b}"),
            _ => "no date".into(),
        };
        let title = match group.kind {
            ClusterKind::Suggested => {
                format!("Group {} [{:?} confidence]", number + 1, group.confidence)
            }
            ClusterKind::Loose => "Loose photos".into(),
            ClusterKind::NeedsReview => "Needs review".into(),
            ClusterKind::NotCamera => "Not from a camera".into(),
            ClusterKind::Screenshots => "Screenshots".into(),
        };
        println!("{title}: {} photos, {range}", group.photos.len());
        println!("    first: {}", photo(group.photos[0]).relative_path);
        for reason in &group.reasons {
            println!("    - {}", describe(*reason));
        }
    }
    for (a, b) in &result.merge_suggestions {
        println!("Consider merging groups {} and {}", a + 1, b + 1);
    }
    for (path, error) in &library.errors {
        println!("Error: {path}: {error}");
    }
    ExitCode::SUCCESS
}

fn describe(reason: Reason) -> String {
    match reason {
        Reason::CloseBoundary => "where this group starts or ends was a close call".into(),
        Reason::FewLocations { located, total } => {
            format!("only {located} of {total} photos have a location")
        }
        Reason::WeakTimes => "some dates come from file names".into(),
        Reason::VerySmall => "very few photos".into(),
        Reason::LongSpan => "covers more than two weeks".into(),
        Reason::ImpossibleTravel => "locations and times conflict; check the camera clock".into(),
    }
}
