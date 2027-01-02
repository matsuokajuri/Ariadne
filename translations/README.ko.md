<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · **한국어** · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**이미지와 문서 보기, 비디오와 음악 재생을 하나의 창에서**

Rust로 작성된 Windows용 멀티미디어 플레이어 겸 뷰어로, 파일 유형마다 전용 인터페이스를 제공합니다.

[![자동 검사](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11 지원](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 라이선스](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[지원 형식](#지원-형식) · [바로 가기 키](#바로-가기-키) · [설정](#설정) · [빌드](#빌드) · [Specular와의 관계](#specular와의-관계)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne에서 비디오를 재생하는 화면: 해 질 녘의 호수와 먼 산, 영상 위에 표시된 자막, 진행률 표시줄 및 단추" width="880"></picture>

<sub>스크린샷에 나오는 영상, 자막, 트랙 및 문서는 모두 시연용으로 만든 것입니다. 설정 화면을 제외한 스크린샷은 모두 영어 인터페이스입니다.</sub>

</div>

## 파일 유형에 맞춘 인터페이스

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="슬라이드: 왼쪽에 축소판, 가운데에 해 질 녘의 호수, 아래쪽에 발표자 노트, 오른쪽 위에 “슬라이드 쇼” 단추"></picture>
<h3>슬라이드</h3>
왼쪽에는 축소판이, 아래쪽에는 발표자 노트가 표시됩니다. “슬라이드 쇼”를 클릭하면 전체 화면으로 표시되며, 스페이스바, 화살표 키 또는 프레젠테이션 리모컨으로 조작할 수 있습니다.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="문서: 왼쪽에 페이지 축소판, 오른쪽에 삽화가 있는 PDF"></picture>
<h3>PDF 및 Word</h3>
연속 스크롤, 한 페이지 또는 두 페이지 보기로 읽을 수 있으며, 왼쪽에 축소판, 목차, 메모가 표시됩니다. 문서를 다시 열면 마지막으로 읽은 위치가 복원됩니다.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="전자책: 창을 가득 채운 두 페이지 보기"></picture>
<h3>전자책</h3>
창 크기에 맞게 내용이 다시 배치되며, 너비가 충분하면 두 페이지로 표시됩니다. 글꼴 크기와 페이지 색을 조정할 수 있고, 아래쪽에 현재 장과 읽기 진행률이 표시됩니다.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="표: 위쪽에 셀 내용, 셀 4개를 선택한 상태에서 오른쪽 아래에 평균과 합계"></picture>
<h3>표</h3>
셀 이동과 워크시트 전환 방법은 Excel과 같으며, 행 번호, 열 머리글, 고정된 행은 항상 표시됩니다. 범위를 선택하면 오른쪽 아래에 평균과 합계가 표시됩니다.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="이미지: 해 질 녘의 호수, 아래쪽 필름 스트립에 같은 폴더의 사진"></picture>
<h3>이미지</h3>
마우스 휠로 확대/축소하고 끌어서 이동합니다. 아래쪽 필름 스트립에는 같은 폴더의 이미지가 표시됩니다. 이미지를 회전하여 보거나 슬라이드 쇼로 볼 수도 있습니다. 세로로 긴 스크린샷은 맨 위부터 표시되며 마우스 휠로 스크롤합니다.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="도면: 작은 집의 평면도, 오른쪽에 레이어 목록"></picture>
<h3>도면 및 지도</h3>
레이어를 개별적으로 켜거나 끄고 두 점 사이의 거리를 측정할 수 있습니다. 왼쪽 아래에는 마우스 포인터 위치의 좌표가 표시됩니다. 지도에는 축척과 위도 및 경도도 표시됩니다.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="음악 화면: 왼쪽에 앨범 표지와 재생 단추, 가운데에 동기화된 가사, 오른쪽에 트랙 목록"></picture>
<h3>음악</h3>
앨범 표지, 가사, 같은 폴더의 트랙이 함께 표시됩니다. 가사는 재생에 맞춰 스크롤되며, 가사를 클릭하면 해당 위치로 이동합니다. 연속된 트랙은 끊김 없이 재생됩니다.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI 화면: 왼쪽에 피아노 건반, 가운데에 파트별로 색이 다른 음표, 오른쪽에 파트 목록"></picture>
<h3>MIDI</h3>
음표가 피아노 롤로 표시되고 연주 중인 건반이 강조 표시됩니다. 각 파트는 서로 다른 색과 악기 이름으로 구분되며, 개별적으로 어둡게 표시할 수 있습니다.
</td>
</tr>
</table>

이 밖에도 비디오 컨트롤은 영상 위에 표시되고 마우스를 움직이지 않으면 자동으로 숨겨지며, 챕터가 있는 비디오에서는 왼쪽에서 챕터를 선택할 수 있습니다. 3D 모델은 수동 또는 자동으로 회전할 수 있습니다. CT 등의 단층 촬영 영상은 한 단면씩 살펴볼 수 있으며, 폐창, 골창 등의 프리셋으로 전환할 수 있습니다. 글꼴은 원하는 텍스트를 입력하여 미리 볼 수 있습니다.

## 기능

- **읽기 전용**: 편집, 변환, 다른 이름으로 저장 기능을 제공하지 않으며, 사용자의 폴더에 어떤 파일도 만들지 않습니다.
- **편집 프로그램에서 열기**: <kbd>Ctrl</kbd>+<kbd>E</kbd>를 누르거나 제목 표시줄의 “편집” 단추를 클릭하면 설치된 편집 프로그램에서 현재 파일이 열립니다. 편집 프로그램에서 저장하면 변경된 내용이 자동으로 표시되고 현재 보고 있는 위치가 유지됩니다. 설정에서 파일 유형별로 편집 프로그램을 지정할 수 있습니다.
- **자동 업데이트**: 다른 프로그램이 현재 파일이나 해당 폴더를 변경하면 최신 내용이 자동으로 표시됩니다. 큰 파일을 제외하고, 열려 있는 파일을 다른 프로그램에서 덮어써 저장할 수 있습니다.
- **일관된 조작 방법**: 파일 전환, 전체 화면, 확대/축소, 정보 보기에 사용하는 바로 가기 키와 단추 위치는 모든 파일 유형에서 같습니다. 가운데에 있는 도구만 파일 유형에 따라 달라집니다.
- **파일 정보**: <kbd>I</kbd>를 누르면 사진의 촬영 시간, 장소, 기기, 문서의 작성자, 비디오의 코덱 등 파일의 세부 정보를 볼 수 있습니다.
- **찾기 및 복사**: 문서, 전자책, 표에서 텍스트를 찾고 선택하고 복사할 수 있습니다. 링크를 열 수 있으며, 링크를 열기 전의 위치로 돌아갈 수도 있습니다.
- **화면 읽기 프로그램**: 인터페이스와 문서, 전자책, 표의 내용을 제목, 링크, 그림의 대체 텍스트까지 포함하여 Windows 접근성 인터페이스로 제공합니다. <kbd>F7</kbd> 키를 눌러 커서 탐색을 켜면 문서에서 화살표 키로 커서를 옮기고 텍스트를 선택할 수 있습니다.
- **메모 및 추적된 변경 내용**: PDF, Word, PowerPoint 문서의 메모가 왼쪽에 나열되며, 메모를 클릭하면 해당 위치로 이동합니다. 추적된 변경 내용이 있는 문서에서는 “최종본”과 “변경 내용 표시” 간에 전환할 수 있습니다.
- **암호로 보호된 문서**: 암호를 입력하면 암호화된 PDF 및 Office 문서를 볼 수 있습니다. 암호는 디스크에 기록되지 않습니다.
- **자막**: 내장 및 외부 SRT, ASS, 블루레이 그래픽 자막을 지원하며, 텍스트 인코딩을 자동으로 감지합니다. ASS 자막은 원래의 위치, 색, 애니메이션으로 표시됩니다.
- **가사**: 곡 옆에 있는 같은 이름의 가사 파일과 곡에 내장된 가사를 읽으며, LRC, TTML, YRC, QRC, LYS, LQE, SRT, ASS 등의 형식을 지원합니다. 파일에 단어별 시간 정보가 있으면 가사를 단어별로 표시하고, 번역, 발음, 독음도 표시할 수 있습니다. 암호화된 가사 파일은 읽을 수 없습니다.
- **텍스트 인코딩**: 텍스트 파일, 표, 웹 페이지의 인코딩을 자동으로 감지하며 수동으로 지정할 수도 있습니다. 선택한 값은 파일별로 저장됩니다.
- **오디오 트랙 및 재생 속도**: 오디오 트랙을 전환해도 영상이 끊기지 않습니다. 재생 속도는 0.5배에서 3배까지 조정할 수 있으며, 음높이는 변하지 않습니다.
- **재생 및 읽기 위치 복원**: 긴 비디오, 오디오북, 문서, 전자책의 위치와 선택한 자막 및 오디오 트랙이 저장됩니다.
- **하드웨어 디코딩**: H.264, HEVC, AV1, VP9을 그래픽 카드로 디코딩하며, 그래픽 카드에서 지원하지 않으면 자동으로 소프트웨어 디코딩으로 전환합니다.
- **HDR**: 디스플레이에서 HDR이 켜져 있으면 HDR 사진과 비디오가 실제 밝기로 표시됩니다. 꺼져 있으면 디스플레이의 색 프로필에 따라 변환됩니다.
- **RTX 비디오 슈퍼 해상도**: 비디오를 확대하여 재생할 때 NVIDIA RTX 그래픽 카드가 세부 묘사를 복원합니다. 기본값은 꺼짐이며 설정에서 켤 수 있습니다. HDR 비디오는 처리하지 않습니다.
- **시스템 통합**: 어두운 테마와 밝은 테마, Mica 배경, 뒤쪽 화면을 굴절시키는 유리 재질 컨트롤, Windows 11 최대화 단추의 스냅 레이아웃을 지원합니다.

## 지원 형식

디코딩 기능은 [Specular](https://github.com/amazynk/specular)의 디코딩 라이브러리에서 제공합니다. “테스트 완료” 열의 항목은 모두 개별적으로 검증되었습니다. “개별 테스트 미완료” 열의 항목은 지원되지만 실제 파일로 개별 검증을 아직 마치지 않았습니다.

| | 테스트 완료 | 개별 테스트 미완료 |
|---|---|---|
| **이미지** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, 이전 버전 AI, 카메라 RAW, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **비디오** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 및 G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson 등 60여 종<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 및 HD(대부분의 RMVB), TV 녹화 파일의 자막, Bink, Smacker, FLA, XFL, DVD, 블루레이, VCD 디스크 이미지, 동영상 편집 프로젝트의 타임라인 (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **오디오** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **재생 목록** | M3U, M3U8, PLS, XSPF(로컬 파일만 지원, 네트워크 주소는 건너뜀) | |
| **문서** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Office 문서** | Word, Excel, PowerPoint(Word 2.0, Excel 97, PowerPoint 95 이후의 모든 형식, XLSB 및 2003 XML 형식 포함), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | WPS Office 고유 형식, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **데이터 테이블** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **웹 페이지 및 코드** | HTML, MHTML, Jupyter, JSON, 주요 프로그래밍 언어, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, 가우시안 스플랫, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **도면 및 지도** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **글꼴** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **의학 및 과학** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Word, PowerPoint, RTF, ODT, ODP 및 웹 페이지의 레이아웃은 Windows에 포함된 Edge가 백그라운드에서 처리합니다. 이 과정에서 네트워크에 액세스하지 않으므로 웹 페이지의 외부 이미지는 표시되지 않습니다. Markdown 및 Jupyter의 수식도 Edge가 처리하며, 지원되지 않는 명령이 포함된 수식은 원문으로 표시됩니다.
- Flash 애니메이션, Mermaid 다이어그램 및 PDF 동적 양식(XFA)은 함께 제공되는 Ruffle, Mermaid, PDF.js를 백그라운드의 Edge에서 실행하여 표시하며, 이때도 네트워크에 액세스하지 않습니다. 동적 양식의 계산 스크립트는 실행되지만 파일은 변경되지 않습니다.
- 동영상 편집 프로젝트는 타임라인과 클립 목록만 표시하며 미디어는 재생하지 않습니다. 문서, 노트북, 모델 파일의 매크로와 코드는 실행되지 않습니다.
- WMV와 WMA에는 Windows에 포함된 디코더를 사용합니다. Windows N 버전에서는 먼저 Microsoft의 “미디어 기능 팩”을 설치해야 합니다.
- PDF 및 EPS에 글꼴이 포함되어 있지 않으면 시스템에 설치된 글꼴로 대체됩니다. 이름이 같은 글꼴을 우선 사용하고, 없으면 문자 종류와 글자 모양에 따라 비슷한 글꼴을 선택합니다. 세로쓰기 텍스트에도 동일하게 적용됩니다.
- PDF, EPUB, MOBI, AZW3, WebP 또는 Office 파일이 완전하지 않은 경우(예: 다운로드 중단) 포함된 내용을 표시하고 누락된 부분을 안내합니다. 남아 있는 부분만으로 표시할 수 없는 파일은 열 수 없습니다.
- 인증서로 암호화된 PDF를 열려면 해당 인증서가 Windows 인증서 저장소에 있어야 하고 PIN을 입력하지 않고도 개인 키를 사용할 수 있어야 합니다.
- EPS, PS 및 이전 버전 AI는 [Ghostscript](https://www.ghostscript.com)가 백그라운드에서 렌더링합니다. Ghostscript는 사용자의 다른 파일에 액세스할 수 없으며, [별도로 빌드해야 합니다](#빌드).
- DWG의 3D 솔리드는 와이어프레임으로 표시됩니다. Excel 수식에는 파일에 저장된 계산 결과가 표시됩니다.
- SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign, Adobe XD 파일은 포함된 미리 보기 이미지만 표시됩니다.

대부분의 RMVB에 사용되는 RealVideo 8–10 및 HD는 테스트에 사용할 수 있도록 공개된 실제 영상이 없습니다. 현재까지는 합성 데이터를 사용하여 FFmpeg과 프레임 단위로 비교하는 방식으로만 확인했으며, 결과는 완전히 일치했습니다. Dolby Vision Profile 5 역시 공개된 실제 영상이 없습니다. 재생되지 않는 파일이 있으면 [문제를 보고해 주세요](https://github.com/matsuokajuri/Ariadne/issues).

**아직 지원되지 않는 항목**:

- 저작권 보호(DRM)가 적용된 파일과 Microsoft 권한 관리로 보호된 Office 문서.
- Blackmagic의 BRAW, RED의 R3D, ECW 및 MrSID 지도: 라이선스 제한이 있습니다.
- Access의 폼, 보고서, 매크로, 모듈과 Office의 지도 차트.
- 필드 부호화된 AVS2 비디오와 AVS3 2단계 비디오.

파일 내용을 완전히 읽지 못한 경우(예: 미리 보기 이미지만 있거나, 글꼴이 없거나, 일부 도형이 표시되지 않는 경우) 파일 이름 옆에 “내용이 완전하지 않음” 표시가 나타납니다. 마우스 포인터를 표시 위에 놓으면 구체적인 이유를 볼 수 있습니다. 압축 파일은 지원할 계획이 없습니다.

## 바로 가기 키

| 바로 가기 키 | 기능 |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | 이전, 다음 파일(이미지, 비디오, 음악에서는 <kbd>PgUp</kbd> <kbd>PgDn</kbd>도 사용 가능) |
| <kbd>F</kbd> 또는 <kbd>F11</kbd> · <kbd>Esc</kbd> | 전체 화면 · 전체 화면 끝내기 |
| <kbd>F5</kbd> | 슬라이드, 문서, 이미지의 슬라이드 쇼 |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | 확대/축소 · 창에 맞춤 · 실제 크기 |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | 목차 및 축소판(이미지는 아래쪽 필름 스트립) · 레이어, 파트, 시점 · 파일 정보 |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | 찾기 · 다음 일치 항목(<kbd>Shift</kbd>를 함께 누르면 이전 항목) |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | 선택한 텍스트, 셀 또는 현재 이미지 복사 · 모두 선택 |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | 지정한 페이지로 이동(텍스트 파일에서는 지정한 줄) |
| <kbd>Alt</kbd>+<kbd>←</kbd> | 링크를 열기 전의 위치로 돌아가기 |
| 마우스 측면 버튼 | 링크를 열기 전 위치로 돌아가기(없으면 이전 파일) · 다음 파일 |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | 커서 탐색 · 바로 가기 메뉴 |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | 편집 프로그램에서 현재 파일 열기 |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | 현재 파일의 위치 열기 |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | 하나 이상의 파일 열기(파일을 창으로 끌어다 놓기도 가능) |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | 설정 |

나머지 키는 파일 안에서 이동하는 데 사용되며, 기능은 파일 유형에 따라 다릅니다.

| 바로 가기 키 | 비디오 및 음악 | 문서, 슬라이드 및 전자책 | 표 | 이미지 |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5초 뒤로, 앞으로 | 이전, 다음 페이지 | 왼쪽, 오른쪽으로 한 셀 이동 | 이전, 다음 이미지 |
| <kbd>↑</kbd> <kbd>↓</kbd> | 볼륨 | 위로, 아래로 스크롤 | 위로, 아래로 한 셀 이동 | 확대/축소 |
| <kbd>스페이스바</kbd> | 재생/일시 중지 | 아래로 한 화면 스크롤 | 아래로 한 화면 스크롤 | 애니메이션 재생/일시 중지 |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | 이전, 다음 파일 | 위로, 아래로 한 화면 스크롤 | 위로, 아래로 한 화면 스크롤 | 이전, 다음 파일 |
| <kbd>Home</kbd> <kbd>End</kbd> | 처음부터 재생, 마지막 파일 | 처음, 끝 | 행의 처음, 끝 | 첫 번째, 마지막 파일 |
| 마우스 휠 | 볼륨 | 스크롤 | 스크롤 | 확대/축소 |

- 비디오 및 음악: <kbd>M</kbd>은 음소거, <kbd>[</kbd> <kbd>]</kbd>는 재생 속도 낮추기/높이기, <kbd>V</kbd>는 자막 표시/숨기기, <kbd>Z</kbd> <kbd>X</kbd>는 자막 앞당기기/늦추기, <kbd>A</kbd>는 오디오 트랙 전환, <kbd>B</kbd>는 A-B 반복의 시작점과 끝점을 차례로 설정(세 번째로 누르면 해제), <kbd>,</kbd> <kbd>.</kbd>는 이전/다음 프레임 이동에 사용합니다.
- 슬라이드 쇼: 번호를 입력하고 <kbd>Enter</kbd> 키를 누르면 해당 슬라이드로 이동하고, <kbd>B</kbd>는 검은 화면, <kbd>W</kbd>는 흰 화면을 표시합니다.
- 미디어 키: 음악이나 동영상을 열어 두면 Ariadne가 백그라운드에 있어도 키보드의 재생/일시 중지, 이전, 다음 미디어 키를 사용할 수 있습니다. 시스템 미디어 패널과 잠금 화면에는 재생 중인 콘텐츠가 표시됩니다. 설정에서 끌 수 있습니다.
- 이미지, 동영상, PDF: <kbd>R</kbd>로 90도 회전합니다. 이미지, 도면 및 지도: <kbd>D</kbd>로 측정합니다. 이미지에서는 포인터 위치의 색도 표시됩니다. 표 및 도면: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd>으로 아래쪽 탭을 전환합니다. 표: <kbd>Shift</kbd>를 누른 채 이동하면 선택 영역이 확장됩니다.
- 세로로 긴 이미지: 마우스 휠, <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>PgUp</kbd> <kbd>PgDn</kbd>으로 스크롤합니다. <kbd>1</kbd>은 너비에 맞추고, <kbd>0</kbd>은 이미지 전체를 표시합니다.
- 3D 모델, 도면, 지도에서는 마우스 휠로 확대/축소합니다. CT 등의 단층 촬영 영상에서는 마우스 휠이나 화살표 키로 한 단면씩 이동합니다. <kbd>Ctrl</kbd>을 누른 채 마우스 휠을 돌리면 항상 확대/축소됩니다.

## 설정

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/ko-dark.webp"><img src="../.github/assets/ariadne/settings/ko-light.webp" alt="설정 화면: 왼쪽에 일반, 재생, 소리, 자막 등의 탭, 오른쪽에 자막 스타일 설정, 그 위에 현재 영상을 사용한 미리 보기" width="880"></picture>

오른쪽 위의 톱니바퀴 단추를 클릭하면 설정이 열립니다. 대부분의 변경 내용은 확인 없이 바로 적용됩니다. 왼쪽 위의 검색 상자에서 설정 항목을 찾을 수 있습니다.

| 탭 | 주요 설정 |
|---|---|
| 일반 | 인터페이스 언어, 테마, 유리 효과, 인터페이스 애니메이션, 항상 위에 표시, 다른 파일을 열 때의 동작, 파일 정렬 순서, 열어 본 파일 및 재생 위치 기록, 파일 연결, 파일 유형별 편집 프로그램 |
| 재생 | 재생이 끝난 후의 동작, 앞으로/뒤로 건너뛰는 간격, 마우스 휠과 클릭의 기능, 밝기 및 대비, 하드웨어 디코딩, 디인터레이스 |
| 소리 | 출력 장치, 10밴드 이퀄라이저, 좌우 밸런스, 음성 강화, 볼륨 평준화, 볼륨 상한(최대 200%), MIDI 사운드 뱅크 |
| 자막 | 선호하는 언어, 글꼴, 크기, 색, 윤곽선, 배경, 표시 위치 |
| 이미지 | 초기 크기, 마우스 휠의 기능, 투명 영역의 배경, 확대 시 픽셀 경계 유지, 슬라이드 쇼의 이미지당 표시 시간 |
| 문서 및 전자책 | 페이지 보기 방식 및 페이지 색, 전자책의 글꼴, 줄 간격, 여백, 코드의 구문 강조 표시 및 줄 번호 |
| 바로 가기 키 | 대부분의 바로 가기 키를 사용자 지정할 수 있으며, 충돌하는 경우 해당 키를 사용 중인 기능을 표시 |

설정, 기록 및 충돌 기록은 `%LOCALAPPDATA%\Ariadne`에 저장됩니다. 클릭 한 번으로 기본 설정을 복원할 수 있습니다.

업데이트 확인을 제외하면 Ariadne는 네트워크에 접근하지 않습니다. 업데이트는 하루에 최대 한 번 확인하며, GitHub에서 최신 버전 번호만 조회하고 파일이나 사용 정보는 보내지 않습니다. “정보” 탭에서 끌 수 있습니다.

### 언어

인터페이스는 다음 20개 언어를 지원합니다: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা, العربية.

기본적으로 Windows 표시 언어를 사용하며, 해당 언어가 지원되지 않으면 영어로 표시됩니다. 변경하려면 “일반” 탭에서 “언어”를 선택하세요. 변경 내용은 바로 적용됩니다. 선호하는 자막 언어는 기본적으로 인터페이스 언어와 같으며, 별도로 설정할 수도 있습니다.

중국어 간체를 제외한 인터페이스 텍스트와 README는 AI가 번역했으며, 아직 원어민의 검토를 거치지 않았습니다. 오류를 발견하면 [보고](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml)하거나 [번역을 직접 수정](../CONTRIBUTING.md#翻译)해 주세요(가이드는 중국어로 제공).

### 파일 연결

Ariadne를 파일을 여는 기본 프로그램으로 설정하려면 다음 단계를 따르세요.

1. “일반” 탭에서 “파일 연결 등록”을 켭니다.
2. 비디오, 이미지 등의 범주를 클릭한 다음 모두 사용 또는 모두 사용 안 함을 선택하거나, 연결할 형식을 직접 지정합니다.
3. “Windows 설정 열기…”를 클릭하고 Windows 설정에서 원하는 형식에 Ariadne를 선택합니다. 기본 프로그램은 사용자가 Windows 설정에서 직접 지정해야 합니다.

이 기능은 기본적으로 꺼져 있습니다. 켜면 현재 사용자의 레지스트리(`HKEY_CURRENT_USER`)에만 등록 정보가 추가되고 다른 프로그램의 내용은 수정되지 않습니다. 끄면 모두 제거됩니다. `ariadne.exe`를 이동한 경우 다시 한 번 실행하면 등록 정보가 업데이트됩니다. 프로그램을 삭제하기 전에 먼저 이 기능을 끄세요.

## 빌드

Ariadne는 초기 개발 단계에 있습니다. 아직 설치 프로그램을 제공하지 않으며, 현재 64비트 Windows 11에서만 테스트되었습니다.

1. [Rust](https://rustup.rs)를 설치합니다. 필요한 버전은 `rust-toolchain.toml`에 지정되어 있으며, 처음 빌드할 때 자동으로 설치됩니다.
2. [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/)를 설치하고 “C++를 사용한 데스크톱 개발”을 선택합니다.
3. 다음 명령으로 빌드합니다.

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

빌드 결과는 `target\dist\ariadne.exe`에 생성됩니다. 첫 빌드에는 500개가 넘는 종속성이 포함되므로 몇 분 정도 걸립니다. 개발 중에는 `--profile dist`를 생략하여 빌드 시간을 줄일 수 있습니다. 이 경우 프로그램은 약간 느리게 실행되며 `target\debug`에 생성됩니다.

EPS, PS 및 이전 버전 AI 파일을 보려면 Ghostscript도 빌드해야 하며, 약 3분이 걸립니다. 다음 스크립트는 공식 웹 사이트에서 소스 코드를 다운로드하고 빌드 결과를 `ariadne.exe`가 있는 폴더에 저장합니다.

```powershell
pwsh app/ghostscript.ps1
```

> 링크할 때 `LNK1104` 오류가 발생하면 대개 폴더 경로가 너무 긴 것이 원인입니다. `C:\src`와 같이 더 짧은 경로를 사용하세요.

개발에 참여하기 전에 [기여 가이드](../CONTRIBUTING.md)(중국어)를 읽어 주세요.

## 이름 및 아이콘

아리아드네(Ariadne)는 그리스 신화에 나오는 인물로, 테세우스에게 실타래를 주어 미궁에서 빠져나오도록 도왔습니다. 아이콘도 마찬가지로 하나의 실로 그려져 있습니다. 오르내리는 부분은 산줄기이자 음파이고, 이어서 방향을 꺾어 여러 줄의 글이 되며, 그 위에는 해가 떠 있습니다.

## Specular와의 관계

Ariadne의 디코딩, 재생 엔진 및 하드웨어 디코딩은 400개가 넘는 형식을 지원하는 뷰어인 [Specular](https://github.com/amazynk/specular)에서 가져왔습니다. 인터페이스와 조작 방법, 그리고 MIDI, 가사 등의 화면은 새로 개발했으며 [`app/ariadne`](../app/ariadne)에 있습니다. Specular 개발자 여러분께 감사드립니다.

이 리포지토리는 이후의 업데이트를 병합할 수 있도록 Specular의 전체 코드와 커밋 기록을 유지합니다. `docs/`, `HACKING.md`, `CHANGELOG.md`는 Specular의 문서이며 Ariadne와는 관련이 없습니다. Ariadne는 Specular의 공식 프로젝트가 아닙니다. 문제는 Specular가 아니라 [이 리포지토리에 보고](https://github.com/matsuokajuri/Ariadne/issues)해 주세요.

## 라이선스

Ariadne의 자체 코드(`app` 폴더)와 빌드된 프로그램에는 [GPL-3.0](../LICENSE) 라이선스가 적용됩니다. Specular에서 가져온 부분에는 계속해서 [MIT](../LICENSE-MIT) 라이선스가 적용됩니다.

사용된 타사 저작물:

| | 용도 | 라이선스 |
|---|---|---|
| [Slint](https://slint.dev) | 인터페이스 | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1의 디코더 및 디먹서 | RealVideo, RealAudio, DNxHD 및 Specular에서 지원하지 않는 오디오 및 비디오 형식 | LGPL-2.1 이상, 소스 코드와 변경 내용은 [`third_party/ffmpeg`](../third_party/ffmpeg) 참조 |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, 이전 버전 AI | AGPL-3.0, [공식 소스 코드](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [이 프로젝트의 변경 내용](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org)의 지명 데이터 | 사진의 좌표를 기준으로 촬영 장소를 오프라인으로 조회 | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI 악기 음색 | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

프로그램에 포함된 400개가 넘는 라이브러리와 해당 라이선스 전문은 [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md)에 나와 있습니다(중국어, 라이선스 본문은 원문).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
