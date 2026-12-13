# photorg

Organize photos from the command line — a Swiss Army knife for your
photo library.

```
photorg [tool] [options] [input folder / input file]
```

## Tools

### `date-rename`

Rename image files by the date they were taken (from EXIF metadata):

```
photorg date-rename [--apply] <folder-or-file>
```

New name: `YYYYMMDD-HH:MM:SS-[original name].[ending]`.
Dry-run by default — add `--apply` to actually rename. See
[`SPECS.md`](./SPECS.md) for the full specification and
[`AGENTS.md`](./AGENTS.md) for how the project is developed.

## Build

```
cargo build --release
cargo test
```
