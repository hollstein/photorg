//! Local ONNX vision models for `organize`:
//! - YuNet — faces + 5-point landmarks (frontality test)
//! - YOLOv5n — person boxes (people/portrait/panorama subject logic)
//! - MediaPipe FaceMesh (478 landmarks) — eye-aspect-ratio closed-eyes test
//! - MUSIQ — no-reference quality score per face crop (sharpness on people;
//!   a plain Laplacian threshold does not separate blur from foggy scenes)
//!
//! Inference runs in-process via `ort` — no server and no network at
//! inference time. Model files (~115 MB total, mostly MUSIQ) are
//! downloaded once into the user cache dir on first use.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use image::{DynamicImage, GrayImage};
use ort::session::Session;
use ort::value::{DynValue, Shape, Tensor};

use crate::features::{FaceInfo, PersonInfo, PhotoFeatures, FEATURE_VERSION};
use crate::metadata;

const YUNET_FILE: &str = "face_detection_yunet_2023mar.onnx";
const YUNET_URL: &str = "https://github.com/opencv/opencv_zoo/raw/main/models/face_detection_yunet/face_detection_yunet_2023mar.onnx";
const YOLO_FILE: &str = "yolov5n.onnx";
const YOLO_URL: &str = "https://github.com/ultralytics/yolov5/releases/download/v7.0/yolov5n.onnx";
const MESH_FILE: &str = "face_mesh.onnx";
const MESH_URL: &str =
    "https://huggingface.co/naklitechie/face-landmarks-onnx/resolve/main/face_landmarks.onnx";
const MUSIQ_FILE: &str = "musiq_model.onnx";
const MUSIQ_DATA_FILE: &str = "musiq_model.onnx.data";
const MUSIQ_URL: &str =
    "https://huggingface.co/86Cao/IQA-ONNX-Models/resolve/main/musiq_model.onnx";
const MUSIQ_DATA_URL: &str =
    "https://huggingface.co/86Cao/IQA-ONNX-Models/resolve/main/musiq_model.onnx.data";

/// (file, url) pairs that must all be present before loading sessions.
const MODELS: [(&str, &str); 5] = [
    (YUNET_FILE, YUNET_URL),
    (YOLO_FILE, YOLO_URL),
    (MESH_FILE, MESH_URL),
    (MUSIQ_FILE, MUSIQ_URL),
    (MUSIQ_DATA_FILE, MUSIQ_DATA_URL),
];

/// Faces narrower than this (original pixels) skip the MUSIQ test.
const MUSIQ_MIN_FACE_PX: f64 = 70.0;

/// Directory holding the ONNX model files (created on demand).
pub fn model_dir() -> Result<PathBuf, String> {
    if let Ok(dir) = std::env::var("PHOTORG_MODEL_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    let cache_home = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")));
    match cache_home {
        Some(base) => Ok(base.join("photorg").join("models")),
        None => Err(
            "cannot determine cache directory for models (set HOME or PHOTORG_MODEL_DIR)".into(),
        ),
    }
}

/// Ensure all model files exist, downloading missing ones with `curl`.
/// Only the fixed model URLs are fetched — images never leave the
/// machine. Set `PHOTORG_OFFLINE=1` to forbid downloads.
pub fn ensure_models() -> Result<PathBuf, String> {
    let dir = model_dir()?;
    let offline = std::env::var_os("PHOTORG_OFFLINE").is_some();
    let missing: Vec<(&str, &str)> = MODELS
        .iter()
        .filter(|(file, _)| {
            let path = dir.join(file);
            !path.is_file() || fs::metadata(&path).map(|m| m.len()).unwrap_or(0) == 0
        })
        .copied()
        .collect();
    if missing.is_empty() {
        return Ok(dir);
    }
    if offline {
        let list: Vec<String> = missing
            .iter()
            .map(|(f, u)| format!("  {f}\n    from {u}"))
            .collect();
        return Err(format!(
            "missing vision model(s) in {}:\n{}\nPlace the files there (or unset PHOTORG_OFFLINE to download automatically).",
            dir.display(),
            list.join("\n")
        ));
    }
    fs::create_dir_all(&dir)
        .map_err(|e| format!("cannot create model dir {}: {e}", dir.display()))?;
    for (file, url) in &missing {
        let tmp = dir.join(format!("{file}.tmp"));
        let dest = dir.join(file);
        eprintln!("Downloading vision model {file} (one-time)…");
        let status = Command::new("curl")
            .args(["-fsSL", "-o"])
            .arg(&tmp)
            .arg(url)
            .status()
            .map_err(|e| {
                format!(
                    "failed to run curl to download {file} from {url}: {e}\nInstall curl or download the model manually into {}",
                    dir.display()
                )
            })?;
        if !status.success() {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "downloading {file} from {url} failed (curl exit {status}); check network or place the file in {} manually",
                dir.display()
            ));
        }
        fs::rename(&tmp, &dest)
            .map_err(|e| format!("cannot store downloaded model {file}: {e}"))?;
    }
    Ok(dir)
}

pub struct Models {
    yunet: Session,
    yolo: Session,
    mesh: Session,
    musiq: Session,
}

impl Models {
    pub fn load(dir: &Path) -> Result<Models, String> {
        let env = ort::init()
            .with_name("photorg")
            .build()
            .map_err(|e| format!("cannot init ONNX runtime: {e}"))?;
        let load = |file: &str| -> Result<Session, String> {
            Session::builder(&env)
                .map_err(|e| e.to_string())?
                .commit_from_file(dir.join(file))
                .map_err(|e| format!("cannot load model {file}: {e}"))
        };
        Ok(Models {
            yunet: load(YUNET_FILE)?,
            yolo: load(YOLO_FILE)?,
            mesh: load(MESH_FILE)?,
            musiq: load(MUSIQ_FILE)?,
        })
    }

    /// Extract features for one photo. Never panics on bad input.
    pub fn extract(&mut self, path: &Path) -> Result<PhotoFeatures, String> {
        let img = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .decode()
            .map_err(|e| format!("cannot decode image: {e}"))?;
        let img = apply_orientation(img, metadata::exif_orientation(path));
        let (width_px, height_px) = (img.width(), img.height());
        let full_gray = img.to_luma8();

        // 1024px working image for detection/dhash.
        let working = img.thumbnail(1024, 1024);
        let work_gray = working.to_luma8();
        let global_lap = laplacian_variance(&work_gray, None);

        let raw_faces = self.detect_faces(&working)?;
        let persons_raw = self.detect_persons(&working)?;

        let width_f = width_px.max(1) as f64;
        let any_face_judged = raw_faces.iter().any(|f| f.w * width_f >= MUSIQ_MIN_FACE_PX);

        let mut faces = Vec::with_capacity(raw_faces.len());
        for f in &raw_faces {
            // Sharpness statistics at FULL resolution (downscaling would
            // smooth away the very blur we want to detect).
            let lap_var = crop_laplacian(&full_gray, f.x, f.y, f.w, f.h, 0.25);
            let (ear_left, ear_right) = if f.frontal {
                self.eye_aspect_ratios(&img, f)
            } else {
                (None, None)
            };
            let musiq = if f.w * width_f >= MUSIQ_MIN_FACE_PX {
                self.musiq_score(&img, f.x, f.y, f.w, f.h, 0.25)
            } else {
                None
            };
            faces.push(FaceInfo {
                x: f.x,
                y: f.y,
                w: f.w,
                h: f.h,
                score: f.score,
                frontal: f.frontal,
                ear_left,
                ear_right,
                lap_var,
                musiq,
            });
        }

        let mut persons: Vec<PersonInfo> = Vec::with_capacity(persons_raw.len());
        for (i, p) in persons_raw.iter().enumerate() {
            let lap_var = crop_laplacian(&full_gray, p.x, p.y, p.w, p.h, 0.0);
            // Fallback sharpness: judge the largest person with MUSIQ when
            // no face qualified (e.g. faces turned away / backs to camera).
            let musiq = if !any_face_judged && is_largest_person(&persons_raw, i) {
                self.musiq_score(&img, p.x, p.y, p.w, p.h, 0.0)
            } else {
                None
            };
            persons.push(PersonInfo {
                x: p.x,
                y: p.y,
                w: p.w,
                h: p.h,
                score: p.score,
                lap_var,
                musiq,
            });
        }

        let meta = fs::metadata(path).map_err(|e| e.to_string())?;
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        Ok(PhotoFeatures {
            file_name: path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
            size: meta.len(),
            modified_unix,
            version: FEATURE_VERSION,
            width_px,
            height_px,
            taken: metadata::date_taken(path).map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()),
            faces,
            persons,
            global_lap,
            dhash: difference_hash(&work_gray),
        })
    }

    /// YuNet on a 640x640 stretch (BGR, raw 0..255 — as OpenCV feeds it).
    /// Boxes/landmarks are returned as fractions of width/height (the
    /// stretch makes the mapping axis-independent).
    fn detect_faces(&mut self, working: &DynamicImage) -> Result<Vec<RawFace>, String> {
        let small = working.resize_exact(640, 640, image::imageops::FilterType::Triangle);
        let rgb = small.to_rgb8();
        let mut data = Vec::with_capacity(3 * 640 * 640);
        for c in [2usize, 1, 0] {
            for y in 0..640u32 {
                for x in 0..640u32 {
                    data.push(rgb.get_pixel(x, y).0[c] as f32);
                }
            }
        }
        let tensor = Tensor::<f32>::from_array((Shape::new([1i64, 3, 640, 640]), data))
            .map_err(|e| e.to_string())?;
        let outputs = self
            .yunet
            .run(ort::inputs!["input" => tensor])
            .map_err(|e| format!("yunet inference failed: {e}"))?;

        let mut cands: Vec<RawFace> = Vec::new();
        for stride in [8usize, 16, 32] {
            let cls_v = extract_f32(&outputs[format!("cls_{stride}").as_str()])?;
            let obj_v = extract_f32(&outputs[format!("obj_{stride}").as_str()])?;
            let bbox_v = extract_f32(&outputs[format!("bbox_{stride}").as_str()])?;
            let kps_v = extract_f32(&outputs[format!("kps_{stride}").as_str()])?;
            let cols = 640 / stride;
            let s = stride as f64;
            for idx in 0..cls_v.len().min(obj_v.len()) {
                if idx * 4 + 3 >= bbox_v.len() || idx * 10 + 9 >= kps_v.len() {
                    break;
                }
                let score = (cls_v[idx].clamp(0.0, 1.0) * obj_v[idx].clamp(0.0, 1.0)).sqrt();
                if score < 0.6 {
                    continue;
                }
                let (r, c) = (idx / cols, idx % cols);
                let cx = (c as f64 + bbox_v[idx * 4] as f64) * s;
                let cy = (r as f64 + bbox_v[idx * 4 + 1] as f64) * s;
                let w = (bbox_v[idx * 4 + 2] as f64).exp() * s;
                let h = (bbox_v[idx * 4 + 3] as f64).exp() * s;
                let landmarks: Vec<(f64, f64)> = (0..5)
                    .map(|n| {
                        (
                            (kps_v[idx * 10 + 2 * n] as f64 + c as f64) * s / 640.0,
                            (kps_v[idx * 10 + 2 * n + 1] as f64 + r as f64) * s / 640.0,
                        )
                    })
                    .collect();
                cands.push(RawFace {
                    x: ((cx - w / 2.0) / 640.0).clamp(-0.1, 1.0),
                    y: ((cy - h / 2.0) / 640.0).clamp(-0.1, 1.0),
                    w: (w / 640.0).clamp(0.0, 1.5),
                    h: (h / 640.0).clamp(0.0, 1.5),
                    score: score as f64,
                    frontal: is_frontal(&landmarks),
                });
            }
        }
        cands.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut kept: Vec<RawFace> = Vec::new();
        for cand in cands {
            if kept
                .iter()
                .all(|k| iou((cand.x, cand.y, cand.w, cand.h), (k.x, k.y, k.w, k.h)) < 0.3)
            {
                kept.push(cand);
            }
        }
        Ok(kept)
    }

    /// YOLOv5n person boxes on a 640x640 RGB stretch (/255).
    fn detect_persons(&mut self, working: &DynamicImage) -> Result<Vec<RawBox>, String> {
        let small = working.resize_exact(640, 640, image::imageops::FilterType::Triangle);
        let rgb = small.to_rgb8();
        let mut data = Vec::with_capacity(3 * 640 * 640);
        for c in 0..3usize {
            for y in 0..640u32 {
                for x in 0..640u32 {
                    data.push(rgb.get_pixel(x, y).0[c] as f32 / 255.0);
                }
            }
        }
        // The v7.0 YOLOv5n export is FP16 end-to-end.
        let data16: Vec<half::f16> = data.iter().map(|&v| half::f16::from_f32(v)).collect();
        let tensor = Tensor::<half::f16>::from_array((Shape::new([1i64, 3, 640, 640]), data16))
            .map_err(|e| e.to_string())?;
        let outputs = self
            .yolo
            .run(ort::inputs![tensor])
            .map_err(|e| format!("yolo inference failed: {e}"))?;
        let pred = extract_f32(&outputs[0])?;
        // Output: [25200, 85] = [x, y, w, h, obj, class scores…];
        // class 0 is "person" in COCO order.
        let mut cands: Vec<RawBox> = Vec::new();
        if pred.len() >= 85 {
            for row in pred.as_chunks::<85>().0 {
                let conf = row[4] * row[5];
                if conf < 0.35 {
                    continue;
                }
                let (cx, cy, w, h) = (row[0] as f64, row[1] as f64, row[2] as f64, row[3] as f64);
                cands.push(RawBox {
                    x: ((cx - w / 2.0) / 640.0).clamp(-0.1, 1.0),
                    y: ((cy - h / 2.0) / 640.0).clamp(-0.1, 1.0),
                    w: (w / 640.0).clamp(0.0, 1.5),
                    h: (h / 640.0).clamp(0.0, 1.5),
                    score: conf as f64,
                });
            }
        }
        cands.sort_by(|a, b| {
            b.score
                .partial_cmp(&a.score)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut kept: Vec<RawBox> = Vec::new();
        for cand in cands {
            if kept
                .iter()
                .all(|k| iou((cand.x, cand.y, cand.w, cand.h), (k.x, k.y, k.w, k.h)) < 0.45)
            {
                kept.push(cand);
            }
        }
        Ok(kept)
    }

    /// FaceMesh on a full-resolution face crop (50% padding), 256x256
    /// RGB NHWC. Returns (left EAR, right EAR), or (None, None) when the
    /// mesh presence logit says "no face here".
    fn eye_aspect_ratios(
        &mut self,
        full: &DynamicImage,
        face: &RawFace,
    ) -> (Option<f64>, Option<f64>) {
        let crop = crop_fraction(full, face.x, face.y, face.w, face.h, 0.5);
        let Some(crop) = crop else {
            return (None, None);
        };
        let small = crop.resize_exact(256, 256, image::imageops::FilterType::Triangle);
        let rgb = small.to_rgb8();
        let mut data = Vec::with_capacity(256 * 256 * 3);
        for y in 0..256u32 {
            for x in 0..256u32 {
                let p = rgb.get_pixel(x, y);
                data.push(p[0] as f32 / 255.0);
                data.push(p[1] as f32 / 255.0);
                data.push(p[2] as f32 / 255.0);
            }
        }
        let Ok(tensor) = Tensor::<f32>::from_array((Shape::new([1i64, 256, 256, 3]), data)) else {
            return (None, None);
        };
        let Ok(outputs) = self.mesh.run(ort::inputs![tensor]) else {
            return (None, None);
        };
        let Ok(presence) = extract_f32(&outputs["Identity_1"]) else {
            return (None, None);
        };
        if presence.first().copied().unwrap_or(-1.0) <= 0.0 {
            return (None, None);
        }
        let Ok(lm) = extract_f32(&outputs["Identity"]) else {
            return (None, None);
        };
        if lm.len() < 478 * 3 {
            return (None, None);
        }
        let pt = |i: usize| (lm[i * 3] as f64, lm[i * 3 + 1] as f64);
        let ear = |idx: &[usize; 6]| -> f64 {
            let p: Vec<(f64, f64)> = idx.iter().map(|&i| pt(i)).collect();
            let d =
                |a: (f64, f64), b: (f64, f64)| ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt();
            (d(p[1], p[5]) + d(p[2], p[4])) / (2.0 * d(p[0], p[3]) + 1e-9)
        };
        // MediaPipe FaceMesh eye contours.
        const LEFT_EYE: [usize; 6] = [33, 160, 158, 133, 153, 144];
        const RIGHT_EYE: [usize; 6] = [362, 385, 387, 263, 373, 380];
        (Some(ear(&LEFT_EYE)), Some(ear(&RIGHT_EYE)))
    }

    /// MUSIQ quality score (0-100) of a fractional crop, resized to
    /// 224x224 and normalized to [-1, 1] as the exported model expects.
    fn musiq_score(
        &mut self,
        full: &DynamicImage,
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        pad: f64,
    ) -> Option<f64> {
        let crop = crop_fraction(full, x, y, w, h, pad)?;
        let small = crop.resize_exact(224, 224, image::imageops::FilterType::Triangle);
        let rgb = small.to_rgb8();
        let mut data = Vec::with_capacity(3 * 224 * 224);
        for c in 0..3usize {
            for yy in 0..224u32 {
                for xx in 0..224u32 {
                    data.push(rgb.get_pixel(xx, yy).0[c] as f32 / 255.0 * 2.0 - 1.0);
                }
            }
        }
        let tensor = Tensor::<f32>::from_array((Shape::new([1i64, 3, 224, 224]), data)).ok()?;
        let outputs = self.musiq.run(ort::inputs![tensor]).ok()?;
        let score = extract_f32(&outputs[0]).ok()?;
        score.first().map(|&v| v as f64)
    }
}

struct RawFace {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    score: f64,
    frontal: bool,
}

struct RawBox {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    score: f64,
}

fn is_largest_person(persons: &[RawBox], idx: usize) -> bool {
    let area = |b: &RawBox| b.w * b.h;
    persons
        .iter()
        .enumerate()
        .max_by(|a, b| {
            area(a.1)
                .partial_cmp(&area(b.1))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .map(|(i, _)| i == idx)
        .unwrap_or(false)
}

fn extract_f32(v: &DynValue) -> Result<Vec<f32>, String> {
    if let Ok((_shape, data)) = v.try_extract_tensor::<f32>() {
        return Ok(data.to_vec());
    }
    // Some exports (YOLOv5n) are FP16 end-to-end.
    let (_shape, data) = v
        .try_extract_tensor::<half::f16>()
        .map_err(|e| format!("unexpected model output: {e}"))?;
    Ok(data.iter().map(|x| x.to_f32()).collect())
}

fn iou(a: (f64, f64, f64, f64), b: (f64, f64, f64, f64)) -> f64 {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    let x1 = ax.max(bx);
    let y1 = ay.max(by);
    let x2 = (ax + aw).min(bx + bw);
    let y2 = (ay + ah).min(by + bh);
    let inter = (x2 - x1).max(0.0) * (y2 - y1).max(0.0);
    let union = aw * ah + bw * bh - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

/// Frontality from YuNet landmarks [right eye, left eye, nose, right
/// mouth, left mouth] in fraction coordinates.
fn is_frontal(lm: &[(f64, f64)]) -> bool {
    if lm.len() < 5 {
        return false;
    }
    let (re, le, nose, rm, lmm) = (lm[0], lm[1], lm[2], lm[3], lm[4]);
    let eye_dist = ((le.0 - re.0).powi(2) + (le.1 - re.1).powi(2)).sqrt();
    if eye_dist < 1e-9 {
        return false;
    }
    let nose_centered = ((nose.0 - (le.0 + re.0) / 2.0) / eye_dist).abs() < 0.28;
    let eyes_level = ((le.1 - re.1) / eye_dist).abs() < 0.35;
    let mouth_below = (rm.1 + lmm.1) / 2.0 > nose.1 && nose.1 > (le.1 + re.1) / 2.0;
    nose_centered && eyes_level && mouth_below
}

fn apply_orientation(mut img: DynamicImage, orientation: u32) -> DynamicImage {
    let o = image::metadata::Orientation::from_exif(orientation as u8)
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    img.apply_orientation(o);
    img
}

/// Crop a fractional box (expanded by `pad` × box size on each side),
/// clamped to the image. `None` for degenerate boxes.
fn crop_fraction(
    img: &DynamicImage,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    pad: f64,
) -> Option<DynamicImage> {
    let (iw, ih) = (img.width() as f64, img.height() as f64);
    let x0 = ((x - w * pad) * iw).clamp(0.0, iw) as u32;
    let y0 = ((y - h * pad) * ih).clamp(0.0, ih) as u32;
    let x1 = ((x + w + w * pad) * iw).clamp(0.0, iw) as u32;
    let y1 = ((y + h + h * pad) * ih).clamp(0.0, ih) as u32;
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(img.crop_imm(x0, y0, x1 - x0, y1 - y0))
}

/// Laplacian variance over `gray` (whole image) or a fractional region.
fn laplacian_variance(gray: &GrayImage, region: Option<(f64, f64, f64, f64, f64)>) -> f64 {
    let (width, height) = gray.dimensions();
    let (x0, y0, x1, y1) = match region {
        Some((x, y, w, h, pad)) => {
            let (px, py) = (w * pad, h * pad);
            (
                (((x - px) * width as f64).clamp(0.0, width as f64)) as u32,
                (((y - py) * height as f64).clamp(0.0, height as f64)) as u32,
                (((x + w + px) * width as f64).clamp(0.0, width as f64)) as u32,
                (((y + h + py) * height as f64).clamp(0.0, height as f64)) as u32,
            )
        }
        None => (0, 0, width, height),
    };
    if x1.saturating_sub(x0) < 3 || y1.saturating_sub(y0) < 3 {
        return 0.0;
    }
    let mut sum = 0f64;
    let mut sum_sq = 0f64;
    let mut n = 0f64;
    for yy in (y0 + 1)..(y1 - 1) {
        for xx in (x0 + 1)..(x1 - 1) {
            let c = gray.get_pixel(xx, yy).0[0] as f64;
            let lap = -4.0 * c
                + gray.get_pixel(xx, yy - 1).0[0] as f64
                + gray.get_pixel(xx, yy + 1).0[0] as f64
                + gray.get_pixel(xx - 1, yy).0[0] as f64
                + gray.get_pixel(xx + 1, yy).0[0] as f64;
            sum += lap;
            sum_sq += lap * lap;
            n += 1.0;
        }
    }
    if n == 0.0 {
        return 0.0;
    }
    let mean = sum / n;
    (sum_sq / n - mean * mean).max(0.0)
}

fn crop_laplacian(gray: &GrayImage, x: f64, y: f64, w: f64, h: f64, pad: f64) -> f64 {
    laplacian_variance(gray, Some((x, y, w, h, pad)))
}

/// 64-bit difference hash: 9x8 grayscale, horizontal gradient bits.
fn difference_hash(gray: &GrayImage) -> u64 {
    let small = image::imageops::resize(gray, 9, 8, image::imageops::FilterType::Triangle);
    let mut hash = 0u64;
    let mut bit = 0u32;
    for y in 0..8u32 {
        for x in 0..8u32 {
            if small.get_pixel(x, y).0[0] > small.get_pixel(x + 1, y).0[0] {
                hash |= 1u64 << (63 - bit);
            }
            bit += 1;
        }
    }
    hash
}
