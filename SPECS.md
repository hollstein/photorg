# SPECS.md — photorg specification

`photorg` — organize photos from the command line. A Swiss Army knife:
one binary, many small single-purpose tools.

## CLI grammar

```
photorg [tool] [options] [input folder / input file]
```

- `<tool>` is a subcommand; new tools are added as subcommands.
- `[input]` is a single file or a single folder (tool-specific meaning).
- Exit codes: `0` success (skipped files are not failures), `1` runtime
  failure (input missing/unreadable, or any rename failed), `2` usage error.

## Tools

### `date-rename` (v1)

Rename image/photo files by the date the picture was taken.

```
photorg date-rename [--apply] <input>
```

- **Dry-run by default.** Without `--apply` only the plan is printed and
  nothing on disk changes. `--apply` is the only option besides the input.
- **Scope.** Input file ⇒ just that file. Input folder ⇒ only its direct
  files (top level, **not recursive**); subfolders are ignored. Files are
  processed in sorted name order. Symlinks are skipped.
- **Which files.** Only regular files whose extension (case-insensitive) is
  in the allowlist: `jpg jpeg png gif webp avif bmp tif tiff heic heif` and
  RAW: `cr2 nef arw dng raf orf rw2`. Everything else is ignored (skipped).
- **Date taken.** Taken from metadata, in this priority order:
  1. EXIF `DateTimeOriginal`
  2. EXIF `DateTimeDigitized` (CreateDate)
  3. EXIF `DateTime` (ModifyDate)
  4. XMP `DateCreated` / `DateTimeOriginal` if exposed by the parser
     (best-effort in v1; EXIF above is the must-have path)

  The stored **wall-clock time is used as-is** — no timezone conversion,
  EXIF offset tags are ignored. Invalid calendar values (e.g. `0000:00:00
  00:00:00`) count as "no date". Files without any usable date are skipped.
- **New name.** `<YYYYMMDD>-<HH:MM:SS>-<original stem>.<original extension>`
  e.g. `20240101-12:30:45-IMG_1234.jpg`. The colon in the time is part of
  the format (Linux-first). Stem and extension case are preserved exactly;
  the file stays in its directory.
- **Idempotency.** If the stem already starts with a `YYYYMMDD-HH:MM:SS-`
  prefix, the file is skipped as already renamed — regardless of whether
  that timestamp matches the EXIF date, and regardless of whether the file
  still has usable metadata. Already-renamed files are never touched again.
- **Collisions.** `rename` must never overwrite. If the target name is
  taken (on disk or by an earlier planned rename in this run), append
  `-2`, `-3`, … before the extension until free.
- **Output.** One `old -> new` line per planned/performed rename,
  `SKIP <name> (<reason>)` per skipped file, then a summary line
  (`Would rename X, skipped Y, errors Z` in dry-run;
  `Renamed X, skipped Y, errors Z` with `--apply`).
  Per-file errors are reported and processing continues.

#### Acceptance criteria

- Dry-run on a folder leaves every file untouched but prints the full plan.
- `--apply` produces exactly the planned names (incl. collision suffixes).
- Files without EXIF date, with invalid EXIF date, with unlisted extension,
  and files in subfolders are untouched and reported as skipped/ignored.
- Re-running `--apply` after a successful run renames nothing further.
- A single file as input works the same way.

### `organize`

Sort photos by quality and subject using small local vision models —
**no image ever leaves the machine, and no server is involved**:
inference runs in-process (ONNX via `ort`). Models (~115 MB total,
mostly MUSIQ) download once into `~/.cache/photorg/models/`
(override: `PHOTORG_MODEL_DIR`; `PHOTORG_OFFLINE=1` forbids downloads).

```
photorg organize [--apply] <input>
```

- **Dry-run by default.** Without `--apply` only the plan is printed.
  Feature analysis results are cached either way (see below), so
  re-runs are fast and resumable.
- **Scope.** Input folder ⇒ its direct files (top level, not
  recursive); input file ⇒ just that file, organized in its parent
  folder. Already-organized photos in `original/` are picked up for
  resume (missing category copies are completed, existing ones are
  not duplicated). Decodable formats only: `jpg jpeg png gif webp bmp
  tif tiff`; HEIC/AVIF/RAW are skipped with a reason.
- **Move + copies.** With `--apply`, each photo is first **moved** into
  a newly created `original/` subdir, then **copied** into one or more
  category folders (multiple copies allowed): `great`, `bad`,
  `duplicates`, `panoramas`, `people`, `portraits`. Renames/copies
  never overwrite (collision suffixes `-2`, `-3`, …).
- **Features (per photo, cached).** From four tiny ONNX models:
  YuNet (faces + landmarks), YOLOv5n (person boxes), MediaPipe
  FaceMesh (478 landmarks → eye-aspect-ratio), MUSIQ (quality score
  per face crop). Plus EXIF orientation handling, full-resolution
  Laplacian detail, and a 64-bit difference hash.
- **Cache.** `<target>/.photorg/organize-cache.json` stores features
  keyed by (name, size, mtime). A cache hit needs no model inference;
  classification rules can be tuned without re-analysis. Delete the
  file to force re-analysis.
- **Quality defects ⇒ `bad` only:** eyes closed (both-eyes EAR < 0.10
  on a frontal face ≥70px), person blurry (MUSIQ < 26 on the *largest*
  judged face ≥100px — a plain Laplacian threshold does not separate
  blur from foggy/low-texture scenes), or a face clipped at the frame
  edge.
- **Subjects ⇒ also copied to the specific folder (only if not
  `bad`):** `portraits` (large face, ≤2 persons), else `people`
  (persons or faces detected), else `panoramas` (no people detected).
  Every non-bad, non-duplicate photo also lands in `great/`.
- **Duplicates:** photos whose EXIF times (fallback: filename
  timestamp prefix) are ≤30 s apart and whose dHash distance ≤10 form
  a group (chaining allowed). The best-scoring member (defect-free,
  then sharper/MUSIQ) gets its normal categories; all others go only
  to `duplicates/`.
- **Output.** One line per photo (`name -> original/, great/, people`
  plus the reason for `bad`/`duplicates`), `SKIP` lines, summary
  (`Would organize X, skipped Y, errors Z` / `Organized X, …`).
  Per-file errors are reported and processing continues. Progress
  during (potentially minutes-long) analysis — `[n/total] file`
  counters, organizing lines, elapsed time — goes to stderr so
  stdout stays machine-parseable.
- **Re-running on an organized folder.** A successful `--apply`
  stamps the folder (`.photorg/organize-meta.json`:
  `{tool_version, feature_version, rules_version}`) and writes a
  content-hash manifest (`.photorg/organize-manifest.json`).
  - Same stamp, no new top-level photos → prints
    `Already organized with photorg X — nothing to do`, exit 0.
  - Same stamp, new top-level photos → only the new photos are
    organized into the existing structure.
  - Older stamp → **reconcile, then re-run from `original/`**:
    photos found only in category folders are first copied back into
    `original/` (matched by SHA-256; dry-run shows `ADOPT …` lines),
    then everything is re-classified. Category copies the current
    rules would no longer place there are reported as `STALE …` on
    stderr and left untouched (never deleted). The stamp/manifest
    are rewritten only on a fully successful `--apply`.
  - Newer stamp (downgrade) → refuse with an error, change nothing.
  - No stamp but an organized structure (`original/`/categories
    present) counts as stale.
- **Known limitations (v1).** Composition/aesthetics beyond the
  defects above are not judged. MUSIQ margins are narrow (blurry
  faces 18–26 vs sharp 27–64 on the calibration set); squinting can
  still trip the eyes test. Thresholds live in `src/classify.rs`.

#### Acceptance criteria

- Dry-run prints the full plan and moves/copies nothing (cache may be
  written).
- `--apply` moves originals into `original/` and copies exactly the
  planned categories; re-running is a no-op (no `-2` copies).
- A folder with a burst of near-identical shots yields one winner in
  its categories and the rest in `duplicates/`.
- Blurry-subject photos (low MUSIQ on the main face) land in `bad/`,
  including when the rest of the frame is sharp.
- Missing models with `PHOTORG_OFFLINE=1` fail cleanly (exit 1,
  models untouched, photos untouched); with network, models download
  into the cache dir automatically on first use.
- Single-file input organizes just that file in its parent folder.
- ~272 photos analyze in ~3 min on the reference laptop (i7-7500U,
  release build); cached re-runs are near-instant.

## Roadmap (not v1)

Ideas to evaluate later, each as its own tool under the same grammar:

- Duplicate detection (hashes / perceptual similarity)
- Further ML-based tagging/classification beyond `organize`
  (runtime ML inside photorg via `ort`, independent of any coding
  model used to develop it)
- Folder-to-structure organizer (by date/camera), metadata editor tools

Behaviour is only binding once it moves into a tool section above with
acceptance criteria.
