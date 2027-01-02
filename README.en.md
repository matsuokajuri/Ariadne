<div align="center">

[简体中文](README.md) · [繁體中文](translations/README.zh-TW.md) · **English** · [日本語](translations/README.ja.md) · [한국어](translations/README.ko.md) · [Deutsch](translations/README.de.md) · [Español](translations/README.es.md) · [Français](translations/README.fr.md) · [Italiano](translations/README.it.md) · [Português (Brasil)](translations/README.pt-BR.md) · [Polski](translations/README.pl.md) · [Русский](translations/README.ru.md) · [Українська](translations/README.uk.md) · [Türkçe](translations/README.tr.md) · [Tiếng Việt](translations/README.vi.md) · [Bahasa Indonesia](translations/README.id.md) · [ไทย](translations/README.th.md) · [हिन्दी](translations/README.hi.md) · [বাংলা](translations/README.bn.md) · [العربية](translations/README.ar.md)

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**View pictures and documents, play videos and music, all in one window**

A multimedia player and viewer for Windows, written in Rust, with a dedicated interface for each type of file.

[![Checks](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 license](https://img.shields.io/badge/license-GPL--3.0-3DA639)](LICENSE)

[Supported formats](#supported-formats) · [Shortcuts](#shortcuts) · [Settings](#settings) · [Building](#building) · [Relationship to Specular](#relationship-to-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/video-dark.webp"><img src=".github/assets/ariadne/en/video-light.webp" alt="Ariadne playing a video: a lake and distant mountains at dusk, with the subtitle, progress bar and buttons shown over the picture" width="880"></picture>

<sub>The pictures, subtitles, tracks and documents in the screenshots were created for demonstration.</sub>

</div>

## An interface for each type of file

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/slides-dark.webp"><img src=".github/assets/ariadne/en/slides-light.webp" alt="Slides: thumbnails on the left, a lake at sunset in the middle, speaker notes below, and the “Slide show” button at the top right"></picture>
<h3>Slides</h3>
Thumbnails are shown on the left and speaker notes below. Click “Slide show” to present in full screen, using the space bar, the arrow keys or a presentation remote.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/pdf-dark.webp"><img src=".github/assets/ariadne/en/pdf-light.webp" alt="Document: page thumbnails on the left, a PDF with illustrations on the right"></picture>
<h3>PDF and Word</h3>
Read with continuous scrolling, page by page or in two-page view, with thumbnails, contents and comments on the left. Documents reopen at the last reading position.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/book-dark.webp"><img src=".github/assets/ariadne/en/book-light.webp" alt="E-book: two-page view filling the window"></picture>
<h3>E-books</h3>
Text is laid out to fit the window, in two pages when it is wide enough. The font size and page color can be adjusted, and the current chapter and reading progress are shown at the bottom.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/table-dark.webp"><img src=".github/assets/ariadne/en/table-light.webp" alt="Table: the cell contents at the top, four cells selected, their average and sum at the bottom right"></picture>
<h3>Tables</h3>
Cells and worksheets are navigated as in Excel, and row numbers, column letters and frozen rows always stay visible. Select a range to see its average and sum at the bottom right.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/image-dark.webp"><img src=".github/assets/ariadne/en/image-light.webp" alt="Picture: a lake at dusk, with a filmstrip below showing the photos in the same folder"></picture>
<h3>Pictures</h3>
Zoom with the mouse wheel and drag to move. The filmstrip at the bottom shows the pictures in the same folder. Pictures can be rotated on screen and shown as a slide show. Tall screenshots start at the top and scroll with the mouse wheel.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/drawing-dark.webp"><img src=".github/assets/ariadne/en/drawing-light.webp" alt="Drawing: the floor plan of a small house, with the list of layers on the right"></picture>
<h3>Drawings and maps</h3>
Turn individual layers on or off, measure the distance between two points, and read the coordinates of the mouse pointer at the bottom left. Maps have a scale bar and show latitude and longitude.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/music-dark.webp"><img src=".github/assets/ariadne/en/music-light.webp" alt="Music interface: the cover and playback buttons on the left, synchronized lyrics in the middle, the track list on the right"></picture>
<h3>Music</h3>
The cover, the lyrics and the tracks in the same folder are shown together. Lyrics scroll in time with playback; click a line to jump to it. Consecutive tracks play without gaps.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/en/midi-dark.webp"><img src=".github/assets/ariadne/en/midi-light.webp" alt="MIDI interface: a piano keyboard on the left, notes colored by part in the middle, the list of parts on the right"></picture>
<h3>MIDI</h3>
Notes are shown on a piano roll, and the keys being played light up. Each part has its own color and instrument name and can be dimmed individually.
</td>
</tr>
</table>

In addition, video controls appear over the picture and hide when the mouse is still, and videos with chapters list them on the left; 3D models can be rotated by hand or automatically; CT and other tomographic scans can be browsed slice by slice, with presets such as lung and bone windows; and fonts can be previewed with text of your own.

## Features

- **Read-only**: there are no functions for editing, converting or saving as, and no files are ever created in your folders.
- **Open in an editor**: press <kbd>Ctrl</kbd>+<kbd>E</kbd> or click the edit button in the title bar to open the current file in an installed editor. After you save it there, the new contents appear automatically and the current position is kept. An editor can be assigned to each type of file in the settings.
- **Automatic updates**: when another program changes the current file or its folder, the latest contents appear automatically. Except for larger files, other programs can save over a file while it is open.
- **Consistent operation**: the shortcuts and buttons for switching files, full screen, zooming and viewing information are the same for all types of files. Only the tools in between change with the type.
- **File information**: press <kbd>I</kbd> to view the details of a file, such as when, where and with which device a photo was taken, the author of a document, or the encoding of a video.
- **Find and copy**: find, select and copy text in documents, e-books and tables. Links can be opened, and you can return to where you were before.
- **Screen readers**: the interface and the content of documents, e-books and tables are available through the Windows accessibility interface, including headings, links and the alternative text of pictures. Press <kbd>F7</kbd> to turn on caret browsing, then use the arrow keys to move the cursor and select text in documents.
- **Comments and tracked changes**: the comments in PDF, Word and PowerPoint documents are listed on the left; click one to go to it. Documents with tracked changes can be switched between “Final version” and “Show changes”.
- **Password-protected documents**: enter the password to view encrypted PDF and Office documents. Passwords are not written to disk.
- **Subtitles**: embedded and external SRT, ASS and Blu-ray graphical subtitles are supported, and the text encoding is detected automatically. ASS subtitles keep their original position, colors and animation.
- **Lyrics**: reads the lyrics file with the same name as the song and lyrics embedded in it, in LRC, TTML, YRC, QRC, LYS, LQE, SRT, ASS and other formats. Files with timing for each word are shown word by word, and translation, pronunciation and ruby text can be shown as well. Encrypted lyrics files cannot be read.
- **Text encoding**: the encoding of text files, tables and web pages is detected automatically and can also be set manually. The choice is remembered for each file.
- **Audio tracks and speed**: switching audio tracks does not interrupt the picture. The playback speed ranges from 0.5× to 3×, with the pitch unchanged.
- **Resuming**: the position in long videos, audiobooks, documents and e-books is remembered, together with the selected subtitles and audio track.
- **Hardware decoding**: H.264, HEVC, AV1 and VP9 are decoded by the graphics card, with an automatic switch to software decoding when the card does not support them.
- **HDR**: when HDR is turned on for the display, HDR photos and videos are shown at their actual brightness; otherwise they are converted according to the color profile of the display.
- **RTX Video Super Resolution**: when a video is shown enlarged, an NVIDIA RTX graphics card reconstructs its detail. Off by default; turn it on in the settings. HDR videos are not processed.
- **System integration**: dark and light themes, the Mica background, controls made of glass that refracts what is behind them, and the snap layouts of the Windows 11 maximize button are supported.

## Supported formats

Decoding is provided by the libraries of [Specular](https://github.com/amazynk/specular). Everything in the “Tested” column has been verified item by item; the items in the “Not individually tested” column are supported, but have not yet been verified one by one with real files.

| | Tested | Not individually tested |
|---|---|---|
| **Pictures** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, older AI files, camera RAW, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 and G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson and others, more than sixty in total<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 and HD (most RMVB files), subtitles in TV recordings, Bink, Smacker, FLA, XFL, DVD, Blu-ray and VCD images, timelines of video-editing projects (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Playlists** | M3U, M3U8, PLS, XSPF (local files only; network addresses are skipped) | |
| **Documents** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Office documents** | Word, Excel, PowerPoint (all formats since Word 2.0, Excel 97 and PowerPoint 95, including XLSB and the 2003 XML formats), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Proprietary WPS Office formats, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Data tables** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Web pages and code** | HTML, MHTML, Jupyter, JSON, common programming languages, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splats, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Drawings and maps** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Fonts** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medical and scientific** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Word, PowerPoint, RTF, ODT, ODP and web pages are laid out in the background by the Edge browser included with Windows. The network is not accessed during layout, so external images in web pages are not shown. Formulas in Markdown and Jupyter files are also laid out by Edge; formulas with unsupported commands are shown as source text.
- Flash animations, Mermaid diagrams and dynamic PDF forms (XFA) are shown by the bundled Ruffle, Mermaid and PDF.js, which run in Edge in the background, also without network access. Calculation scripts in dynamic forms are run, but never change the file.
- Video-editing projects are shown as a timeline and a list of clips; the media are not played. Macros and code in documents, notebooks and model files are not run.
- WMV and WMA use the decoders included with Windows. On Windows N editions, Microsoft's Media Feature Pack must be installed first.
- Fonts that are not embedded in a PDF or EPS file are replaced by fonts installed on the system: a font of the same name if there is one, otherwise a similar font chosen by script and appearance. This also applies to vertical text.
- If a PDF, EPUB, MOBI, AZW3, WebP or Office file is incomplete, for example after an interrupted download, the contents that are there are shown together with a note on what is missing. The file cannot be opened if the part that is there is not enough to show anything.
- To open a PDF encrypted with a certificate, the matching certificate must be in the Windows certificate store, and its private key must be usable without entering a PIN.
- EPS, PS and older AI files are rendered in the background by [Ghostscript](https://www.ghostscript.com), which has no access to your other files and [must be built separately](#building).
- 3D solids in DWG files are shown as wireframes. Excel formulas show the results saved in the file.
- SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign and Adobe XD files are shown only by their embedded preview.

No real films in RealVideo 8–10 or HD, the encodings used by most RMVB files, are publicly available for testing. So far they have only been compared with FFmpeg frame by frame using synthetic data, with identical results. No real films in Dolby Vision Profile 5 are publicly available for testing either. If a file does not play, please [open an issue](https://github.com/matsuokajuri/Ariadne/issues).

**Not supported yet**:

- Files with copy protection (DRM) and Office documents protected by Microsoft rights management.
- Blackmagic BRAW, RED R3D, and ECW and MrSID maps: the license terms do not permit it.
- Forms, reports, macros and modules in Access databases, and map charts in Office documents.
- Field-coded AVS2 video and AVS3 phase 2 video.

When the contents of a file could not be read completely (for example, only a preview is available, fonts are missing or some shapes are not shown), a “Content incomplete” mark appears next to the file name; hover over it to see the reason. Support for archives is not planned.

## Shortcuts

| Shortcuts | Function |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Previous, next file; also <kbd>PgUp</kbd> <kbd>PgDn</kbd> for pictures, video and music |
| <kbd>F</kbd> or <kbd>F11</kbd> · <kbd>Esc</kbd> | Full screen · exit full screen |
| <kbd>F5</kbd> | Present slides, documents and pictures |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · fit to window · actual size |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Contents and thumbnails (filmstrip at the bottom for pictures) · layers, parts and views · file information |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Find · next match; hold <kbd>Shift</kbd> for the previous one |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copy the selected text or cells, or the current picture · select all |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Go to a page, or to a line in text files |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Return to the position before opening a link |
| Mouse side buttons | Back to where you opened a link, otherwise previous file · next file |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Caret browsing · Shortcut menu |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Open the current file in an editor |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Open the location of the current file |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Open one or more files; files can also be dropped onto the window |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Settings |

The remaining keys are used to navigate within a file, and their function depends on its type:

| Shortcuts | Video and music | Documents, slides and e-books | Tables | Pictures |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 seconds back, forward | Previous, next page | One cell left, right | Previous, next picture |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Scroll up, down | One cell up, down | Zoom |
| <kbd>Space</kbd> | Play/pause | One screen down | One screen down | Play/pause animation |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Previous, next file | One screen up, down | One screen up, down | Previous, next file |
| <kbd>Home</kbd> <kbd>End</kbd> | Restart, last file | Beginning, end | Start, end of the row | First, last file |
| Mouse wheel | Volume | Scroll | Scroll | Zoom |

- Video and music: <kbd>M</kbd> mutes, <kbd>[</kbd> <kbd>]</kbd> slow down and speed up playback, <kbd>V</kbd> shows or hides subtitles, <kbd>Z</kbd> <kbd>X</kbd> show subtitles earlier or later, <kbd>A</kbd> switches the audio track, <kbd>B</kbd> sets the start and then the end of an A-B loop and cancels it on the third press, <kbd>,</kbd> <kbd>.</kbd> go to the previous or next frame.
- Slide show: type a number and press <kbd>Enter</kbd> to go to that slide, <kbd>B</kbd> shows a black screen, <kbd>W</kbd> a white one.
- Media keys: while music or a video is open, the play/pause, previous and next media keys on the keyboard work even when Ariadne is in the background. The system media panel and the lock screen show what is playing. This can be turned off in the settings.
- Pictures, videos and PDFs: <kbd>R</kbd> rotates by 90 degrees. Pictures, drawings and maps: <kbd>D</kbd> measures; pictures also show the color under the pointer. Tables and drawings: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> switch between the tabs at the bottom. Tables: hold <kbd>Shift</kbd> while moving to extend the selection.
- Tall pictures: the mouse wheel, <kbd>↑</kbd> <kbd>↓</kbd> and <kbd>PgUp</kbd> <kbd>PgDn</kbd> scroll. <kbd>1</kbd> fits the width, and <kbd>0</kbd> shows the whole picture.
- The mouse wheel zooms 3D models, drawings and maps, and moves through CT and other tomographic scans slice by slice, as do the arrow keys. Scrolling with <kbd>Ctrl</kbd> held always zooms.

## Settings

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/settings/en-dark.webp"><img src=".github/assets/ariadne/settings/en-light.webp" alt="Settings: tabs such as General, Playback, Sound and Subtitles on the left; subtitle style settings on the right, with a preview on the current picture above" width="880"></picture>

Click the gear button at the top right to open the settings. Most changes take effect immediately without confirmation. The search box at the top left finds individual settings.

| Tab | Main settings |
|---|---|
| General | Interface language, theme, glass effect, interface animations, always on top, behavior when opening another file, file order, history of viewed files and playback positions, file associations, the editor for each type of file |
| Playback | Action when playback ends, step for skipping forward and back, functions of the mouse wheel and clicks, brightness and contrast, hardware decoding, deinterlacing |
| Sound | Output device, ten-band equalizer, balance, voice enhancement, volume leveling, maximum volume (up to 200%), MIDI sound bank |
| Subtitles | Preferred language; font, size, color, outline and background; position |
| Pictures | Initial size, function of the mouse wheel, background of transparent areas, sharp pixel edges when enlarged, time per picture in slide shows |
| Documents and e-books | Page view and page color; font, line spacing and margins of e-books; syntax highlighting and line numbers of code |
| Shortcuts | Most shortcuts can be customized; in case of a conflict, the function already using the key is shown |

Settings, history and crash records are stored in `%LOCALAPPDATA%\Ariadne`. The default settings can be restored with one click.

Apart from checking for updates, Ariadne does not access the network. It checks at most once a day, only asks GitHub for the latest version number and sends no files or usage information. This can be turned off on the “About” tab.

### Language

The interface is available in 20 languages: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা and العربية.

By default, the display language of Windows is used, or English if that language is not supported. To change it, select a “Language” on the “General” tab; the change takes effect immediately. The preferred subtitle language follows the interface language by default and can also be set separately.

The interface texts and READMEs in languages other than Simplified Chinese were translated by AI and have not yet been reviewed by native speakers. If you find a mistake, please [report it](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) or [edit the translation directly](CONTRIBUTING.md#翻译) (guide in Chinese).

### File associations

To make Ariadne the default program for opening files:

1. Turn on “Register file associations” on the “General” tab.
2. Click a category such as video or pictures, then enable all formats, disable all formats, or choose the formats to be associated.
3. Click “Open Windows Settings…” and select Ariadne for the desired formats in Windows Settings. Default programs can only be set there by the user.

This function is off by default. When it is turned on, registration entries are added only to the current user's part of the registry (`HKEY_CURRENT_USER`), and the entries of other programs are not modified; when it is turned off, everything is removed. If `ariadne.exe` has been moved, run it once to update the entries. Turn this function off before deleting the program.

## Building

Ariadne is at an early stage of development. No installer is available yet, and it has only been tested on 64-bit Windows 11.

1. Install [Rust](https://rustup.rs). The required version is specified in `rust-toolchain.toml` and is installed automatically during the first build.
2. Install the [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) and select “Desktop development with C++”.
3. Build:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

The result is `target\dist\ariadne.exe`. The first build includes more than five hundred dependencies and takes several minutes. During development, `--profile dist` can be omitted to shorten the build time; the resulting program runs slightly slower and is located in `target\debug`.

To view EPS, PS and older AI files, Ghostscript must be built as well, which takes about three minutes. The following script downloads the source code from the official website and places the result in the folder of `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> If the linker reports the error `LNK1104`, the folder path is usually too long. Use a shorter path, such as `C:\src`.

Before contributing, please read the [contribution guide](CONTRIBUTING.md) (in Chinese).

## Name and icon

In Greek mythology, Ariadne gave Theseus a ball of thread that helped him find his way out of the labyrinth. The icon is likewise drawn as a single thread: its rise and fall is both a mountain range and a sound wave, it then turns into lines of text, and a sun stands above.

## Relationship to Specular

The decoding, the playback engine and the hardware decoding of Ariadne come from [Specular](https://github.com/amazynk/specular), a viewer that supports more than four hundred formats. The interface, its operation, and pages such as MIDI and lyrics were newly developed and are located in [`app/ariadne`](app/ariadne). Many thanks to the authors of Specular.

This repository keeps the entire code and commit history of Specular so that later updates can be merged. `docs/`, `HACKING.md` and `CHANGELOG.md` are documents of Specular and do not describe Ariadne. Ariadne is not an official Specular project. Please [report issues in this repository](https://github.com/matsuokajuri/Ariadne/issues), not to Specular.

## License

Ariadne's own code (the `app` folder) and the built program are licensed under [GPL-3.0](LICENSE). The parts from Specular remain under the [MIT](LICENSE-MIT) license.

Third-party works used:

| | Purpose | License |
|---|---|---|
| [Slint](https://slint.dev) | Interface | GPL-3.0 |
| Decoders and demuxers of [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD, and audio and video formats not supported by Specular | LGPL-2.1 or later; source code and changes in [`third_party/ffmpeg`](third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, older AI files | AGPL-3.0; [official source code](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [changes made in this project](app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Place names from [GeoNames](https://www.geonames.org) | Offline lookup of where a photo was taken, based on its coordinates | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI instrument sounds | [MIT](app/ariadne/sounds/MuseScore_General_License.md) |

The more than four hundred libraries included in the program and the full text of their licenses are listed in [`app/THIRD-PARTY.md`](app/THIRD-PARTY.md) (in Chinese; license texts in the original).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
