## Summary group titles

group-camera = 카메라
group-exposure = 노출
group-lens = 렌즈
group-date = 날짜 및 시간
group-location = 위치
group-drone = 드론
label-gimbal = 짐벌
label-flight = 기체
label-relative-altitude = 이륙 지점 기준 고도
drone-attitude = 요 { $yaw }, 피치 { $pitch }, 롤 { $roll }
label-thermal-data = 온도
drone-thermal-refused = 표시되지 않음: DJI SDK 라이선스에서 허용하지 않음
drone-thermal-refused-detail = DJI 온도 데이터를 읽으려면 DJI Thermal SDK가 필요하지만, 이 SDK의 라이선스는 사용자가 직접 빌드한 프로그램에만 적용됩니다. 이미지와 메타데이터는 표시됩니다.
group-image = 이미지
group-file = 파일
group-rights = 권리 및 설명
group-credentials = 콘텐츠 자격 증명
group-medical = 의료 영상
group-inspection = 부품 및 검사
group-nde-image = 검사 영상(DICONDE)
group-industrial-image = 검사 영상
group-science = 과학 이미지
group-em = 전자 현미경
group-spm = 주사 탐침 현미경
group-slide = 슬라이드
group-microscopy = 현미경
group-diffraction = 회절
group-surface = 표면 형상
group-ebsd = 전자 후방 산란 회절
group-seismic = 탄성파 데이터
group-asdf = ASDF
group-root = ROOT
group-casa = CASA 이미지
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = 신경 섬유 추적
group-annotations = 주석
group-mass-spec = 질량 분석 이미징
group-thermal = 열화상
group-cytometry = 유세포 분석
group-spectroscopy = 분광
group-ugrid = 비정형 메시
group-drawing = 도면
group-volume = 볼륨

## Summary item labels

label-camera = 카메라
label-software = 소프트웨어
label-application = 응용 프로그램
label-shutter = 셔터 속도
label-aperture = 조리개
label-iso = ISO
label-focal-length = 초점 거리
label-exposure-bias = 노출 보정
label-program = 모드
label-metering = 측광
label-white-balance = 화이트 밸런스
label-flash = 플래시
label-lens = 렌즈
label-lens-make = 렌즈 제조업체
label-lens-range = 렌즈 범위
label-focus-mode = 초점 모드
label-stabilisation = 손떨림 보정
label-taken = 찍은 날짜
label-digitised = 디지털화한 날짜
label-edited = 마지막으로 편집한 날짜
label-place = 장소
label-coordinates = 좌표
label-altitude = 고도
label-direction = 촬영 방향
label-accuracy = 정확도
label-gps-time = GPS 시간
label-dimensions = 이미지 크기
label-encoding = 인코딩
label-motion = 모션
motion-kind-motion-photo = 모션 포토
motion-kind-micro-video = 모션 포토(MicroVideo)
motion-kind-samsung = Samsung 모션 포토
motion-kind-live-photo = Live Photo
motion-duration = { $seconds }초
label-colour-profile = 색 프로필
label-orientation = 방향
label-file-name = 이름
label-folder = 폴더
label-file-size = 크기
label-format = 형식
label-modified = 수정한 날짜
label-title = 제목
label-description = 설명
label-creator = 만든 이
label-copyright = 저작권
label-keywords = 키워드
label-rating = 등급
label-colour-label = 레이블
label-credentials = 콘텐츠 자격 증명

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0(주 이미지)
fields-exif = Exif
fields-gps = GPS
fields-interop = 상호 운용성
fields-ifd1 = IFD1(축소판)
fields-icc = ICC 프로필 헤더
fields-xmp = XMP: { $namespace }({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] 기본
    [xmpRights] 권리
    [xmpMM] 미디어 관리
    [xmpDM] 동적 미디어
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] 카메라 액세서리
    [photoshop] Photoshop
    [crs] Camera Raw 설정
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] PLUS 라이선스
    [GPano] 포토스피어
    [GCamera] Google 카메라
    [hdrgm] HDR 게인 맵
    [mwg-rs] 영역
    [pdf] PDF
    [stEvt] 리소스 이벤트
    [stRef] 리소스 참조
   *[other] 기타
}
unknown-tag = 알 수 없는 태그 { $number }({ $context })
blob-bytes = ({ $num }바이트)
maker-note-bytes = ({ $num }바이트, 메이커 노트, 디코딩되지 않음)
more-values = { $shown }, …(값 { $total }개)

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator }초
exposure-time-seconds = { $seconds }초
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm(35mm 환산 { $equiv } mm)
focal-length-equiv-only = 35mm 환산 { $equiv } mm
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] 수동
    [2] 프로그램 자동
    [3] 조리개 우선
    [4] 셔터 우선
    [5] 크리에이티브(피사계 심도)
    [6] 액션(고속 셔터)
    [7] 인물
    [8] 풍경
   *[other] 알 수 없음
}
metering-mode = { $value ->
    [1] 평균
    [2] 중앙부 중점 평균
    [3] 스팟
    [4] 다중 스팟
    [5] 멀티 패턴(평가)
    [6] 부분
   *[other] 기타
}
canon-focus-mode = { $value ->
    [0] 원샷 AF
    [1] AI 서보 AF
    [2] AI 포커스 AF
    [3] 수동 초점
    [4] 단일
    [5] 연속
    [6] 수동 초점
    [16] 팬 포커스
    [256] 원샷 AF(라이브 뷰)
    [257] AI 서보 AF(라이브 뷰)
    [258] AI 포커스 AF(라이브 뷰)
    [512] 동영상 스냅 포커스
    [519] 동영상 서보 AF
   *[other] 기타
}
canon-stabilisation = { $value ->
    [0] 끔
    [1] 켬
    [2] 촬영 시에만
    [3] 패닝
    [4] 다이내믹
    [256] 끔
    [257] 켬
    [258] 촬영 시에만
    [259] 패닝
    [260] 다이내믹
   *[other] 기타
}
panasonic-focus-mode = { $value ->
    [1] 자동
    [2] 수동 초점
    [4] 자동(초점 버튼)
    [5] 자동(연속)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] 기타
}
panasonic-stabilisation = { $value ->
    [2] 켬(광학식)
    [3] 끔
    [4] 켬(모드 2)
    [5] 켬(광학식, 패닝)
    [6] 켬(보디만)
    [7] 켬(보디만, 패닝)
    [9] Dual IS
    [10] Dual IS(패닝)
    [11] Dual IS 2
    [12] Dual IS 2(패닝)
   *[other] 기타
}
label-comment = 메모
fields-tags = { $kind } 태그
group-picture = 이미지 설정
fields-fujifilm = Fujifilm 메이커 노트
label-film-simulation = 필름 시뮬레이션
label-dynamic-range = 다이내믹 레인지
label-highlight-tone = 하이라이트
label-shadow-tone = 섀도
label-colour-setting = 색상
label-sharpness = 선명도
label-noise-reduction = 노이즈 감소
label-clarity = 명료도
label-grain-effect = 그레인 효과
label-colour-chrome = 컬러 크롬
label-colour-chrome-blue = 컬러 크롬 블루
label-shutter-type = 셔터 방식
label-drive-mode = 드라이브 모드
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia(표준)
    [256] 스튜디오 인물
    [272] 스튜디오 인물(채도 증가)
    [288] Astia(부드러움)
    [304] 스튜디오 인물(선명도 증가)
    [512] Velvia(선명함)
    [768] 스튜디오 인물 Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] 기타
}
fuji-monochrome = { $value ->
    [768] 흑백
    [769] 흑백, 빨간색 필터
    [770] 흑백, 노란색 필터
    [771] 흑백, 녹색 필터
    [784] 세피아
    [1280] Acros
    [1281] Acros, 빨간색 필터
    [1282] Acros, 노란색 필터
    [1283] Acros, 녹색 필터
   *[other] 흑백
}
fuji-white-balance = { $value ->
    [0] 자동
    [1] 자동(화이트 우선)
    [2] 자동(분위기 우선)
    [256] 태양광
    [512] 흐림
    [768] 주광색 형광등
    [769] 주백색 형광등
    [770] 백색 형광등
    [771] 온백색 형광등
    [772] 전구색 형광등(거실)
    [1024] 백열등
    [1280] 플래시
    [1536] 수중
    [3840] 사용자 지정 1
    [3841] 사용자 지정 2
    [3842] 사용자 지정 3
    [3843] 사용자 지정 4
    [3844] 사용자 지정 5
    [4080] 색온도
   *[other] 기타
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = 자동(DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] 자동
    [256] 표준(DR100)
    [512] 와이드 1(DR230)
    [513] 와이드 2(DR400)
   *[other] 기타
}
fuji-effect = { $value ->
    [0] 끔
    [32] 약
    [64] 강
   *[other] 기타
}
fuji-grain-size = { $value ->
    [16] 소
    [32] 대
   *[other] 기타
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] 기계식
    [1] 전자식
    [2] 전자식(장노출)
    [3] 전자식 선막
   *[other] 기타
}
fuji-drive-mode = { $value ->
    [0] 단일 촬영
    [1] 저속 연속 촬영
    [2] 고속 연속 촬영
   *[other] 기타
}
fuji-focus-mode = { $value ->
    [0] 수동
    [1] AF-S
    [2] AF-C
    [100] 자동
    [101] 수동
   *[other] 기타
}
fuji-stabilisation = { $kind }({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] 없음
    [1] 광학식
    [2] 센서 시프트
    [3] 렌즈
    [258] 센서 시프트 및 디지털
    [512] 디지털
   *[other] 기타
}
fuji-stabilisation-mode = { $value ->
    [0] 끔
    [1] 켬, 연속
    [2] 켬, 촬영 시
   *[other] 기타
}
light-source = { $value ->
    [1] 태양광
    [2] 형광등
    [3] 텅스텐
    [4] 플래시
    [9] 맑음
    [10] 흐림
    [11] 그늘
    [12] 주광색 형광등
    [13] 주백색 형광등
    [14] 냉백색 형광등
    [15] 백색 형광등
    [16] 온백색 형광등
    [17] 표준광 A
    [18] 표준광 B
    [19] 표준광 C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] 스튜디오 텅스텐
   *[other] 기타
}
white-balance-auto = 자동
white-balance-manual = 수동
white-balance-manual-with-light = 수동({ $light })
flash-none = 플래시 기능 없음
flash-fired = 플래시 발광
flash-not-fired = 플래시 발광 안 함
flash-forced-on = 강제 발광
flash-forced-off = 발광 금지
flash-auto = 자동 모드
flash-return-not-detected = 반사광 감지되지 않음
flash-return-detected = 반사광 감지됨
flash-red-eye = 적목 감소

## Lens

lens-focal-single = { $mm } mm
lens-focal-range = { $min }–{ $max } mm
lens-aperture-single = f/{ $f }
lens-aperture-range = f/{ $min }–{ $max }
lens-range = { $focal } { $aperture }

## Date and time

date-with-weekday = { $date } { $weekday }
date-time = { $date } { $time }
date-time-zone = { $datetime }({ $zone })
zone-utc = UTC
zone-offset = UTC{ $offset }
gps-date-time = { $date } { $time } UTC
detail-zone-from-gps = GPS 시계로 계산한 표준 시간대

## Location

coordinates = { $latRef ->
    [south] 남위
   *[north] 북위
} { $lat }°, { $lonRef ->
    [west] 서경
   *[east] 동경
} { $lon }°
altitude = { $ref ->
    [above] 해발 { $m } m
    [below] 해수면 아래 { $m } m
   *[sea] 해수면
}
compass-point = { $point ->
    [n] 북
    [nne] 북북동
    [ne] 북동
    [ene] 동북동
    [e] 동
    [ese] 동남동
    [se] 남동
    [sse] 남남동
    [s] 남
    [ssw] 남남서
    [sw] 남서
    [wsw] 서남서
    [w] 서
    [wnw] 서북서
    [nw] 북서
   *[nnw] 북북서
}
facing = { $point }쪽({ $degrees }°)
detail-true-north = 진북 기준
detail-magnetic-north = 자북 기준
accuracy = ±{ $m } m
distance-km = { $km } km
place = { $city }, { $country }
place-city-only = { $city }
place-near = { $place } 부근
place-detail = { $areas } · { $city }에서 { $distance }
place-detail-distance = { $city }에서 { $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height }({ $mp } MP)
encoding-bit-depth = { $bits }비트
encoding-progressive = { $format }, 프로그레시브
encoding-baseline = { $format }, 베이스라인
encoding-hierarchical = { $format }, 계층적
encoding-alpha = { $format }, { $alpha ->
    [premultiplied] 미리 곱한 알파
    [transparency] 투명도
   *[alpha] 알파
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] 회색조
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] 인덱스 색
    [Multichannel] 다중 채널
    [Duotone] 듀오톤
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] 휘도/색차(YC)
    [Bayer] Bayer RAW
    [X-Trans] X-Trans RAW
    [CFA] 컬러 필터 배열 RAW
    [LinearRaw] 선형 RAW
    [RGBE] RGBE (공유 지수)
    [XYZE] XYZE (공유 지수)
    [R] 단일 채널(R)
    [RG] 2채널(RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB(EXIF 태그 기준, 포함된 프로필 없음)
orientation = { $value ->
    [1] 정방향(회전 필요 없음)
    [2] 좌우 반전(적용됨)
    [3] 180° 회전(적용됨)
    [4] 상하 반전(적용됨)
    [5] 좌우 반전 및 시계 반대 방향으로 90° 회전(적용됨)
    [6] 시계 방향으로 90° 회전(적용됨)
    [7] 좌우 반전 및 시계 방향으로 90° 회전(적용됨)
    [8] 시계 반대 방향으로 90° 회전(적용됨)
   *[other] 알 수 없음({ $value })
}
orientation-short = { $value ->
    [1] 정방향
    [2] 좌우 반전
    [3] 180° 회전
    [4] 상하 반전
    [5] 좌우 반전 및 시계 반대 방향으로 90° 회전
    [6] 시계 방향으로 90° 회전
    [7] 좌우 반전 및 시계 방향으로 90° 회전
    [8] 시계 반대 방향으로 90° 회전
   *[other] 값 { $value }
}

## File

file-size-bytes = { $num }바이트
file-size-unit = { $num } { $unit ->
    [kb] KB
    [mb] MB
    [gb] GB
    [tb] TB
   *[pb] PB
}

## Rights

rating-rejected = 거부됨
rating-stars = { $stars }({ $n }/5)

## Content credentials

c2pa-present = 있음(확인되지 않음)
c2pa-detail = 이 파일에는 C2PA 매니페스트가 있지만 서명은 확인되지 않았습니다.

## ICC header values

icc-class = { $class ->
    [scnr] 입력 장치
    [mntr] 디스플레이 장치
    [prtr] 출력 장치
    [link] 장치 링크
    [spac] 색 공간
    [abst] 추상
    [nmcl] 명명된 색
   *[other] 알 수 없음
}
icc-intent = { $intent ->
    [0] 가시 범위
    [1] 상대 색도계
    [2] 채도
    [3] 절대 색도계
   *[other] 알 수 없음
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] 명시되지 않음
   *[other] 알 수 없음
}
icc-coded = { $name }({ $code })

## Medical images (DICOM)

label-modality = 모달리티
label-body-part = 신체 부위
label-study = 검사
label-series = 시리즈
label-slice-thickness = 단면 두께
label-pixel-spacing = 픽셀 간격
label-imager-pixel-spacing = 검출기 픽셀 간격
label-frames = 프레임 수
label-transfer-syntax = 전송 구문
label-document = 문서
label-document-type = 문서 유형
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name }(손실 압축)
detail-pixel-spacing = 환자 내 픽셀 중심 간의 거리(행 × 열).
detail-pixel-spacing-object = 물체 내 픽셀 중심 간의 거리(행 × 열).
detail-imager-pixel-spacing = 검출기에서 측정한 값으로, 확대율이 보정되지 않았습니다. 환자 내의 실제 거리는 대개 더 짧습니다.

## Industrial inspection (DICONDE)

label-nde-component-shape = 부품 형상
label-nde-component-manufacturer = 부품 제조업체
label-nde-material = 재질
label-nde-thickness = 재료 두께
label-nde-pipe-diameter = 배관 지름
label-nde-source = 선원
label-nde-environment = 환경
label-nde-iqi = 투과도계
label-nde-indications = 지시
label-nde-standard = 표준

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = 복셀 크기
label-data-type = 데이터 형식
label-time-points = 시점 수
label-orientation-source = 방향 정보 출처
label-intent = 값의 의미
label-compression = 압축
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = Analyze 헤더(신뢰할 수 없음)
volume-orient-space = NRRD 공간 방향
volume-orient-transform = MetaImage 변환
volume-orient-spacings = 복셀 간격만
volume-orient-none = 명시되지 않음
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = FreeSurfer 기본값(신뢰할 수 없음)
volume-orient-minc = MINC 차원 코사인
volume-orient-object = 물체 좌표(환자 방향 없음)
volume-orient-parrec = Philips 각도 및 중심 오프셋
volume-orient-ecat = ECAT 복셀 크기 및 오프셋(신뢰할 수 없음)
volume-content-projections = 투영 영상(원시 스캔)
volume-content-reconstruction = 재구성된 볼륨
volume-coords-rectilinear = 직선 격자(불균일한 간격을 균일하게 표시)
label-volume-tr = 반복 시간
label-volume-te = 에코 시간
label-volume-ti = 반전 시간
label-volume-flip = 숙임각
label-volume-fov = 시야
label-volume-field = 자기장 세기
label-volume-pedir = 위상 부호화
label-volume-cmdline = 명령줄
label-volume-xform = Talairach 변환
label-volume-content = 내용
label-volume-projections = 투영 수
label-volume-angles = 회전 범위
label-volume-angle-step = 회전 간격
label-volume-kv = 관전압
label-volume-current = 관전류
label-volume-power = 선원 출력
label-volume-exposure = 노출
label-volume-sod = 선원-물체 거리
label-volume-odd = 물체-검출기 거리
label-volume-sdd = 선원-검출기 거리
label-volume-magnification = 광학 배율
label-volume-binning = 비닝
label-volume-objective = 대물렌즈
label-volume-filter = 선원 필터
label-volume-camera = 검출기
label-volume-instrument = 기기
label-volume-software = 소프트웨어
label-volume-date = 획득 날짜
label-volume-ring = 링 아티팩트 보정
label-volume-smoothing = 평활화
label-volume-coords = 격자
label-volume-eye = 눈
label-volume-technique = 기법
label-volume-version = 형식 버전
label-volume-isotope = 동위 원소
label-volume-tracer = 추적자
label-volume-units = 단위
volume-eye-right = 오른쪽(OD)
volume-eye-left = 왼쪽(OS)
detail-volume-unreliable = 파일에 축이 환자의 어느 방향을 향하는지 명시되어 있지 않습니다. 왼쪽과 오른쪽이 바뀌었을 수 있으므로 방향 레이블을 표시하지 않습니다.
detail-volume-object = 축이 환자가 아닌 스캐너를 기준으로 하므로 방향 레이블을 표시하지 않습니다.

## Scientific images (FITS, XISF)

label-object = 천체
label-telescope = 망원경
label-instrument = 기기
label-filter = 필터
label-observed = 관측 날짜
label-exposure-time = 노출 시간
label-sample = 샘플
label-unit = 단위
label-hdu = 확장
label-centre = 중심
label-centre-deg = 중심(도)
label-frame = 좌표계
science-frame-galactic = 은하
science-frame-ecliptic = 황도
label-projection = 투영법
label-pixel-scale = 픽셀 스케일
science-seconds = { $seconds }초
science-arcsec-px = 픽셀당 { $arcsec }″
label-distortion = 왜곡
label-wcs = 세계 좌표
science-wcs-unsupported = 지원되지 않음: { $reason }
science-wcs-approximate = 근사값(지향 정보만 사용, 왜곡 제외)
label-observer = 관측자
label-bayer = Bayer 패턴
label-capture-start = 촬영 시작(UTC)
label-capture-end = 촬영 종료(UTC)
label-frame-rate = 프레임 속도
science-fps = { $fps } fps
science-frames-cut = { $declared }개 중 { $frames }개
label-dataset = 데이터 세트
label-pixel-size = 픽셀 크기
science-pixel-size = 픽셀당 { $size } { $unit }
label-microscope = 현미경
label-voltage = 가속 전압
label-magnification = 배율
label-imaging-mode = 모드
label-detector = 검출기
label-acquired = 획득 날짜
label-field-of-view = 시야
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = 제조업체
label-scanner = 스캐너
label-objective = 대물렌즈
label-pyramid-levels = 레벨
label-emissivity = 방사율
label-object-distance = 물체 거리
label-reflected-temperature = 반사 온도
label-atmospheric-temperature = 대기 온도
label-humidity = 상대 습도
label-raw-range = 원시값 범위
label-temperature-range = 온도 범위
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } ~ { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = 파장
xtal-angstrom = { $value } Å
label-photon-energy = 광자 에너지
xtal-kev = { $value } keV
label-detector-distance = 검출기 거리
xtal-mm = { $value } mm
label-beam-centre = 빔 중심
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = 검출기 2θ
xtal-degrees = { $value }°
label-phi = 파이(φ)
label-omega = 오메가(ω)
label-chi = 카이(χ)
label-kappa = 카파(κ)
label-oscillation = 진동각
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $start }° + { $width }°({ $axis } 축 기준)
label-overload = 포화값
label-resolution = 분해능
xtal-resolution = 가장자리 { $edge } Å, 모서리 { $corner } Å
label-geometry = 기하 조건
xtal-curved = 곡면 이미지 플레이트: q, d 및 분해능 링 없음
xtal-incomplete = 불완전한 헤더: q, d 및 분해능 링 없음
fields-science-header = { $format } 헤더
fields-asdf-tree = ASDF 트리
label-asdf-model = 데이터 모델
label-asdf-version = 파일 버전
label-asdf-standard = ASDF 표준
label-asdf-library = 작성 프로그램
fields-root-keys = ROOT 키
label-root-version = ROOT 버전
label-root-compression = 압축
label-root-keys = 키 수
label-root-class = 클래스
label-root-name = 이름
label-root-title = 제목
label-root-entries = 항목 수
label-root-sum-weights = 가중치 합
label-root-points = 점 수
label-root-axis = { $axis }축
root-axis-fixed = { $quantity }: 구간 { $bins }개, { $min } ~ { $max }
root-axis-variable = { $quantity }: 가변 구간 { $bins }개, { $min } ~ { $max }
label-root-mean-rms = { $axis } 평균 및 RMS
root-mean-rms = { $mean } ± { $rms }
label-root-trees = 트리
root-tree = { $name }(항목 { $entries }개)
label-casa-type = 이미지 유형
casa-type-image = 복원 이미지
casa-type-residual = 잔차
casa-type-model = 모델
casa-type-pb = 주 빔
casa-type-mask = 클린 마스크
casa-type-psf = 점 확산 함수
casa-type-sumwt = 가중치 합
casa-type-weight = 가중치
label-casa-beam = 복원 빔
casa-beam = { $major }″ × { $minor }″, 위치각 { $pa }°
label-casa-plane-beams = 평면별 빔
casa-plane-beams = 빔 { $count }개, 장축 { $min }″ ~ { $max }″
label-casa-rest-frequency = 정지 주파수
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = 분광 기준계
label-casa-velocity = 속도 정의
casa-velocity-radio = 전파
casa-velocity-optical = 광학
casa-velocity-relativistic = 상대론적
label-casa-mask = 기본 마스크
label-casa-storage = 저장 방식
casa-storage-big = { $manager }, 빅 엔디언
casa-storage-little = { $manager }, 리틀 엔디언
label-ugrid-name = 메시
label-ugrid-convention = 규약
label-ugrid-nodes = 노드
label-ugrid-faces = 면
label-ugrid-edges = 변
label-ugrid-shapes = 면 형태
label-ugrid-coordinates = 좌표
label-ugrid-values = 값의 위치
label-ugrid-split = 그리기용 분할
ugrid-triangles = 삼각형 { $count }개
ugrid-quads = 사각형 { $count }개
ugrid-polygons = 다각형 { $count }개(최대 노드 { $max }개)
ugrid-lonlat = 경도 및 위도
ugrid-projected = 투영된 x 및 y
ugrid-projected-unit = 투영된 x 및 y({ $unit })
ugrid-on-faces = 면(단일 색으로 표시)
ugrid-on-nodes = 노드(면에서 보간)
ugrid-grid-only = 없음: 이미지에 면별 노드 수가 표시됨
ugrid-split = 180° 경선 또는 극에 있는 면 { $count }개
label-annotation-file = 파일
annotation-source = { $file }({ $format })
label-annotation-shapes = 도형
label-annotation-groups = 그룹
label-annotation-skipped = 제외됨
annotation-polygon = 다각형
annotation-polyline = 선
annotation-rectangle = 사각형
annotation-ellipse = 타원
annotation-point = 점
annotation-points = 점 집합
annotation-ruler = 눈금자
annotation-arrow = 화살표
annotation-more = 그 외 { $count }개
fields-annotations-header = { $file }의 주석
label-drawing-version = 버전
label-drawing-units = 단위
label-drawing-extents = 범위
label-drawing-sheet = 시트
label-drawing-layouts = 레이아웃
label-drawing-layers = 레이어
label-drawing-entities = 개체
label-drawing-codepage = 코드 페이지
label-drawing-missing-fonts = 대체된 글꼴
drawing-missing-font = { $file }(스타일: { $styles }), 대체 글꼴: { $substitute }
drawing-missing-bigfont = { $file }(스타일: { $styles }), 대체 글꼴로 표시
label-survey-crs = 좌표계
survey-crs-none = 명시되지 않음
label-survey-project = 프로젝트 이름
label-survey-application = 작성 프로그램
label-survey-surface = 지표면
survey-surface = { $name }: 점 { $points }개, 삼각형 { $triangles }개, 평면 면적 { $area } { $unit }², 표면적 { $area3d } { $unit }², 최저점 위 체적 { $volume } { $unit }³, 표고 { $zmin } ~ { $zmax } { $unit }, 등고선 간격 { $interval } { $unit }
label-survey-alignment = 선형
survey-alignment = { $name }: { $length } { $unit }, 측점 { $start } ~ { $end }
label-drawing-shx-fonts = SHX 글꼴
label-drawing-warnings = 문제
label-plot-paper = 용지
plot-page-of = { $page }/{ $pages }
label-plot-page = 페이지
label-plot-pens = 사용된 펜
label-plot-job = 프린터 작업
label-plot-items = 그려진 항목
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = 모형
drawing-layers-off = { $num }(꺼짐 또는 동결 { $off }개)
drawing-units = { $code ->
    [1] 인치
    [2] 피트
    [3] 마일
    [4] 밀리미터
    [5] 센티미터
    [6] 미터
    [7] 킬로미터
    [8] 마이크로인치
    [9] 밀(mil)
    [10] 야드
    [11] 옹스트롬
    [12] 나노미터
    [13] 마이크로미터
    [14] 데시미터
    [15] 데카미터
    [16] 헥토미터
    [17] 기가미터
    [18] 천문단위
    [19] 광년
    [20] 파섹
    [21] 미국 측량 피트
   *[other] 단위 없음
}
fields-drawing-entities = { $format } 개체

## IC layouts (GDSII)

label-layout-library = 라이브러리
label-layout-units = 단위
layout-units = 데이터베이스 단위 { $db }, 사용자 단위 { $user }
label-layout-cell = 셀
label-layout-cells = 셀 수
label-layout-top-cells = 최상위 셀
layout-top-cells-more = { $names } 외 { $more }개
label-layout-layers = 레이어
label-layout-shapes = 도형
label-layout-texts = 레이블
label-layout-references = 참조
layout-references = { $refs }(배치 { $placements }개)
label-layout-flat-shapes = 평탄화한 도형
label-layout-bounds = 범위
layout-bounds = { $x0 }, { $y0 } ~ { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = 기판
group-schematic = 회로도
label-pcb-view = 보기
label-pcb-project = 프로젝트
label-pcb-revision = 리비전
label-pcb-date = 날짜
label-pcb-generator = 작성 프로그램
label-pcb-size = 기판 크기
label-pcb-thickness = 두께
label-pcb-copper-layers = 동박층
label-pcb-sheets = 시트
label-pcb-layers = 레이어
pcb-layer-role = { $name }({ $role })
label-pcb-components = 풋프린트
label-pcb-symbols = 심볼
label-pcb-nets = 네트
label-pcb-tracks = 배선
label-pcb-wires = 와이어
label-pcb-vias = 비아
label-pcb-holes = 홀
pcb-holes = { $holes }개, 크기 { $sizes }종
label-pcb-apertures = 애퍼처
pcb-role-inner-copper = 내층 동박 { $n }
pcb-role-top-copper = 앞면 동박
pcb-role-bottom-copper = 뒷면 동박
pcb-role-top-solder-mask = 앞면 솔더 마스크
pcb-role-bottom-solder-mask = 뒷면 솔더 마스크
pcb-role-top-silkscreen = 앞면 실크스크린
pcb-role-bottom-silkscreen = 뒷면 실크스크린
pcb-role-top-paste = 앞면 페이스트
pcb-role-bottom-paste = 뒷면 페이스트
pcb-role-top-solder-paste = 앞면 솔더 페이스트
pcb-role-bottom-solder-paste = 뒷면 솔더 페이스트
pcb-role-top-adhesive = 앞면 접착제
pcb-role-bottom-adhesive = 뒷면 접착제
pcb-role-top-courtyard = 앞면 코트야드
pcb-role-bottom-courtyard = 뒷면 코트야드
pcb-role-top-fabrication = 앞면 제조
pcb-role-bottom-fabrication = 뒷면 제조
pcb-role-board-outline = 기판 외곽선
pcb-role-plated-drill = 도금 드릴
pcb-role-non-plated-drill = 비도금 드릴
pcb-role-drill = 드릴
pcb-role-drill-holes = 드릴 홀
pcb-role-mechanical = 기구
pcb-role-margin = 여백
pcb-role-drawings = 도면
pcb-role-comments = 주석
pcb-role-engineering-change-1 = 설계 변경 1
pcb-role-engineering-change-2 = 설계 변경 2
pcb-role-vias = 비아
pcb-role-other = 기타
pcb-role-unknown = 알 수 없음
label-pcb-macros = 애퍼처 매크로

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = 스펙트럼
label-spectrum-format = 형식
label-spectrum-technique = 기법
label-spectrum-title = 제목
label-spectrum-page = 페이지
spectrum-page-of = { $page }/{ $pages }: { $name }
spectrum-axis = { $title }({ $unit })
label-spectrum-x = X축
label-spectrum-y = Y축
label-spectrum-nucleus = 핵종
label-spectrum-frequency = 분광계 주파수
label-spectrum-solvent = 용매
label-spectrum-pulse-program = 펄스 프로그램
label-spectrum-spectra = 스펙트럼 수
label-spectrum-points = 데이터 점 수
label-spectrum-instrument = 기기
label-spectrum-origin = 측정 기관
label-spectrum-date = 측정 날짜
label-spectrum-processing = 처리
spectrum-technique-ir = 적외선
spectrum-technique-raman = 라만
spectrum-technique-uv-vis = 자외선-가시광선
spectrum-technique-fluorescence = 형광
spectrum-technique-nmr = NMR
spectrum-technique-ms = 질량 스펙트럼
spectrum-technique-chromatogram = 크로마토그램
spectrum-technique-other = 스펙트럼

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = 3D 모델
label-triangles = 삼각형
label-vertices = 정점
label-materials = 재질
label-textures = 텍스처
label-up-axis = 위쪽 축
mesh-textures-missing = { $count }({ $missing }개 누락)

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = 구조
label-structure-id = 항목 ID
label-structure-classification = 분류
label-structure-method = 방법
label-structure-resolution = 분해능
structure-resolution = { $value } Å
label-structure-deposited = 등록 날짜
label-structure-formula = 화학식
label-structure-chains = 사슬
label-structure-residues = 잔기
label-structure-atoms = 원자
structure-atoms-cell = { $count }(비대칭 단위 { $asymmetric })
label-structure-bonds = 결합
label-structure-models = 모델
label-structure-records = 레코드
structure-first-of = { $count }(첫 번째 항목 표시)
label-structure-ligands = 리간드
structure-ligands-more = { $list } 외 { $more }개
label-structure-cell = 단위 격자
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = 공간군
label-structure-secondary = 이차 구조
structure-ss-file = 파일에서 읽음
structure-ss-computed = 주사슬에서 계산

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = 라이브러리
label-hdf4-datasets = 데이터 세트
label-hdf4-images = 래스터 이미지
label-hdf4-vgroups = 그룹
label-hdf4-vdatas = 테이블
group-hdf-eos = HDF-EOS
label-eos-version = 버전
label-eos-structures = 구조
eos-grids = 그리드 { $count }개({ $names })
eos-swaths = 스와스 { $count }개({ $names })
eos-points = 점 구조 { $count }개
label-eos-structure = 구조
label-eos-projection = 투영법
label-eos-grid-size = 그리드 크기
eos-grid-size = { $width } × { $height }
label-eos-corners = 모서리 좌표
label-eos-product = 산출물
label-eos-time = 시간
eos-time = { $begin } ~ { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = 행성 이미지
label-planetary-target = 대상
label-planetary-mission = 임무
label-planetary-spacecraft = 우주선
label-planetary-start = 시작 시간
label-planetary-stop = 종료 시간
label-planetary-product = 산출물 ID
label-planetary-projection = 지도 투영법
label-planetary-resolution = 해상도
planetary-metres-per-pixel = 픽셀당 { $metres } m
planetary-pixels-per-degree = 1도당 { $pixels }픽셀
label-planetary-centre = 투영 중심
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = 포함 범위
planetary-coverage = 위도 { $south }° ~ { $north }°, 경도 { $west }° ~ { $east }°
label-planetary-radius = 천체 반지름
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = 서버
omero-server-user = { $server }(사용자: { $user })
omero-server-public = { $server }(공개)
label-omero-image = 이미지
omero-image = { $name }(ID { $id })
label-omero-project = 프로젝트
label-omero-screen = 스크린
label-omero-owner = 소유자
omero-owner-group = { $owner }({ $group })
label-omero-acquired = 획득 날짜
label-omero-dimensions = 크기
omero-size = { $width } × { $height }
omero-z = Z 평면 { $count }개
omero-c = 채널 { $count }개
omero-t = 시점 { $count }개
label-omero-physical = 픽셀 크기
label-omero-channels = 채널
omero-channel-hidden = { $channel }(숨김)
label-omero-fetched = 가져온 방식
omero-fetched-tiles = { $width } × { $height } { $encoding } 타일, 레벨 { $levels }개
omero-fetched-whole = 전체 평면({ $encoding })

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = 반사율 변환 이미징
label-rti-basis = 기저
label-rti-order = 차수
label-rti-terms = 계수
label-rti-colour = 색 배치
label-rti-planes = 평면
label-rti-scale = 스케일
label-rti-bias = 바이어스

## Point clouds

group-points = 점 구름
label-points = 점
points-subsampled = { $total }개 중 { $loaded }개
label-point-format = 점 형식
label-crs = 좌표계
label-attributes = 속성
points-channel-rgb = RGB
points-channel-intensity = 강도
points-channel-classification = 분류
points-channel-returns = 리턴
label-classes = 클래스
label-scans = 스캔
point-class-0 = 분류된 적 없음
point-class-1 = 미분류
point-class-2 = 지면
point-class-3 = 낮은 식생
point-class-4 = 중간 식생
point-class-5 = 높은 식생
point-class-6 = 건물
point-class-7 = 낮은 점(노이즈)
point-class-8 = 모델 키 포인트
point-class-9 = 수면
point-class-10 = 철도
point-class-11 = 도로면
point-class-12 = 중첩
point-class-13 = 가공 지선
point-class-14 = 전선
point-class-15 = 송전탑
point-class-16 = 전선 연결부
point-class-17 = 교량 상판
point-class-18 = 높은 점(노이즈)
point-class-19 = 상부 구조물
point-class-20 = 무시된 지면
point-class-21 = 눈
point-class-22 = 시간적 제외
point-class-other = 클래스 { $class }

## Gaussian splats

group-splats = 가우시안 스플랫
label-splats = 스플랫
splats-shown-of = { $total }개 중 { $shown }개
label-splat-harmonics = 시점에 따른 색
splats-harmonics-none = 없음
splats-format-antialiased = { $format }, 앤티앨리어싱을 적용하여 학습됨

## Warnings

warn-not-diagnostic = 진단용으로 사용할 수 없습니다. Specular는 의료 기기가 아닌 범용 이미지 뷰어이며, 표시 결과가 진단용으로 보정되지 않았습니다.
warn-gps = 이 파일에는 촬영 위치가 기록되어 있습니다. 위치를 공개하지 않으려면 공유하기 전에 제거하세요.
warn-null-island = GPS 위치가 정확히 0°, 0°입니다. 카메라가 위성 신호를 수신하지 못했을 가능성이 높으므로 위치가 잘못되었을 수 있습니다.
warn-date-future = 촬영 날짜가 현재보다 미래로 기록되어 있습니다. 카메라 시계가 잘못 설정되었을 수 있습니다.
warn-icc-damaged = 포함된 색 프로필이 손상되어 읽을 수 없습니다.
warn-metadata-failed = Specular의 오류로 인해 메타데이터를 읽을 수 없습니다. 이미지 자체에는 문제가 없습니다.
warn-orientation-conflict = EXIF와 XMP의 방향 정보가 일치하지 않습니다(EXIF: { $exif }, XMP: { $xmp }). EXIF 값을 사용합니다.
warn-exif-damaged = 일부 EXIF 데이터를 읽을 수 없습니다({ $error }). 나머지 데이터는 표시됩니다.
warn-xmp-damaged = XMP 메타데이터의 형식이 잘못되어({ $error }) 일부만 읽을 수 있습니다.

## About box

geonames-attribution = 지명: GeoNames(www.geonames.org), Creative Commons Attribution 4.0 라이선스(CC BY 4.0, https://creativecommons.org/licenses/by/4.0/). 오프라인 조회: Grant Miner의 reverse_geocoder 크레이트(MIT 또는 Apache-2.0). 데이터는 도시 목록으로 변환되었으며, 어떠한 보증도 없이 있는 그대로 제공됩니다.

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] 전체 해상도 이미지
    [1] 축소 해상도 이미지
    [2] 여러 페이지 이미지의 한 페이지
    [4] 투명도 마스크
   *[other] 기타
}
predictor = { $value ->
    [1] 없음
    [2] 수평 차분
    [3] 부동 소수점 차분
   *[other] 기타
}
extra-samples = { $value ->
    [0] 지정되지 않음
    [1] 미리 곱한 알파
    [2] 스트레이트 알파
   *[other] 기타
}
sample-format = { $value ->
    [1] 부호 없는 정수
    [2] 부호 있는 정수
    [3] 부동 소수점
    [4] 정의되지 않음
   *[other] 기타
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = 지리 공간
label-geo-crs = 좌표계
label-geo-datum = 데이텀
label-geo-projection = 투영법
label-geo-unit = 단위
label-geo-bounds = 범위
label-geo-lonlat-bounds = 경도 및 위도
label-geo-pixel-size = 픽셀 크기
label-geo-overviews = 오버뷰
label-geo-nodata = NoData 값
label-geo-raster-type = 래스터 유형
label-geo-vertical = 수직 기준면
label-geo-citation = 인용 정보
label-geo-features = 피처
label-geo-vertices = 정점
label-geo-layer = 레이어
label-geo-layers = 레이어
label-geo-tiles = 타일
label-geo-encoding = 텍스트 인코딩
label-geo-warnings = 문제
label-geo-sidecars = 부속 파일
geo-projection-unsupported = { $method }(좌표 지원되지 않음)
label-geo-to-wgs84 = WGS 84 변환
geo-to-wgs84-same = 필요 없음
geo-to-wgs84-helmert = 데이텀 변환(Helmert)
geo-to-wgs84-by-area = 데이텀 변환(Helmert, 지역별 선택)
geo-to-wgs84-unknown = 알 수 없음: 좌표가 파일 자체의 데이텀을 따름
geo-crs-epsg = { $name }(EPSG:{ $code })
geo-crs-unknown = 명시되지 않음
geo-bounds = { $x0 }, { $y0 } ~ { $x1 }, { $y1 }
geo-lonlat-bounds = 경도 { $west }° ~ { $east }°, 위도 { $south }° ~ { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = 오버뷰 { $n }개: { $sizes }
geo-pixel-is-point = 픽셀이 점을 나타냄
geo-layer = 피처 { $features }개, 필드 { $fields }개
geo-tiles = { $table }, 확대/축소 수준 { $zoom }, 타일 { $tiles }개
fields-geo-geokeys = GeoTIFF 키
fields-geo-gdal = GDAL 메타데이터
fields-geo-wkt = 좌표계(WKT)
fields-geo-projjson = 좌표계(PROJJSON)
fields-geo-tileset = 타일 세트
label-geo-attribution = 저작자 표시
fields-geo-header = 헤더
label-gifti-version = GIFTI 버전
label-gifti-role = 내용
gifti-role-surface = 표면
gifti-role-labels = 정점별 레이블
gifti-role-data = 정점별 값
label-gifti-arrays = 데이터 배열
label-gifti-encoding = 인코딩
label-gifti-vertices = 정점
label-gifti-triangles = 삼각형
label-gifti-structure = 구조
label-gifti-geometry = 기하 유형
label-gifti-transform = 좌표
gifti-transform = { $from }({ $to } 좌표로 변환할 필요 없음)
gifti-transform-applied = { $from } → { $to }(적용됨)
label-gifti-surface = 표시 대상 표면
label-gifti-array = 배열
label-gifti-intent = 값의 의미
label-gifti-data-type = 데이터 형식
label-gifti-labels = 레이블 표
label-cifti-version = CIFTI 버전
label-cifti-intent = 값의 의미
label-cifti-matrix = 행렬
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = 맵
cifti-maps-scalars = 스칼라 맵 { $count }개
cifti-maps-labels = 레이블 맵 { $count }개
cifti-maps-series = 시점 { $count }개
cifti-maps-parcels = 구획 { $count }개
cifti-maps-other = { $count }
label-cifti-dense = 연결성
cifti-dense = 시드 { $seeds }개, 시드당 { $size } 읽음
label-cifti-series = 시계열
cifti-series = 시작 { $start }, 간격 { $step }({ $unit })
label-cifti-models = 뇌 모델
label-cifti-parcels = 구획
label-cifti-structures = 구조
label-cifti-voxels = 피질하 복셀
label-cifti-surface = 표면
cifti-surface-found = { $structure }: 정점 { $vertices }개, { $file }
cifti-surface-missing = { $structure }: 정점이 { $vertices }개인 표면 필요(같은 폴더에 없음)
label-cifti-shown = 표시 방식
cifti-shown-surfaces = 색을 입힌 표면
cifti-shown-voxels = 피질하 복셀의 볼륨
cifti-shown-connectivity = 선택한 시드의 연결성
label-cifti-left-out = 제외된 맵
label-tract-format = 형식
label-tract-streamlines = 신경 섬유
tract-streamlines-shown = { $count }({ $shown }개 표시)
label-tract-points = 점
label-tract-mean-length = 평균 길이
tract-mm = { $value } mm
label-tract-scalars = 점별 스칼라
label-tract-properties = 신경 섬유별 속성
label-tract-grid = 격자
label-tract-voxel-size = 복셀 크기
label-tract-voxel-order = 복셀 순서
label-tract-space = 좌표
tract-space-vox-to-ras = 복셀-RAS 변환 행렬 사용
tract-space-voxel-order = 복셀 순서 사용(복셀-RAS 변환 행렬 없음)
tract-space-scanner = 스캐너 공간
label-tract-step = 추적 간격

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = 파일 헤더
label-header-created = 만든 날짜
label-header-creator = 만든 이
label-header-copyright = 저작권
label-header-project = 프로젝트
label-header-comment = 메모
label-header-device = 장치
label-header-timecode = 타임코드
label-header-edge-code = 에지 코드
label-header-frame-rate = 프레임 속도
label-header-frame = 프레임
label-header-film = 필름
label-header-transfer = 전달 함수
label-header-colorimetric = 색도 특성
label-header-window = 창
label-header-resolution = 해상도
label-header-compression = 압축
label-header-profile = 프로필
label-header-level = 레벨
label-header-decomposition = 웨이블릿 레벨
label-header-colour-transform = 색 변환
label-header-artboards = 대지
label-header-not-drawn = 표시되지 않음
label-header-approximated = 근사하여 표시됨
label-header-encoding = 문자 집합
label-header-lines = 줄 수
label-header-line-ends = 줄 끝
label-header-words = 단어 수
label-header-pages = 페이지 수
label-header-pictures = 이미지
label-header-pictures-not-shown = 표시되지 않는 이미지
label-header-tables = 표
label-header-rows = 행 수
label-header-columns = 열 수
label-header-delimiter = 구분 기호
label-header-column-names = 열 이름
label-header-cues = 자막 수
label-header-cue-span = 자막 시간 범위

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = 글꼴
label-font-family = 패밀리
label-font-style = 스타일
label-font-face = 서체
font-face-of = { $index }/{ $count }
label-font-version = 버전
label-font-designer = 디자이너
label-font-manufacturer = 제조업체
label-font-glyphs = 글리프
label-font-outlines = 윤곽선
font-outlines-truetype = TrueType(2차 곡선)
font-outlines-cff = PostScript(CFF, 3차 곡선)
font-outlines-cff2 = PostScript(CFF2, 3차 곡선)
font-outlines-bitmap = 비트맵만
font-outlines-none = 없음
label-font-embedding = 포함 권한
font-embedding-installable = 문서에 포함하고 설치할 수 있습니다.
font-embedding-restricted = 문서에 포함할 수 없습니다.
font-embedding-preview-print = 보기 및 인쇄용으로만 포함할 수 있습니다.
font-embedding-editable = 편집 가능한 문서에 포함할 수 있습니다.
font-embedding-no-subsetting = 일부 글리프가 아닌 전체 글꼴만 포함할 수 있습니다.
font-embedding-bitmap-only = 비트맵으로만 포함할 수 있습니다.
label-font-axes = 변형 축
font-axis = { $name } { $min }–{ $max }({ $default })
label-font-instances = 명명된 스타일
label-font-colour = 컬러 글리프
font-colour-colr0 = COLR 레이어
font-colour-colr1 = COLR v1 그라데이션
font-colour-sbix = 비트맵(sbix)
font-colour-cbdt = 비트맵(CBDT)
font-colour-svg = SVG
label-font-weight = 두께
label-font-units-per-em = em당 단위 수
label-font-tables = 테이블
label-font-licence = 라이선스
label-font-licence-url = 라이선스 URL
label-font-copyright = 저작권
label-font-trademark = 상표

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = 문서
label-document-kind = 종류
document-kind-word = Word 문서
document-kind-excel = Excel 통합 문서
document-kind-powerpoint = PowerPoint 프레젠테이션
document-kind-pages = Pages 문서
document-kind-numbers = Numbers 스프레드시트
document-kind-keynote = Keynote 프레젠테이션
document-kind-odf-text = OpenDocument 텍스트
document-kind-odf-spreadsheet = OpenDocument 스프레드시트
document-kind-odf-presentation = OpenDocument 프레젠테이션
document-kind-odf-graphics = OpenDocument 그림
document-kind-odf-other = OpenDocument 파일
document-kind-playlist = 재생 목록
label-playlist-items = 항목 수
document-template = 서식 파일
document-macros = 매크로 포함
document-legacy = Office 97–2003 형식
label-document-preview = 미리 보기
document-preview-image = { $format } 이미지
document-preview-none = 이 파일에 없음
label-document-subject = 주제
label-document-author = 만든 이
label-document-description = 설명
label-document-category = 범주
label-document-last-saved-by = 마지막으로 저장한 사람
label-document-created = 만든 날짜
label-document-modified = 수정한 날짜
label-document-printed = 마지막으로 인쇄한 날짜
label-document-pages = 페이지 수
label-document-slides = 슬라이드 수
label-document-hidden-slides = 숨겨진 슬라이드
label-document-notes = 노트 페이지
label-document-sheets = 시트 수
label-document-words = 단어 수
label-document-characters = 문자 수
label-document-paragraphs = 단락 수
label-document-lines = 줄 수
label-document-editing-time = 총 편집 시간
document-minutes = { $minutes }분
label-document-revision = 수정 횟수
label-document-application = 저장한 프로그램
label-document-company = 회사
label-document-template = 서식 파일

## Books (EPUB)

group-book = 책
label-book-authors = 저자
label-book-publisher = 출판사
label-book-date = 출판 날짜
label-book-language = 언어
label-book-pages = 페이지 수
label-book-contents = 목차 항목
label-book-layout = 레이아웃
book-layout-reflowable = 유동형
book-layout-fixed = 고정 레이아웃
book-right-to-left = 오른쪽에서 왼쪽
label-book-version = 형식
book-version = EPUB { $version }
label-book-fonts = 포함된 글꼴
book-fonts-obfuscated = { $count }(난독화 { $obfuscated }개)
label-book-subjects = 주제
label-book-identifier = 식별자
label-book-rights = 권리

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
