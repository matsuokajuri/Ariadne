<div align="center">

[简体中文](README.md) · **English**

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Pictures, documents, video and music in one window**

A multimedia player and viewer for Windows, written in Rust. Every kind of file gets an interface that suits it.

[![Checks](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 license](https://img.shields.io/badge/license-GPL--3.0-3DA639)](LICENSE)

[Formats](#formats) · [Keys](#keys) · [Settings](#settings) · [Build it](#build-it) · [Built on Specular](#built-on-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/video-dark.webp"><img src=".github/assets/ariadne/video-light.webp" alt="Ariadne playing a video: a lake and mountains at dusk, with the subtitle, progress bar and controls over the picture" width="880"></picture>

<sub>The pictures, subtitles, tracks and documents in the screenshots were made for the demo. The interface is in Simplified Chinese only for now.</sub>

</div>

## An interface for every kind of file

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/slides-dark.webp"><img src=".github/assets/ariadne/slides-light.webp" alt="A slide deck: thumbnails on the left, a lake at sunset in the middle, speaker notes below and a Present button at the top"></picture>
<h3>Slides</h3>
Thumbnails on the left, speaker notes below. Press Present and the slides fill the screen; the space bar, arrow keys and clickers all work.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/pdf-dark.webp"><img src=".github/assets/ariadne/pdf-light.webp" alt="A document: page thumbnails on the left and an illustrated PDF"></picture>
<h3>PDF and Word</h3>
Read straight down, with thumbnails and contents on the left. Turn page by page or put two side by side, and pick up where you stopped.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/book-dark.webp"><img src=".github/assets/ariadne/book-light.webp" alt="An e-book: two pages filling the window"></picture>
<h3>E-books</h3>
Set again to fit the window, as two pages when it is wide. Change the text size and paper colour; the chapter and how far you are stay at the bottom.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/table-dark.webp"><img src=".github/assets/ariadne/table-light.webp" alt="A workbook: the cell contents on top, four cells selected, with their average and sum at the bottom right"></picture>
<h3>Tables</h3>
Move through cells and sheets as in Excel, with headings and frozen rows always in place. Select a few cells to see their average and sum.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/image-dark.webp"><img src=".github/assets/ariadne/image-light.webp" alt="A picture: a lake at dusk, with the other pictures in the folder below"></picture>
<h3>Pictures</h3>
Zoom with the wheel, drag to move, with the rest of the folder in a strip below. Rotate them, or play them as a slide show.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/drawing-dark.webp"><img src=".github/assets/ariadne/drawing-light.webp" alt="A drawing: the floor plan of a small house, with its layers on the right"></picture>
<h3>Drawings and maps</h3>
Switch layers on and off, measure between two points, and read the coordinates under the mouse. Maps have a scale bar, and latitude and longitude.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/music-dark.webp"><img src=".github/assets/ariadne/music-light.webp" alt="The music page: the cover and controls on the left, lyrics in the middle, tracks on the right"></picture>
<h3>Music</h3>
Cover, lyrics and the other tracks in the folder, side by side. The lyrics follow the song; click a line to jump to it.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/midi-dark.webp"><img src=".github/assets/ariadne/midi-light.webp" alt="The MIDI page: a piano keyboard on the left, coloured notes, and the parts on the right"></picture>
<h3>MIDI</h3>
Notes on a piano roll, with the keys lighting up as they are played. Each part has its own colour and instrument name, and can be dimmed.
</td>
</tr>
</table>

And more: video controls sit over the picture and hide when the mouse rests, with chapters on the left; 3D models turn by hand or on their own; scans such as CT go slice by slice, with lung and bone windows; and fonts let you type a few words to try them.

## In use

- **Looks, never touches**: no editing, converting or saving, and nothing is ever left in your folders.
- **Hands over to your editor**: <kbd>Ctrl</kbd>+<kbd>E</kbd> or the pencil in the title bar opens the current file in an editor you have installed. Save there, and Ariadne shows the new version without losing your place. Choose the editor for each kind of file in the settings.
- **Keys keep their meaning**: next file, full screen, zoom and file details work the same for every kind of file. Those buttons stay in place too; only the tools between them change.
- **Where it came from**: press <kbd>I</kbd> for the details: when, where and with what a photo was taken, who wrote a document, how a video is encoded.
- **Find and copy**: search, select and copy text in documents, books and tables. Links work, and one key takes you back to where you were.
- **Comments and changes**: what reviewers wrote in a PDF, Word or PowerPoint file is listed on the left; click a comment to go there. Documents with tracked changes switch between the final text and the changes.
- **Password-protected documents**: PDF and Office files open once you type the password, which is not stored.
- **Subtitles**: SRT, ASS and Blu-ray picture subtitles, embedded or next to the video, with the text encoding detected. ASS is drawn as its author wrote it, with positions, colours and animation.
- **Audio tracks and speed**: switch tracks without stopping the picture. 0.5× to 3×, with the pitch unchanged.
- **Picks up where you left off**: remembers the position in long videos, audiobooks, documents and e-books, and the subtitles and audio track you chose.
- **GPU decoding**: H.264, HEVC, AV1 and VP9 are decoded on the graphics card, or in software when it can't.
- **HDR**: on a display with HDR turned on, HDR photos and videos show at their real brightness; on others, colours follow the display's profile.
- **At home on Windows 11**: dark and light, Mica, and snap layouts on the maximise button.

## Formats

Decoding is done by the libraries of [Specular](https://github.com/amazynk/specular). The first column has been tested one by one; the second is supported by the libraries but not yet tried one by one in Ariadne.

| | Tested | Not tried one by one yet |
|---|---|---|
| **Pictures** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF | XCF, KRA, old AI files, camera RAW |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 and G2, Theora, VVC, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson: over sixty in all<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, video in SWF | RealVideo 8–10 and HD (most RMVB files), subtitles in TV recordings |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT | RealAudio Lossless |
| **MIDI** | MID, KAR, RMI | |
| **Playlists** | M3U, M3U8, PLS, XSPF (local files only; network addresses are skipped) | |
| **Documents** | PDF, EPUB, MOBI, AZW3, FB2, CHM, DjVu, XPS, TXT, Markdown | |
| **Office** | Word, Excel and PowerPoint (the 97–2003 and the current formats, XLSB and the XML of 2003), RTF, CSV, ODT, ODS, ODP | WPS Office's own formats |
| **Data tables** | SQLite, DBF, Parquet, Arrow | |
| **Web pages and code** | HTML, MHTML, Jupyter, JSON, common programming languages | |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splats | DAE |
| **Drawings and maps** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles | Visio |
| **Fonts** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB | |
| **Medical and scientific** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5 | |

- Word, PowerPoint, RTF, ODT, ODP and web pages are laid out in the background by the Edge that comes with Windows. Nothing is loaded from the network, so external pictures on a web page stay empty.
- WMV and WMA use the decoders that come with Windows; the N editions of Windows need Microsoft's Media Feature Pack first.
- Fonts that a PDF or EPS doesn't include are replaced by those on your computer: first one of the same name, then a similar one for the same script, also in vertical text.
- EPS, PS and old AI files are drawn in the background by [Ghostscript](https://www.ghostscript.com), which can't see your other files. It is a program of its own and [is built separately](#build-it).
- 3D solids in a DWG are drawn as wireframes, and formulas in a workbook show the results saved in the file.

No real films in RealVideo 8–10 or HD, which most RMVB files are, could be found for testing. Made-up data decodes exactly as in FFmpeg, frame by frame. If one doesn't play, please [tell us](https://github.com/matsuokajuri/Ariadne/issues).

**Not working yet**:

- Documents from Word 95, PowerPoint 95 or earlier, and OneNote, Publisher, Project and Access files.
- Files with copy protection (DRM), Office files locked by a company's rights management, and PDFs encrypted with a certificate.
- Flash animations show their first frame only (video in SWF plays). Dynamic forms (XFA) in a PDF are pointed out but not shown.
- Zeiss CZI, Blackmagic BRAW, RED R3D, and ECW and MrSID maps: there are no samples to test with, or the license doesn't allow it.
- Video in EVC, AVS2 or AVS3.

When a file opens but not all of it could be read (only a preview, missing fonts, shapes that are not drawn), a mark next to the file name says so, and hovering over it tells what is missing. Archives are not planned.

## Keys

| Key | Does |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Previous, next file; for pictures, video and music also <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> or <kbd>F11</kbd> · <kbd>Esc</kbd> | Full screen · leave it |
| <kbd>F5</kbd> | Present slides, documents and pictures |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · fit the window · actual size |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Contents and thumbnails on the left (for pictures, the strip below) · layers, parts, viewing angles · file details |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Find · next match, or with <kbd>Shift</kbd> the previous one |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copy the selected text or cells · select all |
| <kbd>Alt</kbd>+<kbd>←</kbd> | After following a link, back to where you were |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Open the current file in your editor |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open a file, or drop one on the window |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |

The rest move around inside the file, so what they move depends on the file:

| Key | Video and music | Documents, slides, books | Tables | Pictures |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 seconds back, forward | Turn the page | One cell left, right | Previous, next |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Scroll | One cell up, down | Zoom |
| <kbd>Space</kbd> | Play, pause | One screen down | One screen down | Animations: play, pause |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Other files | One screen up, down | One screen up, down | Other files |
| <kbd>Home</kbd> <kbd>End</kbd> | Start over, last file | Beginning, end | Start, end of the row | First, last file |
| Wheel | Volume | Scroll | Scroll | Zoom |

- Video and music also have <kbd>M</kbd> to mute, <kbd>[</kbd> <kbd>]</kbd> for slower and faster, <kbd>V</kbd> for subtitles, <kbd>Z</kbd> <kbd>X</kbd> to show them earlier or later, <kbd>A</kbd> for the next audio track, <kbd>B</kbd> to mark the start and then the end of a part to repeat (a third press cancels it), and <kbd>,</kbd> <kbd>.</kbd> to step one frame back or forward.
- <kbd>R</kbd> turns a picture by 90 degrees; <kbd>M</kbd> measures drawings and maps; <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> switches the tabs at the bottom of tables and drawings; hold <kbd>Shift</kbd> to select cells.
- The wheel zooms 3D models, drawings and maps too, and goes slice by slice through scans, as do the arrow keys. With <kbd>Ctrl</kbd> it always zooms.

## Settings

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/settings-dark.webp"><img src=".github/assets/ariadne/settings-light.webp" alt="The settings page: tabs such as General, Playback, Sound and Subtitles on the left; on the right the look of subtitles is being adjusted over the picture that is playing" width="880"></picture>

The gear at the top right opens them. Most changes show at once, with no OK button to press, and the box at the top left searches all tabs.

| Tab | Some of what it changes |
|---|---|
| General | The language of the interface, light or dark, keeping the window on top, one window for every file or several, the order of files in a folder, remembering where you were, opening files by double click, the editor for each kind of file |
| Playback | What happens at the end of a video, how far the arrow keys jump, the wheel for volume or position, what a click and a double click do, brightness and contrast, deinterlacing |
| Sound | Output device, ten-band equaliser, balance, clearer speech, volume up to 200%, the SoundFont for MIDI |
| Subtitles | Preferred language; font, size, colour, outline and background; inside the picture or on the black bar |
| Pictures | Size when opened, the wheel for zoom or for the next picture, what lies behind transparent parts, crisp pixels when enlarged, seconds per slide |
| Documents and books | Scrolling, page by page or two pages side by side; paper colour; font, spacing and margins for books; colours and line numbers for code |
| Keys | Most of the keys above can be changed; if one is taken, it says by what |

The interface speaks 20 languages: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা and العربية. It follows the display language of Windows, or uses English if Windows is set to another one; to choose yourself, go to Language under General. Subtitles are picked in the same language unless you set another. Every language except Simplified Chinese was translated by AI and has not been checked by native speakers, so please [report mistakes](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) or [correct them](app/ariadne-lang/locales).

Settings and reading positions are kept in `%LOCALAPPDATA%\Ariadne`, and one button puts everything back as it was.

To open files in Ariadne with a double click, turn on “Register file associations” under General. Each kind (video, music, pictures and so on) opens a page of its own where you turn all of its formats on or off, or pick them one by one. Then press “Open Windows Settings…” and pick it for each file type; Windows leaves that last step to you alone. This is off unless you turn it on. It adds entries to your own part of the registry, leaves those of other programs untouched, and removes everything when you turn it off. If you move `ariadne.exe`, start it once and the entries follow; before deleting the program, turn this off.

## Build it

Ariadne is at an early stage and there is no ready-made download yet. So far it has only been used on 64-bit Windows 11.

1. Install [Rust](https://rustup.rs). The version it needs is in `rust-toolchain.toml` and installs itself on the first build.
2. Install the [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) with “Desktop development with C++”.
3. Build:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

The program is `target\dist\ariadne.exe`. The first build compiles over five hundred dependencies and takes a few minutes. While changing the code, leave out `--profile dist`: it compiles faster, runs a little slower, and lands in `target\debug`.

To see EPS, PS and old AI files, build Ghostscript once as well. This takes about three minutes: the script downloads the official source and puts the program next to `ariadne.exe`.

```powershell
pwsh app/ghostscript.ps1
```

> If linking fails with `LNK1104`, the folder's path is probably too long; a short one such as `C:\src` works.

## Name and icon

In Greek myth, Ariadne gave Theseus a ball of thread to find his way out of the labyrinth. The icon is a thread too: it rises as a mountain, which is also a sound wave, then turns into lines of text, under a sun.

## Built on Specular

Ariadne's decoders, playback engine and GPU decoding come from [Specular](https://github.com/amazynk/specular), a viewer for more than 400 formats. The interface, the way it is operated and pages such as MIDI and lyrics are new and live in [`app/ariadne`](app/ariadne). Many thanks to the Specular authors.

This repository keeps all of Specular's code and history, so that its updates can be merged. `docs/`, `HACKING.md` and `CHANGELOG.md` are Specular's too and don't describe Ariadne. Ariadne is not an official Specular project: please [report problems here](https://github.com/matsuokajuri/Ariadne/issues), not to them.

## License

Ariadne's own code (everything in `app`) and the built program are under [GPL-3.0](LICENSE). The parts from Specular stay under [MIT](LICENSE-MIT).

Work by others in it:

| | Used for | License |
|---|---|---|
| [Slint](https://slint.dev) | The interface | GPL-3.0 |
| Decoders and demuxers from [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD, and the video and sound Specular doesn't know | LGPL-2.1 or later; source and changes in [`third_party/ffmpeg`](third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, old AI files | AGPL-3.0; [official source](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [our changes](app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) place names | Tells where a photo was taken, offline | CC BY 4.0 |

The four hundred or so libraries built into the program are listed with their licenses in [`app/THIRD-PARTY.md`](app/THIRD-PARTY.md) (in Chinese; the license texts are the originals).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
