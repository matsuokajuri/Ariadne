<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · **日本語** · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**画像とドキュメントの表示、動画と音楽の再生を 1 つのウィンドウで**

Rust で開発された Windows 用のマルチメディア プレーヤー兼ビューアーです。ファイルの種類ごとに専用の画面を備えています。

[![自動チェック](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11 対応](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 ライセンス](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[対応形式](#対応形式) · [ショートカット キー](#ショートカット-キー) · [設定](#設定) · [ビルド](#ビルド) · [Specular との関係](#specular-との関係)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne で動画を再生している画面：夕暮れの湖と遠くの山々の映像に、字幕、進行状況バー、ボタンが重ねて表示されている" width="880"></picture>

<sub>スクリーンショット内の映像、字幕、曲目、ドキュメントは、いずれもデモ用に作成したものです。設定画面を除き、スクリーンショットはすべて英語のインターフェイスです。</sub>

</div>

## ファイルの種類に合わせた画面

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="スライド：左にサムネイル、中央に夕日の湖、下に発表者ノート、右上に「スライドショー」ボタン"></picture>
<h3>スライド</h3>
左側にサムネイル、下側に発表者ノートが表示されます。「スライドショー」をクリックすると全画面で表示され、スペース キー、方向キー、プレゼンテーション用リモコンで操作できます。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="ドキュメント：左にページのサムネイル、右に挿絵入りの PDF"></picture>
<h3>PDF と Word</h3>
連続スクロール、単一ページ、見開きで表示でき、左側にサムネイル、目次、コメントが表示されます。再度開いたときは、前回の閲覧位置が復元されます。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="電子書籍：ウィンドウ全体を使った見開き表示"></picture>
<h3>電子書籍</h3>
ウィンドウのサイズに合わせてレイアウトされ、幅が十分にある場合は見開きで表示されます。文字のサイズとページの色を変更でき、下部に現在の章と読書の進捗が表示されます。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="表：上部にセルの内容、4 つのセルを選択した状態で右下に平均と合計"></picture>
<h3>表</h3>
セルの移動とワークシートの切り替えは Excel と同じ操作で行えます。行番号、列番号、固定した行は常に表示されます。範囲を選択すると、右下に平均と合計が表示されます。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="画像：夕暮れの湖、下部のフィルムストリップに同じフォルダー内の写真"></picture>
<h3>画像</h3>
マウス ホイールで拡大/縮小し、ドラッグで移動します。下部のフィルムストリップには、同じフォルダー内の画像が表示されます。画像の回転表示とスライドショーにも対応しています。縦長のスクリーンショットは先頭から表示され、ホイールで上下にスクロールできます。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="図面：小さな家の間取り図、右側にレイヤーの一覧"></picture>
<h3>図面と地図</h3>
レイヤーの表示/非表示を個別に切り替えたり、2 点間の距離を測定したりできます。左下には、マウス ポインターの位置の座標が表示されます。地図では、縮尺と緯度・経度も表示されます。
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="音楽の画面：左にカバー画像と再生ボタン、中央に再生と同期した歌詞、右に曲目の一覧"></picture>
<h3>音楽</h3>
カバー画像、歌詞、同じフォルダー内の曲目が同時に表示されます。歌詞は再生に合わせてスクロールし、クリックするとその位置に移動します。連続する曲は途切れなく再生されます。
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI の画面：左にピアノの鍵盤、中央にパートごとに色分けされた音符、右にパートの一覧"></picture>
<h3>MIDI</h3>
音符がピアノ ロールで表示され、演奏中の鍵盤が強調表示されます。パートごとに異なる色と楽器名が表示され、個別に暗くすることもできます。
</td>
</tr>
</table>

このほか、動画の操作ボタンは映像の上に表示され、マウスを動かさないと自動的に非表示になります。チャプターを含む動画では、左側からチャプターを選択できます。3D モデルは、手動または自動で回転できます。CT などの断層画像は 1 枚ずつ表示でき、肺野条件や骨条件などのプリセットを切り替えられます。フォントは、任意の文字を入力してプレビューできます。

## 機能

- **読み取り専用**：編集、変換、名前を付けて保存の機能はありません。ユーザーのフォルダーにファイルが作成されることもありません。
- **編集ソフトウェアで開く**：<kbd>Ctrl</kbd>+<kbd>E</kbd> を押すか、タイトル バーの「編集」ボタンをクリックすると、現在のファイルがインストール済みの編集ソフトウェアで開きます。編集ソフトウェアで保存すると、変更後の内容が自動的に表示され、現在の閲覧位置は維持されます。編集ソフトウェアは、設定でファイルの種類ごとに指定できます。
- **自動更新**：ほかのプログラムが現在のファイルやそのフォルダーを変更すると、最新の内容が自動的に表示されます。大きなファイルを除き、開いているファイルをほかのプログラムから上書き保存できます。
- **統一された操作**：ファイルの切り替え、全画面表示、拡大/縮小、情報の表示に使用するショートカット キーとボタンの位置は、すべてのファイルの種類で共通です。中央のツールのみがファイルの種類に応じて変わります。
- **ファイル情報**：<kbd>I</kbd> を押すと、写真の撮影日時、場所、機器、ドキュメントの作成者、動画のコーデックなど、ファイルの詳細情報が表示されます。
- **検索とコピー**：ドキュメント、電子書籍、表の文字列を検索、選択、コピーできます。リンクを開き、その後で元の位置に戻ることもできます。
- **スクリーン リーダー**：画面の操作項目と、文書、電子書籍、表の内容を、見出し、リンク、画像の代替テキストも含めて Windows のアクセシビリティ インターフェイスで提供します。<kbd>F7</kbd> を押すとカーソル ブラウズがオンになり、文書内で方向キーを使ってカーソルを移動し、テキストを選択できます。
- **コメントと変更履歴**：PDF、Word、PowerPoint のドキュメントに含まれるコメントが左側に一覧表示され、クリックするとその位置に移動します。変更履歴を含むドキュメントでは、「最終版」と「変更箇所を表示」を切り替えられます。
- **パスワードで保護されたドキュメント**：パスワードを入力すると、暗号化された PDF や Office ドキュメントを表示できます。パスワードがディスクに書き込まれることはありません。
- **字幕**：埋め込みおよび外部の SRT、ASS、Blu-ray のグラフィック字幕に対応し、文字コードは自動的に判別されます。ASS 字幕は、本来の位置、色、アニメーションで表示されます。
- **歌詞**：曲と同じ名前の歌詞ファイルと、曲に埋め込まれた歌詞を読み取ります。LRC、TTML、YRC、QRC、LYS、LQE、SRT、ASS などの形式に対応しています。単語ごとの時間情報があれば歌詞を一語ずつ表示し、翻訳、発音、ふりがなも表示できます。暗号化された歌詞ファイルは読み取れません。
- **文字コード**：テキスト、表、Web ページの文字コードを自動的に判別します。手動で指定することもでき、選択内容はファイルごとに保存されます。
- **音声トラックと再生速度**：音声トラックを切り替えても、映像は途切れません。再生速度は 0.5 倍から 3 倍まで変更でき、音の高さは変わりません。
- **再生位置と閲覧位置の復元**：長い動画、オーディオブック、ドキュメント、電子書籍の位置と、選択した字幕および音声トラックが保存されます。
- **ハードウェア デコード**：H.264、HEVC、AV1、VP9 は、グラフィックス カードでデコードされます。グラフィックス カードが対応していない場合は、自動的にソフトウェア デコードに切り替わります。
- **HDR**：ディスプレイの HDR がオンの場合、HDR の写真と動画は実際の明るさで表示されます。オフの場合は、ディスプレイのカラー プロファイルに基づいて変換されます。
- **RTX ビデオ超解像**：動画を拡大して再生するときに、NVIDIA RTX グラフィックス カードで細部を復元します。既定ではオフで、設定からオンにできます。HDR 動画は処理しません。
- **システムとの統合**：ダーク テーマとライト テーマ、Mica 背景、背後を屈折させるガラス質感のコントロール、Windows 11 の最大化ボタンのスナップ レイアウトに対応しています。

## 対応形式

デコード機能は、[Specular](https://github.com/amazynk/specular) のデコード ライブラリによって提供されています。「テスト済み」列の項目は、すべて個別に検証されています。「個別には未テスト」列の項目には対応していますが、実際のファイルによる個別の検証はまだ行われていません。

| | テスト済み | 個別には未テスト |
|---|---|---|
| **画像** | JPEG、PNG、GIF、WebP、AVIF、HEIC、JPEG XL、JPEG 2000、BMP、TIFF、TGA、QOI、PPM、EXR、HDR、SVG、EPS、PS、ICO、ICNS、PCX、PSD、DDS、JPEG XR、WMF、EMF、Lottie、SVGA、ANS、XBin | XCF、KRA、旧バージョンの AI、カメラの RAW、CDR、CMX、MDP、LIVP、WPG、PAG、TGS、ABR、CSH、GRD、ACB、CUBE、ICC |
| **動画** | H.264、HEVC、AV1、VP9、VP8、MPEG-2、MPEG-4、WMV 7–9、VC-1、DivX 3、ProRes、DNxHD、DNxHR、RealVideo 1 および G2、Theora、VVC、EVC、AVS2、AVS3、H.261、H.263、Dirac、HuffYUV、UT Video、MagicYUV、FFV1、Cinepak、Sorenson など 60 種類以上<br>MP4、MKV、WebM、MOV、AVI、WMV、RM、TS、M2TS、MPG、VOB、MXF、FLV、OGV、3GP、NUT、GXF、WTV、IVF、SWF（Flash） | RealVideo 8–10 および HD（RMVB の多く）、テレビ録画の字幕、Bink、Smacker、FLA、XFL、DVD、ブルーレイ、VCD のディスク イメージ、動画編集プロジェクトのタイムライン（Premiere Pro、After Effects、Final Cut Pro、Kdenlive、Shotcut、OpenTimelineIO、CapCut） |
| **オーディオ** | MP3、FLAC、WAV、AAC、ALAC、WMA、Vorbis、Opus、APE、WavPack、TTA、AIFF、AC-3、DTS、Dolby TrueHD、DSD、AMR、RealAudio、ADX、aptX、SBC、G.72x、iLBC、SMPTE 302M、MOD、XM、S3M、IT、LMMS | RealAudio Lossless、Audacity（AUP3、AUP）、Ableton Live、FL Studio、REAPER |
| **MIDI** | MID、KAR、RMI、MusicXML、Guitar Pro、MuseScore | ABC、VSQX、UST、SVP、XMI、HMI、HMP、MUS |
| **プレイリスト** | M3U、M3U8、PLS、XSPF（ローカル ファイルのみ対応、ネットワーク アドレスはスキップ） | |
| **ドキュメント** | PDF、EPUB、MOBI、AZW3、KFX、FB2、CHM、DjVu、XPS、TXT、Markdown、Mermaid、OFD、WPD、WRI、ABW、Scribus、reMarkable、BibTeX、RIS | LaTeX、LyX、HLP、FB3、UMD、SNB、AZW4、CAJ、IDML、Scrivener、XMind、FreeMind、Supernote、Samsung Notes、Xournal++、ENEX、Fountain、LRF |
| **Office ドキュメント** | Word、Excel、PowerPoint（Word 2.0、Excel 97、PowerPoint 95 以降の新旧の形式、XLSB と 2003 の XML 形式を含む）、OneNote、Publisher、Project、RTF、CSV、ODT、ODS、ODP、PowerPoint 4.0、HWP、Works、Lotus 1-2-3、Quattro Pro、Gnumeric、MSG | WPS Office の独自形式、HWPX、UOF、SXW、SXC、SXI、EML、PST、OST、MBOX、ICS、VCF、Primavera P6（XER）、GanttProject、Pages、Numbers、Keynote |
| **データ テーブル** | SQLite、Access、DBF、Parquet、Arrow、ORC、GraphPad Prism、LibreOffice Base、ONNX、EVTX、PCAP | SPSS、Stata、SAS、R（RDS、RDATA）、Avro、Tableau、Anki、BSON、MessagePack、CBOR、PyTorch、GGUF、safetensors、GEDCOM、OriginLab OPJ、EVT |
| **Web ページとコード** | HTML、MHTML、Jupyter、JSON、一般的なプログラミング言語、WARC、asciinema、ARC | R Markdown、Quarto、Mathematica（NB）、MATLAB（MLX）、WACZ、WEBARCHIVE、MAFF、PO、XLIFF、TMX、CER、P7B、TORRENT、ttyrec |
| **3D** | STL、OBJ、PLY、OFF、3MF、glTF、GLB、STEP、IGES、FBX、USD、ガウシアン スプラッティング、DAE、3DS、3DM、X3D、Blender、FCStd、AMF、MD2、MDL、CityGML、CityJSON、LWO、LWS | IFC、VRML、Alembic、Maya（MA）、SAT、BREP、PMX、PMD、MD3、VOX、GOX、Blockbench、Minecraft（SCHEM、LITEMATIC、NBT）、Gmsh、Abaqus、Nastran、ANSYS、LS-DYNA、G-code、CTB |
| **図面と地図** | DWG、DXF、Gerber、GDSII、KiCad、draw.io、Excalidraw、GeoJSON、KML、GPX、Shapefile、GeoPackage、MBTiles、Visio（VSDX、VDX）、ODG、Altium、Eagle、DWF、ChemDraw、BPMN、Dia、DST、PES、JEF、Tiled、LDtk、GML | Visio（VSD）、EasyEDA、LTspice、DGN、GraphML、GEXF、tldraw、LightBurn、QGIS、WKT、WKB、E00、CZML、Surfer、Newick、NEXUS |
| **フォント** | TTF、OTF、TTC、WOFF、WOFF2、EOT、PFB、GLYPHS | SFD、UFO、TTX |
| **医学と科学** | DICOM、NIfTI、NRRD、MRC、FITS、VTK、HDF5、CZI、OMNIC、MiniSEED、WFDB、EDF、BrainVision、PDB、mmCIF、MMTF、FASTA、FASTQ、BAM、AB1、MF4 | JCAMP-DX、OPUS、XRDML、BRML、SAC、CML、VCF、SPICE RAW、Touchstone、OIF、OIB、ZVI、ABF、WDF |

- Word、PowerPoint、RTF、ODT、ODP、Web ページは、Windows に付属の Edge によってバックグラウンドでレイアウトされます。レイアウト時にネットワークへのアクセスは行われないため、Web ページ内の外部画像は表示されません。Markdown と Jupyter の数式も Edge でレイアウトされ、未対応のコマンドを含む数式は原文のまま表示されます。
- Flash アニメーション、Mermaid 図、PDF の動的フォーム（XFA）は、同梱の Ruffle、Mermaid、PDF.js をバックグラウンドの Edge で実行して表示します。この場合もネットワークへのアクセスは行われません。動的フォーム内の計算スクリプトは実行されますが、ファイルが変更されることはありません。
- 動画編集プロジェクトはタイムラインとクリップの一覧のみが表示され、素材は再生されません。ドキュメント、ノートブック、モデル ファイルに含まれるマクロやコードは実行されません。
- WMV と WMA には、Windows に付属のデコーダーが使用されます。Windows N エディションでは、事前に Microsoft の「Media Feature Pack」をインストールする必要があります。
- PDF や EPS にフォントが埋め込まれていない場合は、システムにインストールされているフォントで代替されます。同じ名前のフォントが優先され、ない場合は文字の種類と字形に基づいて類似のフォントが選択されます。縦書きの文字にも同様に適用されます。
- PDF、EPUB、MOBI、AZW3、WebP、Office のファイルが不完全な場合（ダウンロードの中断など）は、含まれている内容を表示し、不足している部分を示します。残っている部分だけでは表示できないファイルは開けません。
- 証明書で暗号化された PDF を開くには、対応する証明書が Windows の証明書ストアにあり、その秘密キーを PIN の入力なしで使用できる必要があります。
- EPS、PS、旧バージョンの AI は、[Ghostscript](https://www.ghostscript.com) によってバックグラウンドでレンダリングされます。Ghostscript がユーザーのほかのファイルにアクセスすることはできません。使用するには、[別途ビルドする必要があります](#ビルド)。
- DWG 内の 3D ソリッドは、ワイヤーフレームで表示されます。Excel の数式には、ファイルに保存されている計算結果が表示されます。
- SolidWorks、Inventor、CATIA、Revit、3ds Max、InDesign、Adobe XD のファイルは、埋め込まれたプレビュー画像のみが表示されます。

RealVideo 8–10 および HD（RMVB の多くで使用されている形式）については、テストに使用できる実際の映像が公開されていません。現時点では合成データを用いた FFmpeg とのフレーム単位の比較のみを行っており、結果は完全に一致しています。Dolby Vision Profile 5 についても、公開されている実際の映像がありません。再生できないファイルがある場合は、[問題を報告](https://github.com/matsuokajuri/Ariadne/issues)してください。

**現在対応していないもの**：

- 著作権保護（DRM）が適用されたファイルと、Microsoft の権限管理で保護された Office ドキュメント。
- Blackmagic の BRAW、RED の R3D、ECW と MrSID の地図：ライセンスによる制限があります。
- Access のフォーム、レポート、マクロ、モジュールと、Office のマップ グラフ。
- フィールド符号化された AVS2 の動画と、AVS3 フェーズ 2 の動画。

ファイルの内容を完全に読み取れなかった場合（プレビュー画像しかない、フォントが不足している、一部の図形が表示されていないなど）は、ファイル名の横に「内容が不完全です」というマークが表示されます。マウス ポインターを合わせると、具体的な理由が表示されます。圧縮ファイルへの対応は予定していません。

## ショートカット キー

| ショートカット キー | 機能 |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | 前のファイル、次のファイル（画像、動画、音楽では <kbd>PgUp</kbd> <kbd>PgDn</kbd> も使用可能） |
| <kbd>F</kbd> または <kbd>F11</kbd> · <kbd>Esc</kbd> | 全画面表示 · 全画面表示を終了 |
| <kbd>F5</kbd> | スライド、ドキュメント、画像のスライドショー |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 拡大/縮小 · ウィンドウに合わせる · 実際のサイズ |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | 目次とサムネイル（画像では下部のフィルムストリップ） · レイヤー、パート、視点 · ファイル情報 |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | 検索 · 次の一致項目（<kbd>Shift</kbd> を同時に押すと前の一致項目） |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | 選択した文字列、セル、または表示中の画像をコピー · すべて選択 |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | 指定したページへ移動（テキストファイルでは指定した行） |
| <kbd>Alt</kbd>+<kbd>←</kbd> | リンクを開く前の位置に戻る |
| マウスのサイドボタン | リンクを開く前の位置に戻る（ない場合は前のファイル） · 次のファイル |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | カーソル ブラウズ · ショートカット メニュー |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | 現在のファイルを編集ソフトウェアで開く |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | 現在のファイルの場所を開く |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 1 つまたは複数のファイルを開く（ウィンドウへのドラッグ アンド ドロップも可能） |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | 設定 |

その他のキーは、ファイル内の移動に使用します。機能はファイルの種類によって異なります。

| ショートカット キー | 動画と音楽 | ドキュメント、スライド、電子書籍 | 表 | 画像 |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 秒戻る、進む | 前のページ、次のページ | 左、右に 1 セル移動 | 前の画像、次の画像 |
| <kbd>↑</kbd> <kbd>↓</kbd> | 音量 | 上、下にスクロール | 上、下に 1 セル移動 | 拡大/縮小 |
| <kbd>スペース</kbd> | 再生/一時停止 | 下に 1 画面スクロール | 下に 1 画面スクロール | アニメーションの再生/一時停止 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 前のファイル、次のファイル | 上、下に 1 画面スクロール | 上、下に 1 画面スクロール | 前のファイル、次のファイル |
| <kbd>Home</kbd> <kbd>End</kbd> | 最初から再生、最後のファイル | 先頭、末尾 | 行の先頭、末尾 | 最初のファイル、最後のファイル |
| マウス ホイール | 音量 | スクロール | スクロール | 拡大/縮小 |

- 動画と音楽：<kbd>M</kbd> でミュート、<kbd>[</kbd> <kbd>]</kbd> で再生の減速/加速、<kbd>V</kbd> で字幕の表示/非表示、<kbd>Z</kbd> <kbd>X</kbd> で字幕の表示タイミングの調整（早める/遅らせる）、<kbd>A</kbd> で音声トラックの切り替え、<kbd>B</kbd> で A-B リピートの始点、終点の順の設定（3 回目で解除）、<kbd>,</kbd> <kbd>.</kbd> で前/次のフレームへの移動を行います。
- スライドショー：数字を入力して <kbd>Enter</kbd> を押すとそのスライドに移動し、<kbd>B</kbd> で黒い画面、<kbd>W</kbd> で白い画面を表示します。
- メディア キー：音楽または動画を開いている間は、Ariadne がバックグラウンドにある場合でも、キーボードの再生/一時停止、前へ、次へのメディア キーを使用できます。システムのメディア パネルとロック画面には再生中のコンテンツが表示されます。設定で無効にできます。
- 画像、動画、PDF：<kbd>R</kbd> で 90 度回転します。画像、図面、地図：<kbd>D</kbd> で測定します。画像ではポインターの位置の色も表示されます。表と図面：<kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> で下部のタブを切り替えます。表：<kbd>Shift</kbd> を押しながら移動すると、選択範囲を拡張できます。
- 縦長の画像：ホイール、<kbd>↑</kbd> <kbd>↓</kbd>、<kbd>PgUp</kbd> <kbd>PgDn</kbd> でスクロールします。<kbd>1</kbd> で幅に合わせ、<kbd>0</kbd> で画像全体を表示します。
- 3D モデル、図面、地図では、マウス ホイールで拡大/縮小します。CT などの断層画像では、マウス ホイールまたは方向キーで 1 枚ずつ切り替えます。<kbd>Ctrl</kbd> を押しながらマウス ホイールを回すと、常に拡大/縮小になります。

## 設定

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/ja-dark.webp"><img src="../.github/assets/ariadne/settings/ja-light.webp" alt="設定画面：左側に全般、再生、サウンド、字幕などのタブ、右側に字幕スタイルの設定、その上に現在の映像を使用したプレビュー" width="880"></picture>

右上の歯車ボタンをクリックすると、設定が開きます。ほとんどの変更は、確認なしですぐに適用されます。設定項目は、左上の検索ボックスで検索できます。

| タブ | 主な設定 |
|---|---|
| 全般 | インターフェイスの言語、テーマ、ガラス効果、インターフェイスのアニメーション、常に手前に表示、別のファイルを開くときの動作、ファイルの並べ替え順序、閲覧履歴と再生位置の記録、ファイルの関連付け、ファイルの種類ごとの編集ソフトウェア |
| 再生 | 再生終了時の動作、早送りと巻き戻しの間隔、マウス ホイールとクリックの機能、明るさとコントラスト、ハードウェア デコード、インターレース解除 |
| サウンド | 出力デバイス、10 バンド イコライザー、左右のバランス、会話の強調、音量の均一化、最大音量（200% まで）、MIDI サウンド バンク |
| 字幕 | 優先する言語、フォント、サイズ、色、縁取り、背景、表示位置 |
| 画像 | 初期サイズ、マウス ホイールの機能、透明部分の背景、拡大時のピクセルの輪郭の保持、スライドショーでの 1 枚あたりの表示時間 |
| ドキュメントと電子書籍 | ページの表示方法と色、電子書籍のフォント、行間、余白、コードの構文の強調表示と行番号 |
| ショートカット キー | ほとんどのショートカット キーを変更可能（競合する場合は、そのキーを使用している機能を表示） |

設定、履歴、クラッシュ記録は `%LOCALAPPDATA%\Ariadne` に保存されます。既定の設定には、ワンクリックで戻すことができます。

更新の確認を除き、Ariadne はネットワークにアクセスしません。更新の確認は 1 日 1 回までで、GitHub に最新のバージョン番号を問い合わせるだけであり、ファイルや使用状況は送信しません。「バージョン情報」タブでオフにできます。

### 言語

インターフェイスは 20 の言語に対応しています：简体中文、繁體中文、English、日本語、한국어、Deutsch、Español、Français、Italiano、Português (Brasil)、Polski、Русский、Українська、Türkçe、Tiếng Việt、Bahasa Indonesia、ไทย、हिन्दी、বাংলা、العربية。

既定では Windows の表示言語が使用され、その言語に対応していない場合は英語で表示されます。変更するには、「全般」タブの「言語」で選択します。変更はすぐに適用されます。優先する字幕言語は、既定ではインターフェイスの言語と同じですが、個別に設定することもできます。

簡体字中国語以外のインターフェイスの文言と README は AI によって翻訳されたもので、ネイティブ スピーカーによる確認はまだ行われていません。誤りを見つけた場合は、[報告](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml)するか、[訳文を直接修正](../CONTRIBUTING.md#翻译)してください（ガイドは中国語）。

### ファイルの関連付け

Ariadne をファイルを開く既定のプログラムに設定する手順は、次のとおりです。

1. 「全般」タブで「ファイルの関連付けを登録」をオンにします。
2. 動画や画像などのカテゴリをクリックし、すべての形式を有効または無効にするか、関連付ける形式を個別に選択します。
3. 「Windows の設定を開く…」をクリックし、Windows の設定で目的の形式に対して Ariadne を選択します。既定のプログラムは、ユーザーが Windows の設定で指定する必要があります。

この機能は、既定ではオフになっています。オンにすると、現在のユーザーのレジストリ（`HKEY_CURRENT_USER`）にのみ登録情報が追加され、ほかのプログラムの内容は変更されません。オフにすると、すべて削除されます。`ariadne.exe` を移動した場合は、もう一度実行すると登録情報が更新されます。プログラムを削除する前に、この機能をオフにしてください。

## ビルド

Ariadne は開発の初期段階にあります。インストーラーはまだ提供されておらず、現時点では 64 ビット版の Windows 11 でのみテストされています。

1. [Rust](https://rustup.rs) をインストールします。必要なバージョンは `rust-toolchain.toml` で指定されており、初回のビルド時に自動的にインストールされます。
2. [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) をインストールし、「C++ によるデスクトップ開発」を選択します。
3. 次のコマンドでビルドします。

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

ビルド結果は `target\dist\ariadne.exe` に出力されます。初回のビルドには 500 を超える依存関係が含まれるため、数分かかります。開発時は、`--profile dist` を省略してビルド時間を短縮できます。その場合、プログラムの動作はやや遅くなり、`target\debug` に出力されます。

EPS、PS、旧バージョンの AI ファイルを表示するには、Ghostscript もビルドする必要があります。所要時間は約 3 分です。次のスクリプトは、公式サイトからソース コードをダウンロードし、ビルド結果を `ariadne.exe` のあるフォルダーに配置します。

```powershell
pwsh app/ghostscript.ps1
```

> リンク時に `LNK1104` エラーが発生する場合、通常はフォルダーのパスが長すぎることが原因です。`C:\src` などの短いパスを使用してください。

開発に参加する前に、[コントリビューション ガイド](../CONTRIBUTING.md)（中国語）をお読みください。

## 名前とアイコン

アリアドネ（Ariadne）はギリシャ神話の登場人物で、テセウスに糸玉を渡し、迷宮から脱出するのを助けました。アイコンも同じように 1 本の糸で描かれています。起伏は山並みであると同時に音の波形でもあり、続いて折れ曲がって文字の行になり、その上に太陽が昇っています。

## Specular との関係

Ariadne のデコード機能、再生エンジン、ハードウェア デコードは、400 以上の形式に対応するビューアー [Specular](https://github.com/amazynk/specular) から取り入れたものです。インターフェイス、操作方法、MIDI や歌詞などの画面は新たに開発したもので、[`app/ariadne`](../app/ariadne) にあります。Specular の作者の皆様に感謝いたします。

このリポジトリでは、今後の更新をマージできるように、Specular のすべてのコードとコミット履歴を保持しています。`docs/`、`HACKING.md`、`CHANGELOG.md` は Specular のドキュメントであり、Ariadne に関するものではありません。Ariadne は Specular の公式プロジェクトではありません。問題は Specular ではなく、[このリポジトリに報告](https://github.com/matsuokajuri/Ariadne/issues)してください。

## ライセンス

Ariadne 独自のコード（`app` フォルダー）とビルドされたプログラムには、[GPL-3.0](../LICENSE) ライセンスが適用されます。Specular に由来する部分には、引き続き [MIT](../LICENSE-MIT) ライセンスが適用されます。

使用している第三者の著作物：

| | 用途 | ライセンス |
|---|---|---|
| [Slint](https://slint.dev) | インターフェイス | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1 のデコーダーとデマルチプレクサー | RealVideo、RealAudio、DNxHD、および Specular が対応していないオーディオ形式と動画形式 | LGPL-2.1 以降、ソース コードと変更点は [`third_party/ffmpeg`](../third_party/ffmpeg) を参照 |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS、PS、旧バージョンの AI | AGPL-3.0、[公式のソース コード](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081)、[このプロジェクトでの変更点](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) の地名データ | 写真の座標に基づく撮影場所のオフライン検索 | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI の楽器音色 | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

プログラムに含まれる 400 以上のライブラリとそのライセンスの全文は、[`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) に記載されています（中国語、ライセンス条文は原文）。

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
