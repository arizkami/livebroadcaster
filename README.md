# LiveBroadcaster

A live streaming and recording studio in Rust: a GPU-drawn interface on
[**Rune**](https://github.com/arizkami/rune) with its stock components (`rune-kit`), and media
decode, H.264 / AAC encode and MP4 / MOV mux by **MediaKit Foundation (MKFF)** — no FFmpeg.

![LiveBroadcaster](docs/screenshot.jpg)

```sh
cargo run --release
```

The first build downloads the Chromium Embedded Framework runtime for the browser source
(~165 MB, into `.cef/`) and compiles its C++ wrapper, so it needs **CMake, Ninja and the MSVC
build tools**. `cargo build --no-default-features` leaves the browser source out.

## What it does

| Area | |
|------|---|
| Sources | Display capture (DXGI duplication + cursor), window capture (Windows Graphics Capture; GDI `PrintWindow` fallback), browser (CEF off-screen: URL or local page, size, fps, custom CSS, sound to the mixer), cameras (Media Foundation, format picker), media files (any container / codec `mkff-codecs` decodes, with sound, loop, speed, transport), images, text (system fonts, Thai, outline, from file), colour |
| Audio capture | System sound — every app except the studio, on any device (WASAPI process loopback); one application, or all but one; playback device loopback; mic / line in |
| Scenes | Sources shared across scenes, layers with move / resize / crop / opacity, snapping, Cut / Fade transitions |
| Audio | 48 kHz mixer, per-source fader / mute, meters with peak hold, master bus, monitoring (per source: output only / monitor + output / monitor only, on a chosen playback device — browser sources are heard by default), adaptive jitter buffers |
| Encode | GPU H.264 — NVIDIA NVENC, Intel Quick Sync, AMD AMF (MKFF `mkff-hwenc`) — or MKFF software H.264; Auto picks a GPU and falls back to software |
| Output | One shared H.264 + AAC encoder → RTMP / RTMPS (YouTube, Twitch, Facebook, Kick, custom; reconnect, congestion drop) and recording (fragmented MP4, MP4, MOV) |
| Compositor | On the GPU (the window's own GPU device): sources uploaded only when they change, alpha-weighted bilinear + mips (same rules as the CPU blitter), the preview draws the program texture directly, encoders get NV12 converted on the GPU and read back asynchronously. CPU compositor as the fallback (`LB_CPU_COMPOSITOR=1`) |
| Preview | Drawn by Rune on a chosen GPU / API (Settings → Preview & GPU; Auto = discrete GPU, DX12 on Windows), VSync, pacing stats in Health (`LB_PERF=1` logs them) |
| Languages | English, ไทย, 简体中文, 日本語, Bahasa Indonesia — follows the system language, or Settings → Appearance; switches live (menus included). Catalogs in `i18n/*.json` (English text → translation); `cargo test` checks every text in the code is in every catalog |
| UI | Laid out after JetBrains Fleet: one top bar with the menus, Scenes / Layers, stage and Audio / Properties / Health as islands, settings dialog, dark gray & light |

Settings and scenes live in `%APPDATA%\LiveBroadcaster\` (`settings.json`, `scenes.json`,
`window.json`, the browser cache in `browser\`); set `LB_CONFIG_DIR` to use another folder.

### Licences

Everything linked is MIT / Apache-2.0 / BSD / ISC / zlib — no GPL. The browser source ships
CEF (BSD-3-Clause) with Chromium inside `libcef.dll`, which contains LGPL-2.1 components (FFmpeg
built without `--enable-gpl`, Blink); they stay in that separately replaceable DLL. Ship CEF's
BSD licence and `CREDITS.html` (in `.cef/`) with a release.

MKFF (`mkff-codecs`, `mkff-hwenc`) comes from
[futureboard/mediakit-foundation](https://github.com/futureboard/mediakit-foundation), pinned to a
commit (`rev` in `Cargo.toml`): push MKFF first, then bump the `rev` here. To work on both at
once, override it locally with a `[patch."https://github.com/futureboard/mediakit-foundation"]`
section pointing at a checkout.

## Layout

```
src/
  engine.rs        compositor thread + audio mixer thread
  gpu_compositor.rs  GPU compositor (rune-gpu), NV12 conversion + async read-back
  video.rs         RGBA images, MKFF frame → RGBA, CPU bilinear / mip blitter
  bin/lb-browser-helper.rs  CEF's helper processes
  audio.rs         taps, resampling, fader law
  sources/         one runtime per source kind
  output/          encoder thread (MKFF), recorder, RTMP client + AMF0
  gpu.rs           which GPU / API the window draws with
  ui/              the studio window (see below)
```

## Translating

Interface texts are written in English inside `tr!("…")` / `trf!("… {name} …", name = value)`.
To add or change a text, edit the code, then add the same English key to each `i18n/<lang>.json`
(`cargo test catalogs_cover_the_code` lists what's missing or unused). Keep the
`{placeholders}`.

## The interface

`src/ui/` is one Rune app: `Studio` (in `mod.rs`) is its whole state, and every view is a function
of it. Rune and rune-kit are pinned to a commit (`rev` in `Cargo.toml`, together with `rune-gpu`,
which the compositor uses); it needs the Rust version in `rust-toolchain.toml`.

| File | |
|------|---|
| `mod.rs` | state, window, top bar, status bar |
| `theme.rs` | colours, text sizes and control sizes (dark gray, light), and the Inter font |
| `menus.rs` | the menu bar: drawn in the window, or the system's own (macOS) |
| `sidebar.rs` | Scenes and Layers |
| `stage.rs` | the preview, moving and resizing layers, the transition bar |
| `screen.rs` | puts the program picture under the stage, on the window's GPU |
| `mixer.rs` | Audio and Health tabs |
| `inspector.rs` | Properties tab |
| `settings.rs`, `dialogs.rs` | dialogs |
| `fields.rs` | rows and fields the panels share, built from rune-kit components |
| `icons.rs` | Lucide icons (ISC, `licenses/lucide.txt`) |

The components are rune-kit's own; `theme.rs` gives them their colours and sizes, starting from
`Kit::neutral`. The text is Inter 4 as a variable font (`res/fonts/InterVariable.ttf`, SIL OFL,
`licenses/inter.txt`): its optical size follows the size of the text. Rune can draw the
window without opening it, which is how to look at a change on a machine without a display:

```sh
live-broadcaster --snap out.png --size 1440x900 --scale 2
```

## Tests

```sh
cargo test --workspace                 # unit tests + end-to-end recording through MKFF (clips: MKFF_TESTDATA=<mkff>/testdata/codecs)
cargo test -- --ignored rtmp           # streams to `ffmpeg -listen 1` (needs ffmpeg on PATH)
cargo test --release -- --ignored perf_1080p60 --nocapture   # encode time per encoder at 1080p60
cargo test -- --ignored browser_renders_page --nocapture     # CEF picture + sound (after cargo build)
cargo test -- --ignored process_loopback --nocapture         # app audio capture (plays a soft beep)
LB_TEST_PAGE=page.html cargo test -- --ignored browser_audio_timeline --nocapture   # when a page's sound comes out
LB_TEST_PAGE=page.html cargo test --release -- --ignored browser_sound_recording --nocapture   # …and in a 1080p60 recording
cargo test --release -- --ignored window_capture_methods --nocapture   # WGC vs GDI cost
cargo run --release --example encode_bench -- 1280 720 2500
```
