<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · **Tiếng Việt** · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Xem ảnh và tài liệu, phát video và nhạc trong cùng một cửa sổ**

Trình phát đa phương tiện và trình xem tệp dành cho Windows, được viết bằng Rust, với giao diện riêng cho từng loại tệp.

[![Kiểm tra tự động](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Hỗ trợ Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Giấy phép GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Định dạng được hỗ trợ](#định-dạng-được-hỗ-trợ) · [Phím tắt](#phím-tắt) · [Cài đặt](#cài-đặt) · [Biên dịch](#biên-dịch) · [Mối quan hệ với Specular](#mối-quan-hệ-với-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne đang phát video: mặt hồ và dãy núi phía xa lúc hoàng hôn, với phụ đề, thanh tiến trình và các nút hiển thị trên hình ảnh" width="880"></picture>

<sub>Hình ảnh, phụ đề, bản nhạc và tài liệu trong ảnh chụp màn hình đều được tạo ra để minh họa. Ngoại trừ phần cài đặt, các ảnh chụp màn hình đều hiển thị giao diện tiếng Anh.</sub>

</div>

## Giao diện riêng cho từng loại tệp

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Trang chiếu: hình thu nhỏ ở bên trái, cảnh hồ lúc mặt trời lặn ở giữa, ghi chú của diễn giả ở bên dưới và nút “Trình chiếu” ở góc trên bên phải"></picture>
<h3>Trang chiếu</h3>
Hình thu nhỏ hiển thị ở bên trái, ghi chú của diễn giả hiển thị ở bên dưới. Bấm vào “Trình chiếu” để trình chiếu toàn màn hình và điều khiển bằng phím cách, các phím mũi tên hoặc bút trình chiếu.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Tài liệu: hình thu nhỏ của các trang ở bên trái, tệp PDF có hình minh họa ở bên phải"></picture>
<h3>PDF và Word</h3>
Có thể đọc theo kiểu cuộn liên tục, từng trang hoặc hai trang cạnh nhau; hình thu nhỏ, mục lục và chú thích nằm ở bên trái. Khi được mở lại, tài liệu trở về vị trí đọc gần nhất.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="Sách điện tử: chế độ xem hai trang lấp đầy cửa sổ"></picture>
<h3>Sách điện tử</h3>
Nội dung được dàn trang theo kích thước cửa sổ và hiển thị thành hai trang khi cửa sổ đủ rộng. Có thể điều chỉnh cỡ chữ và màu trang; chương hiện tại và tiến độ đọc hiển thị ở phía dưới.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Bảng: nội dung ô ở phía trên, bốn ô đang được chọn, giá trị trung bình và tổng của các ô này ở góc dưới bên phải"></picture>
<h3>Bảng</h3>
Cách di chuyển giữa các ô và chuyển trang tính giống như trong Excel; số hàng, chữ cái cột và các hàng cố định luôn hiển thị. Khi chọn một vùng, giá trị trung bình và tổng hiển thị ở góc dưới bên phải.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Ảnh: mặt hồ lúc hoàng hôn, dải phim bên dưới hiển thị các ảnh trong cùng thư mục"></picture>
<h3>Ảnh</h3>
Thu phóng bằng con lăn chuột và kéo để di chuyển. Dải phim ở phía dưới hiển thị các ảnh trong cùng thư mục. Có thể xoay ảnh khi xem và tự động trình chiếu ảnh. Ảnh chụp màn hình dài được hiển thị từ đầu và cuộn bằng con lăn chuột.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Bản vẽ: mặt bằng của một ngôi nhà nhỏ, danh sách lớp ở bên phải"></picture>
<h3>Bản vẽ và bản đồ</h3>
Có thể bật hoặc tắt từng lớp và đo khoảng cách giữa hai điểm; tọa độ của con trỏ chuột hiển thị ở góc dưới bên trái. Bản đồ có thước tỷ lệ và hiển thị kinh độ, vĩ độ.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Giao diện nhạc: ảnh bìa và các nút phát ở bên trái, lời bài hát đồng bộ ở giữa, danh sách bản nhạc ở bên phải"></picture>
<h3>Nhạc</h3>
Ảnh bìa, lời bài hát và các bản nhạc trong cùng thư mục được hiển thị đồng thời. Lời bài hát cuộn theo tiến trình phát; bấm vào một dòng để chuyển đến vị trí tương ứng. Các bản nhạc liên tiếp được phát liền mạch.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="Giao diện MIDI: bàn phím đàn piano ở bên trái, các nốt nhạc được tô màu theo bè ở giữa, danh sách bè ở bên phải"></picture>
<h3>MIDI</h3>
Các nốt nhạc được hiển thị dưới dạng piano roll và những phím đàn đang được chơi sẽ sáng lên. Mỗi bè có màu riêng kèm tên nhạc cụ và có thể được làm mờ riêng.
</td>
</tr>
</table>

Ngoài ra, các nút điều khiển video hiển thị trên hình ảnh và tự động ẩn khi chuột đứng yên, còn các chương của video (nếu có) được liệt kê ở bên trái; mô hình 3D có thể được xoay thủ công hoặc tự động; ảnh chụp CT và các loại ảnh chụp cắt lớp khác có thể được xem theo từng lát cắt, với các thiết lập sẵn như cửa sổ phổi và cửa sổ xương; phông chữ có thể được xem trước bằng văn bản do bạn nhập.

## Tính năng

- **Chỉ đọc**: không có chức năng chỉnh sửa, chuyển đổi hoặc lưu thành tệp khác, và không có tệp nào được tạo trong các thư mục của bạn.
- **Mở bằng phần mềm chỉnh sửa**: nhấn <kbd>Ctrl</kbd>+<kbd>E</kbd> hoặc bấm vào nút chỉnh sửa trên thanh tiêu đề để mở tệp hiện tại bằng phần mềm chỉnh sửa đã cài đặt. Sau khi bạn lưu tệp trong phần mềm đó, nội dung mới tự động hiển thị và vị trí đang xem được giữ nguyên. Có thể chỉ định phần mềm chỉnh sửa cho từng loại tệp trong phần cài đặt.
- **Tự động cập nhật**: khi một chương trình khác thay đổi tệp hiện tại hoặc thư mục chứa tệp, nội dung mới nhất sẽ tự động hiển thị. Trừ các tệp lớn, những chương trình khác có thể lưu đè lên tệp đang mở.
- **Thao tác nhất quán**: phím tắt và vị trí của các nút dùng để chuyển tệp, xem toàn màn hình, thu phóng và xem thông tin đều giống nhau ở mọi loại tệp. Chỉ các công cụ ở giữa thay đổi theo loại tệp.
- **Thông tin tệp**: nhấn <kbd>I</kbd> để xem thông tin chi tiết của tệp, chẳng hạn như thời gian, địa điểm và thiết bị chụp ảnh, tác giả của tài liệu hoặc định dạng mã hóa của video.
- **Tìm và sao chép**: tìm, chọn và sao chép văn bản trong tài liệu, sách điện tử và bảng. Có thể mở liên kết rồi quay lại vị trí trước đó.
- **Trình đọc màn hình**: giao diện và nội dung của tài liệu, sách điện tử và bảng được cung cấp qua giao diện trợ năng của Windows, bao gồm tiêu đề, liên kết và văn bản thay thế của hình ảnh. Nhấn <kbd>F7</kbd> để bật duyệt bằng con trỏ, sau đó dùng các phím mũi tên để di chuyển con trỏ và chọn văn bản trong tài liệu.
- **Chú thích và thay đổi được theo dõi**: chú thích trong tài liệu PDF, Word và PowerPoint được liệt kê ở bên trái; bấm vào một chú thích để chuyển đến vị trí tương ứng. Tài liệu có thay đổi được theo dõi có thể được chuyển đổi giữa “Bản cuối cùng” và “Hiện thay đổi”.
- **Tài liệu được bảo vệ bằng mật khẩu**: nhập mật khẩu để xem tài liệu PDF và Office đã mã hóa. Mật khẩu không được ghi vào ổ đĩa.
- **Phụ đề**: hỗ trợ phụ đề SRT, ASS và phụ đề đồ họa Blu-ray, cả loại nhúng trong video lẫn tệp rời; bảng mã văn bản được nhận dạng tự động. Phụ đề ASS giữ nguyên vị trí, màu sắc và hiệu ứng động ban đầu.
- **Lời bài hát**: đọc tệp lời cùng tên nằm cạnh bài hát và lời nhúng trong bài hát, hỗ trợ các định dạng như LRC, TTML, YRC, QRC, LYS, LQE, SRT và ASS. Nếu tệp có thời gian của từng từ, lời được hiển thị theo từng từ; cũng có thể hiển thị bản dịch, cách phát âm và chú âm. Không thể đọc các tệp lời đã được mã hóa.
- **Mã hóa văn bản**: mã hóa của tệp văn bản, bảng và trang web được nhận dạng tự động và cũng có thể đặt thủ công. Lựa chọn được ghi nhớ cho từng tệp.
- **Rãnh âm thanh và tốc độ phát**: hình ảnh không bị gián đoạn khi chuyển rãnh âm thanh. Tốc độ phát có thể được điều chỉnh từ 0,5 đến 3 lần mà cao độ âm thanh không thay đổi.
- **Tiếp tục từ vị trí trước**: vị trí trong video dài, sách nói, tài liệu và sách điện tử được ghi nhớ, cùng với phụ đề và rãnh âm thanh đã chọn.
- **Giải mã bằng phần cứng**: H.264, HEVC, AV1 và VP9 được giải mã bằng card đồ họa; nếu card đồ họa không hỗ trợ, chương trình tự động chuyển sang giải mã bằng phần mềm.
- **HDR**: khi HDR được bật cho màn hình, ảnh và video HDR hiển thị với độ sáng thực; nếu không, ảnh và video được chuyển đổi theo hồ sơ màu của màn hình.
- **Siêu phân giải video RTX**: khi video được phóng to, card đồ họa NVIDIA RTX tái tạo các chi tiết. Mặc định tắt, có thể bật trong phần cài đặt; không xử lý video HDR.
- **Tích hợp với hệ thống**: hỗ trợ chủ đề tối và sáng, nền Mica, các nút điều khiển bằng kính khúc xạ hình ảnh phía sau và bố cục đính cửa sổ (Snap Layouts) của nút phóng to trong Windows 11.

## Định dạng được hỗ trợ

Chức năng giải mã do các thư viện của [Specular](https://github.com/amazynk/specular) cung cấp. Mọi mục trong cột “Đã kiểm thử” đều đã được xác minh riêng; các mục trong cột “Chưa kiểm thử từng mục” đã được hỗ trợ nhưng chưa được xác minh riêng bằng tệp thực tế.

| | Đã kiểm thử | Chưa kiểm thử từng mục |
|---|---|---|
| **Ảnh** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, tệp AI phiên bản cũ, tệp RAW của máy ảnh, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 và G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson và các định dạng khác, tổng cộng hơn sáu mươi<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 và HD (hầu hết các tệp RMVB), phụ đề trong bản ghi truyền hình, Bink, Smacker, FLA, XFL, ảnh đĩa DVD, Blu-ray và VCD, dòng thời gian của dự án dựng video (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Âm thanh** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Danh sách phát** | M3U, M3U8, PLS, XSPF (chỉ hỗ trợ tệp cục bộ; địa chỉ mạng bị bỏ qua) | |
| **Tài liệu** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Tài liệu văn phòng** | Word, Excel, PowerPoint (mọi định dạng từ Word 2.0, Excel 97 và PowerPoint 95 đến nay, bao gồm XLSB và các định dạng XML của phiên bản 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Định dạng riêng của WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Bảng dữ liệu** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Trang web và mã nguồn** | HTML, MHTML, Jupyter, JSON, các ngôn ngữ lập trình phổ biến, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splat, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Bản vẽ và bản đồ** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Phông chữ** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Y khoa và khoa học** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Word, PowerPoint, RTF, ODT, ODP và trang web được dàn trang trong nền bằng trình duyệt Edge có sẵn trong Windows. Quá trình dàn trang không truy cập mạng, vì vậy hình ảnh bên ngoài trong trang web không được hiển thị. Công thức trong tệp Markdown và Jupyter cũng do Edge dàn trang; công thức có lệnh không được hỗ trợ được hiển thị dưới dạng văn bản gốc.
- Hoạt ảnh Flash, biểu đồ Mermaid và biểu mẫu PDF động (XFA) được hiển thị bằng Ruffle, Mermaid và PDF.js đi kèm chương trình, chạy trong nền bằng Edge và cũng không truy cập mạng. Tập lệnh tính toán trong biểu mẫu động được chạy nhưng không bao giờ thay đổi tệp.
- Dự án dựng video được hiển thị dưới dạng dòng thời gian và danh sách clip, không phát nội dung gốc. Macro và mã trong tài liệu, sổ ghi chép và tệp mô hình không được chạy.
- WMV và WMA sử dụng bộ giải mã có sẵn trong Windows. Trên các phiên bản Windows N, trước tiên cần cài đặt Gói Tính năng Phương tiện (Media Feature Pack) của Microsoft.
- Phông chữ không được nhúng trong tệp PDF hoặc EPS sẽ được thay thế bằng phông chữ đã cài đặt trên hệ thống: ưu tiên phông chữ cùng tên, nếu không có thì chọn phông chữ tương tự dựa trên hệ chữ viết và kiểu dáng. Quy tắc này cũng áp dụng cho văn bản dọc.
- Nếu tệp PDF, EPUB, MOBI, AZW3, WebP hoặc Office không đầy đủ, chẳng hạn do quá trình tải xuống bị gián đoạn, nội dung có trong tệp vẫn được hiển thị kèm thông báo về phần còn thiếu. Nếu phần hiện có không đủ để hiển thị thì không thể mở tệp.
- Để mở tệp PDF được mã hóa bằng chứng chỉ, chứng chỉ tương ứng phải có trong kho chứng chỉ của Windows và khóa riêng của chứng chỉ phải dùng được mà không cần nhập mã PIN.
- Tệp EPS, PS và AI phiên bản cũ được kết xuất trong nền bằng [Ghostscript](https://www.ghostscript.com). Chương trình này không thể truy cập các tệp khác của bạn và [cần được biên dịch riêng](#biên-dịch).
- Khối đặc 3D trong tệp DWG được hiển thị dưới dạng khung dây. Công thức Excel hiển thị kết quả đã lưu trong tệp.
- Với tệp SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign và Adobe XD, chỉ hình xem trước nhúng trong tệp được hiển thị.

Hầu hết các tệp RMVB sử dụng RealVideo 8–10 và HD, nhưng hiện không có phim thực tế nào ở các định dạng này được cung cấp công khai để kiểm thử. Cho đến nay, việc giải mã mới chỉ được so sánh với FFmpeg theo từng khung hình bằng dữ liệu tổng hợp, và kết quả hoàn toàn trùng khớp. Dolby Vision Profile 5 cũng không có phim thực tế nào được cung cấp công khai. Nếu gặp tệp không phát được, vui lòng [báo cáo sự cố](https://github.com/matsuokajuri/Ariadne/issues).

**Chưa hỗ trợ**:

- Tệp được bảo vệ bản quyền (DRM) và tài liệu Office được bảo vệ bằng tính năng quản lý quyền của Microsoft.
- BRAW của Blackmagic, R3D của RED, bản đồ ECW và MrSID: điều khoản giấy phép không cho phép.
- Biểu mẫu, báo cáo, macro và mô-đun trong cơ sở dữ liệu Access, cùng biểu đồ bản đồ trong tài liệu Office.
- Video AVS2 mã hóa theo trường và video AVS3 giai đoạn 2.

Khi nội dung của tệp không thể được đọc đầy đủ (chẳng hạn chỉ có ảnh xem trước, thiếu phông chữ hoặc một số hình không hiển thị), dấu “Nội dung không đầy đủ” xuất hiện bên cạnh tên tệp; di chuột lên dấu này để xem lý do. Chương trình không có kế hoạch hỗ trợ tệp nén.

## Phím tắt

| Phím tắt | Chức năng |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Tệp trước, tệp tiếp theo; với ảnh, video và nhạc, có thể dùng cả <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> hoặc <kbd>F11</kbd> · <kbd>Esc</kbd> | Toàn màn hình · thoát toàn màn hình |
| <kbd>F5</kbd> | Trình chiếu trang chiếu, tài liệu và ảnh |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Thu phóng · vừa với cửa sổ · kích thước thực |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Mục lục và hình thu nhỏ (dải phim ở phía dưới đối với ảnh) · lớp, bè và góc nhìn · thông tin tệp |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Tìm · kết quả tiếp theo; giữ <kbd>Shift</kbd> để chuyển đến kết quả trước |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Sao chép văn bản hoặc ô đã chọn, hoặc ảnh hiện tại · chọn tất cả |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Đi tới trang chỉ định, hoặc dòng chỉ định trong tệp văn bản |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Quay lại vị trí trước khi mở liên kết |
| Nút bên của chuột | Quay lại vị trí trước khi mở liên kết, nếu không có thì tệp trước · tệp tiếp theo |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Duyệt bằng con trỏ · Menu lối tắt |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Mở tệp hiện tại bằng phần mềm chỉnh sửa |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Mở vị trí của tệp hiện tại |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Mở một hoặc nhiều tệp; cũng có thể kéo và thả tệp vào cửa sổ |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Cài đặt |

Các phím còn lại dùng để di chuyển trong tệp và có chức năng khác nhau tùy theo loại tệp:

| Phím tắt | Video và nhạc | Tài liệu, trang chiếu và sách điện tử | Bảng | Ảnh |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Tua lại, tua tới 5 giây | Trang trước, trang tiếp theo | Sang trái, sang phải một ô | Ảnh trước, ảnh tiếp theo |
| <kbd>↑</kbd> <kbd>↓</kbd> | Âm lượng | Cuộn lên, cuộn xuống | Lên, xuống một ô | Thu phóng |
| <kbd>Phím cách</kbd> | Phát/tạm dừng | Cuộn xuống một màn hình | Cuộn xuống một màn hình | Phát/tạm dừng ảnh động |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Tệp trước, tệp tiếp theo | Cuộn lên, cuộn xuống một màn hình | Cuộn lên, cuộn xuống một màn hình | Tệp trước, tệp tiếp theo |
| <kbd>Home</kbd> <kbd>End</kbd> | Phát lại từ đầu, tệp cuối cùng | Về đầu, về cuối | Đầu hàng, cuối hàng | Tệp đầu tiên, tệp cuối cùng |
| Con lăn chuột | Âm lượng | Cuộn | Cuộn | Thu phóng |

- Video và nhạc: <kbd>M</kbd> tắt tiếng; <kbd>[</kbd> <kbd>]</kbd> giảm, tăng tốc độ phát; <kbd>V</kbd> hiện hoặc ẩn phụ đề; <kbd>Z</kbd> <kbd>X</kbd> hiển thị phụ đề sớm hơn, muộn hơn; <kbd>A</kbd> chuyển rãnh âm thanh; <kbd>B</kbd> lần lượt đặt điểm đầu và điểm cuối của vòng lặp A-B, nhấn lần thứ ba để hủy; <kbd>,</kbd> <kbd>.</kbd> chuyển đến khung hình trước, khung hình tiếp theo.
- Trình chiếu: nhập số rồi nhấn <kbd>Enter</kbd> để chuyển đến trang chiếu đó, <kbd>B</kbd> hiển thị màn hình đen, <kbd>W</kbd> hiển thị màn hình trắng.
- Phím phương tiện: khi đang mở nhạc hoặc video, các phím phát/tạm dừng, trước và tiếp theo trên bàn phím vẫn hoạt động ngay cả khi Ariadne chạy trong nền. Bảng phương tiện của hệ thống và màn hình khóa hiển thị nội dung đang phát. Có thể tắt tính năng này trong phần cài đặt.
- Ảnh, video và PDF: <kbd>R</kbd> xoay 90 độ. Ảnh, bản vẽ và bản đồ: <kbd>D</kbd> đo khoảng cách; với ảnh còn hiển thị màu tại vị trí con trỏ. Bảng và bản vẽ: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> chuyển giữa các tab ở phía dưới. Bảng: giữ <kbd>Shift</kbd> trong khi di chuyển để mở rộng vùng chọn.
- Ảnh dài: con lăn chuột, <kbd>↑</kbd> <kbd>↓</kbd> và <kbd>PgUp</kbd> <kbd>PgDn</kbd> dùng để cuộn. <kbd>1</kbd> vừa chiều rộng, <kbd>0</kbd> hiển thị toàn bộ ảnh.
- Con lăn chuột dùng để thu phóng mô hình 3D, bản vẽ và bản đồ; đối với ảnh chụp CT và các loại ảnh chụp cắt lớp khác, con lăn chuột và các phím mũi tên dùng để chuyển qua từng lát cắt. Thao tác lăn chuột trong khi giữ <kbd>Ctrl</kbd> luôn là thu phóng.

## Cài đặt

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/vi-dark.webp"><img src="../.github/assets/ariadne/settings/vi-light.webp" alt="Cài đặt: các tab như Chung, Phát, Âm thanh và Phụ đề ở bên trái; cài đặt kiểu phụ đề ở bên phải, phía trên là phần xem trước trên hình ảnh hiện tại" width="880"></picture>

Bấm vào nút hình bánh răng ở góc trên bên phải để mở phần cài đặt. Hầu hết các thay đổi có hiệu lực ngay mà không cần xác nhận. Có thể tìm từng mục cài đặt bằng hộp tìm kiếm ở góc trên bên trái.

| Tab | Cài đặt chính |
|---|---|
| Chung | Ngôn ngữ giao diện, chủ đề, hiệu ứng kính, hoạt ảnh giao diện, luôn ở trên cùng, cách hoạt động khi mở tệp khác, thứ tự sắp xếp tệp, lịch sử xem tệp và vị trí phát, liên kết tệp, phần mềm chỉnh sửa cho từng loại tệp |
| Phát | Hành động khi phát xong, bước tua tới và tua lại, chức năng của con lăn chuột và thao tác bấm chuột, độ sáng và độ tương phản, giải mã bằng phần cứng, khử xen kẽ |
| Âm thanh | Thiết bị đầu ra, bộ cân bằng âm mười dải, cân bằng trái/phải, tăng cường giọng nói, cân bằng âm lượng, âm lượng tối đa (lên đến 200%), ngân hàng âm thanh MIDI |
| Phụ đề | Ngôn ngữ ưu tiên; phông chữ, cỡ chữ, màu sắc, viền chữ và nền; vị trí hiển thị |
| Ảnh | Kích thước ban đầu, chức năng của con lăn chuột, nền của vùng trong suốt, giữ cạnh điểm ảnh sắc nét khi phóng to, thời gian hiển thị mỗi ảnh khi tự động trình chiếu |
| Tài liệu và sách điện tử | Chế độ xem trang và màu trang; phông chữ, giãn cách dòng và lề của sách điện tử; tô sáng cú pháp và số dòng của mã nguồn |
| Phím tắt | Có thể tùy chỉnh hầu hết các phím tắt; khi xảy ra xung đột, chức năng đang dùng phím đó được hiển thị |

Cài đặt, lịch sử và bản ghi sự cố được lưu trong `%LOCALAPPDATA%\Ariadne`. Có thể khôi phục cài đặt mặc định bằng một lần bấm.

Ngoài việc kiểm tra bản cập nhật, Ariadne không truy cập mạng. Việc kiểm tra diễn ra tối đa một lần mỗi ngày, chỉ hỏi GitHub số phiên bản mới nhất, không gửi tệp hay thông tin sử dụng. Có thể tắt trên tab “Giới thiệu”.

### Ngôn ngữ

Giao diện hỗ trợ 20 ngôn ngữ: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা và العربية.

Theo mặc định, giao diện sử dụng ngôn ngữ hiển thị của Windows, hoặc tiếng Anh nếu ngôn ngữ đó không được hỗ trợ. Để thay đổi, hãy chọn “Ngôn ngữ” trên tab “Chung”; thay đổi có hiệu lực ngay. Ngôn ngữ phụ đề ưu tiên mặc định trùng với ngôn ngữ giao diện và cũng có thể được đặt riêng.

Văn bản giao diện và tệp README bằng các ngôn ngữ khác tiếng Trung giản thể do AI dịch và chưa được người bản ngữ hiệu đính. Nếu phát hiện lỗi, vui lòng [báo cáo](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) hoặc [chỉnh sửa trực tiếp bản dịch](../CONTRIBUTING.md#翻译) (hướng dẫn bằng tiếng Trung).

### Liên kết tệp

Để đặt Ariadne làm chương trình mặc định khi mở tệp:

1. Bật “Đăng ký liên kết tệp” trên tab “Chung”.
2. Bấm vào một nhóm như video hoặc ảnh, sau đó bật tất cả, tắt tất cả hoặc chọn các định dạng cần liên kết.
3. Bấm vào “Mở Cài đặt Windows…” và chọn Ariadne cho các định dạng mong muốn trong Cài đặt Windows. Chương trình mặc định chỉ có thể do người dùng đặt tại đó.

Theo mặc định, chức năng này ở trạng thái tắt. Khi được bật, chức năng này chỉ thêm thông tin đăng ký vào phần sổ đăng ký của người dùng hiện tại (`HKEY_CURRENT_USER`) và không sửa đổi thông tin của các chương trình khác; khi tắt, toàn bộ thông tin đã thêm được gỡ bỏ. Nếu đã di chuyển `ariadne.exe`, hãy chạy lại chương trình một lần để cập nhật thông tin đăng ký. Hãy tắt chức năng này trước khi xóa chương trình.

## Biên dịch

Ariadne đang ở giai đoạn đầu của quá trình phát triển. Hiện chưa có bộ cài đặt và chương trình mới chỉ được kiểm thử trên Windows 11 64 bit.

1. Cài đặt [Rust](https://rustup.rs). Phiên bản cần thiết được chỉ định trong `rust-toolchain.toml` và được cài đặt tự động trong lần biên dịch đầu tiên.
2. Cài đặt [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) và chọn “Desktop development with C++”.
3. Biên dịch:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Kết quả biên dịch là `target\dist\ariadne.exe`. Lần biên dịch đầu tiên bao gồm hơn năm trăm thư viện phụ thuộc và mất vài phút. Trong quá trình phát triển, có thể bỏ `--profile dist` để rút ngắn thời gian biên dịch; chương trình thu được chạy chậm hơn một chút và nằm trong `target\debug`.

Để xem tệp EPS, PS và AI phiên bản cũ, cần biên dịch thêm Ghostscript, mất khoảng ba phút. Tập lệnh sau tải mã nguồn từ trang web chính thức và đặt kết quả biên dịch vào thư mục chứa `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> Nếu trình liên kết báo lỗi `LNK1104`, nguyên nhân thường là đường dẫn thư mục quá dài. Hãy dùng đường dẫn ngắn hơn, chẳng hạn `C:\src`.

Trước khi tham gia phát triển, vui lòng đọc [hướng dẫn đóng góp](../CONTRIBUTING.md) (bằng tiếng Trung).

## Tên và biểu tượng

Trong thần thoại Hy Lạp, Ariadne trao cho Theseus một cuộn chỉ để giúp chàng tìm đường ra khỏi mê cung. Biểu tượng cũng được vẽ bằng một sợi chỉ duy nhất: phần nhấp nhô vừa là dãy núi vừa là sóng âm, sau đó sợi chỉ chuyển thành những dòng chữ, phía trên là mặt trời.

## Mối quan hệ với Specular

Phần giải mã, công cụ phát và giải mã bằng phần cứng của Ariadne có nguồn gốc từ [Specular](https://github.com/amazynk/specular), một trình xem hỗ trợ hơn bốn trăm định dạng. Giao diện, cách thao tác và các trang như MIDI và lời bài hát được phát triển mới và nằm trong [`app/ariadne`](../app/ariadne). Xin cảm ơn các tác giả của Specular.

Kho lưu trữ này giữ lại toàn bộ mã nguồn và lịch sử commit của Specular để có thể hợp nhất các bản cập nhật sau này. `docs/`, `HACKING.md` và `CHANGELOG.md` là tài liệu của Specular và không liên quan đến Ariadne. Ariadne không phải là dự án chính thức của Specular. Vui lòng [báo cáo sự cố tại kho lưu trữ này](https://github.com/matsuokajuri/Ariadne/issues), không gửi cho Specular.

## Giấy phép

Mã nguồn riêng của Ariadne (thư mục `app`) và chương trình đã biên dịch được phát hành theo giấy phép [GPL-3.0](../LICENSE). Các phần lấy từ Specular vẫn theo giấy phép [MIT](../LICENSE-MIT).

Các thành phần của bên thứ ba được sử dụng:

| | Mục đích | Giấy phép |
|---|---|---|
| [Slint](https://slint.dev) | Giao diện | GPL-3.0 |
| Bộ giải mã và bộ tách kênh (demuxer) của [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD và các định dạng âm thanh, video mà Specular không hỗ trợ | LGPL-2.1 trở lên; mã nguồn và các thay đổi nằm trong [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, AI phiên bản cũ | AGPL-3.0; [mã nguồn chính thức](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [các thay đổi của dự án này](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Dữ liệu địa danh của [GeoNames](https://www.geonames.org) | Tra cứu ngoại tuyến địa điểm chụp ảnh dựa trên tọa độ của ảnh | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Âm sắc nhạc cụ MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Hơn bốn trăm thư viện có trong chương trình cùng toàn văn giấy phép của các thư viện này được liệt kê trong [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (bằng tiếng Trung; văn bản giấy phép ở ngôn ngữ gốc).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
