<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · **Français** · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Affichez des images et des documents, lisez des vidéos et de la musique, le tout dans une seule fenêtre**

Lecteur et visionneuse multimédia pour Windows, écrit en Rust, avec une interface dédiée à chaque type de fichier.

[![Vérifications automatiques](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Compatible avec Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Licence GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Formats pris en charge](#formats-pris-en-charge) · [Raccourcis](#raccourcis) · [Paramètres](#paramètres) · [Compilation](#compilation) · [Lien avec Specular](#lien-avec-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne pendant la lecture d’une vidéo : un lac et des montagnes lointaines au crépuscule, avec les sous-titres, la barre de progression et les boutons affichés sur l’image" width="880"></picture>

<sub>Les images, sous-titres, morceaux et documents visibles dans les captures d’écran ont été créés à des fins de démonstration. À l’exception des paramètres, les captures d’écran montrent l’interface en anglais.</sub>

</div>

## Une interface pour chaque type de fichier

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Diapositives : miniatures à gauche, lac au coucher du soleil au centre, notes du présentateur en dessous et bouton « Diaporama » en haut à droite"></picture>
<h3>Diapositives</h3>
Les miniatures s’affichent à gauche et les notes du présentateur en dessous. Cliquez sur « Diaporama » pour lancer la présentation en plein écran, puis contrôlez-la avec la barre d’espace, les touches de direction ou une télécommande de présentation.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Document : miniatures des pages à gauche, PDF illustré à droite"></picture>
<h3>PDF et Word</h3>
Les documents se lisent en défilement continu, page par page ou en double page, avec les miniatures, la table des matières et les commentaires à gauche. À la réouverture d’un document, la dernière position de lecture est rétablie.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="Livre numérique : affichage en double page occupant toute la fenêtre"></picture>
<h3>Livres numériques</h3>
Le texte est mis en page selon la taille de la fenêtre, sur deux pages lorsque la largeur est suffisante. La taille de la police et la couleur des pages sont réglables ; le chapitre en cours et la progression de la lecture sont indiqués en bas.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tableau : contenu de la cellule en haut, quatre cellules sélectionnées, moyenne et somme en bas à droite"></picture>
<h3>Tableaux</h3>
La navigation entre les cellules et le changement de feuille fonctionnent comme dans Excel. Les numéros de ligne, les lettres de colonne et les lignes figées restent toujours visibles. Lorsque vous sélectionnez une plage, sa moyenne et sa somme s’affichent en bas à droite.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Image : un lac au crépuscule, avec en dessous une bande d’images présentant les photos du même dossier"></picture>
<h3>Images</h3>
Zoomez avec la molette de la souris et faites glisser l’image pour la déplacer. La bande d’images en bas présente celles du même dossier. Les images peuvent être pivotées à l’écran et défiler automatiquement en diaporama. Les longues captures d’écran s’affichent à partir du haut et défilent avec la molette.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Plan d’une petite maison, avec la liste des calques à droite"></picture>
<h3>Plans et cartes</h3>
Les calques peuvent être activés ou désactivés séparément, et la distance entre deux points peut être mesurée. Les coordonnées du pointeur de la souris s’affichent en bas à gauche. Pour les cartes, une échelle ainsi que la latitude et la longitude sont également indiquées.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Musique : pochette et boutons de lecture à gauche, paroles synchronisées au centre, liste des morceaux à droite"></picture>
<h3>Musique</h3>
La pochette, les paroles et les morceaux du même dossier s’affichent ensemble. Les paroles défilent au rythme de la lecture ; cliquez sur une ligne pour accéder au passage correspondant. Les morceaux consécutifs s’enchaînent sans interruption.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI : clavier de piano à gauche, notes colorées selon la partie au centre, liste des parties à droite"></picture>
<h3>MIDI</h3>
Les notes s’affichent sur un piano roll, et les touches en train d’être jouées sont mises en évidence. Chaque partie possède sa propre couleur, porte le nom de son instrument et peut être estompée séparément.
</td>
</tr>
</table>

En outre, les commandes vidéo s’affichent sur l’image et se masquent lorsque la souris est immobile, et les chapitres des vidéos qui en comportent peuvent être sélectionnés à gauche ; les modèles 3D peuvent être pivotés manuellement ou automatiquement ; les scanners (CT) et autres images en coupes se parcourent coupe par coupe, avec des préréglages tels que les fenêtres pulmonaire et osseuse ; enfin, les polices peuvent être prévisualisées avec le texte de votre choix.

## Fonctionnalités

- **Lecture seule** : aucune fonction de modification, de conversion ou d’enregistrement sous un autre nom n’est proposée, et aucun fichier n’est jamais créé dans vos dossiers.
- **Ouvrir dans un éditeur** : appuyez sur <kbd>Ctrl</kbd>+<kbd>E</kbd> ou cliquez sur le bouton de modification dans la barre de titre pour ouvrir le fichier actuel dans un éditeur installé. Une fois le fichier enregistré dans l’éditeur, le nouveau contenu s’affiche automatiquement et la position actuelle est conservée. Vous pouvez attribuer un éditeur à chaque type de fichier dans les paramètres.
- **Mise à jour automatique** : lorsqu’un autre programme modifie le fichier actuel ou son dossier, le contenu le plus récent s’affiche automatiquement. Sauf pour les fichiers volumineux, les autres programmes peuvent remplacer un fichier pendant qu’il est ouvert.
- **Utilisation homogène** : les raccourcis et l’emplacement des boutons permettant de changer de fichier, de passer en plein écran, de zoomer et d’afficher les informations sont identiques pour tous les types de fichiers. Seuls les outils situés entre ces boutons varient selon le type.
- **Informations sur le fichier** : appuyez sur <kbd>I</kbd> pour afficher les détails d’un fichier, par exemple la date, le lieu et l’appareil de prise de vue d’une photo, l’auteur d’un document ou l’encodage d’une vidéo.
- **Rechercher et copier** : vous pouvez rechercher, sélectionner et copier du texte dans les documents, les livres numériques et les tableaux. Les liens peuvent être ouverts, et vous pouvez ensuite revenir à la position précédente.
- **Lecteurs d’écran** : l’interface et le contenu des documents, des livres numériques et des tableaux sont accessibles par l’interface d’accessibilité de Windows, y compris les titres, les liens et le texte de remplacement des images. Appuyez sur <kbd>F7</kbd> pour activer la navigation au curseur, puis utilisez les touches de direction pour déplacer le curseur et sélectionner du texte dans les documents.
- **Commentaires et suivi des modifications** : les commentaires des documents PDF, Word et PowerPoint sont répertoriés à gauche ; cliquez sur l’un d’eux pour y accéder. Pour les documents comportant des modifications suivies, vous pouvez basculer entre « Version finale » et « Afficher les modifications ».
- **Documents protégés par mot de passe** : saisissez le mot de passe pour afficher les documents PDF et Office chiffrés. Les mots de passe ne sont pas écrits sur le disque.
- **Sous-titres** : les sous-titres SRT, ASS et graphiques Blu-ray, intégrés ou externes, sont pris en charge, et l’encodage du texte est détecté automatiquement. Les sous-titres ASS conservent leur position, leurs couleurs et leur animation d’origine.
- **Paroles** : les fichiers de paroles portant le même nom que le morceau et les paroles intégrées sont lus, aux formats LRC, TTML, YRC, QRC, LYS, LQE, SRT et ASS notamment. Si le fichier est minuté mot à mot, les paroles s’affichent mot à mot ; la traduction, la prononciation et les annotations de lecture peuvent également être affichées. Les fichiers de paroles chiffrés ne peuvent pas être lus.
- **Encodage du texte** : l’encodage des fichiers texte, des tableaux et des pages web est détecté automatiquement et peut également être défini manuellement. Le choix est conservé pour chaque fichier.
- **Pistes audio et vitesse** : le changement de piste audio n’interrompt pas l’image. La vitesse de lecture est réglable de 0,5× à 3×, sans modification de la hauteur du son.
- **Reprise** : la position dans les vidéos longues, les livres audio, les documents et les livres numériques est mémorisée, de même que les sous-titres et la piste audio sélectionnés.
- **Décodage matériel** : les formats H.264, HEVC, AV1 et VP9 sont décodés par la carte graphique, avec passage automatique au décodage logiciel si celle-ci ne les prend pas en charge.
- **HDR** : lorsque le HDR est activé pour l’écran, les photos et vidéos HDR s’affichent avec leur luminosité réelle ; sinon, elles sont converties selon le profil de couleurs de l’écran.
- **Super-résolution vidéo RTX** : lorsqu’une vidéo est agrandie, une carte graphique NVIDIA RTX en reconstitue les détails. Désactivée par défaut, elle s’active dans les paramètres ; les vidéos HDR ne sont pas traitées.
- **Intégration au système** : les thèmes sombre et clair, l’arrière-plan Mica, les commandes en verre qui réfractent l’arrière-plan et les dispositions d’ancrage du bouton Agrandir de Windows 11 sont pris en charge.

## Formats pris en charge

Le décodage est assuré par les bibliothèques de [Specular](https://github.com/amazynk/specular). Tous les éléments de la colonne « Testé » ont été vérifiés un par un ; ceux de la colonne « Non testé individuellement » sont pris en charge, mais n’ont pas encore été vérifiés un par un avec des fichiers réels.

| | Testé | Non testé individuellement |
|---|---|---|
| **Images** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, anciens fichiers AI, RAW d’appareils photo, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Vidéo** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 et G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson et autres, plus de soixante au total<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 et HD (la plupart des fichiers RMVB), sous-titres des enregistrements de télévision, Bink, Smacker, FLA, XFL, images de DVD, Blu-ray et VCD, montages de projets vidéo (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Listes de lecture** | M3U, M3U8, PLS, XSPF (fichiers locaux uniquement ; les adresses réseau sont ignorées) | |
| **Documents** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Documents bureautiques** | Word, Excel, PowerPoint (tous les formats depuis Word 2.0, Excel 97 et PowerPoint 95, y compris XLSB et les formats XML de 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Formats propriétaires de WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tables de données** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Pages web et code** | HTML, MHTML, Jupyter, JSON, langages de programmation courants, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, splats gaussiens, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Plans et cartes** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Polices** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Médecine et sciences** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- Les documents Word, PowerPoint, RTF, ODT et ODP ainsi que les pages web sont mis en page en arrière-plan par le navigateur Edge inclus dans Windows. Cette opération n’accède pas au réseau ; les images externes des pages web ne sont donc pas affichées. Les formules des fichiers Markdown et Jupyter sont également mises en page par Edge ; celles qui contiennent des commandes non prises en charge sont affichées sous forme de texte source.
- Les animations Flash, les diagrammes Mermaid et les formulaires PDF dynamiques (XFA) sont affichés à l’aide de Ruffle, Mermaid et PDF.js, fournis avec le programme, qui s’exécutent en arrière-plan dans Edge, également sans accès au réseau. Les scripts de calcul des formulaires dynamiques sont exécutés, mais ne modifient jamais le fichier.
- Les projets de montage vidéo sont affichés sous forme de chronologie et de liste de plans, sans lecture des médias. Les macros et le code des documents, des notebooks et des fichiers de modèles ne sont pas exécutés.
- WMV et WMA utilisent les décodeurs inclus dans Windows. Sur les éditions N de Windows, le Media Feature Pack de Microsoft doit d’abord être installé.
- Les polices non incorporées dans un fichier PDF ou EPS sont remplacées par des polices installées sur le système : une police du même nom en priorité, sinon une police similaire choisie selon le système d’écriture et la forme des caractères. Cela s’applique également au texte vertical.
- Si un fichier PDF, EPUB, MOBI, AZW3, WebP ou Office est incomplet, par exemple après un téléchargement interrompu, le contenu disponible est affiché avec une indication des éléments manquants. Si la partie disponible ne suffit pas à afficher quoi que ce soit, le fichier ne peut pas être ouvert.
- Pour ouvrir un PDF chiffré à l’aide d’un certificat, le certificat correspondant doit se trouver dans le magasin de certificats Windows et sa clé privée doit être utilisable sans saisie d’un code PIN.
- Les fichiers EPS et PS ainsi que les anciens fichiers AI sont rendus en arrière-plan par [Ghostscript](https://www.ghostscript.com), qui n’a pas accès à vos autres fichiers et [doit être compilé séparément](#compilation).
- Les solides 3D des fichiers DWG sont affichés en mode filaire. Pour les formules Excel, les résultats enregistrés dans le fichier sont affichés.
- Seul l’aperçu intégré des fichiers SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign et Adobe XD est affiché.

Aucun film réel en RealVideo 8–10 ou HD, les encodages utilisés par la plupart des fichiers RMVB, n’est disponible publiquement pour les tests. Jusqu’à présent, le décodage a seulement été comparé image par image à celui de FFmpeg à l’aide de données synthétiques, avec des résultats identiques. Aucun film réel en Dolby Vision Profile 5 n’est non plus disponible publiquement. Si un fichier ne peut pas être lu, veuillez [signaler le problème](https://github.com/matsuokajuri/Ariadne/issues).

**Pas encore pris en charge** :

- Fichiers protégés contre la copie (DRM) et documents Office protégés par la gestion des droits Microsoft.
- BRAW de Blackmagic, R3D de RED, ainsi que cartes ECW et MrSID : les conditions de licence ne le permettent pas.
- Formulaires, états, macros et modules des bases de données Access, ainsi que graphiques de carte des documents Office.
- Vidéos AVS2 codées par trames et vidéos AVS3 de la phase 2.

Lorsque le contenu d’un fichier n’a pas pu être lu intégralement (par exemple si seul un aperçu est disponible, si des polices manquent ou si certaines formes ne sont pas affichées), la mention « Contenu incomplet » apparaît à côté du nom du fichier ; placez le pointeur dessus pour en connaître la raison. La prise en charge des archives n’est pas prévue.

## Raccourcis

| Raccourcis | Fonction |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Fichier précédent, suivant ; également <kbd>PgUp</kbd> <kbd>PgDn</kbd> pour les images, les vidéos et la musique |
| <kbd>F</kbd> ou <kbd>F11</kbd> · <kbd>Esc</kbd> | Plein écran · quitter le plein écran |
| <kbd>F5</kbd> | Présenter des diapositives, des documents et des images |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · ajuster à la fenêtre · taille réelle |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Table des matières et miniatures (bande d’images en bas pour les images) · calques, parties et vues · informations sur le fichier |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Rechercher · résultat suivant ; avec <kbd>Shift</kbd> enfoncée, résultat précédent |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copier le texte ou les cellules sélectionnés, ou l’image actuelle · tout sélectionner |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Atteindre une page ou, dans les fichiers texte, une ligne |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Revenir à la position précédant l’ouverture d’un lien |
| Boutons latéraux de la souris | Revenir à la position précédant l’ouverture d’un lien, sinon fichier précédent · fichier suivant |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Navigation au curseur · Menu contextuel |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Ouvrir le fichier actuel dans un éditeur |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Ouvrir l’emplacement du fichier actuel |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Ouvrir un ou plusieurs fichiers ; les fichiers peuvent aussi être déposés dans la fenêtre |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Paramètres |

Les autres touches servent à naviguer dans un fichier ; leur fonction dépend du type de fichier :

| Raccourcis | Vidéo et musique | Documents, diapositives et livres numériques | Tableaux | Images |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Reculer, avancer de 5 secondes | Page précédente, suivante | Une cellule vers la gauche, vers la droite | Image précédente, suivante |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Défiler vers le haut, vers le bas | Une cellule vers le haut, vers le bas | Zoom |
| <kbd>Espace</kbd> | Lecture/pause | Un écran vers le bas | Un écran vers le bas | Lecture/pause de l’animation |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Fichier précédent, suivant | Un écran vers le haut, vers le bas | Un écran vers le haut, vers le bas | Fichier précédent, suivant |
| <kbd>Home</kbd> <kbd>End</kbd> | Lire depuis le début, dernier fichier | Début, fin | Début, fin de la ligne | Premier, dernier fichier |
| Molette de la souris | Volume | Défiler | Défiler | Zoom |

- Vidéo et musique : <kbd>M</kbd> coupe le son, <kbd>[</kbd> <kbd>]</kbd> ralentissent et accélèrent la lecture, <kbd>V</kbd> affiche ou masque les sous-titres, <kbd>Z</kbd> <kbd>X</kbd> avancent et retardent les sous-titres, <kbd>A</kbd> change de piste audio, <kbd>B</kbd> définit le début puis la fin d’une boucle A-B et l’annule au troisième appui, <kbd>,</kbd> <kbd>.</kbd> passent à l’image précédente et à l’image suivante.
- Diaporama : saisissez un numéro puis appuyez sur <kbd>Enter</kbd> pour atteindre la diapositive, <kbd>B</kbd> affiche un écran noir et <kbd>W</kbd> un écran blanc.
- Touches multimédias : lorsqu’une musique ou une vidéo est ouverte, les touches multimédias lecture/pause, précédent et suivant du clavier fonctionnent même si Ariadne est en arrière-plan. Le panneau multimédia du système et l’écran de verrouillage affichent le contenu en cours de lecture. Cette fonction peut être désactivée dans les paramètres.
- Images, vidéos et PDF : <kbd>R</kbd> fait pivoter de 90 degrés. Images, plans et cartes : <kbd>D</kbd> permet de mesurer ; pour les images, la couleur sous le pointeur s’affiche aussi. Tableaux et plans : <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> passent d’un onglet à l’autre en bas. Tableaux : maintenez <kbd>Shift</kbd> enfoncée pendant le déplacement pour étendre la sélection.
- Images longues : la molette, <kbd>↑</kbd> <kbd>↓</kbd> et <kbd>PgUp</kbd> <kbd>PgDn</kbd> font défiler l’image. <kbd>1</kbd> l’ajuste à la largeur et <kbd>0</kbd> l’affiche en entier.
- La molette de la souris permet de zoomer dans les modèles 3D, les plans et les cartes ; pour les scanners (CT) et autres images en coupes, la molette et les touches de direction font passer d’une coupe à l’autre. Avec <kbd>Ctrl</kbd> enfoncée, la molette effectue toujours un zoom.

## Paramètres

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/fr-dark.webp"><img src="../.github/assets/ariadne/settings/fr-light.webp" alt="Paramètres : onglets tels que Général, Lecture, Son et Sous-titres à gauche ; paramètres de style des sous-titres à droite, avec au-dessus un aperçu sur l’image en cours" width="880"></picture>

Cliquez sur le bouton en forme d’engrenage en haut à droite pour ouvrir les paramètres. La plupart des modifications s’appliquent immédiatement, sans confirmation. La zone de recherche en haut à gauche permet de trouver un paramètre précis.

| Onglet | Principaux paramètres |
|---|---|
| Général | Langue de l’interface, thème, effet de verre, animations de l’interface, fenêtre toujours au premier plan, comportement à l’ouverture d’un autre fichier, ordre des fichiers, historique des fichiers consultés et des positions de lecture, associations de fichiers, éditeur pour chaque type de fichier |
| Lecture | Action à la fin de la lecture, pas d’avance et de recul, fonctions de la molette et des clics de souris, luminosité et contraste, décodage matériel, désentrelacement |
| Son | Périphérique de sortie, égaliseur à dix bandes, balance, renforcement des voix, nivellement du volume, volume maximal (jusqu’à 200 %), banque de sons MIDI |
| Sous-titres | Langue préférée ; police, taille, couleur, contour et arrière-plan ; position |
| Images | Taille initiale, fonction de la molette, arrière-plan des zones transparentes, contours nets des pixels à l’agrandissement, durée d’affichage des images en diaporama |
| Documents et livres numériques | Affichage et couleur des pages ; police, interligne et marges des livres numériques ; coloration syntaxique et numéros de ligne du code |
| Raccourcis | La plupart des raccourcis sont personnalisables ; en cas de conflit, la fonction qui utilise déjà le raccourci est indiquée |

Les paramètres, l’historique et les rapports d’incident sont stockés dans `%LOCALAPPDATA%\Ariadne`. Les paramètres par défaut peuvent être rétablis en un clic.

En dehors de la recherche de mises à jour, Ariadne n’accède pas au réseau. Cette recherche a lieu une fois par jour au maximum, demande uniquement à GitHub le numéro de la dernière version et n’envoie ni fichiers ni données d’utilisation. Elle peut être désactivée dans l’onglet « À propos ».

### Langue

L’interface est disponible en 20 langues : 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা et العربية.

Par défaut, la langue d’affichage de Windows est utilisée, ou l’anglais si cette langue n’est pas prise en charge. Pour en changer, sélectionnez une autre langue sous « Langue » dans l’onglet « Général » ; la modification s’applique immédiatement. La langue de sous-titres préférée correspond par défaut à celle de l’interface, mais peut également être définie séparément.

Les textes de l’interface et les fichiers README dans les langues autres que le chinois simplifié ont été traduits par IA et n’ont pas encore été relus par des locuteurs natifs. Si vous constatez une erreur, veuillez [la signaler](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) ou [modifier directement la traduction](../CONTRIBUTING.md#翻译) (guide en chinois).

### Associations de fichiers

Pour définir Ariadne comme programme par défaut pour l’ouverture des fichiers :

1. Activez « Enregistrer les associations de fichiers » dans l’onglet « Général ».
2. Cliquez sur une catégorie, par exemple les vidéos ou les images, puis activez tous les formats, désactivez-les tous ou choisissez ceux à associer.
3. Cliquez sur « Ouvrir les Paramètres Windows… », puis, dans les Paramètres Windows, sélectionnez Ariadne pour les formats souhaités. Les programmes par défaut ne peuvent être définis qu’à cet endroit, par l’utilisateur lui-même.

Cette fonction est désactivée par défaut. Lorsqu’elle est activée, des entrées sont ajoutées uniquement dans la partie du Registre propre à l’utilisateur actuel (`HKEY_CURRENT_USER`), sans modification de celles des autres programmes ; lorsqu’elle est désactivée, toutes ces entrées sont supprimées. Si `ariadne.exe` a été déplacé, exécutez-le une fois pour mettre à jour les entrées. Désactivez cette fonction avant de supprimer le programme.

## Compilation

Ariadne est à un stade précoce de développement. Aucun programme d’installation n’est encore disponible, et les tests n’ont été effectués que sous Windows 11 64 bits.

1. Installez [Rust](https://rustup.rs). La version requise est indiquée dans `rust-toolchain.toml` et s’installe automatiquement lors de la première compilation.
2. Installez les [Build Tools pour Visual Studio 2022](https://visualstudio.microsoft.com/downloads/) et sélectionnez « Développement Desktop en C++ ».
3. Compilez le programme :

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

Le résultat est `target\dist\ariadne.exe`. La première compilation comprend plus de cinq cents dépendances et prend plusieurs minutes. Pendant le développement, vous pouvez omettre `--profile dist` pour réduire la durée de compilation ; le programme obtenu est légèrement plus lent et se trouve dans `target\debug`.

Pour afficher les fichiers EPS et PS ainsi que les anciens fichiers AI, il faut également compiler Ghostscript, ce qui prend environ trois minutes. Le script suivant télécharge le code source depuis le site officiel et place le résultat dans le dossier de `ariadne.exe` :

```powershell
pwsh app/ghostscript.ps1
```

> Si l’éditeur de liens signale l’erreur `LNK1104`, le chemin du dossier est généralement trop long. Utilisez un chemin plus court, par exemple `C:\src`.

Avant de contribuer, veuillez lire le [guide de contribution](../CONTRIBUTING.md) (en chinois).

## Nom et icône

Dans la mythologie grecque, Ariane (Ariadne) donna à Thésée une pelote de fil qui l’aida à sortir du labyrinthe. L’icône est elle aussi tracée d’un seul fil : ses ondulations forment à la fois une chaîne de montagnes et une onde sonore, puis il se transforme en lignes de texte ; un soleil surplombe l’ensemble.

## Lien avec Specular

Le décodage, le moteur de lecture et le décodage matériel d’Ariadne proviennent de [Specular](https://github.com/amazynk/specular), une visionneuse qui prend en charge plus de quatre cents formats. L’interface, son fonctionnement et des pages telles que celles du MIDI et des paroles ont été entièrement redéveloppés et se trouvent dans [`app/ariadne`](../app/ariadne). Merci à tous les auteurs de Specular.

Ce dépôt conserve l’intégralité du code et de l’historique des commits de Specular afin de pouvoir intégrer ses mises à jour ultérieures. `docs/`, `HACKING.md` et `CHANGELOG.md` sont des documents de Specular et ne concernent pas Ariadne. Ariadne n’est pas un projet officiel de Specular. Veuillez [signaler les problèmes dans ce dépôt](https://github.com/matsuokajuri/Ariadne/issues), et non à Specular.

## Licence

Le code propre à Ariadne (dossier `app`) et le programme compilé sont distribués sous licence [GPL-3.0](../LICENSE). Les parties issues de Specular restent sous licence [MIT](../LICENSE-MIT).

Ressources tierces utilisées :

| | Utilisation | Licence |
|---|---|---|
| [Slint](https://slint.dev) | Interface | GPL-3.0 |
| Décodeurs et démultiplexeurs de [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD, ainsi que les formats audio et vidéo non pris en charge par Specular | LGPL-2.1 ou ultérieure ; code source et modifications dans [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, anciens fichiers AI | AGPL-3.0 ; [code source officiel](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [modifications apportées dans ce projet](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Noms de lieux de [GeoNames](https://www.geonames.org) | Recherche hors connexion du lieu de prise de vue d’une photo à partir de ses coordonnées | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Sons d’instruments MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Les plus de quatre cents bibliothèques incluses dans le programme et le texte intégral de leurs licences sont répertoriés dans [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (en chinois ; textes des licences en version originale).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
