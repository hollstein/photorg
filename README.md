# photorg

Organize photos from the command line — a Swiss Army knife for your photo library. One Rust binary, many small tools. Dry-run by default, never overwrites.

## Tools

### `date-rename` — rename by EXIF date taken

```sh
photorg date-rename [--apply] <folder-or-file>
# IMG_1234.jpg -> 20240115-10:30:45-IMG_1234.jpg
```

Already-renamed files are skipped. Top level only.

### `organize` — sort by quality & subject (local models, offline)

```sh
photorg organize [--apply] <folder-or-file>
```

Moves photos to `original/`, copies them into `great/ bad/ duplicates/ panoramas/ people/ portraits/` — faces, persons, closed eyes and blurry people detected with small ONNX models. No image leaves the machine, no server stays running. Models download once to `~/.cache/photorg/models/`; results cached in `.photorg/` for fast re-runs.

## Build

```sh
cargo build --release   # needs a C linker (cc) and ar
cp target/release/photorg ~/.local/bin/
```

## Docs

📖 **<https://hollstein.github.io/photorg/>** — tools, the full `organize` heuristics, and the [changelog](https://hollstein.github.io/photorg/changelog/). Source: [`docs/`](docs/) (Zensical, deployed via GitHub Pages).

## License

MIT — see [LICENSE](LICENSE). Specs: [SPECS.md](SPECS.md) · Workflow: [AGENTS.md](AGENTS.md)
