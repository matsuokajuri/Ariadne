<div align="center">

[简体中文](../README.md) · [繁體中文](README.zh-TW.md) · [English](../README.en.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Español](README.es.md) · [Français](README.fr.md) · [Italiano](README.it.md) · **Português (Brasil)** · [Polski](README.pl.md) · [Русский](README.ru.md) · [Українська](README.uk.md) · [Türkçe](README.tr.md) · [Tiếng Việt](README.vi.md) · [Bahasa Indonesia](README.id.md) · [ไทย](README.th.md) · [हिन्दी](README.hi.md) · [বাংলা](README.bn.md) · [العربية](README.ar.md)

<img src="../app/ariadne/icon/ariadne.svg" width="120" alt="">

# Ariadne

**Visualize imagens e documentos e reproduza vídeos e músicas em uma única janela**

Reprodutor multimídia e visualizador de arquivos para Windows, escrito em Rust, com uma interface própria para cada tipo de arquivo.

[![Verificações automáticas](https://img.shields.io/github/actions/workflow/status/matsuokajuri/Ariadne/check.yml?branch=main&label=checks)](https://github.com/matsuokajuri/Ariadne/actions/workflows/check.yml)
![Compatível com o Windows 11](https://img.shields.io/badge/Windows-11-0078D4)
[![Licença GPL-3.0](https://img.shields.io/badge/license-GPL--3.0-3DA639)](../LICENSE)

[Formatos compatíveis](#formatos-compatíveis) · [Atalhos](#atalhos) · [Configurações](#configurações) · [Compilação](#compilação) · [Relação com o Specular](#relação-com-o-specular)

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/video-dark.webp"><img src="../.github/assets/ariadne/en/video-light.webp" alt="Ariadne reproduzindo um vídeo: um lago e montanhas distantes ao entardecer, com a legenda, a barra de progresso e os botões exibidos sobre a imagem" width="880"></picture>

<sub>As imagens, legendas, faixas e documentos mostrados nas capturas de tela foram criados para fins de demonstração. Com exceção da página de configurações, as capturas de tela mostram a interface em inglês.</sub>

</div>

## Uma interface para cada tipo de arquivo

<table>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/slides-dark.webp"><img src="../.github/assets/ariadne/en/slides-light.webp" alt="Slides: miniaturas à esquerda, um lago ao pôr do sol no centro, anotações do orador abaixo e o botão “Apresentação de slides” no canto superior direito"></picture>
<h3>Slides</h3>
As miniaturas são exibidas à esquerda e as anotações do orador, abaixo. Clique em “Apresentação de slides” para apresentar em tela inteira, usando a barra de espaços, as teclas de direção ou um controle remoto de apresentação.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/pdf-dark.webp"><img src="../.github/assets/ariadne/en/pdf-light.webp" alt="Documento: miniaturas das páginas à esquerda e um PDF com ilustrações à direita"></picture>
<h3>PDF e Word</h3>
A leitura pode ser feita com rolagem contínua, em página única ou em duas páginas, com miniaturas, sumário e comentários à esquerda. Ao ser reaberto, o documento retorna à última posição de leitura.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/book-dark.webp"><img src="../.github/assets/ariadne/en/book-light.webp" alt="E-book: exibição em duas páginas que ocupa toda a janela"></picture>
<h3>E-books</h3>
O texto é redistribuído de acordo com o tamanho da janela, em duas páginas quando há largura suficiente. É possível ajustar o tamanho da fonte e a cor da página; o capítulo atual e o progresso da leitura são exibidos na parte inferior.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/table-dark.webp"><img src="../.github/assets/ariadne/en/table-light.webp" alt="Tabela: conteúdo da célula na parte superior, quatro células selecionadas, média e soma no canto inferior direito"></picture>
<h3>Tabelas</h3>
A navegação entre células e planilhas funciona como no Excel, e os números de linha, as letras das colunas e as linhas congeladas permanecem sempre visíveis. Quando um intervalo é selecionado, a média e a soma são exibidas no canto inferior direito.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/image-dark.webp"><img src="../.github/assets/ariadne/en/image-light.webp" alt="Imagem: um lago ao entardecer, com a tira de filme abaixo mostrando as fotos da mesma pasta"></picture>
<h3>Imagens</h3>
Use a roda do mouse para ajustar o zoom e arraste para mover a imagem. A tira de filme na parte inferior mostra as imagens da mesma pasta. É possível girar a exibição e iniciar uma apresentação de slides automática. Capturas de tela longas começam pelo topo e rolam com a roda do mouse.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/drawing-dark.webp"><img src="../.github/assets/ariadne/en/drawing-light.webp" alt="Desenho: planta baixa de uma pequena casa, com a lista de camadas à direita"></picture>
<h3>Desenhos e mapas</h3>
É possível ativar ou desativar camadas individualmente e medir a distância entre dois pontos; as coordenadas do ponteiro do mouse são exibidas no canto inferior esquerdo. Os mapas têm uma barra de escala e mostram a latitude e a longitude.
</td>
</tr>
<tr>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/music-dark.webp"><img src="../.github/assets/ariadne/en/music-light.webp" alt="Interface de música: capa e botões de reprodução à esquerda, letra sincronizada no centro, lista de faixas à direita"></picture>
<h3>Música</h3>
A capa, a letra e as faixas da mesma pasta são exibidas em conjunto. A letra rola em sincronia com a reprodução; clique em um verso para ir ao trecho correspondente. Faixas consecutivas são reproduzidas sem intervalos.
</td>
<td width="50%" valign="top">
<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/en/midi-dark.webp"><img src="../.github/assets/ariadne/en/midi-light.webp" alt="Interface MIDI: teclado de piano à esquerda, notas coloridas por parte no centro, lista de partes à direita"></picture>
<h3>MIDI</h3>
As notas são exibidas em um piano roll, e as teclas em execução são destacadas. Cada parte tem uma cor própria, traz o nome do instrumento e pode ser esmaecida individualmente.
</td>
</tr>
</table>

Além disso, os controles de vídeo são exibidos sobre a imagem e ocultados quando o mouse fica parado; em vídeos com capítulos, é possível escolher o capítulo à esquerda. Modelos 3D podem ser girados manual ou automaticamente. Exames de TC e outras tomografias podem ser percorridos corte a corte, com predefinições como a janela pulmonar e a janela óssea. As fontes podem ser visualizadas com um texto digitado pelo usuário.

## Recursos

- **Somente leitura**: não há funções de edição, conversão ou salvamento com outro nome, e nenhum arquivo é criado nas pastas do usuário.
- **Abertura em um software de edição**: pressione <kbd>Ctrl</kbd>+<kbd>E</kbd> ou clique no botão “Editar” na barra de título para abrir o arquivo atual em um software de edição instalado. Depois que o arquivo é salvo nesse software, o novo conteúdo é exibido automaticamente e a posição atual é mantida. Nas configurações, é possível definir um software de edição para cada tipo de arquivo.
- **Atualização automática**: quando outro programa altera o arquivo atual ou a pasta dele, o conteúdo mais recente é exibido automaticamente. Exceto no caso de arquivos grandes, outros programas podem sobrescrever um arquivo enquanto ele está aberto.
- **Operação uniforme**: os atalhos e a posição dos botões para alternar entre arquivos, usar a tela inteira, ajustar o zoom e exibir informações são os mesmos para todos os tipos de arquivo. Somente as ferramentas do meio mudam conforme o tipo.
- **Informações do arquivo**: pressione <kbd>I</kbd> para ver os detalhes de um arquivo, como a data, o local e o dispositivo de captura de uma foto, o autor de um documento ou o codec de um vídeo.
- **Localizar e copiar**: localize, selecione e copie texto em documentos, e-books e tabelas. Também é possível abrir links e depois voltar ao local anterior.
- **Leitores de tela**: a interface e o conteúdo de documentos, e-books e tabelas ficam disponíveis pela interface de acessibilidade do Windows, incluindo títulos, links e o texto alternativo das imagens. Pressione <kbd>F7</kbd> para ativar a navegação com cursor e use as teclas de seta para mover o cursor e selecionar texto nos documentos.
- **Comentários e alterações controladas**: os comentários de documentos PDF, Word e PowerPoint são listados à esquerda; clique em um deles para ir ao local correspondente. Em documentos com alterações controladas, é possível alternar entre “Versão final” e “Mostrar alterações”.
- **Documentos protegidos por senha**: digite a senha para ver documentos PDF e do Office criptografados. As senhas não são gravadas no disco.
- **Legendas**: há suporte para legendas SRT, ASS e gráficas de Blu-ray, incorporadas ou externas, com detecção automática da codificação do texto. As legendas ASS mantêm a posição, as cores e a animação originais.
- **Letras**: são lidos os arquivos de letra com o mesmo nome da música e as letras incorporadas, em formatos como LRC, TTML, YRC, QRC, LYS, LQE, SRT e ASS. Se o arquivo contiver o tempo de cada palavra, a letra é exibida palavra por palavra; também é possível exibir a tradução, a pronúncia e os guias de leitura. Arquivos de letra criptografados não podem ser lidos.
- **Codificação do texto**: a codificação de arquivos de texto, tabelas e páginas da Web é detectada automaticamente e também pode ser definida manualmente. A escolha é lembrada para cada arquivo.
- **Faixas de áudio e velocidade**: a troca da faixa de áudio não interrompe a imagem. A velocidade de reprodução vai de 0,5× a 3×, sem alteração do tom.
- **Retomada da última posição**: a posição em vídeos longos, audiolivros, documentos e e-books é memorizada, assim como as legendas e a faixa de áudio selecionadas.
- **Decodificação por hardware**: H.264, HEVC, AV1 e VP9 são decodificados pela placa de vídeo, com mudança automática para a decodificação por software quando a placa não oferece suporte a esses formatos.
- **HDR**: quando o HDR está ativado no monitor, as fotos e os vídeos HDR são exibidos com o brilho real; caso contrário, são convertidos de acordo com o perfil de cores do monitor.
- **Super-resolução de vídeo RTX**: quando um vídeo é exibido ampliado, uma placa de vídeo NVIDIA RTX reconstrói os detalhes. Desativada por padrão, pode ser ativada nas configurações; vídeos HDR não são processados.
- **Integração com o sistema**: há suporte para os temas escuro e claro, o plano de fundo Mica, controles de vidro que refratam o que está atrás deles e os layouts de ajuste do botão Maximizar do Windows 11.

## Formatos compatíveis

A decodificação é feita pelas bibliotecas do [Specular](https://github.com/amazynk/specular). Todos os itens da coluna “Testados” foram verificados um a um; os itens da coluna “Não testados individualmente” são compatíveis, mas ainda não foram verificados um a um com arquivos reais.

| | Testados | Não testados individualmente |
|---|---|---|
| **Imagens** | JPEG, PNG, GIF, WebP, AVIF, HEIC, JPEG XL, JPEG 2000, BMP, TIFF, TGA, QOI, PPM, EXR, HDR, SVG, EPS, PS, ICO, ICNS, PCX, PSD, DDS, JPEG XR, WMF, EMF, Lottie, SVGA, ANS, XBin | XCF, KRA, arquivos AI antigos, RAW de câmeras, CDR, CMX, MDP, LIVP, WPG, PAG, TGS, ABR, CSH, GRD, ACB, CUBE, ICC |
| **Vídeo** | H.264, HEVC, AV1, VP9, VP8, MPEG-2, MPEG-4, WMV 7–9, VC-1, DivX 3, ProRes, DNxHD, DNxHR, RealVideo 1 e G2, Theora, VVC, EVC, AVS2, AVS3, H.261, H.263, Dirac, HuffYUV, UT Video, MagicYUV, FFV1, Cinepak, Sorenson e outros, mais de sessenta no total<br>MP4, MKV, WebM, MOV, AVI, WMV, RM, TS, M2TS, MPG, VOB, MXF, FLV, OGV, 3GP, NUT, GXF, WTV, IVF, SWF (Flash) | RealVideo 8–10 e HD (a maioria dos arquivos RMVB), legendas em gravações de TV, Bink, Smacker, FLA, XFL, imagens de DVD, Blu-ray e VCD, linhas do tempo de projetos de edição de vídeo (Premiere Pro, After Effects, Final Cut Pro, Kdenlive, Shotcut, OpenTimelineIO, CapCut) |
| **Áudio** | MP3, FLAC, WAV, AAC, ALAC, WMA, Vorbis, Opus, APE, WavPack, TTA, AIFF, AC-3, DTS, Dolby TrueHD, DSD, AMR, RealAudio, ADX, aptX, SBC, G.72x, iLBC, SMPTE 302M, MOD, XM, S3M, IT, LMMS | RealAudio Lossless, Audacity (AUP3, AUP), Ableton Live, FL Studio, REAPER |
| **MIDI** | MID, KAR, RMI, MusicXML, Guitar Pro, MuseScore | ABC, VSQX, UST, SVP, XMI, HMI, HMP, MUS |
| **Listas de reprodução** | M3U, M3U8, PLS, XSPF (somente arquivos locais; endereços de rede são ignorados) | |
| **Documentos** | PDF, EPUB, MOBI, AZW3, KFX, FB2, CHM, DjVu, XPS, TXT, Markdown, Mermaid, OFD, WPD, WRI, ABW, Scribus, reMarkable, BibTeX, RIS | LaTeX, LyX, HLP, FB3, UMD, SNB, AZW4, CAJ, IDML, Scrivener, XMind, FreeMind, Supernote, Samsung Notes, Xournal++, ENEX, Fountain, LRF |
| **Documentos do Office** | Word, Excel, PowerPoint (todos os formatos desde o Word 2.0, o Excel 97 e o PowerPoint 95, incluindo XLSB e os formatos XML de 2003), OneNote, Publisher, Project, RTF, CSV, ODT, ODS, ODP, PowerPoint 4.0, HWP, Works, Lotus 1-2-3, Quattro Pro, Gnumeric, MSG | Formatos proprietários do WPS Office, HWPX, UOF, SXW, SXC, SXI, EML, PST, OST, MBOX, ICS, VCF, Primavera P6 (XER), GanttProject, Pages, Numbers, Keynote |
| **Tabelas de dados** | SQLite, Access, DBF, Parquet, Arrow, ORC, GraphPad Prism, LibreOffice Base, ONNX, EVTX, PCAP | SPSS, Stata, SAS, R (RDS, RDATA), Avro, Tableau, Anki, BSON, MessagePack, CBOR, PyTorch, GGUF, safetensors, GEDCOM, OriginLab OPJ, EVT |
| **Páginas da Web e código** | HTML, MHTML, Jupyter, JSON, linguagens de programação comuns, WARC, asciinema, ARC | R Markdown, Quarto, Mathematica (NB), MATLAB (MLX), WACZ, WEBARCHIVE, MAFF, PO, XLIFF, TMX, CER, P7B, TORRENT, ttyrec |
| **3D** | STL, OBJ, PLY, OFF, 3MF, glTF, GLB, STEP, IGES, FBX, USD, Gaussian splatting, DAE, 3DS, 3DM, X3D, Blender, FCStd, AMF, MD2, MDL, CityGML, CityJSON, LWO, LWS | IFC, VRML, Alembic, Maya (MA), SAT, BREP, PMX, PMD, MD3, VOX, GOX, Blockbench, Minecraft (SCHEM, LITEMATIC, NBT), Gmsh, Abaqus, Nastran, ANSYS, LS-DYNA, G-code, CTB |
| **Desenhos e mapas** | DWG, DXF, Gerber, GDSII, KiCad, draw.io, Excalidraw, GeoJSON, KML, GPX, Shapefile, GeoPackage, MBTiles, Visio (VSDX, VDX), ODG, Altium, Eagle, DWF, ChemDraw, BPMN, Dia, DST, PES, JEF, Tiled, LDtk, GML | Visio (VSD), EasyEDA, LTspice, DGN, GraphML, GEXF, tldraw, LightBurn, QGIS, WKT, WKB, E00, CZML, Surfer, Newick, NEXUS |
| **Fontes** | TTF, OTF, TTC, WOFF, WOFF2, EOT, PFB, GLYPHS | SFD, UFO, TTX |
| **Medicina e ciência** | DICOM, NIfTI, NRRD, MRC, FITS, VTK, HDF5, CZI, OMNIC, MiniSEED, WFDB, EDF, BrainVision, PDB, mmCIF, MMTF, FASTA, FASTQ, BAM, AB1, MF4 | JCAMP-DX, OPUS, XRDML, BRML, SAC, CML, VCF, SPICE RAW, Touchstone, OIF, OIB, ZVI, ABF, WDF |

- O layout de arquivos Word, PowerPoint, RTF, ODT e ODP e de páginas da Web é gerado em segundo plano pelo navegador Edge incluído no Windows. A rede não é acessada durante esse processo; por isso, as imagens externas das páginas da Web não são exibidas. As fórmulas de arquivos Markdown e Jupyter também são geradas pelo Edge; as que contêm comandos não suportados são exibidas como texto original.
- As animações Flash, os diagramas Mermaid e os formulários PDF dinâmicos (XFA) são exibidos pelo Ruffle, pelo Mermaid e pelo PDF.js incluídos no programa, executados em segundo plano no Edge, também sem acesso à rede. Os scripts de cálculo dos formulários dinâmicos são executados, mas nunca alteram o arquivo.
- Os projetos de edição de vídeo são exibidos como linha do tempo e lista de clipes, sem reproduzir as mídias. As macros e o código de documentos, notebooks e arquivos de modelos não são executados.
- WMV e WMA usam os decodificadores incluídos no Windows. Nas edições N do Windows, é necessário instalar antes o Media Feature Pack da Microsoft.
- As fontes não incorporadas a um arquivo PDF ou EPS são substituídas por fontes instaladas no sistema: uma fonte de mesmo nome, se houver, ou uma fonte semelhante, escolhida de acordo com o sistema de escrita e a aparência. Isso também se aplica a textos verticais.
- Se um arquivo PDF, EPUB, MOBI, AZW3, WebP ou do Office estiver incompleto, por exemplo após um download interrompido, o conteúdo disponível é exibido com uma indicação do que falta. Se a parte disponível não for suficiente para exibir algo, o arquivo não poderá ser aberto.
- Para abrir um PDF criptografado com certificado, o certificado correspondente deve estar no repositório de certificados do Windows e sua chave privada deve poder ser usada sem a digitação de um PIN.
- Os arquivos EPS e PS e os arquivos AI antigos são renderizados em segundo plano pelo [Ghostscript](https://www.ghostscript.com), que não tem acesso aos outros arquivos do usuário e [precisa ser compilado separadamente](#compilação).
- Os sólidos 3D em arquivos DWG são exibidos como estrutura de arame. As fórmulas do Excel mostram os resultados salvos no arquivo.
- Dos arquivos do SolidWorks, Inventor, CATIA, Revit, 3ds Max, InDesign e Adobe XD, somente a visualização incorporada é exibida.

Não há filmes reais disponíveis publicamente para teste em RealVideo 8–10 ou HD, as codificações usadas pela maioria dos arquivos RMVB. Até o momento, a decodificação foi comparada quadro a quadro com a do FFmpeg apenas com dados sintéticos, e os resultados foram idênticos. Também não há filmes reais em Dolby Vision Profile 5 disponíveis publicamente. Se um arquivo não for reproduzido, [relate o problema](https://github.com/matsuokajuri/Ariadne/issues).

**Ainda sem suporte**:

- Arquivos com proteção de direitos autorais (DRM) e documentos do Office protegidos pelo gerenciamento de direitos da Microsoft.
- BRAW da Blackmagic, R3D da RED e mapas ECW e MrSID: os termos de licença não permitem o suporte.
- Formulários, relatórios, macros e módulos de bancos de dados do Access e gráficos de mapa de documentos do Office.
- Vídeos AVS2 codificados por campos e vídeos AVS3 da fase 2.

Quando não é possível ler todo o conteúdo de um arquivo (por exemplo, se há apenas uma imagem de visualização, faltam fontes ou algumas formas não são exibidas), a indicação “Conteúdo incompleto” aparece ao lado do nome do arquivo; passe o mouse sobre ela para ver o motivo. Não há planos de oferecer suporte a arquivos compactados.

## Atalhos

| Atalhos | Função |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>←</kbd> <kbd>→</kbd> | Arquivo anterior, próximo arquivo; também <kbd>PgUp</kbd> <kbd>PgDn</kbd> para imagens, vídeo e música |
| <kbd>F</kbd> ou <kbd>F11</kbd> · <kbd>Esc</kbd> | Tela inteira · sair da tela inteira |
| <kbd>F5</kbd> | Apresentar slides, documentos e imagens |
| <kbd>+</kbd> <kbd>-</kbd> · <kbd>0</kbd> · <kbd>1</kbd> | Zoom · ajustar à janela · tamanho real |
| <kbd>C</kbd> · <kbd>L</kbd> · <kbd>I</kbd> | Sumário e miniaturas (para imagens, tira de filme na parte inferior) · camadas, partes e ângulos de visão · informações do arquivo |
| <kbd>Ctrl</kbd>+<kbd>F</kbd> · <kbd>F3</kbd> | Localizar · próxima ocorrência; com <kbd>Shift</kbd> pressionado, ocorrência anterior |
| <kbd>Ctrl</kbd>+<kbd>C</kbd> · <kbd>Ctrl</kbd>+<kbd>A</kbd> | Copiar o texto ou as células selecionadas, ou a imagem atual · selecionar tudo |
| <kbd>Ctrl</kbd>+<kbd>G</kbd> | Ir para uma página ou, em arquivos de texto, para uma linha |
| <kbd>Alt</kbd>+<kbd>←</kbd> | Voltar ao local anterior à abertura de um link |
| Botões laterais do mouse | Voltar à posição anterior à abertura de um link ou, se não houver, arquivo anterior · próximo arquivo |
| <kbd>F7</kbd> · <kbd>Shift</kbd>+<kbd>F10</kbd> | Navegação com cursor · Menu de atalho |
| <kbd>Ctrl</kbd>+<kbd>E</kbd> | Abrir o arquivo atual em um software de edição |
| <kbd>Ctrl</kbd>+<kbd>Enter</kbd> | Abrir o local do arquivo atual |
| <kbd>Ctrl</kbd>+<kbd>O</kbd> | Abrir um ou mais arquivos; também é possível arrastar arquivos para a janela |
| <kbd>Ctrl</kbd>+<kbd>,</kbd> | Configurações |

As demais teclas são usadas para navegar dentro do arquivo, e sua função depende do tipo de arquivo:

| Atalhos | Vídeo e música | Documentos, slides e e-books | Tabelas | Imagens |
|---|---|---|---|---|
| <kbd>←</kbd> <kbd>→</kbd> | Retroceder, avançar 5 segundos | Página anterior, próxima página | Uma célula à esquerda, à direita | Imagem anterior, próxima imagem |
| <kbd>↑</kbd> <kbd>↓</kbd> | Volume | Rolar para cima, para baixo | Uma célula acima, abaixo | Zoom |
| <kbd>Espaço</kbd> | Reproduzir/pausar | Rolar uma tela para baixo | Rolar uma tela para baixo | Reproduzir/pausar animação |
| <kbd>PgUp</kbd> <kbd>PgDn</kbd> | Arquivo anterior, próximo arquivo | Rolar uma tela para cima, para baixo | Rolar uma tela para cima, para baixo | Arquivo anterior, próximo arquivo |
| <kbd>Home</kbd> <kbd>End</kbd> | Reproduzir do início, último arquivo | Início, fim | Início, fim da linha | Primeiro, último arquivo |
| Roda do mouse | Volume | Rolar | Rolar | Zoom |

- Vídeo e música: <kbd>M</kbd> desativa o som; <kbd>[</kbd> <kbd>]</kbd> diminuem e aumentam a velocidade de reprodução; <kbd>V</kbd> mostra ou oculta as legendas; <kbd>Z</kbd> <kbd>X</kbd> adiantam e atrasam as legendas; <kbd>A</kbd> alterna a faixa de áudio; <kbd>B</kbd> define primeiro o início e depois o fim da repetição A-B e a desativa quando pressionada pela terceira vez; <kbd>,</kbd> <kbd>.</kbd> vão para o quadro anterior e para o próximo.
- Apresentação de slides: digite um número e pressione <kbd>Enter</kbd> para ir ao slide, <kbd>B</kbd> mostra uma tela preta e <kbd>W</kbd>, uma tela branca.
- Teclas de mídia: enquanto houver uma música ou um vídeo aberto, as teclas de mídia reproduzir/pausar, anterior e próximo do teclado funcionam mesmo com o Ariadne em segundo plano. O painel de mídia do sistema e a tela de bloqueio mostram o conteúdo em reprodução. É possível desativar esse recurso nas configurações.
- Imagens, vídeos e PDFs: <kbd>R</kbd> gira 90 graus. Imagens, desenhos e mapas: <kbd>D</kbd> mede distâncias; nas imagens, a cor sob o ponteiro também é exibida. Tabelas e desenhos: <kbd>Ctrl</kbd>+<kbd>PgUp</kbd> <kbd>PgDn</kbd> alternam entre as guias na parte inferior. Tabelas: mantenha <kbd>Shift</kbd> pressionado ao se mover para estender a seleção.
- Imagens longas: a roda do mouse, <kbd>↑</kbd> <kbd>↓</kbd> e <kbd>PgUp</kbd> <kbd>PgDn</kbd> rolam a imagem. <kbd>1</kbd> ajusta à largura e <kbd>0</kbd> mostra a imagem inteira.
- A roda do mouse altera o zoom em modelos 3D, desenhos e mapas; em exames de TC e outras tomografias, a roda do mouse e as teclas de direção percorrem os cortes. Rolar com <kbd>Ctrl</kbd> pressionado sempre altera o zoom.

## Configurações

<picture><source media="(prefers-color-scheme: dark)" srcset="../.github/assets/ariadne/settings/pt-BR-dark.webp"><img src="../.github/assets/ariadne/settings/pt-BR-light.webp" alt="Configurações: guias como Geral, Reprodução, Som e Legendas à esquerda; configurações de estilo das legendas à direita, com uma visualização sobre a imagem atual na parte superior" width="880"></picture>

Clique no botão de engrenagem no canto superior direito para abrir as configurações. A maioria das alterações entra em vigor imediatamente, sem confirmação. A caixa de pesquisa no canto superior esquerdo permite encontrar configurações específicas.

| Guia | Principais configurações |
|---|---|
| Geral | Idioma da interface, tema, efeito de vidro, animações da interface, janela sempre visível, comportamento ao abrir outro arquivo, classificação dos arquivos, registro das posições de exibição e reprodução, associações de arquivo, software de edição para cada tipo de arquivo |
| Reprodução | Ação ao final da reprodução, intervalo de avanço e retrocesso, funções da roda e dos cliques do mouse, brilho e contraste, decodificação por hardware, desentrelaçamento |
| Som | Dispositivo de saída, equalizador de dez bandas, balanço, realce de voz, nivelamento de volume, volume máximo (até 200%), banco de sons MIDI |
| Legendas | Idioma preferencial; fonte, tamanho, cor, contorno e plano de fundo; posição |
| Imagens | Tamanho inicial, função da roda do mouse, plano de fundo das áreas transparentes, preservação das bordas dos pixels ao ampliar, tempo por imagem na apresentação de slides |
| Documentos e e-books | Modo de paginação e cor da página; fonte, espaçamento entre linhas e margens de e-books; realce de sintaxe e números de linha em códigos |
| Atalhos | A maioria dos atalhos pode ser personalizada; em caso de conflito, é indicada a função que já usa o atalho |

As configurações, o histórico e os registros de falhas são armazenados em `%LOCALAPPDATA%\Ariadne`. As configurações padrão podem ser restauradas com um clique.

Exceto pela verificação de atualizações, o Ariadne não acessa a rede. A verificação ocorre no máximo uma vez por dia, consulta no GitHub apenas o número da versão mais recente e não envia arquivos nem dados de uso. Ela pode ser desativada na guia “Sobre”.

### Idioma

A interface está disponível em 20 idiomas: 简体中文, 繁體中文, English, 日本語, 한국어, Deutsch, Español, Français, Italiano, Português (Brasil), Polski, Русский, Українська, Türkçe, Tiếng Việt, Bahasa Indonesia, ไทย, हिन्दी, বাংলা e العربية.

Por padrão, é usado o idioma de exibição do Windows ou, se não houver suporte para ele, o inglês. Para alterá-lo, selecione outro “Idioma” na guia “Geral”; a alteração entra em vigor imediatamente. O idioma de legenda preferencial acompanha, por padrão, o idioma da interface, mas também pode ser definido separadamente.

Os textos da interface e os arquivos README em idiomas diferentes do chinês simplificado foram traduzidos por IA e ainda não foram revisados por falantes nativos. Se encontrar um erro, [informe-o](https://github.com/matsuokajuri/Ariadne/issues/new?template=translation.yml) ou [edite a tradução diretamente](../CONTRIBUTING.md#翻译) (guia em chinês).

### Associações de arquivo

Para definir o Ariadne como aplicativo padrão para abrir arquivos:

1. Ative “Registrar associações de arquivo” na guia “Geral”.
2. Clique em uma categoria, como vídeos ou imagens, e ative todos os formatos, desative todos ou escolha os formatos a serem associados.
3. Clique em “Abrir Configurações do Windows…” e, nas Configurações do Windows, selecione o Ariadne para os formatos desejados. Os aplicativos padrão só podem ser definidos pelo usuário nas Configurações do Windows.

Esta função fica desativada por padrão. Quando ela é ativada, as informações de registro são adicionadas somente ao Registro do usuário atual (`HKEY_CURRENT_USER`), e as entradas de outros programas não são modificadas; quando é desativada, tudo o que foi adicionado é removido. Se o `ariadne.exe` for movido, basta executá-lo uma vez para atualizar as informações. Desative esta função antes de excluir o programa.

## Compilação

O Ariadne está em um estágio inicial de desenvolvimento. Ainda não há um instalador disponível, e os testes foram feitos apenas no Windows 11 de 64 bits.

1. Instale o [Rust](https://rustup.rs). A versão necessária é especificada em `rust-toolchain.toml` e é instalada automaticamente durante a primeira compilação.
2. Instale as [Ferramentas de Build do Visual Studio 2022](https://visualstudio.microsoft.com/downloads/) e selecione “Desenvolvimento para desktop com C++”.
3. Compile o programa:

```powershell
git clone https://github.com/matsuokajuri/Ariadne.git
cd Ariadne
cargo build --profile dist -p ariadne
```

O resultado da compilação é `target\dist\ariadne.exe`. A primeira compilação inclui mais de quinhentas dependências e leva vários minutos. Durante o desenvolvimento, `--profile dist` pode ser omitido para reduzir o tempo de compilação; o programa gerado é um pouco mais lento e fica em `target\debug`.

Para ver arquivos EPS, PS e arquivos AI antigos, também é necessário compilar o Ghostscript, o que leva cerca de três minutos. O script a seguir baixa o código-fonte do site oficial e coloca o resultado da compilação na pasta do `ariadne.exe`:

```powershell
pwsh app/ghostscript.ps1
```

> Se o vinculador apresentar o erro `LNK1104`, o caminho da pasta geralmente é longo demais. Use um caminho mais curto, como `C:\src`.

Antes de contribuir, leia o [guia de contribuição](../CONTRIBUTING.md) (em chinês).

## Nome e ícone

Na mitologia grega, Ariadne deu a Teseu um novelo de fio que o ajudou a sair do labirinto. O ícone também é formado por um único fio: suas ondulações são, ao mesmo tempo, uma cadeia de montanhas e uma onda sonora; em seguida, o fio se transforma em linhas de texto e, acima, há um sol.

## Relação com o Specular

A decodificação, o mecanismo de reprodução e a decodificação por hardware do Ariadne vêm do [Specular](https://github.com/amazynk/specular), um visualizador compatível com mais de quatrocentos formatos. A interface, o modo de operação e páginas como as de MIDI e de letras de música foram desenvolvidos do zero e estão em [`app/ariadne`](../app/ariadne). Agradecimentos aos autores do Specular.

Este repositório mantém todo o código e o histórico de commits do Specular para que atualizações futuras possam ser mescladas. `docs/`, `HACKING.md` e `CHANGELOG.md` são documentos do Specular e não se referem ao Ariadne. O Ariadne não é um projeto oficial do Specular. [Relate os problemas neste repositório](https://github.com/matsuokajuri/Ariadne/issues), e não ao Specular.

## Licença

O código próprio do Ariadne (pasta `app`) e o programa compilado são distribuídos sob a licença [GPL-3.0](../LICENSE). As partes provenientes do Specular permanecem sob a licença [MIT](../LICENSE-MIT).

Obras de terceiros utilizadas:

| | Finalidade | Licença |
|---|---|---|
| [Slint](https://slint.dev) | Interface | GPL-3.0 |
| Decodificadores e demultiplexadores do [FFmpeg](https://ffmpeg.org) 9.1 | RealVideo, RealAudio, DNxHD e formatos de áudio e vídeo sem suporte no Specular | LGPL-2.1 ou posterior; código-fonte e alterações em [`third_party/ffmpeg`](../third_party/ffmpeg) |
| [Ghostscript](https://www.ghostscript.com) 10.08.1 | EPS, PS, arquivos AI antigos | AGPL-3.0; [código-fonte oficial](https://github.com/ArtifexSoftware/ghostpdl-downloads/releases/tag/gs10081), [alterações feitas neste projeto](../app/ghostscript.patch) |
| [acadrust](https://crates.io/crates/acadrust) | DWG | MPL-2.0 |
| [truehd](https://crates.io/crates/truehd) | Dolby TrueHD | Apache-2.0 |
| Nomes de lugares do [GeoNames](https://www.geonames.org) | Consulta offline do local de captura de uma foto com base nas coordenadas | CC BY 4.0 |
| [MuseScore General](https://ftp.osuosl.org/pub/musescore/soundfont/MuseScore_General/) 0.2 | Sons de instrumentos MIDI | [MIT](../app/ariadne/sounds/MuseScore_General_License.md) |

As mais de quatrocentas bibliotecas incluídas no programa e o texto completo de suas licenças estão listados em [`app/THIRD-PARTY.md`](../app/THIRD-PARTY.md) (em chinês; textos das licenças no idioma original).

<a href="https://slint.dev"><picture><source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-dark.svg"><img src="https://raw.githubusercontent.com/slint-ui/slint/master/logo/MadeWithSlint-logo-light.svg" alt="Made with Slint" height="64"></picture></a>
