<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · **Polski** · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Przeglądanie obrazów i dokumentów oraz odtwarzanie wideo i muzyki w jednym oknie**

Napisany w języku Rust program dla systemu Windows do odtwarzania multimediów i przeglądania plików, z osobnym interfejsem dla każdego typu plików.

[![Testy automatyczne](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Zgodność z systemem Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Licencja GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Obsługiwane formaty](#obsługiwane-formaty) · [Skróty klawiaturowe](#skróty-klawiaturowe) · [Ustawienia](#ustawienia) · [Kompilacja](#kompilacja) · [Związek z programem Specular](#związek-z-programem-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Program Ariadne podczas odtwarzania wideo: jezioro i odległe góry o zmierzchu, na obrazie widoczne napisy, pasek postępu i przyciski" width="880"></picture>

<sub>Obrazy, napisy, utwory i dokumenty widoczne na zrzutach ekranu zostały utworzone na potrzeby prezentacji. Z wyjątkiem strony ustawień zrzuty ekranu przedstawiają interfejs w języku angielskim.</sub>

</div>

## Interfejs dla każdego typu plików

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Slajdy: po lewej stronie miniatury, pośrodku jezioro o zachodzie słońca, poniżej notatki prelegenta, w prawym górnym rogu przycisk „Pokaz slajdów”"></picture>
<h3>Slajdy</h3>
Po lewej stronie wyświetlane są miniatury, a na dole notatki prelegenta. Kliknij przycisk „Pokaz slajdów”, aby rozpocząć prezentację na pełnym ekranie. Można nią sterować za pomocą klawisza spacji, klawiszy strzałek lub pilota do prezentacji.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Dokument: po lewej stronie miniatury stron, po prawej plik PDF z ilustracjami"></picture>
<h3>PDF i Word</h3>
Dokumenty można czytać z przewijaniem ciągłym, po jednej stronie lub po dwie strony. Po lewej stronie dostępne są miniatury, spis treści i komentarze. Po ponownym otwarciu dokumentu przywracane jest miejsce, w którym przerwano czytanie.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="Książka elektroniczna: widok dwóch stron wypełniający okno"></picture>
<h3>Książki elektroniczne</h3>
Układ tekstu jest dopasowywany do rozmiaru okna, a przy wystarczającej szerokości wyświetlane są dwie strony. Można zmienić rozmiar czcionki i kolor strony. Na dole widoczne są bieżący rozdział i postęp czytania.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabela: u góry zawartość komórki, cztery zaznaczone komórki, w prawym dolnym rogu średnia i suma"></picture>
<h3>Tabele</h3>
Poruszanie się między komórkami i arkuszami działa tak jak w programie Excel, a numery wierszy, litery kolumn i zablokowane wiersze są zawsze widoczne. Po zaznaczeniu zakresu w prawym dolnym rogu wyświetlane są średnia i suma.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Obraz: jezioro o zmierzchu, poniżej pasek miniatur ze zdjęciami z tego samego folderu"></picture>
<h3>Obrazy</h3>
Kółko myszy zmienia powiększenie, a przeciąganie przesuwa obraz. Pasek miniatur na dole pokazuje obrazy z tego samego folderu. Widok można obracać, a obrazy wyświetlać w automatycznym pokazie slajdów. Długie zrzuty ekranu są wyświetlane od góry i przewijane kółkiem myszy.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Rysunek: plan małego domu, po prawej stronie lista warstw"></picture>
<h3>Rysunki i mapy</h3>
Można włączać i wyłączać poszczególne warstwy oraz mierzyć odległość między dwoma punktami. W lewym dolnym rogu wyświetlane są współrzędne wskaźnika myszy. Na mapach widoczna jest podziałka oraz szerokość i długość geograficzna.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Interfejs muzyki: po lewej stronie okładka i przyciski odtwarzania, pośrodku zsynchronizowany tekst utworu, po prawej lista utworów"></picture>
<h3>Muzyka</h3>
Okładka, tekst utworu i utwory z tego samego folderu są widoczne jednocześnie. Tekst przewija się synchronicznie z odtwarzaniem, a kliknięcie wersu powoduje przejście do odpowiedniego miejsca. Kolejne utwory są odtwarzane bez przerw.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="Interfejs MIDI: po lewej stronie klawiatura fortepianu, pośrodku nuty w kolorach poszczególnych partii, po prawej lista partii"></picture>
<h3>MIDI</h3>
Nuty są wyświetlane w widoku piano roll, a naciskane klawisze są podświetlane. Każda partia ma własny kolor i podpis z nazwą instrumentu. Można ją też osobno przyciemnić.
</td>
</tr>
</table>

Ponadto elementy sterujące wideo są wyświetlane na obrazie i znikają, gdy mysz pozostaje nieruchoma, a w przypadku wideo z rozdziałami po lewej stronie można wybrać rozdział. Modele 3D można obracać ręcznie lub automatycznie. Badania TK i inne skany tomograficzne można przeglądać przekrój po przekroju, korzystając z ustawień wstępnych, takich jak okno płucne i okno kostne. Podgląd czcionek można wyświetlić z własnym tekstem.

## Funkcje

- **Tylko do odczytu**: program nie ma funkcji edycji, konwersji ani zapisywania pod inną nazwą i nie tworzy żadnych plików w folderach użytkownika.
- **Otwieranie w programie do edycji**: naciśnij klawisze <kbd>Ctrl</kbd>+<kbd>E</kbd> lub kliknij przycisk „Edytuj” na pasku tytułu, aby otworzyć bieżący plik w zainstalowanym programie do edycji. Po zapisaniu pliku w tym programie nowa zawartość jest wyświetlana automatycznie, a bieżące miejsce zostaje zachowane. W ustawieniach można wskazać program do edycji dla każdego typu plików.
- **Automatyczna aktualizacja**: gdy inny program zmieni bieżący plik lub jego folder, automatycznie wyświetlana jest najnowsza zawartość. Z wyjątkiem większych plików inne programy mogą zapisywać zmiany w otwartym pliku.
- **Jednolita obsługa**: skróty klawiaturowe i położenie przycisków służących do przełączania plików, włączania pełnego ekranu, zmiany powiększenia i wyświetlania informacji są takie same dla wszystkich typów plików. Zależnie od typu pliku zmieniają się tylko narzędzia pośrodku.
- **Informacje o pliku**: naciśnij klawisz <kbd>I</kbd>, aby wyświetlić szczegóły pliku, na przykład datę i miejsce wykonania zdjęcia oraz użyte urządzenie, autora dokumentu lub kodek wideo.
- **Wyszukiwanie i kopiowanie**: w dokumentach, książkach elektronicznych i tabelach można wyszukiwać, zaznaczać i kopiować tekst. Można też otwierać linki, a następnie wracać do poprzedniego miejsca.
- **Czytniki ekranu**: interfejs oraz zawartość dokumentów, e-booków i tabel są dostępne przez interfejs ułatwień dostępu systemu Windows, łącznie z nagłówkami, linkami i tekstem alternatywnym obrazów. Klawisz <kbd>F7</kbd> włącza przeglądanie z kursorem, w którym klawisze strzałek przesuwają kursor i zaznaczają tekst w dokumentach.
- **Komentarze i prześledzone zmiany**: komentarze z dokumentów PDF, Word i PowerPoint są wymienione po lewej stronie, a kliknięcie komentarza powoduje przejście do odpowiedniego miejsca. W dokumentach z prześledzonymi zmianami można przełączać się między widokami „Wersja końcowa” i „Pokaż zmiany”.
- **Dokumenty chronione hasłem**: zaszyfrowane dokumenty PDF i Office można wyświetlić po wprowadzeniu hasła. Hasła nie są zapisywane na dysku.
- **Napisy**: obsługiwane są osadzone i zewnętrzne napisy SRT i ASS oraz graficzne napisy Blu-ray, a kodowanie tekstu jest wykrywane automatycznie. Napisy ASS zachowują oryginalne położenie, kolory i animacje.
- **Teksty utworów**: odczytywane są pliki z tekstem o tej samej nazwie co utwór oraz teksty osadzone, m.in. w formatach LRC, TTML, YRC, QRC, LYS, LQE, SRT i ASS. Jeśli plik zawiera czas poszczególnych słów, tekst jest wyświetlany słowo po słowie; można też wyświetlać tłumaczenie, wymowę i zapis czytania nad znakami. Zaszyfrowanych plików z tekstem nie można odczytać.
- **Kodowanie tekstu**: kodowanie plików tekstowych, tabel i stron internetowych jest wykrywane automatycznie, można je też ustawić ręcznie. Wybór jest zapamiętywany dla każdego pliku.
- **Ścieżki dźwiękowe i szybkość**: przełączanie ścieżek dźwiękowych nie przerywa wyświetlania obrazu. Szybkość odtwarzania można ustawić w zakresie od 0,5× do 3×, bez zmiany wysokości dźwięku.
- **Wznawianie od ostatniej pozycji**: program zapamiętuje pozycję w długich plikach wideo, audiobookach, dokumentach i książkach elektronicznych, a także wybrane napisy i ścieżkę dźwiękową.
- **Dekodowanie sprzętowe**: formaty H.264, HEVC, AV1 i VP9 są dekodowane przez kartę graficzną, a jeśli karta ich nie obsługuje, program automatycznie przełącza się na dekodowanie programowe.
- **HDR**: gdy na ekranie włączony jest tryb HDR, zdjęcia i wideo HDR są wyświetlane z rzeczywistą jasnością. W przeciwnym razie są konwertowane zgodnie z profilem kolorów ekranu.
- **Superrozdzielczość wideo RTX**: gdy wideo jest wyświetlane w powiększeniu, karta graficzna NVIDIA RTX odtwarza jego szczegóły. Domyślnie wyłączona, można ją włączyć w ustawieniach; wideo HDR nie jest przetwarzane.
- **Integracja z systemem**: obsługiwane są motywy ciemny i jasny, tło Mica, szklane elementy sterujące załamujące obraz w tle oraz układy przyciągania przycisku maksymalizacji w systemie Windows 11.

## Obsługiwane formaty

Za dekodowanie odpowiadają biblioteki programu [Specular](https://github.com/amazynk/specular). Wszystkie pozycje w kolumnie „Przetestowane” zostały sprawdzone pojedynczo. Pozycje w kolumnie „Nieprzetestowane pojedynczo” są obsługiwane, ale nie zostały jeszcze pojedynczo sprawdzone na rzeczywistych plikach.

| | Przetestowane | Nieprzetestowane pojedynczo |
|---|---|---|
| **Obrazy** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, starsze pliki AI, pliki RAW z aparatów, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Wideo** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 i G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson i inne, łącznie ponad sześćdziesiąt<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 i HD (większość plików RMVB), napisy w nagraniach telewizyjnych, Bink, Smacker, FLA, XFL, obrazy płyt DVD, Blu-ray i VCD, osie czasu projektów montażu wideo (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Dźwięk** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Listy odtwarzania** | M3U, M3U8, PLS, XSPF (tylko pliki lokalne, adresy sieciowe są pomijane) | |
| **Dokumenty** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Dokumenty biurowe** | Word, Excel, PowerPoint (wszystkie formaty od programów Word 2.0, Excel 97 i PowerPoint 95, w tym XLSB i formaty XML z wersji 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Zastrzeżone formaty pakietu WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tabele danych** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Strony internetowe i kod** | HTML, MHTML, Jupyter, JSON, popularne języki programowania, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, splaty gaussowskie, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Rysunki i mapy** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Czcionki** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medycyna i nauka** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Układ dokumentów Word, PowerPoint, RTF, ODT i ODP oraz stron internetowych jest tworzony w tle przez przeglądarkę Edge dostarczaną z systemem Windows. Program nie korzysta przy tym z sieci, dlatego zewnętrzne obrazy na stronach internetowych nie są wyświetlane. Wzory w plikach Markdown i Jupyter również składa Edge; wzory z nieobsługiwanymi poleceniami są wyświetlane jako tekst źródłowy.
- Animacje Flash, diagramy Mermaid i dynamiczne formularze PDF (XFA) są wyświetlane za pomocą dołączonych programów Ruffle, Mermaid i PDF.js, które działają w tle w przeglądarce Edge, również bez dostępu do sieci. Skrypty obliczeniowe w formularzach dynamicznych są uruchamiane, ale nigdy nie zmieniają pliku.
- Projekty montażu wideo są wyświetlane jako oś czasu i lista klipów, bez odtwarzania materiałów. Makra i kod w dokumentach, notatnikach i plikach modeli nie są uruchamiane.
- W przypadku formatów WMV i WMA używane są dekodery dostarczane z systemem Windows. W wersjach N systemu Windows należy najpierw zainstalować pakiet Media Feature Pack firmy Microsoft.
- Czcionki, które nie są osadzone w pliku PDF lub EPS, są zastępowane czcionkami zainstalowanymi w systemie: czcionką o tej samej nazwie, a jeśli jej brak, podobną czcionką wybraną na podstawie systemu pisma i wyglądu. Dotyczy to także tekstu pionowego.
- Jeśli plik PDF, EPUB, MOBI, AZW3, WebP lub plik pakietu Office jest niekompletny, na przykład po przerwanym pobieraniu, wyświetlana jest dostępna zawartość wraz z informacją o brakach. Jeśli dostępna część nie wystarcza do wyświetlenia czegokolwiek, pliku nie można otworzyć.
- Aby otworzyć plik PDF zaszyfrowany za pomocą certyfikatu, odpowiedni certyfikat musi znajdować się w magazynie certyfikatów systemu Windows, a jego klucz prywatny musi być dostępny bez podawania kodu PIN.
- Pliki EPS, PS i starsze pliki AI są renderowane w tle przez program [Ghostscript](https://www.ghostscript.com), który nie ma dostępu do innych plików użytkownika i [wymaga oddzielnej kompilacji](#kompilacja).
- Bryły 3D w plikach DWG są wyświetlane jako modele krawędziowe. W przypadku formuł programu Excel wyświetlane są wyniki zapisane w pliku.
- Z plików programów SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign i Adobe XD wyświetlany jest tylko osadzony podgląd.

Brakuje publicznie dostępnych prawdziwych filmów w formatach RealVideo 8–10 i HD, używanych w większości plików RMVB. Dotychczas wyniki dekodowania porównano klatka po klatce z programem FFmpeg tylko na danych syntetycznych i były one identyczne. Brakuje również publicznie dostępnych prawdziwych filmów w formacie Dolby Vision Profile 5. Jeśli pliku nie można odtworzyć, [zgłoś problem](https://github.com/matsuokajuri/Ariadne/issues).

**Jeszcze nieobsługiwane**:

- Pliki z ochroną praw autorskich (DRM) oraz dokumenty pakietu Office chronione przez usługę zarządzania prawami firmy Microsoft.
- Formaty BRAW firmy Blackmagic i R3D firmy RED oraz mapy ECW i MrSID: warunki licencji nie pozwalają na ich obsługę.
- Formularze, raporty, makra i moduły w bazach danych programu Access oraz wykresy mapowe w dokumentach pakietu Office.
- Wideo AVS2 kodowane polami i wideo AVS3 fazy 2.

Jeśli nie udało się odczytać całej zawartości pliku (na przykład dostępny jest tylko podgląd, brakuje czcionek lub niektóre kształty nie są wyświetlane), obok nazwy pliku pojawia się oznaczenie „Zawartość niekompletna”. Po wskazaniu go myszą wyświetlana jest przyczyna. Obsługa skompresowanych archiwów nie jest planowana.

## Skróty klawiaturowe

| Skróty klawiaturowe | Funkcja |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Poprzedni, następny plik; w przypadku obrazów, wideo i muzyki także <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> lub <kbd>F11</kbd> · <kbd>Esc</kbd> | Pełny ekran · wyjście z trybu pełnoekranowego |
| <kbd>F5</kbd> | Pokaz slajdów, dokumentów i obrazów |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Powiększenie · dopasowanie do okna · rozmiar rzeczywisty |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Spis treści i miniatury (w przypadku obrazów pasek miniatur na dole) · warstwy, partie i widoki · informacje o pliku |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Wyszukiwanie · następny wynik; z naciśniętym klawiszem <kbd>Shift</kbd> poprzedni wynik |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Kopiowanie zaznaczonego tekstu, zaznaczonych komórek lub bieżącego obrazu · zaznaczenie wszystkiego |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Przejdź do strony, a w plikach tekstowych do wiersza |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Powrót do miejsca sprzed otwarcia linku |
| Boczne przyciski myszy | Powrót do miejsca sprzed otwarcia łącza, a jeśli go nie ma – poprzedni plik · następny plik |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Przeglądanie z kursorem · Menu skrótów |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Otwarcie bieżącego pliku w programie do edycji |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Otwarcie lokalizacji bieżącego pliku |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Otwarcie jednego lub wielu plików; pliki można też przeciągnąć do okna |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Ustawienia |

Pozostałe klawisze służą do nawigacji w obrębie pliku, a ich działanie zależy od typu pliku:

| Skróty klawiaturowe | Wideo i muzyka | Dokumenty, slajdy i książki elektroniczne | Tabele | Obrazy |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 sekund do tyłu, do przodu | Poprzednia, następna strona | O jedną komórkę w lewo, w prawo | Poprzedni, następny obraz |
| <kbd>↑</kbd> <kbd>↓</kbd> | Głośność | Przewijanie w górę, w dół | O jedną komórkę w górę, w dół | Powiększenie |
| <kbd>Spacja</kbd> | Odtwarzanie/wstrzymanie | O jeden ekran w dół | O jeden ekran w dół | Odtwarzanie/wstrzymanie animacji |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Poprzedni, następny plik | O jeden ekran w górę, w dół | O jeden ekran w górę, w dół | Poprzedni, następny plik |
| <kbd>Home</kbd> <kbd>End</kbd> | Odtwarzanie od początku, ostatni plik | Początek, koniec | Początek, koniec wiersza | Pierwszy, ostatni plik |
| Kółko myszy | Głośność | Przewijanie | Przewijanie | Powiększenie |

- Wideo i muzyka: <kbd>M</kbd> wycisza dźwięk; <kbd>[</kbd> <kbd>]</kbd> zmniejszają i zwiększają szybkość odtwarzania; <kbd>V</kbd> pokazuje lub ukrywa napisy; <kbd>Z</kbd> <kbd>X</kbd> przyspieszają i opóźniają napisy; <kbd>A</kbd> przełącza ścieżkę dźwiękową; <kbd>B</kbd> ustawia kolejno początek i koniec powtarzania A-B, a trzecie naciśnięcie je wyłącza; <kbd>,</kbd> <kbd>.</kbd> powodują przejście do poprzedniej i następnej klatki.
- Pokaz slajdów: wpisz numer i naciśnij <kbd>Enter</kbd>, aby przejść do tego slajdu, <kbd>B</kbd> pokazuje czarny ekran, a <kbd>W</kbd> biały.
- Klawisze multimedialne: gdy otwarta jest muzyka lub film, klawisze odtwarzania/pauzy oraz poprzedniego i następnego utworu na klawiaturze działają nawet wtedy, gdy program Ariadne pracuje w tle. Systemowy panel multimediów i ekran blokady pokazują odtwarzaną zawartość. Funkcję można wyłączyć w ustawieniach.
- Obrazy, filmy i pliki PDF: <kbd>R</kbd> obraca o 90 stopni. Obrazy, rysunki i mapy: <kbd>D</kbd> służy do pomiaru odległości; na obrazach widać też kolor pod wskaźnikiem. Tabele i rysunki: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> przełączają karty na dole. Tabele: poruszanie się z naciśniętym klawiszem <kbd>Shift</kbd> rozszerza zaznaczenie.
- Długie obrazy: kółko myszy, <kbd>↑</kbd> <kbd>↓</kbd> oraz <kbd>PgUp</kbd> <kbd>PgDn</kbd> przewijają obraz. <kbd>1</kbd> dopasowuje go do szerokości, a <kbd>0</kbd> pokazuje cały obraz.
- Kółko myszy zmienia powiększenie modeli 3D, rysunków i map. W badaniach TK i innych skanach tomograficznych kółko myszy i klawisze strzałek przełączają kolejne przekroje. Przewijanie z naciśniętym klawiszem <kbd>Ctrl</kbd> zawsze zmienia powiększenie.

## Ustawienia

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/pl-dark.webp"><img src="../.github/assets/ariadne/settings/pl-light.webp" alt="Ustawienia: po lewej stronie karty, takie jak Ogólne, Odtwarzanie, Dźwięk i Napisy, po prawej ustawienia stylu napisów, a nad nimi podgląd na tle bieżącego obrazu" width="880"></picture>

Kliknij przycisk koła zębatego w prawym górnym rogu, aby otworzyć ustawienia. Większość zmian zaczyna obowiązywać natychmiast i nie wymaga potwierdzenia. Poszczególne ustawienia można znaleźć za pomocą pola wyszukiwania w lewym górnym rogu.

| Karta | Główne ustawienia |
|---|---|
| Ogólne | Język interfejsu, motyw, efekt szkła, animacje interfejsu, okno zawsze na wierzchu, działanie przy otwieraniu kolejnego pliku, sposób sortowania plików, zapamiętywanie pozycji przeglądania i odtwarzania, skojarzenia plików, program do edycji dla każdego typu plików |
| Odtwarzanie | Czynność po zakończeniu odtwarzania, krok przewijania, funkcje kółka i kliknięcia myszy, jasność i kontrast, dekodowanie sprzętowe, usuwanie przeplotu |
| Dźwięk | Urządzenie wyjściowe, dziesięciopasmowy korektor, balans, wzmocnienie głosu, wyrównywanie głośności, maksymalna głośność (do 200%), bank dźwięków MIDI |
| Napisy | Preferowany język; czcionka, rozmiar, kolor, kontur i tło; położenie |
| Obrazy | Rozmiar początkowy, funkcja kółka myszy, tło obszarów przezroczystych, zachowanie krawędzi pikseli przy powiększaniu, czas wyświetlania obrazu w pokazie slajdów |
| Dokumenty i książki elektroniczne | Układ stron i kolor strony; czcionka, odstępy między wierszami i marginesy książek elektronicznych; kolorowanie składni i numery wierszy kodu |
| Skróty klawiaturowe | Większość skrótów klawiaturowych można dostosować; w razie konfliktu wyświetlana jest funkcja, do której skrót jest już przypisany |

Ustawienia, historia i raporty o awariach są przechowywane w folderze `%LOCALAPPDATA%\Ariadne`. Ustawienia domyślne można przywrócić jednym kliknięciem.

Poza sprawdzaniem aktualizacji Ariadne nie korzysta z sieci. Aktualizacje są sprawdzane najwyżej raz dziennie: program pyta GitHuba tylko o numer najnowszej wersji i nie wysyła plików ani danych o użytkowaniu. Można to wyłączyć na karcie „O programie”.

### Język

Interfejs jest dostępny w 20 językach: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা i العربية.

Domyślnie używany jest język wyświetlania systemu Windows, a jeśli nie jest on obsługiwany, język angielski. Aby go zmienić, użyj opcji „Język” na karcie „Ogólne”. Zmiana zaczyna obowiązywać natychmiast. Preferowany język napisów jest domyślnie zgodny z językiem interfejsu, ale można go też ustawić osobno.

Teksty interfejsu i pliki README w językach innych niż chiński uproszczony zostały przetłumaczone przez AI i nie zostały jeszcze sprawdzone przez rodzimych użytkowników tych języków. Jeśli znajdziesz błąd, [zgłoś go](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) lub [popraw tłumaczenie bezpośrednio](../CONTRIBUTING.md#翻译) (przewodnik w języku chińskim).

### Skojarzenia plików

Aby ustawić program Ariadne jako aplikację domyślną do otwierania plików:

1. Włącz opcję „Rejestruj skojarzenia plików” na karcie „Ogólne”.
2. Kliknij kategorię, na przykład wideo lub obrazy, a następnie włącz wszystkie formaty, wyłącz wszystkie formaty albo wybierz te, które mają zostać skojarzone.
3. Kliknij przycisk „Otwórz Ustawienia systemu Windows…” i w Ustawieniach systemu Windows wybierz program Ariadne dla odpowiednich formatów. Aplikacje domyślne może wskazać tylko użytkownik w Ustawieniach systemu Windows.

Ta funkcja jest domyślnie wyłączona. Po jej włączeniu informacje rejestracyjne są dodawane tylko do rejestru bieżącego użytkownika (`HKEY_CURRENT_USER`), a wpisy innych programów nie są modyfikowane. Po jej wyłączeniu wszystkie dodane informacje są usuwane. Jeśli plik `ariadne.exe` został przeniesiony, wystarczy uruchomić go raz, aby zaktualizować te informacje. Przed usunięciem programu wyłącz tę funkcję.

## Kompilacja

Program Ariadne jest na wczesnym etapie rozwoju. Instalator nie jest jeszcze dostępny, a testy przeprowadzono dotychczas tylko w 64-bitowym systemie Windows 11.

1. Zainstaluj narzędzia języka [Rust](https://rustup.rs). Wymagana wersja jest określona w pliku `rust-toolchain.toml` i zostanie zainstalowana automatycznie podczas pierwszej kompilacji.
2. Zainstaluj pakiet [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) i zaznacz pozycję „Programowanie aplikacji klasycznych w języku C++”.
3. Skompiluj program:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Wynikiem kompilacji jest plik `target\dist\ariadne.exe`. Pierwsza kompilacja obejmuje ponad pięćset zależności i trwa kilka minut. Podczas prac programistycznych można pominąć opcję `--profile dist`, aby skrócić czas kompilacji. Utworzony w ten sposób program działa nieco wolniej i znajduje się w folderze `target\debug`.

Aby wyświetlać pliki EPS, PS i starsze pliki AI, należy skompilować także program Ghostscript, co zajmuje około trzech minut. Poniższy skrypt pobiera kod źródłowy z oficjalnej witryny i umieszcza wynik kompilacji w folderze z plikiem `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> Jeśli podczas konsolidacji wystąpi błąd `LNK1104`, przyczyną jest zwykle zbyt długa ścieżka folderu. Użyj krótszej ścieżki, na przykład `C:\src`.

Przed rozpoczęciem pracy nad projektem przeczytaj [przewodnik dla współtwórców](../CONTRIBUTING.md) (w języku chińskim).

## Nazwa i ikona

W mitologii greckiej Ariadna (Ariadne) dała Tezeuszowi kłębek nici, który pomógł mu wydostać się z labiryntu. Ikona również składa się z jednej nici: jej wzniesienia i spadki to zarazem pasmo górskie i fala dźwiękowa, dalej nić przechodzi w wiersze tekstu, a u góry widnieje słońce.

## Związek z programem Specular

Dekodowanie, silnik odtwarzania i dekodowanie sprzętowe w programie Ariadne pochodzą z projektu [Specular](https://github.com/amazynk/specular), czyli programu do przeglądania plików obsługującego ponad czterysta formatów. Interfejs, sposób obsługi oraz strony takie jak MIDI i tekst utworu zostały opracowane od nowa i znajdują się w folderze [`app/ariadne`](../app/ariadne). Autorom programu Specular należą się podziękowania.

To repozytorium zachowuje cały kod i historię zatwierdzeń programu Specular, aby umożliwić scalanie późniejszych aktualizacji. `docs/`, `HACKING.md` i `CHANGELOG.md` to dokumenty programu Specular i nie dotyczą programu Ariadne. Ariadne nie jest oficjalnym projektem Specular. [Zgłaszaj problemy w tym repozytorium](https://github.com/matsuokajuri/Ariadne/issues), a nie autorom programu Specular.

## Licencja

Własny kod programu Ariadne (folder `app`) i skompilowany program są objęte licencją [GPL-3.0](../LICENSE). Części pochodzące z programu Specular pozostają objęte licencją [MIT](../LICENSE-MIT).

Wykorzystane prace innych autorów:

| | Przeznaczenie | Licencja |
|---|---|---|
| [Slint](https://slint.dev) | Interfejs | GPL-3.0 |
| Dekodery i demultipleksery z pakietu [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD oraz formaty audio i wideo nieobsługiwane przez program Specular | LGPL-2.1 lub nowsza; kod źródłowy i zmiany w folderze [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, starsze pliki AI | AGPL-3.0; [oficjalny kod źródłowy](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [zmiany wprowadzone w tym projekcie](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Nazwy geograficzne z bazy [GeoNames](https://www.geonames.org) | Ustalanie miejsca wykonania zdjęcia w trybie offline na podstawie współrzędnych | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Brzmienia instrumentów MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Ponad czterysta bibliotek zawartych w programie oraz pełne teksty ich licencji wymieniono w pliku [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (w języku chińskim, teksty licencji w oryginale).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
