## Summary group titles

group-camera = กล้อง
group-exposure = การเปิดรับแสง
group-lens = เลนส์
group-date = วันที่และเวลา
group-location = ตำแหน่งที่ตั้ง
group-drone = โดรน
label-gimbal = กิมบอล
label-flight = อากาศยาน
label-relative-altitude = สูงจากจุดขึ้นบิน
drone-attitude = หันเห { $yaw }, ก้มเงย { $pitch }, เอียง { $roll }
label-thermal-data = อุณหภูมิ
drone-thermal-refused = ไม่ได้แสดง เนื่องจากสัญญาอนุญาต SDK ของ DJI ไม่อนุญาต
drone-thermal-refused-detail = การอ่านอุณหภูมิของ DJI ต้องใช้ Thermal SDK ของ DJI ซึ่งสัญญาอนุญาตครอบคลุมเฉพาะโปรแกรมที่คุณสร้างเองเท่านั้น รูปภาพและเมตาดาต้ายังคงแสดงตามปกติ
group-image = รูปภาพ
group-file = ไฟล์
group-rights = สิทธิ์และคำอธิบาย
group-credentials = ข้อมูลรับรองเนื้อหา
group-medical = ภาพทางการแพทย์
group-inspection = ชิ้นส่วนและการตรวจสอบ
group-nde-image = ภาพการตรวจสอบ (DICONDE)
group-industrial-image = ภาพการตรวจสอบ
group-science = ภาพทางวิทยาศาสตร์
group-em = กล้องจุลทรรศน์อิเล็กตรอน
group-spm = กล้องจุลทรรศน์แบบหัวเข็มส่องกราด
group-slide = สไลด์
group-microscopy = กล้องจุลทรรศน์
group-diffraction = การเลี้ยวเบน
group-surface = ลักษณะภูมิประเทศของพื้นผิว
group-ebsd = การเลี้ยวเบนของอิเล็กตรอนกระเจิงกลับ
group-seismic = ข้อมูลคลื่นไหวสะเทือน
group-asdf = ASDF
group-root = ROOT
group-casa = ภาพ CASA
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = การสร้างภาพเส้นใยประสาท
group-annotations = คำอธิบายประกอบ
group-mass-spec = การสร้างภาพด้วยแมสสเปกโตรเมทรี
group-thermal = ภาพความร้อน
group-cytometry = โฟลว์ไซโทเมทรี
group-spectroscopy = สเปกโทรสโกปี
group-ugrid = เมชแบบไม่มีโครงสร้าง
group-drawing = แบบแปลน
group-volume = ข้อมูลเชิงปริมาตร

## Summary item labels

label-camera = กล้อง
label-software = ซอฟต์แวร์
label-application = โปรแกรม
label-shutter = ความเร็วชัตเตอร์
label-aperture = รูรับแสง
label-iso = ISO
label-focal-length = ทางยาวโฟกัส
label-exposure-bias = การชดเชยแสง
label-program = โหมด
label-metering = การวัดแสง
label-white-balance = สมดุลแสงขาว
label-flash = แฟลช
label-lens = เลนส์
label-lens-make = ผู้ผลิตเลนส์
label-lens-range = ช่วงของเลนส์
label-focus-mode = โหมดโฟกัส
label-stabilisation = การป้องกันภาพสั่นไหว
label-taken = วันที่ถ่าย
label-digitised = วันที่แปลงเป็นดิจิทัล
label-edited = วันที่แก้ไขล่าสุด
label-place = สถานที่
label-coordinates = พิกัด
label-altitude = ระดับความสูง
label-direction = ทิศทาง
label-accuracy = ความแม่นยำ
label-gps-time = เวลา GPS
label-dimensions = ขนาดภาพ
label-encoding = การเข้ารหัส
label-motion = ภาพเคลื่อนไหว
motion-kind-motion-photo = Motion Photo
motion-kind-micro-video = Motion Photo (MicroVideo)
motion-kind-samsung = Samsung Motion Photo
motion-kind-live-photo = Live Photo
motion-duration = { $seconds } วินาที
label-colour-profile = โปรไฟล์สี
label-orientation = การวางแนว
label-file-name = ชื่อ
label-folder = โฟลเดอร์
label-file-size = ขนาด
label-format = รูปแบบ
label-modified = วันที่ปรับเปลี่ยน
label-title = ชื่อเรื่อง
label-description = คำอธิบาย
label-creator = ผู้สร้าง
label-copyright = ลิขสิทธิ์
label-keywords = คำสำคัญ
label-rating = การจัดอันดับ
label-colour-label = ป้ายสี
label-credentials = ข้อมูลรับรองเนื้อหา

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0 (ภาพหลัก)
fields-exif = Exif
fields-gps = GPS
fields-interop = การทำงานร่วมกัน
fields-ifd1 = IFD1 (รูปขนาดย่อ)
fields-icc = ส่วนหัวของโปรไฟล์ ICC
fields-xmp = XMP: { $namespace } ({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] พื้นฐาน
    [xmpRights] สิทธิ์
    [xmpMM] การจัดการสื่อ
    [xmpDM] สื่อไดนามิก
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] อุปกรณ์เสริมของกล้อง
    [photoshop] Photoshop
    [crs] การตั้งค่า Camera Raw
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] การอนุญาตให้ใช้สิทธิ์ PLUS
    [GPano] ภาพทรงกลม
    [GCamera] กล้อง Google
    [hdrgm] แผนที่เกน HDR
    [mwg-rs] บริเวณในภาพ
    [pdf] PDF
    [stEvt] เหตุการณ์ของทรัพยากร
    [stRef] การอ้างอิงทรัพยากร
   *[other] อื่นๆ
}
unknown-tag = แท็กที่ไม่รู้จัก { $number } ({ $context })
blob-bytes = ({ $num } ไบต์)
maker-note-bytes = ({ $num } ไบต์, บันทึกของผู้ผลิต, ไม่ได้ถอดรหัส)
more-values = { $shown }, … ({ $total } ค่า)

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } วินาที
exposure-time-seconds = { $seconds } วินาที
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm (เทียบเท่า { $equiv } mm)
focal-length-equiv-only = เทียบเท่า { $equiv } mm
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] แมนนวล
    [2] โปรแกรม (อัตโนมัติ)
    [3] กำหนดรูรับแสงเอง
    [4] กำหนดความเร็วชัตเตอร์เอง
    [5] สร้างสรรค์ (ระยะชัดลึก)
    [6] แอ็กชัน (ชัตเตอร์เร็ว)
    [7] ภาพบุคคล
    [8] ภาพทิวทัศน์
   *[other] ไม่ทราบ
}
metering-mode = { $value ->
    [1] เฉลี่ย
    [2] เฉลี่ยหนักกลางภาพ
    [3] เฉพาะจุด
    [4] หลายจุด
    [5] เมทริกซ์ (ประเมินทั้งภาพ)
    [6] บางส่วน
   *[other] อื่นๆ
}
canon-focus-mode = { $value ->
    [0] One-Shot AF
    [1] AI Servo AF
    [2] AI Focus AF
    [3] โฟกัสแบบแมนนวล
    [4] ครั้งเดียว
    [5] ต่อเนื่อง
    [6] โฟกัสแบบแมนนวล
    [16] แพนโฟกัส
    [256] One-Shot AF (ไลฟ์วิว)
    [257] AI Servo AF (ไลฟ์วิว)
    [258] AI Focus AF (ไลฟ์วิว)
    [512] สแนปโฟกัสสำหรับวิดีโอ
    [519] Servo AF สำหรับวิดีโอ
   *[other] อื่นๆ
}
canon-stabilisation = { $value ->
    [0] ปิด
    [1] เปิด
    [2] เฉพาะขณะถ่าย
    [3] แพนกล้อง
    [4] ไดนามิก
    [256] ปิด
    [257] เปิด
    [258] เฉพาะขณะถ่าย
    [259] แพนกล้อง
    [260] ไดนามิก
   *[other] อื่นๆ
}
panasonic-focus-mode = { $value ->
    [1] อัตโนมัติ
    [2] โฟกัสแบบแมนนวล
    [4] อัตโนมัติ (ปุ่มโฟกัส)
    [5] อัตโนมัติ (ต่อเนื่อง)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] อื่นๆ
}
panasonic-stabilisation = { $value ->
    [2] เปิด (ออปติคัล)
    [3] ปิด
    [4] เปิด (โหมด 2)
    [5] เปิด (ออปติคัล, แพนกล้อง)
    [6] เปิด (เฉพาะตัวกล้อง)
    [7] เปิด (เฉพาะตัวกล้อง, แพนกล้อง)
    [9] Dual IS
    [10] Dual IS (แพนกล้อง)
    [11] Dual IS 2
    [12] Dual IS 2 (แพนกล้อง)
   *[other] อื่นๆ
}
label-comment = ข้อคิดเห็น
fields-tags = แท็ก { $kind }
group-picture = การตั้งค่าภาพ
fields-fujifilm = บันทึกของผู้ผลิต Fujifilm
label-film-simulation = การจำลองฟิล์ม
label-dynamic-range = ช่วงไดนามิก
label-highlight-tone = ส่วนสว่าง
label-shadow-tone = ส่วนเงา
label-colour-setting = สี
label-sharpness = ความคมชัด
label-noise-reduction = การลดสัญญาณรบกวน
label-clarity = ความชัดเจน
label-grain-effect = เอฟเฟกต์เกรน
label-colour-chrome = เอฟเฟกต์สีโครม
label-colour-chrome-blue = เอฟเฟกต์สีโครมน้ำเงิน
label-shutter-type = ชนิดของชัตเตอร์
label-drive-mode = โหมดขับเคลื่อน
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia (มาตรฐาน)
    [256] ภาพบุคคลในสตูดิโอ
    [272] ภาพบุคคลในสตูดิโอ (สีอิ่มตัวมากขึ้น)
    [288] Astia (นุ่มนวล)
    [304] ภาพบุคคลในสตูดิโอ (คมชัดขึ้น)
    [512] Velvia (สดใส)
    [768] ภาพบุคคลในสตูดิโอ Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] อื่นๆ
}
fuji-monochrome = { $value ->
    [768] ขาวดำ
    [769] ขาวดำ, ฟิลเตอร์สีแดง
    [770] ขาวดำ, ฟิลเตอร์สีเหลือง
    [771] ขาวดำ, ฟิลเตอร์สีเขียว
    [784] ซีเปีย
    [1280] Acros
    [1281] Acros, ฟิลเตอร์สีแดง
    [1282] Acros, ฟิลเตอร์สีเหลือง
    [1283] Acros, ฟิลเตอร์สีเขียว
   *[other] ขาวดำ
}
fuji-white-balance = { $value ->
    [0] อัตโนมัติ
    [1] อัตโนมัติ (เน้นสีขาว)
    [2] อัตโนมัติ (เน้นบรรยากาศ)
    [256] แสงกลางวัน
    [512] เมฆมาก
    [768] ฟลูออเรสเซนต์แสงกลางวัน
    [769] ฟลูออเรสเซนต์แสงขาวกลางวัน
    [770] ฟลูออเรสเซนต์แสงขาว
    [771] ฟลูออเรสเซนต์แสงขาวอุ่น
    [772] ฟลูออเรสเซนต์แสงขาวอุ่นสำหรับห้องนั่งเล่น
    [1024] หลอดไส้
    [1280] แฟลช
    [1536] ใต้น้ำ
    [3840] กำหนดเอง 1
    [3841] กำหนดเอง 2
    [3842] กำหนดเอง 3
    [3843] กำหนดเอง 4
    [3844] กำหนดเอง 5
    [4080] อุณหภูมิสี
   *[other] อื่นๆ
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = อัตโนมัติ (DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] อัตโนมัติ
    [256] มาตรฐาน (DR100)
    [512] กว้าง 1 (DR230)
    [513] กว้าง 2 (DR400)
   *[other] อื่นๆ
}
fuji-effect = { $value ->
    [0] ปิด
    [32] อ่อน
    [64] แรง
   *[other] อื่นๆ
}
fuji-grain-size = { $value ->
    [16] เม็ดเล็ก
    [32] เม็ดใหญ่
   *[other] อื่นๆ
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] กลไก
    [1] อิเล็กทรอนิกส์
    [2] อิเล็กทรอนิกส์ (เปิดรับแสงนาน)
    [3] ม่านหน้าอิเล็กทรอนิกส์
   *[other] อื่นๆ
}
fuji-drive-mode = { $value ->
    [0] ทีละภาพ
    [1] ต่อเนื่อง ความเร็วต่ำ
    [2] ต่อเนื่อง ความเร็วสูง
   *[other] อื่นๆ
}
fuji-focus-mode = { $value ->
    [0] แมนนวล
    [1] AF-S
    [2] AF-C
    [100] อัตโนมัติ
    [101] แมนนวล
   *[other] อื่นๆ
}
fuji-stabilisation = { $kind } ({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] ไม่มี
    [1] ออปติคัล
    [2] เลื่อนเซนเซอร์
    [3] เลนส์
    [258] เลื่อนเซนเซอร์และดิจิทัล
    [512] ดิจิทัล
   *[other] อื่นๆ
}
fuji-stabilisation-mode = { $value ->
    [0] ปิด
    [1] เปิดต่อเนื่อง
    [2] เปิดขณะถ่าย
   *[other] อื่นๆ
}
light-source = { $value ->
    [1] แสงกลางวัน
    [2] ฟลูออเรสเซนต์
    [3] ทังสเตน
    [4] แฟลช
    [9] อากาศแจ่มใส
    [10] เมฆมาก
    [11] ร่มเงา
    [12] ฟลูออเรสเซนต์แสงกลางวัน
    [13] ฟลูออเรสเซนต์แสงขาวกลางวัน
    [14] ฟลูออเรสเซนต์แสงขาวเย็น
    [15] ฟลูออเรสเซนต์แสงขาว
    [16] ฟลูออเรสเซนต์แสงขาวอุ่น
    [17] แสงมาตรฐาน A
    [18] แสงมาตรฐาน B
    [19] แสงมาตรฐาน C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] ทังสเตนสำหรับสตูดิโอ
   *[other] อื่นๆ
}
white-balance-auto = อัตโนมัติ
white-balance-manual = แมนนวล
white-balance-manual-with-light = แมนนวล ({ $light })
flash-none = ไม่มีฟังก์ชันแฟลช
flash-fired = แฟลชทำงาน
flash-not-fired = แฟลชไม่ทำงาน
flash-forced-on = บังคับเปิด
flash-forced-off = บังคับปิด
flash-auto = โหมดอัตโนมัติ
flash-return-not-detected = ตรวจไม่พบแสงสะท้อนกลับ
flash-return-detected = ตรวจพบแสงสะท้อนกลับ
flash-red-eye = ลดตาแดง

## Lens

lens-focal-single = { $mm } mm
lens-focal-range = { $min }–{ $max } mm
lens-aperture-single = f/{ $f }
lens-aperture-range = f/{ $min }–{ $max }
lens-range = { $focal } { $aperture }

## Date and time

date-with-weekday = { $weekday }ที่ { $date }
date-time = { $date } { $time }
date-time-zone = { $datetime } ({ $zone })
zone-utc = UTC
zone-offset = UTC{ $offset }
gps-date-time = { $date } { $time } UTC
detail-zone-from-gps = เขตเวลาคำนวณจากนาฬิกา GPS

## Location

coordinates = { $lat }° { $latRef ->
    [south] S
   *[north] N
}, { $lon }° { $lonRef ->
    [west] W
   *[east] E
}
altitude = { $ref ->
    [above] { $m } ม. เหนือระดับน้ำทะเล
    [below] { $m } ม. ใต้ระดับน้ำทะเล
   *[sea] ที่ระดับน้ำทะเล
}
compass-point = { $point ->
    [n] เหนือ
    [nne] เหนือค่อนตะวันออกเฉียงเหนือ
    [ne] ตะวันออกเฉียงเหนือ
    [ene] ตะวันออกค่อนตะวันออกเฉียงเหนือ
    [e] ตะวันออก
    [ese] ตะวันออกค่อนตะวันออกเฉียงใต้
    [se] ตะวันออกเฉียงใต้
    [sse] ใต้ค่อนตะวันออกเฉียงใต้
    [s] ใต้
    [ssw] ใต้ค่อนตะวันตกเฉียงใต้
    [sw] ตะวันตกเฉียงใต้
    [wsw] ตะวันตกค่อนตะวันตกเฉียงใต้
    [w] ตะวันตก
    [wnw] ตะวันตกค่อนตะวันตกเฉียงเหนือ
    [nw] ตะวันตกเฉียงเหนือ
   *[nnw] เหนือค่อนตะวันตกเฉียงเหนือ
}
facing = หันไปทางทิศ{ $point } ({ $degrees }°)
detail-true-north = อ้างอิงทิศเหนือจริง
detail-magnetic-north = อ้างอิงทิศเหนือแม่เหล็ก
accuracy = ±{ $m } ม.
distance-km = { $km } กม.
place = { $city }, { $country }
place-city-only = { $city }
place-near = ใกล้ { $place }
place-detail = { $areas } · ห่างจาก { $city } { $distance }
place-detail-distance = ห่างจาก { $city } { $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height } ({ $mp } MP)
encoding-bit-depth = { $bits } บิต
encoding-progressive = { $format }, โพรเกรสซิฟ
encoding-baseline = { $format }, เบสไลน์
encoding-hierarchical = { $format }, แบบลำดับชั้น
encoding-alpha = { $format } พร้อม{ $alpha ->
    [premultiplied] ช่องอัลฟาแบบคูณล่วงหน้า
    [transparency] ความโปร่งใส
   *[alpha] ช่องอัลฟา
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] ระดับสีเทา
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] สีแบบดัชนี
    [Multichannel] หลายช่องสี
    [Duotone] สองโทนสี
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] ลูมิแนนซ์/โครมา (YC)
    [Bayer] ข้อมูลดิบแบบ Bayer
    [X-Trans] ข้อมูลดิบแบบ X-Trans
    [CFA] ข้อมูลดิบจากอาร์เรย์ฟิลเตอร์สี
    [LinearRaw] ข้อมูลดิบเชิงเส้น
    [RGBE] RGBE (เลขชี้กำลังร่วม)
    [XYZE] XYZE (เลขชี้กำลังร่วม)
    [R] ช่องสีเดียว (R)
    [RG] สองช่องสี (RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB (จากแท็ก EXIF ไม่มีโปรไฟล์ฝังตัว)
orientation = { $value ->
    [1] ตั้งตรง (ไม่ต้องหมุน)
    [2] พลิกแนวนอน (ปรับแล้ว)
    [3] หมุน 180° (ปรับแล้ว)
    [4] พลิกแนวตั้ง (ปรับแล้ว)
    [5] พลิกแนวนอนและหมุนทวนเข็มนาฬิกา 90° (ปรับแล้ว)
    [6] หมุนตามเข็มนาฬิกา 90° (ปรับแล้ว)
    [7] พลิกแนวนอนและหมุนตามเข็มนาฬิกา 90° (ปรับแล้ว)
    [8] หมุนทวนเข็มนาฬิกา 90° (ปรับแล้ว)
   *[other] ไม่ทราบ ({ $value })
}
orientation-short = { $value ->
    [1] ตั้งตรง
    [2] พลิกแนวนอน
    [3] หมุน 180°
    [4] พลิกแนวตั้ง
    [5] พลิกแนวนอนและหมุนทวนเข็มนาฬิกา 90°
    [6] หมุนตามเข็มนาฬิกา 90°
    [7] พลิกแนวนอนและหมุนตามเข็มนาฬิกา 90°
    [8] หมุนทวนเข็มนาฬิกา 90°
   *[other] ค่า { $value }
}

## File

file-size-bytes = { $num } ไบต์
file-size-unit = { $num } { $unit ->
    [kb] KB
    [mb] MB
    [gb] GB
    [tb] TB
   *[pb] PB
}

## Rights

rating-rejected = คัดออก
rating-stars = { $stars } ({ $n } จาก 5)

## Content credentials

c2pa-present = มี (ยังไม่ได้ตรวจสอบ)
c2pa-detail = ไฟล์นี้มีแมนิเฟสต์ C2PA แต่ยังไม่ได้ตรวจสอบลายเซ็น

## ICC header values

icc-class = { $class ->
    [scnr] อุปกรณ์ป้อนข้อมูล
    [mntr] อุปกรณ์แสดงผล
    [prtr] อุปกรณ์ส่งออก
    [link] การเชื่อมโยงอุปกรณ์
    [spac] ปริภูมิสี
    [abst] นามธรรม
    [nmcl] สีที่มีชื่อ
   *[other] ไม่ทราบ
}
icc-intent = { $intent ->
    [0] ตามการรับรู้
    [1] การวัดสีแบบสัมพัทธ์
    [2] ความอิ่มตัวของสี
    [3] การวัดสีแบบสัมบูรณ์
   *[other] ไม่ทราบ
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] ไม่ได้ระบุ
   *[other] ไม่ทราบ
}
icc-coded = { $name } ({ $code })

## Medical images (DICOM)

label-modality = วิธีสร้างภาพ
label-body-part = ส่วนของร่างกาย
label-study = การตรวจ
label-series = ชุดภาพ
label-slice-thickness = ความหนาภาพตัดขวาง
label-pixel-spacing = ระยะห่างพิกเซล
label-imager-pixel-spacing = ระยะห่างพิกเซลที่ตัวตรวจจับ
label-frames = จำนวนเฟรม
label-transfer-syntax = ไวยากรณ์การถ่ายโอน
label-document = เอกสาร
label-document-type = ชนิดเอกสาร
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name } (บีบอัดแบบสูญเสียข้อมูล)
detail-pixel-spacing = ระยะระหว่างจุดศูนย์กลางของพิกเซลในตัวผู้ป่วย (แถว × คอลัมน์)
detail-pixel-spacing-object = ระยะระหว่างจุดศูนย์กลางของพิกเซลในวัตถุ (แถว × คอลัมน์)
detail-imager-pixel-spacing = วัดที่ตัวตรวจจับโดยไม่ได้แก้ค่ากำลังขยาย ระยะจริงในตัวผู้ป่วยมักสั้นกว่านี้

## Industrial inspection (DICONDE)

label-nde-component-shape = รูปทรงชิ้นส่วน
label-nde-component-manufacturer = ผู้ผลิตชิ้นส่วน
label-nde-material = วัสดุ
label-nde-thickness = ความหนาวัสดุ
label-nde-pipe-diameter = เส้นผ่านศูนย์กลางท่อ
label-nde-source = แหล่งกำเนิดรังสี
label-nde-environment = สภาพแวดล้อม
label-nde-iqi = ตัวบ่งชี้คุณภาพของภาพ
label-nde-indications = รอยบ่งชี้
label-nde-standard = มาตรฐาน

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = ขนาดว็อกเซล
label-data-type = ชนิดข้อมูล
label-time-points = จุดเวลา
label-orientation-source = ที่มาของการวางแนว
label-intent = ความหมายของค่า
label-compression = การบีบอัด
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = ส่วนหัว Analyze (ไม่น่าเชื่อถือ)
volume-orient-space = ทิศทางของปริภูมิ NRRD
volume-orient-transform = การแปลงของ MetaImage
volume-orient-spacings = ระยะห่างว็อกเซลเท่านั้น
volume-orient-none = ไม่ได้ระบุ
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = ค่าเริ่มต้นของ FreeSurfer (ไม่น่าเชื่อถือ)
volume-orient-minc = โคไซน์แสดงทิศทางของมิติ MINC
volume-orient-object = พิกัดของวัตถุ (ไม่มีการวางแนวผู้ป่วย)
volume-orient-parrec = มุมเอียงและระยะเยื้องศูนย์ของ Philips
volume-orient-ecat = ขนาดว็อกเซลและออฟเซ็ตของ ECAT (ไม่น่าเชื่อถือ)
volume-content-projections = ภาพฉาย (ข้อมูลสแกนดิบ)
volume-content-reconstruction = ปริมาตรที่สร้างขึ้นใหม่
volume-coords-rectilinear = กริดเส้นตรง (ระยะห่างไม่เท่ากัน แต่แสดงให้เท่ากัน)
label-volume-tr = เวลาทำซ้ำ (TR)
label-volume-te = เวลาเอคโค (TE)
label-volume-ti = เวลาผันกลับ (TI)
label-volume-flip = มุมพลิก
label-volume-fov = ขอบเขตการมองเห็น
label-volume-field = ความแรงสนามแม่เหล็ก
label-volume-pedir = การเข้ารหัสเฟส
label-volume-cmdline = บรรทัดคำสั่ง
label-volume-xform = การแปลง Talairach
label-volume-content = เนื้อหา
label-volume-projections = จำนวนภาพฉาย
label-volume-angles = ช่วงการหมุน
label-volume-angle-step = ขั้นการหมุน
label-volume-kv = แรงดันหลอดรังสีเอกซ์
label-volume-current = กระแสหลอดรังสีเอกซ์
label-volume-power = กำลังของแหล่งกำเนิด
label-volume-exposure = การเปิดรับรังสี
label-volume-sod = แหล่งกำเนิดถึงวัตถุ
label-volume-odd = วัตถุถึงตัวตรวจจับ
label-volume-sdd = แหล่งกำเนิดถึงตัวตรวจจับ
label-volume-magnification = กำลังขยายเชิงแสง
label-volume-binning = การรวมพิกเซล
label-volume-objective = เลนส์ใกล้วัตถุ
label-volume-filter = แผ่นกรองรังสี
label-volume-camera = ตัวตรวจจับ
label-volume-instrument = เครื่องมือ
label-volume-software = ซอฟต์แวร์
label-volume-date = วันที่เก็บข้อมูล
label-volume-ring = การแก้ไขสิ่งแปลกปลอมรูปวงแหวน
label-volume-smoothing = การปรับให้เรียบ
label-volume-coords = กริด
label-volume-eye = ตา
label-volume-technique = เทคนิค
label-volume-version = เวอร์ชันของรูปแบบ
label-volume-isotope = ไอโซโทป
label-volume-tracer = สารติดตาม
label-volume-units = หน่วย
volume-eye-right = ขวา (OD)
volume-eye-left = ซ้าย (OS)
detail-volume-unreliable = ไฟล์ไม่ได้ระบุว่าแกนชี้ไปทางใดในตัวผู้ป่วย ด้านซ้ายและขวาอาจสลับกัน จึงไม่แสดงป้ายบอกทิศทาง
detail-volume-object = แกนเหล่านี้เป็นแกนของเครื่องสแกน ไม่ใช่ของผู้ป่วย จึงไม่แสดงป้ายบอกทิศทาง

## Scientific images (FITS, XISF)

label-object = วัตถุท้องฟ้า
label-telescope = กล้องโทรทรรศน์
label-instrument = เครื่องมือ
label-filter = ฟิลเตอร์
label-observed = วันที่สังเกตการณ์
label-exposure-time = เวลาเปิดรับแสง
label-sample = ค่าตัวอย่าง
label-unit = หน่วย
label-hdu = ส่วนขยาย (HDU)
label-centre = จุดศูนย์กลาง
label-centre-deg = จุดศูนย์กลาง (องศา)
label-frame = กรอบพิกัด
science-frame-galactic = พิกัดกาแล็กซี
science-frame-ecliptic = พิกัดสุริยวิถี
label-projection = การฉาย
label-pixel-scale = มาตราส่วนพิกเซล
science-seconds = { $seconds } วินาที
science-arcsec-px = { $arcsec }″ ต่อพิกเซล
label-distortion = ความบิดเบี้ยว
label-wcs = พิกัดโลก
science-wcs-unsupported = ไม่รองรับ: { $reason }
science-wcs-approximate = โดยประมาณ (จากทิศทางการเล็งเท่านั้น ไม่รวมความบิดเบี้ยว)
label-observer = ผู้สังเกตการณ์
label-bayer = รูปแบบ Bayer
label-capture-start = เริ่มบันทึก (UTC)
label-capture-end = สิ้นสุดการบันทึก (UTC)
label-frame-rate = อัตราเฟรม
science-fps = { $fps } เฟรม/วินาที
science-frames-cut = { $frames } จาก { $declared }
label-dataset = ชุดข้อมูล
label-pixel-size = ขนาดพิกเซล
science-pixel-size = { $size } { $unit } ต่อพิกเซล
label-microscope = กล้องจุลทรรศน์
label-voltage = ความต่างศักย์เร่ง
label-magnification = กำลังขยาย
label-imaging-mode = โหมด
label-detector = ตัวตรวจจับ
label-acquired = วันที่เก็บข้อมูล
label-field-of-view = ขอบเขตการมองเห็น
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = ผู้ผลิต
label-scanner = เครื่องสแกน
label-objective = เลนส์ใกล้วัตถุ
label-pyramid-levels = จำนวนระดับ
label-emissivity = สภาพเปล่งรังสี
label-object-distance = ระยะห่างจากวัตถุ
label-reflected-temperature = อุณหภูมิสะท้อน
label-atmospheric-temperature = อุณหภูมิบรรยากาศ
label-humidity = ความชื้นสัมพัทธ์
label-raw-range = ช่วงค่าดิบ
label-temperature-range = ช่วงอุณหภูมิ
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = ความยาวคลื่น
xtal-angstrom = { $value } Å
label-photon-energy = พลังงานโฟตอน
xtal-kev = { $value } keV
label-detector-distance = ระยะห่างตัวตรวจจับ
xtal-mm = { $value } mm
label-beam-centre = ศูนย์กลางลำรังสี
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = มุม 2θ ของตัวตรวจจับ
xtal-degrees = { $value }°
label-phi = ฟี (φ)
label-omega = โอเมกา (ω)
label-chi = ไค (χ)
label-kappa = แคปปา (κ)
label-oscillation = การแกว่ง
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $start }° + { $width }° รอบแกน { $axis }
label-overload = ค่าอิ่มตัว
label-resolution = ความละเอียด
xtal-resolution = { $edge } Å ที่ขอบ, { $corner } Å ที่มุม
label-geometry = เรขาคณิต
xtal-curved = แผ่นบันทึกภาพแบบโค้ง: ไม่มีค่า q, d หรือวงแหวนความละเอียด
xtal-incomplete = ส่วนหัวไม่สมบูรณ์: ไม่มีค่า q, d หรือวงแหวนความละเอียด
fields-science-header = ส่วนหัว { $format }
fields-asdf-tree = โครงสร้างต้นไม้ ASDF
label-asdf-model = แบบจำลองข้อมูล
label-asdf-version = เวอร์ชันไฟล์
label-asdf-standard = มาตรฐาน ASDF
label-asdf-library = เขียนโดย
fields-root-keys = คีย์ ROOT
label-root-version = เวอร์ชัน ROOT
label-root-compression = การบีบอัด
label-root-keys = คีย์
label-root-class = คลาส
label-root-name = ชื่อ
label-root-title = ชื่อเรื่อง
label-root-entries = จำนวนรายการ
label-root-sum-weights = ผลรวมน้ำหนัก
label-root-points = จำนวนจุด
label-root-axis = แกน { $axis }
root-axis-fixed = { $quantity }: { $bins } ช่วง, { $min } ถึง { $max }
root-axis-variable = { $quantity }: { $bins } ช่วงที่กว้างไม่เท่ากัน, { $min } ถึง { $max }
label-root-mean-rms = ค่าเฉลี่ยและ RMS { $axis }
root-mean-rms = { $mean } ± { $rms }
label-root-trees = ทรี
root-tree = { $name } ({ $entries } รายการ)
label-casa-type = ชนิดภาพ
casa-type-image = ภาพที่คืนสภาพ
casa-type-residual = ส่วนตกค้าง
casa-type-model = แบบจำลอง
casa-type-pb = ลำคลื่นปฐมภูมิ
casa-type-mask = มาสก์ CLEAN
casa-type-psf = ฟังก์ชันการแผ่ของจุด
casa-type-sumwt = ผลรวมน้ำหนัก
casa-type-weight = น้ำหนัก
label-casa-beam = ลำคลื่นคืนสภาพ
casa-beam = { $major }″ × { $minor }″, PA { $pa }°
label-casa-plane-beams = ลำคลื่นของแต่ละระนาบ
casa-plane-beams = { $count } ลำคลื่น, แกนเอก { $min }″ ถึง { $max }″
label-casa-rest-frequency = ความถี่ในกรอบนิ่ง
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = กรอบอ้างอิงสเปกตรัม
label-casa-velocity = นิยามความเร็ว
casa-velocity-radio = แบบวิทยุ
casa-velocity-optical = แบบเชิงแสง
casa-velocity-relativistic = แบบสัมพัทธภาพ
label-casa-mask = มาสก์เริ่มต้น
label-casa-storage = การจัดเก็บ
casa-storage-big = { $manager }, big-endian
casa-storage-little = { $manager }, little-endian
label-ugrid-name = เมช
label-ugrid-convention = แบบแผน
label-ugrid-nodes = โหนด
label-ugrid-faces = ผิวหน้า
label-ugrid-edges = ขอบ
label-ugrid-shapes = รูปทรงของผิวหน้า
label-ugrid-coordinates = พิกัด
label-ugrid-values = ตำแหน่งของค่า
label-ugrid-split = ตัดแบ่งเพื่อแสดงผล
ugrid-triangles = รูปสามเหลี่ยม { $count } รูป
ugrid-quads = รูปสี่เหลี่ยม { $count } รูป
ugrid-polygons = รูปหลายเหลี่ยม { $count } รูป (สูงสุด { $max } โหนด)
ugrid-lonlat = ลองจิจูดและละติจูด
ugrid-projected = พิกัดฉาย x และ y
ugrid-projected-unit = พิกัดฉาย x และ y ({ $unit })
ugrid-on-faces = ผิวหน้า (แสดงเป็นสีเดียวทั้งผิว)
ugrid-on-nodes = โหนด (ประมาณค่าในช่วงทั่วผิวหน้า)
ugrid-grid-only = ไม่มี: ภาพแสดงจำนวนโหนดต่อผิวหน้า
ugrid-split = { $count } ผิวหน้าที่เส้นแอนติเมริเดียนหรือขั้วโลก
label-annotation-file = ไฟล์
annotation-source = { $file } ({ $format })
label-annotation-shapes = รูปร่าง
label-annotation-groups = กลุ่ม
label-annotation-skipped = ละไว้
annotation-polygon = รูปหลายเหลี่ยม
annotation-polyline = เส้น
annotation-rectangle = สี่เหลี่ยมผืนผ้า
annotation-ellipse = วงรี
annotation-point = จุด
annotation-points = กลุ่มจุด
annotation-ruler = ไม้บรรทัด
annotation-arrow = ลูกศร
annotation-more = และอีก { $count } รายการ
fields-annotations-header = คำอธิบายประกอบใน { $file }
label-drawing-version = เวอร์ชัน
label-drawing-units = หน่วย
label-drawing-extents = ขอบเขต
label-drawing-sheet = แผ่น
label-drawing-layouts = เลย์เอาต์
label-drawing-layers = เลเยอร์
label-drawing-entities = เอนทิตี
label-drawing-codepage = โค้ดเพจ
label-drawing-missing-fonts = แบบอักษรที่ใช้แทน
drawing-missing-font = { $file } (สไตล์ { $styles }) แสดงด้วย { $substitute }
drawing-missing-bigfont = { $file } (สไตล์ { $styles }) แสดงด้วยแบบอักษรสำรอง
label-survey-crs = ระบบพิกัด
survey-crs-none = ไม่ได้ระบุ
label-survey-project = ชื่อโครงการ
label-survey-application = เขียนโดย
label-survey-surface = พื้นผิว
survey-surface = { $name }: { $points } จุด, รูปสามเหลี่ยม { $triangles } รูป; พื้นที่ราบ { $area } { $unit }², พื้นที่ผิว { $area3d } { $unit }²; { $volume } { $unit }³ เหนือจุดต่ำสุด; ระดับความสูง { $zmin }–{ $zmax } { $unit }; เส้นชั้นความสูงทุก { $interval } { $unit }
label-survey-alignment = แนวเส้นทาง
survey-alignment = { $name }: { $length } { $unit }, สถานี { $start } ถึง { $end }
label-drawing-shx-fonts = แบบอักษร SHX
label-drawing-warnings = ปัญหา
label-plot-paper = กระดาษ
plot-page-of = { $page } จาก { $pages }
label-plot-page = หน้า
label-plot-pens = ปากกาที่ใช้
label-plot-job = งานพิมพ์
label-plot-items = รายการที่วาด
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = พื้นที่โมเดล
drawing-layers-off = { $num }, ปิดหรือตรึง { $off }
drawing-units = { $code ->
    [1] นิ้ว
    [2] ฟุต
    [3] ไมล์
    [4] มิลลิเมตร
    [5] เซนติเมตร
    [6] เมตร
    [7] กิโลเมตร
    [8] ไมโครนิ้ว
    [9] มิล
    [10] หลา
    [11] อังสตรอม
    [12] นาโนเมตร
    [13] ไมครอน
    [14] เดซิเมตร
    [15] เดคาเมตร
    [16] เฮกโตเมตร
    [17] จิกะเมตร
    [18] หน่วยดาราศาสตร์
    [19] ปีแสง
    [20] พาร์เซก
    [21] ฟุตสำรวจของสหรัฐอเมริกา
   *[other] ไม่มีหน่วย
}
fields-drawing-entities = เอนทิตี { $format }

## IC layouts (GDSII)

label-layout-library = ไลบรารี
label-layout-units = หน่วย
layout-units = หน่วยฐานข้อมูล { $db }, หน่วยผู้ใช้ { $user }
label-layout-cell = เซลล์
label-layout-cells = จำนวนเซลล์
label-layout-top-cells = เซลล์บนสุด
layout-top-cells-more = { $names } และอีก { $more } เซลล์
label-layout-layers = เลเยอร์
label-layout-shapes = รูปร่าง
label-layout-texts = ป้ายข้อความ
label-layout-references = การอ้างอิง
layout-references = { $refs } (จัดวาง { $placements } ตำแหน่ง)
label-layout-flat-shapes = รูปร่างเมื่อคลี่ลำดับชั้น
label-layout-bounds = ขอบเขต
layout-bounds = { $x0 }, { $y0 } ถึง { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = แผงวงจร
group-schematic = ผังวงจร
label-pcb-view = มุมมอง
label-pcb-project = โครงการ
label-pcb-revision = รุ่นแก้ไข
label-pcb-date = วันที่
label-pcb-generator = สร้างด้วย
label-pcb-size = ขนาดแผงวงจร
label-pcb-thickness = ความหนา
label-pcb-copper-layers = ชั้นทองแดง
label-pcb-sheets = จำนวนแผ่น
label-pcb-layers = เลเยอร์
pcb-layer-role = { $name } ({ $role })
label-pcb-components = ฟุตพรินต์
label-pcb-symbols = สัญลักษณ์
label-pcb-nets = เน็ต
label-pcb-tracks = ลายทองแดง
label-pcb-wires = สายสัญญาณ
label-pcb-vias = เวีย
label-pcb-holes = รูเจาะ
pcb-holes = { $holes } รู, { $sizes } ขนาด
label-pcb-apertures = แอเพอร์เจอร์
pcb-role-inner-copper = ทองแดงชั้นใน { $n }
pcb-role-top-copper = ทองแดงด้านบน
pcb-role-bottom-copper = ทองแดงด้านล่าง
pcb-role-top-solder-mask = โซลเดอร์มาสก์ด้านบน
pcb-role-bottom-solder-mask = โซลเดอร์มาสก์ด้านล่าง
pcb-role-top-silkscreen = ซิลก์สกรีนด้านบน
pcb-role-bottom-silkscreen = ซิลก์สกรีนด้านล่าง
pcb-role-top-paste = ครีมบัดกรีด้านบน
pcb-role-bottom-paste = ครีมบัดกรีด้านล่าง
pcb-role-top-solder-paste = ครีมบัดกรีด้านบน
pcb-role-bottom-solder-paste = ครีมบัดกรีด้านล่าง
pcb-role-top-adhesive = กาวด้านบน
pcb-role-bottom-adhesive = กาวด้านล่าง
pcb-role-top-courtyard = ขอบเขตอุปกรณ์ด้านบน
pcb-role-bottom-courtyard = ขอบเขตอุปกรณ์ด้านล่าง
pcb-role-top-fabrication = การผลิตด้านบน
pcb-role-bottom-fabrication = การผลิตด้านล่าง
pcb-role-board-outline = เส้นขอบแผงวงจร
pcb-role-plated-drill = รูเจาะชุบโลหะ
pcb-role-non-plated-drill = รูเจาะไม่ชุบโลหะ
pcb-role-drill = การเจาะ
pcb-role-drill-holes = รูเจาะ
pcb-role-mechanical = เชิงกล
pcb-role-margin = ระยะขอบ
pcb-role-drawings = ภาพวาด
pcb-role-comments = ข้อคิดเห็น
pcb-role-engineering-change-1 = การเปลี่ยนแปลงทางวิศวกรรม 1
pcb-role-engineering-change-2 = การเปลี่ยนแปลงทางวิศวกรรม 2
pcb-role-vias = เวีย
pcb-role-other = อื่นๆ
pcb-role-unknown = ไม่ทราบ
label-pcb-macros = มาโครแอเพอร์เจอร์

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = สเปกตรัม
label-spectrum-format = รูปแบบ
label-spectrum-technique = เทคนิค
label-spectrum-title = ชื่อเรื่อง
label-spectrum-page = หน้า
spectrum-page-of = { $page } จาก { $pages }: { $name }
spectrum-axis = { $title } ({ $unit })
label-spectrum-x = แกน X
label-spectrum-y = แกน Y
label-spectrum-nucleus = นิวเคลียส
label-spectrum-frequency = ความถี่ของสเปกโตรมิเตอร์
label-spectrum-solvent = ตัวทำละลาย
label-spectrum-pulse-program = โปรแกรมพัลส์
label-spectrum-spectra = จำนวนสเปกตรัม
label-spectrum-points = จำนวนจุด
label-spectrum-instrument = เครื่องมือ
label-spectrum-origin = แหล่งที่มา
label-spectrum-date = วันที่วัด
label-spectrum-processing = การประมวลผล
spectrum-technique-ir = อินฟราเรด
spectrum-technique-raman = รามาน
spectrum-technique-uv-vis = UV-Vis
spectrum-technique-fluorescence = ฟลูออเรสเซนซ์
spectrum-technique-nmr = NMR
spectrum-technique-ms = แมสสเปกตรัม
spectrum-technique-chromatogram = โครมาโทแกรม
spectrum-technique-other = สเปกตรัม

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = โมเดล 3 มิติ
label-triangles = รูปสามเหลี่ยม
label-vertices = จุดยอด
label-materials = วัสดุ
label-textures = เท็กซ์เจอร์
label-up-axis = แกนที่ชี้ขึ้น
mesh-textures-missing = { $count } (ไม่พบ { $missing })

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = โครงสร้าง
label-structure-id = รหัสรายการ
label-structure-classification = การจำแนกประเภท
label-structure-method = วิธีการ
label-structure-resolution = ความละเอียด
structure-resolution = { $value } Å
label-structure-deposited = วันที่ฝากข้อมูล
label-structure-formula = สูตรเคมี
label-structure-chains = สายโซ่
label-structure-residues = เรซิดิว
label-structure-atoms = อะตอม
structure-atoms-cell = { $count } ({ $asymmetric } ในหน่วยอสมมาตร)
label-structure-bonds = พันธะ
label-structure-models = โมเดล
label-structure-records = ระเบียน
structure-first-of = { $count } (แสดงรายการแรก)
label-structure-ligands = ลิแกนด์
structure-ligands-more = { $list } และอีก { $more } รายการ
label-structure-cell = หน่วยเซลล์
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = หมู่ปริภูมิ
label-structure-secondary = โครงสร้างทุติยภูมิ
structure-ss-file = จากไฟล์
structure-ss-computed = คำนวณจากสายแกนหลัก

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = ไลบรารี
label-hdf4-datasets = ชุดข้อมูล
label-hdf4-images = ภาพแรสเตอร์
label-hdf4-vgroups = กลุ่ม
label-hdf4-vdatas = ตาราง
group-hdf-eos = HDF-EOS
label-eos-version = เวอร์ชัน
label-eos-structures = โครงสร้าง
eos-grids = { $count } กริด ({ $names })
eos-swaths = { $count } แนวกวาดภาพ ({ $names })
eos-points = { $count } โครงสร้างแบบจุด
label-eos-structure = โครงสร้างที่แสดง
label-eos-projection = เส้นโครงแผนที่
label-eos-grid-size = ขนาดกริด
eos-grid-size = { $width } × { $height }
label-eos-corners = มุม
label-eos-product = ผลิตภัณฑ์
label-eos-time = เวลา
eos-time = { $begin } ถึง { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = ภาพดาวเคราะห์
label-planetary-target = เป้าหมาย
label-planetary-mission = ภารกิจ
label-planetary-spacecraft = ยานอวกาศ
label-planetary-start = เวลาเริ่มต้น
label-planetary-stop = เวลาสิ้นสุด
label-planetary-product = รหัสผลิตภัณฑ์
label-planetary-projection = เส้นโครงแผนที่
label-planetary-resolution = ความละเอียด
planetary-metres-per-pixel = { $metres } m ต่อพิกเซล
planetary-pixels-per-degree = { $pixels } พิกเซลต่อองศา
label-planetary-centre = จุดศูนย์กลางเส้นโครง
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = พื้นที่ครอบคลุม
planetary-coverage = ละติจูด { $south }° ถึง { $north }°, ลองจิจูด { $west }° ถึง { $east }°
label-planetary-radius = รัศมีของดาว
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = เซิร์ฟเวอร์
omero-server-user = { $server } (ผู้ใช้ { $user })
omero-server-public = { $server } (สาธารณะ)
label-omero-image = รูปภาพ
omero-image = { $name } (ID { $id })
label-omero-project = โครงการ
label-omero-screen = การคัดกรอง
label-omero-owner = เจ้าของ
omero-owner-group = { $owner } ({ $group })
label-omero-acquired = วันที่เก็บข้อมูล
label-omero-dimensions = ขนาดภาพ
omero-size = { $width } × { $height }
omero-z = { $count } ระนาบ Z
omero-c = { $count } ช่องสัญญาณ
omero-t = { $count } จุดเวลา
label-omero-physical = ขนาดพิกเซล
label-omero-channels = ช่องสัญญาณ
omero-channel-hidden = { $channel } (ซ่อนอยู่)
label-omero-fetched = วิธีดึงข้อมูล
omero-fetched-tiles = ไทล์ { $encoding } ขนาด { $width } × { $height }, { $levels } ระดับ
omero-fetched-whole = ทั้งระนาบเป็น { $encoding }

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = การแปลงค่าการสะท้อนแสง
label-rti-basis = ฟังก์ชันฐาน
label-rti-order = อันดับ
label-rti-terms = สัมประสิทธิ์
label-rti-colour = รูปแบบการเก็บสี
label-rti-planes = ระนาบ
label-rti-scale = ตัวคูณ
label-rti-bias = ค่าไบแอส

## Point clouds

group-points = พอยต์คลาวด์
label-points = จุด
points-subsampled = { $loaded } จาก { $total }
label-point-format = รูปแบบของจุด
label-crs = ระบบพิกัด
label-attributes = แอตทริบิวต์
points-channel-rgb = RGB
points-channel-intensity = ความเข้ม
points-channel-classification = การจำแนกประเภท
points-channel-returns = สัญญาณสะท้อนกลับ
label-classes = ประเภท
label-scans = การสแกน
point-class-0 = ไม่เคยจำแนก
point-class-1 = ยังไม่ได้จำแนก
point-class-2 = พื้นดิน
point-class-3 = พืชพรรณเตี้ย
point-class-4 = พืชพรรณสูงปานกลาง
point-class-5 = พืชพรรณสูง
point-class-6 = อาคาร
point-class-7 = จุดต่ำ (สัญญาณรบกวน)
point-class-8 = จุดหลักของแบบจำลอง
point-class-9 = น้ำ
point-class-10 = ทางรถไฟ
point-class-11 = ผิวถนน
point-class-12 = ส่วนซ้อนทับ
point-class-13 = สายล่อฟ้า
point-class-14 = สายตัวนำไฟฟ้า
point-class-15 = เสาส่งไฟฟ้า
point-class-16 = จุดต่อสายไฟฟ้า
point-class-17 = พื้นสะพาน
point-class-18 = จุดสูง (สัญญาณรบกวน)
point-class-19 = โครงสร้างเหนือศีรษะ
point-class-20 = พื้นดินที่ละเว้น
point-class-21 = หิมะ
point-class-22 = ยกเว้นตามช่วงเวลา
point-class-other = ประเภท { $class }

## Gaussian splats

group-splats = Gaussian Splatting
label-splats = จุดเกาส์เซียน
splats-shown-of = { $shown } จาก { $total }
label-splat-harmonics = สีที่เปลี่ยนตามมุมมอง
splats-harmonics-none = ไม่มี
splats-format-antialiased = { $format }, ฝึกด้วยการลดรอยหยัก

## Warnings

warn-not-diagnostic = ห้ามใช้เพื่อการวินิจฉัย Specular เป็นโปรแกรมดูภาพทั่วไป ไม่ใช่เครื่องมือแพทย์ และการแสดงผลไม่ได้ปรับเทียบสำหรับการวินิจฉัย

warn-gps = ไฟล์นี้บันทึกตำแหน่งที่ถ่ายไว้ หากต้องการเก็บเป็นความลับ ให้ลบตำแหน่งออกก่อนแชร์
warn-null-island = ตำแหน่ง GPS คือ 0°, 0° พอดี กล้องอาจยังจับสัญญาณไม่ได้ ตำแหน่งนี้จึงน่าจะไม่ถูกต้อง
warn-date-future = วันที่ถ่ายอยู่ในอนาคต นาฬิกาของกล้องอาจตั้งไว้ไม่ถูกต้อง
warn-icc-damaged = โปรไฟล์สีที่ฝังไว้เสียหายและไม่สามารถอ่านได้
warn-metadata-failed = ไม่สามารถอ่านเมตาดาต้าได้เนื่องจากข้อผิดพลาดใน Specular ตัวรูปภาพไม่มีปัญหา
warn-orientation-conflict = การวางแนวใน EXIF และ XMP ไม่ตรงกัน (EXIF: { $exif }, XMP: { $xmp }) ใช้ค่าจาก EXIF
warn-exif-damaged = ไม่สามารถอ่านข้อมูล EXIF บางส่วนได้ ({ $error }) ส่วนที่เหลือแสดงตามปกติ
warn-xmp-damaged = เมตาดาต้า XMP มีรูปแบบไม่ถูกต้อง ({ $error }) จึงอ่านได้เพียงบางส่วน

## About box

geonames-attribution = ชื่อสถานที่: GeoNames (www.geonames.org) ภายใต้สัญญาอนุญาต Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/) การค้นหาแบบออฟไลน์ใช้ crate reverse_geocoder โดย Grant Miner (MIT หรือ Apache-2.0) ข้อมูลได้รับการแปลงเป็นรายชื่อเมือง และให้บริการตามสภาพที่เป็นอยู่โดยไม่มีการรับประกัน

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] ภาพความละเอียดเต็ม
    [1] ภาพความละเอียดลดลง
    [2] หน้าหนึ่งของภาพหลายหน้า
    [4] มาสก์ความโปร่งใส
   *[other] อื่นๆ
}
predictor = { $value ->
    [1] ไม่มี
    [2] ผลต่างแนวนอน
    [3] ผลต่างแบบจุดลอยตัว
   *[other] อื่นๆ
}
extra-samples = { $value ->
    [0] ไม่ได้ระบุ
    [1] อัลฟาแบบคูณล่วงหน้า
    [2] อัลฟาแบบไม่คูณล่วงหน้า
   *[other] อื่นๆ
}
sample-format = { $value ->
    [1] จำนวนเต็มไม่มีเครื่องหมาย
    [2] จำนวนเต็มมีเครื่องหมาย
    [3] จุดลอยตัว
    [4] ไม่ได้นิยาม
   *[other] อื่นๆ
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = ภูมิสารสนเทศ
label-geo-crs = ระบบพิกัด
label-geo-datum = พื้นหลักฐาน
label-geo-projection = เส้นโครงแผนที่
label-geo-unit = หน่วย
label-geo-bounds = ขอบเขต
label-geo-lonlat-bounds = ลองจิจูดและละติจูด
label-geo-pixel-size = ขนาดพิกเซล
label-geo-overviews = ภาพย่อหลายระดับ
label-geo-nodata = ค่าไม่มีข้อมูล
label-geo-raster-type = ชนิดแรสเตอร์
label-geo-vertical = แนวดิ่ง
label-geo-citation = ข้อความอ้างอิง
label-geo-features = ฟีเจอร์
label-geo-vertices = จุดยอด
label-geo-layer = เลเยอร์
label-geo-layers = จำนวนเลเยอร์
label-geo-tiles = ไทล์
label-geo-encoding = การเข้ารหัสข้อความ
label-geo-warnings = ปัญหา
label-geo-sidecars = ไฟล์ประกอบ
geo-projection-unsupported = { $method } (ไม่รองรับพิกัด)
label-geo-to-wgs84 = การแปลงเป็น WGS 84
geo-to-wgs84-same = ไม่จำเป็น
geo-to-wgs84-helmert = การเลื่อนพื้นหลักฐาน (Helmert)
geo-to-wgs84-by-area = การเลื่อนพื้นหลักฐาน (Helmert, เลือกตามพื้นที่)
geo-to-wgs84-unknown = ไม่ทราบ: พิกัดอยู่บนพื้นหลักฐานของไฟล์เอง
geo-crs-epsg = { $name } (EPSG:{ $code })
geo-crs-unknown = ไม่ได้ระบุ
geo-bounds = { $x0 }, { $y0 } ถึง { $x1 }, { $y1 }
geo-lonlat-bounds = ลองจิจูด { $west }° ถึง { $east }°, ละติจูด { $south }° ถึง { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n } ระดับ: { $sizes }
geo-pixel-is-point = พิกเซลเป็นจุด
geo-layer = { $features } ฟีเจอร์, { $fields } ฟิลด์
geo-tiles = { $table }, ระดับการซูม { $zoom }, { $tiles } ไทล์
fields-geo-geokeys = คีย์ GeoTIFF
fields-geo-gdal = เมตาดาต้า GDAL
fields-geo-wkt = ระบบพิกัด (WKT)
fields-geo-projjson = ระบบพิกัด (PROJJSON)
fields-geo-tileset = ชุดไทล์
label-geo-attribution = แหล่งข้อมูล
fields-geo-header = ส่วนหัว
label-gifti-version = เวอร์ชัน GIFTI
label-gifti-role = เนื้อหา
gifti-role-surface = พื้นผิว
gifti-role-labels = ป้ายกำกับของแต่ละจุดยอด
gifti-role-data = ค่าของแต่ละจุดยอด
label-gifti-arrays = อาร์เรย์ข้อมูล
label-gifti-encoding = การเข้ารหัส
label-gifti-vertices = จุดยอด
label-gifti-triangles = รูปสามเหลี่ยม
label-gifti-structure = โครงสร้าง
label-gifti-geometry = ชนิดของเรขาคณิต
label-gifti-transform = พิกัด
gifti-transform = { $from } (ไม่ต้องแปลงเป็น { $to })
gifti-transform-applied = { $from } → { $to } (แปลงแล้ว)
label-gifti-surface = แสดงบน
label-gifti-array = อาร์เรย์
label-gifti-intent = ความหมายของค่า
label-gifti-data-type = ชนิดข้อมูล
label-gifti-labels = ตารางป้ายกำกับ
label-cifti-version = เวอร์ชัน CIFTI
label-cifti-intent = ความหมายของค่า
label-cifti-matrix = เมทริกซ์
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = แผนที่
cifti-maps-scalars = { $count } แผนที่สเกลาร์
cifti-maps-labels = { $count } แผนที่ป้ายกำกับ
cifti-maps-series = { $count } จุดเวลา
cifti-maps-parcels = { $count } พื้นที่ย่อย
cifti-maps-other = { $count }
label-cifti-dense = การเชื่อมต่อ
cifti-dense = { $seeds } จุดตั้งต้น, อ่าน { $size } ต่อจุดตั้งต้น
label-cifti-series = อนุกรมเวลา
cifti-series = เริ่มที่ { $start }, ทุก { $step } ({ $unit })
label-cifti-models = แบบจำลองสมอง
label-cifti-parcels = พื้นที่ย่อย
label-cifti-structures = โครงสร้าง
label-cifti-voxels = ว็อกเซลใต้เปลือกสมอง
label-cifti-surface = พื้นผิว
cifti-surface-found = { $structure }: { $vertices } จุดยอด, { $file }
cifti-surface-missing = { $structure }: ต้องใช้พื้นผิวที่มี { $vertices } จุดยอด (ไม่พบในตำแหน่งเดียวกับไฟล์)
label-cifti-shown = แสดงเป็น
cifti-shown-surfaces = พื้นผิวที่ลงสี
cifti-shown-voxels = ปริมาตรของว็อกเซลใต้เปลือกสมอง
cifti-shown-connectivity = การเชื่อมต่อของจุดตั้งต้นที่เลือก
label-cifti-left-out = แผนที่ที่ละไว้
label-tract-format = รูปแบบ
label-tract-streamlines = เส้นใยประสาท
tract-streamlines-shown = { $count } (แสดง { $shown })
label-tract-points = จุด
label-tract-mean-length = ความยาวเฉลี่ย
tract-mm = { $value } mm
label-tract-scalars = ค่าสเกลาร์ต่อจุด
label-tract-properties = คุณสมบัติต่อเส้น
label-tract-grid = กริด
label-tract-voxel-size = ขนาดว็อกเซล
label-tract-voxel-order = ลำดับว็อกเซล
label-tract-space = พิกัด
tract-space-vox-to-ras = จากเมทริกซ์ voxel-to-RAS
tract-space-voxel-order = จากลำดับว็อกเซล (ไม่มีเมทริกซ์ voxel-to-RAS)
tract-space-scanner = ปริภูมิของเครื่องสแกน
label-tract-step = ขนาดก้าว

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = ส่วนหัวของไฟล์
label-header-created = วันที่สร้าง
label-header-creator = ผู้สร้าง
label-header-copyright = ลิขสิทธิ์
label-header-project = โครงการ
label-header-comment = ข้อคิดเห็น
label-header-device = อุปกรณ์
label-header-timecode = ไทม์โค้ด
label-header-edge-code = รหัสขอบฟิล์ม
label-header-frame-rate = อัตราเฟรม
label-header-frame = เฟรม
label-header-film = ฟิล์ม
label-header-transfer = ฟังก์ชันถ่ายโอน
label-header-colorimetric = แม่สี
label-header-window = หน้าต่าง
label-header-resolution = ความละเอียด
label-header-compression = การบีบอัด
label-header-profile = โปรไฟล์
label-header-level = ระดับ
label-header-decomposition = ระดับเวฟเล็ต
label-header-colour-transform = การแปลงสี
label-header-artboards = อาร์ตบอร์ด
label-header-not-drawn = ไม่ได้แสดง
label-header-approximated = แสดงโดยประมาณ
label-header-encoding = ชุดอักขระ
label-header-lines = จำนวนบรรทัด
label-header-line-ends = อักขระท้ายบรรทัด
label-header-words = จำนวนคำ
label-header-pages = จำนวนหน้า
label-header-pictures = รูปภาพ
label-header-pictures-not-shown = รูปภาพที่ไม่ได้แสดง
label-header-tables = ตาราง
label-header-rows = แถว
label-header-columns = คอลัมน์
label-header-delimiter = ตัวคั่น
label-header-column-names = ชื่อคอลัมน์
label-header-cues = จำนวนคำบรรยาย
label-header-cue-span = ช่วงเวลาคำบรรยาย

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = แบบอักษร
label-font-family = ตระกูล
label-font-style = สไตล์
label-font-face = ลำดับในชุด
font-face-of = { $index } จาก { $count }
label-font-version = เวอร์ชัน
label-font-designer = ผู้ออกแบบ
label-font-manufacturer = ผู้ผลิต
label-font-glyphs = รูปอักขระ
label-font-outlines = เส้นโครงร่าง
font-outlines-truetype = TrueType (กำลังสอง)
font-outlines-cff = PostScript (CFF, กำลังสาม)
font-outlines-cff2 = PostScript (CFF2, กำลังสาม)
font-outlines-bitmap = บิตแมปเท่านั้น
font-outlines-none = ไม่มี
label-font-embedding = การฝัง
font-embedding-installable = ฝังและติดตั้งได้
font-embedding-restricted = ห้ามฝัง
font-embedding-preview-print = ฝังได้เพื่อการดูและพิมพ์เท่านั้น
font-embedding-editable = ฝังในเอกสารที่แก้ไขได้
font-embedding-no-subsetting = ต้องฝังทั้งชุด ห้ามฝังเฉพาะบางส่วน
font-embedding-bitmap-only = ฝังได้เฉพาะบิตแมป
label-font-axes = แกนแปรผัน
font-axis = { $name } { $min }–{ $max } ({ $default })
label-font-instances = สไตล์ที่ตั้งชื่อไว้
label-font-colour = รูปอักขระสี
font-colour-colr0 = เลเยอร์ COLR
font-colour-colr1 = การไล่ระดับสี COLR v1
font-colour-sbix = บิตแมป (sbix)
font-colour-cbdt = บิตแมป (CBDT)
font-colour-svg = SVG
label-font-weight = น้ำหนัก
label-font-units-per-em = หน่วยต่อ em
label-font-tables = ตาราง
label-font-licence = สัญญาอนุญาต
label-font-licence-url = URL สัญญาอนุญาต
label-font-copyright = ลิขสิทธิ์
label-font-trademark = เครื่องหมายการค้า

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = เอกสาร
label-document-kind = ชนิด
document-kind-word = เอกสาร Word
document-kind-excel = เวิร์กบุ๊ก Excel
document-kind-powerpoint = งานนำเสนอ PowerPoint
document-kind-pages = เอกสาร Pages
document-kind-numbers = สเปรดชีต Numbers
document-kind-keynote = งานนำเสนอ Keynote
document-kind-odf-text = เอกสารข้อความ OpenDocument
document-kind-odf-spreadsheet = สเปรดชีต OpenDocument
document-kind-odf-presentation = งานนำเสนอ OpenDocument
document-kind-odf-graphics = ภาพวาด OpenDocument
document-kind-odf-other = ไฟล์ OpenDocument
document-kind-playlist = เพลย์ลิสต์
label-playlist-items = จำนวนรายการ
document-template = เทมเพลต
document-macros = มีแมโคร
document-legacy = รูปแบบ Office 97–2003
label-document-preview = ภาพตัวอย่าง
document-preview-image = รูปภาพ { $format }
document-preview-none = ไม่มีในไฟล์นี้
label-document-subject = เรื่อง
label-document-author = ผู้เขียน
label-document-description = คำอธิบาย
label-document-category = หมวดหมู่
label-document-last-saved-by = ผู้บันทึกล่าสุด
label-document-created = วันที่สร้าง
label-document-modified = วันที่ปรับเปลี่ยน
label-document-printed = วันที่พิมพ์ล่าสุด
label-document-pages = จำนวนหน้า
label-document-slides = สไลด์
label-document-hidden-slides = สไลด์ที่ซ่อน
label-document-notes = หน้าบันทึกย่อ
label-document-sheets = แผ่นงาน
label-document-words = จำนวนคำ
label-document-characters = จำนวนอักขระ
label-document-paragraphs = ย่อหน้า
label-document-lines = จำนวนบรรทัด
label-document-editing-time = เวลาที่ใช้แก้ไข
document-minutes = { $minutes } นาที
label-document-revision = จำนวนครั้งที่แก้ไข
label-document-application = บันทึกด้วย
label-document-company = บริษัท
label-document-template = เทมเพลต

## Books (EPUB)

group-book = หนังสือ
label-book-authors = ผู้เขียน
label-book-publisher = สำนักพิมพ์
label-book-date = วันที่ตีพิมพ์
label-book-language = ภาษา
label-book-pages = จำนวนหน้า
label-book-contents = รายการในสารบัญ
label-book-layout = เค้าโครง
book-layout-reflowable = ปรับตามขนาดหน้าจอ
book-layout-fixed = เค้าโครงคงที่
book-right-to-left = ขวาไปซ้าย
label-book-version = รูปแบบ
book-version = EPUB { $version }
label-book-fonts = แบบอักษรที่ฝัง
book-fonts-obfuscated = { $count } (อำพรางไว้ { $obfuscated })
label-book-subjects = หัวเรื่อง
label-book-identifier = ตัวระบุ
label-book-rights = สิทธิ์

unit-symbol-mm = มม.
unit-symbol-cm = ซม.
unit-symbol-m = ม.
unit-symbol-km = กม.
unit-symbol-mm2 = ตร.มม.
unit-symbol-cm2 = ตร.ซม.
unit-symbol-m2 = ตร.ม.
unit-symbol-km2 = ตร.กม.
unit-symbol-ha = เฮกตาร์
unit-symbol-ft = ฟุต
unit-symbol-ft2 = ตร.ฟุต
unit-symbol-mi = ไมล์
unit-symbol-mi2 = ตร.ไมล์
unit-symbol-ac = เอเคอร์
