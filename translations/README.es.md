<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · **Español** · [Français](README.fr.md) · [Italiano](README.it.md) · [Português (Brasil)](README.pt-BR.md) · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Vea imágenes y documentos y reproduzca videos y música en una sola ventana**

Reproductor y visor multimedia para Windows, escrito en Rust, con una interfaz específica para cada tipo de archivo.

[![Comprobaciones automáticas](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Compatible con Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Licencia GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Formatos compatibles](#formatos-compatibles) · [Métodos abreviados](#métodos-abreviados) · [Configuración](#configuración) · [Compilación](#compilación) · [Relación con Specular](#relación-con-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne durante la reproducción de un video: un lago y montañas lejanas al anochecer, con los subtítulos, la barra de progreso y los botones sobre la imagen" width="880"></picture>

<sub>Las imágenes, los subtítulos, las pistas y los documentos de las capturas de pantalla se crearon con fines de demostración. Salvo la de la configuración, las capturas de pantalla muestran la interfaz en inglés.</sub>

</div>

## Una interfaz para cada tipo de archivo

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Diapositivas: miniaturas a la izquierda, un lago durante la puesta de sol en el centro, notas del orador debajo y el botón “Presentación” en la esquina superior derecha"></picture>
<h3>Diapositivas</h3>
Las miniaturas se muestran a la izquierda y las notas del orador, debajo. Haga clic en “Presentación” para iniciar la presentación en pantalla completa y contrólela con la barra espaciadora, las teclas de dirección o un control remoto para presentaciones.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Documento: miniaturas de las páginas a la izquierda y un PDF con ilustraciones a la derecha"></picture>
<h3>PDF y Word</h3>
Los documentos se pueden leer con desplazamiento continuo, página por página o a doble página, con las miniaturas, el índice y los comentarios a la izquierda. Al volver a abrir un documento, se restaura la última posición de lectura.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="Libro electrónico: vista a doble página que ocupa toda la ventana"></picture>
<h3>Libros electrónicos</h3>
El texto se adapta al tamaño de la ventana y se muestra a doble página cuando el ancho es suficiente. Se pueden ajustar el tamaño de la fuente y el color de la página; en la parte inferior se indican el capítulo actual y el progreso de lectura.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabla: contenido de la celda en la parte superior, cuatro celdas seleccionadas y su promedio y suma en la esquina inferior derecha"></picture>
<h3>Tablas</h3>
El desplazamiento entre celdas y el cambio de hoja funcionan como en Excel. Los números de fila, las letras de columna y las filas inmovilizadas permanecen siempre visibles. Al seleccionar un rango, se muestran su promedio y su suma en la esquina inferior derecha.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Imagen: un lago al anochecer y, debajo, una tira de imágenes con las fotos de la misma carpeta"></picture>
<h3>Imágenes</h3>
Use la rueda del mouse para aplicar zoom y arrastre la imagen para moverla. La tira de imágenes de la parte inferior muestra las que contiene la misma carpeta. Las imágenes se pueden girar en pantalla y ver como presentación automática. Las capturas de pantalla largas empiezan por la parte superior y se desplazan con la rueda del mouse.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Plano: planta de una casa pequeña, con la lista de capas a la derecha"></picture>
<h3>Planos y mapas</h3>
Las capas se pueden activar y desactivar por separado, y es posible medir la distancia entre dos puntos. En la esquina inferior izquierda se muestran las coordenadas del puntero del mouse. En los mapas se indican además la escala, la latitud y la longitud.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Música: portada y botones de reproducción a la izquierda, letra sincronizada en el centro y lista de pistas a la derecha"></picture>
<h3>Música</h3>
La portada, la letra y las pistas de la misma carpeta se muestran al mismo tiempo. La letra avanza de forma sincronizada con la reproducción; haga clic en una línea para ir a ese punto. Las pistas consecutivas se reproducen sin pausas.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="MIDI: teclado de piano a la izquierda, notas coloreadas según la parte en el centro y lista de partes a la derecha"></picture>
<h3>MIDI</h3>
Las notas se muestran en un rollo de piano y las teclas que se están tocando aparecen resaltadas. Cada parte tiene su propio color, lleva el nombre de su instrumento y se puede atenuar por separado.
</td>
</tr>
</table>

Además, los controles de video aparecen sobre la imagen y se ocultan cuando el mouse deja de moverse, y los capítulos de los videos que los incluyen se pueden elegir a la izquierda; los modelos 3D se pueden girar de forma manual o automática; las tomografías computarizadas (TC) y otros estudios por cortes se pueden recorrer corte a corte, con ajustes predefinidos como la ventana pulmonar y la ventana ósea; y las fuentes se pueden previsualizar con un texto propio.

## Funciones

- **Solo lectura**: no hay funciones para editar, convertir ni guardar con otro nombre, y nunca se crean archivos en sus carpetas.
- **Abrir en un editor**: presione <kbd>Ctrl</kbd>+<kbd>E</kbd> o haga clic en el botón de edición de la barra de título para abrir el archivo actual en un editor instalado. Después de guardarlo en el editor, el nuevo contenido se muestra automáticamente y se conserva la posición actual. En la configuración se puede asignar un editor a cada tipo de archivo.
- **Actualización automática**: cuando otro programa modifica el archivo actual o su carpeta, se muestra automáticamente el contenido más reciente. Salvo en el caso de archivos grandes, otros programas pueden sobrescribir un archivo mientras está abierto.
- **Manejo uniforme**: los métodos abreviados y la posición de los botones para cambiar de archivo, usar la pantalla completa, aplicar zoom y ver la información son iguales en todos los tipos de archivo. Solo las herramientas situadas entre esos botones varían según el tipo.
- **Información del archivo**: presione <kbd>I</kbd> para ver los detalles de un archivo, como la fecha, el lugar y el dispositivo con los que se tomó una foto, el autor de un documento o la codificación de un video.
- **Buscar y copiar**: se puede buscar, seleccionar y copiar texto en documentos, libros electrónicos y tablas. También se pueden abrir vínculos y volver después a la posición anterior.
- **Lectores de pantalla**: la interfaz y el contenido de documentos, libros electrónicos y tablas están disponibles a través de la interfaz de accesibilidad de Windows, incluidos los títulos, los vínculos y el texto alternativo de las imágenes. Presione <kbd>F7</kbd> para activar la navegación con cursor y use las teclas de dirección para mover el cursor y seleccionar texto en los documentos.
- **Comentarios y control de cambios**: los comentarios de los documentos PDF, Word y PowerPoint se enumeran a la izquierda; haga clic en uno para ir a él. En los documentos con control de cambios se puede alternar entre “Versión final” y “Mostrar cambios”.
- **Documentos protegidos con contraseña**: escriba la contraseña para ver documentos PDF y Office cifrados. Las contraseñas no se guardan en el disco.
- **Subtítulos**: se admiten subtítulos SRT, ASS y gráficos de Blu-ray, tanto incrustados como externos, y la codificación del texto se detecta automáticamente. Los subtítulos ASS conservan su posición, sus colores y su animación originales.
- **Letras**: se leen los archivos de letra con el mismo nombre que la canción y las letras incrustadas, en formatos como LRC, TTML, YRC, QRC, LYS, LQE, SRT y ASS. Si el archivo incluye tiempos por palabra, la letra se muestra palabra por palabra; también se pueden mostrar la traducción, la pronunciación y las guías de lectura. Los archivos de letra cifrados no se pueden leer.
- **Codificación de texto**: la codificación de archivos de texto, tablas y páginas web se detecta automáticamente y también se puede establecer manualmente. La elección se recuerda para cada archivo.
- **Pistas de audio y velocidad**: el cambio de pista de audio no interrumpe la imagen. La velocidad de reproducción se puede ajustar entre 0,5× y 3×, sin que varíe el tono.
- **Reanudación**: se guarda la posición en los videos largos, los audiolibros, los documentos y los libros electrónicos, así como los subtítulos y la pista de audio seleccionados.
- **Decodificación por hardware**: la tarjeta gráfica decodifica H.264, HEVC, AV1 y VP9; si no admite alguno de estos formatos, se cambia automáticamente a la decodificación por software.
- **HDR**: cuando HDR está activado en la pantalla, las fotos y los videos HDR se muestran con su brillo real; de lo contrario, se convierten según el perfil de color de la pantalla.
- **Superresolución de vídeo RTX**: cuando un vídeo se muestra ampliado, una tarjeta gráfica NVIDIA RTX reconstruye los detalles. Desactivada de forma predeterminada; se activa en la configuración. Los vídeos HDR no se procesan.
- **Integración con el sistema**: se admiten los temas oscuro y claro, el fondo Mica, controles de cristal que refractan lo que tienen detrás y los diseños de acoplamiento del botón Maximizar de Windows 11.

## Formatos compatibles

Las bibliotecas de [Specular](https://github.com/amazynk/specular) se encargan de la decodificación. Todo lo que figura en la columna “Probado” se ha verificado elemento por elemento; lo que figura en la columna “No probado individualmente” es compatible, pero aún no se ha verificado elemento por elemento con archivos reales.

| | Probado | No probado individualmente |
|---|---|---|
| **Imágenes** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, AI antiguos, RAW de cámara, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Video** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 y G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson y otros, más de sesenta en total<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 y HD (la mayoría de los archivos RMVB), subtítulos de grabaciones de televisión, Bink, Smacker, FLA, XFL, imágenes de DVD, Blu-ray y VCD, líneas de tiempo de proyectos de edición de vídeo (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Audio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Listas de reproducción** | M3U, M3U8, PLS, XSPF (solo archivos locales; las direcciones de red se omiten) | |
| **Documentos** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Documentos ofimáticos** | Word, Excel, PowerPoint (todos los formatos desde Word 2.0, Excel 97 y PowerPoint 95, incluidos XLSB y los formatos XML de 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Formatos propietarios de WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tablas de datos** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Páginas web y código** | HTML, MHTML, Jupyter, JSON, lenguajes de programación habituales, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, splats gaussianos, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Planos y mapas** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Fuentes** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medicina y ciencia** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- El navegador Edge incluido en Windows compone en segundo plano los documentos de Word, PowerPoint, RTF, ODT y ODP, así como las páginas web. Durante este proceso no se accede a la red, por lo que no se muestran las imágenes externas de las páginas web. Edge también compone las fórmulas de los archivos Markdown y Jupyter; las que contienen comandos no admitidos se muestran como texto original.
- Las animaciones Flash, los diagramas Mermaid y los formularios PDF dinámicos (XFA) se muestran mediante Ruffle, Mermaid y PDF.js, incluidos en el programa, que se ejecutan en Edge en segundo plano, también sin acceder a la red. Los scripts de cálculo de los formularios dinámicos se ejecutan, pero nunca modifican el archivo.
- Los proyectos de edición de vídeo se muestran como una línea de tiempo y una lista de clips, sin reproducir el material. Las macros y el código de documentos, cuadernos y archivos de modelos no se ejecutan.
- WMV y WMA usan los decodificadores incluidos en Windows. En las ediciones N de Windows es necesario instalar antes el Media Feature Pack de Microsoft.
- Las fuentes que no están incrustadas en un archivo PDF o EPS se sustituyen por fuentes instaladas en el sistema: preferentemente, una con el mismo nombre; si no la hay, una similar elegida según el sistema de escritura y la forma de los caracteres. Esto también se aplica al texto vertical.
- Si un archivo PDF, EPUB, MOBI, AZW3, WebP o de Office está incompleto, por ejemplo tras una descarga interrumpida, se muestra el contenido disponible y se indica lo que falta. Si la parte disponible no es suficiente para mostrar nada, el archivo no se puede abrir.
- Para abrir un PDF cifrado con un certificado, el certificado correspondiente debe estar en el almacén de certificados de Windows y su clave privada debe poder usarse sin introducir un PIN.
- Los archivos EPS, PS y AI antiguos se procesan en segundo plano con [Ghostscript](https://www.ghostscript.com), que no tiene acceso a los demás archivos del usuario y [debe compilarse por separado](#compilación).
- Los sólidos 3D de los archivos DWG se muestran como estructura alámbrica. En las fórmulas de Excel se muestran los resultados guardados en el archivo.
- De los archivos de SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign y Adobe XD solo se muestra la vista previa incrustada.

No hay películas reales disponibles públicamente para probar RealVideo 8–10 y HD, las codificaciones que usa la mayoría de los archivos RMVB. Hasta ahora, la decodificación solo se ha comparado con la de FFmpeg fotograma a fotograma mediante datos sintéticos, con resultados idénticos. Tampoco hay películas reales en Dolby Vision Profile 5 disponibles públicamente. Si un archivo no se reproduce, [notifique el problema](https://github.com/matsuokajuri/Ariadne/issues).

**No compatible por el momento**:

- Archivos con protección contra copia (DRM) y documentos de Office protegidos mediante la administración de derechos de Microsoft.
- BRAW de Blackmagic, R3D de RED y mapas ECW y MrSID: los términos de licencia no lo permiten.
- Formularios, informes, macros y módulos de bases de datos de Access, y gráficos de mapa de documentos de Office.
- Videos AVS2 codificados por campos y videos AVS3 de la fase 2.

Cuando el contenido de un archivo no se ha podido leer por completo (por ejemplo, si solo hay una vista previa, faltan fuentes o no se muestran algunas formas), junto al nombre del archivo aparece la indicación “Contenido incompleto”; coloque el puntero sobre ella para ver el motivo. No está previsto admitir archivos comprimidos.

## Métodos abreviados

| Métodos abreviados | Función |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Archivo anterior, siguiente; para imágenes, video y música, también <kbd>PgUp</kbd> <kbd>PgDn</kbd> |
| <kbd>F</kbd> o <kbd>F11</kbd> · <kbd>Esc</kbd> | Pantalla completa · salir de pantalla completa |
| <kbd>F5</kbd> | Presentar diapositivas, documentos e imágenes |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · ajustar a la ventana · tamaño real |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Índice y miniaturas (en las imágenes, la tira de imágenes inferior) · capas, partes y vistas · información del archivo |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Buscar · coincidencia siguiente; con <kbd>Shift</kbd> presionada, la anterior |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copiar el texto o las celdas seleccionados, o la imagen actual · seleccionar todo |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Ir a una página o, en archivos de texto, a una línea |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Volver a la posición previa a la apertura de un vínculo |
| Botones laterales del ratón | Volver a la posición anterior al abrir un enlace o, si no la hay, archivo anterior · archivo siguiente |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Navegación con cursor · Menú contextual |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Abrir el archivo actual en un editor |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Abrir la ubicación del archivo actual |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Abrir uno o varios archivos; también se pueden arrastrar archivos a la ventana |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Configuración |

Las demás teclas sirven para desplazarse dentro de un archivo; su función depende del tipo de archivo:

| Métodos abreviados | Video y música | Documentos, diapositivas y libros electrónicos | Tablas | Imágenes |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Retroceder, avanzar 5 segundos | Página anterior, siguiente | Una celda a la izquierda, a la derecha | Imagen anterior, siguiente |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volumen | Desplazarse hacia arriba, hacia abajo | Una celda hacia arriba, hacia abajo | Zoom |
| <kbd>Espacio</kbd> | Reproducir/pausar | Una pantalla hacia abajo | Una pantalla hacia abajo | Reproducir/pausar la animación |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Archivo anterior, siguiente | Una pantalla hacia arriba, hacia abajo | Una pantalla hacia arriba, hacia abajo | Archivo anterior, siguiente |
| <kbd>Home</kbd> <kbd>End</kbd> | Reproducir desde el principio, último archivo | Principio, final | Principio, final de la fila | Primer, último archivo |
| Rueda del mouse | Volumen | Desplazarse | Desplazarse | Zoom |

- Video y música: <kbd>M</kbd> silencia el sonido, <kbd>[</kbd> <kbd>]</kbd> reducen y aumentan la velocidad de reproducción, <kbd>V</kbd> muestra u oculta los subtítulos, <kbd>Z</kbd> <kbd>X</kbd> adelantan y retrasan los subtítulos, <kbd>A</kbd> cambia la pista de audio, <kbd>B</kbd> establece primero el inicio y después el final de una repetición A-B y la cancela al presionarla por tercera vez, <kbd>,</kbd> <kbd>.</kbd> pasan al fotograma anterior y al siguiente.
- Presentación: escriba un número y pulse <kbd>Enter</kbd> para ir a esa diapositiva, <kbd>B</kbd> muestra la pantalla en negro y <kbd>W</kbd> en blanco.
- Teclas multimedia: mientras haya música o un vídeo abierto, las teclas multimedia de reproducir/pausar, anterior y siguiente del teclado funcionan incluso con Ariadne en segundo plano. El panel multimedia del sistema y la pantalla de bloqueo muestran el contenido en reproducción. Esta función se puede desactivar en la configuración.
- Imágenes, vídeos y PDF: <kbd>R</kbd> gira 90 grados. Imágenes, planos y mapas: <kbd>D</kbd> sirve para medir; en las imágenes también se muestra el color situado bajo el puntero. Tablas y planos: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> cambian entre las pestañas de la parte inferior. Tablas: mantenga presionada la tecla <kbd>Shift</kbd> mientras se desplaza para ampliar la selección.
- Imágenes largas: la rueda del mouse, <kbd>↑</kbd> <kbd>↓</kbd> y <kbd>PgUp</kbd> <kbd>PgDn</kbd> desplazan la imagen. <kbd>1</kbd> la ajusta al ancho y <kbd>0</kbd> la muestra entera.
- En los modelos 3D, los planos y los mapas, la rueda del mouse aplica zoom; en las TC y otros estudios por cortes, la rueda y las teclas de dirección pasan de un corte a otro. Con la tecla <kbd>Ctrl</kbd> presionada, la rueda siempre aplica zoom.

## Configuración

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/es-dark.webp"><img src="../.github/assets/ariadne/settings/es-light.webp" alt="Configuración: a la izquierda, pestañas como General, Reproducción, Sonido y Subtítulos; a la derecha, las opciones de estilo de los subtítulos y, encima, una vista previa sobre la imagen actual" width="880"></picture>

Haga clic en el botón de engranaje de la esquina superior derecha para abrir la configuración. La mayoría de los cambios se aplican de inmediato, sin necesidad de confirmarlos. El cuadro de búsqueda de la esquina superior izquierda permite encontrar opciones concretas.

| Pestaña | Opciones principales |
|---|---|
| General | Idioma de la interfaz, tema, efecto de cristal, animaciones de la interfaz, ventana siempre visible, comportamiento al abrir otro archivo, orden de los archivos, historial de archivos vistos y posiciones de reproducción, asociaciones de archivos, editor para cada tipo de archivo |
| Reproducción | Acción al finalizar la reproducción, intervalo de avance y retroceso, funciones de la rueda y los clics del mouse, brillo y contraste, decodificación por hardware, desentrelazado |
| Sonido | Dispositivo de salida, ecualizador de diez bandas, balance, refuerzo de voz, volumen uniforme, volumen máximo (hasta el 200 %), banco de sonidos MIDI |
| Subtítulos | Idioma preferido; fuente, tamaño, color, contorno y fondo; posición |
| Imágenes | Tamaño inicial, función de la rueda del mouse, fondo de las áreas transparentes, bordes de píxeles nítidos al ampliar, duración de cada imagen en la presentación automática |
| Documentos y libros electrónicos | Vista y color de página; fuente, interlineado y márgenes de los libros electrónicos; resaltado de sintaxis y números de línea del código |
| Métodos abreviados | La mayoría de los métodos abreviados se pueden personalizar; en caso de conflicto, se indica la función que ya utiliza la combinación de teclas |

La configuración, el historial y los registros de errores se guardan en `%LOCALAPPDATA%\Ariadne`. La configuración predeterminada se puede restaurar con un solo clic.

Aparte de buscar actualizaciones, Ariadne no accede a la red. La búsqueda se hace una vez al día como máximo, solo consulta en GitHub el número de la última versión y no envía archivos ni datos de uso. Se puede desactivar en la pestaña “Acerca de”.

### Idioma

La interfaz está disponible en 20 idiomas: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা y العربية.

De forma predeterminada se usa el idioma para mostrar de Windows o, si no es compatible, el inglés. Para cambiarlo, seleccione otro en “Idioma”, en la pestaña “General”; el cambio se aplica de inmediato. El idioma de subtítulos preferido coincide de forma predeterminada con el de la interfaz, pero también se puede establecer por separado.

Los textos de la interfaz y los archivos README en idiomas distintos del chino simplificado se han traducido con IA y todavía no han sido revisados por hablantes nativos. Si encuentra un error, [notifíquelo](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) o [edite directamente la traducción](../CONTRIBUTING.md#翻译) (guía en chino).

### Asociaciones de archivos

Para establecer Ariadne como programa predeterminado para abrir archivos:

1. Active “Registrar asociaciones de archivos” en la pestaña “General”.
2. Haga clic en una categoría, como video o imágenes, y active todos los formatos, desactívelos todos o elija los que desee asociar.
3. Haga clic en “Abrir la Configuración de Windows…” y, en la Configuración de Windows, seleccione Ariadne para los formatos que desee. Los programas predeterminados solo puede establecerlos allí el propio usuario.

Esta función está desactivada de forma predeterminada. Al activarla, solo se agregan entradas en la parte del Registro correspondiente al usuario actual (`HKEY_CURRENT_USER`), sin modificar las de otros programas; al desactivarla, se eliminan todas. Si ha movido `ariadne.exe`, ejecútelo una vez para actualizar las entradas. Desactive esta función antes de eliminar el programa.

## Compilación

Ariadne se encuentra en una fase temprana de desarrollo. Todavía no hay un instalador disponible y solo se ha probado en Windows 11 de 64 bits.

1. Instale [Rust](https://rustup.rs). La versión necesaria se especifica en `rust-toolchain.toml` y se instala automáticamente durante la primera compilación.
2. Instale [Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/downloads/) y seleccione “Desarrollo para el escritorio con C++”.
3. Compile el programa:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

El resultado es `target\dist\ariadne.exe`. La primera compilación incluye más de quinientas dependencias y tarda varios minutos. Durante el desarrollo se puede omitir `--profile dist` para reducir el tiempo de compilación; el programa resultante es algo más lento y se encuentra en `target\debug`.

Para ver archivos EPS, PS y AI antiguos, también es necesario compilar Ghostscript, lo que tarda unos tres minutos. El siguiente script descarga el código fuente del sitio web oficial y coloca el resultado en la carpeta de `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> Si el enlazador muestra el error `LNK1104`, normalmente se debe a que la ruta de la carpeta es demasiado larga. Use una ruta más corta, por ejemplo `C:\src`.

Antes de contribuir, lea la [guía de contribución](../CONTRIBUTING.md) (en chino).

## Nombre e icono

En la mitología griega, Ariadna (Ariadne) entregó a Teseo un ovillo de hilo que le ayudó a salir del laberinto. El icono también está trazado con un solo hilo: sus ondulaciones son a la vez una cordillera y una onda sonora; después se convierte en líneas de texto y, en lo alto, aparece un sol.

## Relación con Specular

La decodificación, el motor de reproducción y la decodificación por hardware de Ariadne proceden de [Specular](https://github.com/amazynk/specular), un visor compatible con más de cuatrocientos formatos. La interfaz, su manejo y páginas como las de MIDI y letras de canciones se desarrollaron desde cero y se encuentran en [`app/ariadne`](../app/ariadne). Muchas gracias a los autores de Specular.

Este repositorio conserva todo el código y el historial de confirmaciones de Specular para poder incorporar sus actualizaciones posteriores. `docs/`, `HACKING.md` y `CHANGELOG.md` son documentos de Specular y no se refieren a Ariadne. Ariadne no es un proyecto oficial de Specular. [Notifique los problemas en este repositorio](https://github.com/matsuokajuri/Ariadne/issues) y no a Specular.

## Licencia

El código propio de Ariadne (carpeta `app`) y el programa compilado se distribuyen bajo la licencia [GPL-3.0](../LICENSE). Las partes procedentes de Specular mantienen la licencia [MIT](../LICENSE-MIT).

Obras de terceros utilizadas:

| | Uso | Licencia |
|---|---|---|
| [Slint](https://slint.dev) | Interfaz | GPL-3.0 |
| Decodificadores y demultiplexores de [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD y formatos de audio y video que Specular no admite | LGPL-2.1 o posterior; código fuente y cambios en [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, AI antiguos | AGPL-3.0; [código fuente oficial](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [cambios realizados en este proyecto](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Topónimos de [GeoNames](https://www.geonames.org) | Consulta sin conexión del lugar donde se tomó una foto a partir de sus coordenadas | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Sonidos de instrumentos MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

Las más de cuatrocientas bibliotecas incluidas en el programa y el texto completo de sus licencias figuran en [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (en chino; textos de las licencias en su idioma original).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
