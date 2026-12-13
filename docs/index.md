# photorg

Organize photos from the command line — a Swiss Army knife for your photo library. One Rust binary, many small tools. All destructive operations are dry-run by default (`--apply` to execute); nothing ever overwrites a file.

## Tools

### `date-rename`

Rename photos by the date taken (EXIF, wall-clock as stored):

```sh
photorg date-rename [--apply] <folder-or-file>
# -> 20261205-11:37:03-<original name>.jpg
```

Already-renamed files (timestamp prefix present) are skipped. Top level only, no recursion.

### `organize`

Sort photos into `original/` plus quality/subject folders (`great`, `bad`, `duplicates`, `panoramas`, `people`, `portraits`) using small local ONNX models (faces, persons, eye aspect ratio, MUSIQ sharpness) — no image leaves the machine, no server stays running:

```sh
photorg organize [--apply] <folder-or-file>
```

Models download once to `~/.cache/photorg/models/`. Feature results are cached in the target folder (`.photorg/organize-cache.json`), so re-runs are fast. A successful `--apply` stamps the folder with the tool version: same-version re-runs skip (or process only newly added photos); older stamps reconcile category-only files back into `original/` (matched by SHA-256) and re-classify.

Duplicates are detected by EXIF-time vicinity (≤30 s) plus perceptual-hash similarity; the best shot of a group keeps its categories, the rest go to `duplicates/`.

## Build

```sh
cargo build --release   # needs a C linker (cc) and ar
cp target/release/photorg ~/.local/bin/
```

## License

MIT. Full specification: `SPECS.md` in the repository. How `organize` decides: [heuristics](organize.md). Changes: [Changelog](changelog.md).
