# Go Image Toolbox

[![codecov](https://codecov.io/gh/lz-wang/image-tool-box/graph/badge.svg?token=UW9vZvWwxY)](https://codecov.io/gh/lz-wang/image-tool-box)
[![skills.sh](https://skills.sh/b/lz-wang/image-tool-box)](https://skills.sh/lz-wang/image-tool-box)

> **中文文档**：[README.md](./README.md)

> External dependencies are documented in [Native tools](docs/agents/build-bins.md).
>
> CI builds the following platforms in parallel:
>
> - macOS amd64 / arm64
> - Linux amd64 / arm64
> - Windows amd64 / arm64
>
> Release artifacts: macOS / Linux are packaged as `.tar.gz`, Windows as `.zip`; Windows executables and the bundled compression tools all carry the `.exe` extension.

Run `make help` for local targets. Use `make ci` for the [local build and tests](docs/guides/server-en.md) without MinIO.

## Linux compatibility

CI S3 acceptance uses `scripts/start-ci-minio.sh` to build a temporary test service from a fixed MinIO release source. Real integration and CLI E2E tests continue when official images are unavailable, without a third-party image replacement.

Official Linux amd64 / arm64 native components are built and validated against the project's **glibc 2.28 compatibility baseline**. The `compress` tools require glibc >= 2.28; the barcode reader is fully statically linked and has no dynamic glibc symbol dependency. Other Go-implemented features are not rejected at startup when this requirement is absent. Alpine Linux / musl is not currently supported.

| System | `compress` support |
|--------|--------------------|
| CentOS 7 (glibc 2.17) | ❌ |
| Ubuntu 18.04 (glibc 2.27) | ❌ |
| Rocky / AlmaLinux 8 (glibc 2.28) | ✅ |
| Debian 10+ | ✅ |
| Ubuntu 20.04+ | ✅ |

CI builds bundled Linux compressors in `manylinux_2_28` and checks both their highest `GLIBC_*` symbol version and dynamic-library dependencies. Release archives contain only `itb`; the compressors remain embedded and are extracted on demand into the user cache.

## Install

After a new version is released, install it with Homebrew (macOS / Linux):

```bash
brew tap lz-wang/tap
brew install lz-wang/tap/itb
```

After installing, verify with `itb --version` (or `itb version`).

> [!WARNING]
> **macOS runtime note**
>
> If running the binary on macOS reports "cannot verify developer", and you have to manually allow it under "Security & Privacy" every time, for internal use you can strip the `quarantine` attribute right after downloading or extracting:
>
> ```bash
> xattr -d com.apple.quarantine your_binary
> ```

> **File safety:** when an explicit `<dst>` is provided, the output must not resolve to the same file as any input resource, including equivalent paths, hard links, and symbolic links. `resize`, `crop`, `rotate`, and `watermark` may derive a default destination when `[dst]` is omitted; `convert` requires `<dst>`. Use `compress --in-place` for in-place compression.

## Image Toolbox Skill

The Chinese-language [`image-tool-box` Skill](skills/image-tool-box/SKILL.md) helps agents select an `itb` command or HTTP endpoint. Agents load references for installation, still images, [animations](skills/image-tool-box/references/animation.md), [inspection and quality comparison](skills/image-tool-box/references/analysis.md), barcodes, S3, and the HTTP API as needed.

Install the Skill and `itb` separately. With Node.js and the [Skills CLI](https://github.com/vercel-labs/skills), choose one command to install, check for updates, or update only this Skill.

```sh
npx skills add lz-wang/image-tool-box --skill image-tool-box
npx skills check image-tool-box
npx skills update image-tool-box
```

For a manual installation, select the required Git tag. Copy the entire `skills/image-tool-box/` directory to the agent’s Skill search directory. See [installation and upgrades](skills/image-tool-box/references/installation.md) and [recent changes](skills/image-tool-box/references/changes.md).

## Quick start

Run `itb compress photo.png` to create `photo_compressed.png` and keep the original.

Before upload, use `itb inspect --strict --full-decode --format json animation.webp` to check every frame of a GIF, animated WebP or APNG. The command returns a nonzero exit code if any frame fails to decode.

Use `itb resize --width 320 input.gif small.webp` to keep the animation. Use `itb convert --frame 0 input.gif poster.png` to extract a still.

- [Animation conversion, editing and verification](docs/guides/animation-en.md)
- [Image processing and inspection](docs/guides/images-en.md)
- [Barcodes](docs/guides/barcodes-en.md)
- [HTTP server](docs/guides/server-en.md)
- [S3 storage](docs/guides/s3-en.md)
- [HTTP API](docs/guides/api.md) · [Deployment](docs/guides/deployment.md)

## License

The project's own code is licensed under [MITNC-1.0](./LICENSE) (MIT + NO CLAUDE License). For the bundled third-party tools, see [LICENSE-THIRD-PARTY.md](./LICENSE-THIRD-PARTY.md).
