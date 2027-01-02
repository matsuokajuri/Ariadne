<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · **Deutsch** · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Bilder und Dokumente ansehen, Videos und Musik wiedergeben – alles in einem Fenster**

Ein in Rust geschriebener Medienplayer und Dateibetrachter für Windows mit einer eigenen Benutzeroberfläche für jeden Dateityp.

[![Automatische Prüfungen](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Unterstützt Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Lizenz GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Unterstützte Formate](#unterstützte-formate) · [Tastenkombinationen](#tastenkombinationen) · [Einstellungen](#einstellungen) · [Kompilieren](#kompilieren) · [Verhältnis zu Specular](#verhältnis-zu-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne bei der Wiedergabe eines Videos: ein See und ferne Berge in der Abenddämmerung; Untertitel, Fortschrittsleiste und Schaltflächen sind über dem Bild eingeblendet" width="880"></picture>

<sub>Die Bilder, Untertitel, Musiktitel und Dokumente in den Screenshots wurden zu Demonstrationszwecken erstellt. Mit Ausnahme der Einstellungen zeigen die Screenshots die englische Benutzeroberfläche.</sub>

</div>

## Eine Benutzeroberfläche für jeden Dateityp

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Folien: links Miniaturansichten, in der Mitte ein See bei Sonnenuntergang, darunter die Vortragsnotizen, rechts oben die Schaltfläche „Diashow“"></picture>
<h3>Folien</h3>
Links werden die Miniaturansichten angezeigt, unten die Vortragsnotizen. Klicken Sie auf „Diashow“, um die Präsentation im Vollbild zu starten. Gesteuert wird sie mit der Leertaste, den Pfeiltasten oder einem Presenter.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Dokument: links Miniaturansichten der Seiten, rechts ein PDF mit Illustrationen"></picture>
<h3>PDF und Word</h3>
Dokumente lassen sich mit fortlaufendem Bildlauf, als Einzelseiten oder als Doppelseiten lesen; links stehen Miniaturansichten, Inhalt und Kommentare zur Verfügung. Beim erneuten Öffnen wird die letzte Leseposition wiederhergestellt.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="E-Book: Doppelseitenansicht, die das Fenster ausfüllt"></picture>
<h3>E-Books</h3>
Der Text wird an die Fenstergröße angepasst und bei ausreichender Breite auf zwei Seiten dargestellt. Schriftgröße und Seitenfarbe sind einstellbar; unten werden das aktuelle Kapitel und der Lesefortschritt angezeigt.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabelle: oben der Zellinhalt, vier Zellen markiert, rechts unten Mittelwert und Summe"></picture>
<h3>Tabellen</h3>
Die Navigation zwischen Zellen und der Wechsel zwischen Arbeitsblättern funktionieren wie in Excel. Zeilennummern, Spaltenbuchstaben und fixierte Zeilen bleiben immer sichtbar. Wenn Sie einen Bereich markieren, werden rechts unten Mittelwert und Summe angezeigt.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Bild: ein See in der Abenddämmerung, darunter ein Filmstreifen mit den Fotos aus demselben Ordner"></picture>
<h3>Bilder</h3>
Zoomen Sie mit dem Mausrad, und verschieben Sie das Bild durch Ziehen mit der Maus. Der Filmstreifen am unteren Rand zeigt die Bilder aus demselben Ordner. Bilder lassen sich in der Anzeige drehen und als automatische Diashow wiedergeben. Lange Screenshots beginnen am oberen Rand und lassen sich mit dem Mausrad scrollen.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Zeichnung: Grundriss eines kleinen Hauses, rechts die Liste der Ebenen"></picture>
<h3>Zeichnungen und Karten</h3>
Ebenen lassen sich einzeln ein- und ausschalten, und der Abstand zwischen zwei Punkten kann gemessen werden. Links unten werden die Koordinaten des Mauszeigers angezeigt, bei Karten außerdem eine Maßstabsleiste sowie Breiten- und Längengrad.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Musik: links Cover und Wiedergabeschaltflächen, in der Mitte der synchronisierte Liedtext, rechts die Titelliste"></picture>
<h3>Musik</h3>
Cover, Liedtext und die Titel aus demselben Ordner werden gleichzeitig angezeigt. Der Liedtext läuft synchron zur Wiedergabe mit; ein Klick auf eine Zeile führt zur entsprechenden Stelle. Aufeinanderfolgende Titel werden lückenlos wiedergegeben.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI: links eine Klaviertastatur, in der Mitte nach Stimmen eingefärbte Noten, rechts die Liste der Stimmen"></picture>
<h3>MIDI</h3>
Die Noten werden in einer Pianorolle dargestellt, und die gerade gespielten Tasten sind hervorgehoben. Jede Stimme hat eine eigene Farbe, ist mit dem Namen des Instruments beschriftet und kann einzeln abgeblendet werden.
</td>
</tr>
</table>

Darüber hinaus werden bei Videos die Bedienelemente über dem Bild eingeblendet und verschwinden, sobald die Maus nicht mehr bewegt wird; enthält ein Video Kapitel, können diese links ausgewählt werden. 3D-Modelle lassen sich von Hand oder automatisch drehen. CT- und andere Schichtaufnahmen können Schicht für Schicht betrachtet werden, mit Voreinstellungen wie Lungen- und Knochenfenster. Für Schriftarten ist eine Vorschau mit eigenem Text möglich.

## Funktionen

- **Nur Lesezugriff**: Es gibt keine Funktionen zum Bearbeiten, Konvertieren oder Speichern unter anderem Namen, und in Ihren Ordnern werden keinerlei Dateien angelegt.
- **Im Bearbeitungsprogramm öffnen**: Drücken Sie <kbd>Ctrl</kbd>+<kbd>E</kbd>, oder klicken Sie in der Titelleiste auf die Schaltfläche zum Bearbeiten, um die aktuelle Datei in einem installierten Bearbeitungsprogramm zu öffnen. Nach dem Speichern in diesem Programm wird der geänderte Inhalt automatisch angezeigt, und die aktuelle Position bleibt erhalten. In den Einstellungen kann für jeden Dateityp ein Bearbeitungsprogramm festgelegt werden.
- **Automatische Aktualisierung**: Wenn ein anderes Programm die aktuelle Datei oder ihren Ordner ändert, wird automatisch der neueste Stand angezeigt. Außer bei größeren Dateien können andere Programme eine geöffnete Datei direkt überschreiben.
- **Einheitliche Bedienung**: Die Tastenkombinationen und die Position der Schaltflächen für Dateiwechsel, Vollbild, Zoom und Dateiinformationen sind bei allen Dateitypen gleich. Nur die Werkzeuge dazwischen richten sich nach dem Dateityp.
- **Dateiinformationen**: Mit <kbd>I</kbd> zeigen Sie die Details einer Datei an, zum Beispiel Zeitpunkt, Ort und Gerät der Aufnahme bei einem Foto, den Autor eines Dokuments oder die Codierung eines Videos.
- **Suchen und Kopieren**: In Dokumenten, E-Books und Tabellen kann Text gesucht, markiert und kopiert werden. Links lassen sich öffnen, und anschließend können Sie zur vorherigen Position zurückkehren.
- **Bildschirmsprachausgabe**: Die Oberfläche und die Inhalte von Dokumenten, E-Books und Tabellen werden über die Windows-Schnittstelle für Barrierefreiheit bereitgestellt, einschließlich Überschriften, Links und Alternativtexten von Bildern. <kbd>F7</kbd> schaltet die Textcursor-Navigation ein; danach lässt sich der Cursor in Dokumenten mit den Pfeiltasten bewegen und Text auswählen.
- **Kommentare und nachverfolgte Änderungen**: Kommentare aus PDF-, Word- und PowerPoint-Dokumenten werden links aufgelistet; ein Klick führt zur jeweiligen Stelle. Bei Dokumenten mit nachverfolgten Änderungen können Sie zwischen „Endgültige Version“ und „Änderungen anzeigen“ wechseln.
- **Kennwortgeschützte Dokumente**: Verschlüsselte PDF- und Office-Dokumente können nach Eingabe des Kennworts angezeigt werden. Kennwörter werden nicht auf den Datenträger geschrieben.
- **Untertitel**: Eingebettete und externe SRT-, ASS- und grafische Blu-ray-Untertitel werden unterstützt; die Textcodierung wird automatisch erkannt. ASS-Untertitel behalten ihre ursprüngliche Position, Farbe und Animation.
- **Songtexte**: Gelesen werden gleichnamige Songtextdateien neben dem Titel und eingebettete Songtexte, unter anderem in den Formaten LRC, TTML, YRC, QRC, LYS, LQE, SRT und ASS. Enthält die Datei Zeitangaben für einzelne Wörter, wird der Text Wort für Wort hervorgehoben; Übersetzung, Aussprache und Lesehilfen können ebenfalls angezeigt werden. Verschlüsselte Songtextdateien können nicht gelesen werden.
- **Textcodierung**: Die Codierung von Textdateien, Tabellen und Webseiten wird automatisch erkannt und kann auch manuell festgelegt werden. Die Auswahl wird für jede Datei gespeichert.
- **Audiospuren und Geschwindigkeit**: Beim Wechsel der Audiospur wird das Bild nicht unterbrochen. Die Wiedergabe ist mit 0,5- bis 3-facher Geschwindigkeit möglich; die Tonhöhe bleibt dabei unverändert.
- **Fortsetzen an der letzten Position**: Bei langen Videos, Hörbüchern, Dokumenten und E-Books wird die Position gespeichert, ebenso die Auswahl von Untertiteln und Audiospur.
- **Hardwaredecodierung**: H.264, HEVC, AV1 und VP9 werden von der Grafikkarte decodiert. Wenn die Grafikkarte ein Format nicht unterstützt, wird automatisch auf Softwaredecodierung umgeschaltet.
- **HDR**: Wenn HDR für den Bildschirm eingeschaltet ist, werden HDR-Fotos und -Videos mit ihrer tatsächlichen Helligkeit angezeigt; andernfalls werden sie anhand des Farbprofils des Bildschirms umgerechnet.
- **RTX-Videohochskalierung**: Wird ein Video vergrößert wiedergegeben, rekonstruiert eine NVIDIA-RTX-Grafikkarte die Details. Standardmäßig ausgeschaltet, in den Einstellungen einschaltbar; HDR-Videos werden nicht verarbeitet.
- **Systemintegration**: Unterstützt werden dunkles und helles Design, der Mica-Hintergrund, Bedienelemente aus Glas, das den Hintergrund bricht, sowie die Andocklayouts der Schaltfläche „Maximieren“ in Windows 11.

## Unterstützte Formate

Die Decodierung übernehmen die Bibliotheken von [Specular](https://github.com/amazynk/specular). Alle Einträge in der Spalte „Getestet“ wurden einzeln überprüft. Die Einträge in der Spalte „Nicht einzeln getestet“ werden unterstützt, wurden aber noch nicht einzeln mit echten Dateien überprüft.

| | Getestet | Nicht einzeln getestet |
|---|---|---|
| **Bilder** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, ältere AI-Dateien, RAW-Dateien von Kameras, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 und G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson und weitere, insgesamt mehr als sechzig<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 und HD (die meisten RMVB-Dateien), Untertitel in TV-Aufzeichnungen, Bink, Smacker, FLA, XFL, Abbilder von DVD, Blu-ray und VCD, Zeitachsen von Videoschnittprojekten (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Wiedergabelisten** | M3U, M3U8, PLS, XSPF (nur lokale Dateien; Netzwerkadressen werden übersprungen) | |
| **Dokumente** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Office-Dokumente** | Word, Excel, PowerPoint (alle Formate seit Word 2.0, Excel 97 und PowerPoint 95, einschließlich XLSB und der XML-Formate von 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Proprietäre Formate von WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Datentabellen** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Webseiten und Code** | HTML, MHTML, Jupyter, JSON, gängige Programmiersprachen, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian Splats, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Zeichnungen und Karten** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Schriftarten** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medizin und Wissenschaft** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Das Layout von Word-, PowerPoint-, RTF-, ODT- und ODP-Dokumenten sowie von Webseiten erstellt der in Windows enthaltene Browser Edge im Hintergrund. Dabei wird nicht auf das Netzwerk zugegriffen; externe Bilder in Webseiten werden daher nicht angezeigt. Auch Formeln in Markdown- und Jupyter-Dateien werden von Edge gesetzt; Formeln mit nicht unterstützten Befehlen werden als Quelltext angezeigt.
- Flash-Animationen, Mermaid-Diagramme und dynamische PDF-Formulare (XFA) werden mit den mitgelieferten Programmen Ruffle, Mermaid und PDF.js im Hintergrund in Edge dargestellt, ebenfalls ohne Netzwerkzugriff. Berechnungsskripte in dynamischen Formularen werden ausgeführt, ändern die Datei aber nie.
- Videoschnittprojekte werden als Zeitachse und Liste der Clips angezeigt, die Medien werden nicht wiedergegeben. Makros und Code in Dokumenten, Notebooks und Modelldateien werden nicht ausgeführt.
- Für WMV und WMA werden die in Windows enthaltenen Decoder verwendet. Unter Windows N muss zuerst das Media Feature Pack von Microsoft installiert werden.
- Schriftarten, die in PDF- oder EPS-Dateien nicht eingebettet sind, werden durch auf dem System installierte Schriftarten ersetzt: vorrangig durch eine Schriftart gleichen Namens, andernfalls durch eine ähnliche, die nach Schriftsystem und Schriftbild ausgewählt wird. Dies gilt auch für vertikalen Text.
- Ist eine PDF-, EPUB-, MOBI-, AZW3-, WebP- oder Office-Datei unvollständig, etwa nach einem abgebrochenen Download, werden die vorhandenen Inhalte mit einem Hinweis auf die fehlenden Teile angezeigt. Reicht der vorhandene Teil für eine Anzeige nicht aus, kann die Datei nicht geöffnet werden.
- Mit einem Zertifikat verschlüsselte PDF-Dateien lassen sich öffnen, wenn sich das passende Zertifikat im Windows-Zertifikatspeicher befindet und sein privater Schlüssel ohne PIN-Eingabe verwendet werden kann.
- EPS-, PS- und ältere AI-Dateien werden im Hintergrund von [Ghostscript](https://www.ghostscript.com) gerendert. Dieses Programm hat keinen Zugriff auf Ihre übrigen Dateien und [muss separat kompiliert werden](#kompilieren).
- 3D-Volumenkörper in DWG-Dateien werden als Drahtmodelle dargestellt. Bei Excel-Formeln werden die in der Datei gespeicherten Ergebnisse angezeigt.
- Von SolidWorks-, Inventor-, CATIA-, Revit-, 3ds-Max-, InDesign- und Adobe-XD-Dateien wird nur die eingebettete Vorschau angezeigt.

Für RealVideo 8–10 und HD, die von den meisten RMVB-Dateien verwendeten Codierungen, sind keine echten Filme öffentlich verfügbar. Bisher wurde die Decodierung nur anhand synthetischer Daten Bild für Bild mit FFmpeg verglichen; die Ergebnisse waren identisch. Auch für Dolby Vision Profile 5 sind keine echten Filme öffentlich verfügbar. Wenn sich eine Datei nicht wiedergeben lässt, [melden Sie dies bitte](https://github.com/matsuokajuri/Ariadne/issues).

**Noch nicht unterstützt**:

- Dateien mit Kopierschutz (DRM) sowie durch die Microsoft-Rechteverwaltung geschützte Office-Dokumente.
- BRAW von Blackmagic, R3D von RED sowie ECW- und MrSID-Karten: Die Lizenzbedingungen lassen die Unterstützung nicht zu.
- Formulare, Berichte, Makros und Module in Access-Datenbanken sowie Kartendiagramme in Office-Dokumenten.
- AVS2-Videos mit Halbbildcodierung und AVS3-Videos der Phase 2.

Wenn der Inhalt einer Datei nicht vollständig gelesen werden konnte (zum Beispiel, weil nur eine Vorschau vorhanden ist, Schriftarten fehlen oder einige Formen nicht angezeigt werden), erscheint neben dem Dateinamen die Kennzeichnung „Inhalt unvollständig“. Zeigen Sie mit der Maus darauf, um den Grund anzuzeigen. Die Unterstützung von Archivdateien ist nicht geplant.

## Tastenkombinationen

| Tastenkombinationen | Funktion |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Vorherige, nächste Datei; bei Bildern, Videos und Musik auch <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> oder <kbd>F11</kbd> · <kbd>Esc</kbd> | Vollbild · Vollbild beenden |
| <kbd>F5</kbd> | Folien, Dokumente und Bilder als Diashow anzeigen |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · an Fenster anpassen · Originalgröße |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Inhalt und Miniaturansichten (bei Bildern der Filmstreifen am unteren Rand) · Ebenen, Stimmen und Ansichten · Dateiinformationen |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Suchen · nächster Treffer; mit gedrückter <kbd>Shift</kbd>-Taste vorheriger Treffer |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Markierten Text, markierte Zellen oder das aktuelle Bild kopieren · alles markieren |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Gehe zu Seite, in Textdateien zu Zeile |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Zur Position vor dem Öffnen eines Links zurückkehren |
| Seitentasten der Maus | Zurück zur Stelle vor dem Öffnen eines Links, sonst vorherige Datei · nächste Datei |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Textcursor-Navigation · Kontextmenü |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Aktuelle Datei im Bearbeitungsprogramm öffnen |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Ordner der aktuellen Datei öffnen |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Eine oder mehrere Dateien öffnen; Dateien können auch in das Fenster gezogen werden |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Einstellungen |

Die übrigen Tasten dienen der Navigation innerhalb einer Datei; ihre Funktion richtet sich nach dem Dateityp:

| Tastenkombinationen | Video und Musik | Dokumente, Folien und E-Books | Tabellen | Bilder |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | 5 Sekunden zurück, vor | Vorherige, nächste Seite | Eine Zelle nach links, rechts | Vorheriges, nächstes Bild |
| <kbd>↑</kbd> <kbd>↓</kbd> | Lautstärke | Nach oben, unten scrollen | Eine Zelle nach oben, unten | Zoom |
| <kbd>Leertaste</kbd> | Wiedergabe/Pause | Eine Bildschirmseite nach unten | Eine Bildschirmseite nach unten | Wiedergabe/Pause der Animation |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Vorherige, nächste Datei | Eine Bildschirmseite nach oben, unten | Eine Bildschirmseite nach oben, unten | Vorherige, nächste Datei |
| <kbd>Home</kbd> <kbd>End</kbd> | Wiedergabe von Anfang an, letzte Datei | Anfang, Ende | Zeilenanfang, Zeilenende | Erste, letzte Datei |
| Mausrad | Lautstärke | Scrollen | Scrollen | Zoom |

- Video und Musik: <kbd>M</kbd> schaltet den Ton stumm, <kbd>[</kbd> <kbd>]</kbd> verlangsamen und beschleunigen die Wiedergabe, <kbd>V</kbd> blendet Untertitel ein oder aus, <kbd>Z</kbd> <kbd>X</kbd> zeigen Untertitel früher oder später an, <kbd>A</kbd> wechselt die Audiospur, <kbd>B</kbd> legt nacheinander Anfang und Ende einer Wiederholung A-B fest und hebt sie beim dritten Drücken auf, <kbd>,</kbd> <kbd>.</kbd> wechseln zum vorherigen oder nächsten Einzelbild.
- Diashow: Nummer eingeben und <kbd>Enter</kbd> drücken, um zu dieser Folie zu wechseln, <kbd>B</kbd> zeigt einen schwarzen, <kbd>W</kbd> einen weißen Bildschirm.
- Medientasten: Solange Musik oder ein Video geöffnet ist, funktionieren die Medientasten der Tastatur für Wiedergabe/Pause, vorherigen und nächsten Titel auch dann, wenn Ariadne im Hintergrund läuft. Der Medienbereich des Systems und der Sperrbildschirm zeigen die aktuelle Wiedergabe an. Dies lässt sich in den Einstellungen deaktivieren.
- Bilder, Videos und PDFs: <kbd>R</kbd> dreht um 90 Grad. Bilder, Zeichnungen und Karten: <kbd>D</kbd> dient zum Messen; bei Bildern wird auch die Farbe unter dem Mauszeiger angezeigt. Tabellen und Zeichnungen: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> wechseln zwischen den Registerkarten am unteren Rand. Tabellen: Halten Sie beim Navigieren <kbd>Shift</kbd> gedrückt, um die Markierung zu erweitern.
- Hohe Bilder: Mausrad, <kbd>↑</kbd> <kbd>↓</kbd> und <kbd>PgUp</kbd> <kbd>PgDn</kbd> scrollen. <kbd>1</kbd> passt das Bild an die Breite an, <kbd>0</kbd> zeigt das ganze Bild.
- Bei 3D-Modellen, Zeichnungen und Karten dient das Mausrad zum Zoomen; bei CT- und anderen Schichtaufnahmen wechseln Mausrad und Pfeiltasten von Schicht zu Schicht. Mit gedrückter <kbd>Ctrl</kbd>-Taste wird mit dem Mausrad immer gezoomt.

## Einstellungen

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/de-dark.webp"><img src="../.github/assets/ariadne/settings/de-light.webp" alt="Einstellungen: links Registerkarten wie „Allgemein“, „Wiedergabe“, „Sound“ und „Untertitel“, rechts die Einstellungen für die Darstellung der Untertitel, darüber eine Vorschau auf dem aktuellen Bild" width="880"></picture>

Klicken Sie rechts oben auf die Schaltfläche mit dem Zahnrad, um die Einstellungen zu öffnen. Die meisten Änderungen werden sofort und ohne Bestätigung wirksam. Über das Suchfeld links oben finden Sie einzelne Einstellungen.

| Registerkarte | Wichtigste Einstellungen |
|---|---|
| Allgemein | Sprache der Benutzeroberfläche, Design, Glaseffekt, Animationen der Oberfläche, Fenster immer im Vordergrund, Verhalten beim Öffnen einer weiteren Datei, Sortierung der Dateien, Verlauf der angezeigten Dateien und Wiedergabepositionen, Dateizuordnungen, Bearbeitungsprogramm für jeden Dateityp |
| Wiedergabe | Aktion am Ende der Wiedergabe, Schrittweite beim Vor- und Zurückspringen, Funktionen von Mausrad und Mausklicks, Helligkeit und Kontrast, Hardwaredecodierung, Deinterlacing |
| Sound | Ausgabegerät, Equalizer mit zehn Bändern, Balance, Sprachverstärkung, Lautstärkeangleichung, maximale Lautstärke (bis zu 200 %), MIDI-Soundbank |
| Untertitel | Bevorzugte Sprache; Schriftart, Größe, Farbe, Kontur und Hintergrund; Position |
| Bilder | Anfangsgröße, Funktion des Mausrads, Hintergrund transparenter Bereiche, scharfe Pixelkanten beim Vergrößern, Anzeigedauer der Bilder in der Diashow |
| Dokumente und E-Books | Seitenansicht und Seitenfarbe; Schriftart, Zeilenabstand und Seitenränder von E-Books; Syntaxhervorhebung und Zeilennummern bei Code |
| Tastenkombinationen | Die meisten Tastenkombinationen sind anpassbar; bei einem Konflikt wird die Funktion angezeigt, der die Tastenkombination bereits zugewiesen ist |

Einstellungen, Verlauf und Absturzberichte werden in `%LOCALAPPDATA%\Ariadne` gespeichert. Die Standardeinstellungen lassen sich mit einem Klick wiederherstellen.

Abgesehen von der Suche nach Updates greift Ariadne nicht auf das Netzwerk zu. Die Suche erfolgt höchstens einmal täglich, fragt bei GitHub nur die neueste Versionsnummer ab und sendet weder Dateien noch Nutzungsdaten. Sie lässt sich auf der Registerkarte „Info“ ausschalten.

### Sprache

Die Benutzeroberfläche ist in 20 Sprachen verfügbar: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা und العربية.

Standardmäßig wird die Anzeigesprache von Windows verwendet oder, wenn diese nicht unterstützt wird, Englisch. Um dies zu ändern, wählen Sie auf der Registerkarte „Allgemein“ unter „Sprache“ eine andere Sprache aus; die Änderung wird sofort wirksam. Die bevorzugte Untertitelsprache entspricht standardmäßig der Sprache der Benutzeroberfläche, kann aber auch separat festgelegt werden.

Die Texte der Benutzeroberfläche und die README-Dateien in anderen Sprachen als vereinfachtem Chinesisch wurden mithilfe von KI übersetzt und noch nicht von Muttersprachlern geprüft. Wenn Sie einen Fehler finden, [melden Sie ihn bitte](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml), oder [bearbeiten Sie die Übersetzung direkt](../CONTRIBUTING.md#翻译) (Anleitung auf Chinesisch).

### Dateizuordnungen

So legen Sie Ariadne als Standardprogramm zum Öffnen von Dateien fest:

1. Schalten Sie auf der Registerkarte „Allgemein“ die Option „Dateizuordnungen registrieren“ ein.
2. Klicken Sie auf eine Kategorie wie Video oder Bilder, und aktivieren oder deaktivieren Sie alle Formate, oder wählen Sie die zuzuordnenden Formate einzeln aus.
3. Klicken Sie auf „Windows-Einstellungen öffnen…“, und wählen Sie in den Einstellungen von Windows für die gewünschten Formate Ariadne aus. Standardprogramme können nur dort und nur vom Benutzer selbst festgelegt werden.

Diese Funktion ist standardmäßig ausgeschaltet. Beim Einschalten werden Einträge ausschließlich im Bereich des aktuellen Benutzers in der Registrierung (`HKEY_CURRENT_USER`) hinzugefügt; Einträge anderer Programme werden nicht geändert. Beim Ausschalten werden alle Einträge wieder entfernt. Wenn `ariadne.exe` verschoben wurde, starten Sie das Programm einmal, um die Einträge zu aktualisieren. Schalten Sie diese Funktion aus, bevor Sie das Programm löschen.

## Kompilieren

Ariadne befindet sich in einem frühen Entwicklungsstadium. Ein Installationsprogramm ist noch nicht verfügbar, und getestet wurde bisher nur unter Windows 11 (64 Bit).

1. Installieren Sie [Rust](https://rustup.rs). Die erforderliche Version ist in `rust-toolchain.toml` festgelegt und wird beim ersten Kompilieren automatisch installiert.
2. Installieren Sie die [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/), und wählen Sie „Desktopentwicklung mit C++“ aus.
3. Kompilieren Sie das Programm:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Das Ergebnis ist `target\dist\ariadne.exe`. Das erste Kompilieren umfasst mehr als fünfhundert Abhängigkeiten und dauert einige Minuten. Während der Entwicklung kann `--profile dist` weggelassen werden, um die Kompilierzeit zu verkürzen; das so erstellte Programm läuft etwas langsamer und befindet sich in `target\debug`.

Um EPS-, PS- und ältere AI-Dateien anzuzeigen, muss zusätzlich Ghostscript kompiliert werden, was etwa drei Minuten dauert. Das folgende Skript lädt den Quellcode von der offiziellen Website herunter und legt das Ergebnis im Ordner von `ariadne.exe` ab:

```powershell
pwsh app/ghostscript.ps1
```

> Wenn beim Linken der Fehler `LNK1104` auftritt, ist in der Regel der Ordnerpfad zu lang. Verwenden Sie einen kürzeren Pfad, zum Beispiel `C:\src`.

Bitte lesen Sie den [Leitfaden für Beiträge](../CONTRIBUTING.md) (auf Chinesisch), bevor Sie zum Projekt beitragen.

## Name und Symbol

In der griechischen Mythologie gab Ariadne Theseus ein Garnknäuel, mit dessen Hilfe er aus dem Labyrinth herausfand. Auch das Symbol besteht aus einem einzigen Faden: Sein Auf und Ab ist Gebirgszug und Schallwelle zugleich, danach geht er in Textzeilen über, und darüber steht eine Sonne.

## Verhältnis zu Specular

Die Decodierung, die Wiedergabe-Engine und die Hardwaredecodierung von Ariadne stammen aus [Specular](https://github.com/amazynk/specular), einem Dateibetrachter, der mehr als vierhundert Formate unterstützt. Die Benutzeroberfläche, die Bedienung sowie Seiten wie MIDI und Liedtext wurden neu entwickelt und befinden sich in [`app/ariadne`](../app/ariadne). Vielen Dank an die Autoren von Specular.

Dieses Repository enthält weiterhin den gesamten Code und Commit-Verlauf von Specular, damit spätere Aktualisierungen übernommen werden können. `docs/`, `HACKING.md` und `CHANGELOG.md` sind Dokumente von Specular und beziehen sich nicht auf Ariadne. Ariadne ist kein offizielles Projekt von Specular. Bitte [melden Sie Probleme in diesem Repository](https://github.com/matsuokajuri/Ariadne/issues) und nicht bei Specular.

## Lizenz

Der eigene Code von Ariadne (Ordner `app`) und das kompilierte Programm stehen unter der Lizenz [GPL-3.0](../LICENSE). Die Teile aus Specular stehen weiterhin unter der Lizenz [MIT](../LICENSE-MIT).

Verwendete Werke Dritter:

| | Zweck | Lizenz |
|---|---|---|
| [Slint](https://slint.dev) | Benutzeroberfläche | GPL-3.0 |
| Decoder und Demuxer von [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD sowie Audio- und Videoformate, die Specular nicht unterstützt | LGPL-2.1 oder höher; Quellcode und Änderungen in [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, ältere AI-Dateien | AGPL-3.0; [offizieller Quellcode](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [Änderungen in diesem Projekt](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Ortsnamen von [GeoNames](https://www.geonames.org) | Offline-Ermittlung des Aufnahmeorts anhand der Koordinaten eines Fotos | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Instrumentenklänge für MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Die mehr als vierhundert im Programm enthaltenen Bibliotheken und die vollständigen Texte ihrer Lizenzen sind in [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) aufgeführt (auf Chinesisch; Lizenztexte im Original).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
