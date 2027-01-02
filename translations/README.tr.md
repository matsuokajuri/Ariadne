<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · **Türkçe** · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Tek pencerede resim ve belge görüntüleme, video ve müzik oynatma**

Windows için Rust ile yazılmış, her dosya türüne özel bir arabirim sunan multimedya oynatıcısı ve dosya görüntüleyicisi.

[![Otomatik denetimler](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Windows 11 desteği](https://img.shields.io/badge/Windows-11-0078D4)
[![GPL-3.0 lisansı](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Desteklenen biçimler](#desteklenen-biçimler) · [Kısayollar](#kısayollar) · [Ayarlar](#ayarlar) · [Derleme](#derleme) · [Specular ile ilişkisi](#specular-ile-ilişkisi)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne'de video oynatma: alacakaranlıkta bir göl ve uzaktaki dağlar; görüntünün üzerinde altyazı, ilerleme çubuğu ve düğmeler" width="880"></picture>

<sub>Ekran görüntülerindeki resimler, altyazılar, parçalar ve belgeler tanıtım amacıyla hazırlanmıştır. Ayarlar sayfası dışındaki ekran görüntülerinde İngilizce arabirim gösterilmektedir.</sub>

</div>

## Her dosya türüne özel arabirim

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Slaytlar: solda küçük resimler, ortada gün batımında bir göl, altta konuşmacı notları, sağ üstte “Slayt gösterisi” düğmesi"></picture>
<h3>Slaytlar</h3>
Küçük resimler solda, konuşmacı notları altta gösterilir. Tam ekran sunuma başlamak için “Slayt gösterisi” düğmesine tıklayın. Sunum sırasında ara çubuğu, ok tuşları veya sunum kumandası kullanılabilir.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Belge: solda sayfaların küçük resimleri, sağda görseller içeren bir PDF"></picture>
<h3>PDF ve Word</h3>
Sürekli kaydırma, tek sayfa ve çift sayfa görünümleri desteklenir. Küçük resimler, içindekiler ve açıklamalar solda yer alır. Belgeler yeniden açıldığında son okuma konumuna dönülür.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="E-kitap: pencereyi dolduran çift sayfa görünümü"></picture>
<h3>E-kitaplar</h3>
Metin pencere boyutuna göre yeniden düzenlenir ve genişlik yeterliyse iki sayfa hâlinde gösterilir. Yazı tipi boyutu ve sayfa rengi ayarlanabilir; geçerli bölüm ve okuma ilerlemesi altta gösterilir.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tablo: üstte hücre içeriği, seçili dört hücre, sağ altta bu hücrelerin ortalaması ve toplamı"></picture>
<h3>Tablolar</h3>
Hücreler arasında gezinme ve çalışma sayfaları arasında geçiş Excel'deki gibidir. Satır numaraları, sütun harfleri ve dondurulmuş satırlar her zaman görünür. Bir aralık seçildiğinde ortalama ve toplam sağ altta gösterilir.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Resim: alacakaranlıkta bir göl, altta aynı klasördeki fotoğrafları gösteren film şeridi"></picture>
<h3>Resimler</h3>
Fare tekerleğiyle yakınlaştırıp uzaklaştırabilir, sürükleyerek resmi kaydırabilirsiniz. Alttaki film şeridi aynı klasördeki resimleri gösterir. Resimler ekranda döndürülebilir ve otomatik slayt gösterisi olarak izlenebilir. Uzun ekran görüntüleri en üstten başlar ve fare tekerleğiyle kaydırılır.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Çizim: küçük bir evin kat planı, sağda katman listesi"></picture>
<h3>Çizimler ve haritalar</h3>
Katmanlar tek tek açılıp kapatılabilir ve iki nokta arasındaki uzaklık ölçülebilir. Fare işaretçisinin koordinatları sol altta gösterilir. Haritalarda ölçek çubuğu ile enlem ve boylam bilgisi bulunur.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Müzik arabirimi: solda kapak ve oynatma düğmeleri, ortada eşzamanlı şarkı sözleri, sağda parça listesi"></picture>
<h3>Müzik</h3>
Kapak, şarkı sözleri ve aynı klasördeki parçalar birlikte gösterilir. Sözler oynatmayla eşzamanlı olarak kayar; bir satıra tıkladığınızda o konuma geçilir. Art arda gelen parçalar kesintisiz çalınır.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI arabirimi: solda piyano klavyesi, ortada partilere göre renklendirilmiş notalar, sağda parti listesi"></picture>
<h3>MIDI</h3>
Notalar piyano rulosu (piano roll) görünümünde gösterilir ve çalınan tuşlar vurgulanır. Her parti kendi rengi ve çalgı adıyla belirtilir; partiler tek tek soluklaştırılabilir.
</td>
</tr>
</table>

Bunların yanı sıra video denetimleri görüntünün üzerinde gösterilir ve fare hareketsiz kaldığında gizlenir; bölüm içeren videolarda bölümler soldan seçilebilir. 3B modeller elle veya otomatik olarak döndürülebilir. Bilgisayarlı tomografi (BT) ve diğer kesitsel taramalar kesit kesit incelenebilir; akciğer ve kemik penceresi gibi ön ayarlar arasında geçiş yapılabilir. Yazı tipleri, girdiğiniz bir metinle önizlenebilir.

## Özellikler

- **Salt okunur**: düzenleme, dönüştürme ve farklı kaydetme işlevleri yoktur; klasörlerinizde hiçbir dosya oluşturulmaz.
- **Düzenleyicide açma**: geçerli dosyayı yüklü bir düzenleyicide açmak için <kbd>Ctrl</kbd>+<kbd>E</kbd> tuşlarına basın veya başlık çubuğundaki düzenleme düğmesine tıklayın. Dosya düzenleyicide kaydedildiğinde yeni içerik otomatik olarak gösterilir ve bulunduğunuz konum korunur. Ayarlarda her dosya türü için bir düzenleyici belirlenebilir.
- **Otomatik güncelleme**: başka bir program geçerli dosyayı veya klasörünü değiştirdiğinde en son içerik otomatik olarak gösterilir. Büyük dosyalar dışında, diğer programlar açık olan bir dosyanın üzerine kaydedebilir.
- **Tutarlı kullanım**: dosyalar arasında geçiş, tam ekran, yakınlaştırma ve bilgi görüntüleme için kullanılan kısayollar ve düğmelerin yerleri tüm dosya türlerinde aynıdır. Yalnızca ortadaki araçlar dosya türüne göre değişir.
- **Dosya bilgileri**: dosyanın ayrıntılarını görüntülemek için <kbd>I</kbd> tuşuna basın. Örneğin bir fotoğrafın çekildiği zaman, yer ve cihaz, bir belgenin yazarı veya bir videonun kodlaması gösterilir.
- **Bulma ve kopyalama**: belgelerde, e-kitaplarda ve tablolarda metin bulunabilir, seçilebilir ve kopyalanabilir. Bağlantılar açılabilir ve ardından önceki konuma dönülebilir.
- **Ekran okuyucular**: Arayüz ile belge, e-kitap ve tabloların içeriği; başlıklar, bağlantılar ve resimlerin alternatif metni dahil olmak üzere Windows erişilebilirlik arabirimi üzerinden sunulur. <kbd>F7</kbd> tuşuna basarak imleçle gezinmeyi açın; ardından belgelerde ok tuşlarıyla imleci taşıyıp metin seçebilirsiniz.
- **Açıklamalar ve izlenen değişiklikler**: PDF, Word ve PowerPoint belgelerindeki açıklamalar solda listelenir; ilgili konuma gitmek için açıklamaya tıklayın. İzlenen değişiklik içeren belgelerde “Nihai sürüm” ve “Değişiklikleri göster” arasında geçiş yapılabilir.
- **Parola korumalı belgeler**: şifrelenmiş PDF ve Office belgelerini görüntülemek için parolayı girin. Parolalar diske yazılmaz.
- **Altyazı**: SRT, ASS ve Blu-ray grafik altyazıları hem gömülü hem de harici olarak desteklenir, metin kodlaması otomatik olarak algılanır. ASS altyazıları özgün konumları, renkleri ve animasyonlarıyla gösterilir.
- **Şarkı sözleri**: Şarkıyla aynı adı taşıyan söz dosyaları ve gömülü sözler okunur; LRC, TTML, YRC, QRC, LYS, LQE, SRT ve ASS gibi biçimler desteklenir. Dosya her kelimenin zamanını içeriyorsa sözler kelime kelime gösterilir; çeviri, okunuş ve karakterlerin üzerindeki okuma notları da gösterilebilir. Şifrelenmiş söz dosyaları okunamaz.
- **Metin kodlaması**: Metin dosyalarının, tabloların ve web sayfalarının kodlaması otomatik olarak algılanır, el ile de ayarlanabilir. Seçim her dosya için hatırlanır.
- **Ses parçaları ve hız**: ses parçası değiştirilirken görüntü kesilmez. Oynatma hızı, ses perdesi değişmeden 0,5 ile 3 kat arasında ayarlanabilir.
- **Kalınan yerden devam etme**: uzun videolarda, sesli kitaplarda, belgelerde ve e-kitaplarda kalınan konum ile seçilen altyazı ve ses parçası hatırlanır.
- **Donanımla kod çözme**: H.264, HEVC, AV1 ve VP9 videolarının kodu ekran kartıyla çözülür. Ekran kartı ilgili biçimi desteklemiyorsa otomatik olarak yazılımla kod çözmeye geçilir.
- **HDR**: ekranda HDR açıksa HDR fotoğraf ve videolar gerçek parlaklıklarıyla gösterilir; kapalıysa ekranın renk profiline göre dönüştürülür.
- **RTX Video Süper Çözünürlük**: video büyütülerek gösterildiğinde NVIDIA RTX ekran kartı ayrıntıları yeniden oluşturur. Varsayılan olarak kapalıdır, ayarlardan açılabilir; HDR videolar işlenmez.
- **Sistem tümleştirmesi**: koyu ve açık temalar, Mica arka planı, arkasındaki görüntüyü kıran cam denetimler ve Windows 11'deki ekranı kapla düğmesinin tutturma düzenleri desteklenir.

## Desteklenen biçimler

Kod çözme, [Specular](https://github.com/amazynk/specular) kitaplıkları tarafından sağlanır. “Test edildi” sütunundaki her öğe tek tek doğrulanmıştır. “Tek tek test edilmedi” sütunundaki öğeler desteklenir, ancak henüz gerçek dosyalarla tek tek doğrulanmamıştır.

| | Test edildi | Tek tek test edilmedi |
|---|---|---|
| **Resimler** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, eski sürüm AI dosyaları, kamera RAW, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 ve G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson ve diğerleri (toplam altmıştan fazla)<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 ve HD (RMVB dosyalarının çoğu), TV kayıtlarındaki altyazılar, Bink, Smacker, FLA, XFL, DVD, Blu-ray ve VCD kalıpları, video düzenleme projelerinin zaman çizelgeleri (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Ses** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Çalma listeleri** | M3U, M3U8, PLS, XSPF (yalnızca yerel dosyalar; ağ adresleri atlanır) | |
| **Belgeler** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Ofis belgeleri** | Word, Excel, PowerPoint (XLSB ve 2003 XML biçimleri dâhil, Word 2.0, Excel 97 ve PowerPoint 95 sürümlerinden itibaren tüm biçimler), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | WPS Office'e özel biçimler, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Veri tabloları** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Web sayfaları ve kod** | HTML, MHTML, Jupyter, JSON, yaygın programlama dilleri, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3B** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splatting, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Çizimler ve haritalar** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Yazı tipleri** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Tıp ve bilim** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Word, PowerPoint, RTF, ODT ve ODP belgeleri ile web sayfalarının düzeni, Windows ile birlikte gelen Edge tarafından arka planda oluşturulur. Bu sırada ağa erişilmez; bu nedenle web sayfalarındaki dış resimler gösterilmez. Markdown ve Jupyter dosyalarındaki formüllerin düzeni de Edge tarafından oluşturulur; desteklenmeyen komut içeren formüller kaynak metin olarak gösterilir.
- Flash animasyonları, Mermaid diyagramları ve dinamik PDF formları (XFA), programla birlikte gelen Ruffle, Mermaid ve PDF.js ile arka planda Edge içinde gösterilir; bu sırada da ağa erişilmez. Dinamik formlardaki hesaplama betikleri çalıştırılır, ancak dosyayı hiçbir zaman değiştirmez.
- Video düzenleme projeleri zaman çizelgesi ve klip listesi olarak gösterilir, medya oynatılmaz. Belgelerdeki, not defterlerindeki ve model dosyalarındaki makrolar ve kodlar çalıştırılmaz.
- WMV ve WMA için Windows ile birlikte gelen kod çözücüler kullanılır. Windows N sürümlerinde önce Microsoft'un Media Feature Pack paketi yüklenmelidir.
- PDF veya EPS dosyasına katıştırılmamış yazı tiplerinin yerine sistemde yüklü yazı tipleri kullanılır: varsa aynı adlı yazı tipi, yoksa yazı sistemine ve görünüme göre seçilen benzer bir yazı tipi. Bu, dikey metinler için de geçerlidir.
- PDF, EPUB, MOBI, AZW3, WebP veya Office dosyası tam değilse (örneğin indirme yarıda kaldıysa) içerdiği bölümler, eksik içerik belirtilerek gösterilir. Mevcut bölüm görüntülemeye yetmiyorsa dosya açılamaz.
- Sertifikayla şifrelenmiş bir PDF'yi açmak için ilgili sertifikanın Windows sertifika deposunda bulunması ve özel anahtarının PIN girilmeden kullanılabilmesi gerekir.
- EPS, PS ve eski sürüm AI dosyaları, diğer dosyalarınıza erişimi olmayan [Ghostscript](https://www.ghostscript.com) tarafından arka planda işlenir. Bu programın [ayrıca derlenmesi gerekir](#derleme).
- DWG dosyalarındaki 3B katılar tel kafes olarak gösterilir. Excel formüllerinde dosyaya kaydedilmiş sonuçlar gösterilir.
- SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign ve Adobe XD dosyalarının yalnızca içlerindeki önizleme gösterilir.

Çoğu RMVB dosyasında kullanılan RealVideo 8–10 ve HD biçimlerinde, test için herkese açık gerçek film bulunmamaktadır. Şimdiye kadar yalnızca yapay verilerle FFmpeg ile kare kare karşılaştırma yapılmış ve sonuçlar birebir aynı çıkmıştır. Dolby Vision Profile 5 için de herkese açık gerçek film bulunmamaktadır. Oynatılamayan bir dosyayla karşılaşırsanız lütfen [sorun bildirin](https://github.com/matsuokajuri/Ariadne/issues).

**Henüz desteklenmeyenler**:

- Telif hakkı korumalı (DRM) dosyalar ve Microsoft hak yönetimiyle korunan Office belgeleri.
- Blackmagic BRAW, RED R3D ile ECW ve MrSID haritaları: lisans koşulları izin vermemektedir.
- Access veritabanlarındaki formlar, raporlar, makrolar ve modüller ile Office belgelerindeki harita grafikleri.
- Alan kodlamalı AVS2 videoları ve AVS3 2. aşama videoları.

Bir dosyanın içeriği tam olarak okunamadığında (örneğin yalnızca önizleme varsa, yazı tipleri eksikse veya bazı şekiller gösterilmiyorsa) dosya adının yanında “İçerik tam değil” işareti görünür. Nedenini görmek için fare işaretçisini bu işaretin üzerine getirin. Sıkıştırılmış arşivler için destek planlanmamaktadır.

## Kısayollar

| Kısayollar | İşlev |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Önceki, sonraki dosya; resim, video ve müzikte ayrıca <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> veya <kbd>F11</kbd> · <kbd>Esc</kbd> | Tam ekran · tam ekrandan çıkma |
| <kbd>F5</kbd> | Slayt, belge ve resim gösterisi |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Yakınlaştırma · pencereye sığdırma · gerçek boyut |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | İçindekiler ve küçük resimler (resimlerde alttaki film şeridi) · katmanlar, partiler ve görünümler · dosya bilgileri |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Bulma · sonraki eşleşme (<kbd>Shift</kbd> basılıyken önceki eşleşme) |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Seçili metni, hücreleri veya geçerli resmi kopyalama · tümünü seçme |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Bir sayfaya, metin dosyalarında bir satıra git |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Bağlantı açılmadan önceki konuma dönme |
| Farenin yan düğmeleri | Bağlantı açılmadan önceki konuma dön, yoksa önceki dosya · sonraki dosya |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | İmleçle gezinme · Kısayol menüsü |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Geçerli dosyayı düzenleyicide açma |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Geçerli dosyanın konumunu açma |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Bir veya daha fazla dosya açma; dosyalar pencereye sürüklenip bırakılarak da açılabilir |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Ayarlar |

Diğer tuşlar dosya içinde gezinmek için kullanılır ve işlevleri dosya türüne göre değişir:

| Kısayollar | Video ve müzik | Belgeler, slaytlar ve e-kitaplar | Tablolar | Resimler |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 saniye geri, ileri | Önceki, sonraki sayfa | Bir hücre sola, sağa | Önceki, sonraki resim |
| <kbd>↑</kbd> <kbd>↓</kbd> | Ses düzeyi | Yukarı, aşağı kaydırma | Bir hücre yukarı, aşağı | Yakınlaştırma |
| <kbd>Ara çubuğu</kbd> | Oynatma/duraklatma | Bir ekran aşağı | Bir ekran aşağı | Animasyonu oynatma/duraklatma |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Önceki, sonraki dosya | Bir ekran yukarı, aşağı | Bir ekran yukarı, aşağı | Önceki, sonraki dosya |
| <kbd>Home</kbd> <kbd>End</kbd> | Baştan oynatma, son dosya | Başlangıç, son | Satır başı, satır sonu | İlk, son dosya |
| Fare tekerleği | Ses düzeyi | Kaydırma | Kaydırma | Yakınlaştırma |

- Video ve müzik: <kbd>M</kbd> sesi kapatır, <kbd>[</kbd> <kbd>]</kbd> oynatmayı yavaşlatır ve hızlandırır, <kbd>V</kbd> altyazıyı gösterir veya gizler, <kbd>Z</kbd> <kbd>X</kbd> altyazıyı öne alır veya geciktirir, <kbd>A</kbd> ses parçasını değiştirir, <kbd>B</kbd> sırayla A-B döngüsünün başlangıcını ve sonunu belirler, üçüncü basışta döngüyü iptal eder, <kbd>,</kbd> <kbd>.</kbd> önceki veya sonraki kareye geçer.
- Slayt gösterisi: bir sayı yazıp <kbd>Enter</kbd> tuşuna basmak o slayta götürür, <kbd>B</kbd> siyah ekran, <kbd>W</kbd> beyaz ekran gösterir.
- Medya tuşları: Bir müzik veya video açıkken klavyedeki oynat/duraklat, önceki ve sonraki medya tuşları, Ariadne arka plandayken bile çalışır. Sistem medya paneli ve kilit ekranı oynatılan içeriği gösterir. Bu özellik ayarlardan kapatılabilir.
- Resimler, videolar ve PDF dosyaları: <kbd>R</kbd> 90 derece döndürür. Resimler, çizimler ve haritalar: <kbd>D</kbd> ölçüm yapar; resimlerde işaretçinin altındaki renk de gösterilir. Tablolar ve çizimler: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> alttaki sekmeler arasında geçiş yapar. Tablolar: <kbd>Shift</kbd> basılıyken hareket etmek seçimi genişletir.
- Uzun resimler: fare tekerleği, <kbd>↑</kbd> <kbd>↓</kbd> ve <kbd>PgUp</kbd> <kbd>PgDn</kbd> resmi kaydırır. <kbd>1</kbd> genişliğe sığdırır, <kbd>0</kbd> resmin tamamını gösterir.
- Fare tekerleği 3B modellerde, çizimlerde ve haritalarda yakınlaştırma yapar. BT ve diğer kesitsel taramalarda kesitler arasında fare tekerleği ve ok tuşlarıyla geçiş yapılır. <kbd>Ctrl</kbd> basılıyken kaydırma her zaman yakınlaştırma yapar.

## Ayarlar

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/tr-dark.webp"><img src="../.github/assets/ariadne/settings/tr-light.webp" alt="Ayarlar: solda Genel, Oynatma, Ses ve Altyazı gibi sekmeler; sağda altyazı stili ayarları, bunların üstünde geçerli görüntü üzerinde önizleme" width="880"></picture>

Ayarları açmak için sağ üstteki dişli düğmesine tıklayın. Değişikliklerin çoğu onay gerektirmeden hemen geçerli olur. İstediğiniz ayarı sol üstteki arama kutusuyla bulabilirsiniz.

| Sekme | Başlıca ayarlar |
|---|---|
| Genel | Arabirim dili, tema, cam efekti, arayüz animasyonları, her zaman üstte tutma, başka bir dosya açıldığındaki davranış, dosya sıralaması, görüntüleme geçmişi ve oynatma konumları, dosya ilişkilendirmeleri, her dosya türü için düzenleyici |
| Oynatma | Oynatma bittiğinde yapılacak işlem, ileri ve geri sarma adımı, fare tekerleğinin ve tıklamaların işlevleri, parlaklık ve karşıtlık, donanımla kod çözme, geçmeli tarama giderme |
| Ses | Çıkış cihazı, on bantlı ekolayzer, denge, konuşma iyileştirme, ses düzeyi dengeleme, en yüksek ses düzeyi (en fazla %200), MIDI ses bankası |
| Altyazı | Tercih edilen dil; yazı tipi, boyut, renk, anahat ve arka plan; ekrandaki konum |
| Resimler | Başlangıç boyutu, fare tekerleğinin işlevi, saydam alanların arka planı, büyütmede keskin piksel kenarları, slayt gösterisinde resim başına süre |
| Belgeler ve e-kitaplar | Sayfa görünümü ve sayfa rengi; e-kitaplarda yazı tipi, satır aralığı ve kenar boşlukları; kodda söz dizimi vurgulama ve satır numaraları |
| Kısayollar | Çoğu kısayol özelleştirilebilir; çakışma olursa kısayolu kullanan işlev gösterilir |

Ayarlar, geçmiş ve kilitlenme kayıtları `%LOCALAPPDATA%\Ariadne` klasöründe saklanır. Varsayılan ayarlar tek tıklamayla geri yüklenebilir.

Ariadne, güncellemeleri denetlemek dışında ağa erişmez. Denetim günde en fazla bir kez yapılır; GitHub’dan yalnızca en son sürüm numarası sorulur, dosya veya kullanım bilgisi gönderilmez. “Hakkında” sekmesinden kapatılabilir.

### Dil

Arabirim 20 dilde kullanılabilir: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা ve العربية.

Varsayılan olarak Windows görüntüleme dili kullanılır; bu dil desteklenmiyorsa arabirim İngilizce gösterilir. Dili değiştirmek için “Genel” sekmesindeki “Dil” ayarından seçim yapın; değişiklik hemen geçerli olur. Tercih edilen altyazı dili varsayılan olarak arabirim diliyle aynıdır, ancak ayrı olarak da belirlenebilir.

Basitleştirilmiş Çince dışındaki dillerde arabirim metinleri ve README dosyaları yapay zekâ ile çevrilmiştir ve henüz ana dili bu diller olan kişilerce gözden geçirilmemiştir. Hata bulursanız lütfen [bildirin](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) veya [çeviriyi doğrudan düzenleyin](../CONTRIBUTING.md#翻译) (kılavuz Çincedir).

### Dosya ilişkilendirmeleri

Ariadne'yi dosyaları açmak için varsayılan program yapmak üzere şu adımları izleyin:

1. “Genel” sekmesinde “Dosya ilişkilendirmelerini kaydet” ayarını açın.
2. Video veya resim gibi bir kategoriye tıklayın; ardından tüm biçimleri etkinleştirin, tüm biçimleri devre dışı bırakın veya ilişkilendirilecek biçimleri seçin.
3. “Windows Ayarları'nı aç…” düğmesine tıklayın ve Windows Ayarları'nda istediğiniz biçimler için Ariadne'yi seçin. Varsayılan programlar yalnızca kullanıcı tarafından Windows Ayarları'nda belirlenebilir.

Bu özellik varsayılan olarak kapalıdır. Açıldığında yalnızca kayıt defterinin geçerli kullanıcıya ait bölümüne (`HKEY_CURRENT_USER`) kayıt eklenir, diğer programların kayıtları değiştirilmez; kapatıldığında eklenen kayıtların tümü kaldırılır. `ariadne.exe` taşındıysa kayıtları güncellemek için dosyayı bir kez çalıştırın. Programı silmeden önce bu özelliği kapatın.

## Derleme

Ariadne, geliştirmenin erken aşamasındadır. Henüz bir yükleyici sunulmamaktadır ve program yalnızca 64 bit Windows 11'de test edilmiştir.

1. [Rust](https://rustup.rs) yazılımını yükleyin. Gereken sürüm `rust-toolchain.toml` dosyasında belirtilmiştir ve ilk derleme sırasında otomatik olarak yüklenir.
2. [Visual Studio 2022 Derleme Araçları](https://visualstudio.microsoft.com/downloads/) paketini yükleyin ve “C++ ile masaüstü geliştirme” iş yükünü seçin.
3. Derleyin:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Derleme sonucu `target\dist\ariadne.exe` dosyasıdır. İlk derleme beş yüzden fazla bağımlılık içerir ve birkaç dakika sürer. Geliştirme sırasında derleme süresini kısaltmak için `--profile dist` seçeneği atlanabilir; bu durumda oluşturulan program biraz daha yavaş çalışır ve `target\debug` klasöründe bulunur.

EPS, PS ve eski sürüm AI dosyalarını görüntülemek için Ghostscript'in de derlenmesi gerekir; bu işlem yaklaşık üç dakika sürer. Aşağıdaki betik, kaynak kodunu resmî web sitesinden indirir ve derleme sonucunu `ariadne.exe` dosyasının bulunduğu klasöre yerleştirir:

```powershell
pwsh app/ghostscript.ps1
```

> Bağlama sırasında `LNK1104` hatası oluşursa bunun nedeni genellikle klasör yolunun çok uzun olmasıdır. `C:\src` gibi daha kısa bir yol kullanın.

Geliştirmeye katılmadan önce lütfen [katkı kılavuzunu](../CONTRIBUTING.md) okuyun (Çince).

## Ad ve simge

Yunan mitolojisinde Ariadne, Theseus'a verdiği iplik yumağıyla onun labirentten çıkmasına yardım eder. Simge de tek bir iplikten oluşur: inişleri ve çıkışları hem sıradağları hem de ses dalgasını betimler, ardından iplik metin satırlarına dönüşür; üstte ise bir güneş yer alır.

## Specular ile ilişkisi

Ariadne'nin kod çözme işlevleri, oynatma altyapısı ve ekran kartıyla kod çözme özelliği, dört yüzden fazla biçimi destekleyen bir görüntüleyici olan [Specular](https://github.com/amazynk/specular) projesinden alınmıştır. Arabirim, kullanım biçimi ve MIDI ile şarkı sözleri gibi sayfalar yeniden geliştirilmiştir ve [`app/ariadne`](../app/ariadne) klasöründedir. Specular geliştiricilerine teşekkür ederiz.

Bu depo, sonraki güncellemelerin birleştirilebilmesi için Specular'ın tüm kodunu ve işleme (commit) geçmişini içerir. `docs/`, `HACKING.md` ve `CHANGELOG.md` Specular belgeleridir ve Ariadne ile ilgili değildir. Ariadne, resmî bir Specular projesi değildir. Sorunları lütfen Specular'a değil, [bu depoya bildirin](https://github.com/matsuokajuri/Ariadne/issues).

## Lisans

Ariadne'nin kendi kodu (`app` klasörü) ve derlenmiş program [GPL-3.0](../LICENSE) ile lisanslanmıştır. Specular'dan alınan bölümler için [MIT](../LICENSE-MIT) lisansı geçerliliğini korur.

Kullanılan üçüncü taraf çalışmaları:

| | Kullanım amacı | Lisans |
|---|---|---|
| [Slint](https://slint.dev) | Arabirim | GPL-3.0 |
| [FFmpeg](https://ffmpeg.org) 9.1 kod çözücüleri ve çoğullama çözücüleri (demuxer) | RealVideo, RealAudio, DNxHD ve Specular'ın desteklemediği ses ve video biçimleri | LGPL-2.1 veya sonraki bir sürüm; kaynak kodu ve değişiklikler [`third_party/ffmpeg`](../third_party/ffmpeg) klasöründedir |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, eski sürüm AI dosyaları | AGPL-3.0; [resmî kaynak kodu](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [bu projede yapılan değişiklikler](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| [GeoNames](https://www.geonames.org) yer adları | Fotoğrafın çekildiği yeri koordinatlarına göre çevrimdışı bulma | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | MIDI çalgı sesleri | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Programın içerdiği dört yüzden fazla kitaplık ve bunların lisanslarının tam metinleri [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) dosyasında yer alır (Çince; lisans metinleri özgün dillerindedir).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
