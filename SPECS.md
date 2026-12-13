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

## Roadmap (not v1)

Ideas to evaluate later, each as its own tool under the same grammar:

- Duplicate detection (hashes / perceptual similarity)
- ML-based tagging/classification (e.g. ONNX models via `ort`, or
  `candle`/`linfa` in pure Rust) — runtime ML inside photorg, independent
  of any coding model used to develop it
- Folder-to-structure organizer (by date/camera), metadata editor tools

Behaviour is only binding once it moves into a tool section above with
acceptance criteria.
