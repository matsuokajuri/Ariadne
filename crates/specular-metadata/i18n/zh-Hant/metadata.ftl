## Summary group titles

group-camera = 相機
group-exposure = 曝光
group-lens = 鏡頭
group-date = 日期和時間
group-location = 位置
group-drone = 無人機
label-gimbal = 雲台
label-flight = 飛行器
label-relative-altitude = 相對起飛點高度
drone-attitude = 偏航 { $yaw }，俯仰 { $pitch }，滾轉 { $roll }
label-thermal-data = 溫度
drone-thermal-refused = 不顯示：DJI 的 SDK 授權不允許
drone-thermal-refused-detail = 讀取 DJI 溫度需要 DJI 的 Thermal SDK，其授權僅涵蓋使用者自行建置的程式。已顯示影像及其中繼資料。
group-image = 影像
group-file = 檔案
group-rights = 著作權和描述
group-credentials = 內容憑證
group-medical = 醫學影像
group-inspection = 元件和檢測
group-nde-image = 檢測影像（DICONDE）
group-industrial-image = 檢測影像
group-science = 科學影像
group-em = 電子顯微鏡
group-spm = 掃描探針顯微鏡
group-slide = 玻片
group-microscopy = 顯微鏡
group-diffraction = 繞射
group-surface = 表面形貌
group-ebsd = 電子背向散射繞射
group-seismic = 地震資料
group-asdf = ASDF
group-root = ROOT
group-casa = CASA 影像
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = 纖維束追蹤
group-annotations = 標註
group-mass-spec = 質譜成像
group-thermal = 熱影像
group-cytometry = 流式細胞術
group-spectroscopy = 光譜學
group-ugrid = 非結構化網格
group-drawing = 圖面
group-volume = 體積

## Summary item labels

label-camera = 相機
label-software = 軟體
label-application = 應用程式
label-shutter = 快門速度
label-aperture = 光圈
label-iso = ISO
label-focal-length = 焦距
label-exposure-bias = 曝光補償
label-program = 模式
label-metering = 測光模式
label-white-balance = 白平衡
label-flash = 閃光燈
label-lens = 鏡頭
label-lens-make = 鏡頭製造商
label-lens-range = 鏡頭規格
label-focus-mode = 對焦模式
label-stabilisation = 防手震
label-taken = 拍攝日期
label-digitised = 數位化時間
label-edited = 上次編輯
label-place = 地點
label-coordinates = 座標
label-altitude = 高度
label-direction = 方向
label-accuracy = 精確度
label-gps-time = GPS 時間
label-dimensions = 尺寸
label-encoding = 編碼
label-motion = 動態
motion-kind-motion-photo = 動態相片
motion-kind-micro-video = 動態相片（MicroVideo）
motion-kind-samsung = Samsung 動態相片
motion-kind-live-photo = 原況照片
motion-duration = { $seconds } 秒
label-colour-profile = 色彩描述檔
label-orientation = 方向
label-file-name = 名稱
label-folder = 資料夾
label-file-size = 大小
label-format = 格式
label-modified = 修改日期
label-title = 標題
label-description = 描述
label-creator = 創作者
label-copyright = 著作權
label-keywords = 關鍵字
label-rating = 評等
label-colour-label = 色彩標籤
label-credentials = 內容憑證

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0（主影像）
fields-exif = Exif
fields-gps = GPS
fields-interop = 互通性
fields-ifd1 = IFD1（縮圖）
fields-icc = ICC 描述檔標頭
fields-xmp = XMP：{ $namespace }（{ $prefix }）
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] 基本
    [xmpRights] 著作權
    [xmpMM] 媒體管理
    [xmpDM] 動態媒體
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] 相機配件
    [photoshop] Photoshop
    [crs] Camera Raw 設定
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] PLUS 授權
    [GPano] 全景相片
    [GCamera] Google 相機
    [hdrgm] HDR 增益圖
    [mwg-rs] 區域
    [pdf] PDF
    [stEvt] 資源事件
    [stRef] 資源參照
   *[other] 其他
}
unknown-tag = 未知標籤 { $number }（{ $context }）
blob-bytes = （{ $num } 位元組）
maker-note-bytes = （{ $num } 位元組，製造商註記，未解碼）
more-values = { $shown }，…（共 { $total } 個值）

## Generic glue

list-separator = {"，"}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } 秒
exposure-time-seconds = { $seconds } 秒
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm（等效 { $equiv } mm）
focal-length-equiv-only = 等效 { $equiv } mm
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] 手動
    [2] 程式自動
    [3] 光圈優先
    [4] 快門優先
    [5] 創意（景深優先）
    [6] 動作（高速快門）
    [7] 人像
    [8] 風景
   *[other] 未知
}
metering-mode = { $value ->
    [1] 平均測光
    [2] 中央偏重平均測光
    [3] 點測光
    [4] 多點測光
    [5] 矩陣（權衡式）測光
    [6] 局部測光
   *[other] 其他
}
canon-focus-mode = { $value ->
    [0] 單次自動對焦
    [1] 人工智慧伺服自動對焦
    [2] 人工智慧自動對焦
    [3] 手動對焦
    [4] 單次
    [5] 連續
    [6] 手動對焦
    [16] 泛焦
    [256] 單次自動對焦（即時顯示）
    [257] 人工智慧伺服自動對焦（即時顯示）
    [258] 人工智慧自動對焦（即時顯示）
    [512] 短片快照對焦
    [519] 短片伺服自動對焦
   *[other] 其他
}
canon-stabilisation = { $value ->
    [0] 關閉
    [1] 開啟
    [2] 僅拍攝時
    [3] 搖攝
    [4] 動態
    [256] 關閉
    [257] 開啟
    [258] 僅拍攝時
    [259] 搖攝
    [260] 動態
   *[other] 其他
}
panasonic-focus-mode = { $value ->
    [1] 自動
    [2] 手動對焦
    [4] 自動（對焦按鈕）
    [5] 自動（連續）
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] 其他
}
panasonic-stabilisation = { $value ->
    [2] 開啟（光學）
    [3] 關閉
    [4] 開啟（模式 2）
    [5] 開啟（光學，搖攝）
    [6] 開啟（僅機身）
    [7] 開啟（僅機身，搖攝）
    [9] Dual IS
    [10] Dual IS（搖攝）
    [11] Dual IS 2
    [12] Dual IS 2（搖攝）
   *[other] 其他
}
label-comment = 備註
fields-tags = { $kind } 標籤
group-picture = 影像設定
fields-fujifilm = Fujifilm 製造商註記
label-film-simulation = 底片模擬
label-dynamic-range = 動態範圍
label-highlight-tone = 亮部
label-shadow-tone = 陰影
label-colour-setting = 色彩
label-sharpness = 銳利度
label-noise-reduction = 減少雜訊
label-clarity = 清晰度
label-grain-effect = 顆粒效果
label-colour-chrome = Color Chrome 效果
label-colour-chrome-blue = Color Chrome FX 藍色
label-shutter-type = 快門類型
label-drive-mode = 驅動模式
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia（標準）
    [256] 攝影棚人像
    [272] 攝影棚人像（提高飽和度）
    [288] Astia（柔和）
    [304] 攝影棚人像（提高銳利度）
    [512] Velvia（鮮豔）
    [768] 攝影棚人像 Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] 其他
}
fuji-monochrome = { $value ->
    [768] 黑白
    [769] 黑白，紅色濾鏡
    [770] 黑白，黃色濾鏡
    [771] 黑白，綠色濾鏡
    [784] 棕褐色
    [1280] Acros
    [1281] Acros，紅色濾鏡
    [1282] Acros，黃色濾鏡
    [1283] Acros，綠色濾鏡
   *[other] 黑白
}
fuji-white-balance = { $value ->
    [0] 自動
    [1] 自動（白色優先）
    [2] 自動（氣氛優先）
    [256] 日光
    [512] 陰天
    [768] 日光色螢光燈
    [769] 晝白色螢光燈
    [770] 白色螢光燈
    [771] 暖白色螢光燈
    [772] 客廳暖白色螢光燈
    [1024] 白熾燈
    [1280] 閃光燈
    [1536] 水中
    [3840] 自訂 1
    [3841] 自訂 2
    [3842] 自訂 3
    [3843] 自訂 4
    [3844] 自訂 5
    [4080] 色溫
   *[other] 其他
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = 自動（DR{ $percent }）
fuji-dynamic-range-setting = { $value ->
    [0] 自動
    [256] 標準（DR100）
    [512] 寬 1（DR230）
    [513] 寬 2（DR400）
   *[other] 其他
}
fuji-effect = { $value ->
    [0] 關閉
    [32] 弱
    [64] 強
   *[other] 其他
}
fuji-grain-size = { $value ->
    [16] 小
    [32] 大
   *[other] 其他
}
fuji-grain = { $strength }，{ $size }
fuji-shutter-type = { $value ->
    [0] 機械
    [1] 電子
    [2] 電子（長時間曝光）
    [3] 電子前簾
   *[other] 其他
}
fuji-drive-mode = { $value ->
    [0] 單張
    [1] 連拍（低速）
    [2] 連拍（高速）
   *[other] 其他
}
fuji-focus-mode = { $value ->
    [0] 手動
    [1] AF-S
    [2] AF-C
    [100] 自動
    [101] 手動
   *[other] 其他
}
fuji-stabilisation = { $kind }（{ $mode }）
fuji-stabilisation-kind = { $value ->
    [0] 無
    [1] 光學
    [2] 感光元件位移
    [3] 鏡頭
    [258] 感光元件位移和數位
    [512] 數位
   *[other] 其他
}
fuji-stabilisation-mode = { $value ->
    [0] 關閉
    [1] 開啟，連續
    [2] 開啟，僅拍攝時
   *[other] 其他
}
light-source = { $value ->
    [1] 日光
    [2] 螢光燈
    [3] 鎢絲燈
    [4] 閃光燈
    [9] 晴天
    [10] 陰天
    [11] 陰影
    [12] 日光色螢光燈
    [13] 晝白色螢光燈
    [14] 冷白色螢光燈
    [15] 白色螢光燈
    [16] 暖白色螢光燈
    [17] 標準光源 A
    [18] 標準光源 B
    [19] 標準光源 C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] 攝影棚鎢絲燈
   *[other] 其他
}
white-balance-auto = 自動
white-balance-manual = 手動
white-balance-manual-with-light = 手動（{ $light }）
flash-none = 無閃光燈功能
flash-fired = 閃光燈已擊發
flash-not-fired = 閃光燈未擊發
flash-forced-on = 強制開啟
flash-forced-off = 強制關閉
flash-auto = 自動模式
flash-return-not-detected = 未偵測到反射光
flash-return-detected = 偵測到反射光
flash-red-eye = 防紅眼

## Lens

lens-focal-single = { $mm } mm
lens-focal-range = { $min }–{ $max } mm
lens-aperture-single = f/{ $f }
lens-aperture-range = f/{ $min }–{ $max }
lens-range = { $focal } { $aperture }

## Date and time

date-with-weekday = { $date } { $weekday }
date-time = { $date } { $time }
date-time-zone = { $datetime }（{ $zone }）
zone-utc = UTC
zone-offset = UTC{ $offset }
gps-date-time = { $date } { $time } UTC
detail-zone-from-gps = 時區由 GPS 時鐘推算

## Location

coordinates = { $latRef ->
    [south] 南緯
   *[north] 北緯
} { $lat }°，{ $lonRef ->
    [west] 西經
   *[east] 東經
} { $lon }°
altitude = { $ref ->
    [above] 海拔 { $m } m
    [below] 低於海平面 { $m } m
   *[sea] 位於海平面
}
compass-point = { $point ->
    [n] 北
    [nne] 北北東
    [ne] 東北
    [ene] 東北東
    [e] 東
    [ese] 東南東
    [se] 東南
    [sse] 南南東
    [s] 南
    [ssw] 南南西
    [sw] 西南
    [wsw] 西南西
    [w] 西
    [wnw] 西北西
    [nw] 西北
   *[nnw] 北北西
}
facing = 朝向{ $point }（{ $degrees }°）
detail-true-north = 相對於真北
detail-magnetic-north = 相對於磁北
accuracy = ±{ $m } m
distance-km = { $km } km
place = { $city }，{ $country }
place-city-only = { $city }
place-near = { $place }附近
place-detail = { $areas } · 距{ $city }{ $distance }
place-detail-distance = 距{ $city }{ $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height }（{ $mp } MP）
encoding-bit-depth = { $bits } 位元
encoding-progressive = { $format }，漸進式
encoding-baseline = { $format }，基線
encoding-hierarchical = { $format }，階層式
encoding-alpha = { $format }，{ $alpha ->
    [premultiplied] 含預乘 Alpha
    [transparency] 含透明度
   *[alpha] 含 Alpha
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] 灰階
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] 索引色
    [Multichannel] 多通道
    [Duotone] 雙色調
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] 亮度/色度（YC）
    [Bayer] Bayer RAW
    [X-Trans] X-Trans RAW
    [CFA] 彩色濾光片陣列 RAW
    [LinearRaw] 線性 RAW
    [RGBE] RGBE（共用指數）
    [XYZE] XYZE（共用指數）
    [R] 單通道（R）
    [RG] 雙通道（RG）
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB（來自 EXIF 標籤，無內嵌描述檔）
orientation = { $value ->
    [1] 正常（不需旋轉）
    [2] 水平翻轉（已套用）
    [3] 旋轉 180°（已套用）
    [4] 垂直翻轉（已套用）
    [5] 水平翻轉並逆時針旋轉 90°（已套用）
    [6] 順時針旋轉 90°（已套用）
    [7] 水平翻轉並順時針旋轉 90°（已套用）
    [8] 逆時針旋轉 90°（已套用）
   *[other] 未知（{ $value }）
}
orientation-short = { $value ->
    [1] 正常
    [2] 水平翻轉
    [3] 旋轉 180°
    [4] 垂直翻轉
    [5] 水平翻轉並逆時針旋轉 90°
    [6] 順時針旋轉 90°
    [7] 水平翻轉並順時針旋轉 90°
    [8] 逆時針旋轉 90°
   *[other] 值 { $value }
}

## File

file-size-bytes = { $num } 位元組
file-size-unit = { $num } { $unit ->
    [kb] KB
    [mb] MB
    [gb] GB
    [tb] TB
   *[pb] PB
}

## Rights

rating-rejected = 已拒絕
rating-stars = { $stars }（{ $n }/5）

## Content credentials

c2pa-present = 有（未驗證）
c2pa-detail = 此檔案包含 C2PA 資訊清單，但尚未驗證其簽章。

## ICC header values

icc-class = { $class ->
    [scnr] 輸入裝置
    [mntr] 顯示裝置
    [prtr] 輸出裝置
    [link] 裝置連結
    [spac] 色彩空間
    [abst] 抽象
    [nmcl] 具名色彩
   *[other] 未知
}
icc-intent = { $intent ->
    [0] 感知
    [1] 相對色度
    [2] 飽和度
    [3] 絕對色度
   *[other] 未知
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] 未指定
   *[other] 未知
}
icc-coded = { $name }（{ $code }）

## Medical images (DICOM)

label-modality = 造影方式
label-body-part = 身體部位
label-study = 檢查
label-series = 序列
label-slice-thickness = 切片厚度
label-pixel-spacing = 像素間距
label-imager-pixel-spacing = 偵測器像素間距
label-frames = 影格數
label-transfer-syntax = 傳輸語法
label-document = 文件
label-document-type = 文件類型
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name }（有損壓縮）
detail-pixel-spacing = 病患體內像素中心之間的距離（列 × 欄）。
detail-pixel-spacing-object = 物體內像素中心之間的距離（列 × 欄）。
detail-imager-pixel-spacing = 於偵測器處測得，未校正放大效應：病患體內的實際距離通常較小。

## Industrial inspection (DICONDE)

label-nde-component-shape = 元件形狀
label-nde-component-manufacturer = 元件製造商
label-nde-material = 材料
label-nde-thickness = 材料厚度
label-nde-pipe-diameter = 管徑
label-nde-source = 射線源
label-nde-environment = 環境
label-nde-iqi = 像質計
label-nde-indications = 瑕疵顯示
label-nde-standard = 標準

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = 體素大小
label-data-type = 資料類型
label-time-points = 時間點
label-orientation-source = 方向來源
label-intent = 數值含義
label-compression = 壓縮
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = Analyze 檔案標頭（不可靠）
volume-orient-space = NRRD 空間方向
volume-orient-transform = MetaImage 轉換
volume-orient-spacings = 僅有體素間距
volume-orient-none = 未說明
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = FreeSurfer 預設值（不可靠）
volume-orient-minc = MINC 維度方向餘弦
volume-orient-object = 物體座標（無病患方向）
volume-orient-parrec = Philips 傾角與偏心
volume-orient-ecat = ECAT 體素大小與偏移（不可靠）
volume-content-projections = 投影（原始掃描）
volume-content-reconstruction = 重建體積
volume-coords-rectilinear = 直線網格（間距不均，以等距顯示）
label-volume-tr = 重複時間
label-volume-te = 回音時間
label-volume-ti = 反轉時間
label-volume-flip = 翻轉角
label-volume-fov = 視野
label-volume-field = 磁場強度
label-volume-pedir = 相位編碼
label-volume-cmdline = 命令列
label-volume-xform = Talairach 轉換
label-volume-content = 內容
label-volume-projections = 投影數
label-volume-angles = 旋轉範圍
label-volume-angle-step = 旋轉間隔
label-volume-kv = 管電壓
label-volume-current = 管電流
label-volume-power = 射線源功率
label-volume-exposure = 曝光
label-volume-sod = 射線源到物體距離
label-volume-odd = 物體到偵測器距離
label-volume-sdd = 射線源到偵測器距離
label-volume-magnification = 光學放大倍率
label-volume-binning = 像素合併
label-volume-objective = 物鏡
label-volume-filter = 射線源濾片
label-volume-camera = 偵測器
label-volume-instrument = 儀器
label-volume-software = 軟體
label-volume-date = 擷取時間
label-volume-ring = 環狀假影校正
label-volume-smoothing = 平滑化
label-volume-coords = 網格
label-volume-eye = 眼別
label-volume-technique = 技術
label-volume-version = 格式版本
label-volume-isotope = 同位素
label-volume-tracer = 示蹤劑
label-volume-units = 單位
volume-eye-right = 右眼（OD）
volume-eye-left = 左眼（OS）
detail-volume-unreliable = 檔案未說明其座標軸在病患體內的指向：左右可能顛倒，因此不顯示方向標籤。
detail-volume-object = 座標軸屬於掃描儀而非病患，因此不顯示方向標籤。

## Scientific images (FITS, XISF)

label-object = 天體
label-telescope = 望遠鏡
label-instrument = 儀器
label-filter = 濾鏡
label-observed = 觀測時間
label-exposure-time = 曝光時間
label-sample = 樣本類型
label-unit = 單位
label-hdu = 擴充單元
label-centre = 中心
label-centre-deg = 中心（度）
label-frame = 座標系統
science-frame-galactic = 銀道
science-frame-ecliptic = 黃道
label-projection = 投影
label-pixel-scale = 像素尺度
science-seconds = { $seconds } 秒
science-arcsec-px = 每像素 { $arcsec }″
label-distortion = 畸變
label-wcs = 世界座標
science-wcs-unsupported = 不支援：{ $reason }
science-wcs-approximate = 近似值（僅依指向，不含畸變）
label-observer = 觀測者
label-bayer = Bayer 陣列
label-capture-start = 拍攝開始（UTC）
label-capture-end = 拍攝結束（UTC）
label-frame-rate = 影格速率
science-fps = { $fps } fps
science-frames-cut = { $frames } / { $declared }
label-dataset = 資料集
label-pixel-size = 像素大小
science-pixel-size = 每像素 { $size } { $unit }
label-microscope = 顯微鏡
label-voltage = 加速電壓
label-magnification = 放大倍率
label-imaging-mode = 模式
label-detector = 偵測器
label-acquired = 擷取時間
label-field-of-view = 視野
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = 製造商
label-scanner = 掃描儀
label-objective = 物鏡
label-pyramid-levels = 層級
label-emissivity = 發射率
label-object-distance = 物體距離
label-reflected-temperature = 反射溫度
label-atmospheric-temperature = 大氣溫度
label-humidity = 相對濕度
label-raw-range = 原始值範圍
label-temperature-range = 溫度範圍
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }：{ $sizes }
label-wavelength = 波長
xtal-angstrom = { $value } Å
label-photon-energy = 光子能量
xtal-kev = { $value } keV
label-detector-distance = 偵測器距離
xtal-mm = { $value } mm
label-beam-centre = 光束中心
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = 偵測器 2θ
xtal-degrees = { $value }°
label-phi = φ 角
label-omega = ω 角
label-chi = χ 角
label-kappa = κ 角
label-oscillation = 振盪
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = 繞 { $axis } 軸 { $start }° + { $width }°
label-overload = 過載值
label-resolution = 解析度
xtal-resolution = 邊緣 { $edge } Å，角落 { $corner } Å
label-geometry = 幾何配置
xtal-curved = 彎曲影像板：無 q、d 或解析度環
xtal-incomplete = 標頭不完整：無 q、d 或解析度環
fields-science-header = { $format } 標頭
fields-asdf-tree = ASDF 樹狀結構
label-asdf-model = 資料模型
label-asdf-version = 檔案版本
label-asdf-standard = ASDF 標準
label-asdf-library = 寫入程式
fields-root-keys = ROOT 鍵
label-root-version = ROOT 版本
label-root-compression = 壓縮
label-root-keys = 鍵
label-root-class = 類別
label-root-name = 名稱
label-root-title = 標題
label-root-entries = 項目數
label-root-sum-weights = 權重總和
label-root-points = 點數
label-root-axis = { $axis } 軸
root-axis-fixed = { $quantity }：{ $bins } 個區間，{ $min } 至 { $max }
root-axis-variable = { $quantity }：{ $bins } 個不等寬區間，{ $min } 至 { $max }
label-root-mean-rms = { $axis } 的平均值和 RMS
root-mean-rms = { $mean } ± { $rms }
label-root-trees = 樹
root-tree = { $name }（{ $entries } 個項目）
label-casa-type = 影像類型
casa-type-image = 復原影像
casa-type-residual = 殘差
casa-type-model = 模型
casa-type-pb = 主波束
casa-type-mask = CLEAN 遮罩
casa-type-psf = 點擴散函數
casa-type-sumwt = 權重總和
casa-type-weight = 權重
label-casa-beam = 復原波束
casa-beam = { $major }″ × { $minor }″，位置角 { $pa }°
label-casa-plane-beams = 各平面波束
casa-plane-beams = { $count } 個波束，長軸 { $min }″ 至 { $max }″
label-casa-rest-frequency = 靜止頻率
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = 光譜參考系
label-casa-velocity = 速度定義
casa-velocity-radio = 電波
casa-velocity-optical = 光學
casa-velocity-relativistic = 相對論
label-casa-mask = 預設遮罩
label-casa-storage = 儲存方式
casa-storage-big = { $manager }，大端序
casa-storage-little = { $manager }，小端序
label-ugrid-name = 網格
label-ugrid-convention = 慣例
label-ugrid-nodes = 節點
label-ugrid-faces = 面
label-ugrid-edges = 邊
label-ugrid-shapes = 面的形狀
label-ugrid-coordinates = 座標
label-ugrid-values = 數值所在
label-ugrid-split = 繪製時分割
ugrid-triangles = { $count } 個三角形
ugrid-quads = { $count } 個四邊形
ugrid-polygons = { $count } 個多邊形（最多 { $max } 個節點）
ugrid-lonlat = 經度和緯度
ugrid-projected = 投影 x 和 y
ugrid-projected-unit = 投影 x 和 y（{ $unit }）
ugrid-on-faces = 面（均勻填色）
ugrid-on-nodes = 節點（在面上內插）
ugrid-grid-only = 無：影像顯示每個面的節點數
ugrid-split = { $count } 個位於 180° 經線或極點的面
label-annotation-file = 檔案
annotation-source = { $file }（{ $format }）
label-annotation-shapes = 形狀
label-annotation-groups = 群組
label-annotation-skipped = 已省略
annotation-polygon = 多邊形
annotation-polyline = 折線
annotation-rectangle = 矩形
annotation-ellipse = 橢圓
annotation-point = 點
annotation-points = 多個點
annotation-ruler = 尺規
annotation-arrow = 箭頭
annotation-more = 及另外 { $count } 個
fields-annotations-header = { $file } 中的標註
label-drawing-version = 版本
label-drawing-units = 單位
label-drawing-extents = 範圍
label-drawing-sheet = 圖紙
label-drawing-layouts = 配置
label-drawing-layers = 圖層
label-drawing-entities = 圖元
label-drawing-codepage = 字碼頁
label-drawing-missing-fonts = 已取代的字型
drawing-missing-font = { $file }（樣式 { $styles }），以 { $substitute } 繪製
drawing-missing-bigfont = { $file }（樣式 { $styles }），以備用字型繪製
label-survey-crs = 座標系統
survey-crs-none = 未註明
label-survey-project = 專案名稱
label-survey-application = 寫入程式
label-survey-surface = 地形曲面
survey-surface = { $name }：{ $points } 個點，{ $triangles } 個三角形；平面面積 { $area } { $unit }²，表面積 { $area3d } { $unit }²；最低點以上體積 { $volume } { $unit }³；高程 { $zmin }–{ $zmax } { $unit }；等高線間距 { $interval } { $unit }
label-survey-alignment = 定線
survey-alignment = { $name }：{ $length } { $unit }，樁號 { $start } 至 { $end }
label-drawing-shx-fonts = SHX 字型
label-drawing-warnings = 問題
label-plot-paper = 紙張
plot-page-of = { $page } / { $pages }
label-plot-page = 頁
label-plot-pens = 使用的筆
label-plot-job = 列印工作
label-plot-items = 繪製項目
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = 模型
drawing-layers-off = { $num }，其中 { $off } 個關閉或凍結
drawing-units = { $code ->
    [1] 英吋
    [2] 英呎
    [3] 英里
    [4] 公釐
    [5] 公分
    [6] 公尺
    [7] 公里
    [8] 微英吋
    [9] 密耳
    [10] 碼
    [11] 埃
    [12] 奈米
    [13] 微米
    [14] 公寸
    [15] 公丈
    [16] 公引
    [17] 十億公尺
    [18] 天文單位
    [19] 光年
    [20] 秒差距
    [21] 美國測量英呎
   *[other] 無單位
}
fields-drawing-entities = { $format } 圖元

## IC layouts (GDSII)

label-layout-library = 元件庫
label-layout-units = 單位
layout-units = 資料庫單位 { $db }，使用者單位 { $user }
label-layout-cell = 單元
label-layout-cells = 單元數
label-layout-top-cells = 頂層單元
layout-top-cells-more = { $names } 及另外 { $more } 個
label-layout-layers = 圖層
label-layout-shapes = 圖形
label-layout-texts = 標籤
label-layout-references = 參照
layout-references = { $refs }（放置 { $placements } 次）
label-layout-flat-shapes = 展平後的圖形
label-layout-bounds = 範圍
layout-bounds = { $x0 }, { $y0 } 至 { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = 電路板
group-schematic = 電路圖
label-pcb-view = 檢視
label-pcb-project = 專案
label-pcb-revision = 版本
label-pcb-date = 日期
label-pcb-generator = 產生軟體
label-pcb-size = 電路板尺寸
label-pcb-thickness = 板厚
label-pcb-copper-layers = 銅層
label-pcb-sheets = 圖紙
label-pcb-layers = 板層
pcb-layer-role = { $name }（{ $role }）
label-pcb-components = 封裝
label-pcb-symbols = 符號
label-pcb-nets = 網路
label-pcb-tracks = 走線
label-pcb-wires = 導線
label-pcb-vias = 導孔
label-pcb-holes = 鑽孔
pcb-holes = { $holes } 個，{ $sizes } 種孔徑
label-pcb-apertures = 光圈
pcb-role-inner-copper = 內層銅 { $n }
pcb-role-top-copper = 頂層銅
pcb-role-bottom-copper = 底層銅
pcb-role-top-solder-mask = 頂層防焊
pcb-role-bottom-solder-mask = 底層防焊
pcb-role-top-silkscreen = 頂層絲印
pcb-role-bottom-silkscreen = 底層絲印
pcb-role-top-paste = 頂層鋼板
pcb-role-bottom-paste = 底層鋼板
pcb-role-top-solder-paste = 頂層錫膏
pcb-role-bottom-solder-paste = 底層錫膏
pcb-role-top-adhesive = 頂層黏膠
pcb-role-bottom-adhesive = 底層黏膠
pcb-role-top-courtyard = 頂層佔位區
pcb-role-bottom-courtyard = 底層佔位區
pcb-role-top-fabrication = 頂層製造
pcb-role-bottom-fabrication = 底層製造
pcb-role-board-outline = 板框
pcb-role-plated-drill = 電鍍鑽孔
pcb-role-non-plated-drill = 非電鍍鑽孔
pcb-role-drill = 鑽孔
pcb-role-drill-holes = 鑽孔孔位
pcb-role-mechanical = 機構層
pcb-role-margin = 邊距
pcb-role-drawings = 圖面
pcb-role-comments = 註解
pcb-role-engineering-change-1 = 工程變更 1
pcb-role-engineering-change-2 = 工程變更 2
pcb-role-vias = 導孔
pcb-role-other = 其他
pcb-role-unknown = 未知
label-pcb-macros = 光圈巨集

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = 圖譜
label-spectrum-format = 格式
label-spectrum-technique = 技術
label-spectrum-title = 標題
label-spectrum-page = 頁
spectrum-page-of = { $page } / { $pages }：{ $name }
spectrum-axis = { $title }（{ $unit }）
label-spectrum-x = X 軸
label-spectrum-y = Y 軸
label-spectrum-nucleus = 原子核
label-spectrum-frequency = 光譜儀頻率
label-spectrum-solvent = 溶劑
label-spectrum-pulse-program = 脈衝程式
label-spectrum-spectra = 圖譜數
label-spectrum-points = 點數
label-spectrum-instrument = 儀器
label-spectrum-origin = 來源
label-spectrum-date = 測量時間
label-spectrum-processing = 處理
spectrum-technique-ir = 紅外線
spectrum-technique-raman = 拉曼
spectrum-technique-uv-vis = 紫外光-可見光
spectrum-technique-fluorescence = 螢光
spectrum-technique-nmr = 核磁共振
spectrum-technique-ms = 質譜
spectrum-technique-chromatogram = 層析圖
spectrum-technique-other = 圖譜

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = 3D 模型
label-triangles = 三角形
label-vertices = 頂點
label-materials = 材質
label-textures = 貼圖
label-up-axis = 向上軸
mesh-textures-missing = { $count }（缺少 { $missing } 個）

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = 結構
label-structure-id = 條目
label-structure-classification = 分類
label-structure-method = 實驗方法
label-structure-resolution = 解析度
structure-resolution = { $value } Å
label-structure-deposited = 提交日期
label-structure-formula = 化學式
label-structure-chains = 鏈
label-structure-residues = 殘基
label-structure-atoms = 原子
structure-atoms-cell = { $count }（非對稱單元中 { $asymmetric } 個）
label-structure-bonds = 鍵結
label-structure-models = 模型
label-structure-records = 記錄
structure-first-of = { $count }（顯示第一個）
label-structure-ligands = 配體
structure-ligands-more = { $list } 及另外 { $more } 個
label-structure-cell = 晶胞
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = 空間群
label-structure-secondary = 二級結構
structure-ss-file = 來自檔案
structure-ss-computed = 由主鏈計算

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = 程式庫
label-hdf4-datasets = 資料集
label-hdf4-images = 點陣影像
label-hdf4-vgroups = 群組
label-hdf4-vdatas = 資料表
group-hdf-eos = HDF-EOS
label-eos-version = 版本
label-eos-structures = 結構
eos-grids = { $count } 個網格（{ $names }）
eos-swaths = { $count } 個掃描帶（{ $names }）
eos-points = { $count } 個點結構
label-eos-structure = 結構
label-eos-projection = 投影
label-eos-grid-size = 網格大小
eos-grid-size = { $width } × { $height }
label-eos-corners = 角點
label-eos-product = 產品
label-eos-time = 時間
eos-time = { $begin } 至 { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = 行星影像
label-planetary-target = 目標天體
label-planetary-mission = 任務
label-planetary-spacecraft = 太空載具
label-planetary-start = 開始時間
label-planetary-stop = 結束時間
label-planetary-product = 產品 ID
label-planetary-projection = 地圖投影
label-planetary-resolution = 解析度
planetary-metres-per-pixel = 每像素 { $metres } m
planetary-pixels-per-degree = 每度 { $pixels } 像素
label-planetary-centre = 投影中心
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = 涵蓋範圍
planetary-coverage = 緯度 { $south }° 至 { $north }°，經度 { $west }° 至 { $east }°
label-planetary-radius = 天體半徑
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = 伺服器
omero-server-user = { $server }（以 { $user } 的身分）
omero-server-public = { $server }（公開）
label-omero-image = 影像
omero-image = { $name }（ID { $id }）
label-omero-project = 專案
label-omero-screen = 篩選實驗
label-omero-owner = 擁有者
omero-owner-group = { $owner }（{ $group }）
label-omero-acquired = 擷取時間
label-omero-dimensions = 尺寸
omero-size = { $width } × { $height }
omero-z = { $count } 個 Z 平面
omero-c = { $count } 個通道
omero-t = { $count } 個時間點
label-omero-physical = 像素大小
label-omero-channels = 通道
omero-channel-hidden = { $channel }（已隱藏）
label-omero-fetched = 取得方式
omero-fetched-tiles = { $width } × { $height } 的 { $encoding } 圖磚，{ $levels } 個層級
omero-fetched-whole = 整個平面，格式為 { $encoding }

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = 反射變換成像
label-rti-basis = 基底
label-rti-order = 階數
label-rti-terms = 係數
label-rti-colour = 色彩配置
label-rti-planes = 平面
label-rti-scale = 縮放
label-rti-bias = 偏移

## Point clouds

group-points = 點雲
label-points = 點數
points-subsampled = { $loaded } / { $total }
label-point-format = 點格式
label-crs = 座標系統
label-attributes = 屬性
points-channel-rgb = RGB
points-channel-intensity = 反射強度
points-channel-classification = 分類
points-channel-returns = 回波
label-classes = 類別
label-scans = 掃描
point-class-0 = 未曾分類
point-class-1 = 未分類
point-class-2 = 地面
point-class-3 = 低植被
point-class-4 = 中植被
point-class-5 = 高植被
point-class-6 = 建築物
point-class-7 = 低點（雜訊）
point-class-8 = 模型關鍵點
point-class-9 = 水體
point-class-10 = 鐵軌
point-class-11 = 路面
point-class-12 = 重疊
point-class-13 = 架空地線
point-class-14 = 導線
point-class-15 = 輸電塔
point-class-16 = 導線連接器
point-class-17 = 橋面
point-class-18 = 高點（雜訊）
point-class-19 = 架空結構
point-class-20 = 忽略的地面
point-class-21 = 雪
point-class-22 = 時間排除
point-class-other = 類別 { $class }

## Gaussian splats

group-splats = 高斯潑濺
label-splats = 高斯點
splats-shown-of = { $shown } / { $total }
label-splat-harmonics = 視角相依色彩
splats-harmonics-none = 無
splats-format-antialiased = { $format }，以反鋸齒訓練

## Warnings

warn-not-diagnostic = 不可用於診斷。Specular 是一般影像檢視器，不是醫療器材：其顯示未經診斷用途校正。
warn-gps = 此檔案記錄了拍攝地點。如需保密，請在分享前移除位置資訊。
warn-null-island = GPS 位置恰好為 0°, 0°。相機可能未能定位，因此該位置很可能有誤。
warn-date-future = 拍攝日期在未來。相機時鐘可能設定錯誤。
warn-icc-damaged = 內嵌的色彩描述檔已損毀，無法讀取。
warn-metadata-failed = 由於 Specular 發生錯誤，無法讀取中繼資料。影像本身沒有問題。
warn-orientation-conflict = EXIF 與 XMP 的方向資訊不一致（EXIF：{ $exif }，XMP：{ $xmp }）。已使用 EXIF 的值。
warn-exif-damaged = 部分 EXIF 資料無法讀取（{ $error }），其餘資料已顯示。
warn-xmp-damaged = XMP 中繼資料格式錯誤（{ $error }），僅能讀取其中一部分。

## About box

geonames-attribution = 地名：GeoNames（www.geonames.org），採用創用 CC 姓名標示 4.0 授權條款（CC BY 4.0，https://creativecommons.org/licenses/by/4.0/）。離線查詢由 Grant Miner 開發的 reverse_geocoder crate 提供（MIT 或 Apache-2.0）。資料已轉換為城市清單，依「現狀」提供，不附帶任何擔保。

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] 全解析度影像
    [1] 低解析度影像
    [2] 多頁影像中的一頁
    [4] 透明度遮罩
   *[other] 其他
}
predictor = { $value ->
    [1] 無
    [2] 水平差分
    [3] 浮點差分
   *[other] 其他
}
extra-samples = { $value ->
    [0] 未指定
    [1] 預乘 Alpha
    [2] 非預乘 Alpha
   *[other] 其他
}
sample-format = { $value ->
    [1] 不帶正負號的整數
    [2] 帶正負號的整數
    [3] 浮點
    [4] 未定義
   *[other] 其他
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = 地理空間
label-geo-crs = 座標系統
label-geo-datum = 大地基準
label-geo-projection = 投影
label-geo-unit = 單位
label-geo-bounds = 範圍
label-geo-lonlat-bounds = 經緯度
label-geo-pixel-size = 像素大小
label-geo-overviews = 概觀
label-geo-nodata = 無資料值
label-geo-raster-type = 網格類型
label-geo-vertical = 高程基準
label-geo-citation = 引用說明
label-geo-features = 圖徵
label-geo-vertices = 頂點
label-geo-layer = 圖層
label-geo-layers = 圖層
label-geo-tiles = 圖磚
label-geo-encoding = 文字編碼
label-geo-warnings = 問題
label-geo-sidecars = 搭配的檔案
geo-projection-unsupported = { $method }（不支援座標）
label-geo-to-wgs84 = 轉換至 WGS 84
geo-to-wgs84-same = 不需轉換
geo-to-wgs84-helmert = 基準轉換（Helmert）
geo-to-wgs84-by-area = 基準轉換（Helmert，依區域選擇）
geo-to-wgs84-unknown = 未知：座標使用檔案本身的基準
geo-crs-epsg = { $name }（EPSG:{ $code }）
geo-crs-unknown = 未註明
geo-bounds = { $x0 }, { $y0 } 至 { $x1 }, { $y1 }
geo-lonlat-bounds = 經度 { $west }° 至 { $east }°，緯度 { $south }° 至 { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n } 層概觀：{ $sizes }
geo-pixel-is-point = 像素為點
geo-layer = { $features } 個圖徵，{ $fields } 個欄位
geo-tiles = { $table }，縮放層級 { $zoom }，{ $tiles } 個圖磚
fields-geo-geokeys = GeoTIFF 鍵
fields-geo-gdal = GDAL 中繼資料
fields-geo-wkt = 座標系統（WKT）
fields-geo-projjson = 座標系統（PROJJSON）
fields-geo-tileset = 圖磚集
label-geo-attribution = 來源標示
fields-geo-header = 檔案標頭
label-gifti-version = GIFTI 版本
label-gifti-role = 內容
gifti-role-surface = 表面
gifti-role-labels = 每個頂點的標籤
gifti-role-data = 每個頂點的數值
label-gifti-arrays = 資料陣列
label-gifti-encoding = 編碼
label-gifti-vertices = 頂點
label-gifti-triangles = 三角形
label-gifti-structure = 結構
label-gifti-geometry = 幾何類型
label-gifti-transform = 座標
gifti-transform = { $from }（不需轉換至 { $to }）
gifti-transform-applied = { $from } → { $to }（已套用）
label-gifti-surface = 顯示於
label-gifti-array = 陣列
label-gifti-intent = 資料用途
label-gifti-data-type = 資料類型
label-gifti-labels = 標籤表
label-cifti-version = CIFTI 版本
label-cifti-intent = 資料用途
label-cifti-matrix = 矩陣
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = 圖
cifti-maps-scalars = { $count } 個純量圖
cifti-maps-labels = { $count } 個標籤圖
cifti-maps-series = { $count } 個時間點
cifti-maps-parcels = { $count } 個分區
cifti-maps-other = { $count }
label-cifti-dense = 連結性
cifti-dense = { $seeds } 個種子點，每個種子點讀取 { $size }
label-cifti-series = 序列
cifti-series = 自 { $start } 起，每 { $step }（{ $unit }）
label-cifti-models = 腦模型
label-cifti-parcels = 分區
label-cifti-structures = 結構
label-cifti-voxels = 皮質下體素
label-cifti-surface = 表面
cifti-surface-found = { $structure }：{ $vertices } 個頂點，{ $file }
cifti-surface-missing = { $structure }：需要含 { $vertices } 個頂點的表面（同一位置找不到）
label-cifti-shown = 顯示方式
cifti-shown-surfaces = 著色表面
cifti-shown-voxels = 皮質下體素的體積
cifti-shown-connectivity = 所選種子點的連結性
label-cifti-left-out = 省略的圖
label-tract-format = 格式
label-tract-streamlines = 纖維
tract-streamlines-shown = { $count }（顯示 { $shown } 條）
label-tract-points = 點
label-tract-mean-length = 平均長度
tract-mm = { $value } mm
label-tract-scalars = 每個點的純量
label-tract-properties = 每條纖維的屬性
label-tract-grid = 網格
label-tract-voxel-size = 體素大小
label-tract-voxel-order = 體素順序
label-tract-space = 座標
tract-space-vox-to-ras = 依體素至 RAS 的矩陣
tract-space-voxel-order = 依體素順序（沒有體素至 RAS 的矩陣）
tract-space-scanner = 掃描儀空間
label-tract-step = 步長

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = 檔案標頭
label-header-created = 建立時間
label-header-creator = 建立者
label-header-copyright = 著作權
label-header-project = 專案
label-header-comment = 備註
label-header-device = 裝置
label-header-timecode = 時間碼
label-header-edge-code = 片邊碼
label-header-frame-rate = 影格速率
label-header-frame = 影格
label-header-film = 底片
label-header-transfer = 轉移函數
label-header-colorimetric = 色度
label-header-window = 視窗
label-header-resolution = 解析度
label-header-compression = 壓縮
label-header-profile = 規格
label-header-level = 等級
label-header-decomposition = 小波分解層數
label-header-colour-transform = 色彩轉換
label-header-artboards = 工作區域
label-header-not-drawn = 未繪製
label-header-approximated = 近似繪製
label-header-encoding = 字元集
label-header-lines = 行數
label-header-line-ends = 換行符號
label-header-words = 字數
label-header-pages = 頁數
label-header-pictures = 圖片
label-header-pictures-not-shown = 未顯示的圖片
label-header-tables = 表格
label-header-rows = 列數
label-header-columns = 欄數
label-header-delimiter = 分隔符號
label-header-column-names = 欄名
label-header-cues = 字幕數
label-header-cue-span = 字幕起迄

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = 字型
label-font-family = 字型家族
label-font-style = 樣式
label-font-face = 字體
font-face-of = 第 { $index } 個，共 { $count } 個
label-font-version = 版本
label-font-designer = 設計者
label-font-manufacturer = 字型廠商
label-font-glyphs = 字符
label-font-outlines = 輪廓
font-outlines-truetype = TrueType（二次）
font-outlines-cff = PostScript（CFF，三次）
font-outlines-cff2 = PostScript（CFF2，三次）
font-outlines-bitmap = 僅點陣圖
font-outlines-none = 無
label-font-embedding = 內嵌權限
font-embedding-installable = 可內嵌並安裝。
font-embedding-restricted = 不可內嵌。
font-embedding-preview-print = 內嵌後僅可檢視和列印。
font-embedding-editable = 可內嵌於可編輯的文件。
font-embedding-no-subsetting = 僅可完整內嵌，不可取子集。
font-embedding-bitmap-only = 僅可內嵌點陣圖。
label-font-axes = 變化軸
font-axis = { $name } { $min }–{ $max }（{ $default }）
label-font-instances = 具名樣式
label-font-colour = 彩色字符
font-colour-colr0 = COLR 圖層
font-colour-colr1 = COLR v1 漸層
font-colour-sbix = 點陣圖（sbix）
font-colour-cbdt = 點陣圖（CBDT）
font-colour-svg = SVG
label-font-weight = 字重
label-font-units-per-em = 每 em 單位數
label-font-tables = 資料表
label-font-licence = 授權
label-font-licence-url = 授權網址
label-font-copyright = 著作權
label-font-trademark = 商標

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = 文件
label-document-kind = 類型
document-kind-word = Word 文件
document-kind-excel = Excel 活頁簿
document-kind-powerpoint = PowerPoint 簡報
document-kind-pages = Pages 文件
document-kind-numbers = Numbers 試算表
document-kind-keynote = Keynote 簡報
document-kind-odf-text = OpenDocument 文字文件
document-kind-odf-spreadsheet = OpenDocument 試算表
document-kind-odf-presentation = OpenDocument 簡報
document-kind-odf-graphics = OpenDocument 繪圖
document-kind-odf-other = OpenDocument 檔案
document-kind-playlist = 播放清單
label-playlist-items = 項目
document-template = 範本
document-macros = 含巨集
document-legacy = Office 97–2003 格式
label-document-preview = 預覽
document-preview-image = { $format } 影像
document-preview-none = 此檔案中沒有
label-document-subject = 主旨
label-document-author = 作者
label-document-description = 描述
label-document-category = 類別
label-document-last-saved-by = 上次儲存者
label-document-created = 建立時間
label-document-modified = 修改日期
label-document-printed = 上次列印時間
label-document-pages = 頁數
label-document-slides = 投影片數
label-document-hidden-slides = 隱藏的投影片數
label-document-notes = 備忘稿頁數
label-document-sheets = 工作表數
label-document-words = 字數
label-document-characters = 字元數
label-document-paragraphs = 段落數
label-document-lines = 行數
label-document-editing-time = 編輯時間
document-minutes = { $minutes } 分鐘
label-document-revision = 修訂次數
label-document-application = 儲存程式
label-document-company = 公司
label-document-template = 範本

## Books (EPUB)

group-book = 書籍
label-book-authors = 作者
label-book-publisher = 出版社
label-book-date = 出版日期
label-book-language = 語言
label-book-pages = 頁數
label-book-contents = 目錄項目
label-book-layout = 版面
book-layout-reflowable = 可重排
book-layout-fixed = 固定版面
book-right-to-left = 由右至左
label-book-version = 格式
book-version = EPUB { $version }
label-book-fonts = 內嵌的字型
book-fonts-obfuscated = { $count }（{ $obfuscated } 個已混淆）
label-book-subjects = 主題
label-book-identifier = 識別碼
label-book-rights = 權利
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
