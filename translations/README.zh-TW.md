<div align="center">

[简体中文](../README.md) · **繁體中文** · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**在同一個視窗中檢視圖片和文件，播放影片和音樂**

以 Rust 撰寫的 Windows 多媒體播放器和檢視器，為每一類檔案提供專屬的介面。

[![自動檢查](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![支援 Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 授權條款](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[支援的格式](#支援的格式) · [快速鍵](#快速鍵) · [設定](#設定) · [編譯](#編譯) · [與 Specular 的關係](#與-specular-的關係)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne 正在播放影片：黃昏的湖泊和遠山，字幕、進度列和按鈕顯示在畫面上" width="880"></picture>

<sub>螢幕擷取畫面中的影像、字幕、曲目和文件均為示範內容。除設定介面外，螢幕擷取畫面均為英文介面。</sub>

</div>

## 依檔案類型設計的介面

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="投影片：左側為縮圖，中間為日落湖景，下方為演講者備忘稿，右上角為「投影片放映」按鈕"></picture>
<h3>投影片</h3>
左側顯示縮圖，下方顯示演講者備忘稿。按一下「投影片放映」即可全螢幕放映，並可使用空白鍵、方向鍵或簡報筆操作。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="文件：左側為頁面縮圖，右側為附有插圖的 PDF"></picture>
<h3>PDF 和 Word</h3>
可連續捲動，也可單頁或雙頁顯示，左側提供縮圖、目錄和註解。再次開啟時，會回到上次的閱讀位置。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="電子書：雙頁顯示，填滿視窗"></picture>
<h3>電子書</h3>
內容會依視窗大小重新排版，寬度足夠時以雙頁顯示。可調整字型大小和頁面色彩，底部顯示目前的章節和閱讀進度。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="表格：上方為儲存格內容，已選取四個儲存格，右下角顯示平均值和加總"></picture>
<h3>表格</h3>
儲存格的移動和工作表的切換方式與 Excel 相同，列號、欄名和凍結的列一律保持可見。選取範圍後，右下角會顯示平均值和加總。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="圖片：黃昏的湖泊，下方的底片列顯示同一資料夾中的相片"></picture>
<h3>圖片</h3>
使用滑鼠滾輪縮放，按住滑鼠按鍵拖曳即可移動，底部的底片列顯示同一資料夾中的圖片。圖片可旋轉顯示，也可自動放映。長截圖從頂端開始顯示，使用滾輪上下捲動。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="圖面：小屋平面圖，右側為圖層清單"></picture>
<h3>圖面和地圖</h3>
可個別開啟或關閉圖層、測量兩點之間的距離，左下角顯示滑鼠指標所在位置的座標。地圖另提供比例尺和經緯度。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="音樂介面：左側為封面和播放按鈕，中間為同步歌詞，右側為曲目清單"></picture>
<h3>音樂</h3>
同時顯示封面、歌詞和同一資料夾中的曲目。歌詞會隨播放進度同步捲動，按一下歌詞即可跳到對應的位置。連續曲目之間無縫銜接。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI 介面：左側為鋼琴鍵盤，中間為依聲部著色的音符，右側為聲部清單"></picture>
<h3>MIDI</h3>
以鋼琴捲軸顯示音符，並醒目提示正在彈奏的琴鍵。各聲部以不同色彩區分並標示樂器名稱，也可個別調暗。
</td>
</tr>
</table>

此外，影片控制項會顯示在畫面上，並在滑鼠靜止後自動隱藏，含有章節的影片可從左側選擇章節；3D 模型可手動或自動旋轉；CT 等斷層掃描影像可逐層瀏覽，並可切換肺窗、骨窗等窗值設定；字型可輸入自訂文字進行預覽。

## 功能

- **唯讀**：不提供編輯、轉換和另存新檔功能，也不會在使用者的資料夾中產生任何檔案。
- **使用編輯軟體開啟**：按 <kbd>Ctrl</kbd>+<kbd>E</kbd> 或按一下標題列中的「編輯」按鈕，即可使用已安裝的編輯軟體開啟目前的檔案。在編輯軟體中儲存後，會自動顯示變更後的內容，並保持目前的瀏覽位置。可在設定中為每一類檔案指定編輯軟體。
- **自動更新**：其他程式變更目前的檔案或其所在的資料夾後，會自動顯示最新內容。除較大的檔案外，已開啟的檔案可由其他程式直接覆寫儲存。
- **一致的操作方式**：切換檔案、全螢幕、縮放和檢視資訊的快速鍵及按鈕位置，在所有檔案類型中都相同，只有中間的工具會隨檔案類型改變。
- **檔案資訊**：按 <kbd>I</kbd> 可檢視檔案的詳細資訊，例如相片的拍攝時間、地點和裝置，文件的作者，或影片的編碼。
- **尋找和複製**：可在文件、電子書和表格中尋找、選取和複製文字，也可開啟連結，並返回開啟連結前的位置。
- **螢幕助讀程式**：透過 Windows 的協助工具介面提供介面、文件、電子書和表格的內容，包括標題、連結和圖片的替代文字。按 <kbd>F7</kbd> 啟用游標瀏覽，即可使用方向鍵在文件中移動游標和選取文字。
- **註解和追蹤修訂**：PDF、Word 和 PowerPoint 文件中的註解會列在左側，按一下即可前往該處。含有追蹤修訂的文件可在「最終版本」和「顯示修訂」之間切換。
- **受密碼保護的文件**：輸入密碼即可檢視加密的 PDF 和 Office 文件，密碼不會寫入磁碟。
- **字幕**：支援內嵌和外掛的 SRT、ASS 和藍光圖形字幕，並自動偵測文字編碼。ASS 字幕會依原有的位置、色彩和動畫顯示。
- **歌詞**：讀取歌曲旁的同名歌詞檔案和歌曲內嵌的歌詞，支援 LRC、TTML、YRC、QRC、LYS、LQE、SRT 和 ASS 等格式。檔案包含逐字時間資訊時逐字顯示，並可顯示翻譯、發音和注音。已加密的歌詞檔案無法讀取。
- **文字編碼**：自動偵測文字檔、表格和網頁的文字編碼，也可手動指定，並記住每個檔案的選擇。
- **音軌和播放速度**：切換音軌時畫面不會中斷。播放速度可設為 0.5 至 3 倍，音高維持不變。
- **還原播放和閱讀位置**：儲存長影片、有聲書、文件和電子書的位置，以及所選的字幕和音軌。
- **硬體解碼**：使用顯示卡解碼 H.264、HEVC、AV1 和 VP9，顯示卡不支援時會自動切換為軟體解碼。
- **HDR**：顯示器開啟 HDR 時，以實際亮度顯示 HDR 相片和影片；未開啟時，則依顯示器的色彩設定檔進行轉換。
- **RTX 影片超解析度**：放大播放影片時，由 NVIDIA RTX 顯示卡重建細節。預設關閉，可在設定中開啟；不處理 HDR 影片。
- **系統整合**：支援深色和淺色佈景主題、Mica 背景和可折射背景的玻璃材質控制項，以及 Windows 11 最大化按鈕的貼齊版面配置。

## 支援的格式

解碼功能由 [Specular](https://github.com/amazynk/specular) 的解碼函式庫提供。「已測試」欄中的項目均經過逐項驗證；「未逐項測試」欄中的項目已支援，但尚未使用實際檔案逐項驗證。

| | 已測試 | 未逐項測試 |
|---|---|---|
| **圖片** | JPEG、PNG、GIF、WebP、AVIF、HEIC、JPEG XL、JPEG 2000、BMP、TIFF、TGA、QOI、PPM、EXR、HDR、SVG、EPS、PS、ICO、ICNS、PCX、PSD、DDS、JPEG XR、WMF、EMF、Lottie、SVGA、ANS、XBin | XCF、KRA、舊版 AI、相機 RAW、CDR、CMX、MDP、LIVP、WPG、PAG、TGS、ABR、CSH、GRD、ACB、CUBE、ICC |
| **影片** | H.264、HEVC、AV1、VP9、VP8、MPEG-2、MPEG-4、WMV 7–9、VC-1、DivX 3、ProRes、DNxHD、DNxHR、RealVideo 1 和 G2、Theora、VVC、EVC、AVS2、AVS3、H.261、H.263、Dirac、HuffYUV、UT Video、MagicYUV、FFV1、Cinepak、Sorenson 等 60 多種<br>MP4、MKV、WebM、MOV、AVI、WMV、RM、TS、M2TS、MPG、VOB、MXF、FLV、OGV、3GP、NUT、GXF、WTV、IVF、SWF（Flash） | RealVideo 8–10 和 HD（大多數 RMVB）、電視錄影中的字幕、Bink、Smacker、FLA、XFL、DVD、藍光和 VCD 光碟映像、剪輯專案的時間軸（Premiere Pro、After Effects、Final Cut Pro、Kdenlive、Shotcut、OpenTimelineIO、CapCut） |
| **音訊** | MP3、FLAC、WAV、AAC、ALAC、WMA、Vorbis、Opus、APE、WavPack、TTA、AIFF、AC-3、DTS、Dolby TrueHD、DSD、AMR、RealAudio、ADX、aptX、SBC、G.72x、iLBC、SMPTE 302M、MOD、XM、S3M、IT、LMMS | RealAudio Lossless、Audacity（AUP3、AUP）、Ableton Live、FL Studio、REAPER |
| **MIDI** | MID、KAR、RMI、MusicXML、Guitar Pro、MuseScore | ABC、VSQX、UST、SVP、XMI、HMI、HMP、MUS |
| **播放清單** | M3U、M3U8、PLS、XSPF（僅支援本機檔案，網路位址會略過） | |
| **文件** | PDF、EPUB、MOBI、AZW3、KFX、FB2、CHM、DjVu、XPS、TXT、Markdown、Mermaid、OFD、WPD、WRI、ABW、Scribus、reMarkable、BibTeX、RIS | LaTeX、LyX、HLP、FB3、UMD、SNB、AZW4、CAJ、IDML、Scrivener、XMind、FreeMind、Supernote、Samsung Notes、Xournal++、ENEX、Fountain、LRF |
| **辦公文件** | Word、Excel、PowerPoint（Word 2.0、Excel 97 和 PowerPoint 95 至今的新舊格式，包括 XLSB 和 2003 版 XML）、OneNote、Publisher、Project、RTF、CSV、ODT、ODS、ODP、PowerPoint 4.0、HWP、Works、Lotus 1-2-3、Quattro Pro、Gnumeric、MSG | WPS Office 專有格式、HWPX、UOF、SXW、SXC、SXI、EML、PST、OST、MBOX、ICS、VCF、Primavera P6（XER）、GanttProject、Pages、Numbers、Keynote |
| **資料表** | SQLite、Access、DBF、Parquet、Arrow、ORC、GraphPad Prism、LibreOffice Base、ONNX、EVTX、PCAP | SPSS、Stata、SAS、R（RDS、RDATA）、Avro、Tableau、Anki、BSON、MessagePack、CBOR、PyTorch、GGUF、safetensors、GEDCOM、OriginLab OPJ、EVT |
| **網頁和程式碼** | HTML、MHTML、Jupyter、JSON、常見的程式語言、WARC、asciinema、ARC | R Markdown、Quarto、Mathematica（NB）、MATLAB（MLX）、WACZ、WEBARCHIVE、MAFF、PO、XLIFF、TMX、CER、P7B、TORRENT、ttyrec |
| **3D** | STL、OBJ、PLY、OFF、3MF、glTF、GLB、STEP、IGES、FBX、USD、高斯潑濺、DAE、3DS、3DM、X3D、Blender、FCStd、AMF、MD2、MDL、CityGML、CityJSON、LWO、LWS | IFC、VRML、Alembic、Maya（MA）、SAT、BREP、PMX、PMD、MD3、VOX、GOX、Blockbench、Minecraft（SCHEM、LITEMATIC、NBT）、Gmsh、Abaqus、Nastran、ANSYS、LS-DYNA、G-code、CTB |
| **圖面和地圖** | DWG、DXF、Gerber、GDSII、KiCad、draw.io、Excalidraw、GeoJSON、KML、GPX、Shapefile、GeoPackage、MBTiles、Visio（VSDX、VDX）、ODG、Altium、Eagle、DWF、ChemDraw、BPMN、Dia、DST、PES、JEF、Tiled、LDtk、GML | Visio（VSD）、EasyEDA、LTspice、DGN、GraphML、GEXF、tldraw、LightBurn、QGIS、WKT、WKB、E00、CZML、Surfer、Newick、NEXUS |
| **字型** | TTF、OTF、TTC、WOFF、WOFF2、EOT、PFB、GLYPHS | SFD、UFO、TTX |
| **醫學和科學** | DICOM、NIfTI、NRRD、MRC、FITS、VTK、HDF5、CZI、OMNIC、MiniSEED、WFDB、EDF、BrainVision、PDB、mmCIF、MMTF、FASTA、FASTQ、BAM、AB1、MF4 | JCAMP-DX、OPUS、XRDML、BRML、SAC、CML、VCF、SPICE RAW、Touchstone、OIF、OIB、ZVI、ABF、WDF |

- Word、PowerPoint、RTF、ODT、ODP 和網頁由 Windows 內建的 Edge 在背景排版。排版過程不會存取網路，因此不會顯示網頁中的外部圖片。Markdown 和 Jupyter 中的公式同樣由 Edge 排版，包含不支援命令的公式依原文顯示。
- Flash 動畫、Mermaid 圖表和 PDF 動態表單（XFA）由隨附的 Ruffle、Mermaid 和 PDF.js 在背景的 Edge 中顯示，同樣不會存取網路。動態表單中的計算指令碼會執行，但不會變更檔案。
- 剪輯專案僅顯示時間軸和片段清單，不播放素材。文件、筆記本和模型檔案中的巨集和程式碼不會執行。
- WMV 和 WMA 使用 Windows 內建的解碼器；Windows N 版本必須先安裝 Microsoft 的「媒體功能套件」。
- PDF 和 EPS 未內嵌字型時，會以系統中已安裝的字型取代：優先使用同名字型，其次依文字種類和字型外觀選擇相近的字型，直排文字也適用。
- PDF、EPUB、MOBI、AZW3、WebP 和 Office 檔案不完整時（例如下載中斷），會顯示已包含的內容，並註明缺少的部分。如果現有部分不足以顯示，則無法開啟。
- 使用憑證加密的 PDF，需要 Windows 憑證存放區中有對應的憑證，且使用其私密金鑰時不需輸入 PIN。
- EPS、PS 和舊版 AI 由 [Ghostscript](https://www.ghostscript.com) 在背景算繪，該程式無法存取使用者的其他檔案，且[需要另外編譯](#編譯)。
- DWG 中的 3D 實體會顯示為線框；Excel 公式顯示檔案中儲存的計算結果。
- SolidWorks、Inventor、CATIA、Revit、3ds Max、InDesign 和 Adobe XD 檔案僅顯示內嵌的預覽圖。

RealVideo 8–10 和 HD（大多數 RMVB 使用這類編碼）沒有可公開取得的實際影片可供測試，目前僅以合成資料與 FFmpeg 逐影格比對，結果完全一致。杜比視界 Profile 5 同樣沒有可公開取得的實際影片。如遇到無法播放的檔案，請[回報問題](https://github.com/matsuokajuri/Ariadne/issues)。

**尚未支援**：

- 受數位版權管理（DRM）保護的檔案，以及受 Microsoft 權限管理保護的 Office 文件。
- Blackmagic 的 BRAW、RED 的 R3D，以及 ECW、MrSID 地圖：受授權條款限制。
- Access 中的表單、報表、巨集和模組，以及 Office 的地圖圖表。
- 場編碼的 AVS2 影片，以及 AVS3 第二階段的影片。

檔案內容未能完整讀取時（例如僅有預覽圖、缺少字型或部分圖形未顯示），檔案名稱旁會顯示「內容不完整」標記，將滑鼠停留在標記上可查看具體原因。沒有支援壓縮檔的計畫。

## 快速鍵

| 快速鍵 | 功能 |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | 上一個、下一個檔案；圖片、影片和音樂也可使用 <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> 或 <kbd>F11</kbd> · <kbd>Esc</kbd> | 全螢幕 · 結束全螢幕 |
| <kbd>F5</kbd> | 放映投影片、文件和圖片 |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 縮放 · 符合視窗大小 · 原始大小 |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | 目錄和縮圖（圖片為底部的底片列） · 圖層、聲部和視角 · 檔案資訊 |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | 尋找 · 下一個相符項目，同時按住 <kbd>Shift</kbd> 則為上一個 |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | 複製選取的文字、儲存格或目前的圖片 · 全選 |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | 移至指定的頁面，文字檔則為指定的行 |
| <kbd>Alt</kbd>+<kbd>←</kbd> | 返回開啟連結前的位置 |
| 滑鼠側鍵 | 返回開啟連結前的位置，沒有時切換到上一個檔案 · 下一個檔案 |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | 游標瀏覽 · 快顯功能表 |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | 使用編輯軟體開啟目前的檔案 |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | 開啟目前檔案的所在位置 |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 開啟一個或多個檔案，也可將檔案拖放到視窗中 |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | 設定 |

其餘按鍵用於在檔案內瀏覽，功能依檔案類型而異：

| 快速鍵 | 影片和音樂 | 文件、投影片和電子書 | 表格 | 圖片 |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 倒轉、快轉 5 秒 | 上一頁、下一頁 | 向左、向右移動一格 | 上一張、下一張圖片 |
| <kbd>↑</kbd> <kbd>↓</kbd> | 音量 | 向上、向下捲動 | 向上、向下移動一格 | 縮放 |
| <kbd>空白鍵</kbd> | 播放/暫停 | 向下捲動一個畫面 | 向下捲動一個畫面 | 播放/暫停動畫 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 上一個、下一個檔案 | 向上、向下捲動一個畫面 | 向上、向下捲動一個畫面 | 上一個、下一個檔案 |
| <kbd>Home</kbd> <kbd>End</kbd> | 從頭播放、最後一個檔案 | 開頭、結尾 | 列首、列尾 | 第一個、最後一個檔案 |
| 滑鼠滾輪 | 音量 | 捲動 | 捲動 | 縮放 |

- 影片和音樂：<kbd>M</kbd> 靜音，<kbd>[</kbd> <kbd>]</kbd> 減慢、加快播放，<kbd>V</kbd> 顯示或關閉字幕，<kbd>Z</kbd> <kbd>X</kbd> 字幕提前、延後，<kbd>A</kbd> 切換音軌，<kbd>B</kbd> 依序設定 A-B 重複播放的起點和終點，第三次按下時取消，<kbd>,</kbd> <kbd>.</kbd> 上一個、下一個影格。
- 放映：輸入數字後按 <kbd>Enter</kbd> 前往對應的投影片，<kbd>B</kbd> 黑畫面，<kbd>W</kbd> 白畫面。
- 媒體鍵：播放音樂或影片時，即使 Ariadne 位於背景，鍵盤上的播放/暫停、上一個和下一個媒體鍵同樣有效；系統媒體面板和鎖定畫面上會顯示正在播放的內容。可在設定中關閉。
- 圖片、影片和 PDF：<kbd>R</kbd> 旋轉 90 度。圖片、圖面和地圖：<kbd>D</kbd> 測量；圖片也會顯示指標處的色彩。表格和圖面：<kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> 切換底部的索引標籤。表格：按住 <kbd>Shift</kbd> 並移動可擴大選取範圍。
- 長圖：使用滾輪、<kbd>↑</kbd> <kbd>↓</kbd> 和 <kbd>PgUp</kbd> <kbd>PgDn</kbd> 捲動，<kbd>1</kbd> 符合頁寬，<kbd>0</kbd> 顯示整張圖片。
- 3D 模型、圖面和地圖使用滑鼠滾輪縮放；CT 等斷層掃描影像使用滑鼠滾輪和方向鍵逐層切換。按住 <kbd>Ctrl</kbd> 並捲動滾輪時一律為縮放。

## 設定

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/zh-TW-dark.webp"><img src="../.github/assets/ariadne/settings/zh-TW-light.webp" alt="設定介面：左側為一般、播放、音效、字幕等索引標籤，右側為字幕樣式設定，上方以目前的畫面作為預覽" width="880"></picture>

按一下右上角的齒輪按鈕即可開啟設定。大多數變更會立即生效，無須確認；可使用左上角的搜尋方塊尋找設定項目。

| 索引標籤 | 主要設定 |
|---|---|
| 一般 | 介面語言、佈景主題、玻璃效果、介面動畫、最上層顯示、開啟新檔案時的行為、檔案排序方式、瀏覽和播放位置的記錄、檔案關聯、各類檔案的編輯軟體 |
| 播放 | 播放結束後的動作、快轉和倒轉的間隔、滑鼠滾輪和點按的功能、亮度和對比、硬體解碼、去交錯 |
| 音效 | 輸出裝置、十段等化器、聲道平衡、人聲增強、音量標準化、最大音量（最高可達 200%）、MIDI 音色庫 |
| 字幕 | 偏好的語言，字型、大小、色彩、外框和背景，顯示位置 |
| 圖片 | 初始大小、滑鼠滾輪的功能、透明區域的背景、放大時保留像素邊緣、自動放映時每張圖片的停留時間 |
| 文件和電子書 | 翻頁方式、頁面色彩，電子書的字型、行距和邊界，程式碼的語法醒目提示和行號 |
| 快速鍵 | 可自訂大部分的快速鍵，發生衝突時會顯示已使用該按鍵的功能 |

設定、歷程記錄和當機記錄儲存在 `%LOCALAPPDATA%\Ariadne`，可一鍵還原預設設定。

除檢查更新外，Ariadne 不存取網路。檢查更新每天最多一次，僅向 GitHub 查詢最新版本號碼，不傳送檔案和使用資訊，可在「關於」索引標籤中關閉。

### 語言

介面支援 20 種語言：简体中文、繁體中文、English、日本語、한국어、Deutsch、Español、Français、Italiano、Português (Brasil)、Polski、Русский、Українська、Türkçe、Tiếng Việt、Bahasa Indonesia、ไทย、हिन्दी、বাংলা 和 العربية。

預設使用 Windows 的顯示語言，不支援該語言時則顯示英文。如需變更，請在「一般」索引標籤中選擇「語言」，變更後立即生效。偏好的字幕語言預設與介面語言相同，也可個別設定。

簡體中文以外的介面文字和說明文件由 AI 翻譯，尚未經過母語人士校閱。如發現錯誤，請[回報](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml)，或[直接修改譯文](../CONTRIBUTING.md#翻译)（指南為簡體中文）。

### 檔案關聯

將 Ariadne 設為開啟檔案的預設程式：

1. 在「一般」索引標籤中啟用「註冊檔案關聯」。
2. 按一下影片、圖片等類別，選擇全部啟用、全部停用，或自訂要關聯的格式。
3. 按一下「開啟 Windows 設定…」，在 Windows 設定中為所需的格式選擇 Ariadne。預設程式只能由使用者在 Windows 設定中指定。

此功能預設為關閉。啟用後，僅會在目前使用者的登錄檔（`HKEY_CURRENT_USER`）中新增登錄項目，不會修改其他程式的內容；關閉後會全部移除。移動 `ariadne.exe` 後，重新執行一次即可更新登錄項目。刪除程式前，請先關閉此功能。

## 編譯

Ariadne 處於早期開發階段，尚未提供安裝程式，目前僅在 64 位元 Windows 11 上測試。

1. 安裝 [Rust](https://rustup.rs)。所需版本由 `rust-toolchain.toml` 指定，首次編譯時會自動安裝。
2. 安裝 [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/)，並勾選「使用 C++ 的桌面開發」。
3. 編譯：

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

編譯結果位於 `target\dist\ariadne.exe`。首次編譯包含 500 多個相依套件，需要數分鐘。開發時可省略 `--profile dist` 以縮短編譯時間，產生的程式執行速度稍慢，位於 `target\debug`。

如需檢視 EPS、PS 和舊版 AI 檔案，還需要編譯 Ghostscript，約需 3 分鐘。下列指令碼會從官方網站下載原始碼，並將編譯結果放在 `ariadne.exe` 所在的資料夾：

```powershell
pwsh app/ghostscript.ps1
```

> 如果連結時出現 `LNK1104` 錯誤，通常是因為資料夾路徑過長，請改用較短的路徑，例如 `C:\src`。

參與開發前，請先閱讀[貢獻指南](../CONTRIBUTING.md)（簡體中文）。

## 名稱和圖示

阿里阿德涅（Ariadne）是希臘神話中的人物，她將線團交給忒修斯，幫助他走出迷宮。圖示同樣由一條線構成：起伏之處既是山巒，也是聲波，隨後轉折為一行行文字，上方則是一輪太陽。

## 與 Specular 的關係

Ariadne 的解碼、播放引擎和硬體解碼來自 [Specular](https://github.com/amazynk/specular)，一款支援 400 多種格式的檢視器；介面、操作方式以及 MIDI、歌詞等頁面為重新開發，位於 [`app/ariadne`](../app/ariadne)。感謝 Specular 的各位作者。

本儲存庫保留 Specular 的全部程式碼和提交歷史，以便合併後續更新。`docs/`、`HACKING.md` 和 `CHANGELOG.md` 為 Specular 的文件，與 Ariadne 無關。Ariadne 並非 Specular 的官方專案，相關問題請[提交至本儲存庫](https://github.com/matsuokajuri/Ariadne/issues)，請勿向 Specular 回報。

## 授權條款

Ariadne 的自有程式碼（`app` 資料夾）和編譯後的程式採用 [GPL-3.0](../LICENSE) 授權條款。來自 Specular 的部分仍採用 [MIT](../LICENSE-MIT) 授權條款。

使用的第三方作品：

| | 用途 | 授權條款 |
|---|---|---|
| [Slint](https://slint.dev) | 介面 | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1 的解碼器和解多工器 | RealVideo、RealAudio、DNxHD，以及 Specular 不支援的影音格式 | LGPL-2.1 或更新版本，原始碼和修改內容請參閱 [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS、PS、舊版 AI | AGPL-3.0，[官方原始碼](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081)，[本專案的修改內容](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) 的地名資料 | 根據相片座標離線查詢拍攝地點 | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI 樂器音色 | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

程式包含的 400 多個函式庫及其授權條款全文，請參閱 [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md)（簡體中文，授權條款為原文）。

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
