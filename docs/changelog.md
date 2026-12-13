# Changelog

Versioning: **MAJOR** = new tool · **MINOR** = update/feature · **PATCH** = bugfix/docs.

## 1.0.1 — 2026-12-13

- Docs: detailed `organize` heuristics page; Pages link in README. No code changes.

## 1.0.0 — 2026-12-13

- New tool `organize`: moves photos to `original/` and copies them into `great/`, `bad/`, `duplicates/`, `panoramas/`, `people/`, `portraits/` using local ONNX models (YuNet faces, YOLOv5n persons, FaceMesh eye-aspect-ratio, MUSIQ sharpness on people). No image leaves the machine; models download once to the user cache. Dry-run by default, features cached in-folder.
- Duplicate grouping by EXIF-time vicinity + perceptual hash; best shot wins, rest to `duplicates/`.
- Progress logging on stderr (analysis counters, elapsed time); stdout stays parseable.
- Re-run semantics: version stamp + SHA-256 manifest in `.photorg/`. Same stamp skips (new top-level photos still processed); older stamp reconciles category-only files back into `original/` and re-classifies; newer stamp is refused.

## 0.1.1 — 2026-12-13

- Short README, MIT LICENSE.
- Versioning scheme documented in `AGENTS.md`.

## 0.1.0 — 2026-12-13

- Initial release: `date-rename` — rename by EXIF date taken (`YYYYMMDD-HH:MM:SS-<name>`), dry-run by default, top-level only, wide extension allowlist incl. RAW, collision suffixes, never overwrites.
- Files already carrying a timestamp prefix are skipped as already renamed.
