//! Deterministic classification of extracted photo features into
//! category folders. Pure logic (no I/O, no models) so it is unit-tested
//! and thresholds can be tuned without re-running inference — the
//! features are cached on disk (see `features`).

use crate::features::PhotoFeatures;

/// Bump whenever classification rules or thresholds change in a way
/// that would alter previously assigned categories. Together with the
/// tool version and feature version this forms the organizer stamp
/// stored in organized folders (`organize-meta.json`).
pub const RULES_VERSION: u32 = 1;

/// Category folders created under the target directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Category {
    Great,
    Bad,
    Duplicates,
    Panoramas,
    People,
    Portraits,
}

impl Category {
    pub fn dir_name(self) -> &'static str {
        match self {
            Category::Great => "great",
            Category::Bad => "bad",
            Category::Duplicates => "duplicates",
            Category::Panoramas => "panoramas",
            Category::People => "people",
            Category::Portraits => "portraits",
        }
    }
}

/// Both eyes below this aspect ratio (frontal faces only) counts as closed.
/// Squinting smiles measure ~0.11-0.12, so the threshold sits at 0.10.
pub const EAR_CLOSED_MAX: f64 = 0.10;
/// MUSIQ score below this on a judged face crop counts as blurry person.
/// Calibrated on the benchmark set (Rust pipeline scores): truly blurry
/// faces scored 18-26, sharp faces (incl. foggy/dim scenes) scored
/// 27-64 — a deliberately narrow margin, see SPECS.md.
pub const MUSIQ_BLURRY_MAX: f64 = 26.0;
/// Minimum face width in original pixels for the eyes test.
pub const MIN_FACE_PX_FOR_EYES: f64 = 70.0;
/// Minimum face width for the MUSIQ sharpness test.
pub const MIN_FACE_PX_FOR_MUSIQ: f64 = 100.0;

/// Defects that make a photo `bad`, as short human-readable reasons.
pub fn defects(f: &PhotoFeatures) -> Vec<&'static str> {
    let mut out = Vec::new();
    let width = f.width_px.max(1) as f64;

    let eyes_closed = f.faces.iter().any(|face| {
        face.frontal
            && face.w * width >= MIN_FACE_PX_FOR_EYES
            && match (face.ear_left, face.ear_right) {
                (Some(l), Some(r)) => l.max(r) < EAR_CLOSED_MAX,
                _ => false,
            }
    });
    if eyes_closed {
        out.push("eyes closed");
    }

    // A face clipped by the frame edge (head cut off etc.).
    let face_cut_off = f.faces.iter().any(|face| {
        face.x <= 0.005 || face.y <= 0.005 || face.x + face.w >= 0.995 || face.y + face.h >= 0.995
    });
    if face_cut_off {
        out.push("face cut off at frame edge");
    }

    // Blurry person: dedicated MUSIQ model on the face crop. (A plain
    // Laplacian threshold does NOT work across scenes — sharp-but-foggy
    // photos score lower than blurry detailed ones.) Only the LARGEST
    // judged face counts: in group photos one distant/profile face often
    // scores low without the photo being blurry, while the main subject
    // (largest face) being soft means the photo failed.
    let largest_judged = f
        .faces
        .iter()
        .filter(|face| face.w * width >= MIN_FACE_PX_FOR_MUSIQ && face.musiq.is_some())
        .max_by(|a, b| a.w.partial_cmp(&b.w).unwrap_or(std::cmp::Ordering::Equal));
    let person_blurry = largest_judged
        .and_then(|face| face.musiq)
        .is_some_and(|m| m < MUSIQ_BLURRY_MAX)
        || f.persons
            .iter()
            .any(|p| p.musiq.is_some_and(|m| m < MUSIQ_BLURRY_MAX));
    if person_blurry {
        out.push("person blurry");
    }

    out
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    Panorama,
    People,
    Portrait,
    /// No people and no faces but persons were detected too small to
    /// count, or features are empty.
    Other,
}

pub fn subject(f: &PhotoFeatures) -> Subject {
    let max_face_w = f.faces.iter().map(|x| x.w).fold(0.0f64, f64::max);
    let max_face_h = f.faces.iter().map(|x| x.h).fold(0.0f64, f64::max);
    let is_portrait =
        !f.faces.is_empty() && (max_face_w >= 0.15 || max_face_h >= 0.22) && f.persons.len() <= 2;
    if is_portrait {
        return Subject::Portrait;
    }
    if !f.persons.is_empty() || !f.faces.is_empty() {
        return Subject::People;
    }
    if f.persons.is_empty() && f.faces.is_empty() {
        // No people detected at all: treat as a scenic/other shot.
        // (Only called for defect-free photos, where it lands in
        // `panoramas` — the "great views" bucket.)
        return Subject::Panorama;
    }
    Subject::Other
}

/// Categories (folders) a photo is copied to. Multiple copies are
/// allowed: a great portrait goes to both `great/` and `portraits/`.
/// Duplicate-group losers go only to `duplicates/`.
pub fn categories(f: &PhotoFeatures, is_duplicate_loser: bool) -> Vec<Category> {
    if is_duplicate_loser {
        return vec![Category::Duplicates];
    }
    if !defects(f).is_empty() {
        return vec![Category::Bad];
    }
    let mut out = vec![Category::Great];
    match subject(f) {
        Subject::Panorama => out.push(Category::Panoramas),
        Subject::People => out.push(Category::People),
        Subject::Portrait => out.push(Category::Portraits),
        Subject::Other => {}
    }
    out
}

/// Ordering score for picking the best photo of a duplicate group:
/// defect-free first, then sharper (global + face detail) wins.
pub fn quality_score(f: &PhotoFeatures) -> i64 {
    let clean_bonus: i64 = if defects(f).is_empty() { 1_000_000 } else { 0 };
    let global = f.global_lap.min(5000.0) as i64;
    let face_avg = if f.faces.is_empty() {
        0.0
    } else {
        f.faces.iter().map(|x| x.lap_var.min(2000.0)).sum::<f64>() / f.faces.len() as f64
    };
    let musiq_min = f
        .faces
        .iter()
        .filter_map(|x| x.musiq)
        .chain(f.persons.iter().filter_map(|p| p.musiq))
        .fold(f64::INFINITY, f64::min);
    let musiq_bonus = if musiq_min.is_finite() {
        (musiq_min.min(100.0) * 100.0) as i64
    } else {
        0
    };
    clean_bonus + global + (face_avg / 2.0) as i64 + musiq_bonus
}

// ---------- duplicates ----------

/// Two photos can be duplicates when their EXIF times are at most this
/// many seconds apart and their perceptual hashes are close.
pub const DUPLICATE_WINDOW_SECS: i64 = 30;
pub const DUPLICATE_MAX_HAMMING: u32 = 10;

pub fn hamming(a: u64, b: u64) -> u32 {
    (a ^ b).count_ones()
}

/// Group indices (into `items`) that look like duplicates of each other.
/// `items` are `(original_index, taken_unix_seconds, dhash)`.
/// Photos without a timestamp never group. Grouping chains: A~B and
/// B~C put all three in one group even if A and C exceed the window.
pub fn duplicate_groups(items: &[(usize, Option<i64>, u64)]) -> Vec<Vec<usize>> {
    let n = items.len();
    let mut parent: Vec<usize> = (0..n).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            let next = parent[x];
            parent[x] = parent[next];
            x = next;
        }
        x
    }
    // Entries with timestamps, sorted by time, so windows stay small.
    let mut timed: Vec<usize> = items
        .iter()
        .enumerate()
        .filter(|(_, (_, t, _))| t.is_some())
        .map(|(i, _)| i)
        .collect();
    timed.sort_by_key(|&i| items[i].1.unwrap());
    for (pos, &a) in timed.iter().enumerate() {
        let ta = items[a].1.unwrap();
        for &b in &timed[pos + 1..] {
            let tb = items[b].1.unwrap();
            if tb - ta > DUPLICATE_WINDOW_SECS {
                break;
            }
            if hamming(items[a].2, items[b].2) <= DUPLICATE_MAX_HAMMING {
                let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                if ra != rb {
                    parent[rb] = ra;
                }
            }
        }
    }
    let mut groups: std::collections::HashMap<usize, Vec<usize>> = std::collections::HashMap::new();
    for (i, item) in items.iter().enumerate() {
        let r = find(&mut parent, i);
        groups.entry(r).or_default().push(item.0);
    }
    let mut out: Vec<Vec<usize>> = groups.into_values().filter(|g| g.len() > 1).collect();
    out.sort_by_key(|g| g.iter().min().copied().unwrap_or(0));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{FaceInfo, PersonInfo};

    fn features() -> PhotoFeatures {
        PhotoFeatures {
            file_name: "a.jpg".into(),
            size: 1,
            modified_unix: 1,
            version: crate::features::FEATURE_VERSION,
            width_px: 4000,
            height_px: 3000,
            taken: None,
            faces: Vec::new(),
            persons: Vec::new(),
            global_lap: 800.0,
            dhash: 0,
        }
    }

    fn face(x: f64, y: f64, w: f64, h: f64) -> FaceInfo {
        FaceInfo {
            x,
            y,
            w,
            h,
            score: 0.9,
            frontal: true,
            ear_left: Some(0.25),
            ear_right: Some(0.25),
            lap_var: 1000.0,
            musiq: Some(55.0),
        }
    }

    #[test]
    fn scenic_great_goes_to_great_and_panoramas() {
        let f = features();
        assert_eq!(
            categories(&f, false),
            vec![Category::Great, Category::Panoramas]
        );
    }

    #[test]
    fn group_people_goes_to_great_and_people() {
        let mut f = features();
        f.faces.push(face(0.4, 0.3, 0.05, 0.07));
        f.persons.push(PersonInfo {
            x: 0.35,
            y: 0.2,
            w: 0.2,
            h: 0.6,
            score: 0.8,
            lap_var: 900.0,
            musiq: None,
        });
        assert_eq!(
            categories(&f, false),
            vec![Category::Great, Category::People]
        );
    }

    #[test]
    fn large_face_is_portrait() {
        let mut f = features();
        f.faces.push(face(0.35, 0.1, 0.3, 0.4));
        f.persons.push(PersonInfo {
            x: 0.3,
            y: 0.05,
            w: 0.4,
            h: 0.9,
            score: 0.9,
            lap_var: 900.0,
            musiq: None,
        });
        assert_eq!(
            categories(&f, false),
            vec![Category::Great, Category::Portraits]
        );
    }

    #[test]
    fn closed_eyes_make_bad() {
        let mut f = features();
        let mut face = face(0.4, 0.3, 0.05, 0.07);
        face.ear_left = Some(0.05);
        face.ear_right = Some(0.08);
        f.faces.push(face);
        assert_eq!(categories(&f, false), vec![Category::Bad]);
        assert!(defects(&f).contains(&"eyes closed"));
    }

    #[test]
    fn one_bad_ear_fit_alone_does_not_count() {
        // Single-eye landmark dips are common fit errors; both must be low.
        let mut f = features();
        let mut face = face(0.4, 0.3, 0.05, 0.07);
        face.ear_left = Some(0.05);
        face.ear_right = Some(0.25);
        f.faces.push(face);
        assert!(!defects(&f).contains(&"eyes closed"));
    }

    #[test]
    fn non_frontal_faces_skip_eyes_test() {
        let mut f = features();
        let mut face = face(0.4, 0.3, 0.05, 0.07);
        face.frontal = false;
        face.ear_left = Some(0.01);
        face.ear_right = Some(0.01);
        f.faces.push(face);
        assert!(!defects(&f).contains(&"eyes closed"));
    }

    #[test]
    fn duplicate_loser_only_duplicates() {
        let f = features();
        assert_eq!(categories(&f, true), vec![Category::Duplicates]);
    }

    #[test]
    fn blurry_person_is_bad() {
        let mut f = features();
        let mut face = face(0.4, 0.3, 0.05, 0.07); // 200px wide at 4000px
        face.musiq = Some(22.0);
        f.faces.push(face);
        assert_eq!(categories(&f, false), vec![Category::Bad]);
        assert!(defects(&f).contains(&"person blurry"));
    }

    #[test]
    fn one_low_small_face_does_not_condemn_group_photo() {
        // Largest judged face is sharp; a smaller distant/profile face
        // scoring low must not flip the photo to bad.
        let mut f = features();
        let mut small_low = face(0.1, 0.3, 0.03, 0.04); // 120px, profile
        small_low.musiq = Some(20.0);
        small_low.frontal = false;
        let mut large_sharp = face(0.5, 0.3, 0.08, 0.1); // 320px
        large_sharp.musiq = Some(47.0);
        f.faces.push(small_low);
        f.faces.push(large_sharp);
        assert!(!defects(&f).contains(&"person blurry"));
    }

    #[test]
    fn small_face_musiq_is_not_judged() {
        let mut f = features();
        let mut face = face(0.4, 0.3, 0.01, 0.02); // 40px wide at 4000px
        face.musiq = Some(15.0);
        f.faces.push(face);
        assert!(!defects(&f).contains(&"person blurry"));
    }

    #[test]
    fn low_global_laplacian_alone_is_not_blurry() {
        // Sharp-but-foggy/low-texture scenes have low Laplacian variance;
        // without a MUSIQ failure they must not become `bad`.
        let mut f = features();
        f.global_lap = 10.0;
        assert!(!defects(&f).contains(&"person blurry"));
        assert_eq!(
            categories(&f, false),
            vec![Category::Great, Category::Panoramas]
        );
    }

    #[test]
    fn duplicate_grouping_window_and_hash() {
        // 0 and 1: 5s apart, identical hash -> group.
        // 2: 100s later -> no group. 3: no timestamp -> never groups.
        let items = vec![
            (0usize, Some(1000), 0b1111u64),
            (1usize, Some(1005), 0b1111u64),
            (2usize, Some(1100), 0b1111u64),
            (3usize, None, 0b1111u64),
        ];
        let groups = duplicate_groups(&items);
        assert_eq!(groups, vec![vec![0, 1]]);
    }

    #[test]
    fn duplicate_grouping_chains() {
        let items = vec![
            (0usize, Some(0), 42u64),
            (1usize, Some(20), 42u64),
            (2usize, Some(40), 42u64),
        ];
        assert_eq!(duplicate_groups(&items), vec![vec![0, 1, 2]]);
    }

    #[test]
    fn quality_score_prefers_clean_and_sharp() {
        let mut sharp = features();
        sharp.global_lap = 2000.0;
        let mut blurry = features();
        blurry.global_lap = 10.0;
        assert!(quality_score(&sharp) > quality_score(&blurry));
    }
}
