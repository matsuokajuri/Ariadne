<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · **Italiano** · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Visualizzare immagini e documenti e riprodurre video e musica in un’unica finestra**

Lettore multimediale e visualizzatore di file per Windows, scritto in Rust, con un’interfaccia dedicata a ogni tipo di file.

[![Controlli automatici](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Compatibile con Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Licenza GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Formati supportati](#formati-supportati) · [Scelte rapide](#scelte-rapide) · [Impostazioni](#impostazioni) · [Compilazione](#compilazione) · [Rapporto con Specular](#rapporto-con-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne durante la riproduzione di un video: un lago e montagne lontane al crepuscolo, con il sottotitolo, la barra di avanzamento e i pulsanti visualizzati sull’immagine" width="880"></picture>

<sub>Le immagini, i sottotitoli, i brani e i documenti visibili nelle schermate sono stati creati a scopo dimostrativo. Ad eccezione della pagina delle impostazioni, le schermate mostrano l’interfaccia in inglese.</sub>

</div>

## Un’interfaccia per ogni tipo di file

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Diapositive: a sinistra le miniature, al centro un lago al tramonto, in basso le note del relatore, in alto a destra il pulsante “Presentazione”"></picture>
<h3>Diapositive</h3>
Le miniature sono visualizzate a sinistra, le note del relatore in basso. Fare clic su “Presentazione” per avviare la presentazione a schermo intero, da controllare con la barra spaziatrice, i tasti di direzione o un telecomando per presentazioni.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Documento: a sinistra le miniature delle pagine, a destra un PDF con illustrazioni"></picture>
<h3>PDF e Word</h3>
I documenti si possono leggere con scorrimento continuo, a pagina singola o a due pagine; a sinistra sono disponibili le miniature, il sommario e i commenti. Alla riapertura viene ripristinata l’ultima posizione di lettura.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="E-book: visualizzazione a due pagine che riempie la finestra"></picture>
<h3>E-book</h3>
Il testo viene reimpaginato in base alle dimensioni della finestra, su due pagine quando la larghezza è sufficiente. È possibile regolare la dimensione del carattere e il colore della pagina; in basso sono indicati il capitolo corrente e l’avanzamento della lettura.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabella: in alto il contenuto della cella, quattro celle selezionate, in basso a destra la media e la somma"></picture>
<h3>Tabelle</h3>
Lo spostamento tra le celle e tra i fogli di lavoro funziona come in Excel; i numeri di riga, le lettere di colonna e le righe bloccate restano sempre visibili. Quando si seleziona un intervallo, in basso a destra vengono visualizzate la media e la somma.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Immagine: un lago al crepuscolo; in basso, la sequenza immagini con le foto della stessa cartella"></picture>
<h3>Immagini</h3>
La rotellina del mouse regola lo zoom, il trascinamento sposta l’immagine. La sequenza immagini in basso mostra le immagini della stessa cartella. È possibile ruotare la visualizzazione e avviare una presentazione automatica. Gli screenshot lunghi partono dall’alto e scorrono con la rotellina.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Disegno: la planimetria di una piccola casa, con l’elenco dei livelli a destra"></picture>
<h3>Disegni e mappe</h3>
È possibile attivare o disattivare i singoli livelli e misurare la distanza tra due punti; in basso a sinistra sono riportate le coordinate del puntatore del mouse. Le mappe dispongono di una barra della scala e indicano latitudine e longitudine.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Interfaccia per la musica: a sinistra la copertina e i pulsanti di riproduzione, al centro il testo sincronizzato del brano, a destra l’elenco dei brani"></picture>
<h3>Musica</h3>
La copertina, il testo del brano e gli altri brani della stessa cartella sono visualizzati insieme. Il testo scorre in sincronia con la riproduzione; facendo clic su un verso si passa al punto corrispondente. I brani consecutivi vengono riprodotti senza interruzioni.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="Interfaccia MIDI: a sinistra una tastiera di pianoforte, al centro le note colorate in base alla parte, a destra l’elenco delle parti"></picture>
<h3>MIDI</h3>
Le note sono visualizzate su un piano roll e i tasti suonati vengono evidenziati. Ogni parte ha un proprio colore, riporta il nome dello strumento e può essere attenuata singolarmente.
</td>
</tr>
</table>

Inoltre, i controlli video sono visualizzati sull’immagine e scompaiono quando il mouse è fermo; nei video suddivisi in capitoli, il capitolo può essere scelto a sinistra. I modelli 3D possono essere ruotati manualmente o automaticamente. Le scansioni TC e le altre tomografie si possono esaminare strato per strato, con preimpostazioni come la finestra polmonare e quella ossea. I tipi di carattere possono essere visualizzati in anteprima con un testo a scelta.

## Funzionalità

- **Sola lettura**: non sono previste funzioni di modifica, conversione o salvataggio con nome e nelle cartelle dell’utente non viene mai creato alcun file.
- **Apertura in un programma di modifica**: premere <kbd>Ctrl</kbd>+<kbd>E</kbd> o fare clic sul pulsante “Modifica” nella barra del titolo per aprire il file corrente in un programma di modifica installato. Dopo il salvataggio in tale programma, il nuovo contenuto viene visualizzato automaticamente e la posizione corrente viene mantenuta. Nelle impostazioni è possibile specificare un programma di modifica per ogni tipo di file.
- **Aggiornamento automatico**: quando un altro programma modifica il file corrente o la relativa cartella, viene visualizzato automaticamente il contenuto più recente. Tranne che per i file di grandi dimensioni, gli altri programmi possono sovrascrivere un file mentre è aperto.
- **Uso uniforme**: le scelte rapide e la posizione dei pulsanti per cambiare file, passare a schermo intero, regolare lo zoom e visualizzare le informazioni sono le stesse per tutti i tipi di file. Solo gli strumenti al centro cambiano in base al tipo di file.
- **Informazioni sul file**: premere <kbd>I</kbd> per visualizzare i dettagli del file, ad esempio la data, il luogo e il dispositivo di acquisizione di una foto, l’autore di un documento o il codec di un video.
- **Ricerca e copia**: nei documenti, negli e-book e nelle tabelle è possibile cercare, selezionare e copiare il testo. È inoltre possibile aprire i collegamenti e tornare poi alla posizione precedente.
- **Utilità per la lettura dello schermo**: l’interfaccia e il contenuto di documenti, e-book e tabelle sono disponibili tramite l’interfaccia di accessibilità di Windows, inclusi titoli, collegamenti e testo alternativo delle immagini. Premere <kbd>F7</kbd> per attivare la navigazione con cursore, quindi usare i tasti di direzione per spostare il cursore e selezionare il testo nei documenti.
- **Commenti e revisioni**: i commenti dei documenti PDF, Word e PowerPoint sono elencati a sinistra; facendo clic su un commento si passa al punto corrispondente. Nei documenti con revisioni è possibile alternare “Versione finale” e “Mostra revisioni”.
- **Documenti protetti da password**: i documenti PDF e Office crittografati vengono visualizzati dopo l’immissione della password. Le password non vengono scritte su disco.
- **Sottotitoli**: sono supportati i sottotitoli SRT, ASS e grafici Blu-ray, incorporati o esterni; la codifica del testo viene rilevata automaticamente. I sottotitoli ASS mantengono la posizione, i colori e le animazioni originali.
- **Testi dei brani**: vengono letti i file di testo con lo stesso nome del brano e i testi incorporati, in formati come LRC, TTML, YRC, QRC, LYS, LQE, SRT e ASS. Se il file contiene i tempi delle singole parole, il testo viene mostrato parola per parola; si possono visualizzare anche la traduzione, la pronuncia e le guide alla lettura. I file di testo crittografati non possono essere letti.
- **Codifica del testo**: la codifica di file di testo, tabelle e pagine Web viene rilevata automaticamente e può anche essere impostata manualmente. La scelta viene memorizzata per ogni file.
- **Tracce audio e velocità**: il cambio di traccia audio non interrompe l’immagine. La velocità di riproduzione va da 0,5× a 3×, senza variazioni di tonalità.
- **Ripresa dall’ultima posizione**: vengono memorizzati la posizione nei video lunghi, negli audiolibri, nei documenti e negli e-book, nonché i sottotitoli e la traccia audio selezionati.
- **Decodifica hardware**: H.264, HEVC, AV1 e VP9 vengono decodificati dalla scheda video; se la scheda non li supporta, si passa automaticamente alla decodifica software.
- **HDR**: se l’HDR è attivo sullo schermo, le foto e i video HDR vengono visualizzati con la luminosità effettiva; in caso contrario, vengono convertiti in base al profilo colore dello schermo.
- **Super risoluzione video RTX**: quando un video viene ingrandito, una scheda grafica NVIDIA RTX ne ricostruisce i dettagli. Disattivata per impostazione predefinita, si attiva nelle impostazioni; i video HDR non vengono elaborati.
- **Integrazione nel sistema**: sono supportati i temi scuro e chiaro, lo sfondo Mica, i controlli in vetro che rifrangono lo sfondo e i layout di ancoraggio del pulsante di ingrandimento di Windows 11.

## Formati supportati

La decodifica è affidata alle librerie di [Specular](https://github.com/amazynk/specular). Tutte le voci della colonna “Testati” sono state verificate una per una; quelle della colonna “Non testati singolarmente” sono supportate, ma non sono ancora state verificate una per una con file reali.

| | Testati | Non testati singolarmente |
|---|---|---|
| **Immagini** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, file AI meno recenti, RAW delle fotocamere, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 e G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson e altri, per un totale di oltre sessanta<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 e HD (la maggior parte dei file RMVB), sottotitoli nelle registrazioni TV, Bink, Smacker, FLA, XFL, immagini di DVD, Blu-ray e VCD, sequenze di progetti di montaggio video (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Playlist** | M3U, M3U8, PLS, XSPF (solo file locali; gli indirizzi di rete vengono ignorati) | |
| **Documenti** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Documenti Office** | Word, Excel, PowerPoint (tutti i formati da Word 2.0, Excel 97 e PowerPoint 95 in poi, compresi XLSB e i formati XML del 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Formati proprietari di WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tabelle di dati** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Pagine Web e codice** | HTML, MHTML, Jupyter, JSON, linguaggi di programmazione comuni, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splatting, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Disegni e mappe** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Tipi di carattere** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medicina e scienza** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- L’impaginazione dei file Word, PowerPoint, RTF, ODT e ODP e delle pagine Web viene eseguita in background dal browser Edge incluso in Windows. Durante questa operazione non viene effettuato alcun accesso alla rete, pertanto le immagini esterne delle pagine Web non vengono visualizzate. Anche le formule nei file Markdown e Jupyter vengono impaginate da Edge; quelle con comandi non supportati vengono visualizzate come testo originale.
- Le animazioni Flash, i diagrammi Mermaid e i moduli PDF dinamici (XFA) vengono visualizzati da Ruffle, Mermaid e PDF.js, inclusi nel programma, che vengono eseguiti in background in Edge, anch’essi senza accesso alla rete. Gli script di calcolo dei moduli dinamici vengono eseguiti, ma non modificano mai il file.
- I progetti di montaggio video vengono mostrati come sequenza temporale ed elenco di clip, senza riprodurre i file multimediali. Le macro e il codice di documenti, notebook e file di modelli non vengono eseguiti.
- Per WMV e WMA vengono usati i decodificatori inclusi in Windows. Nelle edizioni N di Windows è necessario installare prima il Media Feature Pack di Microsoft.
- I tipi di carattere non incorporati nei file PDF ed EPS vengono sostituiti con quelli installati nel sistema: se disponibile, viene usato un tipo di carattere con lo stesso nome; altrimenti ne viene scelto uno simile in base al sistema di scrittura e all’aspetto. Ciò vale anche per il testo verticale.
- Se un file PDF, EPUB, MOBI, AZW3, WebP o Office è incompleto, ad esempio dopo un download interrotto, viene visualizzato il contenuto presente con l’indicazione di ciò che manca. Se la parte disponibile non è sufficiente per la visualizzazione, il file non può essere aperto.
- Per aprire un PDF crittografato con un certificato, il certificato corrispondente deve trovarsi nell’archivio certificati di Windows e la relativa chiave privata deve essere utilizzabile senza immettere un PIN.
- Il rendering dei file EPS e PS e dei file AI meno recenti viene eseguito in background da [Ghostscript](https://www.ghostscript.com), che non ha accesso agli altri file dell’utente e [deve essere compilato separatamente](#compilazione).
- I solidi 3D nei file DWG sono visualizzati in wireframe. Per le formule di Excel vengono mostrati i risultati salvati nel file.
- Dei file di SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign e Adobe XD viene mostrata solo l’anteprima incorporata.

Per RealVideo 8–10 e HD, le codifiche usate dalla maggior parte dei file RMVB, non sono disponibili pubblicamente filmati reali da usare per i test. Finora la decodifica è stata confrontata fotogramma per fotogramma con quella di FFmpeg solo su dati sintetici, con risultati identici. Anche per Dolby Vision Profile 5 non sono disponibili pubblicamente filmati reali. Se un file non viene riprodotto, si prega di [segnalare il problema](https://github.com/matsuokajuri/Ariadne/issues).

**Non ancora supportati**:

- File con protezione del copyright (DRM) e documenti Office protetti da Microsoft Rights Management.
- BRAW di Blackmagic, R3D di RED e mappe ECW e MrSID: le condizioni di licenza non ne consentono il supporto.
- Maschere, report, macro e moduli dei database di Access e grafici mappa dei documenti Office.
- Video AVS2 con codifica per semiquadri e video AVS3 della fase 2.

Quando non è stato possibile leggere tutto il contenuto di un file (ad esempio perché è disponibile solo un’anteprima, mancano tipi di carattere o alcune forme non sono visualizzate), accanto al nome del file compare l’indicazione “Contenuto incompleto”; posizionandovi sopra il puntatore del mouse viene visualizzato il motivo. Il supporto degli archivi compressi non è previsto.

## Scelte rapide

| Scelte rapide | Funzione |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | File precedente, successivo; per immagini, video e musica anche <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> o <kbd>F11</kbd> · <kbd>Esc</kbd> | Schermo intero · uscita da schermo intero |
| <kbd>F5</kbd> | Presentazione di diapositive, documenti e immagini |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · adattamento alla finestra · dimensioni effettive |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Sommario e miniature (per le immagini, sequenza immagini in basso) · livelli, parti e angoli di visualizzazione · informazioni sul file |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Ricerca · risultato successivo; con <kbd>Shift</kbd> premuto, risultato precedente |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copia del testo o delle celle selezionate oppure dell’immagine corrente · selezione di tutto il contenuto |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Vai a una pagina o, nei file di testo, a una riga |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Ritorno alla posizione precedente all’apertura di un collegamento |
| Pulsanti laterali del mouse | Torna alla posizione precedente all’apertura di un link, altrimenti file precedente · file successivo |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Navigazione con cursore · Menu di scelta rapida |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Apertura del file corrente in un programma di modifica |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Apertura del percorso del file corrente |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Apertura di uno o più file; i file possono anche essere trascinati nella finestra |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Impostazioni |

Gli altri tasti servono per spostarsi all’interno di un file e la loro funzione dipende dal tipo di file:

| Scelte rapide | Video e musica | Documenti, diapositive ed e-book | Tabelle | Immagini |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Indietro, avanti di 5 secondi | Pagina precedente, successiva | Una cella a sinistra, a destra | Immagine precedente, successiva |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Scorrimento verso l’alto, verso il basso | Una cella verso l’alto, verso il basso | Zoom |
| <kbd>Spazio</kbd> | Riproduzione/pausa | Una schermata verso il basso | Una schermata verso il basso | Riproduzione/pausa dell’animazione |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | File precedente, successivo | Una schermata verso l’alto, verso il basso | Una schermata verso l’alto, verso il basso | File precedente, successivo |
| <kbd>Home</kbd> <kbd>End</kbd> | Riproduzione dall’inizio, ultimo file | Inizio, fine | Inizio, fine della riga | Primo, ultimo file |
| Rotellina del mouse | Volume | Scorrimento | Scorrimento | Zoom |

- Video e musica: <kbd>M</kbd> disattiva l’audio; <kbd>[</kbd> <kbd>]</kbd> rallentano e accelerano la riproduzione; <kbd>V</kbd> mostra o nasconde i sottotitoli; <kbd>Z</kbd> <kbd>X</kbd> anticipano e ritardano i sottotitoli; <kbd>A</kbd> cambia la traccia audio; <kbd>B</kbd> imposta prima l’inizio e poi la fine della ripetizione A-B e la disattiva alla terza pressione; <kbd>,</kbd> <kbd>.</kbd> passano al fotogramma precedente e successivo.
- Presentazione: digita un numero e premi <kbd>Enter</kbd> per passare a quella diapositiva, <kbd>B</kbd> mostra uno schermo nero, <kbd>W</kbd> uno schermo bianco.
- Tasti multimediali: quando è aperto un brano o un video, i tasti multimediali riproduci/pausa, precedente e successivo della tastiera funzionano anche con Ariadne in background. Il pannello multimediale del sistema e la schermata di blocco mostrano il contenuto in riproduzione. La funzione può essere disattivata nelle impostazioni.
- Immagini, video e PDF: <kbd>R</kbd> ruota di 90 gradi. Immagini, disegni e mappe: <kbd>D</kbd> misura le distanze; nelle immagini mostra anche il colore sotto il puntatore. Tabelle e disegni: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> passano da una scheda all’altra tra quelle in basso. Tabelle: spostandosi con <kbd>Shift</kbd> premuto si estende la selezione.
- Immagini lunghe: la rotellina, <kbd>↑</kbd> <kbd>↓</kbd> e <kbd>PgUp</kbd> <kbd>PgDn</kbd> fanno scorrere l’immagine. <kbd>1</kbd> la adatta alla larghezza, <kbd>0</kbd> la mostra per intero.
- Nei modelli 3D, nei disegni e nelle mappe la rotellina del mouse regola lo zoom; nelle scansioni TC e nelle altre tomografie la rotellina e i tasti di direzione passano da uno strato all’altro. Lo scorrimento con <kbd>Ctrl</kbd> premuto regola sempre lo zoom.

## Impostazioni

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/it-dark.webp"><img src="../.github/assets/ariadne/settings/it-light.webp" alt="Impostazioni: a sinistra le schede, tra cui Generale, Riproduzione, Audio e Sottotitoli; a destra le impostazioni di stile dei sottotitoli, con un’anteprima in alto sull’immagine corrente" width="880"></picture>

Per aprire le impostazioni, fare clic sul pulsante a forma di ingranaggio in alto a destra. La maggior parte delle modifiche ha effetto immediato, senza conferma. La casella di ricerca in alto a sinistra consente di trovare le singole impostazioni.

| Scheda | Impostazioni principali |
|---|---|
| Generale | Lingua dell’interfaccia, tema, effetto vetro, animazioni dell’interfaccia, finestra sempre in primo piano, comportamento all’apertura di un altro file, ordinamento dei file, memorizzazione delle posizioni di visualizzazione e riproduzione, associazioni di file, programma di modifica per ogni tipo di file |
| Riproduzione | Azione al termine della riproduzione, intervallo di avanzamento e riavvolgimento, funzioni della rotellina e del clic del mouse, luminosità e contrasto, decodifica hardware, deinterlacciamento |
| Audio | Dispositivo di output, equalizzatore a dieci bande, bilanciamento, ottimizzazione della voce, livellamento del volume, volume massimo (fino al 200%), banco di suoni MIDI |
| Sottotitoli | Lingua preferita; tipo di carattere, dimensioni, colore, contorno e sfondo; posizione |
| Immagini | Dimensioni iniziali, funzione della rotellina del mouse, sfondo delle aree trasparenti, mantenimento dei bordi dei pixel durante l’ingrandimento, durata di ogni immagine nella presentazione automatica |
| Documenti ed e-book | Disposizione delle pagine e colore della pagina; tipo di carattere, interlinea e margini degli e-book; evidenziazione della sintassi e numeri di riga del codice |
| Scelte rapide | La maggior parte delle scelte rapide è personalizzabile; in caso di conflitto viene indicata la funzione a cui la combinazione è già assegnata |

Le impostazioni, la cronologia e i rapporti di arresto anomalo sono salvati in `%LOCALAPPDATA%\Ariadne`. Le impostazioni predefinite possono essere ripristinate con un clic.

A parte la verifica degli aggiornamenti, Ariadne non accede alla rete. La verifica avviene al massimo una volta al giorno, richiede a GitHub solo il numero dell’ultima versione e non invia file né dati di utilizzo. Può essere disattivata nella scheda “Informazioni su”.

### Lingua

L’interfaccia è disponibile in 20 lingue: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা e العربية.

Per impostazione predefinita viene usata la lingua di visualizzazione di Windows oppure, se questa non è supportata, l’inglese. Per cambiarla, selezionare la “Lingua” desiderata nella scheda “Generale”; la modifica ha effetto immediato. La lingua preferita dei sottotitoli corrisponde inizialmente a quella dell’interfaccia, ma può essere impostata separatamente.

I testi dell’interfaccia e i file README nelle lingue diverse dal cinese semplificato sono stati tradotti dall’AI e non sono ancora stati rivisti da madrelingua. In caso di errori, si prega di [segnalarli](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) o di [correggere direttamente la traduzione](../CONTRIBUTING.md#翻译) (guida in cinese).

### Associazioni di file

Per impostare Ariadne come app predefinita per l’apertura dei file:

1. Attivare “Registra associazioni di file” nella scheda “Generale”.
2. Fare clic su una categoria, ad esempio video o immagini, quindi attivare tutti i formati, disattivarli tutti o scegliere quelli da associare.
3. Fare clic su “Apri Impostazioni di Windows…” e, in Impostazioni di Windows, selezionare Ariadne per i formati desiderati. Le app predefinite possono essere scelte solo dall’utente in Impostazioni di Windows.

Questa funzione è disattivata per impostazione predefinita. Quando viene attivata, le informazioni di registrazione vengono aggiunte solo al Registro di sistema dell’utente corrente (`HKEY_CURRENT_USER`), senza modificare le voci di altri programmi; quando viene disattivata, tutte le informazioni aggiunte vengono rimosse. Se `ariadne.exe` è stato spostato, è sufficiente eseguirlo una volta per aggiornare la registrazione. Prima di eliminare il programma, disattivare questa funzione.

## Compilazione

Ariadne è in una fase iniziale di sviluppo. Non è ancora disponibile un programma di installazione e finora i test sono stati eseguiti solo su Windows 11 a 64 bit.

1. Installare [Rust](https://rustup.rs). La versione richiesta è specificata in `rust-toolchain.toml` e viene installata automaticamente durante la prima compilazione.
2. Installare [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) e selezionare “Sviluppo di applicazioni desktop con C++”.
3. Compilare il programma:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Il risultato della compilazione è `target\dist\ariadne.exe`. La prima compilazione comprende oltre cinquecento dipendenze e richiede alcuni minuti. Durante lo sviluppo è possibile omettere `--profile dist` per ridurre i tempi di compilazione; il programma ottenuto è leggermente più lento e si trova in `target\debug`.

Per visualizzare i file EPS e PS e i file AI meno recenti è necessario compilare anche Ghostscript; l’operazione richiede circa tre minuti. Lo script seguente scarica il codice sorgente dal sito Web ufficiale e inserisce il risultato della compilazione nella cartella di `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> Se durante il collegamento si verifica l’errore `LNK1104`, la causa è in genere un percorso di cartella troppo lungo. Usare un percorso più breve, ad esempio `C:\src`.

Prima di contribuire al progetto, leggere la [guida per i collaboratori](../CONTRIBUTING.md) (in cinese).

## Nome e icona

Nella mitologia greca, Arianna (Ariadne) diede a Teseo un gomitolo di filo che lo aiutò a uscire dal labirinto. Anche l’icona è formata da un unico filo: le sue ondulazioni sono al tempo stesso una catena montuosa e un’onda sonora, poi il filo si trasforma in righe di testo, mentre in alto si trova il sole.

## Rapporto con Specular

La decodifica, il motore di riproduzione e la decodifica hardware di Ariadne provengono da [Specular](https://github.com/amazynk/specular), un visualizzatore che supporta oltre quattrocento formati. L’interfaccia, le modalità d’uso e pagine come quelle dedicate ai file MIDI e ai testi dei brani sono state sviluppate ex novo e si trovano in [`app/ariadne`](../app/ariadne). Si ringraziano gli autori di Specular.

Questo repository conserva tutto il codice e la cronologia dei commit di Specular, in modo da poter integrare gli aggiornamenti successivi. `docs/`, `HACKING.md` e `CHANGELOG.md` sono documenti di Specular e non riguardano Ariadne. Ariadne non è un progetto ufficiale di Specular: si prega di [segnalare i problemi in questo repository](https://github.com/matsuokajuri/Ariadne/issues) e non a Specular.

## Licenza

Il codice proprio di Ariadne (cartella `app`) e il programma compilato sono distribuiti con licenza [GPL-3.0](../LICENSE). Le parti provenienti da Specular restano soggette alla licenza [MIT](../LICENSE-MIT).

Opere di terze parti utilizzate:

| | Utilizzo | Licenza |
|---|---|---|
| [Slint](https://slint.dev) | Interfaccia | GPL-3.0 |
| Decodificatori e demultiplexer di [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD e formati audio e video non supportati da Specular | LGPL-2.1 o versione successiva; codice sorgente e modifiche in [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, file AI meno recenti | AGPL-3.0; [codice sorgente ufficiale](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [modifiche apportate in questo progetto](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Nomi geografici di [GeoNames](https://www.geonames.org) | Ricerca offline del luogo di scatto di una foto in base alle coordinate | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Suoni degli strumenti MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Le oltre quattrocento librerie incluse nel programma e i testi completi delle relative licenze sono riportati in [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (in cinese; testi delle licenze in lingua originale).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
