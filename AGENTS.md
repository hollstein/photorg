# AGENTS.md — How we work on photorg

`photorg` is a Rust CLI ("Swiss Army knife") to organize photos from the
command line. Product behaviour lives in [`SPECS.md`](./SPECS.md); this file
records *how* we work. If the two disagree, `SPECS.md` wins for behaviour and
this file wins for process — and fix the other one in the same change.

## Repository & Git Flow

- Default branch: `main` (always releasable). Integration branch: `dev`.
- `main` is only merged into from `dev`, `release/*`, and `hotfix/*` — never
  commit directly to `main` or `dev`.
- Features: branch `feature/<name>` from `dev`, merge back with `--no-ff`.
- Releases: branch `release/<version>` from `dev`, merge to `main` *and*
  back to `dev`, tag `vX.Y.Z` on `main` (see "Versioning" below). Bump
  `version` in `Cargo.toml` on the release branch and commit the resulting
  `Cargo.lock` change with it.
- Hotfixes: branch `hotfix/<name>` from `main`, merge to `main` and `dev`.
- Conventional Commits: `feat:`, `fix:`, `docs:`, `test:`, `refactor:`,
  `chore:` (optionally with scope, e.g. `feat(date-rename): …`).
- Every behavioural change updates `SPECS.md` in the same branch.

## Versioning

`MAJOR.MINOR.PATCH` (SemVer-style), tagged `vX.Y.Z` on `main`:

- **MAJOR** — a new tool is added (e.g. shipping a second tool bumps it);
  MINOR and PATCH reset to `0`.
- **MINOR** — updates/features to existing tools; PATCH resets to `0`.
- **PATCH** — bugfixes (and docs/chore-only releases).

`v0.1.0` was the initial release (first tool, `date-rename`); the scheme
applies from the next release onward.

## Toolchain & commands

- Stable Rust (edition 2021). No nightly features without discussion.
- `cargo build` — build
- `cargo test` — full test suite (unit + integration)
- `cargo clippy --all-targets -- -D warnings` — must be clean
- `cargo fmt --check` — formatting must be clean

All four must pass before a `feature/*` branch is merged into `dev`.

## Code rules

- **Never panic on bad input.** A corrupt/odd photo file is a `SKIP`, not a
  crash. No `unwrap()`/`expect()` on data derived from files or users; use
  typed errors and per-file error reporting.
- **Never overwrite.** Renames must refuse to clobber an existing file;
  re-check existence immediately before renaming.
- **Dry-run is the default** for anything destructive. Mutating operations
  require an explicit flag (`--apply`); listing/planning is the default.
- Dependencies: maintained crates only, minimal feature sets. Prefer pure-Rust
  where practical (metadata: `kamadak-exif`; CLI: `clap`; dates: `chrono`;
  vision (organize): `ort` + `image`).
- Keep modules small: `cli` (parsing), `commands/*` (one tool each),
  `metadata` (extraction/validation), `naming` (pure name logic — easily
  unit-testable), `scan` (filesystem traversal), `vision` (ONNX model
  download/inference), `features` (extracted-feature + cache types),
  `classify` (pure categorization rules — easily unit-testable).
- `organize` downloads its ONNX models once into the user cache dir
  (`~/.cache/photorg/models`); images never leave the machine. Never
  commit model files or the feature cache to the repo.
- Deterministic output: process files in sorted order; summary line at the
  end; human-readable `old -> new` lines on stdout, errors on stderr.

## Testing

- Pure logic (naming, date validation, collision handling) gets unit tests.
- CLI behaviour gets integration tests (`assert_cmd` + `tempfile`) against
  real temporary directories, including: dry-run changes nothing,
  `--apply` renames, missing/invalid EXIF ⇒ skipped, subfolders untouched,
  single-file input, uppercase extensions, names with spaces.
- Test fixtures: generate minimal EXIF-bearing images in test code where
  possible instead of committing binaries.

## Docs

- `SPECS.md` — features & behaviour (source of truth for the app).
- `AGENTS.md` — this file (source of truth for the workflow).
- `README.md` — short user-facing intro + usage.
