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

## Build

```sh
cargo build --release
cp target/release/photorg ~/.local/bin/
```

## License

MIT — see [LICENSE](LICENSE). Specs: [SPECS.md](SPECS.md) · Workflow: [AGENTS.md](AGENTS.md)
