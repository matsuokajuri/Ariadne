<div align="center">

**简体中文** · [English](README.en.md)

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**看图、看文档、放视频、听音乐，都在同一个窗口里**

用 Rust 写的 Windows 多媒体播放器和查看器。每种文件都有适合它的界面。

[![自动检查](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![支持 Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 许可证](https://img.shields.io/badge/license-GPL--3.0-3DA639)](LICENSE)

[能打开什么](#能打开什么) · [按键](#按键) · [设置](#设置) · [自己编译](#自己编译) · [来自 Specular](#来自-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/video-dark.webp"><img src=".github/assets/ariadne/video-light.webp" alt="Ariadne 在放视频：黄昏的湖和远山，字幕、进度条和按钮都盖在画面上" width="880"></picture>

<sub>截图里的画面、字幕、曲目和文档都是为演示做的。</sub>

</div>

## 每种文件，各有各的界面

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/slides-dark.webp"><img src=".github/assets/ariadne/slides-light.webp" alt="幻灯片：左边一列缩略图，中间是一张日落的湖，下面是讲者备注，右上角是“放映”按钮"></picture>
<h3>幻灯片</h3>
左边一列缩略图，下面是讲者备注。按“放映”就全屏一张张往下放，空格、方向键和翻页笔都能用。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/pdf-dark.webp"><img src=".github/assets/ariadne/pdf-light.webp" alt="文档：左边是每页的缩略图，右边是一份带插图的 PDF"></picture>
<h3>PDF 和 Word</h3>
从上往下接着读，左边是缩略图、目录和批注。可以一页一页翻、两页并排，再打开时接着上次的地方。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/book-dark.webp"><img src=".github/assets/ariadne/book-light.webp" alt="电子书：左右两页排满窗口"></picture>
<h3>电子书</h3>
按窗口大小重新排版，宽了就左右两页。字号和纸的颜色随手调，底下写着读到哪一章、读了多少。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/table-dark.webp"><img src=".github/assets/ariadne/table-light.webp" alt="表格：上面是格子的内容，选中了四个格子，右下角算好了平均和求和"></picture>
<h3>表格</h3>
像在 Excel 里一样走格子、换工作表，行号、列标和冻结的行一直都在。选中一片，右下角就有平均和求和。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/image-dark.webp"><img src=".github/assets/ariadne/image-light.webp" alt="图片：黄昏的湖，下面一条是同一个文件夹里的照片"></picture>
<h3>图片</h3>
滚轮缩放，按住拖动，底下一条是同一个文件夹里的图。能转方向，也能像幻灯片那样自动放映。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/drawing-dark.webp"><img src=".github/assets/ariadne/drawing-light.webp" alt="图纸：一座小屋的平面图，右边是图层"></picture>
<h3>图纸和地图</h3>
图层一层层开关，拿尺子量两点有多远，左下角跟着鼠标报坐标。地图有比例尺，坐标是经纬度。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/music-dark.webp"><img src=".github/assets/ariadne/music-light.webp" alt="音乐页：左边是封面和播放按钮，中间是跟着唱的歌词，右边是曲目"></picture>
<h3>音乐</h3>
封面、歌词和同一文件夹的曲目排在一起。歌词跟着唱到的地方走，点一句就跳到那一句。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/midi-dark.webp"><img src=".github/assets/ariadne/midi-light.webp" alt="MIDI 页：左边是钢琴键盘，中间是几种颜色的音符，右边是声部"></picture>
<h3>MIDI</h3>
音符画成卷帘，按下的琴键会亮起来。每个声部一种颜色，写着是什么乐器，不想看的可以调暗。
</td>
</tr>
</table>

还有别的：视频的按钮盖在画面上，不动鼠标就收起来，有章节的能从左边挑；三维模型能转着看，也能自己慢慢转；CT 这样的扫描一层层翻，能换肺窗、骨窗；字体可以当场写几个字试试。

## 用起来

- **只看，不改**：没有编辑、转换和另存为，不会在你的文件夹里留下任何东西。
- **按键的意思不变**：换文件、全屏、缩放、看信息，对所有类型都一样。这几个按钮的位置也固定，只有中间的工具随文件换。
- **看得到来历**：按 <kbd>I</kbd> 看这个文件的信息：照片是什么时候、在哪儿、用什么拍的，文档是谁写的，视频用的什么编码。
- **找字和复制**：文档、书和表格里能查找、选字、复制，链接能点，点错了能回到原处。
- **批注和修订**：PDF、Word、PowerPoint 里别人写的批注排在左边，点一条就到那儿。有修订的文档，“定稿”和“看修订”随时换着看。
- **带密码的文档**：PDF 和 Office 文档填对密码就能看，密码不会存下来。
- **字幕**：内嵌的和放在旁边的 SRT、ASS、蓝光图形字幕都能用，会自动辨认文字编码。ASS 照作者写的位置、颜色和动画画。
- **音轨和倍速**：有多条声音时可以随时切换，画面不停。0.5 到 3 倍速，声音不变调。
- **接着上次看**：记得长视频、有声书、文档和电子书看到哪儿，也记得选了哪条字幕和音轨。
- **显卡解码**：H.264、HEVC、AV1 和 VP9 交给显卡，显卡做不了就换成软件解码。
- **HDR**：显示器开着 HDR 时，HDR 的照片和视频按真正的亮度放；没开的，照显示器的色彩配置换算。
- **跟着系统走**：深色和浅色界面、云母背景，鼠标停在最大化按钮上会弹出 Windows 11 的分屏布局。

## 能打开什么

解码用的是 [Specular](https://github.com/amazynk/specular) 的解码库。左边一列逐个实测过；右边一列是解码库支持、但还没在 Ariadne 里逐个试过的。

| | 实测过 | 还没逐个试 |
|---|---|---|
| **图片** | JPEG、PNG、GIF、WebP、AVIF、HEIC、JPEG XL、JPEG 2000、BMP、TIFF、TGA、QOI、PPM、EXR、HDR、SVG、EPS、PS、ICO、ICNS、PCX、PSD、DDS、JPEG XR、WMF、EMF | XCF、KRA、老版本的 AI、相机 RAW |
| **视频** | H.264、HEVC、AV1、VP9、VP8、MPEG-2、MPEG-4、WMV 7–9、VC-1、DivX 3、ProRes、DNxHD、DNxHR、RealVideo 1 和 G2、Theora、VVC、H.261、H.263、Dirac、HuffYUV、UT Video、MagicYUV、FFV1、Cinepak、Sorenson 等六十多种<br>MP4、MKV、WebM、MOV、AVI、WMV、RM、TS、M2TS、MPG、VOB、MXF、FLV、OGV、3GP、NUT、GXF、WTV、IVF、SWF 里的视频 | RealVideo 8–10 和 HD（多数 RMVB）、电视录像里的字幕 |
| **音频** | MP3、FLAC、WAV、AAC、ALAC、WMA、Vorbis、Opus、APE、WavPack、TTA、AIFF、AC-3、DTS、Dolby TrueHD、DSD、AMR、RealAudio、ADX、aptX、SBC、G.72x、iLBC、SMPTE 302M、MOD、XM、S3M、IT | RealAudio Lossless |
| **MIDI** | MID、KAR、RMI | |
| **播放列表** | M3U、M3U8、PLS、XSPF（只放本机的文件，网络地址会跳过） | |
| **文档** | PDF、EPUB、MOBI、AZW3、FB2、CHM、DjVu、XPS、TXT、Markdown | |
| **办公文档** | Word、Excel、PowerPoint（97 到现在的新旧两种格式，还有 XLSB 和 2003 的 XML）、RTF、CSV、ODT、ODS、ODP | WPS 自己的格式 |
| **数据表** | SQLite、DBF、Parquet、Arrow | |
| **网页和代码** | HTML、MHTML、Jupyter、JSON、常见的编程语言 | |
| **三维** | STL、OBJ、PLY、OFF、3MF、glTF、GLB、STEP、IGES、FBX、USD、高斯泼溅 | DAE |
| **图纸和地图** | DWG、DXF、Gerber、GDSII、KiCad、draw.io、Excalidraw、GeoJSON、KML、GPX、Shapefile、GeoPackage、MBTiles | Visio |
| **字体** | TTF、OTF、TTC、WOFF、WOFF2、EOT、PFB | |
| **医学和科学** | DICOM、NIfTI、NRRD、MRC、FITS、VTK、HDF5 | |

- Word、PowerPoint、RTF、ODT、ODP 和网页借 Windows 自带的 Edge 在后台排版，全程不联网，网页里的外部图片不会显示。
- WMV、WMA 用的是 Windows 自带的解码器；Windows N 版要先装微软的“媒体功能包”。
- 文件里没有带上字体的 PDF、EPS，用电脑上装的代替：先找同名的，再按文字和样子挑相近的，竖排也一样。
- EPS、PS 和老版本的 AI 由 [Ghostscript](https://www.ghostscript.com) 在后台画，它看不到你的别的文件。它是单独的一个程序，[要另外编译](#自己编译)。
- DWG 里的三维实体画成线框；Excel 里的公式按文件里存着的结果显示。

RealVideo 8–10 和 HD（多数 RMVB 都是）没有找到能公开用的真实影片，只用合成的数据和 FFmpeg 逐帧对过，完全一样。放不了的话，请[告诉我们](https://github.com/matsuokajuri/Ariadne/issues)。

**现在还不行的**：

- Word 95、PowerPoint 95 和更早的文档，OneNote、Publisher、Project 和 Access 文件。
- 带版权保护（DRM）的文件，公司用权限管理锁住的 Office 文档，用证书加密的 PDF。
- Flash 动画只看得到第一帧（SWF 里的视频能放）；PDF 里的动态表单（XFA）只会告诉你有，看不到内容。
- 蔡司的 CZI、Blackmagic 的 BRAW、RED 的 R3D，以及 ECW、MrSID 地图：要么没有样本，要么许可证不允许。
- 编码是 EVC、AVS2、AVS3 的视频。

文件打开了但没读全时（只有预览图、缺字体、有的图形没画出来），文件名旁边会标上“没读全”，停上去就说缺了什么。压缩包不在打算支持的范围里。

## 按键

| 按键 | 作用 |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | 上一个、下一个文件；图片、视频和音乐也可以用 <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> 或 <kbd>F11</kbd> · <kbd>Esc</kbd> | 全屏 · 退出全屏 |
| <kbd>F5</kbd> | 放映幻灯片、文档和图片 |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 缩放 · 适应窗口 · 原始大小 |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | 左边的目录和缩略图（图片是底下那一条） · 图层、声部、看的角度 · 文件信息 |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | 查找 · 下一处，按住 <kbd>Shift</kbd> 是上一处 |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | 复制选中的字和格子 · 全选 |
| <kbd>Alt</kbd>+<kbd>←</kbd> | 点了链接以后，回到原来看的地方 |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 打开文件，也可以直接拖进窗口 |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | 设置 |

剩下的键管“在里面走”，走的是什么随文件变：

| 按键 | 视频和音乐 | 文档、幻灯片和书 | 表格 | 图片 |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 退、进 5 秒 | 翻页 | 左右走一格 | 换一张 |
| <kbd>↑</kbd> <kbd>↓</kbd> | 音量 | 往上、往下滚 | 上下走一格 | 缩放 |
| <kbd>空格</kbd> | 播放、暂停 | 往下看一屏 | 往下看一屏 | 动图：播放、暂停 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 换文件 | 上、下一屏 | 上、下一屏 | 换文件 |
| <kbd>Home</kbd> <kbd>End</kbd> | 从头放、最后一个文件 | 开头、末尾 | 行首、行尾 | 第一个、最后一个文件 |
| 滚轮 | 音量 | 滚动 | 滚动 | 缩放 |

- 视频和音乐还有：<kbd>M</kbd> 静音，<kbd>[</kbd> <kbd>]</kbd> 慢一档、快一档，<kbd>V</kbd> 开关字幕，<kbd>Z</kbd> <kbd>X</kbd> 让字幕早一点、晚一点，<kbd>A</kbd> 换音轨，<kbd>B</kbd> 按两下定好头尾，反复放这一段，再按一下取消，<kbd>,</kbd> <kbd>.</kbd> 退一帧、进一帧。
- 图片按 <kbd>R</kbd> 转 90 度；图纸和地图按 <kbd>M</kbd> 量尺寸；表格和图纸按 <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> 换底下的标签，表格里按住 <kbd>Shift</kbd> 走就是连着选。
- 三维、图纸和地图也是滚轮缩放；CT 这样的扫描，滚轮和方向键都是一层层走。按住 <kbd>Ctrl</kbd> 滚，一律是缩放。

## 设置

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/settings-dark.webp"><img src=".github/assets/ariadne/settings-light.webp" alt="设置页：左边是通用、播放、声音、字幕等几页，右边正在调字幕的样子，上面拿正在放的画面当样板" width="880"></picture>

点右上角的齿轮打开。大多改了马上看得到，不用按“确定”；不知道在哪一页，左上角可以直接搜。

| 哪一页 | 能改什么，举几个例子 |
|---|---|
| 通用 | 深浅色、窗口总在最前、再打开一个文件时用不用同一个窗口、文件夹里按什么排、记不记住看到哪里、要不要当默认的打开方式 |
| 播放 | 放完以后停下还是放下一个、左右键一次走多少、滚轮管音量还是进度、单击和双击做什么、亮度和对比度、去掉隔行的横纹 |
| 声音 | 从哪儿出声、十段均衡器、左右平衡、让人声更清楚、音量最大到 200%、MIDI 用的音色库 |
| 字幕 | 先看哪种语言，字体、大小、颜色、描边和底色，放在画面里还是黑边上 |
| 图片 | 打开时放多大、滚轮缩放还是换图、透明的地方垫什么、放大时看清每个像素、自动放映一张停多久 |
| 文档和书 | 连着滚、一页页翻还是两页并排，纸的颜色，书的字体、行距和页边，代码的颜色和行号 |
| 快捷键 | 上面这些键大多能换；和别的撞上了，会告诉你被谁占着 |

设置和看到哪里的记录都放在 `%LOCALAPPDATA%\Ariadne`，可以一键恢复成原来的样子。

想双击文件就用 Ariadne 打开：在「通用」里打开「让 Windows 认识 Ariadne」，挑好要哪几类，再按「去 Windows 里选…」，给想要的类型各选一次——最后这一步 Windows 只让你自己做。它平时是关着的；打开以后会在注册表里属于你自己的那一块登记，不动别的程序写的，关掉就都清掉。`ariadne.exe` 换了地方，重新打开一次就会跟上；不想用了，先关掉它再删程序。

## 自己编译

Ariadne 还在早期，暂时没有现成的安装包。目前只在 64 位的 Windows 11 上用过。

1. 安装 [Rust](https://rustup.rs)。需要的版本写在 `rust-toolchain.toml` 里，第一次编译时会自动装好。
2. 安装 [Visual Studio 2022 生成工具](https://visualstudio.microsoft.com/zh-hans/downloads/)，勾选“使用 C++ 的桌面开发”。
3. 编译：

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

程序在 `target\dist\ariadne.exe`。第一次要编译五百多个依赖，得等几分钟。改代码时去掉 `--profile dist`，编译更快，程序稍慢，在 `target\debug` 里。

要看 EPS、PS 和老版本的 AI，再编译一次 Ghostscript，大约三分钟。它会从官网下载源码，编译好放到 `ariadne.exe` 旁边：

```powershell
pwsh app/ghostscript.ps1
```

> 如果链接时报 `LNK1104`，多半是文件夹路径太长，换到 `C:\src` 这样短一点的地方就好。

想改代码的话，先看[参与开发](CONTRIBUTING.md)。

## 名字和图标

阿里阿德涅（Ariadne）是希腊神话里的人物，她给了忒修斯一个线团，让他顺着线走出迷宫。图标也是一根线：先是山，也是声波，拐个弯成了一行行文字，再加一轮太阳。

## 来自 Specular

Ariadne 的解码、播放引擎和显卡解码来自 [Specular](https://github.com/amazynk/specular)，一个支持四百多种格式的看图软件；界面、操作方式和 MIDI、歌词这些页面是重新写的，在 [`app/ariadne`](app/ariadne)。感谢 Specular 的作者们。

仓库里保留了 Specular 的全部代码和提交历史，方便以后合并它的更新。`docs/`、`HACKING.md` 和 `CHANGELOG.md` 也是它的文档，讲的不是 Ariadne。Ariadne 不是 Specular 的官方项目，遇到问题请[在这里提](https://github.com/matsuokajuri/Ariadne/issues)，不要去打扰他们。

## 许可证

Ariadne 自己写的部分（`app` 底下的）和编译好的程序是 [GPL-3.0](LICENSE)。来自 Specular 的部分仍然是 [MIT](LICENSE-MIT)。

用到的别人的作品：

| | 用来做什么 | 许可证 |
|---|---|---|
| [Slint](https://slint.dev) | 界面 | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1 的解码器和拆包器 | RealVideo、RealAudio、DNxHD，和 Specular 不认识的影音 | LGPL-2.1 或更新，源码和改动在 [`third_party/ffmpeg`](third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS、PS、老版本的 AI | AGPL-3.0，[官方源码](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081)，[我们的改动](app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) 的地名数据 | 从照片的坐标认出是哪儿，全程不联网 | CC BY 4.0 |

编进程序里的四百多个库和它们的许可证全文在 [`app/THIRD-PARTY.md`](app/THIRD-PARTY.md)。

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
