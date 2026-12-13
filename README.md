# photorg

Organize photos from the command line — a Swiss Army knife for your photo library.

## Tools

### `date-rename`

Rename photos by the date they were taken (EXIF metadata):

```sh
photorg date-rename [--apply] <folder-or-file>
```

- New name: `YYYYMMDD-HH:MM:SS-[original name].[ending]`
- Dry-run by default — `--apply` to actually rename
- Already-renamed files are skipped

### `organize`

Sort photos into `original/` plus quality/subject folders (`great`,
`bad`, `duplicates`, `panoramas`, `people`, `portraits`) with small
local vision models — nothing leaves the machine, no server needed:

```sh
photorg organize [--apply] <folder-or-file>
```

- Dry-run by default — `--apply` to actually move/copy
- Models download once to `~/.cache/photorg/models/`; results are
  cached in the folder (`.photorg/organize-cache.json`) for fast re-runs

## Build

```sh
cargo build --release
cp target/release/photorg ~/.local/bin/
```

## License

MIT — see [LICENSE](LICENSE). Specs: [SPECS.md](SPECS.md) · Workflow: [AGENTS.md](AGENTS.md)
