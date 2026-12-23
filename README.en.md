<div align="center">

[简体中文](README.md) · **English**

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Pictures, documents, video and music in one window**

A multimedia player and viewer for Windows, written in Rust. Whatever you open, the keys stay the same.

[![Checks](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![MIT license](https://img.shields.io/badge/license-MIT-3DA639)](LICENSE)

[Formats](#formats) · [Keys](#keys) · [Build it](#build-it) · [Built on Specular](#built-on-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/video-dark.webp"><img src=".github/assets/ariadne/video-light.webp" alt="Ariadne playing a video: a lake and mountains at dusk, with a subtitle, the progress bar and the controls below" width="880"></picture>

<sub>The pictures, subtitles, tracks and documents in the screenshots were made for the demo. The interface is in Simplified Chinese only for now.</sub>

</div>

## One window

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/music-dark.webp"><img src=".github/assets/ariadne/music-light.webp" alt="The music page: the cover on the left, lyrics in the middle, tracks on the right"></picture>
<h3>Music</h3>
Cover, lyrics and the other tracks in the folder, side by side. The lyrics follow the song; click a line to jump to it.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/midi-dark.webp"><img src=".github/assets/ariadne/midi-light.webp" alt="The MIDI page: a piano keyboard on the left and notes in three colours"></picture>
<h3>MIDI</h3>
Notes on a piano roll, with the keys lighting up as they are played and a colour for each channel.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/image-dark.webp"><img src=".github/assets/ariadne/image-light.webp" alt="The picture page: a lake by moonlight"></picture>
<h3>Pictures</h3>
Zoom with the wheel, drag to move, arrow keys for the next one. SVG stays sharp at any size, and animations play.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/pdf-dark.webp"><img src=".github/assets/ariadne/pdf-light.webp" alt="The document page: a PDF with an illustration"></picture>
<h3>Documents</h3>
Turn the pages of a PDF with the arrow keys, or scroll with the wheel.
</td>
</tr>
</table>

## In use

- **Keys keep their meaning**: next file, full screen, zoom and mute work the same for every kind of file. The controls stay in place too.
- **Subtitles**: SRT, ASS and Blu-ray picture subtitles, embedded or next to the video, with the text encoding detected.
- **Audio tracks and speed**: switch tracks without stopping the picture. 0.5× to 3×, with the pitch unchanged.
- **Picks up where you left off**: remembers the position in long videos and audiobooks, and the subtitles and audio track you chose.
- **GPU decoding**: H.264 and HEVC are decoded on the graphics card, or in software when it can't.
- **At home on Windows 11**: dark and light, Mica, and snap layouts on the maximise button.

## Formats

Decoding is done by the libraries of [Specular](https://github.com/amazynk/specular). The first column has been tested one by one; the second is supported by the libraries but not yet tried one by one in Ariadne.

| | Tested | Not tried one by one yet |
|---|---|---|
| **Pictures** | JPEG, PNG, GIF, WebP, AVIF, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG | HEIC, PSD, XCF, KRA, DDS, camera RAW |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, ProRes, Theora<br>MP4, MKV, WebM, MOV, AVI, TS, M2TS, MPG, FLV, OGV, 3GP | MXF, VOB |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, Vorbis, Opus, WavPack, TTA, AIFF, AC-3, DTS | APE, DSD, AMR, MOD, XM |
| **MIDI** | MID | KAR, RMI |
| **Documents** | PDF | EPUB, MOBI, AZW3, FB2, DjVu, XPS |

**Not working yet**: WMV 7/8, DivX 3 and RealVideo don't play; WMA and Dolby TrueHD have no sound; files with copy protection (DRM) don't open.

## Keys

| Key | What it does |
|---|---|
| <kbd>Space</kbd> | Play, pause |
| <kbd>←</kbd> <kbd>→</kbd> | Video and music: 5 seconds back or forward; documents: turn the page; pictures: the next one |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Previous, next file |
| <kbd>↑</kbd> <kbd>↓</kbd> · <kbd>M</kbd> | Volume · mute |
| <kbd>[</kbd> <kbd>]</kbd> | Slower, faster |
| <kbd>V</kbd> · <kbd>A</kbd> | Subtitles on or off · next audio track |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · fit the window · actual size |
| <kbd>F</kbd> or <kbd>F11</kbd> · <kbd>Esc</kbd> | Full screen · leave it |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open a file, or drop one on the window |

The wheel zooms pictures, scrolls documents and changes the volume of video and music. With <kbd>Ctrl</kbd> it always zooms.

## Build it

Ariadne is at an early stage and there is no ready-made download yet. So far it has only been used on 64-bit Windows 11.

1. Install [Rust](https://rustup.rs). The version it needs is in `rust-toolchain.toml` and installs itself on the first build.
2. Install the [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) with “Desktop development with C++”.
3. Build:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build -p ariadne
```

The program is `target\debug\ariadne.exe`. This profile is already optimised, so it is fine for everyday use. The first build compiles over five hundred dependencies and takes a few minutes.

> If linking fails with `LNK1104`, the folder's path is probably too long; a short one such as `C:\src` works.

## Name and icon

In Greek myth, Ariadne gave Theseus a ball of thread to find his way out of the labyrinth. The icon is a thread too: it rises as a mountain, which is also a sound wave, then turns into lines of text, under a sun.

## Built on Specular

Ariadne's decoders, playback engine and GPU decoding come from [Specular](https://github.com/amazynk/specular), a viewer for more than 400 formats. The interface, the way it is operated and pages such as MIDI and lyrics are new and live in [`app/ariadne`](app/ariadne). Many thanks to the Specular authors.

This repository keeps all of Specular's code and history, so that its updates can be merged. `docs/`, `HACKING.md` and `CHANGELOG.md` are Specular's too and don't describe Ariadne. Ariadne is not an official Specular project: please [report problems here](https://github.com/matsuokajuri/Ariadne/issues), not to them.

## License

[MIT](LICENSE). The interface is made with [Slint](https://slint.dev), used under its royalty-free license.

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
