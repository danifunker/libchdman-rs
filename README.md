# libchdman-rs

A Rust wrapper for the official MAME CHD core (`chd_file`).

This crate provides native support for reading, writing, and managing CHD (Compressed Hunks of Data) containers by wrapping the original MAME C++ source code. It ensures 100% feature parity with `chdman` by using the same core logic.

## Features

- **Native CHD Support**: Seek, read, and write at both hunk and byte levels.
- **Metadata Management**: Add, read, and delete CHD metadata.
- **Custom I/O**: Implement the `ChdIo` trait to provide your own I/O backends (e.g., in-memory, network, or custom encrypted filesystems).
- **Asynchronous Compression**: High-level `ChdCompressor` API for creating compressed CHDs from custom data sources.
- **chdman parity**: `hd`, `dvd`, `cd`, and `copy` modules cover `createhd`/`extracthd`, `createdvd`/`extractdvd`, `createcd`/`extractcd`, and `copy` byte-for-byte.
- **Zero Re-implementation**: Directly wraps MAME's `libutil/chd.cpp`.

For the full API surface and a chdman-flag-by-flag mapping see
[`docs/format-modules.md`](docs/format-modules.md) and
[`docs/chdman-mapping.md`](docs/chdman-mapping.md).

## Prebuilt archives vs. source builds

The crates.io package ships the subset of MAME's C++ source that the
wrapper compiles (`mame-chd-src/`, ~9 MB; see its `MAME_VERSION` for the
exact upstream tag and commit). Every build has two options:

### Prebuilt (recommended for most consumers)

Enable the `prebuilt` feature to download a pre-built static archive
matching your target triple from this crate's GitHub Releases. Nothing
C++ is compiled:

```toml
[dependencies]
libchdman-rs = { version = "0.289", features = ["prebuilt"] }
```

See ["Pre-built static archives"](#pre-built-static-archives-faster-ci-builds)
below for supported triples, glibc floors, and escape hatches.

### Source build

Without `prebuilt`, or with `LIBCHDMAN_FORCE_SOURCE=1`, `build.rs`
compiles the vendored source with your C/C++ toolchain (a C++20
compiler is required). A cold build takes well under a minute, and it
needs no network access. That makes it the route for targets outside
the prebuilt matrix, and for offline or sandboxed builds such as distro
packaging.

### Offline / distro packaging

`cargo vendor` captures everything needed. Because Cargo features are
additive, a packager can't switch off a `prebuilt` feature that a
downstream crate enables, so set the env var instead:

```bash
cargo vendor
LIBCHDMAN_FORCE_SOURCE=1 cargo build --release --offline
```

### Summary

| Need                                  | Use this                                   |
|---------------------------------------|--------------------------------------------|
| Fast CI, prebuilt target              | `prebuilt` feature                         |
| Unusual target not in prebuilt matrix | source build                               |
| Offline / distro packaging            | `LIBCHDMAN_FORCE_SOURCE=1` + `cargo vendor`|
| Custom MAME modifications             | git checkout, edit `mame-chd-src/`         |

## Usage

### Opening a CHD

```rust
use libchdman_rs::Chd;

let chd = Chd::open("game.chd", false, None).expect("Failed to open CHD");
let info = chd.info().expect("info");
println!("Version: {}, logical bytes: {}", info.version, info.logical_bytes);
println!("CD: {}, DVD: {}, HD: {}", info.is_cd, info.is_dvd, info.is_hd);
```

### Creating a hard-disk CHD

```rust
use libchdman_rs::hd::{create_from_path, HdCreateOptions};
use std::path::Path;

create_from_path(
    Path::new("disk.img"),
    Path::new("disk.chd"),
    HdCreateOptions::default(),
    &mut |p| eprintln!("{}/{}", p.bytes_done, p.bytes_total),
    &|| false,
)?;
```

### Creating a CD CHD from a CUE

```rust
use libchdman_rs::cd::{create_from_cue, CdCreateOptions};
use libchdman_rs::parse_codec_spec;
use std::path::Path;

create_from_cue(
    Path::new("game.cue"),
    Path::new("game.chd"),
    CdCreateOptions {
        codecs: parse_codec_spec("cdlz,cdfl,cdzl")?,
        ..CdCreateOptions::default()
    },
    &mut |_| {},
    &|| false,
)?;
```

### Reading a CD CHD as a cooked ISO stream

For MODE1 / MODE1_RAW CD tracks, `CdCookedReader` exposes the 2048-byte/sector
user data as a `Read + Seek` stream — useful for browsing the ISO9660 / UDF
filesystem inside a CD CHD without extracting to a temp file first. Length is
`track.frames * 2048`; sync, header, and ECC bytes are stripped by MAME
regardless of whether the CHD stored the track raw or cooked.

```rust
use libchdman_rs::cd::CdCookedReader;
use libchdman_rs::Chd;
use std::io::{Read, Seek, SeekFrom};

let chd = Chd::open("game.chd", false, None)?;
let mut reader = CdCookedReader::open(chd)?;

// Jump to the ISO9660 Primary Volume Descriptor (LBA 16, byte 16 * 2048).
reader.seek(SeekFrom::Start(16 * 2048))?;
let mut pvd = [0u8; 2048];
reader.read_exact(&mut pvd)?;
assert_eq!(&pvd[1..6], b"CD001");

// Hand `reader` to any ISO9660 / UDF parser that wants Read + Seek.
let total_bytes = reader.len();
```

For multi-track CHDs (PSX / Saturn / mixed-mode PC CDs: one data track plus one
or more audio tracks), use `CdCookedReader::open_track(chd, track_index)` to
pick which track to expose. Position 0 corresponds to the start of the selected
track's user data, not the start of the CHD. The track must be MODE1 / MODE1_RAW;
audio and Mode 2 variants return `Err(ChdError::UnsupportedFormat)`.

```rust
// PSX game: track 0 is data, tracks 1..N are audio.
let chd = Chd::open("psx-game.chd", false, None)?;
let data_reader = CdCookedReader::open_track(chd, 0)?;
```

`CdCookedReader::open` (no `_track`) returns `Err(ChdError::UnsupportedFormat)`
for multi-track CHDs as a back-compat guard; pick a track explicitly with
`open_track` instead. Out-of-range `track_index` returns `Err(ChdError::InvalidData)`.
Use `Chd::info().is_cd` and `cd::list_tracks` to inspect the TOC before opening.
`into_inner()` recovers the owned `Chd` if you need it back.

### Streaming CD audio straight out of a CHD

`CdAudioReader` reads raw 2352-byte sectors on demand: the exact bytes
`cd::extract_to_cue` would write to its `.bin` (audio byte-swapped to
little-endian, subcode dropped), with no temp file and no full-disc
decompression. Seeking is cheap. Each read goes straight to the sector's
physical CHD frame.

```rust
use libchdman_rs::cd::CdAudioReader;
use libchdman_rs::Chd;

let chd = Chd::open("album.chd", false, None)?;
// Track 3 (0-based index 2). Sector 0 is the track's first frame.
let mut track = CdAudioReader::open_track(chd, 2)?;

// One second of 44.1 kHz stereo 16-bit LE PCM = 75 sectors.
let mut pcm = vec![0u8; 75 * CdAudioReader::SECTOR_SIZE];
track.read_sectors(0, 75, &mut pcm)?;
```

`CdAudioReader::open(chd)` gives the whole disc in the `.bin`'s address
space instead: sector `N` is bytes `[N*2352 .. (N+1)*2352)` of the extracted
BIN. Raw (2352-byte) data tracks read as their raw sectors; a cooked
`MODE1/2048`-style track has no 2352-byte form and returns
`Err(ChdError::UnsupportedFormat)`. The reader is `Send` and also implements
`Read + Seek`. Reads take `&mut self`, so wrap it in a `Mutex` to share it
with a playback thread.

### Cancelling a CD or DVD extract

`cd::extract_to_cue`, `cd::extract_to_iso`, `cd::extract_to_gdi`,
`dvd::extract_to_iso` and `dvd::extract_to_writer` each have a
`_cancellable` variant that takes a `cancel: &dyn Fn() -> bool`, polled at
least every 64 sectors. When it returns `true` the extract stops with
`ChdError::Cancelled` and removes the partial files it created, so a
cut-short image is never left looking complete. (The writer variant can't
know what its writer is, so discarding that output is up to you.)

```rust
use std::sync::atomic::{AtomicBool, Ordering};
use libchdman_rs::{cd, ChdError};

let stop = AtomicBool::new(false); // set from your Cancel button
match cd::extract_to_cue_cancellable(
    "game.chd".as_ref(),
    "game.cue".as_ref(),
    "game.bin".as_ref(),
    &mut |bytes| println!("{bytes} bytes"),
    &|| stop.load(Ordering::Relaxed),
) {
    Err(ChdError::Cancelled) => println!("cancelled; no files left behind"),
    other => other?,
}
```

### Runtime hard-disk writes (MAME-style)

`HdImage` is a block-device view over a hard-disk CHD — the same surface
MAME's `harddisk_image_device` exposes to a running emulated machine.
Writes to a `HdImage` go straight back into the CHD via `write_bytes`,
which is exactly what MAME does when an emulated guest (e.g. a Macintosh
LC) writes to its CHD hard disk.

For an uncompressed CHD, open it writeable in place:

```rust
use libchdman_rs::hd::HdImage;
use std::path::Path;

let mut img = HdImage::open(Path::new("mac_lc.chd"))?;
let ss = img.sector_size() as usize;

let mut buf = vec![0u8; ss];
img.read_sector(0, &mut buf)?;       // read MBR / boot sector
buf[510] = 0x55;
buf[511] = 0xAA;
img.write_sector(0, &buf)?;          // persisted on drop
```

For a **compressed** CHD, MAME's runtime strategy is to keep the parent
CHD untouched and route every write into a fresh uncompressed *diff*
child. `HdImage::open_with_diff` does the same:

```rust
use libchdman_rs::hd::HdImage;
use std::path::Path;

// Parent stays read-only and untouched. Diff is uncompressed and
// linked to the parent by SHA-1.
let mut img = HdImage::open_with_diff(
    Path::new("mac_lc.chd"),       // compressed parent
    Path::new("mac_lc.diff.chd"),  // freshly created diff
)?;
img.write_sector(42, &[0xAB; 512])?;

// Later, re-attach to the existing diff:
let img = HdImage::reopen_diff(
    Path::new("mac_lc.chd"),
    Path::new("mac_lc.diff.chd"),
)?;
```

`Chd::create_with_parent` is the lower-level primitive if you want to
build the diff yourself (it wraps MAME's
`chd_file::create(filename, logicalbytes, hunkbytes, compression, parent)`
overload). Pass `compression = [0; 4]` for an uncompressed diff, which
is the only configuration that supports per-hunk runtime writes.

**Caveats**

- Writes only work on uncompressed CHDs (or uncompressed diffs against a
  compressed parent). MAME's `write_hunk` / `write_bytes` reject
  compressed targets — this is a CHD-format constraint, not a wrapper
  limitation.
- `HdImage::open_with_diff` fails if the diff path already exists. Use
  `reopen_diff` to re-attach to an existing diff.
- `HdImage` validates `buf.len() == sector_size()` and
  `lba < sector_count()`; both fail with `ChdError::InvalidData` since
  the underlying error enum has no `InvalidParameter` variant.
- The diff inherits logical size, hunk size, and unit size from the
  parent — you can't resize on attach.
- For diff-mode images the `HdImage` owns the parent `Chd` handle
  internally and drops the child first, because MAME's `chd_file`
  stores `m_parent` as a non-owning aliasing `shared_ptr` (`chd.cpp`
  L681,L841). Don't extract the inner `Chd` and outlive the wrapper —
  use `as_chd()` / `as_chd_mut()` to reach lower-level APIs while the
  `HdImage` is in scope.

### Re-compressing an existing CHD

```rust
use libchdman_rs::copy::{copy, CopyOptions};
use libchdman_rs::{CHD_CODEC_LZMA, CHD_CODEC_ZLIB};
use std::path::Path;

copy(
    Path::new("old.chd"),
    Path::new("new.chd"),
    CopyOptions {
        hunk_size: None,
        codecs: [CHD_CODEC_LZMA, CHD_CODEC_ZLIB, 0, 0],
    },
    &mut |_| {},
    &|| false,
)?;
```

### Custom I/O

```rust
use libchdman_rs::{Chd, ChdIo};
use std::io::{Read, Write, Seek, SeekFrom};

struct MyCustomIo { ... }
impl Read for MyCustomIo { ... }
impl Write for MyCustomIo { ... }
impl Seek for MyCustomIo { ... }
// ChdIo is automatically implemented for Read + Write + Seek

let io = MyCustomIo::new();
let chd = Chd::open_custom(io, false, None).expect("Failed to open");
```

### Compression threads

Compression uses one worker thread per logical CPU, up to 16 (MAME's
`WORK_MAX_THREADS`). Set `OSDWORKQUEUEMAXTHREADS` to a positive integer to
use fewer, as with MAME itself.

## Pre-built static archives (faster CI builds)

libchdman-rs wraps MAME's C++ core via the `cc` crate, which can take
several minutes on cold builds. For CI and other build-time-sensitive
consumers, every tagged release ships pre-built static archives that
skip the C++ compile entirely.

Enable the `prebuilt` feature in your `Cargo.toml`:

```toml
libchdman-rs = { version = "0.289", features = ["prebuilt"] }
```

On `cargo build`, the build script downloads the archive matching your
target triple from this repo's GitHub Releases, verifies its sha256, and
links it statically.

### Supported targets

| Triple                              | Notes                                  |
|-------------------------------------|----------------------------------------|
| `x86_64-unknown-linux-gnu`          | Three glibc floors (see below)         |
| `aarch64-unknown-linux-gnu`         | Two glibc floors (2.35, 2.39)          |
| `armv7-unknown-linux-gnueabihf`     | glibc 2.31 (MiSTer); cross             |
| `x86_64-unknown-linux-musl`         | Static libstdc++ inside; fully static binaries |
| `aarch64-unknown-linux-musl`        | Static libstdc++ inside; fully static binaries |
| `riscv64gc-unknown-linux-gnu`       | Two glibc floors (2.35, 2.39); cross   |
| `x86_64-apple-darwin`               | `MACOSX_DEPLOYMENT_TARGET=10.13`       |
| `aarch64-apple-darwin`              | `MACOSX_DEPLOYMENT_TARGET=10.13`       |
| `aarch64-apple-ios`                 | Device; `IPHONEOS_DEPLOYMENT_TARGET=13.0` |
| `aarch64-apple-ios-sim`             | Simulator on Apple Silicon             |
| `x86_64-pc-windows-msvc`            |                                        |
| `i686-pc-windows-msvc`              |                                        |
| `aarch64-pc-windows-msvc`           | Native `windows-11-arm` build          |

On iOS the archive links into an app the same way it does anywhere else —
libc++ is linked automatically. The library itself is filesystem-only (no
`fork`/`exec`/`dlopen`, nothing an App Store review objects to). File
access is subject to the app sandbox, so hand it paths inside your
container.

The `aarch64-apple-ios` device archive is validated in CI by build,
required-symbol check, and a Mach-O platform check — an iOS device binary
cannot be executed on a CI runner. The `aarch64-apple-ios-sim` archive is
additionally run in a booted simulator, and both are built from the same
sources with the same compiler.

Targets not in the list (BSD, 32-bit musl, anything exotic) fall back to source
build automatically when `LIBCHDMAN_PREBUILT_FALLBACK=1` is set; otherwise
the build will fail with a clear message.

### Linux: picking a glibc floor

Linux glibc archives are built against up to three glibc versions, and you choose
which floor your binary should require:

| `LIBCHDMAN_GLIBC` | glibc floor | Built on Ubuntu | Works on (examples)               |
|-------------------|-------------|-----------------|-----------------------------------|
| `2.31`            | 2.31        | 20.04           | Debian 11, RHEL 9 (x86_64, armv7 only) |
| `2.35` (default)  | 2.35        | 22.04           | Debian 12, RHEL 9, modern distros |
| `2.39`            | 2.39        | 24.04           | Newest distros only               |

If unset (or `auto`), the build script picks `2.35` — the modern sweet
spot. macOS and Windows builds ignore this variable.

> The x86_64 `2.31` archive is built in an `ubuntu:20.04` container with
> g++-10 (GitHub retired the `ubuntu-20.04` runner). musl targets take no
> glibc floor: their archive includes a static libstdc++, so a musl binary
> links it with only `musl-tools` installed.

### Escape hatches

| Env var                          | Effect                                                  |
|----------------------------------|---------------------------------------------------------|
| `LIBCHDMAN_FORCE_SOURCE=1`       | Always compile from source, even with `prebuilt` on     |
| `LIBCHDMAN_PREBUILT_FALLBACK=1`  | Silently fall back to source if the download fails      |

### Caching

The downloaded archive is cached under:

- Linux: `~/.cache/libchdman-rs/<version>/` (or `$XDG_CACHE_HOME/libchdman-rs/<version>/`)
- macOS: `~/Library/Caches/libchdman-rs/<version>/`
- Windows: `%LOCALAPPDATA%\libchdman-rs\<version>\`

`cargo clean` doesn't invalidate the cache; bumping the crate version does.

## Versioning

The crate version matches the MAME release it embeds — for example,
`0.289.0` embeds MAME 0.289. If a wrapper-only fix is needed against the
same MAME version, the patch component is bumped (`0.289.1`, `0.289.2`,
...).

Notable changes per release are in [CHANGELOG.md](CHANGELOG.md).

## Testing

`cargo test` runs the lib-only suite (round-trip parity, metadata,
custom I/O). It never invokes the `chdman` binary and has no system
dependencies beyond a C++20 toolchain.

For byte-for-byte parity verification against the upstream `chdman`
tool, enable the `chdman_compat_tests` feature locally:

```bash
cargo test --features chdman_compat_tests
```

This is **dev-local only**. The feature gates tests that shell out to
`chdman` on `$PATH`; CI does not install chdman, so these tests never
run there. Use them on demand during development cycles when you want
to confirm that the output of this crate matches what chdman produces
for the same input.

### Compression worker queue

`scripts/osd-queue-harness.sh check [thread|address]` runs the work queue in
`sys/minimal_osd.cpp` under ThreadSanitizer or AddressSanitizer (Linux,
macOS). `scripts/osd-queue-harness.sh bench` reports per-item
overhead; set `OSD_SRC` to another `minimal_osd.cpp` to compare.

## Build Requirements

- Rust 1.75+
- For source builds only: a C++20 compiler (GCC 10+, Clang 10+, MSVC
  2019+). The `prebuilt` feature needs no C++ toolchain. See
  [Prebuilt archives vs. source builds](#prebuilt-archives-vs-source-builds).

### CPU baseline (source builds)

`LIBCHDMAN_CPU` selects the instruction-set baseline for the bundled FLAC
codec — the only part of the build that takes `-m` flags. Source builds
only; it has no effect when the `prebuilt` feature supplies the archive.

| Value                       | Effect                                                       |
|-----------------------------|--------------------------------------------------------------|
| unset / `native`            | Default. Per-architecture SIMD: SSE2–AVX2 on x86, NEON on ARM64 |
| `x86-64-v3` / `v3`          | Explicit spelling of the default on x86_64                   |
| `portable` / `baseline`     | Generic C only — no `-m` flags, no intrinsics                |

The published archives are all built with the default. Use `portable` when
a **GCC/Clang x86 build must run on pre-Haswell (pre-2013) CPUs**: the
default's `-mavx2 -mfma` apply to the whole FLAC sub-build, so the compiler
may auto-vectorize FLAC's generic files — which are not runtime-CPU-guarded
— into AVX2, and the binary then dies with `Illegal instruction` on older
hardware. The cost is slower FLAC compression. MSVC ignores `-m` flags
entirely, and NEON is ABI-baseline on ARM64, so only GCC/Clang x86 targets
are affected.

## License

This crate is licensed under the [BSD 3-Clause License](LICENSE).

The MAME *project* as a whole is distributed under GPL-2.0+, but that is an
aggregate license. The specific CHD core files this crate vendors and compiles
(`src/lib/util/chd.cpp`, `chdcodec.cpp`, `cdrom.cpp`, and their supporting
utility files) each carry an individual `// license:BSD-3-Clause` SPDX header
(`md5.cpp` is Public Domain). The bundled third-party codecs are likewise
permissive (zlib, libFLAC — BSD-3, LZMA — Public Domain, Zstandard — BSD-3,
utf8proc — MIT). None of the compiled code is GPL-licensed, so the wrapper and
the prebuilt static archives are distributable under BSD-3-Clause terms.
