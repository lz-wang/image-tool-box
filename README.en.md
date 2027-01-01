# Image Tool Box

[![codecov](https://codecov.io/gh/lz-wang/image-tool-box/graph/badge.svg?token=UW9vZvWwxY)](https://codecov.io/gh/lz-wang/image-tool-box)
[![skills.sh](https://skills.sh/b/lz-wang/image-tool-box)](https://skills.sh/lz-wang/image-tool-box)

[中文文档](./README.md)

`itb` is a Rust CLI and HTTP service. Process images, edit animations, compare quality and read or generate barcodes. The CLI also manages objects in S3-compatible storage.

## Upgrade from v0.12.x

**v0.13.0 changes the CLI and several JSON schemas.** Update scripts before you upgrade. Test on copies. Use `itb --version`, `--json` and `-o FILE`. Writes refuse existing destinations by default. HTTP v1 keeps its form fields.

| v0.12.x | v0.13.0 |
| --- | --- |
| `itb resize a.jpg b.jpg --width 800 --height 600 --mode fill` | `itb resize a.jpg --size 800x600 --fit fill -o b.jpg` |
| `itb convert --frame 0 a.gif b.png` | `itb anim frame a.gif --index 0 -o b.png` |
| `animation extract --time 1s` | `anim frame --at 1s` |
| `barcode generate` | `barcode encode` |
| `s3 upload / download / delete` | `s3 put / get / rm` |
| `itb.compress.v1` | `itb.compress.v2` |

See the [migration table](docs/guides/images-en.md#cli) and [S3 policies](docs/guides/s3-en.md). Old WebP files can lose transparency or decode to different pixels. Keep originals and check against trusted sources.

## Installation

Use Homebrew on macOS or Linux.

```sh
brew tap lz-wang/tap
brew install lz-wang/tap/itb
itb --version
```

[GitHub Releases](https://github.com/lz-wang/image-tool-box/releases) provides amd64 and arm64 packages for macOS and Linux (`.tar.gz`) and Windows (`.zip`). Check the matching `.sha256` file. Extract the archive into a new directory. Add the directory with `itb` or `itb.exe` to PATH. The packages include shell completions. Compression and barcode detection run inside the executable. Linux releases use static musl linking.

Use Rust 1.101 or later for source builds. `make build` creates `itb` in the repository root. You can also use Cargo.

```sh
cargo build --release --locked
./target/release/itb --help
```

For development, run `make setup` to fetch locked dependencies and check the tools. Use `make check` for formatting and Clippy checks. Run `make test` for tests. See [Build and packaging (Chinese)](docs/agents/build.md) for other targets and coverage requirements.

## Quick start

By default, stdout shows a human-readable summary with labeled values. In scripts, request `--json`, check the exit code and capture stderr separately. Pipes and redirection do not select JSON. See [Terminal and script output](docs/guides/images-en.md#cli).

Run these examples in a directory with the required inputs. Choose new output paths. Only `compress --in-place` can replace its input.

```sh
itb inspect photo.png --strict --full-decode --json
itb compress photo.png -q 80 -o small.png
itb resize photo.png --width 320 -o thumbnail.png
itb convert photo.png --lossless -o photo.webp
itb resize input.gif --width 320 -o small.webp
itb anim frame input.gif --index 0 -o poster.png
itb barcode encode qr 'https://example.org' -o qr.png
itb barcode decode qr.png --json
```

- [Still images, inspection, quality and script migration](docs/guides/images-en.md)
- [Animation processing](docs/guides/animation-en.md)
- [Barcode generation and decoding](docs/guides/barcodes-en.md)
- [S3-compatible storage](docs/guides/s3-en.md)
- [HTTP service](docs/guides/server-en.md) · [HTTP API](docs/guides/api.md) · [Deployment](docs/guides/deployment.md)

## Image Tool Box Skill

Install the Chinese [image-tool-box Skill](skills/image-tool-box/SKILL.md) separately. With Node.js and the [Skills CLI](https://github.com/vercel-labs/skills), select the command to install, check or update the Skill.

```sh
npx skills add lz-wang/image-tool-box --skill image-tool-box
npx skills check image-tool-box
npx skills update image-tool-box
```

For a specific version, copy the complete `skills/image-tool-box/` directory from the matching tag. See [installation](skills/image-tool-box/references/installation.md) and [changes](skills/image-tool-box/references/changes.md).

## License

[MITNC-1.0](LICENSE) covers the project's own code. See also [third-party licenses](LICENSE-THIRD-PARTY.md).
