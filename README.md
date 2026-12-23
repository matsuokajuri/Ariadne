<div align="center">

**简体中文** · [English](README.en.md)

<img src="app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**看图、看文档、放视频、听音乐，都在同一个窗口里**

用 Rust 写的 Windows 多媒体播放器和查看器。不管打开的是什么，都用同一套按键。

[![自动检查](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![支持 Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![MIT 许可证](https://img.shields.io/badge/license-MIT-3DA639)](LICENSE)

[能打开什么](#能打开什么) · [按键](#按键) · [自己编译](#自己编译) · [来自 Specular](#来自-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/video-dark.webp"><img src=".github/assets/ariadne/video-light.webp" alt="深浅两色的 Ariadne 窗口在放视频：黄昏的湖和远山，下面是字幕、进度条和控制按钮" width="880"></picture>

<sub>截图里的画面、字幕、曲目和文档都是为演示做的。</sub>

</div>

## 一个窗口

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/music-dark.webp"><img src=".github/assets/ariadne/music-light.webp" alt="音乐页：左边是封面，中间是跟着唱的歌词，右边是曲目"></picture>
<h3>音乐</h3>
封面、歌词和同一文件夹的曲目排在一起。歌词跟着唱到的地方走，点一句就跳到那一句。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/midi-dark.webp"><img src=".github/assets/ariadne/midi-light.webp" alt="MIDI 页：左边是钢琴键盘，右边是三种颜色的音符"></picture>
<h3>MIDI</h3>
音符画成卷帘，按下的琴键会亮起来，每个通道一种颜色。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/image-dark.webp"><img src=".github/assets/ariadne/image-light.webp" alt="图片页：月夜的湖"></picture>
<h3>图片</h3>
滚轮缩放，按住拖动，左右键换下一张。SVG 放多大都清楚，动图会自己动。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset=".github/assets/ariadne/pdf-dark.webp"><img src=".github/assets/ariadne/pdf-light.webp" alt="文档页：一份带插图的 PDF"></picture>
<h3>文档</h3>
PDF 用左右键翻页，用滚轮往下看。
</td>
</tr>
</table>

## 用起来

- **按键的意思不变**：换文件、全屏、缩放、静音，对所有类型都一样。控件的位置也固定，不会随内容换地方。
- **字幕**：内嵌的和放在旁边的 SRT、ASS、蓝光图形字幕都能用，会自动辨认文字编码。
- **音轨和倍速**：有多条声音时可以随时切换，画面不停。0.5 到 3 倍速，声音不变调。
- **接着上次看**：记得长视频和有声书放到哪儿、选了哪条字幕和音轨。
- **显卡解码**：H.264 和 HEVC 交给显卡，显卡做不了就换成软件解码。
- **跟着系统走**：深色和浅色界面、云母背景，鼠标停在最大化按钮上会弹出 Windows 11 的分屏布局。

## 能打开什么

解码用的是 [Specular](https://github.com/amazynk/specular) 的解码库。左边一列逐个实测过；右边一列是解码库支持、但还没在 Ariadne 里逐个试过的。

| | 实测过 | 还没逐个试 |
|---|---|---|
| **图片** | JPEG、PNG、GIF、WebP、AVIF、JPEG XL、JPEG 2000、BMP、TIFF、TGA、QOI、PPM、EXR、HDR、SVG | HEIC、PSD、XCF、KRA、DDS、相机 RAW |
| **视频** | H.264、HEVC、AV1、VP9、VP8、MPEG-2、MPEG-4、ProRes、Theora<br>MP4、MKV、WebM、MOV、AVI、TS、M2TS、MPG、FLV、OGV、3GP | MXF、VOB |
| **音频** | MP3、FLAC、WAV、AAC、ALAC、Vorbis、Opus、WavPack、TTA、AIFF、AC-3、DTS | APE、DSD、AMR、MOD、XM |
| **MIDI** | MID | KAR、RMI |
| **文档** | PDF | EPUB、MOBI、AZW3、FB2、DjVu、XPS |

**现在还不行的**：WMV 7/8、DivX 3 和 RealVideo 放不了；WMA 和 Dolby TrueHD 没有声音；带版权保护（DRM）的文件打不开。

## 按键

| 按键 | 作用 |
|---|---|
| <kbd>空格</kbd> | 播放、暂停 |
| <kbd>←</kbd> <kbd>→</kbd> | 视频和音乐：退、进 5 秒；文档：翻页；图片：换一张 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 上一个、下一个文件 |
| <kbd>↑</kbd> <kbd>↓</kbd> · <kbd>M</kbd> | 音量 · 静音 |
| <kbd>[</kbd> <kbd>]</kbd> | 慢一档、快一档 |
| <kbd>V</kbd> · <kbd>A</kbd> | 开关字幕 · 换音轨 |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 缩放 · 适应窗口 · 原始大小 |
| <kbd>F</kbd> 或 <kbd>F11</kbd> · <kbd>Esc</kbd> | 全屏 · 退出全屏 |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 打开文件，也可以直接拖进窗口 |

滚轮在图片上是缩放，在文档上是滚动，在视频和音乐上是调音量；按住 <kbd>Ctrl</kbd> 一律是缩放。

## 自己编译

Ariadne 还在早期，暂时没有现成的安装包。目前只在 64 位的 Windows 11 上用过。

1. 安装 [Rust](https://rustup.rs)。需要的版本写在 `rust-toolchain.toml` 里，第一次编译时会自动装好。
2. 安装 [Visual Studio 2022 生成工具](https://visualstudio.microsoft.com/zh-hans/downloads/)，勾选“使用 C++ 的桌面开发”。
3. 编译：

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build -p ariadne
```

程序在 `target\debug\ariadne.exe`。这个配置已经开了优化，平时用足够；第一次要编译五百多个依赖，得等几分钟。

> 如果链接时报 `LNK1104`，多半是文件夹路径太长，换到 `C:\src` 这样短一点的地方就好。

想改代码的话，先看[参与开发](CONTRIBUTING.md)。

## 名字和图标

阿里阿德涅（Ariadne）是希腊神话里的人物，她给了忒修斯一个线团，让他顺着线走出迷宫。图标也是一根线：先是山，也是声波，拐个弯成了一行行文字，再加一轮太阳。

## 来自 Specular

Ariadne 的解码、播放引擎和显卡解码来自 [Specular](https://github.com/amazynk/specular)，一个支持四百多种格式的看图软件；界面、操作方式和 MIDI、歌词这些页面是重新写的，在 [`app/ariadne`](app/ariadne)。感谢 Specular 的作者们。

仓库里保留了 Specular 的全部代码和提交历史，方便以后合并它的更新。`docs/`、`HACKING.md` 和 `CHANGELOG.md` 也是它的文档，讲的不是 Ariadne。Ariadne 不是 Specular 的官方项目，遇到问题请[在这里提](https://github.com/matsuokajuri/Ariadne/issues)，不要去打扰他们。

## 许可证

[MIT](LICENSE)。界面用 [Slint](https://slint.dev) 做成，依照它的免版税许可使用。

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
