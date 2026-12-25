## Summary group titles

group-camera = Máy ảnh
group-exposure = Phơi sáng
group-lens = Ống kính
group-date = Ngày và giờ
group-location = Vị trí
group-drone = Máy bay không người lái
label-gimbal = Gimbal
label-flight = Máy bay
label-relative-altitude = Độ cao so với điểm cất cánh
drone-attitude = yaw { $yaw }, pitch { $pitch }, roll { $roll }
label-thermal-data = Nhiệt độ
drone-thermal-refused = Không hiển thị: giấy phép SDK của DJI không cho phép
drone-thermal-refused-detail = Để đọc nhiệt độ của DJI cần có DJI Thermal SDK, nhưng giấy phép của bộ SDK này chỉ áp dụng cho chương trình do người dùng tự biên dịch. Hình ảnh và siêu dữ liệu vẫn được hiển thị.
group-image = Hình ảnh
group-file = Tệp
group-rights = Quyền và mô tả
group-credentials = Thông tin xác thực nội dung
group-medical = Ảnh y tế
group-inspection = Bộ phận và kiểm tra
group-nde-image = Ảnh kiểm tra (DICONDE)
group-industrial-image = Ảnh kiểm tra
group-science = Ảnh khoa học
group-em = Kính hiển vi điện tử
group-spm = Kính hiển vi đầu dò quét
group-slide = Lam kính
group-microscopy = Kính hiển vi
group-diffraction = Nhiễu xạ
group-surface = Địa hình bề mặt
group-ebsd = Nhiễu xạ điện tử tán xạ ngược
group-seismic = Dữ liệu địa chấn
group-asdf = ASDF
group-root = ROOT
group-casa = Ảnh CASA
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = Dựng bó sợi thần kinh
group-annotations = Chú thích
group-mass-spec = Tạo ảnh khối phổ
group-thermal = Ảnh nhiệt
group-cytometry = Đo tế bào dòng chảy
group-spectroscopy = Quang phổ
group-ugrid = Lưới phi cấu trúc
group-drawing = Bản vẽ
group-volume = Dữ liệu thể tích

## Summary item labels

label-camera = Máy ảnh
label-software = Phần mềm
label-application = Ứng dụng
label-shutter = Tốc độ màn trập
label-aperture = Khẩu độ
label-iso = ISO
label-focal-length = Tiêu cự
label-exposure-bias = Bù phơi sáng
label-program = Chế độ
label-metering = Đo sáng
label-white-balance = Cân bằng trắng
label-flash = Đèn flash
label-lens = Ống kính
label-lens-make = Hãng ống kính
label-lens-range = Dải ống kính
label-focus-mode = Chế độ lấy nét
label-stabilisation = Chống rung
label-taken = Ngày chụp
label-digitised = Ngày số hóa
label-edited = Chỉnh sửa lần cuối
label-place = Địa điểm
label-coordinates = Tọa độ
label-altitude = Độ cao
label-direction = Hướng chụp
label-accuracy = Độ chính xác
label-gps-time = Giờ GPS
label-dimensions = Kích thước ảnh
label-encoding = Mã hóa
label-motion = Chuyển động
motion-kind-motion-photo = Ảnh chuyển động
motion-kind-micro-video = Ảnh chuyển động (MicroVideo)
motion-kind-samsung = Ảnh chuyển động Samsung
motion-kind-live-photo = Live Photo
motion-duration = { $seconds } giây
label-colour-profile = Cấu hình màu
label-orientation = Hướng ảnh
label-file-name = Tên
label-folder = Thư mục
label-file-size = Kích thước
label-format = Định dạng
label-modified = Ngày sửa đổi
label-title = Tiêu đề
label-description = Mô tả
label-creator = Người tạo
label-copyright = Bản quyền
label-keywords = Từ khóa
label-rating = Xếp hạng
label-colour-label = Nhãn màu
label-credentials = Thông tin xác thực nội dung

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0 (ảnh chính)
fields-exif = Exif
fields-gps = GPS
fields-interop = Khả năng tương tác
fields-ifd1 = IFD1 (hình thu nhỏ)
fields-icc = Phần đầu cấu hình ICC
fields-xmp = XMP: { $namespace } ({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] Cơ bản
    [xmpRights] Quyền
    [xmpMM] Quản lý phương tiện
    [xmpDM] Phương tiện động
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] Phụ kiện máy ảnh
    [photoshop] Photoshop
    [crs] Thiết lập Camera Raw
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] Giấy phép PLUS
    [GPano] Ảnh hình cầu
    [GCamera] Máy ảnh Google
    [hdrgm] Bản đồ độ lợi HDR
    [mwg-rs] Vùng
    [pdf] PDF
    [stEvt] Sự kiện tài nguyên
    [stRef] Tham chiếu tài nguyên
   *[other] Khác
}
unknown-tag = Thẻ không xác định { $number } ({ $context })
blob-bytes = ({ $num } byte)
maker-note-bytes = ({ $num } byte, ghi chú của nhà sản xuất, chưa giải mã)
more-values = { $shown }, … ({ $total } giá trị)

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } giây
exposure-time-seconds = { $seconds } giây
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm (tương đương { $equiv } mm)
focal-length-equiv-only = tương đương { $equiv } mm
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] Thủ công
    [2] Chương trình (tự động)
    [3] Ưu tiên khẩu độ
    [4] Ưu tiên màn trập
    [5] Sáng tạo (độ sâu trường ảnh)
    [6] Hành động (màn trập nhanh)
    [7] Chân dung
    [8] Phong cảnh
   *[other] Không xác định
}
metering-mode = { $value ->
    [1] Trung bình
    [2] Trung bình ưu tiên trung tâm
    [3] Điểm
    [4] Đa điểm
    [5] Ma trận (toàn khung)
    [6] Từng phần
   *[other] Khác
}
canon-focus-mode = { $value ->
    [0] One-Shot AF
    [1] AI Servo AF
    [2] AI Focus AF
    [3] Lấy nét thủ công
    [4] Đơn
    [5] Liên tục
    [6] Lấy nét thủ công
    [16] Pan Focus
    [256] One-Shot AF (xem trực tiếp)
    [257] AI Servo AF (xem trực tiếp)
    [258] AI Focus AF (xem trực tiếp)
    [512] Lấy nét nhanh khi quay phim
    [519] Movie Servo AF
   *[other] Khác
}
canon-stabilisation = { $value ->
    [0] Tắt
    [1] Bật
    [2] Chỉ khi chụp
    [3] Lia máy
    [4] Động
    [256] Tắt
    [257] Bật
    [258] Chỉ khi chụp
    [259] Lia máy
    [260] Động
   *[other] Khác
}
panasonic-focus-mode = { $value ->
    [1] Tự động
    [2] Lấy nét thủ công
    [4] Tự động (nút lấy nét)
    [5] Tự động (liên tục)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] Khác
}
panasonic-stabilisation = { $value ->
    [2] Bật (quang học)
    [3] Tắt
    [4] Bật (chế độ 2)
    [5] Bật (quang học, lia máy)
    [6] Bật (chỉ thân máy)
    [7] Bật (chỉ thân máy, lia máy)
    [9] Dual IS
    [10] Dual IS (lia máy)
    [11] Dual IS 2
    [12] Dual IS 2 (lia máy)
   *[other] Khác
}
label-comment = Ghi chú
fields-tags = Thẻ { $kind }
group-picture = Thiết lập hình ảnh
fields-fujifilm = Ghi chú của nhà sản xuất Fujifilm
label-film-simulation = Giả lập phim
label-dynamic-range = Dải động
label-highlight-tone = Vùng sáng
label-shadow-tone = Vùng tối
label-colour-setting = Màu sắc
label-sharpness = Độ sắc nét
label-noise-reduction = Giảm nhiễu
label-clarity = Độ rõ
label-grain-effect = Hiệu ứng hạt
label-colour-chrome = Hiệu ứng Color Chrome
label-colour-chrome-blue = Color Chrome xanh lam
label-shutter-type = Loại màn trập
label-drive-mode = Chế độ chụp
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia (tiêu chuẩn)
    [256] Chân dung studio
    [272] Chân dung studio (tăng độ bão hòa)
    [288] Astia (dịu)
    [304] Chân dung studio (sắc nét hơn)
    [512] Velvia (rực rỡ)
    [768] Chân dung studio Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] Khác
}
fuji-monochrome = { $value ->
    [768] Đơn sắc
    [769] Đơn sắc, kính lọc đỏ
    [770] Đơn sắc, kính lọc vàng
    [771] Đơn sắc, kính lọc xanh lục
    [784] Nâu đỏ
    [1280] Acros
    [1281] Acros, kính lọc đỏ
    [1282] Acros, kính lọc vàng
    [1283] Acros, kính lọc xanh lục
   *[other] Đơn sắc
}
fuji-white-balance = { $value ->
    [0] Tự động
    [1] Tự động (ưu tiên màu trắng)
    [2] Tự động (ưu tiên không khí)
    [256] Ánh sáng ban ngày
    [512] Trời nhiều mây
    [768] Huỳnh quang ánh sáng ban ngày
    [769] Huỳnh quang trắng ban ngày
    [770] Huỳnh quang trắng
    [771] Huỳnh quang trắng ấm
    [772] Huỳnh quang trắng ấm phòng khách
    [1024] Đèn sợi đốt
    [1280] Đèn flash
    [1536] Dưới nước
    [3840] Tùy chỉnh 1
    [3841] Tùy chỉnh 2
    [3842] Tùy chỉnh 3
    [3843] Tùy chỉnh 4
    [3844] Tùy chỉnh 5
    [4080] Nhiệt độ màu
   *[other] Khác
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = Tự động (DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] Tự động
    [256] Tiêu chuẩn (DR100)
    [512] Rộng 1 (DR230)
    [513] Rộng 2 (DR400)
   *[other] Khác
}
fuji-effect = { $value ->
    [0] Tắt
    [32] Yếu
    [64] Mạnh
   *[other] Khác
}
fuji-grain-size = { $value ->
    [16] nhỏ
    [32] lớn
   *[other] khác
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] Cơ học
    [1] Điện tử
    [2] Điện tử (phơi sáng lâu)
    [3] Màn trước điện tử
   *[other] Khác
}
fuji-drive-mode = { $value ->
    [0] Từng tấm
    [1] Liên tục, tốc độ thấp
    [2] Liên tục, tốc độ cao
   *[other] Khác
}
fuji-focus-mode = { $value ->
    [0] Thủ công
    [1] AF-S
    [2] AF-C
    [100] Tự động
    [101] Thủ công
   *[other] Khác
}
fuji-stabilisation = { $kind } ({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] Không có
    [1] Quang học
    [2] Dịch chuyển cảm biến
    [3] Ống kính
    [258] Dịch chuyển cảm biến và kỹ thuật số
    [512] Kỹ thuật số
   *[other] Khác
}
fuji-stabilisation-mode = { $value ->
    [0] Tắt
    [1] bật, liên tục
    [2] bật, khi chụp
   *[other] Khác
}
light-source = { $value ->
    [1] Ánh sáng ban ngày
    [2] Đèn huỳnh quang
    [3] Đèn vonfram
    [4] Đèn flash
    [9] Trời quang
    [10] Trời nhiều mây
    [11] Bóng râm
    [12] Huỳnh quang ánh sáng ban ngày
    [13] Huỳnh quang trắng ban ngày
    [14] Huỳnh quang trắng lạnh
    [15] Huỳnh quang trắng
    [16] Huỳnh quang trắng ấm
    [17] Nguồn sáng chuẩn A
    [18] Nguồn sáng chuẩn B
    [19] Nguồn sáng chuẩn C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] Đèn vonfram studio
   *[other] Khác
}
white-balance-auto = Tự động
white-balance-manual = Thủ công
white-balance-manual-with-light = Thủ công ({ $light })
flash-none = Không có chức năng flash
flash-fired = Đèn flash đã đánh sáng
flash-not-fired = Đèn flash không đánh sáng
flash-forced-on = buộc bật
flash-forced-off = buộc tắt
flash-auto = chế độ tự động
flash-return-not-detected = không phát hiện ánh sáng phản hồi
flash-return-detected = phát hiện ánh sáng phản hồi
flash-red-eye = giảm mắt đỏ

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
detail-zone-from-gps = Múi giờ được tính từ đồng hồ GPS

## Location

coordinates = { $lat }° { $latRef ->
    [south] Nam
   *[north] Bắc
}, { $lon }° { $lonRef ->
    [west] Tây
   *[east] Đông
}
altitude = { $ref ->
    [above] { $m } m trên mực nước biển
    [below] { $m } m dưới mực nước biển
   *[sea] Ngang mực nước biển
}
compass-point = { $point ->
    [n] bắc
    [nne] bắc đông bắc
    [ne] đông bắc
    [ene] đông đông bắc
    [e] đông
    [ese] đông đông nam
    [se] đông nam
    [sse] nam đông nam
    [s] nam
    [ssw] nam tây nam
    [sw] tây nam
    [wsw] tây tây nam
    [w] tây
    [wnw] tây tây bắc
    [nw] tây bắc
   *[nnw] bắc tây bắc
}
facing = Hướng { $point } ({ $degrees }°)
detail-true-north = So với hướng bắc địa lý
detail-magnetic-north = So với hướng bắc từ
accuracy = ±{ $m } m
distance-km = { $km } km
place = { $city }, { $country }
place-city-only = { $city }
place-near = gần { $place }
place-detail = { $areas } · cách { $city } { $distance }
place-detail-distance = cách { $city } { $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height } ({ $mp } MP)
encoding-bit-depth = { $bits } bit
encoding-progressive = { $format }, lũy tiến
encoding-baseline = { $format }, tuần tự cơ sở
encoding-hierarchical = { $format }, phân cấp
encoding-alpha = { $format } có { $alpha ->
    [premultiplied] alpha nhân trước
    [transparency] độ trong suốt
   *[alpha] alpha
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] Thang độ xám
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] Màu chỉ mục
    [Multichannel] Đa kênh
    [Duotone] Hai tông màu
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] Độ chói/sắc độ (YC)
    [Bayer] RAW Bayer
    [X-Trans] RAW X-Trans
    [CFA] RAW mảng lọc màu
    [LinearRaw] RAW tuyến tính
    [RGBE] RGBE (số mũ dùng chung)
    [XYZE] XYZE (số mũ dùng chung)
    [R] Một kênh (R)
    [RG] Hai kênh (RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB (theo thẻ EXIF, không có cấu hình nhúng)
orientation = { $value ->
    [1] Đúng chiều (không cần xoay)
    [2] Lật ngang (đã áp dụng)
    [3] Xoay 180° (đã áp dụng)
    [4] Lật dọc (đã áp dụng)
    [5] Lật ngang và xoay 90° ngược chiều kim đồng hồ (đã áp dụng)
    [6] Xoay 90° theo chiều kim đồng hồ (đã áp dụng)
    [7] Lật ngang và xoay 90° theo chiều kim đồng hồ (đã áp dụng)
    [8] Xoay 90° ngược chiều kim đồng hồ (đã áp dụng)
   *[other] Không xác định ({ $value })
}
orientation-short = { $value ->
    [1] Đúng chiều
    [2] Lật ngang
    [3] Xoay 180°
    [4] Lật dọc
    [5] Lật ngang và xoay 90° ngược chiều kim đồng hồ
    [6] Xoay 90° theo chiều kim đồng hồ
    [7] Lật ngang và xoay 90° theo chiều kim đồng hồ
    [8] Xoay 90° ngược chiều kim đồng hồ
   *[other] giá trị { $value }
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

rating-rejected = Bị từ chối
rating-stars = { $stars } ({ $n }/5)

## Content credentials

c2pa-present = Có (chưa xác minh)
c2pa-detail = Tệp này có bản kê khai C2PA, nhưng chữ ký chưa được kiểm tra.

## ICC header values

icc-class = { $class ->
    [scnr] Thiết bị đầu vào
    [mntr] Thiết bị hiển thị
    [prtr] Thiết bị đầu ra
    [link] Liên kết thiết bị
    [spac] Không gian màu
    [abst] Trừu tượng
    [nmcl] Màu được đặt tên
   *[other] Không xác định
}
icc-intent = { $intent ->
    [0] Cảm quan
    [1] So màu tương đối
    [2] Độ bão hòa
    [3] So màu tuyệt đối
   *[other] Không xác định
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] Không ghi rõ
   *[other] Không xác định
}
icc-coded = { $name } ({ $code })

## Medical images (DICOM)

label-modality = Phương thức chụp
label-body-part = Bộ phận cơ thể
label-study = Ca chụp
label-series = Chuỗi ảnh
label-slice-thickness = Độ dày lát cắt
label-pixel-spacing = Khoảng cách điểm ảnh
label-imager-pixel-spacing = Khoảng cách điểm ảnh trên đầu dò
label-frames = Số khung hình
label-transfer-syntax = Cú pháp truyền
label-document = Tài liệu
label-document-type = Loại tài liệu
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name } (nén mất dữ liệu)
detail-pixel-spacing = Khoảng cách giữa tâm các điểm ảnh trong cơ thể bệnh nhân (hàng × cột).
detail-pixel-spacing-object = Khoảng cách giữa tâm các điểm ảnh trong vật thể (hàng × cột).
detail-imager-pixel-spacing = Đo tại đầu dò, chưa hiệu chỉnh độ phóng đại: khoảng cách trong cơ thể bệnh nhân thường nhỏ hơn.

## Industrial inspection (DICONDE)

label-nde-component-shape = Hình dạng bộ phận
label-nde-component-manufacturer = Nhà sản xuất bộ phận
label-nde-material = Vật liệu
label-nde-thickness = Độ dày vật liệu
label-nde-pipe-diameter = Đường kính ống
label-nde-source = Nguồn bức xạ
label-nde-environment = Môi trường
label-nde-iqi = Vật chỉ thị chất lượng ảnh
label-nde-indications = Chỉ thị
label-nde-standard = Tiêu chuẩn

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = Kích thước voxel
label-data-type = Kiểu dữ liệu
label-time-points = Số thời điểm
label-orientation-source = Nguồn thông tin hướng
label-intent = Ý nghĩa giá trị
label-compression = Nén
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = Phần đầu Analyze (không đáng tin cậy)
volume-orient-space = Hướng không gian NRRD
volume-orient-transform = Phép biến đổi MetaImage
volume-orient-spacings = Chỉ khoảng cách voxel
volume-orient-none = Không ghi rõ
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = Mặc định của FreeSurfer (không đáng tin cậy)
volume-orient-minc = Cosin chiều MINC
volume-orient-object = Tọa độ vật thể (không có hướng bệnh nhân)
volume-orient-parrec = Góc nghiêng và độ lệch tâm Philips
volume-orient-ecat = Kích thước và độ lệch voxel ECAT (không đáng tin cậy)
volume-content-projections = Hình chiếu (bản quét thô)
volume-content-reconstruction = Khối thể tích đã tái tạo
volume-coords-rectilinear = Lưới thẳng (khoảng cách không đều, hiển thị đều)
label-volume-tr = Thời gian lặp
label-volume-te = Thời gian dội
label-volume-ti = Thời gian đảo
label-volume-flip = Góc lật
label-volume-fov = Trường nhìn
label-volume-field = Cường độ từ trường
label-volume-pedir = Mã hóa pha
label-volume-cmdline = Dòng lệnh
label-volume-xform = Phép biến đổi Talairach
label-volume-content = Nội dung
label-volume-projections = Số hình chiếu
label-volume-angles = Phạm vi xoay
label-volume-angle-step = Bước xoay
label-volume-kv = Điện áp ống
label-volume-current = Dòng điện ống
label-volume-power = Công suất nguồn
label-volume-exposure = Phơi sáng
label-volume-sod = Khoảng cách nguồn–vật
label-volume-odd = Khoảng cách vật–đầu dò
label-volume-sdd = Khoảng cách nguồn–đầu dò
label-volume-magnification = Độ phóng đại quang học
label-volume-binning = Gộp điểm ảnh
label-volume-objective = Vật kính
label-volume-filter = Bộ lọc nguồn
label-volume-camera = Đầu dò
label-volume-instrument = Thiết bị đo
label-volume-software = Phần mềm
label-volume-date = Ngày thu nhận
label-volume-ring = Hiệu chỉnh ảnh giả vòng
label-volume-smoothing = Làm mịn
label-volume-coords = Lưới
label-volume-eye = Mắt
label-volume-technique = Kỹ thuật
label-volume-version = Phiên bản định dạng
label-volume-isotope = Đồng vị
label-volume-tracer = Chất đánh dấu
label-volume-units = Đơn vị
volume-eye-right = Phải (OD)
volume-eye-left = Trái (OS)
detail-volume-unreliable = Tệp không ghi rõ các trục hướng về đâu trong cơ thể bệnh nhân. Trái và phải có thể bị đảo, vì vậy nhãn hướng không được hiển thị.
detail-volume-object = Các trục là của máy quét, không phải của bệnh nhân, vì vậy nhãn hướng không được hiển thị.

## Scientific images (FITS, XISF)

label-object = Thiên thể
label-telescope = Kính thiên văn
label-instrument = Thiết bị đo
label-filter = Kính lọc
label-observed = Ngày quan sát
label-exposure-time = Thời gian phơi sáng
label-sample = Mẫu dữ liệu
label-unit = Đơn vị
label-hdu = Phần mở rộng
label-centre = Tâm
label-centre-deg = Tâm (độ)
label-frame = Hệ tọa độ
science-frame-galactic = Thiên hà
science-frame-ecliptic = Hoàng đạo
label-projection = Phép chiếu
label-pixel-scale = Tỷ lệ điểm ảnh
science-seconds = { $seconds } giây
science-arcsec-px = { $arcsec }″ mỗi điểm ảnh
label-distortion = Biến dạng
label-wcs = Tọa độ thế giới
science-wcs-unsupported = Không hỗ trợ: { $reason }
science-wcs-approximate = Gần đúng (chỉ hướng ngắm, không tính biến dạng)
label-observer = Người quan sát
label-bayer = Mẫu Bayer
label-capture-start = Bắt đầu ghi (UTC)
label-capture-end = Kết thúc ghi (UTC)
label-frame-rate = Tốc độ khung hình
science-fps = { $fps } fps
science-frames-cut = { $frames }/{ $declared }
label-dataset = Tập dữ liệu
label-pixel-size = Kích thước điểm ảnh
science-pixel-size = { $size } { $unit } mỗi điểm ảnh
label-microscope = Kính hiển vi
label-voltage = Điện áp gia tốc
label-magnification = Độ phóng đại
label-imaging-mode = Chế độ
label-detector = Đầu dò
label-acquired = Ngày thu nhận
label-field-of-view = Trường nhìn
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = Hãng sản xuất
label-scanner = Máy quét
label-objective = Vật kính
label-pyramid-levels = Số mức
label-emissivity = Độ phát xạ
label-object-distance = Khoảng cách đến vật
label-reflected-temperature = Nhiệt độ phản xạ
label-atmospheric-temperature = Nhiệt độ không khí
label-humidity = Độ ẩm tương đối
label-raw-range = Phạm vi giá trị thô
label-temperature-range = Phạm vi nhiệt độ
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = Bước sóng
xtal-angstrom = { $value } Å
label-photon-energy = Năng lượng photon
xtal-kev = { $value } keV
label-detector-distance = Khoảng cách đầu dò
xtal-mm = { $value } mm
label-beam-centre = Tâm chùm tia
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = Góc 2θ của đầu dò
xtal-degrees = { $value }°
label-phi = Phi (φ)
label-omega = Omega (ω)
label-chi = Chi (χ)
label-kappa = Kappa (κ)
label-oscillation = Góc dao động
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $start }° + { $width }° quanh { $axis }
label-overload = Giá trị bão hòa
label-resolution = Độ phân giải
xtal-resolution = { $edge } Å ở cạnh, { $corner } Å ở góc
label-geometry = Hình học
xtal-curved = Tấm ghi ảnh cong: không có vòng q, d hoặc độ phân giải
xtal-incomplete = Phần đầu không đầy đủ: không có vòng q, d hoặc độ phân giải
fields-science-header = Phần đầu { $format }
fields-asdf-tree = Cây ASDF
label-asdf-model = Mô hình dữ liệu
label-asdf-version = Phiên bản tệp
label-asdf-standard = Tiêu chuẩn ASDF
label-asdf-library = Ghi bằng
fields-root-keys = Khóa ROOT
label-root-version = Phiên bản ROOT
label-root-compression = Nén
label-root-keys = Số khóa
label-root-class = Lớp đối tượng
label-root-name = Tên
label-root-title = Tiêu đề
label-root-entries = Số mục
label-root-sum-weights = Tổng trọng số
label-root-points = Số điểm
label-root-axis = Trục { $axis }
root-axis-fixed = { $quantity }: { $bins } khoảng, { $min } đến { $max }
root-axis-variable = { $quantity }: { $bins } khoảng không đều, { $min } đến { $max }
label-root-mean-rms = Trung bình và RMS { $axis }
root-mean-rms = { $mean } ± { $rms }
label-root-trees = Cây
root-tree = { $name } ({ $entries } mục)
label-casa-type = Loại ảnh
casa-type-image = Ảnh khôi phục
casa-type-residual = Phần dư
casa-type-model = Mô hình
casa-type-pb = Chùm sơ cấp
casa-type-mask = Mặt nạ CLEAN
casa-type-psf = Hàm trải điểm
casa-type-sumwt = Tổng trọng số
casa-type-weight = Trọng số
label-casa-beam = Chùm khôi phục
casa-beam = { $major }″ × { $minor }″, PA { $pa }°
label-casa-plane-beams = Chùm theo từng mặt phẳng
casa-plane-beams = { $count } chùm, trục lớn { $min }″ đến { $max }″
label-casa-rest-frequency = Tần số nghỉ
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = Hệ quy chiếu phổ
label-casa-velocity = Định nghĩa vận tốc
casa-velocity-radio = Vô tuyến
casa-velocity-optical = Quang học
casa-velocity-relativistic = Tương đối tính
label-casa-mask = Mặt nạ mặc định
label-casa-storage = Cách lưu trữ
casa-storage-big = { $manager }, big-endian
casa-storage-little = { $manager }, little-endian
label-ugrid-name = Lưới
label-ugrid-convention = Quy ước
label-ugrid-nodes = Nút
label-ugrid-faces = Mặt
label-ugrid-edges = Cạnh
label-ugrid-shapes = Dạng mặt
label-ugrid-coordinates = Tọa độ
label-ugrid-values = Vị trí giá trị
label-ugrid-split = Tách để vẽ
ugrid-triangles = { $count } tam giác
ugrid-quads = { $count } tứ giác
ugrid-polygons = { $count } đa giác có tối đa { $max } nút
ugrid-lonlat = Kinh độ và vĩ độ
ugrid-projected = x và y theo phép chiếu
ugrid-projected-unit = x và y theo phép chiếu ({ $unit })
ugrid-on-faces = Mặt (tô đồng màu)
ugrid-on-nodes = Nút (nội suy trên các mặt)
ugrid-grid-only = Không có: ảnh thể hiện số nút trên mỗi mặt
ugrid-split = { $count } mặt tại kinh tuyến 180° hoặc tại cực
label-annotation-file = Tệp
annotation-source = { $file } ({ $format })
label-annotation-shapes = Hình
label-annotation-groups = Nhóm
label-annotation-skipped = Bị bỏ qua
annotation-polygon = Đa giác
annotation-polyline = Đường
annotation-rectangle = Hình chữ nhật
annotation-ellipse = Hình elip
annotation-point = Điểm
annotation-points = Tập hợp điểm
annotation-ruler = Thước đo
annotation-arrow = Mũi tên
annotation-more = và { $count } mục khác
fields-annotations-header = Chú thích trong { $file }
label-drawing-version = Phiên bản
label-drawing-units = Đơn vị
label-drawing-extents = Phạm vi
label-drawing-sheet = Tờ
label-drawing-layouts = Bố cục
label-drawing-layers = Lớp
label-drawing-entities = Đối tượng
label-drawing-codepage = Trang mã
label-drawing-missing-fonts = Phông chữ thay thế
drawing-missing-font = { $file } (kiểu { $styles }), hiển thị bằng { $substitute }
drawing-missing-bigfont = { $file } (kiểu { $styles }), hiển thị bằng phông chữ dự phòng
label-survey-crs = Hệ tọa độ
survey-crs-none = Không ghi rõ
label-survey-project = Tên dự án
label-survey-application = Ghi bằng
label-survey-surface = Bề mặt địa hình
survey-surface = { $name }: { $points } điểm, { $triangles } tam giác; diện tích mặt bằng { $area } { $unit }², diện tích bề mặt { $area3d } { $unit }²; { $volume } { $unit }³ trên điểm thấp nhất; cao độ { $zmin }–{ $zmax } { $unit }; đường đồng mức cách nhau { $interval } { $unit }
label-survey-alignment = Tuyến
survey-alignment = { $name }: { $length } { $unit }, lý trình { $start } đến { $end }
label-drawing-shx-fonts = Phông chữ SHX
label-drawing-warnings = Vấn đề
label-plot-paper = Giấy
plot-page-of = { $page }/{ $pages }
label-plot-page = Trang
label-plot-pens = Bút được dùng
label-plot-job = Lệnh in
label-plot-items = Mục được vẽ
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = Mô hình
drawing-layers-off = { $num }, { $off } lớp bị tắt hoặc đóng băng
drawing-units = { $code ->
    [1] Inch
    [2] Foot
    [3] Dặm
    [4] Milimét
    [5] Xentimét
    [6] Mét
    [7] Kilômét
    [8] Microinch
    [9] Mil
    [10] Yard
    [11] Ångström
    [12] Nanomét
    [13] Micromét
    [14] Đềximét
    [15] Đềcamét
    [16] Héctômét
    [17] Gigamét
    [18] Đơn vị thiên văn
    [19] Năm ánh sáng
    [20] Parsec
    [21] Foot trắc địa Hoa Kỳ
   *[other] Không có đơn vị
}
fields-drawing-entities = Đối tượng { $format }

## IC layouts (GDSII)

label-layout-library = Thư viện
label-layout-units = Đơn vị
layout-units = Đơn vị cơ sở dữ liệu { $db }, đơn vị người dùng { $user }
label-layout-cell = Ô
label-layout-cells = Số ô
label-layout-top-cells = Ô cấp cao nhất
layout-top-cells-more = { $names } và { $more } ô khác
label-layout-layers = Lớp
label-layout-shapes = Hình
label-layout-texts = Nhãn
label-layout-references = Tham chiếu
layout-references = { $refs } ({ $placements } vị trí đặt)
label-layout-flat-shapes = Số hình khi trải phẳng
label-layout-bounds = Phạm vi
layout-bounds = { $x0 }, { $y0 } đến { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = Bo mạch
group-schematic = Sơ đồ nguyên lý
label-pcb-view = Chế độ xem
label-pcb-project = Dự án
label-pcb-revision = Bản sửa đổi
label-pcb-date = Ngày
label-pcb-generator = Tạo bằng
label-pcb-size = Kích thước bo mạch
label-pcb-thickness = Độ dày
label-pcb-copper-layers = Lớp đồng
label-pcb-sheets = Số tờ
label-pcb-layers = Lớp
pcb-layer-role = { $name } ({ $role })
label-pcb-components = Footprint linh kiện
label-pcb-symbols = Ký hiệu
label-pcb-nets = Mạng nối
label-pcb-tracks = Đường mạch
label-pcb-wires = Dây nối
label-pcb-vias = Lỗ via
label-pcb-holes = Lỗ khoan
pcb-holes = { $holes } lỗ, { $sizes } kích thước
label-pcb-apertures = Khẩu độ vẽ
pcb-role-inner-copper = Lớp đồng trong { $n }
pcb-role-top-copper = Lớp đồng mặt trước
pcb-role-bottom-copper = Lớp đồng mặt sau
pcb-role-top-solder-mask = Lớp phủ hàn mặt trước
pcb-role-bottom-solder-mask = Lớp phủ hàn mặt sau
pcb-role-top-silkscreen = Lớp in lụa mặt trước
pcb-role-bottom-silkscreen = Lớp in lụa mặt sau
pcb-role-top-paste = Lớp kem mặt trước
pcb-role-bottom-paste = Lớp kem mặt sau
pcb-role-top-solder-paste = Lớp kem hàn mặt trước
pcb-role-bottom-solder-paste = Lớp kem hàn mặt sau
pcb-role-top-adhesive = Lớp keo mặt trước
pcb-role-bottom-adhesive = Lớp keo mặt sau
pcb-role-top-courtyard = Vùng courtyard mặt trước
pcb-role-bottom-courtyard = Vùng courtyard mặt sau
pcb-role-top-fabrication = Lớp chế tạo mặt trước
pcb-role-bottom-fabrication = Lớp chế tạo mặt sau
pcb-role-board-outline = Đường viền bo mạch
pcb-role-plated-drill = Lỗ khoan mạ
pcb-role-non-plated-drill = Lỗ khoan không mạ
pcb-role-drill = Khoan
pcb-role-drill-holes = Lỗ khoan
pcb-role-mechanical = Cơ khí
pcb-role-margin = Lề
pcb-role-drawings = Hình vẽ
pcb-role-comments = Ghi chú
pcb-role-engineering-change-1 = Thay đổi kỹ thuật 1
pcb-role-engineering-change-2 = Thay đổi kỹ thuật 2
pcb-role-vias = Lỗ via
pcb-role-other = Khác
pcb-role-unknown = Không xác định
label-pcb-macros = Macro khẩu độ vẽ

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = Phổ
label-spectrum-format = Định dạng
label-spectrum-technique = Kỹ thuật
label-spectrum-title = Tiêu đề
label-spectrum-page = Trang
spectrum-page-of = { $page }/{ $pages }: { $name }
spectrum-axis = { $title } ({ $unit })
label-spectrum-x = Trục X
label-spectrum-y = Trục Y
label-spectrum-nucleus = Hạt nhân
label-spectrum-frequency = Tần số máy phổ
label-spectrum-solvent = Dung môi
label-spectrum-pulse-program = Chương trình xung
label-spectrum-spectra = Số phổ
label-spectrum-points = Số điểm
label-spectrum-instrument = Thiết bị đo
label-spectrum-origin = Nơi đo
label-spectrum-date = Ngày đo
label-spectrum-processing = Xử lý
spectrum-technique-ir = Hồng ngoại
spectrum-technique-raman = Raman
spectrum-technique-uv-vis = UV-Vis
spectrum-technique-fluorescence = Huỳnh quang
spectrum-technique-nmr = NMR
spectrum-technique-ms = Phổ khối
spectrum-technique-chromatogram = Sắc ký đồ
spectrum-technique-other = Phổ

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = Mô hình 3D
label-triangles = Tam giác
label-vertices = Đỉnh
label-materials = Vật liệu
label-textures = Kết cấu
label-up-axis = Trục hướng lên
mesh-textures-missing = { $count } (thiếu { $missing })

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = Cấu trúc
label-structure-id = Mã mục
label-structure-classification = Phân loại
label-structure-method = Phương pháp
label-structure-resolution = Độ phân giải
structure-resolution = { $value } Å
label-structure-deposited = Ngày nộp
label-structure-formula = Công thức
label-structure-chains = Chuỗi
label-structure-residues = Gốc (residue)
label-structure-atoms = Nguyên tử
structure-atoms-cell = { $count } ({ $asymmetric } trong đơn vị bất đối xứng)
label-structure-bonds = Liên kết
label-structure-models = Mô hình
label-structure-records = Bản ghi
structure-first-of = { $count } (hiển thị mục đầu tiên)
label-structure-ligands = Phối tử
structure-ligands-more = { $list } và { $more } mục khác
label-structure-cell = Ô đơn vị
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = Nhóm không gian
label-structure-secondary = Cấu trúc bậc hai
structure-ss-file = Lấy từ tệp
structure-ss-computed = Tính từ mạch chính

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = Thư viện
label-hdf4-datasets = Tập dữ liệu
label-hdf4-images = Ảnh raster
label-hdf4-vgroups = Nhóm
label-hdf4-vdatas = Bảng
group-hdf-eos = HDF-EOS
label-eos-version = Phiên bản
label-eos-structures = Cấu trúc
eos-grids = { $count } lưới ({ $names })
eos-swaths = { $count } dải quét ({ $names })
eos-points = { $count } cấu trúc điểm
label-eos-structure = Cấu trúc
label-eos-projection = Phép chiếu
label-eos-grid-size = Kích thước lưới
eos-grid-size = { $width } × { $height }
label-eos-corners = Tọa độ góc
label-eos-product = Sản phẩm
label-eos-time = Thời gian
eos-time = { $begin } đến { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = Ảnh hành tinh
label-planetary-target = Đối tượng quan sát
label-planetary-mission = Sứ mệnh
label-planetary-spacecraft = Tàu vũ trụ
label-planetary-start = Thời gian bắt đầu
label-planetary-stop = Thời gian kết thúc
label-planetary-product = ID sản phẩm
label-planetary-projection = Phép chiếu bản đồ
label-planetary-resolution = Độ phân giải
planetary-metres-per-pixel = { $metres } m mỗi điểm ảnh
planetary-pixels-per-degree = { $pixels } điểm ảnh mỗi độ
label-planetary-centre = Tâm phép chiếu
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = Phạm vi bao phủ
planetary-coverage = vĩ độ { $south }° đến { $north }°, kinh độ { $west }° đến { $east }°
label-planetary-radius = Bán kính thiên thể
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = Máy chủ
omero-server-user = { $server } (người dùng: { $user })
omero-server-public = { $server } (công khai)
label-omero-image = Hình ảnh
omero-image = { $name } (ID { $id })
label-omero-project = Dự án
label-omero-screen = Đợt sàng lọc
label-omero-owner = Chủ sở hữu
omero-owner-group = { $owner } ({ $group })
label-omero-acquired = Ngày thu nhận
label-omero-dimensions = Kích thước
omero-size = { $width } × { $height }
omero-z = { $count } mặt phẳng Z
omero-c = { $count } kênh
omero-t = { $count } thời điểm
label-omero-physical = Kích thước điểm ảnh
label-omero-channels = Kênh
omero-channel-hidden = { $channel } (ẩn)
label-omero-fetched = Cách tải
omero-fetched-tiles = Ô { $encoding } kích thước { $width } × { $height }, { $levels } mức
omero-fetched-whole = Toàn bộ mặt phẳng dưới dạng { $encoding }

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = Ảnh biến đổi phản xạ
label-rti-basis = Hệ cơ sở
label-rti-order = Bậc
label-rti-terms = Hệ số
label-rti-colour = Bố trí màu
label-rti-planes = Mặt phẳng
label-rti-scale = Hệ số tỷ lệ
label-rti-bias = Độ lệch

## Point clouds

group-points = Đám mây điểm
label-points = Điểm
points-subsampled = { $loaded }/{ $total }
label-point-format = Định dạng điểm
label-crs = Hệ tọa độ
label-attributes = Thuộc tính
points-channel-rgb = RGB
points-channel-intensity = Cường độ
points-channel-classification = Phân loại
points-channel-returns = Lần phản hồi
label-classes = Lớp phân loại
label-scans = Lần quét
point-class-0 = Chưa từng phân loại
point-class-1 = Chưa phân loại
point-class-2 = Mặt đất
point-class-3 = Thực vật thấp
point-class-4 = Thực vật trung bình
point-class-5 = Thực vật cao
point-class-6 = Công trình
point-class-7 = Điểm thấp (nhiễu)
point-class-8 = Điểm đặc trưng của mô hình
point-class-9 = Mặt nước
point-class-10 = Đường sắt
point-class-11 = Mặt đường
point-class-12 = Vùng chồng lấp
point-class-13 = Dây chống sét
point-class-14 = Dây dẫn điện
point-class-15 = Cột truyền tải điện
point-class-16 = Đầu nối dây
point-class-17 = Bản mặt cầu
point-class-18 = Điểm cao (nhiễu)
point-class-19 = Kết cấu trên cao
point-class-20 = Mặt đất bị bỏ qua
point-class-21 = Tuyết
point-class-22 = Loại trừ theo thời gian
point-class-other = Lớp { $class }

## Gaussian splats

group-splats = Gaussian splatting
label-splats = Điểm Gauss
splats-shown-of = { $shown }/{ $total }
label-splat-harmonics = Màu theo góc nhìn
splats-harmonics-none = Không có
splats-format-antialiased = { $format }, huấn luyện có khử răng cưa

## Warnings

warn-not-diagnostic = Không dùng cho mục đích chẩn đoán. Specular là trình xem ảnh thông thường, không phải thiết bị y tế: hình ảnh hiển thị chưa được hiệu chuẩn cho chẩn đoán.
warn-gps = Tệp này có ghi lại nơi chụp. Hãy xóa vị trí trước khi chia sẻ nếu cần giữ kín thông tin này.
warn-null-island = Vị trí GPS chính xác là 0°, 0°. Có thể máy ảnh chưa bắt được tín hiệu, vì vậy vị trí này nhiều khả năng không đúng.
warn-date-future = Ngày chụp nằm trong tương lai. Có thể đồng hồ của máy ảnh đã được đặt sai.
warn-icc-damaged = Cấu hình màu được nhúng bị hỏng và không thể đọc.
warn-metadata-failed = Không thể đọc siêu dữ liệu do lỗi trong Specular. Bản thân hình ảnh không bị ảnh hưởng.
warn-orientation-conflict = Thông tin hướng trong EXIF và XMP không khớp (EXIF: { $exif }, XMP: { $xmp }). Giá trị EXIF được sử dụng.
warn-exif-damaged = Không thể đọc một số dữ liệu EXIF ({ $error }). Phần còn lại vẫn được hiển thị.
warn-xmp-damaged = Siêu dữ liệu XMP sai định dạng ({ $error }) nên chỉ đọc được một phần.

## About box

geonames-attribution = Địa danh: GeoNames (www.geonames.org), cấp phép theo Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/). Tra cứu ngoại tuyến bằng crate reverse_geocoder của Grant Miner (MIT hoặc Apache-2.0). Dữ liệu đã được chuyển thành danh sách thành phố và được cung cấp nguyên trạng, không kèm bảo đảm.

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] Ảnh độ phân giải đầy đủ
    [1] Ảnh độ phân giải thấp
    [2] Một trang của ảnh nhiều trang
    [4] Mặt nạ trong suốt
   *[other] Khác
}
predictor = { $value ->
    [1] Không có
    [2] Sai phân ngang
    [3] Sai phân dấu phẩy động
   *[other] Khác
}
extra-samples = { $value ->
    [0] Không chỉ định
    [1] Alpha nhân trước
    [2] Alpha không nhân trước
   *[other] Khác
}
sample-format = { $value ->
    [1] Số nguyên không dấu
    [2] Số nguyên có dấu
    [3] Dấu phẩy động
    [4] Không xác định
   *[other] Khác
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = Không gian địa lý
label-geo-crs = Hệ tọa độ
label-geo-datum = Hệ quy chiếu
label-geo-projection = Phép chiếu
label-geo-unit = Đơn vị
label-geo-bounds = Phạm vi
label-geo-lonlat-bounds = Kinh độ và vĩ độ
label-geo-pixel-size = Kích thước điểm ảnh
label-geo-overviews = Ảnh tổng quan
label-geo-nodata = Giá trị NoData
label-geo-raster-type = Loại raster
label-geo-vertical = Hệ độ cao
label-geo-citation = Trích dẫn
label-geo-features = Đối tượng địa lý
label-geo-vertices = Đỉnh
label-geo-layer = Lớp
label-geo-layers = Lớp
label-geo-tiles = Ô bản đồ
label-geo-encoding = Mã hóa văn bản
label-geo-warnings = Vấn đề
label-geo-sidecars = Tệp đi kèm
geo-projection-unsupported = { $method } (không hỗ trợ tọa độ)
label-geo-to-wgs84 = Chuyển sang WGS 84
geo-to-wgs84-same = Không cần
geo-to-wgs84-helmert = Chuyển hệ quy chiếu (Helmert)
geo-to-wgs84-by-area = Chuyển hệ quy chiếu (Helmert, chọn theo khu vực)
geo-to-wgs84-unknown = Không rõ: tọa độ theo hệ quy chiếu riêng của tệp
geo-crs-epsg = { $name } (EPSG:{ $code })
geo-crs-unknown = Không ghi rõ
geo-bounds = { $x0 }, { $y0 } đến { $x1 }, { $y1 }
geo-lonlat-bounds = kinh độ { $west }° đến { $east }°, vĩ độ { $south }° đến { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n } ảnh tổng quan: { $sizes }
geo-pixel-is-point = Điểm ảnh biểu thị điểm
geo-layer = { $features } đối tượng, { $fields } trường
geo-tiles = { $table }, mức thu phóng { $zoom }, { $tiles } ô
fields-geo-geokeys = Khóa GeoTIFF
fields-geo-gdal = Siêu dữ liệu GDAL
fields-geo-wkt = Hệ tọa độ (WKT)
fields-geo-projjson = Hệ tọa độ (PROJJSON)
fields-geo-tileset = Bộ ô bản đồ
label-geo-attribution = Ghi công
fields-geo-header = Phần đầu
label-gifti-version = Phiên bản GIFTI
label-gifti-role = Nội dung
gifti-role-surface = Bề mặt
gifti-role-labels = Nhãn theo đỉnh
gifti-role-data = Giá trị theo đỉnh
label-gifti-arrays = Mảng dữ liệu
label-gifti-encoding = Mã hóa
label-gifti-vertices = Đỉnh
label-gifti-triangles = Tam giác
label-gifti-structure = Cấu trúc
label-gifti-geometry = Kiểu hình học
label-gifti-transform = Tọa độ
gifti-transform = { $from } (không cần chuyển sang { $to })
gifti-transform-applied = { $from } → { $to } (đã áp dụng)
label-gifti-surface = Hiển thị trên
label-gifti-array = Mảng
label-gifti-intent = Ý nghĩa giá trị
label-gifti-data-type = Kiểu dữ liệu
label-gifti-labels = Bảng nhãn
label-cifti-version = Phiên bản CIFTI
label-cifti-intent = Ý nghĩa giá trị
label-cifti-matrix = Ma trận
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = Bản đồ
cifti-maps-scalars = { $count } bản đồ vô hướng
cifti-maps-labels = { $count } bản đồ nhãn
cifti-maps-series = { $count } thời điểm
cifti-maps-parcels = { $count } phân vùng
cifti-maps-other = { $count }
label-cifti-dense = Kết nối
cifti-dense = { $seeds } điểm gốc, đọc { $size } cho mỗi điểm gốc
label-cifti-series = Chuỗi thời gian
cifti-series = từ { $start }, mỗi { $step } ({ $unit })
label-cifti-models = Mô hình não
label-cifti-parcels = Phân vùng
label-cifti-structures = Cấu trúc
label-cifti-voxels = Voxel dưới vỏ não
label-cifti-surface = Bề mặt
cifti-surface-found = { $structure }: { $vertices } đỉnh, { $file }
cifti-surface-missing = { $structure }: cần bề mặt có { $vertices } đỉnh (không có trong cùng thư mục)
label-cifti-shown = Hiển thị dưới dạng
cifti-shown-surfaces = Bề mặt tô màu
cifti-shown-voxels = Khối thể tích gồm các voxel dưới vỏ não
cifti-shown-connectivity = Kết nối của điểm gốc được chọn
label-cifti-left-out = Bản đồ bị bỏ qua
label-tract-format = Định dạng
label-tract-streamlines = Sợi thần kinh
tract-streamlines-shown = { $count } (hiển thị { $shown })
label-tract-points = Điểm
label-tract-mean-length = Độ dài trung bình
tract-mm = { $value } mm
label-tract-scalars = Giá trị vô hướng theo điểm
label-tract-properties = Thuộc tính theo sợi
label-tract-grid = Lưới
label-tract-voxel-size = Kích thước voxel
label-tract-voxel-order = Thứ tự voxel
label-tract-space = Tọa độ
tract-space-vox-to-ras = Theo ma trận voxel–RAS
tract-space-voxel-order = Theo thứ tự voxel (không có ma trận voxel–RAS)
tract-space-scanner = Không gian máy quét
label-tract-step = Bước dò sợi

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = Phần đầu tệp
label-header-created = Ngày tạo
label-header-creator = Tạo bởi
label-header-copyright = Bản quyền
label-header-project = Dự án
label-header-comment = Ghi chú
label-header-device = Thiết bị
label-header-timecode = Mã thời gian
label-header-edge-code = Mã mép phim
label-header-frame-rate = Tốc độ khung hình
label-header-frame = Khung hình
label-header-film = Phim
label-header-transfer = Hàm truyền
label-header-colorimetric = Đặc tính màu
label-header-window = Cửa sổ
label-header-resolution = Độ phân giải
label-header-compression = Nén
label-header-profile = Cấu hình
label-header-level = Cấp
label-header-decomposition = Số mức wavelet
label-header-colour-transform = Biến đổi màu
label-header-artboards = Bảng vẽ
label-header-not-drawn = Không hiển thị
label-header-approximated = Hiển thị gần đúng
label-header-encoding = Bộ ký tự
label-header-lines = Số dòng
label-header-line-ends = Ký tự cuối dòng
label-header-words = Số từ
label-header-pages = Số trang
label-header-pictures = Ảnh
label-header-pictures-not-shown = Ảnh không được hiển thị
label-header-tables = Bảng
label-header-rows = Số hàng
label-header-columns = Số cột
label-header-delimiter = Dấu tách
label-header-column-names = Tên cột
label-header-cues = Số câu phụ đề
label-header-cue-span = Khoảng thời gian phụ đề

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = Phông chữ
label-font-family = Họ phông chữ
label-font-style = Kiểu
label-font-face = Mặt chữ
font-face-of = { $index }/{ $count }
label-font-version = Phiên bản
label-font-designer = Nhà thiết kế
label-font-manufacturer = Nhà sản xuất
label-font-glyphs = Glyph
label-font-outlines = Đường viền chữ
font-outlines-truetype = TrueType (bậc hai)
font-outlines-cff = PostScript (CFF, bậc ba)
font-outlines-cff2 = PostScript (CFF2, bậc ba)
font-outlines-bitmap = Chỉ có bitmap
font-outlines-none = Không có
label-font-embedding = Quyền nhúng
font-embedding-installable = Được phép nhúng và cài đặt.
font-embedding-restricted = Không được phép nhúng.
font-embedding-preview-print = Chỉ được phép nhúng để xem và in.
font-embedding-editable = Được phép nhúng vào tài liệu có thể chỉnh sửa.
font-embedding-no-subsetting = Chỉ được nhúng toàn bộ phông chữ, không nhúng một phần.
font-embedding-bitmap-only = Chỉ được nhúng dưới dạng bitmap.
label-font-axes = Trục biến đổi
font-axis = { $name } { $min }–{ $max } ({ $default })
label-font-instances = Kiểu được đặt tên
label-font-colour = Glyph màu
font-colour-colr0 = Lớp COLR
font-colour-colr1 = Dải màu chuyển COLR v1
font-colour-sbix = Bitmap (sbix)
font-colour-cbdt = Bitmap (CBDT)
font-colour-svg = SVG
label-font-weight = Độ đậm
label-font-units-per-em = Số đơn vị mỗi em
label-font-tables = Bảng
label-font-licence = Giấy phép
label-font-licence-url = URL giấy phép
label-font-copyright = Bản quyền
label-font-trademark = Nhãn hiệu

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = Tài liệu
label-document-kind = Loại
document-kind-word = Tài liệu Word
document-kind-excel = Sổ làm việc Excel
document-kind-powerpoint = Bản trình bày PowerPoint
document-kind-pages = Tài liệu Pages
document-kind-numbers = Bảng tính Numbers
document-kind-keynote = Bản trình bày Keynote
document-kind-odf-text = Văn bản OpenDocument
document-kind-odf-spreadsheet = Bảng tính OpenDocument
document-kind-odf-presentation = Bản trình bày OpenDocument
document-kind-odf-graphics = Bản vẽ OpenDocument
document-kind-odf-other = Tệp OpenDocument
document-kind-playlist = Danh sách phát
label-playlist-items = Số mục
document-template = mẫu
document-macros = có macro
document-legacy = định dạng Office 97–2003
label-document-preview = Xem trước
document-preview-image = Ảnh { $format }
document-preview-none = Không có trong tệp này
label-document-subject = Chủ đề
label-document-author = Tác giả
label-document-description = Mô tả
label-document-category = Danh mục
label-document-last-saved-by = Người lưu cuối cùng
label-document-created = Ngày tạo
label-document-modified = Ngày sửa đổi
label-document-printed = In lần cuối
label-document-pages = Số trang
label-document-slides = Số trang chiếu
label-document-hidden-slides = Trang chiếu ẩn
label-document-notes = Trang ghi chú
label-document-sheets = Số trang tính
label-document-words = Số từ
label-document-characters = Số ký tự
label-document-paragraphs = Số đoạn văn
label-document-lines = Số dòng
label-document-editing-time = Tổng thời gian chỉnh sửa
document-minutes = { $minutes } phút
label-document-revision = Số lần sửa đổi
label-document-application = Lưu bằng
label-document-company = Công ty
label-document-template = Mẫu

## Books (EPUB)

group-book = Sách
label-book-authors = Tác giả
label-book-publisher = Nhà xuất bản
label-book-date = Ngày xuất bản
label-book-language = Ngôn ngữ
label-book-pages = Số trang
label-book-contents = Số mục trong mục lục
label-book-layout = Bố cục
book-layout-reflowable = Tự dàn trang
book-layout-fixed = Bố cục cố định
book-right-to-left = phải sang trái
label-book-version = Định dạng
book-version = EPUB { $version }
label-book-fonts = Phông chữ nhúng
book-fonts-obfuscated = { $count } ({ $obfuscated } bị làm rối)
label-book-subjects = Chủ đề
label-book-identifier = Mã định danh
label-book-rights = Quyền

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
