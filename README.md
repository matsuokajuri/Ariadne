<div align="center">

**简体中文** · [繁體中文](translations/README.zh-TW.md) · [English](README.en.md) · [日本語](translations/README.ja.md) · [한국어](translations/README.ko.md) · [Deutsch](translations/README.de.md) · [Español](translations/README.es.md) · [Français](translations/README.fr.md) · [Italiano](translations/README.it.md) · [Português (Brasil)](translations/README.pt-BR.md) · [Polski](translations/README.pl.md) · [Русский](translations/README.ru.md) · [Українська](translations/README.uk.md) · [Türkçe](translations/README.tr.md) · [Tiếng Việt](translations/README.vi.md) · [Bahasa Indonesia](translations/README.id.md) · [ไทย](translations/README.th.md) · [हिन्दी](translations/README.hi.md) · [বাংলা](translations/README.bn.md) · [العربية](translations/README.ar.md)

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**在一个窗口中查看图片和文档，播放视频和音乐**

使用 Rust 编写的 Windows 多媒体播放器和查看器，为每类文件提供专门的界面。

[![自动检查](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![支持 Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 许可证](https://img.shields.io/badge/license-GPL--3.0-3DA639)](LICENSE)

[支持的格式](#支持的格式) · [快捷键](#快捷键) · [设置](#设置) · [编译](#编译) · [与 Specular 的关系](#与-specular-的关系)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/video-dark.webp"><img src=".github/assets/ariadne/video-light.webp" alt="Ariadne 正在播放视频：黄昏的湖泊和远山，字幕、进度条和按钮显示在画面上" width="880"></picture>

<sub>截图中的画面、字幕、曲目和文档均为演示内容。</sub>

</div>

## 针对文件类型的界面

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/slides-dark.webp"><img src=".github/assets/ariadne/slides-light.webp" alt="幻灯片：左侧为缩略图，中间为日落湖景，下方为演讲者备注，右上角为“放映”按钮"></picture>
<h3>幻灯片</h3>
左侧显示缩略图，下方显示演讲者备注。单击“放映”进入全屏放映，支持空格键、方向键和翻页笔。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/pdf-dark.webp"><img src=".github/assets/ariadne/pdf-light.webp" alt="文档：左侧为页面缩略图，右侧为带插图的 PDF"></picture>
<h3>PDF 和 Word</h3>
支持连续滚动、单页和双页显示，左侧提供缩略图、目录和批注。再次打开时恢复上次的阅读位置。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/book-dark.webp"><img src=".github/assets/ariadne/book-light.webp" alt="电子书：双页显示，填满窗口"></picture>
<h3>电子书</h3>
根据窗口大小重新排版，宽度足够时显示双页。可调整字号和页面颜色，底部显示当前章节和阅读进度。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/table-dark.webp"><img src=".github/assets/ariadne/table-light.webp" alt="表格：上方为单元格内容，选中四个单元格，右下角显示平均值和总和"></picture>
<h3>表格</h3>
单元格导航和工作表切换方式与 Excel 一致，行号、列标和冻结行始终可见。选中区域后，右下角显示平均值和总和。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/image-dark.webp"><img src=".github/assets/ariadne/image-light.webp" alt="图片：黄昏的湖泊，下方胶片条显示同一文件夹中的照片"></picture>
<h3>图片</h3>
使用滚轮缩放，按住鼠标拖动，底部胶片条显示同一文件夹中的图片。支持旋转显示和自动放映。长截图从顶部开始显示，使用滚轮上下滚动。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/drawing-dark.webp"><img src=".github/assets/ariadne/drawing-light.webp" alt="图纸：小屋平面图，右侧为图层列表"></picture>
<h3>图纸和地图</h3>
可单独开关图层、测量两点间的距离，左下角显示鼠标所在位置的坐标。地图提供比例尺和经纬度。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/music-dark.webp"><img src=".github/assets/ariadne/music-light.webp" alt="音乐界面：左侧为封面和播放按钮，中间为同步歌词，右侧为曲目列表"></picture>
<h3>音乐</h3>
同时显示封面、歌词和同一文件夹中的曲目。歌词随播放同步滚动，单击歌词可跳转到对应位置。连续曲目之间无缝衔接。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/midi-dark.webp"><img src=".github/assets/ariadne/midi-light.webp" alt="MIDI 界面：左侧为钢琴键盘，中间为按声部着色的音符，右侧为声部列表"></picture>
<h3>MIDI</h3>
以钢琴卷帘显示音符，并高亮正在演奏的琴键。各声部以不同颜色区分并标注乐器名称，可单独调暗。
</td>
</tr>
</table>

此外，视频控件显示在画面上，鼠标静止后自动隐藏，含章节的视频可从左侧选择章节；三维模型支持手动和自动旋转；CT 等断层扫描可逐层浏览，并可切换肺窗、骨窗等预设；字体可输入文字进行预览。

## 功能

- **只读**：不提供编辑、转换和另存为功能，不会在用户的文件夹中生成任何文件。
- **使用编辑软件打开**：按 <kbd>Ctrl</kbd>+<kbd>E</kbd> 或单击标题栏中的“编辑”按钮，使用已安装的编辑软件打开当前文件。在编辑软件中保存后，自动显示更改后的内容，并保持当前的浏览位置。可在设置中为每类文件指定编辑软件。
- **自动更新**：其他程序更改当前文件或其所在的文件夹后，自动显示最新内容。除较大的文件外，已打开的文件可由其他程序直接覆盖保存。
- **一致的操作**：切换文件、全屏、缩放和查看信息的快捷键及按钮位置在所有文件类型中保持一致，仅中间的工具随文件类型变化。
- **文件信息**：按 <kbd>I</kbd> 查看文件的详细信息，例如照片的拍摄时间、地点和设备，文档的作者，视频的编码。
- **查找和复制**：支持在文档、电子书和表格中查找、选择和复制文字。支持打开链接，并可返回跳转前的位置。
- **屏幕阅读器**：通过 Windows 的辅助功能接口提供界面、文档、电子书和表格的内容，包括标题、链接和图片的替代文字。按 <kbd>F7</kbd> 启用光标浏览，即可使用方向键在文档中移动光标和选择文字。
- **批注和修订**：在左侧列出 PDF、Word 和 PowerPoint 文档中的批注，单击即可定位。含修订的文档可在“最终版本”和“显示修订”之间切换。
- **受密码保护的文档**：输入密码即可查看加密的 PDF 和 Office 文档，密码不会写入磁盘。
- **字幕**：支持内嵌和外挂的 SRT、ASS 和蓝光图形字幕，自动识别文字编码。ASS 字幕按原有的位置、颜色和动画显示。
- **歌词**：读取歌曲旁边的同名歌词文件和歌曲内嵌的歌词，支持 LRC、TTML、YRC、QRC、LYS、LQE、SRT 和 ASS 等格式。文件包含逐字时间信息时逐字显示，并可显示翻译、发音和注音。已加密的歌词文件无法读取。
- **文字编码**：自动识别文本、表格和网页的文字编码，也可手动指定，并记住每个文件的选择。
- **音轨和倍速**：切换音轨时画面不中断。支持 0.5 至 3 倍速播放，音调保持不变。
- **恢复播放和阅读位置**：保存长视频、有声书、文档和电子书的位置，以及所选的字幕和音轨。
- **硬件解码**：使用显卡解码 H.264、HEVC、AV1 和 VP9，显卡不支持时自动切换为软件解码。
- **HDR**：显示器启用 HDR 时，按实际亮度显示 HDR 照片和视频；未启用时，根据显示器的色彩配置转换。
- **RTX 视频超分**：放大播放视频时，由 NVIDIA RTX 显卡重建细节。默认关闭，可在设置中开启；不处理 HDR 视频。
- **系统集成**：支持深色和浅色主题、云母背景和可折射背景的玻璃材质控件，以及 Windows 11 最大化按钮的贴靠布局。

## 支持的格式

解码功能由 [Specular](https://github.com/amazynk/specular) 的解码库提供。“已测试”一列均经过逐项验证；“未逐项测试”一列已支持，但尚未使用实际文件逐项验证。

| | 已测试 | 未逐项测试 |
|---|---|---|
| **图片** | JPEG、PNG、GIF、WebP、AVIF、HEIC、JPEG XL、JPEG 2000、BMP、TIFF、TGA、QOI、PPM、EXR、HDR、SVG、EPS、PS、ICO、ICNS、PCX、PSD、DDS、JPEG XR、WMF、EMF、Lottie、SVGA、ANS、XBin | XCF、KRA、旧版 AI、相机 RAW、CDR、CMX、MDP、LIVP、WPG、PAG、TGS、ABR、CSH、GRD、ACB、CUBE、ICC |
| **视频** | H.264、HEVC、AV1、VP9、VP8、MPEG-2、MPEG-4、WMV 7–9、VC-1、DivX 3、ProRes、DNxHD、DNxHR、RealVideo 1 和 G2、Theora、VVC、EVC、AVS2、AVS3、H.261、H.263、Dirac、HuffYUV、UT Video、MagicYUV、FFV1、Cinepak、Sorenson 等六十多种<br>MP4、MKV、WebM、MOV、AVI、WMV、RM、TS、M2TS、MPG、VOB、MXF、FLV、OGV、3GP、NUT、GXF、WTV、IVF、SWF（Flash） | RealVideo 8–10 和 HD（多数 RMVB）、电视录像中的字幕、Bink、Smacker、FLA、XFL、DVD、蓝光和 VCD 光盘映像、剪辑工程的时间线（Premiere Pro、After Effects、Final Cut Pro、Kdenlive、Shotcut、OpenTimelineIO、CapCut） |
| **音频** | MP3、FLAC、WAV、AAC、ALAC、WMA、Vorbis、Opus、APE、WavPack、TTA、AIFF、AC-3、DTS、Dolby TrueHD、DSD、AMR、RealAudio、ADX、aptX、SBC、G.72x、iLBC、SMPTE 302M、MOD、XM、S3M、IT、LMMS | RealAudio Lossless、Audacity（AUP3、AUP）、Ableton Live、FL Studio、REAPER |
| **MIDI** | MID、KAR、RMI、MusicXML、Guitar Pro、MuseScore | ABC、VSQX、UST、SVP、XMI、HMI、HMP、MUS |
| **播放列表** | M3U、M3U8、PLS、XSPF（仅支持本地文件，网络地址将被跳过） | |
| **文档** | PDF、EPUB、MOBI、AZW3、KFX、FB2、CHM、DjVu、XPS、TXT、Markdown、Mermaid、OFD、WPD、WRI、ABW、Scribus、reMarkable、BibTeX、RIS | LaTeX、LyX、HLP、FB3、UMD、SNB、AZW4、CAJ、IDML、Scrivener、XMind、FreeMind、Supernote、Samsung Notes、Xournal++、ENEX、Fountain、LRF |
| **办公文档** | Word、Excel、PowerPoint（Word 2.0、Excel 97 和 PowerPoint 95 至今的新旧格式，包括 XLSB 和 2003 版 XML）、OneNote、Publisher、Project、RTF、CSV、ODT、ODS、ODP、PowerPoint 4.0、HWP、Works、Lotus 1-2-3、Quattro Pro、Gnumeric、MSG | WPS 专有格式、HWPX、UOF、SXW、SXC、SXI、EML、PST、OST、MBOX、ICS、VCF、Primavera P6（XER）、GanttProject、Pages、Numbers、Keynote |
| **数据表** | SQLite、Access、DBF、Parquet、Arrow、ORC、GraphPad Prism、LibreOffice Base、ONNX、EVTX、PCAP | SPSS、Stata、SAS、R（RDS、RDATA）、Avro、Tableau、Anki、BSON、MessagePack、CBOR、PyTorch、GGUF、safetensors、GEDCOM、OriginLab OPJ、EVT |
| **网页和代码** | HTML、MHTML、Jupyter、JSON、常见的编程语言、WARC、asciinema、ARC | R Markdown、Quarto、Mathematica（NB）、MATLAB（MLX）、WACZ、WEBARCHIVE、MAFF、PO、XLIFF、TMX、CER、P7B、TORRENT、ttyrec |
| **三维** | STL、OBJ、PLY、OFF、3MF、glTF、GLB、STEP、IGES、FBX、USD、高斯泼溅、DAE、3DS、3DM、X3D、Blender、FCStd、AMF、MD2、MDL、CityGML、CityJSON、LWO、LWS | IFC、VRML、Alembic、Maya（MA）、SAT、BREP、PMX、PMD、MD3、VOX、GOX、Blockbench、Minecraft（SCHEM、LITEMATIC、NBT）、Gmsh、Abaqus、Nastran、ANSYS、LS-DYNA、G-code、CTB |
| **图纸和地图** | DWG、DXF、Gerber、GDSII、KiCad、draw.io、Excalidraw、GeoJSON、KML、GPX、Shapefile、GeoPackage、MBTiles、Visio（VSDX、VDX）、ODG、Altium、Eagle、DWF、ChemDraw、BPMN、Dia、DST、PES、JEF、Tiled、LDtk、GML | Visio（VSD）、EasyEDA、LTspice、DGN、GraphML、GEXF、tldraw、LightBurn、QGIS、WKT、WKB、E00、CZML、Surfer、Newick、NEXUS |
| **字体** | TTF、OTF、TTC、WOFF、WOFF2、EOT、PFB、GLYPHS | SFD、UFO、TTX |
| **医学和科学** | DICOM、NIfTI、NRRD、MRC、FITS、VTK、HDF5、CZI、OMNIC、MiniSEED、WFDB、EDF、BrainVision、PDB、mmCIF、MMTF、FASTA、FASTQ、BAM、AB1、MF4 | JCAMP-DX、OPUS、XRDML、BRML、SAC、CML、VCF、SPICE RAW、Touchstone、OIF、OIB、ZVI、ABF、WDF |

- Word、PowerPoint、RTF、ODT、ODP 和网页由 Windows 自带的 Edge 在后台排版。排版过程不访问网络，因此不显示网页中的外部图片。Markdown 和 Jupyter 中的公式同样由 Edge 排版，包含不支持命令的公式按原文显示。
- Flash 动画、Mermaid 图表和 PDF 动态表单（XFA）由随附的 Ruffle、Mermaid 和 PDF.js 在后台的 Edge 中显示，同样不访问网络。动态表单中的计算脚本会执行，但不会更改文件。
- 剪辑工程仅显示时间线和片段清单，不播放素材。文档、笔记本和模型文件中的宏和代码不会执行。
- WMV 和 WMA 使用 Windows 自带的解码器；Windows N 版需要先安装 Microsoft 的“媒体功能包”。
- PDF 和 EPS 未嵌入字体时，使用系统中已安装的字体替代：优先使用同名字体，其次根据文字种类和字形选择相近字体，竖排文字同样适用。
- PDF、EPUB、MOBI、AZW3、WebP 和 Office 文件不完整时（例如下载中断），显示已包含的内容，并注明缺少的部分。如果现有部分不足以显示，则无法打开。
- 使用证书加密的 PDF 需要 Windows 证书存储中有对应的证书，且使用其私钥时无需输入 PIN。
- EPS、PS 和旧版 AI 由 [Ghostscript](https://www.ghostscript.com) 在后台渲染，该程序无法访问用户的其他文件，[需要单独编译](#编译)。
- DWG 中的三维实体显示为线框；Excel 公式显示文件中保存的计算结果。
- SolidWorks、Inventor、CATIA、Revit、3ds Max、InDesign 和 Adobe XD 文件仅显示内嵌的预览图。

RealVideo 8–10 和 HD（多数 RMVB 使用此类编码）缺少可公开使用的实际影片，目前仅以合成数据与 FFmpeg 逐帧比对，结果完全一致。杜比视界 Profile 5 同样缺少可公开使用的实际影片。如遇无法播放的文件，请[提交问题](https://github.com/matsuokajuri/Ariadne/issues)。

**暂不支持**：

- 受版权保护（DRM）的文件，以及受 Microsoft 权限管理保护的 Office 文档。
- Blackmagic 的 BRAW、RED 的 R3D，以及 ECW、MrSID 地图：受许可证限制。
- Access 中的窗体、报表、宏和模块，以及 Office 的地图图表。
- 场编码的 AVS2 视频，以及 AVS3 第二阶段的视频。

文件内容未能完整读取时（例如仅有预览图、缺少字体或部分图形未显示），文件名旁会显示“内容不完整”标记，鼠标悬停时显示具体原因。不计划支持压缩包。

## 快捷键

| 快捷键 | 功能 |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | 上一个、下一个文件；图片、视频和音乐还可使用 <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> 或 <kbd>F11</kbd> · <kbd>Esc</kbd> | 全屏 · 退出全屏 |
| <kbd>F5</kbd> | 放映幻灯片、文档和图片 |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 缩放 · 适应窗口 · 原始大小 |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | 目录和缩略图（图片为底部胶片条） · 图层、声部和视角 · 文件信息 |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | 查找 · 下一个匹配项，同时按住 <kbd>Shift</kbd> 为上一个 |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | 复制所选文字、单元格或当前图片 · 全选 |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | 转到指定的页，文本文件为指定的行 |
| <kbd>Alt</kbd>+<kbd>←</kbd> | 返回打开链接前的位置 |
| 鼠标侧键 | 返回打开链接前的位置，没有时切换到上一个文件 · 下一个文件 |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | 光标浏览 · 快捷菜单 |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | 使用编辑软件打开当前文件 |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | 打开当前文件所在位置 |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 打开一个或多个文件，也可将文件拖放到窗口 |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | 设置 |

其余按键用于文件内导航，功能因文件类型而异：

| 快捷键 | 视频和音乐 | 文档、幻灯片和电子书 | 表格 | 图片 |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 快退、快进 5 秒 | 翻页 | 左、右移动一格 | 切换图片 |
| <kbd>↑</kbd> <kbd>↓</kbd> | 音量 | 向上、向下滚动 | 上、下移动一格 | 缩放 |
| <kbd>空格</kbd> | 播放/暂停 | 向下滚动一屏 | 向下滚动一屏 | 播放/暂停动画 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 切换文件 | 上、下滚动一屏 | 上、下滚动一屏 | 切换文件 |
| <kbd>Home</kbd> <kbd>End</kbd> | 从头播放、最后一个文件 | 开头、末尾 | 行首、行尾 | 第一个、最后一个文件 |
| 滚轮 | 音量 | 滚动 | 滚动 | 缩放 |

- 视频和音乐：<kbd>M</kbd> 静音，<kbd>[</kbd> <kbd>]</kbd> 减慢、加快播放，<kbd>V</kbd> 显示或关闭字幕，<kbd>Z</kbd> <kbd>X</kbd> 字幕提前、延后，<kbd>A</kbd> 切换音轨，<kbd>B</kbd> 依次设置 A-B 循环的起点和终点，第三次按下时取消，<kbd>,</kbd> <kbd>.</kbd> 上一帧、下一帧。
- 放映：输入数字后按 <kbd>Enter</kbd> 转到对应的幻灯片，<kbd>B</kbd> 黑屏，<kbd>W</kbd> 白屏。
- 媒体键：播放音乐或视频时，即使 Ariadne 位于后台，键盘上的播放/暂停、上一个和下一个媒体键同样有效；系统媒体面板和锁定屏幕上显示正在播放的内容。可在设置中关闭。
- 图片、视频和 PDF：<kbd>R</kbd> 旋转 90 度。图片、图纸和地图：<kbd>D</kbd> 测量；图片还会显示指针处的颜色。表格和图纸：<kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> 切换底部标签。表格：按住 <kbd>Shift</kbd> 移动可扩展选区。
- 长图：滚轮、<kbd>↑</kbd> <kbd>↓</kbd> 和 <kbd>PgUp</kbd> <kbd>PgDn</kbd> 用于滚动，<kbd>1</kbd> 适合宽度，<kbd>0</kbd> 显示整张图片。
- 三维模型、图纸和地图使用滚轮缩放；CT 等断层扫描使用滚轮和方向键逐层切换。按住 <kbd>Ctrl</kbd> 滚动始终为缩放。

## 设置

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/settings-dark.webp"><img src=".github/assets/ariadne/settings-light.webp" alt="设置界面：左侧为通用、播放、声音、字幕等选项卡，右侧为字幕样式设置，上方以当前画面作为预览" width="880"></picture>

单击右上角的齿轮按钮打开设置。多数更改立即生效，无需确认；可通过左上角的搜索框查找设置项。

| 选项卡 | 主要设置 |
|---|---|
| 通用 | 界面语言、主题、玻璃效果、界面动画、窗口置顶、打开新文件时的行为、文件排序方式、浏览和播放位置的记录、文件关联、各类文件的编辑软件 |
| 播放 | 播放结束后的操作、快进和快退的步长、滚轮和鼠标单击的功能、亮度和对比度、硬件解码、反交错 |
| 声音 | 输出设备、十段均衡器、声道平衡、人声增强、音量均衡、最大音量（可达 200%）、MIDI 音色库 |
| 字幕 | 首选语言，字体、大小、颜色、描边和背景，显示位置 |
| 图片 | 初始大小、滚轮功能、透明区域的背景、放大时保留像素边缘、自动放映的停留时间 |
| 文档和电子书 | 翻页方式、页面颜色，电子书的字体、行距和页边距，代码的语法高亮和行号 |
| 快捷键 | 可自定义大部分快捷键，发生冲突时提示占用的功能 |

设置、历史记录和崩溃记录保存在 `%LOCALAPPDATA%\Ariadne`，可一键恢复默认设置。

除检查更新外，Ariadne 不访问网络。检查更新每天最多一次，仅向 GitHub 查询最新版本号，不发送文件和使用信息，可在“关于”选项卡中关闭。

### 语言

界面支持 20 种语言：简体中文、繁體中文、English、日本語、한국어、Deutsch、Español、Français、Italiano、Português (Brasil)、Polski、Русский、Українська、Türkçe、Tiếng Việt、Bahasa Indonesia、ไทย、हिन्दी、বাংলা 和 العربية。

默认使用 Windows 的显示语言，不支持该语言时显示英语。如需更改，请在“通用”选项卡中选择“语言”，更改后立即生效。首选字幕语言默认与界面语言一致，也可单独设置。

简体中文以外的界面文字和说明文档由 AI 翻译，尚未经过母语者校对。如发现错误，请[反馈](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml)，或[直接修改译文](CONTRIBUTING.md#翻译)。

### 文件关联

将 Ariadne 设为默认打开程序的步骤：

1. 在“通用”选项卡中启用“注册文件关联”。
2. 单击视频、图片等类别，选择全部启用、全部停用，或自定义需要关联的格式。
3. 单击“打开 Windows 设置…”，在 Windows 设置中为所需格式选择 Ariadne。默认程序只能由用户在 Windows 设置中指定。

此功能默认关闭。启用后仅在当前用户的注册表（`HKEY_CURRENT_USER`）中添加注册信息，不修改其他程序的内容；关闭后全部移除。移动 `ariadne.exe` 后，重新运行一次即可更新注册信息。删除程序前，请先关闭此功能。

## 编译

Ariadne 处于早期开发阶段，暂未提供安装包，目前仅在 64 位 Windows 11 上测试。

1. 安装 [Rust](https://rustup.rs)。所需版本由 `rust-toolchain.toml` 指定，首次编译时自动安装。
2. 安装 [Visual Studio 2022 生成工具](https://visualstudio.microsoft.com/zh-hans/downloads/)，勾选“使用 C++ 的桌面开发”。
3. 编译：

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

编译结果位于 `target\dist\ariadne.exe`。首次编译包含五百多个依赖项，需要数分钟。开发时可省略 `--profile dist` 以缩短编译时间，生成的程序运行稍慢，位于 `target\debug`。

如需查看 EPS、PS 和旧版 AI 文件，还需编译 Ghostscript，约需三分钟。以下脚本从官方网站下载源代码，并将编译结果放置在 `ariadne.exe` 所在的文件夹：

```powershell
pwsh app/ghostscript.ps1
```

> 如果链接时出现 `LNK1104` 错误，通常是由于文件夹路径过长，请改用较短的路径，例如 `C:\src`。

参与开发前，请阅读[贡献指南](CONTRIBUTING.md)。

## 名字和图标

阿里阿德涅（Ariadne）是希腊神话中的人物，她将线团交给忒修斯，助其走出迷宫。图标同样由一根线构成：起伏处既是山峦也是声波，随后转折为一行行文字，上方是一轮太阳。

## 与 Specular 的关系

Ariadne 的解码、播放引擎和显卡解码来自 [Specular](https://github.com/amazynk/specular)，一款支持四百多种格式的查看器；界面、操作方式以及 MIDI、歌词等页面为重新开发，位于 [`app/ariadne`](app/ariadne)。感谢 Specular 的各位作者。

本仓库保留 Specular 的全部代码和提交历史，以便合并后续更新。`docs/`、`HACKING.md` 和 `CHANGELOG.md` 为 Specular 的文档，与 Ariadne 无关。Ariadne 并非 Specular 的官方项目，相关问题请[提交至本仓库](https://github.com/matsuokajuri/Ariadne/issues)，请勿向 Specular 反馈。

## 许可证

Ariadne 的自有代码（`app` 目录）和编译后的程序采用 [GPL-3.0](LICENSE) 许可证。来自 Specular 的部分仍采用 [MIT](LICENSE-MIT) 许可证。

使用的第三方作品：

| | 用途 | 许可证 |
|---|---|---|
| [Slint](https://slint.dev) | 界面 | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1 的解码器和解复用器 | RealVideo、RealAudio、DNxHD，以及 Specular 不支持的音视频格式 | LGPL-2.1 或更高版本，源代码和改动见 [`third_party/ffmpeg`](third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS、PS、旧版 AI | AGPL-3.0，[官方源代码](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081)，[本项目的改动](app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) 的地名数据 | 根据照片坐标离线查询拍摄地点 | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI 乐器音色 | [MIT](app/ariadne/sounds/MuseScore_General_License.md) |

程序包含的四百多个库及其许可证全文见 [`app/THIRD-PARTY.md`](app/THIRD-PARTY.md)。

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
