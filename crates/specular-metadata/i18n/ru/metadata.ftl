## Summary group titles

group-camera = Камера
group-exposure = Экспозиция
group-lens = Объектив
group-date = Дата и время
group-location = Место съёмки
group-drone = Дрон
label-gimbal = Подвес
label-flight = Летательный аппарат
label-relative-altitude = Над точкой взлёта
drone-attitude = рыскание { $yaw }, тангаж { $pitch }, крен { $roll }
label-thermal-data = Температуры
drone-thermal-refused = Не показано: не разрешено лицензией DJI SDK
drone-thermal-refused-detail = Для чтения температур DJI требуется DJI Thermal SDK, лицензия которого распространяется только на программы, собранные самостоятельно. Изображение и его метаданные показаны.
group-image = Изображение
group-file = Файл
group-rights = Права и описание
group-credentials = Учётные данные содержимого
group-medical = Медицинское изображение
group-inspection = Деталь и контроль
group-nde-image = Изображение контроля (DICONDE)
group-industrial-image = Изображение контроля
group-science = Научное изображение
group-em = Электронная микроскопия
group-spm = Сканирующая зондовая микроскопия
group-slide = Препарат
group-microscopy = Микроскопия
group-diffraction = Дифракция
group-surface = Топография поверхности
group-ebsd = Дифракция обратнорассеянных электронов
group-seismic = Сейсмические данные
group-asdf = ASDF
group-root = ROOT
group-casa = Изображение CASA
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = Трактография
group-annotations = Аннотации
group-mass-spec = Масс-спектрометрическая визуализация
group-thermal = Термограмма
group-cytometry = Проточная цитометрия
group-spectroscopy = Спектроскопия
group-ugrid = Неструктурированная сетка
group-drawing = Чертёж
group-volume = Объёмные данные

## Summary item labels

label-camera = Камера
label-software = Программа
label-application = Программа
label-shutter = Выдержка
label-aperture = Диафрагма
label-iso = ISO
label-focal-length = Фокусное расстояние
label-exposure-bias = Экспокоррекция
label-program = Режим
label-metering = Замер экспозиции
label-white-balance = Баланс белого
label-flash = Вспышка
label-lens = Объектив
label-lens-make = Изготовитель объектива
label-lens-range = Диапазон объектива
label-focus-mode = Режим фокусировки
label-stabilisation = Стабилизация изображения
label-taken = Дата съёмки
label-digitised = Дата оцифровки
label-edited = Последнее изменение
label-place = Место
label-coordinates = Координаты
label-altitude = Высота
label-direction = Направление
label-accuracy = Точность
label-gps-time = Время GPS
label-dimensions = Размеры
label-encoding = Кодирование
label-motion = Движение
motion-kind-motion-photo = Живое фото
motion-kind-micro-video = Живое фото (MicroVideo)
motion-kind-samsung = Живое фото Samsung
motion-kind-live-photo = Live Photo
motion-duration = { $seconds } с
label-colour-profile = Цветовой профиль
label-orientation = Ориентация
label-file-name = Имя
label-folder = Папка
label-file-size = Размер
label-format = Формат
label-modified = Дата изменения
label-title = Название
label-description = Описание
label-creator = Автор
label-copyright = Авторские права
label-keywords = Ключевые слова
label-rating = Оценка
label-colour-label = Метка
label-credentials = Учётные данные содержимого

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0 (основное изображение)
fields-exif = Exif
fields-gps = GPS
fields-interop = Совместимость
fields-ifd1 = IFD1 (эскиз)
fields-icc = Заголовок профиля ICC
fields-xmp = XMP: { $namespace } ({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] Основные сведения
    [xmpRights] Права
    [xmpMM] Управление мультимедиа
    [xmpDM] Динамическое мультимедиа
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] Принадлежности камеры
    [photoshop] Photoshop
    [crs] Настройки Camera Raw
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] Лицензирование PLUS
    [GPano] Фотосфера
    [GCamera] Камера Google
    [hdrgm] Карта усиления HDR
    [mwg-rs] Области
    [pdf] PDF
    [stEvt] События ресурса
    [stRef] Ссылки на ресурсы
   *[other] Другое
}
unknown-tag = Неизвестный тег { $number } ({ $context })
blob-bytes = { $num ->
    [one] ({ $num } байт)
    [few] ({ $num } байта)
    [many] ({ $num } байт)
   *[other] ({ $num } байта)
}
maker-note-bytes = ({ $num ->
        [one] { $num } байт
        [few] { $num } байта
        [many] { $num } байт
       *[other] { $num } байта
    }, данные изготовителя, не декодированы)
more-values = { $shown }, … (всего значений: { $total })

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } с
exposure-time-seconds = { $seconds } с
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } мм
focal-length-with-equiv = { $mm } мм (экв. { $equiv } мм)
focal-length-equiv-only = экв. { $equiv } мм
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] Ручной
    [2] Программный (авто)
    [3] Приоритет диафрагмы
    [4] Приоритет выдержки
    [5] Творческий (глубина резкости)
    [6] Спорт (короткая выдержка)
    [7] Портрет
    [8] Пейзаж
   *[other] Неизвестно
}
metering-mode = { $value ->
    [1] Средний
    [2] Центровзвешенный
    [3] Точечный
    [4] Многоточечный
    [5] Матричный (оценочный)
    [6] Частичный
   *[other] Другой
}
canon-focus-mode = { $value ->
    [0] One-Shot AF
    [1] AI Servo AF
    [2] AI Focus AF
    [3] Ручная фокусировка
    [4] Однократный
    [5] Непрерывный
    [6] Ручная фокусировка
    [16] Pan Focus
    [256] One-Shot AF (Live View)
    [257] AI Servo AF (Live View)
    [258] AI Focus AF (Live View)
    [512] Movie Snap Focus
    [519] Movie Servo AF
   *[other] Другой
}
canon-stabilisation = { $value ->
    [0] Отключена
    [1] Включена
    [2] Только при съёмке
    [3] Панорамирование
    [4] Динамическая
    [256] Отключена
    [257] Включена
    [258] Только при съёмке
    [259] Панорамирование
    [260] Динамическая
   *[other] Другая
}
panasonic-focus-mode = { $value ->
    [1] Авто
    [2] Ручная фокусировка
    [4] Авто (кнопка фокусировки)
    [5] Авто (непрерывный)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] Другой
}
panasonic-stabilisation = { $value ->
    [2] Включена (оптическая)
    [3] Отключена
    [4] Включена (режим 2)
    [5] Включена (оптическая, панорамирование)
    [6] Включена (только в корпусе)
    [7] Включена (только в корпусе, панорамирование)
    [9] Dual IS
    [10] Dual IS (панорамирование)
    [11] Dual IS 2
    [12] Dual IS 2 (панорамирование)
   *[other] Другая
}
label-comment = Комментарий
fields-tags = Теги { $kind }
group-picture = Настройки изображения
fields-fujifilm = Данные изготовителя Fujifilm
label-film-simulation = Имитация плёнки
label-dynamic-range = Динамический диапазон
label-highlight-tone = Света
label-shadow-tone = Тени
label-colour-setting = Цвет
label-sharpness = Резкость
label-noise-reduction = Шумоподавление
label-clarity = Чёткость
label-grain-effect = Эффект зернистости
label-colour-chrome = Эффект Color Chrome
label-colour-chrome-blue = Эффект Color Chrome Blue
label-shutter-type = Тип затвора
label-drive-mode = Режим съёмки
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia (стандартная)
    [256] Студийный портрет
    [272] Студийный портрет (повышенная насыщенность)
    [288] Astia (мягкая)
    [304] Студийный портрет (повышенная резкость)
    [512] Velvia (яркая)
    [768] Студийный портрет Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] Другая
}
fuji-monochrome = { $value ->
    [768] Монохром
    [769] Монохром, красный фильтр
    [770] Монохром, жёлтый фильтр
    [771] Монохром, зелёный фильтр
    [784] Сепия
    [1280] Acros
    [1281] Acros, красный фильтр
    [1282] Acros, жёлтый фильтр
    [1283] Acros, зелёный фильтр
   *[other] Монохром
}
fuji-white-balance = { $value ->
    [0] Авто
    [1] Авто (приоритет белого)
    [2] Авто (приоритет атмосферы)
    [256] Дневной свет
    [512] Облачно
    [768] Люминесцентная лампа дневного света
    [769] Люминесцентная лампа дневного белого света
    [770] Люминесцентная лампа белого света
    [771] Люминесцентная лампа тёплого белого света
    [772] Люминесцентная лампа тёплого белого света для жилых помещений
    [1024] Лампа накаливания
    [1280] Вспышка
    [1536] Под водой
    [3840] Пользовательский 1
    [3841] Пользовательский 2
    [3842] Пользовательский 3
    [3843] Пользовательский 4
    [3844] Пользовательский 5
    [4080] Цветовая температура
   *[other] Другой
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = Авто (DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] Авто
    [256] Стандартный (DR100)
    [512] Широкий 1 (DR230)
    [513] Широкий 2 (DR400)
   *[other] Другой
}
fuji-effect = { $value ->
    [0] Отключён
    [32] Слабый
    [64] Сильный
   *[other] Другой
}
fuji-grain-size = { $value ->
    [16] мелкое зерно
    [32] крупное зерно
   *[other] другое зерно
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] Механический
    [1] Электронный
    [2] Электронный (длинные выдержки)
    [3] Электронная передняя шторка
   *[other] Другой
}
fuji-drive-mode = { $value ->
    [0] Покадровый
    [1] Непрерывный, низкая скорость
    [2] Непрерывный, высокая скорость
   *[other] Другой
}
fuji-focus-mode = { $value ->
    [0] Ручной
    [1] AF-S
    [2] AF-C
    [100] Авто
    [101] Ручной
   *[other] Другой
}
fuji-stabilisation = { $kind } ({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] Нет
    [1] Оптическая
    [2] Сдвиг матрицы
    [3] Объектив
    [258] Сдвиг матрицы и цифровая
    [512] Цифровая
   *[other] Другая
}
fuji-stabilisation-mode = { $value ->
    [0] отключена
    [1] включена, непрерывно
    [2] включена, при съёмке
   *[other] другой режим
}
light-source = { $value ->
    [1] Дневной свет
    [2] Люминесцентная лампа
    [3] Лампа накаливания
    [4] Вспышка
    [9] Ясная погода
    [10] Облачно
    [11] Тень
    [12] Люминесцентная лампа дневного света
    [13] Люминесцентная лампа дневного белого света
    [14] Люминесцентная лампа холодного белого света
    [15] Люминесцентная лампа белого света
    [16] Люминесцентная лампа тёплого белого света
    [17] Стандартный источник A
    [18] Стандартный источник B
    [19] Стандартный источник C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] Студийная лампа накаливания
   *[other] Другой
}
white-balance-auto = Авто
white-balance-manual = Ручной
white-balance-manual-with-light = Ручной ({ $light })
flash-none = Функция вспышки отсутствует
flash-fired = Вспышка сработала
flash-not-fired = Вспышка не сработала
flash-forced-on = принудительно включена
flash-forced-off = принудительно отключена
flash-auto = автоматический режим
flash-return-not-detected = отражённый свет не обнаружен
flash-return-detected = отражённый свет обнаружен
flash-red-eye = подавление эффекта красных глаз

## Lens

lens-focal-single = { $mm } мм
lens-focal-range = { $min }–{ $max } мм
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
detail-zone-from-gps = Часовой пояс определён по часам GPS

## Location

coordinates = { $lat }° { $latRef ->
    [south] ю. ш.
   *[north] с. ш.
}, { $lon }° { $lonRef ->
    [west] з. д.
   *[east] в. д.
}
altitude = { $ref ->
    [above] { $m } м над уровнем моря
    [below] { $m } м ниже уровня моря
   *[sea] На уровне моря
}
compass-point = { $point ->
    [n] север
    [nne] север-северо-восток
    [ne] северо-восток
    [ene] восток-северо-восток
    [e] восток
    [ese] восток-юго-восток
    [se] юго-восток
    [sse] юг-юго-восток
    [s] юг
    [ssw] юг-юго-запад
    [sw] юго-запад
    [wsw] запад-юго-запад
    [w] запад
    [wnw] запад-северо-запад
    [nw] северо-запад
   *[nnw] север-северо-запад
}
facing = { $point } ({ $degrees }°)
detail-true-north = Относительно географического севера
detail-magnetic-north = Относительно магнитного севера
accuracy = ±{ $m } м
distance-km = { $km } км
place = { $city }, { $country }
place-city-only = { $city }
place-near = вблизи пункта { $place }
place-detail = { $areas } · до пункта { $city }: { $distance }
place-detail-distance = до пункта { $city }: { $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height } ({ $mp } Мп)
encoding-bit-depth = { $bits } бит
encoding-progressive = { $format }, прогрессивное
encoding-baseline = { $format }, базовое
encoding-hierarchical = { $format }, иерархическое
encoding-alpha = { $format } { $alpha ->
    [premultiplied] с предварительно умноженным альфа-каналом
    [transparency] с прозрачностью
   *[alpha] с альфа-каналом
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] Оттенки серого
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] Индексированные цвета
    [Multichannel] Многоканальный
    [Duotone] Дуплекс
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] Яркость/цветность (YC)
    [Bayer] RAW с матрицей Байера
    [X-Trans] RAW с матрицей X-Trans
    [CFA] RAW с массивом цветных фильтров
    [LinearRaw] Линейный RAW
    [RGBE] RGBE (общая экспонента)
    [XYZE] XYZE (общая экспонента)
    [R] Один канал (R)
    [RG] Два канала (RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB (по тегу EXIF, встроенного профиля нет)
orientation = { $value ->
    [1] Обычная (поворот не требуется)
    [2] Отражено по горизонтали (применено)
    [3] Повёрнуто на 180° (применено)
    [4] Отражено по вертикали (применено)
    [5] Отражено по горизонтали и повёрнуто на 90° против часовой стрелки (применено)
    [6] Повёрнуто на 90° по часовой стрелке (применено)
    [7] Отражено по горизонтали и повёрнуто на 90° по часовой стрелке (применено)
    [8] Повёрнуто на 90° против часовой стрелки (применено)
   *[other] Неизвестно ({ $value })
}
orientation-short = { $value ->
    [1] Обычная
    [2] Отражено по горизонтали
    [3] Повёрнуто на 180°
    [4] Отражено по вертикали
    [5] Отражено по горизонтали и повёрнуто на 90° против часовой стрелки
    [6] Повёрнуто на 90° по часовой стрелке
    [7] Отражено по горизонтали и повёрнуто на 90° по часовой стрелке
    [8] Повёрнуто на 90° против часовой стрелки
   *[other] значение { $value }
}

## File

file-size-bytes = { $num ->
    [one] { $num } байт
    [few] { $num } байта
    [many] { $num } байт
   *[other] { $num } байта
}
file-size-unit = { $num } { $unit ->
    [kb] КБ
    [mb] МБ
    [gb] ГБ
    [tb] ТБ
   *[pb] ПБ
}

## Rights

rating-rejected = Отклонено
rating-stars = { $stars } ({ $n } из 5)

## Content credentials

c2pa-present = Имеются (не проверены)
c2pa-detail = Файл содержит манифест C2PA, его подпись не проверена.

## ICC header values

icc-class = { $class ->
    [scnr] Устройство ввода
    [mntr] Устройство отображения
    [prtr] Устройство вывода
    [link] Связь устройств
    [spac] Цветовое пространство
    [abst] Абстрактный
    [nmcl] Именованные цвета
   *[other] Неизвестно
}
icc-intent = { $intent ->
    [0] Перцепционный
    [1] Относительный колориметрический
    [2] По насыщенности
    [3] Абсолютный колориметрический
   *[other] Неизвестно
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] Не указано
   *[other] Неизвестно
}
icc-coded = { $name } ({ $code })

## Medical images (DICOM)

label-modality = Модальность
label-body-part = Часть тела
label-study = Исследование
label-series = Серия
label-slice-thickness = Толщина среза
label-pixel-spacing = Шаг пикселей
label-imager-pixel-spacing = Шаг пикселей детектора
label-frames = Кадры
label-transfer-syntax = Синтаксис передачи
label-document = Документ
label-document-type = Тип документа
medical-spacing = { $row } × { $column } мм
medical-mm = { $mm } мм
medical-lossy = { $name } (сжатие с потерями)
detail-pixel-spacing = Расстояние между центрами пикселей в теле пациента (строки × столбцы).
detail-pixel-spacing-object = Расстояние между центрами пикселей в объекте (строки × столбцы).
detail-imager-pixel-spacing = Измерено на детекторе без поправки на увеличение: расстояния в теле пациента обычно меньше.

## Industrial inspection (DICONDE)

label-nde-component-shape = Форма детали
label-nde-component-manufacturer = Изготовитель детали
label-nde-material = Материал
label-nde-thickness = Толщина материала
label-nde-pipe-diameter = Диаметр трубы
label-nde-source = Источник излучения
label-nde-environment = Среда
label-nde-iqi = Индикатор качества изображения
label-nde-indications = Индикации
label-nde-standard = Стандарт

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = Размер вокселя
label-data-type = Тип данных
label-time-points = Временные точки
label-orientation-source = Источник ориентации
label-intent = Значения
label-compression = Сжатие
volume-voxel-size = { $x } × { $y } × { $z } мм
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = Заголовок Analyze (ненадёжно)
volume-orient-space = Пространственные направления NRRD
volume-orient-transform = Преобразование MetaImage
volume-orient-spacings = Только шаг вокселей
volume-orient-none = Не указан
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = По умолчанию FreeSurfer (ненадёжно)
volume-orient-minc = Направляющие косинусы измерений MINC
volume-orient-object = Координаты объекта (без ориентации пациента)
volume-orient-parrec = Углы и смещение от центра Philips
volume-orient-ecat = Размеры вокселей и смещения ECAT (ненадёжно)
volume-content-projections = Проекции (необработанные данные сканирования)
volume-content-reconstruction = Реконструированный объём
volume-coords-rectilinear = Прямолинейная (неравномерный шаг, показан как равномерный)
label-volume-tr = Время повторения
label-volume-te = Время эхо
label-volume-ti = Время инверсии
label-volume-flip = Угол отклонения
label-volume-fov = Поле обзора
label-volume-field = Индукция поля
label-volume-pedir = Фазовое кодирование
label-volume-cmdline = Командная строка
label-volume-xform = Преобразование Талайраха
label-volume-content = Содержимое
label-volume-projections = Проекции
label-volume-angles = Диапазон вращения
label-volume-angle-step = Шаг вращения
label-volume-kv = Напряжение на трубке
label-volume-current = Ток трубки
label-volume-power = Мощность источника
label-volume-exposure = Экспозиция
label-volume-sod = От источника до объекта
label-volume-odd = От объекта до детектора
label-volume-sdd = От источника до детектора
label-volume-magnification = Оптическое увеличение
label-volume-binning = Биннинг
label-volume-objective = Объектив
label-volume-filter = Фильтр источника
label-volume-camera = Детектор
label-volume-instrument = Прибор
label-volume-software = Программа
label-volume-date = Дата получения
label-volume-ring = Коррекция кольцевых артефактов
label-volume-smoothing = Сглаживание
label-volume-coords = Сетка
label-volume-eye = Глаз
label-volume-technique = Методика
label-volume-version = Версия формата
label-volume-isotope = Изотоп
label-volume-tracer = Радиофармпрепарат
label-volume-units = Единицы
volume-eye-right = Правый (OD)
volume-eye-left = Левый (OS)
detail-volume-unreliable = В файле не указано, куда направлены оси относительно пациента: левая и правая стороны могут быть перепутаны, поэтому метки ориентации не показаны.
detail-volume-object = Оси относятся к сканеру, а не к пациенту, поэтому метки ориентации не показаны.

## Scientific images (FITS, XISF)

label-object = Объект
label-telescope = Телескоп
label-instrument = Прибор
label-filter = Фильтр
label-observed = Дата наблюдения
label-exposure-time = Экспозиция
label-sample = Отсчёты
label-unit = Единица
label-hdu = Расширение
label-centre = Центр
label-centre-deg = Центр (градусы)
label-frame = Система координат
science-frame-galactic = Галактическая
science-frame-ecliptic = Эклиптическая
label-projection = Проекция
label-pixel-scale = Масштаб пикселя
science-seconds = { $seconds } с
science-arcsec-px = { $arcsec }″ на пиксель
label-distortion = Дисторсия
label-wcs = Мировые координаты
science-wcs-unsupported = Не поддерживается: { $reason }
science-wcs-approximate = Приблизительные (только по наведению, без дисторсии)
label-observer = Наблюдатель
label-bayer = Шаблон Байера
label-capture-start = Начало съёмки (UTC)
label-capture-end = Конец съёмки (UTC)
label-frame-rate = Частота кадров
science-fps = { $fps } кадр/с
science-frames-cut = { $frames } из { $declared }
label-dataset = Набор данных
label-pixel-size = Размер пикселя
science-pixel-size = { $size } { $unit } на пиксель
label-microscope = Микроскоп
label-voltage = Ускоряющее напряжение
label-magnification = Увеличение
label-imaging-mode = Режим
label-detector = Детектор
label-acquired = Дата получения
label-field-of-view = Поле зрения
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = Изготовитель
label-scanner = Сканер
label-objective = Объектив
label-pyramid-levels = Уровни
label-emissivity = Коэффициент излучения
label-object-distance = Расстояние до объекта
label-reflected-temperature = Отражённая температура
label-atmospheric-temperature = Температура атмосферы
label-humidity = Относительная влажность
label-raw-range = Диапазон исходных значений
label-temperature-range = Диапазон температур
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } м
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = Длина волны
xtal-angstrom = { $value } Å
label-photon-energy = Энергия фотонов
xtal-kev = { $value } keV
label-detector-distance = Расстояние до детектора
xtal-mm = { $value } мм
label-beam-centre = Центр пучка
xtal-beam-centre = x { $x }, y { $y } пикс.
label-detector-swing = Угол 2θ детектора
xtal-degrees = { $value }°
label-phi = Фи (φ)
label-omega = Омега (ω)
label-chi = Хи (χ)
label-kappa = Каппа (κ)
label-oscillation = Осцилляция
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $start }° + { $width }° вокруг { $axis }
label-overload = Порог насыщения
label-resolution = Разрешение
xtal-resolution = { $edge } Å у края, { $corner } Å в углах
label-geometry = Геометрия
xtal-curved = Изогнутая запоминающая пластина: q, d и кольца разрешения недоступны
xtal-incomplete = Неполный заголовок: q, d и кольца разрешения недоступны
fields-science-header = Заголовок { $format }
fields-asdf-tree = Дерево ASDF
label-asdf-model = Модель данных
label-asdf-version = Версия файла
label-asdf-standard = Стандарт ASDF
label-asdf-library = Записано в программе
fields-root-keys = Ключи ROOT
label-root-version = Версия ROOT
label-root-compression = Сжатие
label-root-keys = Ключи
label-root-class = Класс
label-root-name = Имя
label-root-title = Название
label-root-entries = Записи
label-root-sum-weights = Сумма весов
label-root-points = Точки
label-root-axis = Ось { $axis }
root-axis-fixed = { $quantity }: { $bins ->
        [one] { $bins } бин
        [few] { $bins } бина
        [many] { $bins } бинов
       *[other] { $bins } бина
    }, от { $min } до { $max }
root-axis-variable = { $quantity }: { $bins ->
        [one] { $bins } бин переменной ширины
        [few] { $bins } бина переменной ширины
        [many] { $bins } бинов переменной ширины
       *[other] { $bins } бина переменной ширины
    }, от { $min } до { $max }
label-root-mean-rms = Среднее и СКО { $axis }
root-mean-rms = { $mean } ± { $rms }
label-root-trees = Деревья
root-tree = { $name } ({ $entries ->
        [one] { $entries } запись
        [few] { $entries } записи
        [many] { $entries } записей
       *[other] { $entries } записи
    })
label-casa-type = Тип изображения
casa-type-image = Восстановленное изображение
casa-type-residual = Остаток
casa-type-model = Модель
casa-type-pb = Первичная диаграмма направленности
casa-type-mask = Маска CLEAN
casa-type-psf = Функция рассеяния точки
casa-type-sumwt = Сумма весов
casa-type-weight = Веса
label-casa-beam = Восстанавливающая диаграмма
casa-beam = { $major }″ × { $minor }″, поз. угол { $pa }°
label-casa-plane-beams = Диаграммы плоскостей
casa-plane-beams = { $count ->
        [one] { $count } диаграмма
        [few] { $count } диаграммы
        [many] { $count } диаграмм
       *[other] { $count } диаграммы
    }, большая ось от { $min }″ до { $max }″
label-casa-rest-frequency = Частота покоя
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = Спектральная система отсчёта
label-casa-velocity = Определение скорости
casa-velocity-radio = Радио
casa-velocity-optical = Оптическое
casa-velocity-relativistic = Релятивистское
label-casa-mask = Маска по умолчанию
label-casa-storage = Хранение
casa-storage-big = { $manager }, big-endian
casa-storage-little = { $manager }, little-endian
label-ugrid-name = Сетка
label-ugrid-convention = Соглашение
label-ugrid-nodes = Узлы
label-ugrid-faces = Грани
label-ugrid-edges = Рёбра
label-ugrid-shapes = Формы граней
label-ugrid-coordinates = Координаты
label-ugrid-values = Расположение значений
label-ugrid-split = Разделено при отрисовке
ugrid-triangles = { $count ->
    [one] { $count } треугольник
    [few] { $count } треугольника
    [many] { $count } треугольников
   *[other] { $count } треугольника
}
ugrid-quads = { $count ->
    [one] { $count } четырёхугольник
    [few] { $count } четырёхугольника
    [many] { $count } четырёхугольников
   *[other] { $count } четырёхугольника
}
ugrid-polygons = { $count ->
    [one] { $count } многоугольник (узлов: { $max })
    [few] { $count } многоугольника (узлов: до { $max })
    [many] { $count } многоугольников (узлов: до { $max })
   *[other] { $count } многоугольника (узлов: до { $max })
}
ugrid-lonlat = Долгота и широта
ugrid-projected = Координаты проекции x и y
ugrid-projected-unit = Координаты проекции x и y ({ $unit })
ugrid-on-faces = Грани (сплошная заливка)
ugrid-on-nodes = Узлы (интерполяция по граням)
ugrid-grid-only = Нет: на изображении показано число узлов граней
ugrid-split = { $count ->
    [one] { $count } грань на антимеридиане или у полюса
    [few] { $count } грани на антимеридиане или у полюса
    [many] { $count } граней на антимеридиане или у полюса
   *[other] { $count } грани на антимеридиане или у полюса
}
label-annotation-file = Файл
annotation-source = { $file } ({ $format })
label-annotation-shapes = Фигуры
label-annotation-groups = Группы
label-annotation-skipped = Пропущено
annotation-polygon = Многоугольник
annotation-polyline = Линия
annotation-rectangle = Прямоугольник
annotation-ellipse = Эллипс
annotation-point = Точка
annotation-points = Точки
annotation-ruler = Линейка
annotation-arrow = Стрелка
annotation-more = и ещё { $count }
fields-annotations-header = Аннотации в файле { $file }
label-drawing-version = Версия
label-drawing-units = Единицы
label-drawing-extents = Границы
label-drawing-sheet = Лист
label-drawing-layouts = Листы
label-drawing-layers = Слои
label-drawing-entities = Объекты
label-drawing-codepage = Кодовая страница
label-drawing-missing-fonts = Заменённые шрифты
drawing-missing-font = { $file } (стили { $styles }), заменён на { $substitute }
drawing-missing-bigfont = { $file } (стили { $styles }), заменён резервными шрифтами
label-survey-crs = Система координат
survey-crs-none = Не указана
label-survey-project = Название проекта
label-survey-application = Записано в программе
label-survey-surface = Поверхность
survey-surface = { $name }: { $points ->
        [one] { $points } точка
        [few] { $points } точки
        [many] { $points } точек
       *[other] { $points } точки
    }, { $triangles ->
        [one] { $triangles } треугольник
        [few] { $triangles } треугольника
        [many] { $triangles } треугольников
       *[other] { $triangles } треугольника
    }; площадь в плане { $area } { $unit }², площадь поверхности { $area3d } { $unit }²; { $volume } { $unit }³ над нижней точкой; отметки { $zmin }–{ $zmax } { $unit }; горизонтали через { $interval } { $unit }
label-survey-alignment = Ось трассы
survey-alignment = { $name }: { $length } { $unit }, пикетаж от { $start } до { $end }
label-drawing-shx-fonts = Шрифты SHX
label-drawing-warnings = Проблемы
label-plot-paper = Бумага
plot-page-of = { $page } из { $pages }
label-plot-page = Страница
label-plot-pens = Использованные перья
label-plot-job = Задание печати
label-plot-items = Нарисованные элементы
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = Модель
drawing-layers-off = { $num }, из них отключено или заморожено: { $off }
drawing-units = { $code ->
    [1] Дюймы
    [2] Футы
    [3] Мили
    [4] Миллиметры
    [5] Сантиметры
    [6] Метры
    [7] Километры
    [8] Микродюймы
    [9] Тысячные доли дюйма
    [10] Ярды
    [11] Ангстремы
    [12] Нанометры
    [13] Микроны
    [14] Дециметры
    [15] Декаметры
    [16] Гектометры
    [17] Гигаметры
    [18] Астрономические единицы
    [19] Световые годы
    [20] Парсеки
    [21] Геодезические футы США
   *[other] Без единиц
}
fields-drawing-entities = Объекты { $format }

## IC layouts (GDSII)

label-layout-library = Библиотека
label-layout-units = Единицы
layout-units = единица базы данных { $db }, пользовательская единица { $user }
label-layout-cell = Ячейка
label-layout-cells = Ячейки
label-layout-top-cells = Ячейки верхнего уровня
layout-top-cells-more = { $names } и ещё { $more }
label-layout-layers = Слои
label-layout-shapes = Фигуры
label-layout-texts = Подписи
label-layout-references = Ссылки
layout-references = { $refs } ({ $placements } { $placements ->
    [one] размещение
    [few] размещения
    [many] размещений
   *[other] размещения
})
label-layout-flat-shapes = Фигуры при раскрытой иерархии
label-layout-bounds = Границы
layout-bounds = от { $x0 }, { $y0 } до { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = Печатная плата
group-schematic = Схема
label-pcb-view = Вид
label-pcb-project = Проект
label-pcb-revision = Редакция
label-pcb-date = Дата
label-pcb-generator = Создано в программе
label-pcb-size = Размер платы
label-pcb-thickness = Толщина
label-pcb-copper-layers = Слои меди
label-pcb-sheets = Листы
label-pcb-layers = Слои
pcb-layer-role = { $name } ({ $role })
label-pcb-components = Посадочные места
label-pcb-symbols = Символы
label-pcb-nets = Цепи
label-pcb-tracks = Дорожки
label-pcb-wires = Проводники
label-pcb-vias = Переходные отверстия
label-pcb-holes = Отверстия
pcb-holes = { $holes }, { $sizes } { $sizes ->
    [one] размер
    [few] размера
    [many] размеров
   *[other] размера
}
label-pcb-apertures = Апертуры
pcb-role-inner-copper = Внутренняя медь { $n }
pcb-role-top-copper = Верхняя медь
pcb-role-bottom-copper = Нижняя медь
pcb-role-top-solder-mask = Верхняя паяльная маска
pcb-role-bottom-solder-mask = Нижняя паяльная маска
pcb-role-top-silkscreen = Верхняя шелкография
pcb-role-bottom-silkscreen = Нижняя шелкография
pcb-role-top-paste = Верхняя паста
pcb-role-bottom-paste = Нижняя паста
pcb-role-top-solder-paste = Верхняя паяльная паста
pcb-role-bottom-solder-paste = Нижняя паяльная паста
pcb-role-top-adhesive = Верхний клей
pcb-role-bottom-adhesive = Нижний клей
pcb-role-top-courtyard = Верхняя зона компонентов
pcb-role-bottom-courtyard = Нижняя зона компонентов
pcb-role-top-fabrication = Верхний производственный слой
pcb-role-bottom-fabrication = Нижний производственный слой
pcb-role-board-outline = Контур платы
pcb-role-plated-drill = Металлизированные отверстия
pcb-role-non-plated-drill = Неметаллизированные отверстия
pcb-role-drill = Сверление
pcb-role-drill-holes = Просверлённые отверстия
pcb-role-mechanical = Механический слой
pcb-role-margin = Поле
pcb-role-drawings = Чертежи
pcb-role-comments = Комментарии
pcb-role-engineering-change-1 = Инженерное изменение 1
pcb-role-engineering-change-2 = Инженерное изменение 2
pcb-role-vias = Переходные отверстия
pcb-role-other = Другое
pcb-role-unknown = Неизвестно
label-pcb-macros = Макросы апертур

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = Спектр
label-spectrum-format = Формат
label-spectrum-technique = Метод
label-spectrum-title = Название
label-spectrum-page = Страница
spectrum-page-of = { $page } из { $pages }: { $name }
spectrum-axis = { $title } ({ $unit })
label-spectrum-x = Ось X
label-spectrum-y = Ось Y
label-spectrum-nucleus = Ядро
label-spectrum-frequency = Частота спектрометра
label-spectrum-solvent = Растворитель
label-spectrum-pulse-program = Импульсная программа
label-spectrum-spectra = Спектры
label-spectrum-points = Точки
label-spectrum-instrument = Прибор
label-spectrum-origin = Источник
label-spectrum-date = Дата измерения
label-spectrum-processing = Обработка
spectrum-technique-ir = Инфракрасная спектроскопия
spectrum-technique-raman = Рамановская спектроскопия
spectrum-technique-uv-vis = УФ-видимая спектроскопия
spectrum-technique-fluorescence = Флуоресценция
spectrum-technique-nmr = ЯМР
spectrum-technique-ms = Масс-спектр
spectrum-technique-chromatogram = Хроматограмма
spectrum-technique-other = Спектр

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = Трёхмерная модель
label-triangles = Треугольники
label-vertices = Вершины
label-materials = Материалы
label-textures = Текстуры
label-up-axis = Вертикальная ось
mesh-textures-missing = { $count } (отсутствует: { $missing })

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = Структура
label-structure-id = Запись
label-structure-classification = Классификация
label-structure-method = Метод
label-structure-resolution = Разрешение
structure-resolution = { $value } Å
label-structure-deposited = Дата депонирования
label-structure-formula = Формула
label-structure-chains = Цепи
label-structure-residues = Остатки
label-structure-atoms = Атомы
structure-atoms-cell = { $count } ({ $asymmetric } в асимметричной единице)
label-structure-bonds = Связи
label-structure-models = Модели
label-structure-records = Записи
structure-first-of = { $count } (показана первая)
label-structure-ligands = Лиганды
structure-ligands-more = { $list } и ещё { $more }
label-structure-cell = Элементарная ячейка
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = Пространственная группа
label-structure-secondary = Вторичная структура
structure-ss-file = Из файла
structure-ss-computed = Рассчитана по основной цепи

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = Библиотека
label-hdf4-datasets = Наборы данных
label-hdf4-images = Растровые изображения
label-hdf4-vgroups = Группы
label-hdf4-vdatas = Таблицы
group-hdf-eos = HDF-EOS
label-eos-version = Версия
label-eos-structures = Структуры
eos-grids = { $count ->
    [one] { $count } сетка ({ $names })
    [few] { $count } сетки ({ $names })
    [many] { $count } сеток ({ $names })
   *[other] { $count } сетки ({ $names })
}
eos-swaths = { $count ->
    [one] { $count } полоса съёмки ({ $names })
    [few] { $count } полосы съёмки ({ $names })
    [many] { $count } полос съёмки ({ $names })
   *[other] { $count } полосы съёмки ({ $names })
}
eos-points = { $count ->
    [one] { $count } точечная структура
    [few] { $count } точечные структуры
    [many] { $count } точечных структур
   *[other] { $count } точечной структуры
}
label-eos-structure = Структура
label-eos-projection = Проекция
label-eos-grid-size = Размер сетки
eos-grid-size = { $width } × { $height }
label-eos-corners = Углы
label-eos-product = Продукт
label-eos-time = Время
eos-time = с { $begin } до { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = Изображение планеты
label-planetary-target = Объект съёмки
label-planetary-mission = Миссия
label-planetary-spacecraft = Космический аппарат
label-planetary-start = Время начала
label-planetary-stop = Время окончания
label-planetary-product = Идентификатор продукта
label-planetary-projection = Картографическая проекция
label-planetary-resolution = Разрешение
planetary-metres-per-pixel = { $metres } м на пиксель
planetary-pixels-per-degree = { $pixels } пикс. на градус
label-planetary-centre = Центр проекции
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = Охват
planetary-coverage = широта от { $south }° до { $north }°, долгота от { $west }° до { $east }°
label-planetary-radius = Радиус тела
planetary-km = { $km } км

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = Сервер
omero-server-user = { $server } (пользователь { $user })
omero-server-public = { $server } (общедоступный)
label-omero-image = Изображение
omero-image = { $name } (ID { $id })
label-omero-project = Проект
label-omero-screen = Скрининг
label-omero-owner = Владелец
omero-owner-group = { $owner } ({ $group })
label-omero-acquired = Дата получения
label-omero-dimensions = Размеры
omero-size = { $width } × { $height }
omero-z = { $count ->
    [one] { $count } плоскость Z
    [few] { $count } плоскости Z
    [many] { $count } плоскостей Z
   *[other] { $count } плоскости Z
}
omero-c = { $count ->
    [one] { $count } канал
    [few] { $count } канала
    [many] { $count } каналов
   *[other] { $count } канала
}
omero-t = { $count ->
    [one] { $count } временная точка
    [few] { $count } временные точки
    [many] { $count } временных точек
   *[other] { $count } временной точки
}
label-omero-physical = Размер пикселя
label-omero-channels = Каналы
omero-channel-hidden = { $channel } (скрыт)
label-omero-fetched = Способ загрузки
omero-fetched-tiles = тайлы { $encoding } { $width } × { $height }, { $levels ->
    [one] { $levels } уровень
    [few] { $levels } уровня
    [many] { $levels } уровней
   *[other] { $levels } уровня
}
omero-fetched-whole = Целые плоскости в формате { $encoding }

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = Преобразование отражения (RTI)
label-rti-basis = Базис
label-rti-order = Порядок
label-rti-terms = Коэффициенты
label-rti-colour = Представление цвета
label-rti-planes = Плоскости
label-rti-scale = Масштаб
label-rti-bias = Смещение

## Point clouds

group-points = Облако точек
label-points = Точки
points-subsampled = { $loaded } из { $total }
label-point-format = Формат точек
label-crs = Система координат
label-attributes = Атрибуты
points-channel-rgb = RGB
points-channel-intensity = Интенсивность
points-channel-classification = Классификация
points-channel-returns = Отражения
label-classes = Классы
label-scans = Сканы
point-class-0 = Классификация не выполнялась
point-class-1 = Не классифицировано
point-class-2 = Земля
point-class-3 = Низкая растительность
point-class-4 = Средняя растительность
point-class-5 = Высокая растительность
point-class-6 = Здание
point-class-7 = Низкая точка (шум)
point-class-8 = Ключевая точка модели
point-class-9 = Вода
point-class-10 = Железная дорога
point-class-11 = Дорожное покрытие
point-class-12 = Перекрытие
point-class-13 = Грозозащитный трос
point-class-14 = Фазный провод
point-class-15 = Опора ЛЭП
point-class-16 = Соединитель проводов
point-class-17 = Мостовое полотно
point-class-18 = Высокая точка (шум)
point-class-19 = Надземная конструкция
point-class-20 = Игнорируемая земля
point-class-21 = Снег
point-class-22 = Исключение по времени
point-class-other = Класс { $class }

## Gaussian splats

group-splats = Гауссианы (Gaussian splats)
label-splats = Гауссианы
splats-shown-of = { $shown } из { $total }
label-splat-harmonics = Цвет, зависящий от ракурса
splats-harmonics-none = Нет
splats-format-antialiased = { $format }, обучено со сглаживанием

## Warnings

warn-not-diagnostic = Не предназначено для диагностики. Specular — универсальное средство просмотра изображений, а не медицинское изделие: отображение не откалибровано для диагностики.
warn-gps = В файле записано место съёмки. Если его не следует раскрывать, удалите эти сведения перед отправкой файла.
warn-null-island = Координаты GPS в точности равны 0°, 0°. Вероятно, камера не определила положение, и место съёмки указано неверно.
warn-date-future = Дата съёмки относится к будущему. Вероятно, часы камеры были установлены неправильно.
warn-icc-damaged = Встроенный цветовой профиль повреждён, прочитать его не удалось.
warn-metadata-failed = Не удалось прочитать метаданные из-за ошибки Specular. Само изображение не повреждено.
warn-orientation-conflict = Ориентация в EXIF и XMP различается (EXIF: { $exif }, XMP: { $xmp }). Используется значение EXIF.
warn-exif-damaged = Не удалось прочитать часть данных EXIF ({ $error }), остальные данные показаны.
warn-xmp-damaged = Метаданные XMP имеют неправильный формат ({ $error }), прочитать удалось только их часть.

## About box

geonames-attribution = Названия мест: GeoNames (www.geonames.org), лицензия Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/). Автономный поиск выполняется с помощью пакета reverse_geocoder, автор Grant Miner (MIT или Apache-2.0). Данные преобразованы в список городов и предоставляются «как есть», без каких-либо гарантий.

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] Изображение в полном разрешении
    [1] Изображение в уменьшенном разрешении
    [2] Одна страница многостраничного изображения
    [4] Маска прозрачности
   *[other] Другое
}
predictor = { $value ->
    [1] Нет
    [2] Горизонтальная разность
    [3] Разность с плавающей запятой
   *[other] Другое
}
extra-samples = { $value ->
    [0] Не указано
    [1] Предварительно умноженный альфа-канал
    [2] Прямой альфа-канал
   *[other] Другое
}
sample-format = { $value ->
    [1] Целое число без знака
    [2] Целое число со знаком
    [3] Число с плавающей запятой
    [4] Не определено
   *[other] Другое
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = Геопространственные данные
label-geo-crs = Система координат
label-geo-datum = Геодезический датум
label-geo-projection = Проекция
label-geo-unit = Единицы
label-geo-bounds = Границы
label-geo-lonlat-bounds = Долгота и широта
label-geo-pixel-size = Размер пикселя
label-geo-overviews = Обзорные изображения
label-geo-nodata = Значение NoData
label-geo-raster-type = Тип растра
label-geo-vertical = Система высот
label-geo-citation = Описание источника
label-geo-features = Объекты
label-geo-vertices = Вершины
label-geo-layer = Слой
label-geo-layers = Слои
label-geo-tiles = Тайлы
label-geo-encoding = Кодировка текста
label-geo-warnings = Проблемы
label-geo-sidecars = Сопутствующие файлы
geo-projection-unsupported = { $method } (координаты не поддерживаются)
label-geo-to-wgs84 = Приведение к WGS 84
geo-to-wgs84-same = Не требуется
geo-to-wgs84-helmert = Преобразование датума (Гельмерт)
geo-to-wgs84-by-area = Преобразование датума (Гельмерт, выбрано по территории)
geo-to-wgs84-unknown = Неизвестно: координаты в собственном датуме файла
geo-crs-epsg = { $name } (EPSG:{ $code })
geo-crs-unknown = Не указана
geo-bounds = от { $x0 }, { $y0 } до { $x1 }, { $y1 }
geo-lonlat-bounds = долгота от { $west }° до { $east }°, широта от { $south }° до { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n ->
    [one] { $n } обзорное изображение: { $sizes }
    [few] { $n } обзорных изображения: { $sizes }
    [many] { $n } обзорных изображений: { $sizes }
   *[other] { $n } обзорного изображения: { $sizes }
}
geo-pixel-is-point = Пиксели соответствуют точкам
geo-layer = { $features ->
    [one] { $features } объект
    [few] { $features } объекта
    [many] { $features } объектов
   *[other] { $features } объекта
}, { $fields ->
    [one] { $fields } поле
    [few] { $fields } поля
    [many] { $fields } полей
   *[other] { $fields } поля
}
geo-tiles = { $table }, уровень масштаба { $zoom }, { $tiles ->
    [one] { $tiles } тайл
    [few] { $tiles } тайла
    [many] { $tiles } тайлов
   *[other] { $tiles } тайла
}
fields-geo-geokeys = Ключи GeoTIFF
fields-geo-gdal = Метаданные GDAL
fields-geo-wkt = Система координат (WKT)
fields-geo-projjson = Система координат (PROJJSON)
fields-geo-tileset = Набор тайлов
label-geo-attribution = Источник данных
fields-geo-header = Заголовок
label-gifti-version = Версия GIFTI
label-gifti-role = Содержимое
gifti-role-surface = Поверхность
gifti-role-labels = Метки вершин
gifti-role-data = Значения вершин
label-gifti-arrays = Массивы данных
label-gifti-encoding = Кодирование
label-gifti-vertices = Вершины
label-gifti-triangles = Треугольники
label-gifti-structure = Структура
label-gifti-geometry = Геометрический тип
label-gifti-transform = Координаты
gifti-transform = { $from } (преобразование в { $to } не требуется)
gifti-transform-applied = { $from } → { $to } (применено)
label-gifti-surface = Показано на поверхности
label-gifti-array = Массив
label-gifti-intent = Назначение
label-gifti-data-type = Тип данных
label-gifti-labels = Таблица меток
label-cifti-version = Версия CIFTI
label-cifti-intent = Назначение
label-cifti-matrix = Матрица
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = Карты
cifti-maps-scalars = { $count ->
        [one] { $count } скалярная карта
        [few] { $count } скалярные карты
        [many] { $count } скалярных карт
       *[other] { $count } скалярной карты
    }
cifti-maps-labels = { $count ->
        [one] { $count } карта меток
        [few] { $count } карты меток
        [many] { $count } карт меток
       *[other] { $count } карты меток
    }
cifti-maps-series = { $count ->
        [one] { $count } временная точка
        [few] { $count } временные точки
        [many] { $count } временных точек
       *[other] { $count } временной точки
    }
cifti-maps-parcels = { $count ->
        [one] { $count } парцелла
        [few] { $count } парцеллы
        [many] { $count } парцелл
       *[other] { $count } парцеллы
    }
cifti-maps-other = { $count }
label-cifti-dense = Связность
cifti-dense = { $seeds ->
        [one] { $seeds } начальная точка
        [few] { $seeds } начальные точки
        [many] { $seeds } начальных точек
       *[other] { $seeds } начальной точки
    }, для каждой считывается { $size }
label-cifti-series = Временной ряд
cifti-series = от { $start }, шаг { $step } ({ $unit })
label-cifti-models = Модели мозга
label-cifti-parcels = Парцеллы
label-cifti-structures = Структуры
label-cifti-voxels = Подкорковые воксели
label-cifti-surface = Поверхность
cifti-surface-found = { $structure }: { $vertices ->
        [one] { $vertices } вершина
        [few] { $vertices } вершины
        [many] { $vertices } вершин
       *[other] { $vertices } вершины
    }, { $file }
cifti-surface-missing = { $structure }: требуется поверхность с { $vertices ->
        [one] { $vertices } вершиной
        [few] { $vertices } вершинами
        [many] { $vertices } вершинами
       *[other] { $vertices } вершины
    } (рядом с файлом не найдена)
label-cifti-shown = Способ отображения
cifti-shown-surfaces = Раскрашенные поверхности
cifti-shown-voxels = Объём подкорковых вокселей
cifti-shown-connectivity = Связность выбранной начальной точки
label-cifti-left-out = Пропущенные карты
label-tract-format = Формат
label-tract-streamlines = Волокна
tract-streamlines-shown = { $count } (показано { $shown })
label-tract-points = Точки
label-tract-mean-length = Средняя длина
tract-mm = { $value } мм
label-tract-scalars = Скалярные значения точек
label-tract-properties = Свойства волокон
label-tract-grid = Сетка
label-tract-voxel-size = Размер вокселя
label-tract-voxel-order = Порядок вокселей
label-tract-space = Координаты
tract-space-vox-to-ras = По матрице «воксель — RAS»
tract-space-voxel-order = По порядку вокселей (без матрицы «воксель — RAS»)
tract-space-scanner = Пространство сканера
label-tract-step = Размер шага

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = Заголовок файла
label-header-created = Дата создания
label-header-creator = Создатель
label-header-copyright = Авторские права
label-header-project = Проект
label-header-comment = Комментарий
label-header-device = Устройство
label-header-timecode = Тайм-код
label-header-edge-code = Краевой код
label-header-frame-rate = Частота кадров
label-header-frame = Кадр
label-header-film = Плёнка
label-header-transfer = Передаточная функция
label-header-colorimetric = Колориметрия
label-header-window = Окно
label-header-resolution = Разрешение
label-header-compression = Сжатие
label-header-profile = Профиль
label-header-level = Уровень
label-header-decomposition = Уровни вейвлет-разложения
label-header-colour-transform = Преобразование цвета
label-header-artboards = Монтажные области
label-header-not-drawn = Не отображается
label-header-approximated = Отображается приблизительно
label-header-encoding = Кодировка
label-header-lines = Строки
label-header-line-ends = Концы строк
label-header-words = Число слов
label-header-pages = Число страниц
label-header-pictures = Изображения
label-header-pictures-not-shown = Непоказанные изображения
label-header-tables = Таблицы
label-header-rows = Строки таблицы
label-header-columns = Столбцы
label-header-delimiter = Разделитель
label-header-column-names = Названия столбцов
label-header-cues = Субтитры
label-header-cue-span = Время субтитров

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = Шрифт
label-font-family = Семейство
label-font-style = Стиль
label-font-face = Шрифт в коллекции
font-face-of = { $index } из { $count }
label-font-version = Версия
label-font-designer = Дизайнер
label-font-manufacturer = Изготовитель
label-font-glyphs = Глифы
label-font-outlines = Контуры
font-outlines-truetype = TrueType (квадратичные)
font-outlines-cff = PostScript (CFF, кубические)
font-outlines-cff2 = PostScript (CFF2, кубические)
font-outlines-bitmap = Только растровые
font-outlines-none = Нет
label-font-embedding = Внедрение
font-embedding-installable = Можно внедрять и устанавливать.
font-embedding-restricted = Внедрять нельзя.
font-embedding-preview-print = Можно внедрять только для просмотра и печати.
font-embedding-editable = Можно внедрять в редактируемые документы.
font-embedding-no-subsetting = Только целиком, без выделения подмножества.
font-embedding-bitmap-only = Только в растровом виде.
label-font-axes = Оси вариаций
font-axis = { $name } { $min }–{ $max } ({ $default })
label-font-instances = Именованные стили
label-font-colour = Цветные глифы
font-colour-colr0 = Слои COLR
font-colour-colr1 = Градиенты COLR v1
font-colour-sbix = Растровые (sbix)
font-colour-cbdt = Растровые (CBDT)
font-colour-svg = SVG
label-font-weight = Толщина
label-font-units-per-em = Единиц на em
label-font-tables = Таблицы
label-font-licence = Лицензия
label-font-licence-url = URL-адрес лицензии
label-font-copyright = Авторские права
label-font-trademark = Товарный знак

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = Документ
label-document-kind = Тип
document-kind-word = Документ Word
document-kind-excel = Книга Excel
document-kind-powerpoint = Презентация PowerPoint
document-kind-pages = Документ Pages
document-kind-numbers = Таблица Numbers
document-kind-keynote = Презентация Keynote
document-kind-odf-text = Текст OpenDocument
document-kind-odf-spreadsheet = Электронная таблица OpenDocument
document-kind-odf-presentation = Презентация OpenDocument
document-kind-odf-graphics = Рисунок OpenDocument
document-kind-odf-other = Файл OpenDocument
document-kind-playlist = Список воспроизведения
label-playlist-items = Элементы
document-template = шаблон
document-macros = с макросами
document-legacy = формат Office 97–2003
label-document-preview = Предварительный просмотр
document-preview-image = Изображение { $format }
document-preview-none = В файле отсутствует
label-document-subject = Тема
label-document-author = Автор
label-document-description = Описание
label-document-category = Категория
label-document-last-saved-by = Кем сохранён
label-document-created = Дата создания
label-document-modified = Дата изменения
label-document-printed = Дата последней печати
label-document-pages = Число страниц
label-document-slides = Слайды
label-document-hidden-slides = Скрытые слайды
label-document-notes = Страницы заметок
label-document-sheets = Листы
label-document-words = Число слов
label-document-characters = Число знаков
label-document-paragraphs = Число абзацев
label-document-lines = Число строк
label-document-editing-time = Общее время правки
document-minutes = { $minutes } мин
label-document-revision = Номер редакции
label-document-application = Сохранено в программе
label-document-company = Организация
label-document-template = Шаблон

## Books (EPUB)

group-book = Книга
label-book-authors = Авторы
label-book-publisher = Издательство
label-book-date = Дата издания
label-book-language = Язык
label-book-pages = Число страниц
label-book-contents = Пункты оглавления
label-book-layout = Макет
book-layout-reflowable = Перестраиваемый
book-layout-fixed = Фиксированный
book-right-to-left = справа налево
label-book-version = Формат
book-version = EPUB { $version }
label-book-fonts = Встроенные шрифты
book-fonts-obfuscated = { $count } (с обфускацией: { $obfuscated })
label-book-subjects = Темы
label-book-identifier = Идентификатор
label-book-rights = Права

unit-symbol-mm = мм
unit-symbol-cm = см
unit-symbol-m = м
unit-symbol-km = км
unit-symbol-mm2 = мм²
unit-symbol-cm2 = см²
unit-symbol-m2 = м²
unit-symbol-km2 = км²
unit-symbol-ha = га
unit-symbol-ft = ft
unit-symbol-ft2 = ft²
unit-symbol-mi = mi
unit-symbol-mi2 = mi²
unit-symbol-ac = ac
