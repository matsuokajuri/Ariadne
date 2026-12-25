# Specular metadata panel — Indonesian.

## Summary group titles

group-camera = Kamera
group-exposure = Eksposur
group-lens = Lensa
group-date = Tanggal dan waktu
group-location = Lokasi
group-drone = Drone
label-gimbal = Gimbal
label-flight = Pesawat
label-relative-altitude = Di atas titik lepas landas
drone-attitude = yaw { $yaw }, pitch { $pitch }, roll { $roll }
label-thermal-data = Suhu
drone-thermal-refused = Tidak ditampilkan: lisensi SDK DJI tidak mengizinkannya
drone-thermal-refused-detail = Pembacaan suhu DJI memerlukan Thermal SDK dari DJI, yang lisensinya hanya mencakup program yang dibuat sendiri. Gambar dan metadatanya ditampilkan.
group-image = Gambar
group-file = File
group-rights = Hak dan deskripsi
group-credentials = Kredensial konten
group-medical = Citra medis
group-inspection = Komponen dan inspeksi
group-nde-image = Citra inspeksi (DICONDE)
group-industrial-image = Citra inspeksi
group-science = Citra ilmiah
group-em = Mikroskopi elektron
group-spm = Mikroskopi probe pemindai
group-slide = Slide
group-microscopy = Mikroskopi
group-diffraction = Difraksi
group-surface = Topografi permukaan
group-ebsd = Difraksi hamburan balik elektron
group-seismic = Data seismik
group-asdf = ASDF
group-root = ROOT
group-casa = Citra CASA
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = Traktografi
group-annotations = Anotasi
group-mass-spec = Pencitraan spektrometri massa
group-thermal = Citra termal
group-cytometry = Sitometri alir
group-spectroscopy = Spektroskopi
group-ugrid = Mesh tak terstruktur
group-drawing = Gambar teknik
group-volume = Volume

## Summary item labels

label-camera = Kamera
label-software = Perangkat lunak
label-application = Aplikasi
label-shutter = Kecepatan rana
label-aperture = Apertur
label-iso = ISO
label-focal-length = Panjang fokus
label-exposure-bias = Kompensasi eksposur
label-program = Mode
label-metering = Pengukuran cahaya
label-white-balance = Keseimbangan putih
label-flash = Lampu kilat
label-lens = Lensa
label-lens-make = Produsen lensa
label-lens-range = Rentang lensa
label-focus-mode = Mode fokus
label-stabilisation = Stabilisasi gambar
label-taken = Tanggal pengambilan
label-digitised = Tanggal digitalisasi
label-edited = Terakhir diedit
label-place = Tempat
label-coordinates = Koordinat
label-altitude = Ketinggian
label-direction = Arah
label-accuracy = Akurasi
label-gps-time = Waktu GPS
label-dimensions = Dimensi
label-encoding = Pengodean
label-motion = Gerakan
motion-kind-motion-photo = Motion Photo
motion-kind-micro-video = Motion Photo (MicroVideo)
motion-kind-samsung = Samsung Motion Photo
motion-kind-live-photo = Live Photo
motion-duration = { $seconds } dtk
label-colour-profile = Profil warna
label-orientation = Orientasi
label-file-name = Nama
label-folder = Folder
label-file-size = Ukuran
label-format = Format
label-modified = Tanggal diubah
label-title = Judul
label-description = Deskripsi
label-creator = Pembuat
label-copyright = Hak cipta
label-keywords = Kata kunci
label-rating = Peringkat
label-colour-label = Label
label-credentials = Kredensial konten

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0 (gambar utama)
fields-exif = Exif
fields-gps = GPS
fields-interop = Interoperabilitas
fields-ifd1 = IFD1 (gambar mini)
fields-icc = Header profil ICC
fields-xmp = XMP: { $namespace } ({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] Dasar
    [xmpRights] Hak
    [xmpMM] Manajemen media
    [xmpDM] Media dinamis
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] Aksesori kamera
    [photoshop] Photoshop
    [crs] Pengaturan Camera Raw
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] Lisensi PLUS
    [GPano] Foto bola
    [GCamera] Kamera Google
    [hdrgm] Peta gain HDR
    [mwg-rs] Wilayah
    [pdf] PDF
    [stEvt] Peristiwa sumber daya
    [stRef] Referensi sumber daya
   *[other] Lainnya
}
unknown-tag = Tag tidak dikenal { $number } ({ $context })
blob-bytes = ({ $num } byte)
maker-note-bytes = ({ $num } byte, catatan produsen, tidak didekodekan)
more-values = { $shown }, … ({ $total } nilai)

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } dtk
exposure-time-seconds = { $seconds } dtk
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm (setara { $equiv } mm)
focal-length-equiv-only = setara { $equiv } mm
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] Manual
    [2] Program (otomatis)
    [3] Prioritas apertur
    [4] Prioritas rana
    [5] Kreatif (kedalaman bidang)
    [6] Aksi (rana cepat)
    [7] Potret
    [8] Lanskap
   *[other] Tidak diketahui
}
metering-mode = { $value ->
    [1] Rata-rata
    [2] Rata-rata berbobot tengah
    [3] Titik
    [4] Multititik
    [5] Matriks (evaluatif)
    [6] Parsial
   *[other] Lainnya
}
canon-focus-mode = { $value ->
    [0] One-shot AF
    [1] AI Servo AF
    [2] AI Focus AF
    [3] Fokus manual
    [4] Tunggal
    [5] Berkelanjutan
    [6] Fokus manual
    [16] Pan focus
    [256] One-shot AF (live view)
    [257] AI Servo AF (live view)
    [258] AI Focus AF (live view)
    [512] Fokus snap film
    [519] Movie Servo AF
   *[other] Lainnya
}
canon-stabilisation = { $value ->
    [0] Nonaktif
    [1] Aktif
    [2] Hanya saat memotret
    [3] Panning
    [4] Dinamis
    [256] Nonaktif
    [257] Aktif
    [258] Hanya saat memotret
    [259] Panning
    [260] Dinamis
   *[other] Lainnya
}
panasonic-focus-mode = { $value ->
    [1] Otomatis
    [2] Fokus manual
    [4] Otomatis (tombol fokus)
    [5] Otomatis (berkelanjutan)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] Lainnya
}
panasonic-stabilisation = { $value ->
    [2] Aktif (optik)
    [3] Nonaktif
    [4] Aktif (mode 2)
    [5] Aktif (optik, panning)
    [6] Aktif (hanya bodi)
    [7] Aktif (hanya bodi, panning)
    [9] Dual IS
    [10] Dual IS (panning)
    [11] Dual IS 2
    [12] Dual IS 2 (panning)
   *[other] Lainnya
}
label-comment = Komentar
fields-tags = Tag { $kind }
group-picture = Pengaturan gambar
fields-fujifilm = Catatan produsen Fujifilm
label-film-simulation = Simulasi film
label-dynamic-range = Rentang dinamis
label-highlight-tone = Area terang
label-shadow-tone = Area gelap
label-colour-setting = Warna
label-sharpness = Ketajaman
label-noise-reduction = Pengurangan derau
label-clarity = Kejernihan
label-grain-effect = Efek butiran
label-colour-chrome = Color Chrome
label-colour-chrome-blue = Color Chrome biru
label-shutter-type = Jenis rana
label-drive-mode = Mode pengambilan
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia (standar)
    [256] Potret studio
    [272] Potret studio (saturasi lebih tinggi)
    [288] Astia (lembut)
    [304] Potret studio (lebih tajam)
    [512] Velvia (cerah)
    [768] Potret studio Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] Lainnya
}
fuji-monochrome = { $value ->
    [768] Monokrom
    [769] Monokrom, filter merah
    [770] Monokrom, filter kuning
    [771] Monokrom, filter hijau
    [784] Sepia
    [1280] Acros
    [1281] Acros, filter merah
    [1282] Acros, filter kuning
    [1283] Acros, filter hijau
   *[other] Monokrom
}
fuji-white-balance = { $value ->
    [0] Otomatis
    [1] Otomatis (prioritas putih)
    [2] Otomatis (prioritas suasana)
    [256] Cahaya siang
    [512] Berawan
    [768] Fluoresen cahaya siang
    [769] Fluoresen putih siang
    [770] Fluoresen putih
    [771] Fluoresen putih hangat
    [772] Fluoresen putih hangat ruang keluarga
    [1024] Lampu pijar
    [1280] Lampu kilat
    [1536] Bawah air
    [3840] Kustom 1
    [3841] Kustom 2
    [3842] Kustom 3
    [3843] Kustom 4
    [3844] Kustom 5
    [4080] Suhu warna
   *[other] Lainnya
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = Otomatis (DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] Otomatis
    [256] Standar (DR100)
    [512] Lebar 1 (DR230)
    [513] Lebar 2 (DR400)
   *[other] Lainnya
}
fuji-effect = { $value ->
    [0] Nonaktif
    [32] Lemah
    [64] Kuat
   *[other] Lainnya
}
fuji-grain-size = { $value ->
    [16] kecil
    [32] besar
   *[other] lainnya
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] Mekanis
    [1] Elektronik
    [2] Elektronik (eksposur panjang)
    [3] Tirai depan elektronik
   *[other] Lainnya
}
fuji-drive-mode = { $value ->
    [0] Bingkai tunggal
    [1] Berkelanjutan, kecepatan rendah
    [2] Berkelanjutan, kecepatan tinggi
   *[other] Lainnya
}
fuji-focus-mode = { $value ->
    [0] Manual
    [1] AF-S
    [2] AF-C
    [100] Otomatis
    [101] Manual
   *[other] Lainnya
}
fuji-stabilisation = { $kind } ({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] Tidak ada
    [1] Optik
    [2] Pergeseran sensor
    [3] Lensa
    [258] Pergeseran sensor dan digital
    [512] Digital
   *[other] Lainnya
}
fuji-stabilisation-mode = { $value ->
    [0] Nonaktif
    [1] aktif, berkelanjutan
    [2] aktif, saat memotret
   *[other] Lainnya
}
light-source = { $value ->
    [1] Cahaya siang
    [2] Fluoresen
    [3] Tungsten
    [4] Lampu kilat
    [9] Cuaca cerah
    [10] Berawan
    [11] Teduh
    [12] Fluoresen cahaya siang
    [13] Fluoresen putih siang
    [14] Fluoresen putih dingin
    [15] Fluoresen putih
    [16] Fluoresen putih hangat
    [17] Cahaya standar A
    [18] Cahaya standar B
    [19] Cahaya standar C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] Tungsten studio
   *[other] Lainnya
}
white-balance-auto = Otomatis
white-balance-manual = Manual
white-balance-manual-with-light = Manual ({ $light })
flash-none = Tidak ada fungsi lampu kilat
flash-fired = Lampu kilat menyala
flash-not-fired = Lampu kilat tidak menyala
flash-forced-on = dipaksa aktif
flash-forced-off = dipaksa nonaktif
flash-auto = mode otomatis
flash-return-not-detected = cahaya pantulan tidak terdeteksi
flash-return-detected = cahaya pantulan terdeteksi
flash-red-eye = pengurangan mata merah

## Lens

lens-focal-single = { $mm } mm
lens-focal-range = { $min }–{ $max } mm
lens-aperture-single = f/{ $f }
lens-aperture-range = f/{ $min }–{ $max }
lens-range = { $focal } { $aperture }

## Date and time

date-with-weekday = { $weekday }, { $date }
date-time = { $date }, { $time }
date-time-zone = { $datetime } ({ $zone })
zone-utc = UTC
zone-offset = UTC{ $offset }
gps-date-time = { $date }, { $time } UTC
detail-zone-from-gps = Zona waktu ditentukan dari jam GPS

## Location

coordinates = { $lat }° { $latRef ->
    [south] LS
   *[north] LU
}, { $lon }° { $lonRef ->
    [west] BB
   *[east] BT
}
altitude = { $ref ->
    [above] { $m } m di atas permukaan laut
    [below] { $m } m di bawah permukaan laut
   *[sea] Pada permukaan laut
}
compass-point = { $point ->
    [n] utara
    [nne] utara timur laut
    [ne] timur laut
    [ene] timur timur laut
    [e] timur
    [ese] timur tenggara
    [se] tenggara
    [sse] selatan tenggara
    [s] selatan
    [ssw] selatan barat daya
    [sw] barat daya
    [wsw] barat barat daya
    [w] barat
    [wnw] barat barat laut
    [nw] barat laut
   *[nnw] utara barat laut
}
facing = Menghadap { $point } ({ $degrees }°)
detail-true-north = Relatif terhadap utara sejati
detail-magnetic-north = Relatif terhadap utara magnetis
accuracy = ±{ $m } m
distance-km = { $km } km
place = { $city }, { $country }
place-city-only = { $city }
place-near = dekat { $place }
place-detail = { $areas } · { $distance } dari { $city }
place-detail-distance = { $distance } dari { $city }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height } ({ $mp } MP)
encoding-bit-depth = { $bits }-bit
encoding-progressive = { $format }, progresif
encoding-baseline = { $format }, baseline
encoding-hierarchical = { $format }, hierarkis
encoding-alpha = { $format } dengan { $alpha ->
    [premultiplied] alfa premultiplied
    [transparency] transparansi
   *[alpha] alfa
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] Skala abu-abu
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] Warna terindeks
    [Multichannel] Multisaluran
    [Duotone] Duotone
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] Luminans/kroma (YC)
    [Bayer] Data mentah Bayer
    [X-Trans] Data mentah X-Trans
    [CFA] Data mentah larik filter warna
    [LinearRaw] Data mentah linear
    [RGBE] RGBE (eksponen bersama)
    [XYZE] XYZE (eksponen bersama)
    [R] Satu saluran (R)
    [RG] Dua saluran (RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB (dari tag EXIF; tanpa profil yang disematkan)
orientation = { $value ->
    [1] Tegak (tidak perlu rotasi)
    [2] Dicerminkan horizontal (diterapkan)
    [3] Dirotasi 180° (diterapkan)
    [4] Dicerminkan vertikal (diterapkan)
    [5] Dicerminkan horizontal dan dirotasi 90° berlawanan arah jarum jam (diterapkan)
    [6] Dirotasi 90° searah jarum jam (diterapkan)
    [7] Dicerminkan horizontal dan dirotasi 90° searah jarum jam (diterapkan)
    [8] Dirotasi 90° berlawanan arah jarum jam (diterapkan)
   *[other] Tidak diketahui ({ $value })
}
orientation-short = { $value ->
    [1] Tegak
    [2] Dicerminkan horizontal
    [3] Dirotasi 180°
    [4] Dicerminkan vertikal
    [5] Dicerminkan horizontal dan dirotasi 90° berlawanan arah jarum jam
    [6] Dirotasi 90° searah jarum jam
    [7] Dicerminkan horizontal dan dirotasi 90° searah jarum jam
    [8] Dirotasi 90° berlawanan arah jarum jam
   *[other] nilai { $value }
}

## File

file-size-bytes = { $num } byte
file-size-unit = { $num } { $unit ->
    [kb] KB
    [mb] MB
    [gb] GB
    [tb] TB
   *[pb] PB
}

## Rights

rating-rejected = Ditolak
rating-stars = { $stars } ({ $n } dari 5)

## Content credentials

c2pa-present = Ada (tidak diverifikasi)
c2pa-detail = File ini memuat manifes C2PA; tanda tangannya belum diperiksa.

## ICC header values

icc-class = { $class ->
    [scnr] Perangkat input
    [mntr] Perangkat tampilan
    [prtr] Perangkat output
    [link] Tautan perangkat
    [spac] Ruang warna
    [abst] Abstrak
    [nmcl] Warna bernama
   *[other] Tidak diketahui
}
icc-intent = { $intent ->
    [0] Perseptual
    [1] Kolorimetri relatif
    [2] Saturasi
    [3] Kolorimetri absolut
   *[other] Tidak diketahui
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] Tidak disebutkan
   *[other] Tidak diketahui
}
icc-coded = { $name } ({ $code })

## Medical images (DICOM)

label-modality = Modalitas
label-body-part = Bagian tubuh
label-study = Studi
label-series = Seri
label-slice-thickness = Ketebalan irisan
label-pixel-spacing = Jarak antarpiksel
label-imager-pixel-spacing = Jarak antarpiksel detektor
label-frames = Bingkai
label-transfer-syntax = Sintaksis transfer
label-document = Dokumen
label-document-type = Jenis dokumen
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name } (kompresi lossy)
detail-pixel-spacing = Jarak antara pusat piksel pada pasien (baris × kolom).
detail-pixel-spacing-object = Jarak antara pusat piksel pada objek (baris × kolom).
detail-imager-pixel-spacing = Diukur pada detektor, tanpa koreksi pembesaran: jarak pada pasien biasanya lebih kecil.

## Industrial inspection (DICONDE)

label-nde-component-shape = Bentuk komponen
label-nde-component-manufacturer = Produsen komponen
label-nde-material = Material
label-nde-thickness = Ketebalan material
label-nde-pipe-diameter = Diameter pipa
label-nde-source = Sumber
label-nde-environment = Lingkungan
label-nde-iqi = Indikator kualitas citra
label-nde-indications = Indikasi
label-nde-standard = Standar

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = Ukuran voksel
label-data-type = Jenis data
label-time-points = Titik waktu
label-orientation-source = Sumber orientasi
label-intent = Nilai
label-compression = Kompresi
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = sform NIfTI
volume-orient-qform = qform NIfTI
volume-orient-analyze = Header Analyze (tidak andal)
volume-orient-space = Arah ruang NRRD
volume-orient-transform = Transformasi MetaImage
volume-orient-spacings = Hanya jarak antarvoksel
volume-orient-none = Tidak disebutkan
volume-orient-vox2ras = vox2ras FreeSurfer
volume-orient-mgh-default = Default FreeSurfer (tidak andal)
volume-orient-minc = Kosinus arah dimensi MINC
volume-orient-object = Koordinat objek (tanpa orientasi pasien)
volume-orient-parrec = Angulasi dan offset pusat Philips
volume-orient-ecat = Ukuran voksel dan offset ECAT (tidak andal)
volume-content-projections = Proyeksi (pemindaian mentah)
volume-content-reconstruction = Volume hasil rekonstruksi
volume-coords-rectilinear = Rektilinear (jarak tidak seragam, ditampilkan seragam)
label-volume-tr = Waktu repetisi
label-volume-te = Waktu gema
label-volume-ti = Waktu inversi
label-volume-flip = Sudut flip
label-volume-fov = Bidang pandang
label-volume-field = Kuat medan
label-volume-pedir = Pengodean fase
label-volume-cmdline = Baris perintah
label-volume-xform = Transformasi Talairach
label-volume-content = Isi
label-volume-projections = Proyeksi
label-volume-angles = Rentang rotasi
label-volume-angle-step = Langkah rotasi
label-volume-kv = Tegangan tabung
label-volume-current = Arus tabung
label-volume-power = Daya sumber
label-volume-exposure = Eksposur
label-volume-sod = Sumber ke objek
label-volume-odd = Objek ke detektor
label-volume-sdd = Sumber ke detektor
label-volume-magnification = Pembesaran optik
label-volume-binning = Binning
label-volume-objective = Objektif
label-volume-filter = Filter sumber
label-volume-camera = Detektor
label-volume-instrument = Instrumen
label-volume-software = Perangkat lunak
label-volume-date = Tanggal akuisisi
label-volume-ring = Koreksi artefak cincin
label-volume-smoothing = Penghalusan
label-volume-coords = Kisi
label-volume-eye = Mata
label-volume-technique = Teknik
label-volume-version = Versi format
label-volume-isotope = Isotop
label-volume-tracer = Perunut
label-volume-units = Satuan
volume-eye-right = Kanan (OD)
volume-eye-left = Kiri (OS)
detail-volume-unreliable = File ini tidak menyebutkan arah sumbunya pada pasien: kiri dan kanan mungkin tertukar, sehingga label orientasi tidak ditampilkan.
detail-volume-object = Sumbu ini adalah sumbu pemindai, bukan sumbu pasien, sehingga label orientasi tidak ditampilkan.

## Scientific images (FITS, XISF)

label-object = Objek
label-telescope = Teleskop
label-instrument = Instrumen
label-filter = Filter
label-observed = Tanggal pengamatan
label-exposure-time = Eksposur
label-sample = Sampel
label-unit = Satuan
label-hdu = Ekstensi
label-centre = Pusat
label-centre-deg = Pusat (derajat)
label-frame = Kerangka koordinat
science-frame-galactic = Galaktik
science-frame-ecliptic = Ekliptika
label-projection = Proyeksi
label-pixel-scale = Skala piksel
science-seconds = { $seconds } dtk
science-arcsec-px = { $arcsec }″ per piksel
label-distortion = Distorsi
label-wcs = Koordinat dunia
science-wcs-unsupported = Tidak didukung: { $reason }
science-wcs-approximate = Perkiraan (hanya arah bidik, tanpa distorsi)
label-observer = Pengamat
label-bayer = Pola Bayer
label-capture-start = Mulai perekaman (UTC)
label-capture-end = Akhir perekaman (UTC)
label-frame-rate = Kecepatan bingkai
science-fps = { $fps } bingkai/dtk
science-frames-cut = { $frames } dari { $declared }
label-dataset = Himpunan data
label-pixel-size = Ukuran piksel
science-pixel-size = { $size } { $unit } per piksel
label-microscope = Mikroskop
label-voltage = Tegangan akselerasi
label-magnification = Pembesaran
label-imaging-mode = Mode
label-detector = Detektor
label-acquired = Tanggal akuisisi
label-field-of-view = Bidang pandang
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = Produsen
label-scanner = Pemindai
label-objective = Objektif
label-pyramid-levels = Tingkat
label-emissivity = Emisivitas
label-object-distance = Jarak objek
label-reflected-temperature = Suhu pantulan
label-atmospheric-temperature = Suhu atmosfer
label-humidity = Kelembapan relatif
label-raw-range = Rentang nilai mentah
label-temperature-range = Rentang suhu
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = Panjang gelombang
xtal-angstrom = { $value } Å
label-photon-energy = Energi foton
xtal-kev = { $value } keV
label-detector-distance = Jarak detektor
xtal-mm = { $value } mm
label-beam-centre = Pusat berkas
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = 2θ detektor
xtal-degrees = { $value }°
label-phi = Phi (φ)
label-omega = Omega (ω)
label-chi = Chi (χ)
label-kappa = Kappa (κ)
label-oscillation = Osilasi
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $start }° + { $width }° terhadap { $axis }
label-overload = Batas saturasi
label-resolution = Resolusi
xtal-resolution = { $edge } Å di tepi, { $corner } Å di sudut
label-geometry = Geometri
xtal-curved = Pelat citra lengkung: tanpa cincin q, d, atau resolusi
xtal-incomplete = Header tidak lengkap: tanpa cincin q, d, atau resolusi
fields-science-header = Header { $format }
fields-asdf-tree = Pohon ASDF
label-asdf-model = Model data
label-asdf-version = Versi file
label-asdf-standard = ASDF Standard
label-asdf-library = Ditulis oleh
fields-root-keys = Kunci ROOT
label-root-version = Versi ROOT
label-root-compression = Kompresi
label-root-keys = Kunci
label-root-class = Kelas
label-root-name = Nama
label-root-title = Judul
label-root-entries = Entri
label-root-sum-weights = Jumlah bobot
label-root-points = Titik
label-root-axis = Sumbu { $axis }
root-axis-fixed = { $quantity }: { $bins } bin, { $min } hingga { $max }
root-axis-variable = { $quantity }: { $bins } bin variabel, { $min } hingga { $max }
label-root-mean-rms = Rata-rata dan RMS { $axis }
root-mean-rms = { $mean } ± { $rms }
label-root-trees = Tree
root-tree = { $name } ({ $entries } entri)
label-casa-type = Jenis citra
casa-type-image = Citra terestorasi
casa-type-residual = Residu
casa-type-model = Model
casa-type-pb = Berkas primer
casa-type-mask = Masker clean
casa-type-psf = Fungsi sebaran titik
casa-type-sumwt = Jumlah bobot
casa-type-weight = Bobot
label-casa-beam = Berkas restorasi
casa-beam = { $major }″ × { $minor }″, PA { $pa }°
label-casa-plane-beams = Berkas per bidang
casa-plane-beams = { $count } berkas, sumbu mayor { $min }″ hingga { $max }″
label-casa-rest-frequency = Frekuensi diam
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = Kerangka spektral
label-casa-velocity = Definisi kecepatan
casa-velocity-radio = Radio
casa-velocity-optical = Optik
casa-velocity-relativistic = Relativistik
label-casa-mask = Masker default
label-casa-storage = Penyimpanan
casa-storage-big = { $manager }, big-endian
casa-storage-little = { $manager }, little-endian
label-ugrid-name = Mesh
label-ugrid-convention = Konvensi
label-ugrid-nodes = Simpul
label-ugrid-faces = Bidang
label-ugrid-edges = Tepi
label-ugrid-shapes = Bentuk bidang
label-ugrid-coordinates = Koordinat
label-ugrid-values = Letak nilai
label-ugrid-split = Dibagi untuk penggambaran
ugrid-triangles = { $count } segitiga
ugrid-quads = { $count } segi empat
ugrid-polygons = { $count } poligon dengan maksimum { $max } simpul
ugrid-lonlat = Bujur dan lintang
ugrid-projected = x dan y terproyeksi
ugrid-projected-unit = x dan y terproyeksi ({ $unit })
ugrid-on-faces = Bidang (digambar rata)
ugrid-on-nodes = Simpul (diinterpolasi di seluruh bidang)
ugrid-grid-only = Tidak ada: gambar menampilkan jumlah simpul per bidang
ugrid-split = { $count } bidang di antimeridian atau kutub
label-annotation-file = File
annotation-source = { $file } ({ $format })
label-annotation-shapes = Bentuk
label-annotation-groups = Grup
label-annotation-skipped = Tidak disertakan
annotation-polygon = Poligon
annotation-polyline = Garis
annotation-rectangle = Persegi panjang
annotation-ellipse = Elips
annotation-point = Titik
annotation-points = Titik
annotation-ruler = Penggaris
annotation-arrow = Panah
annotation-more = dan { $count } lainnya
fields-annotations-header = Anotasi dalam { $file }
label-drawing-version = Versi
label-drawing-units = Satuan
label-drawing-extents = Batas
label-drawing-sheet = Lembar
label-drawing-layouts = Tata letak
label-drawing-layers = Lapisan
label-drawing-entities = Entitas
label-drawing-codepage = Halaman kode
label-drawing-missing-fonts = Font pengganti
drawing-missing-font = { $file } (gaya { $styles }), digambar dengan { $substitute }
drawing-missing-bigfont = { $file } (gaya { $styles }), digambar dengan font cadangan
label-survey-crs = Sistem koordinat
survey-crs-none = Tidak disebutkan
label-survey-project = Nama proyek
label-survey-application = Ditulis oleh
label-survey-surface = Permukaan
survey-surface = { $name }: { $points } titik, { $triangles } segitiga; luas proyeksi { $area } { $unit }², luas permukaan { $area3d } { $unit }²; { $volume } { $unit }³ di atas titik terendah; elevasi { $zmin }–{ $zmax } { $unit }; kontur setiap { $interval } { $unit }
label-survey-alignment = Alinyemen
survey-alignment = { $name }: { $length } { $unit }, stasiun { $start } hingga { $end }
label-drawing-shx-fonts = Font SHX
label-drawing-warnings = Masalah
label-plot-paper = Kertas
plot-page-of = { $page } dari { $pages }
label-plot-page = Halaman
label-plot-pens = Pena yang digunakan
label-plot-job = Tugas printer
label-plot-items = Item yang digambar
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = Model
drawing-layers-off = { $num }, { $off } nonaktif atau dibekukan
drawing-units = { $code ->
    [1] Inci
    [2] Kaki
    [3] Mil
    [4] Milimeter
    [5] Sentimeter
    [6] Meter
    [7] Kilometer
    [8] Mikroinci
    [9] Mil (seperseribu inci)
    [10] Yard
    [11] Ångström
    [12] Nanometer
    [13] Mikron
    [14] Desimeter
    [15] Dekameter
    [16] Hektometer
    [17] Gigameter
    [18] Satuan astronomi
    [19] Tahun cahaya
    [20] Parsec
    [21] Kaki survei AS
   *[other] Tanpa satuan
}
fields-drawing-entities = Entitas { $format }

## IC layouts (GDSII)

label-layout-library = Pustaka
label-layout-units = Satuan
layout-units = satuan database { $db }, satuan pengguna { $user }
label-layout-cell = Sel
label-layout-cells = Jumlah sel
label-layout-top-cells = Sel teratas
layout-top-cells-more = { $names } dan { $more } lainnya
label-layout-layers = Lapisan
label-layout-shapes = Bentuk
label-layout-texts = Label
label-layout-references = Referensi
layout-references = { $refs } ({ $placements } penempatan)
label-layout-flat-shapes = Bentuk setelah diratakan
label-layout-bounds = Batas
layout-bounds = { $x0 }, { $y0 } hingga { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = Papan sirkuit
group-schematic = Skematik
label-pcb-view = Tampilan
label-pcb-project = Proyek
label-pcb-revision = Revisi
label-pcb-date = Tanggal
label-pcb-generator = Dibuat dengan
label-pcb-size = Ukuran papan
label-pcb-thickness = Ketebalan
label-pcb-copper-layers = Lapisan tembaga
label-pcb-sheets = Lembar
label-pcb-layers = Lapisan
pcb-layer-role = { $name } ({ $role })
label-pcb-components = Footprint
label-pcb-symbols = Simbol
label-pcb-nets = Net
label-pcb-tracks = Jalur
label-pcb-wires = Kawat
label-pcb-vias = Via
label-pcb-holes = Lubang
pcb-holes = { $holes } dalam { $sizes } ukuran
label-pcb-apertures = Apertur
pcb-role-inner-copper = Tembaga dalam { $n }
pcb-role-top-copper = Tembaga atas
pcb-role-bottom-copper = Tembaga bawah
pcb-role-top-solder-mask = Solder mask atas
pcb-role-bottom-solder-mask = Solder mask bawah
pcb-role-top-silkscreen = Silkscreen atas
pcb-role-bottom-silkscreen = Silkscreen bawah
pcb-role-top-paste = Pasta atas
pcb-role-bottom-paste = Pasta bawah
pcb-role-top-solder-paste = Pasta solder atas
pcb-role-bottom-solder-paste = Pasta solder bawah
pcb-role-top-adhesive = Perekat atas
pcb-role-bottom-adhesive = Perekat bawah
pcb-role-top-courtyard = Courtyard atas
pcb-role-bottom-courtyard = Courtyard bawah
pcb-role-top-fabrication = Fabrikasi atas
pcb-role-bottom-fabrication = Fabrikasi bawah
pcb-role-board-outline = Garis tepi papan
pcb-role-plated-drill = Lubang bor berlapis
pcb-role-non-plated-drill = Lubang bor tanpa lapisan
pcb-role-drill = Pengeboran
pcb-role-drill-holes = Lubang bor
pcb-role-mechanical = Mekanis
pcb-role-margin = Margin
pcb-role-drawings = Gambar
pcb-role-comments = Komentar
pcb-role-engineering-change-1 = Perubahan rekayasa 1
pcb-role-engineering-change-2 = Perubahan rekayasa 2
pcb-role-vias = Via
pcb-role-other = Lainnya
pcb-role-unknown = Tidak diketahui
label-pcb-macros = Makro apertur

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = Spektrum
label-spectrum-format = Format
label-spectrum-technique = Teknik
label-spectrum-title = Judul
label-spectrum-page = Halaman
spectrum-page-of = { $page } dari { $pages }: { $name }
spectrum-axis = { $title } ({ $unit })
label-spectrum-x = Sumbu X
label-spectrum-y = Sumbu Y
label-spectrum-nucleus = Inti
label-spectrum-frequency = Frekuensi spektrometer
label-spectrum-solvent = Pelarut
label-spectrum-pulse-program = Program pulsa
label-spectrum-spectra = Jumlah spektrum
label-spectrum-points = Titik
label-spectrum-instrument = Instrumen
label-spectrum-origin = Asal
label-spectrum-date = Tanggal pengukuran
label-spectrum-processing = Pemrosesan
spectrum-technique-ir = Inframerah
spectrum-technique-raman = Raman
spectrum-technique-uv-vis = UV-Vis
spectrum-technique-fluorescence = Fluoresensi
spectrum-technique-nmr = NMR
spectrum-technique-ms = Spektrum massa
spectrum-technique-chromatogram = Kromatogram
spectrum-technique-other = Spektrum

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = Model 3D
label-triangles = Segitiga
label-vertices = Titik sudut
label-materials = Material
label-textures = Tekstur
label-up-axis = Sumbu atas
mesh-textures-missing = { $count } ({ $missing } tidak ditemukan)

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = Struktur
label-structure-id = Entri
label-structure-classification = Klasifikasi
label-structure-method = Metode
label-structure-resolution = Resolusi
structure-resolution = { $value } Å
label-structure-deposited = Tanggal deposisi
label-structure-formula = Rumus kimia
label-structure-chains = Rantai
label-structure-residues = Residu
label-structure-atoms = Atom
structure-atoms-cell = { $count } ({ $asymmetric } dalam unit asimetris)
label-structure-bonds = Ikatan
label-structure-models = Model
label-structure-records = Rekaman
structure-first-of = { $count } (yang pertama ditampilkan)
label-structure-ligands = Ligan
structure-ligands-more = { $list } dan { $more } lainnya
label-structure-cell = Sel satuan
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = Grup ruang
label-structure-secondary = Struktur sekunder
structure-ss-file = Dari file
structure-ss-computed = Dihitung dari rantai utama

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = Pustaka
label-hdf4-datasets = Himpunan data
label-hdf4-images = Gambar raster
label-hdf4-vgroups = Grup
label-hdf4-vdatas = Tabel
group-hdf-eos = HDF-EOS
label-eos-version = Versi
label-eos-structures = Struktur
eos-grids = { $count } kisi ({ $names })
eos-swaths = { $count } sapuan ({ $names })
eos-points = { $count } struktur titik
label-eos-structure = Struktur
label-eos-projection = Proyeksi
label-eos-grid-size = Ukuran kisi
eos-grid-size = { $width } × { $height }
label-eos-corners = Sudut
label-eos-product = Produk
label-eos-time = Waktu
eos-time = { $begin } hingga { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = Citra planet
label-planetary-target = Target
label-planetary-mission = Misi
label-planetary-spacecraft = Wahana antariksa
label-planetary-start = Waktu mulai
label-planetary-stop = Waktu selesai
label-planetary-product = ID produk
label-planetary-projection = Proyeksi peta
label-planetary-resolution = Resolusi
planetary-metres-per-pixel = { $metres } m per piksel
planetary-pixels-per-degree = { $pixels } piksel per derajat
label-planetary-centre = Pusat proyeksi
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = Cakupan
planetary-coverage = lintang { $south }° hingga { $north }°, bujur { $west }° hingga { $east }°
label-planetary-radius = Radius benda langit
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = Server
omero-server-user = { $server } (sebagai { $user })
omero-server-public = { $server } (publik)
label-omero-image = Gambar
omero-image = { $name } (ID { $id })
label-omero-project = Proyek
label-omero-screen = Penapisan
label-omero-owner = Pemilik
omero-owner-group = { $owner } ({ $group })
label-omero-acquired = Tanggal akuisisi
label-omero-dimensions = Dimensi
omero-size = { $width } × { $height }
omero-z = { $count } bidang Z
omero-c = { $count } saluran
omero-t = { $count } titik waktu
label-omero-physical = Ukuran piksel
label-omero-channels = Saluran
omero-channel-hidden = { $channel } (tersembunyi)
label-omero-fetched = Diambil sebagai
omero-fetched-tiles = petak { $encoding } berukuran { $width } × { $height }, { $levels } tingkat
omero-fetched-whole = Seluruh bidang sebagai { $encoding }

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = Transformasi reflektansi
label-rti-basis = Basis
label-rti-order = Orde
label-rti-terms = Koefisien
label-rti-colour = Tata letak warna
label-rti-planes = Bidang
label-rti-scale = Skala
label-rti-bias = Bias

## Point clouds

group-points = Awan titik
label-points = Titik
points-subsampled = { $loaded } dari { $total }
label-point-format = Format titik
label-crs = Sistem koordinat
label-attributes = Atribut
points-channel-rgb = RGB
points-channel-intensity = Intensitas
points-channel-classification = Klasifikasi
points-channel-returns = Pantulan
label-classes = Kelas
label-scans = Pemindaian
point-class-0 = Tidak pernah diklasifikasikan
point-class-1 = Belum diklasifikasikan
point-class-2 = Tanah
point-class-3 = Vegetasi rendah
point-class-4 = Vegetasi sedang
point-class-5 = Vegetasi tinggi
point-class-6 = Bangunan
point-class-7 = Titik rendah (derau)
point-class-8 = Titik kunci model
point-class-9 = Air
point-class-10 = Rel
point-class-11 = Permukaan jalan
point-class-12 = Tumpang tindih
point-class-13 = Kawat pelindung
point-class-14 = Kawat konduktor
point-class-15 = Menara transmisi
point-class-16 = Konektor kawat
point-class-17 = Lantai jembatan
point-class-18 = Derau tinggi
point-class-19 = Struktur atas
point-class-20 = Tanah yang diabaikan
point-class-21 = Salju
point-class-22 = Pengecualian temporal
point-class-other = Kelas { $class }

## Gaussian splats

group-splats = Splat Gaussian
label-splats = Splat
splats-shown-of = { $shown } dari { $total }
label-splat-harmonics = Warna bergantung sudut pandang
splats-harmonics-none = Tidak ada
splats-format-antialiased = { $format }, dilatih dengan antialias

## Warnings

warn-not-diagnostic = Bukan untuk keperluan diagnostik. Specular adalah penampil gambar umum, bukan perangkat medis: tampilannya tidak dikalibrasi untuk diagnosis.

warn-gps = File ini mencatat lokasi pengambilannya. Hapus lokasi sebelum membagikan file jika informasi tersebut harus tetap pribadi.
warn-null-island = Posisi GPS tepat 0°, 0°; kamera mungkin tidak memperoleh posisi, sehingga lokasi ini kemungkinan salah.
warn-date-future = Tanggal pengambilan berada di masa depan; jam kamera mungkin salah diatur.
warn-icc-damaged = Profil warna yang disematkan rusak dan tidak dapat dibaca.
warn-metadata-failed = Metadata tidak dapat dibaca karena kesalahan pada Specular. Gambar itu sendiri tidak bermasalah.
warn-orientation-conflict = Orientasi dalam EXIF dan XMP berbeda (EXIF: { $exif }, XMP: { $xmp }). Nilai EXIF yang digunakan.
warn-exif-damaged = Sebagian data EXIF tidak dapat dibaca ({ $error }); selebihnya ditampilkan.
warn-xmp-damaged = Format metadata XMP salah ({ $error }); hanya sebagian yang dapat dibaca.

## About box

geonames-attribution = Nama tempat: GeoNames (www.geonames.org), dilisensikan dengan Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/). Pencarian offline menggunakan crate reverse_geocoder karya Grant Miner (MIT atau Apache-2.0). Data telah diubah menjadi daftar kota; data disediakan sebagaimana adanya, tanpa jaminan.

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] Gambar resolusi penuh
    [1] Gambar resolusi rendah
    [2] Satu halaman dari gambar multihalaman
    [4] Masker transparansi
   *[other] Lainnya
}
predictor = { $value ->
    [1] Tidak ada
    [2] Diferensiasi horizontal
    [3] Diferensiasi titik mengambang
   *[other] Lainnya
}
extra-samples = { $value ->
    [0] Tidak ditentukan
    [1] Alfa premultiplied
    [2] Alfa non-premultiplied
   *[other] Lainnya
}
sample-format = { $value ->
    [1] Bilangan bulat tak bertanda
    [2] Bilangan bulat bertanda
    [3] Titik mengambang
    [4] Tidak terdefinisi
   *[other] Lainnya
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = Geospasial
label-geo-crs = Sistem koordinat
label-geo-datum = Datum
label-geo-projection = Proyeksi
label-geo-unit = Satuan
label-geo-bounds = Batas
label-geo-lonlat-bounds = Bujur dan lintang
label-geo-pixel-size = Ukuran piksel
label-geo-overviews = Ikhtisar
label-geo-nodata = Nilai tanpa data
label-geo-raster-type = Jenis raster
label-geo-vertical = Datum vertikal
label-geo-citation = Kutipan
label-geo-features = Fitur
label-geo-vertices = Titik sudut
label-geo-layer = Lapisan
label-geo-layers = Lapisan
label-geo-tiles = Petak
label-geo-encoding = Pengodean teks
label-geo-warnings = Masalah
label-geo-sidecars = File pendamping
geo-projection-unsupported = { $method } (koordinat tidak didukung)
label-geo-to-wgs84 = Ke WGS 84
geo-to-wgs84-same = Tidak diperlukan
geo-to-wgs84-helmert = Pergeseran datum (Helmert)
geo-to-wgs84-by-area = Pergeseran datum (Helmert, dipilih menurut wilayah)
geo-to-wgs84-unknown = Tidak diketahui: koordinat menggunakan datum file itu sendiri
geo-crs-epsg = { $name } (EPSG:{ $code })
geo-crs-unknown = Tidak disebutkan
geo-bounds = { $x0 }, { $y0 } hingga { $x1 }, { $y1 }
geo-lonlat-bounds = bujur { $west }° hingga { $east }°, lintang { $south }° hingga { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n } ikhtisar: { $sizes }
geo-pixel-is-point = Piksel berupa titik
geo-layer = { $features } fitur, { $fields } bidang data
geo-tiles = { $table }, zoom { $zoom }, { $tiles } petak
fields-geo-geokeys = Kunci GeoTIFF
fields-geo-gdal = Metadata GDAL
fields-geo-wkt = Sistem koordinat (WKT)
fields-geo-projjson = Sistem koordinat (PROJJSON)
fields-geo-tileset = Set petak
label-geo-attribution = Atribusi
fields-geo-header = Header
label-gifti-version = Versi GIFTI
label-gifti-role = Isi
gifti-role-surface = Permukaan
gifti-role-labels = Label per titik sudut
gifti-role-data = Nilai per titik sudut
label-gifti-arrays = Larik data
label-gifti-encoding = Pengodean
label-gifti-vertices = Titik sudut
label-gifti-triangles = Segitiga
label-gifti-structure = Struktur
label-gifti-geometry = Jenis geometri
label-gifti-transform = Koordinat
gifti-transform = { $from } (transformasi ke { $to } tidak diperlukan)
gifti-transform-applied = { $from } → { $to } (diterapkan)
label-gifti-surface = Ditampilkan pada
label-gifti-array = Larik
label-gifti-intent = Intent
label-gifti-data-type = Jenis data
label-gifti-labels = Tabel label
label-cifti-version = Versi CIFTI
label-cifti-intent = Intent
label-cifti-matrix = Matriks
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = Peta
cifti-maps-scalars = { $count } peta skalar
cifti-maps-labels = { $count } peta label
cifti-maps-series = { $count } titik waktu
cifti-maps-parcels = { $count } parsel
cifti-maps-other = { $count }
label-cifti-dense = Konektivitas
cifti-dense = { $seeds } seed, { $size } dibaca per seed
label-cifti-series = Deret waktu
cifti-series = dari { $start }, setiap { $step } ({ $unit })
label-cifti-models = Model otak
label-cifti-parcels = Parsel
label-cifti-structures = Struktur
label-cifti-voxels = Voksel subkortikal
label-cifti-surface = Permukaan
cifti-surface-found = { $structure }: { $vertices } titik sudut, { $file }
cifti-surface-missing = { $structure }: memerlukan permukaan dengan { $vertices } titik sudut (tidak ada di samping file)
label-cifti-shown = Ditampilkan sebagai
cifti-shown-surfaces = Permukaan berwarna
cifti-shown-voxels = Volume voksel subkortikal
cifti-shown-connectivity = Konektivitas seed yang dipilih
label-cifti-left-out = Peta yang tidak disertakan
label-tract-format = Format
label-tract-streamlines = Serat
tract-streamlines-shown = { $count } ({ $shown } ditampilkan)
label-tract-points = Titik
label-tract-mean-length = Panjang rata-rata
tract-mm = { $value } mm
label-tract-scalars = Skalar per titik
label-tract-properties = Properti per serat
label-tract-grid = Kisi
label-tract-voxel-size = Ukuran voksel
label-tract-voxel-order = Urutan voksel
label-tract-space = Koordinat
tract-space-vox-to-ras = Dari matriks voksel ke RAS
tract-space-voxel-order = Dari urutan voksel (tanpa matriks voksel ke RAS)
tract-space-scanner = Ruang pemindai
label-tract-step = Ukuran langkah

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = Header file
label-header-created = Tanggal dibuat
label-header-creator = Pembuat
label-header-copyright = Hak cipta
label-header-project = Proyek
label-header-comment = Komentar
label-header-device = Perangkat
label-header-timecode = Kode waktu
label-header-edge-code = Kode tepi
label-header-frame-rate = Kecepatan bingkai
label-header-frame = Bingkai
label-header-film = Film
label-header-transfer = Fungsi transfer
label-header-colorimetric = Kolorimetri
label-header-window = Jendela
label-header-resolution = Resolusi
label-header-compression = Kompresi
label-header-profile = Profil
label-header-level = Level
label-header-decomposition = Tingkat wavelet
label-header-colour-transform = Transformasi warna
label-header-artboards = Artboard
label-header-not-drawn = Tidak digambar
label-header-approximated = Digambar secara perkiraan
label-header-encoding = Set karakter
label-header-lines = Baris
label-header-line-ends = Akhir baris
label-header-words = Kata
label-header-pages = Halaman
label-header-pictures = Gambar
label-header-pictures-not-shown = Gambar yang tidak ditampilkan
label-header-tables = Tabel
label-header-rows = Baris
label-header-columns = Kolom
label-header-delimiter = Pemisah
label-header-column-names = Nama kolom
label-header-cues = Entri subtitel
label-header-cue-span = Rentang waktu subtitel

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = Font
label-font-family = Keluarga font
label-font-style = Gaya
label-font-face = Muka huruf
font-face-of = { $index } dari { $count }
label-font-version = Versi
label-font-designer = Perancang
label-font-manufacturer = Produsen
label-font-glyphs = Glif
label-font-outlines = Kontur
font-outlines-truetype = TrueType (kuadratik)
font-outlines-cff = PostScript (CFF, kubik)
font-outlines-cff2 = PostScript (CFF2, kubik)
font-outlines-bitmap = Hanya bitmap
font-outlines-none = Tidak ada
label-font-embedding = Penyematan
font-embedding-installable = Boleh disematkan dan diinstal.
font-embedding-restricted = Tidak boleh disematkan.
font-embedding-preview-print = Boleh disematkan hanya untuk dilihat dan dicetak.
font-embedding-editable = Boleh disematkan dalam dokumen yang diedit.
font-embedding-no-subsetting = Hanya secara utuh, bukan sebagian.
font-embedding-bitmap-only = Hanya sebagai bitmap.
label-font-axes = Sumbu variasi
font-axis = { $name } { $min }–{ $max } ({ $default })
label-font-instances = Gaya bernama
label-font-colour = Glif berwarna
font-colour-colr0 = Lapisan COLR
font-colour-colr1 = Gradien COLR v1
font-colour-sbix = Bitmap (sbix)
font-colour-cbdt = Bitmap (CBDT)
font-colour-svg = SVG
label-font-weight = Ketebalan
label-font-units-per-em = Unit per em
label-font-tables = Tabel
label-font-licence = Lisensi
label-font-licence-url = URL lisensi
label-font-copyright = Hak cipta
label-font-trademark = Merek dagang

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = Dokumen
label-document-kind = Jenis
document-kind-word = Dokumen Word
document-kind-excel = Buku kerja Excel
document-kind-powerpoint = Presentasi PowerPoint
document-kind-pages = Dokumen Pages
document-kind-numbers = Lembar bentang Numbers
document-kind-keynote = Presentasi Keynote
document-kind-odf-text = Teks OpenDocument
document-kind-odf-spreadsheet = Lembar bentang OpenDocument
document-kind-odf-presentation = Presentasi OpenDocument
document-kind-odf-graphics = Gambar OpenDocument
document-kind-odf-other = File OpenDocument
document-kind-playlist = Daftar putar
label-playlist-items = Item
document-template = templat
document-macros = dengan makro
document-legacy = format Office 97–2003
label-document-preview = Pratinjau
document-preview-image = Gambar { $format }
document-preview-none = Tidak ada dalam file ini
label-document-subject = Subjek
label-document-author = Penulis
label-document-description = Deskripsi
label-document-category = Kategori
label-document-last-saved-by = Terakhir disimpan oleh
label-document-created = Tanggal dibuat
label-document-modified = Tanggal diubah
label-document-printed = Terakhir dicetak
label-document-pages = Halaman
label-document-slides = Slide
label-document-hidden-slides = Slide tersembunyi
label-document-notes = Halaman catatan
label-document-sheets = Lembar
label-document-words = Kata
label-document-characters = Karakter
label-document-paragraphs = Paragraf
label-document-lines = Baris
label-document-editing-time = Waktu pengeditan
document-minutes = { $minutes } mnt
label-document-revision = Nomor revisi
label-document-application = Disimpan dengan
label-document-company = Perusahaan
label-document-template = Templat

## Books (EPUB)

group-book = Buku
label-book-authors = Penulis
label-book-publisher = Penerbit
label-book-date = Tanggal terbit
label-book-language = Bahasa
label-book-pages = Halaman
label-book-contents = Entri daftar isi
label-book-layout = Tata letak
book-layout-reflowable = Dapat dialirkan ulang
book-layout-fixed = Tata letak tetap
book-right-to-left = kanan ke kiri
label-book-version = Format
book-version = EPUB { $version }
label-book-fonts = Font yang disematkan
book-fonts-obfuscated = { $count } ({ $obfuscated } disamarkan)
label-book-subjects = Subjek
label-book-identifier = Pengidentifikasi
label-book-rights = Hak

unit-symbol-mm = mm
unit-symbol-cm = cm
unit-symbol-m = m
unit-symbol-km = km
unit-symbol-mm2 = mm²
unit-symbol-cm2 = cm²
unit-symbol-m2 = m²
unit-symbol-km2 = km²
unit-symbol-ha = ha
unit-symbol-ft = ft
unit-symbol-ft2 = ft²
unit-symbol-mi = mi
unit-symbol-mi2 = mi²
unit-symbol-ac = ac
