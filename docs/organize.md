# `organize` — how it decides

`photorg organize [--apply] <folder-or-file>` moves photos into `original/` and copies each into one or more of `great/`, `bad/`, `duplicates/`, `panoramas/`, `people/`, `portraits/`. Dry-run by default; `--apply` executes. No image leaves the machine and no server is involved: four small ONNX models run in-process via `ort`, extracted features are cached in the target folder, and deterministic rules (below) turn features into folders.

## Pipeline per photo

1. **Decode** with EXIF orientation applied. Working copy at max 1024 px for detection; face/person statistics are measured at full resolution (downscaling would smooth away the very blur being measured).
2. **Models:**
   - **YuNet** (228 KB) — faces + 5 landmarks (eyes, nose, mouth corners), score ≥ 0.6.
   - **YOLOv5n** (3.8 MB) — person boxes (COCO class 0), confidence ≥ 0.35.
   - **MediaPipe FaceMesh** (4.7 MB, ONNX) — 478 landmarks on a +50 %-padded full-res face crop; used for the eye-aspect ratio.
   - **MUSIQ** (108 MB) — no-reference quality score (0–100) per face crop, 224×224.
3. **Features cached** to `<folder>/.photorg/organize-cache.json`, keyed by (name, size, mtime): face boxes/scores/frontality/EAR/Laplacian/MUSIQ, person boxes/Laplacian, whole-frame Laplacian, 64-bit dHash, EXIF taken-time. Cache hits skip inference entirely.

Models download once to `~/.cache/photorg/models/` (`PHOTORG_MODEL_DIR` overrides; `PHOTORG_OFFLINE=1` forbids downloads). Supported formats: `jpg jpeg png gif webp bmp tif tiff`; HEIC/AVIF/RAW are skipped with a reason.

## Quality defects → `bad/`

A photo with any defect goes **only** to `bad/` (plus `original/`):

- **Eyes closed** — a *frontal* face (landmark symmetry: nose centered between eyes, eyes level, mouth below nose) of at least 70 px width whose **both** eye-aspect ratios are < 0.10. EAR = (‖p2−p6‖ + ‖p3−p5‖) / 2‖p1−p4‖ over FaceMesh eye contours. Requiring both eyes avoids single-landmark fit errors; frontality avoids profile faces fitting garbage. Squinting smiles measure ≈0.11–0.12, hence the 0.10 threshold.
- **Person blurry** — MUSIQ score of the **largest** judged face (≥100 px) < 26. Only the largest face counts: in group photos a distant/profile face often scores low without the photo being blurry, while a soft main subject means the shot failed. If no face qualifies (backs to camera), the largest person crop is judged instead. A plain Laplacian threshold was tested and rejected: sharp-but-foggy/low-texture scenes score *lower* than blurry detailed ones (calibration set of 272 photos: blurry faces 18–26, sharp faces 27–64, incl. fog and dim indoor scenes).
- **Face cut off** — any face box touching the frame edge (within 0.5 %).

## Subjects (only when not `bad`)

- **`portraits/`** — largest face ≥15 % of image width or ≥22 % of height, and at most 2 persons detected.
- **`people/`** — otherwise, if any person box or face was detected.
- **`panoramas/`** — no persons and no faces detected (scenic/other).

Every non-bad photo also goes to `great/`. Multiple copies are normal: a great portrait lands in both `great/` and `portraits/`.

## Duplicates

Photos are duplicates when their taken times (EXIF; fallback: filename timestamp prefix) are **≤30 s apart** *and* their 64-bit difference hashes are within **Hamming distance 10** (9×8 grayscale gradient hash on the working image). Grouping chains (A~B, B~C ⇒ one group). The winner — by quality score: defect-free first, then whole-frame sharpness, face detail and MUSIQ — keeps its normal categories; all others go **only** to `duplicates/`, even if individually decent.

## Re-running on an organized folder

A successful `--apply` writes `.photorg/organize-meta.json` (stamp: tool + feature + rules versions) and `.photorg/organize-manifest.json` (SHA-256, size, categories per photo in `original/`).

- **Same stamp, nothing new** → `Already organized … — nothing to do`, exit 0.
- **Same stamp, new top-level photos** → only the new photos are organized.
- **Older stamp** → reconcile first: photos found only in category folders are copied back into `original/` (matched by SHA-256; dry-run prints `ADOPT …`), then everything is re-classified from `original/`. Copies in folders the current rules would no longer choose are reported as `STALE …` and left untouched — user files are never deleted.
- **Newer stamp** → refused, nothing changes.

Progress (analysis counters, elapsed time) goes to stderr; stdout keeps one parseable line per photo plus the summary.

## Limitations

Composition and aesthetics beyond the defects above are not judged. MUSIQ margins are narrow; squinting can still trip the eyes test. Thresholds live in `src/classify.rs` and can be re-tuned without re-running inference (features are cached). Reference speed: ~272 photos in ~3 min on an i7-7500U laptop (release build).
