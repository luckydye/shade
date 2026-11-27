<p align="center">
  <img src="docs/assets/icon.png" width="112" alt="Shade">
</p>

<h1 align="center">Shade</h1>

<hr>

<p align="center">
  Photo editor and media library for macOS and Windows.<br>
  Edits stay adjustable. Files stay where they are.
</p>

<p align="center">
  <a href="https://github.com/luckydye/shade/releases/latest"><img src="https://img.shields.io/badge/release-latest-2563eb?style=flat-square&amp;labelColor=1b1b1b" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/macOS-11%2B-1b1b1b?style=flat-square" alt="macOS 11+">
  <img src="https://img.shields.io/badge/Windows-x86__64-1b1b1b?style=flat-square" alt="Windows x86_64">
  <img src="https://img.shields.io/badge/Rust-1b1b1b?style=flat-square" alt="Rust">
  <img src="https://img.shields.io/badge/wgpu-1b1b1b?style=flat-square" alt="wgpu">
  <img src="https://img.shields.io/badge/ACEScct-1b1b1b?style=flat-square" alt="ACEScct">
</p>

<p align="center">
  <a href="https://github.com/luckydye/shade/releases/latest"><b>Download the latest release</b></a>
  &nbsp;·&nbsp;
  <a href="docs/index.md"><b>Read the docs</b></a>
</p>

<p align="center">
  <img src="docs/assets/editor.png" width="100%" alt="Shade editing a rose photo with an adjustment layer">
</p>

Shade opens a folder or an S3 bucket, edits the images without touching the originals, and exports when you are done. Edits are non-destructive and rendered on the GPU through wgpu. The same Rust pipeline runs the desktop, mobile, and web builds.

## Features

- **Layers.** Adjustment, image, and text layers with groups, blend modes, and opacity. Crop, straighten, flip, and rotate the output frame. Edits live in the library database and reapply when you reopen an image.
- **Ten adjustments.** Tone, curves, Ls curve, color with lift/gamma/gain wheels, HSL, vignette, sharpen, denoise, grain, and glow. Save a stack as a preset, keep versions as snapshots, or copy edits to another image with `⌘C` / `⌘V`.
- **RAW and HDR.** JPEG, PNG, TIFF, WebP, EXR, and RAW from Canon, Nikon, Sony, Fujifilm, Olympus, Panasonic, and Phase One. Export as PNG or JPEG.
- **Masks.** Linear and radial gradients, brush strokes, and SAM2 click-to-select. Masks invert and transfer between layers, and stay editable.
- **Library.** Local folders, S3 buckets, and Canon cameras over CCAPI. Star ratings, collections, search, batch export, and optional SigLIP2 auto-tagging.
- **Peer sync.** Pair two Shade apps and sync thumbnails, ratings, tags, and edits. When both sides changed an edit, the newer one wins.

Subject selection needs the SAM2.1 model and auto-tagging needs SigLIP2. Neither is vendored. [docs/index.md](docs/index.md) covers both.

## Install

### macOS

Download `Shade-*-aarch64-apple-darwin.dmg` from the [latest release](https://github.com/luckydye/shade/releases/latest), open it, and drag Shade to Applications. Requires macOS 11 or newer on Apple silicon; the release is arm64 only.

The app is ad-hoc signed, so Gatekeeper blocks the first launch. Right-click Shade and choose Open, or allow it in System Settings.

### Windows

Download `Shade-*-x86_64-pc-windows-msvc.zip`, extract it, and run `Shade.exe` from the same folder as the included DLLs. The build is not code-signed, so SmartScreen may ask for confirmation: choose More info, then Run anyway.

### From source

```sh
git clone https://github.com/luckydye/shade
cd shade
cargo run -p shade-desktop
```

On macOS, install the Metal shader toolchain first:

```sh
xcodebuild -downloadComponent MetalToolchain
```

With [Task](https://taskfile.dev):

```sh
task dev       # run the desktop app
task build     # macOS bundle at target/release/bundle/Shade.app
task install   # build and copy to /Applications
```

### Web and mobile

```sh
bun install
task web:wasm  # needs wasm-pack
task web:dev   # needs Bun
task mobile:dev
task ios:sim   # needs Xcode
task android:run  # needs the Android NDK
```

The web build is a development front end. The iOS and Android builds are unfinished.

## Shortcuts

| Action | Shortcut |
| --- | --- |
| Open | `⌘O` |
| Export | `⌘E` |
| Library / Editor | `⌘1` / `⌘2` |
| Undo / Redo | `⌘Z` / `⌘⇧Z` |
| Copy / Paste edits | `⌘C` / `⌘V` |
| Previous / Next image | `←` / `→` |
| Fit / Zoom | `⌘0` / `⌘+` / `⌘-` |
| View without adjustments | `\` |
| Delete layer | `Delete` |
| Previous / Next library | `[` / `]` |
| Toggle selection in the library | `Space` |

On Windows, use `Ctrl` in place of `⌘`.

## Platform support

| Platform | Status |
| --- | --- |
| macOS 11+, Apple silicon | Supported. DMG release. |
| Windows x86_64 | Supported. ZIP release. |
| Web (WASM) | Development build in `shade-web`. |
| iOS | Development build in `shade-mobile`. Unfinished. |
| Android | Development build in `shade-mobile`. Unfinished. |

## Docs

- [Architecture and optional models](docs/index.md)
- [UI system](docs/ui-system.md)
- [File fingerprints and peer sync](docs/distributed-file-identification.md)
- [shade-lib embedding notes](docs/todo.md)

`cargo run -p shade-cli -- --help` lists the command-line tools. `task --list` lists the build targets.
