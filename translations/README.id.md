<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · **Bahasa Indonesia** · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Lihat gambar dan dokumen, putar video dan musik, semuanya dalam satu jendela**

Pemutar multimedia dan penampil file untuk Windows yang ditulis dengan Rust, dengan antarmuka khusus untuk setiap jenis file.

[![Pemeriksaan otomatis](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Mendukung Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Lisensi GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Format yang didukung](#format-yang-didukung) · [Pintasan](#pintasan) · [Pengaturan](#pengaturan) · [Kompilasi](#kompilasi) · [Hubungan dengan Specular](#hubungan-dengan-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne sedang memutar video: danau dan pegunungan di kejauhan saat senja, dengan subtitel, bilah kemajuan, dan tombol yang ditampilkan di atas gambar" width="880"></picture>

<sub>Gambar, subtitel, trek, dan dokumen dalam cuplikan layar dibuat untuk keperluan demonstrasi. Kecuali halaman pengaturan, cuplikan layar menampilkan antarmuka berbahasa Inggris.</sub>

</div>

## Antarmuka untuk setiap jenis file

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Slide: gambar mini di sebelah kiri, danau saat matahari terbenam di tengah, catatan pembicara di bawah, dan tombol “Peragaan slide” di kanan atas"></picture>
<h3>Slide</h3>
Gambar mini ditampilkan di sebelah kiri dan catatan pembicara di bawah. Klik “Peragaan slide” untuk menayangkan slide dalam layar penuh menggunakan bilah spasi, tombol panah, atau remote presentasi.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Dokumen: gambar mini halaman di sebelah kiri, PDF dengan ilustrasi di sebelah kanan"></picture>
<h3>PDF dan Word</h3>
Dokumen dapat dibaca dengan pengguliran berkelanjutan, per halaman, atau dalam tampilan dua halaman, dengan gambar mini, daftar isi, dan komentar di sebelah kiri. Saat dibuka kembali, dokumen ditampilkan pada posisi baca terakhir.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="Buku elektronik: tampilan dua halaman yang memenuhi jendela"></picture>
<h3>Buku elektronik</h3>
Tata letak teks menyesuaikan ukuran jendela dan menampilkan dua halaman jika jendela cukup lebar. Ukuran font dan warna halaman dapat diatur, sedangkan bab saat ini dan kemajuan membaca ditampilkan di bagian bawah.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabel: isi sel di bagian atas, empat sel dipilih, rata-rata dan jumlahnya di kanan bawah"></picture>
<h3>Tabel</h3>
Navigasi sel dan perpindahan antarlembar kerja sama seperti di Excel, sedangkan nomor baris, huruf kolom, dan baris yang dibekukan selalu terlihat. Pilih suatu rentang untuk melihat rata-rata dan jumlahnya di kanan bawah.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Gambar: danau saat senja, dengan strip film di bawah yang menampilkan foto dalam folder yang sama"></picture>
<h3>Gambar</h3>
Gunakan roda mouse untuk zoom dan seret untuk menggeser. Strip film di bagian bawah menampilkan gambar dalam folder yang sama. Tampilan gambar dapat dirotasi, dan gambar dapat ditayangkan sebagai peragaan slide otomatis. Tangkapan layar panjang ditampilkan dari atas dan digulir dengan roda mouse.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Gambar teknik: denah rumah kecil, dengan daftar lapisan di sebelah kanan"></picture>
<h3>Gambar teknik dan peta</h3>
Setiap lapisan dapat ditampilkan atau disembunyikan, jarak antara dua titik dapat diukur, dan koordinat penunjuk mouse ditampilkan di kiri bawah. Peta dilengkapi dengan skala batang serta menampilkan koordinat lintang dan bujur.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Antarmuka musik: sampul dan tombol pemutaran di sebelah kiri, lirik yang tersinkron di tengah, daftar trek di sebelah kanan"></picture>
<h3>Musik</h3>
Sampul, lirik, dan trek dalam folder yang sama ditampilkan bersamaan. Lirik bergulir mengikuti pemutaran; klik salah satu baris untuk melompat ke posisi tersebut. Trek yang berurutan diputar tanpa jeda.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="Antarmuka MIDI: papan tuts piano di sebelah kiri, not yang diwarnai menurut bagian di tengah, daftar bagian di sebelah kanan"></picture>
<h3>MIDI</h3>
Not ditampilkan dalam piano roll, dan tuts yang sedang dimainkan akan menyala. Setiap bagian memiliki warna dan nama instrumen sendiri serta dapat diredupkan secara terpisah.
</td>
</tr>
</table>

Selain itu, kontrol video ditampilkan di atas gambar dan disembunyikan saat mouse tidak bergerak, dan bab dalam video, jika ada, tercantum di sebelah kiri; model 3D dapat dirotasi secara manual atau otomatis; CT dan pemindaian tomografi lainnya dapat ditelusuri irisan demi irisan, dengan prasetel seperti jendela paru dan jendela tulang; serta font dapat dipratinjau dengan teks yang Anda masukkan sendiri.

## Fitur

- **Hanya baca**: tidak ada fungsi untuk mengedit, mengonversi, atau menyimpan sebagai file lain, dan tidak ada file apa pun yang dibuat di folder Anda.
- **Buka di program pengeditan**: tekan <kbd>Ctrl</kbd>+<kbd>E</kbd> atau klik tombol edit di bilah judul untuk membuka file saat ini di program pengeditan yang terinstal. Setelah file disimpan di program tersebut, konten yang baru ditampilkan secara otomatis dan posisi saat ini dipertahankan. Program pengeditan untuk setiap jenis file dapat ditentukan di pengaturan.
- **Pembaruan otomatis**: saat program lain mengubah file saat ini atau foldernya, konten terbaru ditampilkan secara otomatis. Kecuali untuk file berukuran besar, program lain dapat menimpa file yang sedang terbuka.
- **Pengoperasian yang konsisten**: pintasan dan posisi tombol untuk berpindah file, layar penuh, zoom, dan melihat informasi sama untuk semua jenis file. Hanya alat di bagian tengah yang berubah sesuai dengan jenis file.
- **Informasi file**: tekan <kbd>I</kbd> untuk melihat detail file, seperti waktu, lokasi, dan perangkat pengambilan foto, penulis dokumen, atau pengodean video.
- **Cari dan salin**: cari, pilih, dan salin teks dalam dokumen, buku elektronik, dan tabel. Tautan dapat dibuka, dan Anda dapat kembali ke posisi sebelumnya.
- **Pembaca layar**: antarmuka serta isi dokumen, buku elektronik, dan tabel tersedia melalui antarmuka aksesibilitas Windows, termasuk judul, tautan, dan teks alternatif gambar. Tekan <kbd>F7</kbd> untuk mengaktifkan penjelajahan dengan kursor, lalu gunakan tombol panah untuk memindahkan kursor dan memilih teks di dokumen.
- **Komentar dan perubahan terlacak**: komentar dalam dokumen PDF, Word, dan PowerPoint tercantum di sebelah kiri; klik salah satu komentar untuk menuju ke posisinya. Tampilan dokumen dengan perubahan terlacak dapat dialihkan antara “Versi akhir” dan “Tampilkan perubahan”.
- **Dokumen yang dilindungi kata sandi**: masukkan kata sandi untuk melihat dokumen PDF dan Office yang terenkripsi. Kata sandi tidak ditulis ke disk.
- **Subtitel**: mendukung subtitel SRT, ASS, dan subtitel grafis Blu-ray, baik yang disematkan maupun dalam file terpisah, dengan deteksi pengodean teks otomatis. Subtitel ASS mempertahankan posisi, warna, dan animasi aslinya.
- **Lirik**: membaca berkas lirik dengan nama yang sama di samping lagu dan lirik yang disematkan, dalam format seperti LRC, TTML, YRC, QRC, LYS, LQE, SRT, dan ASS. Jika berkas memuat waktu setiap kata, lirik ditampilkan kata demi kata; terjemahan, pelafalan, dan petunjuk baca juga dapat ditampilkan. Berkas lirik yang terenkripsi tidak dapat dibaca.
- **Pengodean teks**: pengodean file teks, tabel, dan halaman web dideteksi secara otomatis dan juga dapat ditetapkan secara manual. Pilihan diingat untuk setiap file.
- **Trek audio dan kecepatan**: gambar tidak terputus saat trek audio diganti. Kecepatan pemutaran dapat diatur dari 0,5 hingga 3 kali tanpa mengubah tinggi nada.
- **Melanjutkan dari posisi terakhir**: posisi dalam video panjang, buku audio, dokumen, dan buku elektronik disimpan, beserta subtitel dan trek audio yang dipilih.
- **Pendekodean perangkat keras**: H.264, HEVC, AV1, dan VP9 didekode oleh kartu grafis; jika kartu grafis tidak mendukungnya, program otomatis beralih ke pendekodean perangkat lunak.
- **HDR**: jika HDR diaktifkan pada layar, foto dan video HDR ditampilkan dengan kecerahan sebenarnya; jika tidak, foto dan video tersebut dikonversi sesuai dengan profil warna layar.
- **Resolusi super video RTX**: saat video ditampilkan lebih besar, kartu grafis NVIDIA RTX merekonstruksi detailnya. Nonaktif secara default dan dapat diaktifkan di pengaturan; video HDR tidak diproses.
- **Integrasi sistem**: mendukung tema gelap dan terang, latar belakang Mica, kontrol kaca yang membiaskan latar di belakangnya, serta tata letak Snap pada tombol maksimalkan di Windows 11.

## Format yang didukung

Pendekodean disediakan oleh pustaka [Specular](https://github.com/amazynk/specular). Semua item di kolom “Telah diuji” sudah diverifikasi satu per satu; item di kolom “Belum diuji satu per satu” sudah didukung, tetapi belum diverifikasi satu per satu dengan file nyata.

| | Telah diuji | Belum diuji satu per satu |
|---|---|---|
| **Gambar** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, file AI versi lama, file RAW kamera, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 dan G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson, dan lain-lain, seluruhnya lebih dari enam puluh<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 dan HD (sebagian besar file RMVB), subtitel dalam rekaman TV, Bink, Smacker, FLA, XFL, image DVD, Blu-ray, dan VCD, lini masa proyek penyuntingan video (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Daftar putar** | M3U, M3U8, PLS, XSPF (hanya file lokal; alamat jaringan dilewati) | |
| **Dokumen** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Dokumen perkantoran** | Word, Excel, PowerPoint (semua format sejak Word 2.0, Excel 97, dan PowerPoint 95, termasuk XLSB dan format XML versi 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Format khusus WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tabel data** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Halaman web dan kode** | HTML, MHTML, Jupyter, JSON, bahasa pemrograman yang umum, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splat, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Gambar teknik dan peta** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Font** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medis dan ilmiah** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Tata letak dokumen Word, PowerPoint, RTF, ODT, ODP, dan halaman web diproses di latar belakang oleh browser Edge bawaan Windows. Jaringan tidak diakses selama proses ini sehingga gambar eksternal di halaman web tidak ditampilkan. Rumus dalam file Markdown dan Jupyter juga ditata oleh Edge; rumus dengan perintah yang tidak didukung ditampilkan sebagai teks sumber.
- Animasi Flash, diagram Mermaid, dan formulir PDF dinamis (XFA) ditampilkan oleh Ruffle, Mermaid, dan PDF.js yang disertakan, yang berjalan di Edge di latar belakang, juga tanpa mengakses jaringan. Skrip perhitungan dalam formulir dinamis dijalankan, tetapi tidak pernah mengubah file.
- Proyek penyuntingan video ditampilkan sebagai lini masa dan daftar klip; medianya tidak diputar. Makro dan kode dalam dokumen, notebook, dan file model tidak dijalankan.
- WMV dan WMA menggunakan dekoder bawaan Windows. Pada edisi Windows N, Paket Fitur Media (Media Feature Pack) dari Microsoft harus diinstal terlebih dahulu.
- Font yang tidak disematkan dalam file PDF atau EPS diganti dengan font yang terinstal di sistem: font dengan nama yang sama jika tersedia, atau font serupa yang dipilih berdasarkan jenis aksara dan bentuk hurufnya. Hal ini juga berlaku untuk teks vertikal.
- Jika file PDF, EPUB, MOBI, AZW3, WebP, atau Office tidak lengkap, misalnya karena unduhan terputus, isi yang ada ditampilkan beserta keterangan tentang bagian yang tidak ada. Jika bagian yang tersedia tidak cukup untuk ditampilkan, file tidak dapat dibuka.
- Untuk membuka PDF yang dienkripsi dengan sertifikat, sertifikat yang sesuai harus ada di penyimpanan sertifikat Windows dan kunci pribadinya harus dapat digunakan tanpa memasukkan PIN.
- File EPS, PS, dan AI versi lama dirender di latar belakang oleh [Ghostscript](https://www.ghostscript.com), yang tidak memiliki akses ke file Anda yang lain dan [harus dikompilasi secara terpisah](#kompilasi).
- Objek padat 3D dalam file DWG ditampilkan sebagai rangka kawat. Rumus Excel menampilkan hasil perhitungan yang tersimpan dalam file.
- Untuk file SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign, dan Adobe XD, hanya pratinjau yang tertanam yang ditampilkan.

Sebagian besar file RMVB menggunakan RealVideo 8–10 dan HD, tetapi tidak ada film nyata dengan pengodean tersebut yang tersedia secara publik untuk pengujian. Sejauh ini, hasil pendekodeannya hanya dibandingkan dengan FFmpeg bingkai demi bingkai menggunakan data sintetis, dan hasilnya sama persis. Film nyata dengan Dolby Vision Profile 5 juga tidak tersedia secara publik. Jika ada file yang tidak dapat diputar, silakan [laporkan masalahnya](https://github.com/matsuokajuri/Ariadne/issues).

**Belum didukung**:

- File dengan perlindungan hak cipta (DRM) dan dokumen Office yang dilindungi manajemen hak Microsoft.
- BRAW dari Blackmagic, R3D dari RED, serta peta ECW dan MrSID: ketentuan lisensinya tidak mengizinkan.
- Formulir, laporan, makro, dan modul dalam database Access, serta bagan peta dalam dokumen Office.
- Video AVS2 dengan pengodean field dan video AVS3 fase 2.

Jika isi file tidak dapat dibaca secara lengkap (misalnya, hanya pratinjau yang tersedia, ada font yang tidak ditemukan, atau sebagian bentuk tidak ditampilkan), tanda “Konten tidak lengkap” muncul di samping nama file; arahkan mouse ke tanda tersebut untuk melihat alasannya. Dukungan untuk file arsip tidak direncanakan.

## Pintasan

| Pintasan | Fungsi |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | File sebelumnya, berikutnya; untuk gambar, video, dan musik juga <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> atau <kbd>F11</kbd> · <kbd>Esc</kbd> | Layar penuh · keluar dari layar penuh |
| <kbd>F5</kbd> | Tayangkan slide, dokumen, dan gambar |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · sesuaikan dengan jendela · ukuran sebenarnya |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Daftar isi dan gambar mini (untuk gambar: strip film di bagian bawah) · lapisan, bagian, dan sudut pandang · informasi file |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Cari · hasil berikutnya; tahan <kbd>Shift</kbd> untuk hasil sebelumnya |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Salin teks atau sel yang dipilih, atau gambar saat ini · pilih semua |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Buka halaman tertentu, atau baris tertentu pada file teks |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Kembali ke posisi sebelum membuka tautan |
| Tombol samping mouse | Kembali ke posisi sebelum tautan dibuka, atau file sebelumnya · file berikutnya |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Penjelajahan dengan kursor · Menu pintasan |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Buka file saat ini di program pengeditan |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Buka lokasi file saat ini |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Buka satu atau beberapa file; file juga dapat diseret dan dilepaskan ke jendela |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Pengaturan |

Tombol lainnya digunakan untuk navigasi di dalam file, dan fungsinya bergantung pada jenis file:

| Pintasan | Video dan musik | Dokumen, slide, dan buku elektronik | Tabel | Gambar |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Mundur, maju 5 detik | Halaman sebelumnya, berikutnya | Satu sel ke kiri, kanan | Gambar sebelumnya, berikutnya |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Gulir ke atas, bawah | Satu sel ke atas, bawah | Zoom |
| <kbd>Spasi</kbd> | Putar/jeda | Satu layar ke bawah | Satu layar ke bawah | Putar/jeda animasi |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | File sebelumnya, berikutnya | Satu layar ke atas, bawah | Satu layar ke atas, bawah | File sebelumnya, berikutnya |
| <kbd>Home</kbd> <kbd>End</kbd> | Putar dari awal, file terakhir | Awal, akhir | Awal, akhir baris | File pertama, terakhir |
| Roda mouse | Volume | Gulir | Gulir | Zoom |

- Video dan musik: <kbd>M</kbd> membisukan suara; <kbd>[</kbd> <kbd>]</kbd> memperlambat, mempercepat pemutaran; <kbd>V</kbd> menampilkan atau menyembunyikan subtitel; <kbd>Z</kbd> <kbd>X</kbd> menampilkan subtitel lebih awal, lebih lambat; <kbd>A</kbd> mengganti trek audio; <kbd>B</kbd> menetapkan titik awal, lalu titik akhir pengulangan A-B, dan membatalkannya pada penekanan ketiga; <kbd>,</kbd> <kbd>.</kbd> berpindah ke bingkai sebelumnya, berikutnya.
- Peragaan slide: ketik nomor lalu tekan <kbd>Enter</kbd> untuk membuka slide tersebut, <kbd>B</kbd> menampilkan layar hitam, <kbd>W</kbd> layar putih.
- Tombol media: selama musik atau video dibuka, tombol media putar/jeda, sebelumnya, dan berikutnya pada keyboard tetap berfungsi meskipun Ariadne berjalan di latar belakang. Panel media sistem dan layar kunci menampilkan konten yang sedang diputar. Fitur ini dapat dinonaktifkan di pengaturan.
- Gambar, video, dan PDF: <kbd>R</kbd> merotasi 90 derajat. Gambar, gambar teknik, dan peta: <kbd>D</kbd> mengukur jarak; pada gambar, warna di bawah penunjuk juga ditampilkan. Tabel dan gambar teknik: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> berpindah antartab di bagian bawah. Tabel: tahan <kbd>Shift</kbd> saat berpindah untuk memperluas pilihan.
- Gambar panjang: roda mouse, <kbd>↑</kbd> <kbd>↓</kbd>, dan <kbd>PgUp</kbd> <kbd>PgDn</kbd> untuk menggulir. <kbd>1</kbd> menyesuaikan dengan lebar, <kbd>0</kbd> menampilkan seluruh gambar.
- Roda mouse berfungsi sebagai zoom pada model 3D, gambar teknik, dan peta; pada CT dan pemindaian tomografi lainnya, roda mouse dan tombol panah digunakan untuk berpindah irisan demi irisan. Menggulir sambil menahan <kbd>Ctrl</kbd> selalu berfungsi sebagai zoom.

## Pengaturan

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/id-dark.webp"><img src="../.github/assets/ariadne/settings/id-light.webp" alt="Pengaturan: tab seperti Umum, Pemutaran, Suara, dan Subtitel di sebelah kiri; pengaturan gaya subtitel di sebelah kanan, dengan pratinjau pada gambar saat ini di bagian atas" width="880"></picture>

Klik tombol roda gigi di kanan atas untuk membuka pengaturan. Sebagian besar perubahan langsung berlaku tanpa konfirmasi. Kotak pencarian di kiri atas dapat digunakan untuk menemukan pengaturan tertentu.

| Tab | Pengaturan utama |
|---|---|
| Umum | Bahasa antarmuka, tema, efek kaca, animasi antarmuka, selalu di atas, perilaku saat membuka file lain, urutan file, riwayat file yang dilihat dan posisi pemutaran, asosiasi file, program pengeditan untuk setiap jenis file |
| Pemutaran | Tindakan setelah pemutaran selesai, interval maju dan mundur, fungsi roda dan klik mouse, kecerahan dan kontras, pendekodean perangkat keras, deinterlace |
| Suara | Perangkat output, ekualiser sepuluh pita, keseimbangan, peningkatan vokal, perataan volume, volume maksimum (hingga 200%), bank suara MIDI |
| Subtitel | Bahasa pilihan; font, ukuran, warna, garis tepi, dan latar belakang; posisi |
| Gambar | Ukuran awal, fungsi roda mouse, latar belakang area transparan, tepi piksel tetap tajam saat diperbesar, durasi per gambar dalam peragaan slide otomatis |
| Dokumen dan buku elektronik | Tampilan dan warna halaman; font, spasi baris, dan margin buku elektronik; penyorotan sintaksis dan nomor baris kode |
| Pintasan | Sebagian besar pintasan dapat disesuaikan; jika terjadi konflik, fungsi yang sudah menggunakan tombol tersebut akan ditampilkan |

Pengaturan, riwayat, dan catatan kerusakan disimpan di `%LOCALAPPDATA%\Ariadne`. Pengaturan default dapat dipulihkan dengan satu klik.

Selain memeriksa pembaruan, Ariadne tidak mengakses jaringan. Pemeriksaan dilakukan paling banyak sekali sehari, hanya menanyakan nomor versi terbaru kepada GitHub, dan tidak mengirim file atau informasi penggunaan. Fitur ini dapat dimatikan di tab “Tentang”.

### Bahasa

Antarmuka tersedia dalam 20 bahasa: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা, dan العربية.

Secara default, antarmuka menggunakan bahasa tampilan Windows, atau bahasa Inggris jika bahasa tersebut tidak didukung. Untuk mengubahnya, pilih “Bahasa” di tab “Umum”; perubahan langsung berlaku. Bahasa subtitel pilihan secara default sama dengan bahasa antarmuka dan juga dapat diatur secara terpisah.

Teks antarmuka dan README dalam bahasa selain bahasa Tionghoa Sederhana diterjemahkan oleh AI dan belum ditinjau oleh penutur asli. Jika Anda menemukan kesalahan, silakan [laporkan](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) atau [edit terjemahannya secara langsung](../CONTRIBUTING.md#翻译) (panduan dalam bahasa Tionghoa).

### Asosiasi file

Untuk menjadikan Ariadne sebagai program default untuk membuka file:

1. Aktifkan “Daftarkan asosiasi file” di tab “Umum”.
2. Klik kategori seperti video atau gambar, lalu aktifkan semua format, nonaktifkan semua format, atau pilih format yang akan diasosiasikan.
3. Klik “Buka Pengaturan Windows…” dan pilih Ariadne untuk format yang diinginkan di Pengaturan Windows. Program default hanya dapat ditetapkan oleh pengguna di sana.

Fungsi ini nonaktif secara default. Saat diaktifkan, entri pendaftaran hanya ditambahkan ke bagian registri milik pengguna saat ini (`HKEY_CURRENT_USER`), dan entri program lain tidak diubah; saat dinonaktifkan, semua entri tersebut dihapus. Jika `ariadne.exe` telah dipindahkan, jalankan program satu kali untuk memperbarui entri. Nonaktifkan fungsi ini sebelum menghapus program.

## Kompilasi

Ariadne masih dalam tahap awal pengembangan. Penginstal belum tersedia, dan program ini baru diuji pada Windows 11 64-bit.

1. Instal [Rust](https://rustup.rs). Versi yang diperlukan ditentukan dalam `rust-toolchain.toml` dan diinstal secara otomatis saat kompilasi pertama.
2. Instal [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) dan pilih “Desktop development with C++”.
3. Lakukan kompilasi:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Hasilnya adalah `target\dist\ariadne.exe`. Kompilasi pertama mencakup lebih dari lima ratus dependensi dan memerlukan waktu beberapa menit. Selama pengembangan, `--profile dist` dapat dihilangkan untuk mempersingkat waktu kompilasi; program yang dihasilkan berjalan sedikit lebih lambat dan berada di `target\debug`.

Untuk melihat file EPS, PS, dan AI versi lama, Ghostscript juga harus dikompilasi, yang memerlukan waktu sekitar tiga menit. Skrip berikut mengunduh kode sumber dari situs web resmi dan menempatkan hasil kompilasi di folder tempat `ariadne.exe` berada:

```powershell
pwsh app/ghostscript.ps1
```

> Jika linker melaporkan kesalahan `LNK1104`, penyebabnya biasanya jalur folder yang terlalu panjang. Gunakan jalur yang lebih pendek, misalnya `C:\src`.

Sebelum berkontribusi, silakan baca [panduan kontribusi](../CONTRIBUTING.md) (dalam bahasa Tionghoa).

## Nama dan ikon

Dalam mitologi Yunani, Ariadne memberi Theseus segulung benang yang membantunya menemukan jalan keluar dari labirin. Ikon program ini juga digambar dengan seutas benang: lekuk naik turunnya adalah pegunungan sekaligus gelombang suara, kemudian benang itu berubah menjadi baris-baris teks, dengan matahari di atasnya.

## Hubungan dengan Specular

Pendekodean, mesin pemutaran, dan pendekodean perangkat keras Ariadne berasal dari [Specular](https://github.com/amazynk/specular), sebuah penampil file yang mendukung lebih dari empat ratus format. Antarmuka, cara pengoperasian, serta halaman seperti MIDI dan lirik dikembangkan dari awal dan berada di [`app/ariadne`](../app/ariadne). Terima kasih kepada para pembuat Specular.

Repositori ini mempertahankan seluruh kode dan riwayat commit Specular agar pembaruan selanjutnya dapat digabungkan. `docs/`, `HACKING.md`, dan `CHANGELOG.md` adalah dokumen Specular dan tidak berkaitan dengan Ariadne. Ariadne bukan proyek resmi Specular. Silakan [laporkan masalah di repositori ini](https://github.com/matsuokajuri/Ariadne/issues), bukan ke Specular.

## Lisensi

Kode milik Ariadne sendiri (folder `app`) dan program hasil kompilasi menggunakan lisensi [GPL-3.0](../LICENSE). Bagian yang berasal dari Specular tetap menggunakan lisensi [MIT](../LICENSE-MIT).

Karya pihak ketiga yang digunakan:

| | Kegunaan | Lisensi |
|---|---|---|
| [Slint](https://slint.dev) | Antarmuka | GPL-3.0 |
| Dekoder dan demuxer dari [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD, serta format audio dan video yang tidak didukung oleh Specular | LGPL-2.1 atau versi yang lebih baru; kode sumber dan perubahannya ada di [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, AI versi lama | AGPL-3.0; [kode sumber resmi](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [perubahan dalam proyek ini](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Data nama tempat dari [GeoNames](https://www.geonames.org) | Pencarian lokasi pengambilan foto secara offline berdasarkan koordinatnya | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Suara instrumen MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Lebih dari empat ratus pustaka yang disertakan dalam program beserta teks lengkap lisensinya tercantum di [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (dalam bahasa Tionghoa; teks lisensi dalam bahasa aslinya).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
