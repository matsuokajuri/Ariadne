## Summary group titles

group-camera = कैमरा
group-exposure = एक्सपोज़र
group-lens = लेंस
group-date = दिनांक और समय
group-location = स्थान
group-drone = ड्रोन
label-gimbal = गिंबल
label-flight = विमान
label-relative-altitude = टेक-ऑफ़ से ऊँचाई
drone-attitude = यॉ { $yaw }, पिच { $pitch }, रोल { $roll }
label-thermal-data = तापमान
drone-thermal-refused = नहीं दिखाया गया: DJI का SDK लाइसेंस इसकी अनुमति नहीं देता
drone-thermal-refused-detail = DJI के तापमान पढ़ने के लिए DJI का Thermal SDK आवश्यक है, जिसका लाइसेंस केवल आपके स्वयं बनाए गए प्रोग्राम पर लागू होता है। छवि और उसका मेटाडेटा दिखाया गया है।
group-image = छवि
group-file = फ़ाइल
group-rights = अधिकार और विवरण
group-credentials = कॉन्टेंट क्रेडेंशियल
group-medical = चिकित्सा छवि
group-inspection = घटक और निरीक्षण
group-nde-image = निरीक्षण छवि (DICONDE)
group-industrial-image = निरीक्षण छवि
group-science = वैज्ञानिक छवि
group-em = इलेक्ट्रॉन माइक्रोस्कोपी
group-spm = स्कैनिंग प्रोब माइक्रोस्कोपी
group-slide = स्लाइड
group-microscopy = माइक्रोस्कोपी
group-diffraction = विवर्तन
group-surface = सतह स्थलाकृति
group-ebsd = इलेक्ट्रॉन पश्च-प्रकीर्णन विवर्तन
group-seismic = भूकंपीय डेटा
group-asdf = ASDF
group-root = ROOT
group-casa = CASA छवि
group-gifti = GIFTI
group-cifti = CIFTI
group-tractography = ट्रैक्टोग्राफ़ी
group-annotations = एनोटेशन
group-mass-spec = मास स्पेक्ट्रोमेट्री इमेजिंग
group-thermal = थर्मल छवि
group-cytometry = फ़्लो साइटोमेट्री
group-spectroscopy = स्पेक्ट्रोस्कोपी
group-ugrid = असंरचित मेश
group-drawing = ड्रॉइंग
group-volume = वॉल्यूम

## Summary item labels

label-camera = कैमरा
label-software = सॉफ़्टवेयर
label-application = ऐप्लिकेशन
label-shutter = शटर गति
label-aperture = अपर्चर
label-iso = ISO
label-focal-length = फ़ोकल लंबाई
label-exposure-bias = एक्सपोज़र कंपनसेशन
label-program = मोड
label-metering = मीटरिंग
label-white-balance = व्हाइट बैलेंस
label-flash = फ़्लैश
label-lens = लेंस
label-lens-make = लेंस निर्माता
label-lens-range = लेंस रेंज
label-focus-mode = फ़ोकस मोड
label-stabilisation = इमेज स्टेबिलाइज़ेशन
label-taken = लिए जाने का दिनांक
label-digitised = डिजिटलीकरण का दिनांक
label-edited = अंतिम संपादन
label-place = स्थान
label-coordinates = निर्देशांक
label-altitude = ऊँचाई
label-direction = दिशा
label-accuracy = सटीकता
label-gps-time = GPS समय
label-dimensions = आयाम
label-encoding = एन्कोडिंग
label-motion = मोशन
motion-kind-motion-photo = मोशन फ़ोटो
motion-kind-micro-video = मोशन फ़ोटो (MicroVideo)
motion-kind-samsung = Samsung मोशन फ़ोटो
motion-kind-live-photo = लाइव फ़ोटो
motion-duration = { $seconds } s
label-colour-profile = रंग प्रोफ़ाइल
label-orientation = अभिविन्यास
label-file-name = नाम
label-folder = फ़ोल्डर
label-file-size = आकार
label-format = फ़ॉर्मेट
label-modified = संशोधन का दिनांक
label-title = शीर्षक
label-description = विवरण
label-creator = निर्माता
label-copyright = कॉपीराइट
label-keywords = कीवर्ड
label-rating = रेटिंग
label-colour-label = लेबल
label-credentials = कॉन्टेंट क्रेडेंशियल

## "All fields" group titles (tag names themselves stay as in the standards)

fields-ifd0 = IFD0 (मुख्य छवि)
fields-exif = Exif
fields-gps = GPS
fields-interop = इंटरऑपरेबिलिटी
fields-ifd1 = IFD1 (थंबनेल)
fields-icc = ICC प्रोफ़ाइल हेडर
fields-xmp = XMP: { $namespace } ({ $prefix })
xmp-namespace = { $prefix ->
    [dc] Dublin Core
    [xmp] मूल
    [xmpRights] अधिकार
    [xmpMM] मीडिया प्रबंधन
    [xmpDM] डायनामिक मीडिया
    [tiff] TIFF
    [exif] Exif
    [exifEX] Exif 2.3+
    [aux] कैमरा एक्सेसरी
    [photoshop] Photoshop
    [crs] Camera Raw सेटिंग्स
    [lr] Lightroom
    [Iptc4xmpCore] IPTC Core
    [Iptc4xmpExt] IPTC Extension
    [plus] PLUS लाइसेंसिंग
    [GPano] फ़ोटो स्फ़ीयर
    [GCamera] Google कैमरा
    [hdrgm] HDR गेन मैप
    [mwg-rs] क्षेत्र
    [pdf] PDF
    [stEvt] संसाधन इवेंट
    [stRef] संसाधन संदर्भ
   *[other] अन्य
}
unknown-tag = अज्ञात टैग { $number } ({ $context })
blob-bytes = { $num ->
    [one] ({ $num } बाइट)
   *[other] ({ $num } बाइट)
}
maker-note-bytes = ({ $num ->
        [one] { $num } बाइट
       *[other] { $num } बाइट
    }, निर्माता नोट, डिकोड नहीं किया गया)
more-values = { $shown }, … ({ $total ->
        [one] { $total } मान
       *[other] { $total } मान
    })

## Generic glue

list-separator = {", "}
one-line-separator = {" · "}

## Exposure

exposure-time-fraction = 1/{ $denominator } s
exposure-time-seconds = { $seconds } s
aperture-value = f/{ $f }
iso-value = ISO { $iso }
focal-length-value = { $mm } mm
focal-length-with-equiv = { $mm } mm ({ $equiv } mm समतुल्य)
focal-length-equiv-only = { $equiv } mm समतुल्य
exposure-bias-value = { $sign ->
    [plus] +{ $ev } EV
    [minus] −{ $ev } EV
   *[zero] 0 EV
}
exposure-program = { $value ->
    [1] मैन्युअल
    [2] प्रोग्राम (स्वचालित)
    [3] अपर्चर प्राथमिकता
    [4] शटर प्राथमिकता
    [5] क्रिएटिव (डेप्थ ऑफ़ फ़ील्ड)
    [6] एक्शन (तेज़ शटर)
    [7] पोर्ट्रेट
    [8] लैंडस्केप
   *[other] अज्ञात
}
metering-mode = { $value ->
    [1] औसत
    [2] केंद्र-भारित औसत
    [3] स्पॉट
    [4] मल्टी-स्पॉट
    [5] मैट्रिक्स (मूल्यांकनात्मक)
    [6] आंशिक
   *[other] अन्य
}
canon-focus-mode = { $value ->
    [0] वन-शॉट AF
    [1] AI सर्वो AF
    [2] AI फ़ोकस AF
    [3] मैन्युअल फ़ोकस
    [4] एकल
    [5] निरंतर
    [6] मैन्युअल फ़ोकस
    [16] पैन फ़ोकस
    [256] वन-शॉट AF (लाइव व्यू)
    [257] AI सर्वो AF (लाइव व्यू)
    [258] AI फ़ोकस AF (लाइव व्यू)
    [512] मूवी स्नैप फ़ोकस
    [519] मूवी सर्वो AF
   *[other] अन्य
}
canon-stabilisation = { $value ->
    [0] बंद
    [1] चालू
    [2] केवल शूटिंग के समय
    [3] पैनिंग
    [4] डायनामिक
    [256] बंद
    [257] चालू
    [258] केवल शूटिंग के समय
    [259] पैनिंग
    [260] डायनामिक
   *[other] अन्य
}
panasonic-focus-mode = { $value ->
    [1] स्वचालित
    [2] मैन्युअल फ़ोकस
    [4] स्वचालित (फ़ोकस बटन)
    [5] स्वचालित (निरंतर)
    [6] AF-S
    [7] AF-C
    [8] AF-F
   *[other] अन्य
}
panasonic-stabilisation = { $value ->
    [2] चालू (ऑप्टिकल)
    [3] बंद
    [4] चालू (मोड 2)
    [5] चालू (ऑप्टिकल, पैनिंग)
    [6] चालू (केवल बॉडी)
    [7] चालू (केवल बॉडी, पैनिंग)
    [9] Dual IS
    [10] Dual IS (पैनिंग)
    [11] Dual IS 2
    [12] Dual IS 2 (पैनिंग)
   *[other] अन्य
}
label-comment = टिप्पणी
fields-tags = { $kind } टैग
group-picture = पिक्चर सेटिंग्स
fields-fujifilm = Fujifilm निर्माता नोट
label-film-simulation = फ़िल्म सिमुलेशन
label-dynamic-range = डायनामिक रेंज
label-highlight-tone = हाइलाइट
label-shadow-tone = शैडो
label-colour-setting = रंग
label-sharpness = शार्पनेस
label-noise-reduction = नॉइज़ रिडक्शन
label-clarity = क्लैरिटी
label-grain-effect = ग्रेन प्रभाव
label-colour-chrome = कलर क्रोम
label-colour-chrome-blue = कलर क्रोम ब्लू
label-shutter-type = शटर प्रकार
label-drive-mode = ड्राइव मोड
fuji-step = { $sign ->
    [plus] +{ $n }
    [minus] −{ $n }
   *[zero] 0
}
fuji-film-mode = { $value ->
    [0] Provia (मानक)
    [256] स्टूडियो पोर्ट्रेट
    [272] स्टूडियो पोर्ट्रेट (अधिक संतृप्ति)
    [288] Astia (सॉफ़्ट)
    [304] स्टूडियो पोर्ट्रेट (अधिक शार्प)
    [512] Velvia (चटकीला)
    [768] स्टूडियो पोर्ट्रेट Ex
    [1024] Velvia
    [1280] Pro Neg. Std
    [1281] Pro Neg. Hi
    [1536] Classic Chrome
    [1792] Eterna
    [2048] Classic Neg.
    [2304] Eterna Bleach Bypass
    [2560] Nostalgic Neg.
    [2816] Reala Ace
   *[other] अन्य
}
fuji-monochrome = { $value ->
    [768] मोनोक्रोम
    [769] मोनोक्रोम, लाल फ़िल्टर
    [770] मोनोक्रोम, पीला फ़िल्टर
    [771] मोनोक्रोम, हरा फ़िल्टर
    [784] सेपिया
    [1280] Acros
    [1281] Acros, लाल फ़िल्टर
    [1282] Acros, पीला फ़िल्टर
    [1283] Acros, हरा फ़िल्टर
   *[other] मोनोक्रोम
}
fuji-white-balance = { $value ->
    [0] स्वचालित
    [1] स्वचालित (सफ़ेद को प्राथमिकता)
    [2] स्वचालित (परिवेश को प्राथमिकता)
    [256] दिन का प्रकाश
    [512] बादल
    [768] डेलाइट फ़्लोरेसेंट
    [769] डे व्हाइट फ़्लोरेसेंट
    [770] व्हाइट फ़्लोरेसेंट
    [771] वॉर्म व्हाइट फ़्लोरेसेंट
    [772] लिविंग रूम वॉर्म व्हाइट फ़्लोरेसेंट
    [1024] इनकैंडेसेंट
    [1280] फ़्लैश
    [1536] जल के भीतर
    [3840] कस्टम 1
    [3841] कस्टम 2
    [3842] कस्टम 3
    [3843] कस्टम 4
    [3844] कस्टम 5
    [4080] रंग तापमान
   *[other] अन्य
}
fuji-white-balance-kelvin = { $kelvin } K
fuji-dynamic-range = DR{ $percent }
fuji-dynamic-range-auto = स्वचालित (DR{ $percent })
fuji-dynamic-range-setting = { $value ->
    [0] स्वचालित
    [256] मानक (DR100)
    [512] वाइड 1 (DR230)
    [513] वाइड 2 (DR400)
   *[other] अन्य
}
fuji-effect = { $value ->
    [0] बंद
    [32] हल्का
    [64] तीव्र
   *[other] अन्य
}
fuji-grain-size = { $value ->
    [16] छोटा
    [32] बड़ा
   *[other] अन्य
}
fuji-grain = { $strength }, { $size }
fuji-shutter-type = { $value ->
    [0] मैकेनिकल
    [1] इलेक्ट्रॉनिक
    [2] इलेक्ट्रॉनिक (लंबे एक्सपोज़र)
    [3] इलेक्ट्रॉनिक फ़्रंट कर्टन
   *[other] अन्य
}
fuji-drive-mode = { $value ->
    [0] एकल फ़्रेम
    [1] निरंतर, कम गति
    [2] निरंतर, उच्च गति
   *[other] अन्य
}
fuji-focus-mode = { $value ->
    [0] मैन्युअल
    [1] AF-S
    [2] AF-C
    [100] स्वचालित
    [101] मैन्युअल
   *[other] अन्य
}
fuji-stabilisation = { $kind } ({ $mode })
fuji-stabilisation-kind = { $value ->
    [0] कोई नहीं
    [1] ऑप्टिकल
    [2] सेंसर शिफ़्ट
    [3] लेंस
    [258] सेंसर शिफ़्ट और डिजिटल
    [512] डिजिटल
   *[other] अन्य
}
fuji-stabilisation-mode = { $value ->
    [0] बंद
    [1] चालू, निरंतर
    [2] चालू, शूटिंग के समय
   *[other] अन्य
}
light-source = { $value ->
    [1] दिन का प्रकाश
    [2] फ़्लोरेसेंट
    [3] टंगस्टन
    [4] फ़्लैश
    [9] साफ़ मौसम
    [10] बादल
    [11] छाया
    [12] डेलाइट फ़्लोरेसेंट
    [13] डे व्हाइट फ़्लोरेसेंट
    [14] कूल व्हाइट फ़्लोरेसेंट
    [15] व्हाइट फ़्लोरेसेंट
    [16] वॉर्म व्हाइट फ़्लोरेसेंट
    [17] मानक प्रकाश A
    [18] मानक प्रकाश B
    [19] मानक प्रकाश C
    [20] D55
    [21] D65
    [22] D75
    [23] D50
    [24] स्टूडियो टंगस्टन
   *[other] अन्य
}
white-balance-auto = स्वचालित
white-balance-manual = मैन्युअल
white-balance-manual-with-light = मैन्युअल ({ $light })
flash-none = फ़्लैश सुविधा नहीं
flash-fired = फ़्लैश चला
flash-not-fired = फ़्लैश नहीं चला
flash-forced-on = बलपूर्वक चालू
flash-forced-off = बलपूर्वक बंद
flash-auto = स्वचालित मोड
flash-return-not-detected = परावर्तित प्रकाश नहीं मिला
flash-return-detected = परावर्तित प्रकाश मिला
flash-red-eye = रेड-आई रिडक्शन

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
detail-zone-from-gps = समय क्षेत्र GPS घड़ी से निर्धारित किया गया

## Location

coordinates = { $lat }° { $latRef ->
    [south] दक्षिण
   *[north] उत्तर
}, { $lon }° { $lonRef ->
    [west] पश्चिम
   *[east] पूर्व
}
altitude = { $ref ->
    [above] समुद्र तल से { $m } m ऊपर
    [below] समुद्र तल से { $m } m नीचे
   *[sea] समुद्र तल पर
}
compass-point = { $point ->
    [n] उत्तर
    [nne] उत्तर-उत्तर-पूर्व
    [ne] उत्तर-पूर्व
    [ene] पूर्व-उत्तर-पूर्व
    [e] पूर्व
    [ese] पूर्व-दक्षिण-पूर्व
    [se] दक्षिण-पूर्व
    [sse] दक्षिण-दक्षिण-पूर्व
    [s] दक्षिण
    [ssw] दक्षिण-दक्षिण-पश्चिम
    [sw] दक्षिण-पश्चिम
    [wsw] पश्चिम-दक्षिण-पश्चिम
    [w] पश्चिम
    [wnw] पश्चिम-उत्तर-पश्चिम
    [nw] उत्तर-पश्चिम
   *[nnw] उत्तर-उत्तर-पश्चिम
}
facing = { $point } की ओर ({ $degrees }°)
detail-true-north = भौगोलिक उत्तर के सापेक्ष
detail-magnetic-north = चुंबकीय उत्तर के सापेक्ष
accuracy = ±{ $m } m
distance-km = { $km } km
place = { $city }, { $country }
place-city-only = { $city }
place-near = { $place } के पास
place-detail = { $areas } · { $city } से { $distance }
place-detail-distance = { $city } से { $distance }

## Image

dimensions = { $width } × { $height }
dimensions-megapixels = { $width } × { $height } ({ $mp } MP)
encoding-bit-depth = { $bits } बिट
encoding-progressive = { $format }, प्रोग्रेसिव
encoding-baseline = { $format }, बेसलाइन
encoding-hierarchical = { $format }, पदानुक्रमिक
encoding-alpha = { $format }, { $alpha ->
    [premultiplied] पूर्व-गुणित अल्फ़ा सहित
    [transparency] पारदर्शिता सहित
   *[alpha] अल्फ़ा सहित
}
colour-model = { $model ->
    [YCbCr] YCbCr
    [RGB] RGB
    [Greyscale] ग्रेस्केल
    [CMYK] CMYK
    [YCCK] YCCK
    [Lab] L*a*b*
    [Palette] अनुक्रमित रंग
    [Multichannel] मल्टीचैनल
    [Duotone] डुओटोन
    [YCgCo] YCgCo
    [XYB] XYB
    [YC] ल्यूमिनेंस/क्रोमा (YC)
    [Bayer] Bayer रॉ
    [X-Trans] X-Trans रॉ
    [CFA] रंग फ़िल्टर ऐरे रॉ
    [LinearRaw] रैखिक रॉ
    [RGBE] RGBE (साझा घातांक)
    [XYZE] XYZE (साझा घातांक)
    [R] एकल चैनल (R)
    [RG] दो चैनल (RG)
   *[other] { $model }
}
adobe-rgb-from-exif = Adobe RGB (EXIF टैग से; कोई एम्बेडेड प्रोफ़ाइल नहीं)
orientation = { $value ->
    [1] सीधा (घुमाने की आवश्यकता नहीं)
    [2] क्षैतिज रूप से प्रतिबिंबित (लागू)
    [3] 180° घुमाया गया (लागू)
    [4] ऊर्ध्वाधर रूप से प्रतिबिंबित (लागू)
    [5] क्षैतिज रूप से प्रतिबिंबित और 90° वामावर्त घुमाया गया (लागू)
    [6] 90° दक्षिणावर्त घुमाया गया (लागू)
    [7] क्षैतिज रूप से प्रतिबिंबित और 90° दक्षिणावर्त घुमाया गया (लागू)
    [8] 90° वामावर्त घुमाया गया (लागू)
   *[other] अज्ञात ({ $value })
}
orientation-short = { $value ->
    [1] सीधा
    [2] क्षैतिज रूप से प्रतिबिंबित
    [3] 180° घुमाया गया
    [4] ऊर्ध्वाधर रूप से प्रतिबिंबित
    [5] क्षैतिज रूप से प्रतिबिंबित और 90° वामावर्त घुमाया गया
    [6] 90° दक्षिणावर्त घुमाया गया
    [7] क्षैतिज रूप से प्रतिबिंबित और 90° दक्षिणावर्त घुमाया गया
    [8] 90° वामावर्त घुमाया गया
   *[other] मान { $value }
}

## File

file-size-bytes = { $num ->
    [one] { $num } बाइट
   *[other] { $num } बाइट
}
file-size-unit = { $num } { $unit ->
    [kb] KB
    [mb] MB
    [gb] GB
    [tb] TB
   *[pb] PB
}

## Rights

rating-rejected = अस्वीकृत
rating-stars = { $stars } (5 में से { $n })

## Content credentials

c2pa-present = मौजूद (सत्यापित नहीं)
c2pa-detail = इस फ़ाइल में C2PA मैनिफ़ेस्ट है; इसके हस्ताक्षर की जाँच नहीं की गई है।

## ICC header values

icc-class = { $class ->
    [scnr] इनपुट डिवाइस
    [mntr] डिस्प्ले डिवाइस
    [prtr] आउटपुट डिवाइस
    [link] डिवाइस लिंक
    [spac] कलर स्पेस
    [abst] अमूर्त
    [nmcl] नामित रंग
   *[other] अज्ञात
}
icc-intent = { $intent ->
    [0] अवधारणात्मक
    [1] सापेक्ष वर्णमितीय
    [2] संतृप्ति
    [3] निरपेक्ष वर्णमितीय
   *[other] अज्ञात
}
icc-platform = { $platform ->
    [APPL] Apple
    [MSFT] Microsoft
    [SGI] Silicon Graphics
    [SUNW] Sun Microsystems
    [none] निर्दिष्ट नहीं
   *[other] अज्ञात
}
icc-coded = { $name } ({ $code })

## Medical images (DICOM)

label-modality = मोडैलिटी
label-body-part = शरीर का भाग
label-study = अध्ययन
label-series = सीरीज़
label-slice-thickness = स्लाइस की मोटाई
label-pixel-spacing = पिक्सेल अंतराल
label-imager-pixel-spacing = डिटेक्टर पिक्सेल अंतराल
label-frames = फ़्रेम
label-transfer-syntax = ट्रांसफ़र सिंटैक्स
label-document = दस्तावेज़
label-document-type = दस्तावेज़ प्रकार
medical-spacing = { $row } × { $column } mm
medical-mm = { $mm } mm
medical-lossy = { $name } (हानिपूर्ण संपीड़न)
detail-pixel-spacing = रोगी में पिक्सेल केंद्रों के बीच की दूरी (पंक्तियाँ × स्तंभ)।
detail-pixel-spacing-object = वस्तु में पिक्सेल केंद्रों के बीच की दूरी (पंक्तियाँ × स्तंभ)।
detail-imager-pixel-spacing = डिटेक्टर पर मापा गया, आवर्धन के लिए संशोधित नहीं: रोगी में दूरियाँ सामान्यतः कम होती हैं।

## Industrial inspection (DICONDE)

label-nde-component-shape = घटक की आकृति
label-nde-component-manufacturer = घटक का निर्माता
label-nde-material = सामग्री
label-nde-thickness = सामग्री की मोटाई
label-nde-pipe-diameter = पाइप का व्यास
label-nde-source = स्रोत
label-nde-environment = परिवेश
label-nde-iqi = छवि गुणवत्ता संकेतक
label-nde-indications = दोष संकेत
label-nde-standard = मानक

## Research volumes (NIfTI, Analyze, NRRD, MetaImage)

label-voxel-size = वोक्सेल आकार
label-data-type = डेटा प्रकार
label-time-points = समय बिंदु
label-orientation-source = अभिविन्यास का स्रोत
label-intent = मानों का अर्थ
label-compression = संपीड़न
volume-voxel-size = { $x } × { $y } × { $z } mm
volume-orient-sform = NIfTI sform
volume-orient-qform = NIfTI qform
volume-orient-analyze = Analyze हेडर (विश्वसनीय नहीं)
volume-orient-space = NRRD स्पेस दिशाएँ
volume-orient-transform = MetaImage रूपांतरण
volume-orient-spacings = केवल वोक्सेल अंतराल
volume-orient-none = निर्दिष्ट नहीं
volume-orient-vox2ras = FreeSurfer vox2ras
volume-orient-mgh-default = FreeSurfer डिफ़ॉल्ट (विश्वसनीय नहीं)
volume-orient-minc = MINC दिशा कोज्याएँ
volume-orient-object = वस्तु निर्देशांक (रोगी अभिविन्यास नहीं)
volume-orient-parrec = Philips एंगुलेशन और ऑफ़-सेंटर
volume-orient-ecat = ECAT वोक्सेल आकार और ऑफ़सेट (विश्वसनीय नहीं)
volume-content-projections = प्रक्षेपण (रॉ स्कैन)
volume-content-reconstruction = पुनर्निर्मित वॉल्यूम
volume-coords-rectilinear = सरलरेखीय (असमान अंतराल, समान रूप से दिखाया गया)
label-volume-tr = पुनरावृत्ति समय
label-volume-te = इको समय
label-volume-ti = इन्वर्ज़न समय
label-volume-flip = फ़्लिप कोण
label-volume-fov = दृश्य क्षेत्र
label-volume-field = क्षेत्र प्रबलता
label-volume-pedir = फ़ेज़ एन्कोडिंग
label-volume-cmdline = कमांड लाइन
label-volume-xform = Talairach रूपांतरण
label-volume-content = सामग्री
label-volume-projections = प्रक्षेपण
label-volume-angles = घूर्णन परास
label-volume-angle-step = घूर्णन चरण
label-volume-kv = ट्यूब वोल्टेज
label-volume-current = ट्यूब धारा
label-volume-power = स्रोत शक्ति
label-volume-exposure = एक्सपोज़र
label-volume-sod = स्रोत से वस्तु
label-volume-odd = वस्तु से डिटेक्टर
label-volume-sdd = स्रोत से डिटेक्टर
label-volume-magnification = ऑप्टिकल आवर्धन
label-volume-binning = बिनिंग
label-volume-objective = ऑब्जेक्टिव
label-volume-filter = स्रोत फ़िल्टर
label-volume-camera = डिटेक्टर
label-volume-instrument = उपकरण
label-volume-software = सॉफ़्टवेयर
label-volume-date = अधिग्रहण का दिनांक
label-volume-ring = रिंग आर्टिफ़ैक्ट सुधार
label-volume-smoothing = स्मूदिंग
label-volume-coords = ग्रिड
label-volume-eye = आँख
label-volume-technique = तकनीक
label-volume-version = फ़ॉर्मेट संस्करण
label-volume-isotope = आइसोटोप
label-volume-tracer = ट्रेसर
label-volume-units = इकाइयाँ
volume-eye-right = दाईं (OD)
volume-eye-left = बाईं (OS)
detail-volume-unreliable = फ़ाइल यह नहीं बताती कि रोगी में उसके अक्ष किस दिशा में हैं: बायाँ और दायाँ आपस में बदले हुए हो सकते हैं, इसलिए अभिविन्यास लेबल नहीं दिखाए गए हैं।
detail-volume-object = अक्ष स्कैनर के हैं, रोगी के नहीं, इसलिए अभिविन्यास लेबल नहीं दिखाए गए हैं।

## Scientific images (FITS, XISF)

label-object = खगोलीय पिंड
label-telescope = टेलीस्कोप
label-instrument = उपकरण
label-filter = फ़िल्टर
label-observed = प्रेक्षण का दिनांक
label-exposure-time = एक्सपोज़र
label-sample = सैंपल
label-unit = इकाई
label-hdu = एक्सटेंशन
label-centre = केंद्र
label-centre-deg = केंद्र (डिग्री)
label-frame = निर्देशांक फ़्रेम
science-frame-galactic = गांगेय
science-frame-ecliptic = क्रांतिवृत्तीय
label-projection = प्रक्षेप
label-pixel-scale = पिक्सेल पैमाना
science-seconds = { $seconds } s
science-arcsec-px = { $arcsec }″ प्रति पिक्सेल
label-distortion = विरूपण
label-wcs = विश्व निर्देशांक
science-wcs-unsupported = समर्थित नहीं: { $reason }
science-wcs-approximate = अनुमानित (केवल पॉइंटिंग, विरूपण शामिल नहीं)
label-observer = प्रेक्षक
label-bayer = Bayer पैटर्न
label-capture-start = कैप्चर का प्रारंभ (UTC)
label-capture-end = कैप्चर का अंत (UTC)
label-frame-rate = फ़्रेम दर
science-fps = { $fps } फ़्रेम/s
science-frames-cut = { $declared } में से { $frames }
label-dataset = डेटासेट
label-pixel-size = पिक्सेल आकार
science-pixel-size = { $size } { $unit } प्रति पिक्सेल
label-microscope = माइक्रोस्कोप
label-voltage = त्वरण वोल्टेज
label-magnification = आवर्धन
label-imaging-mode = मोड
label-detector = डिटेक्टर
label-acquired = अधिग्रहण का दिनांक
label-field-of-view = दृश्य क्षेत्र
science-kilovolts = { $kv } kV
science-magnification = { $value }×
label-vendor = निर्माता
label-scanner = स्कैनर
label-objective = ऑब्जेक्टिव
label-pyramid-levels = स्तर
label-emissivity = उत्सर्जकता
label-object-distance = वस्तु की दूरी
label-reflected-temperature = परावर्तित तापमान
label-atmospheric-temperature = वायुमंडलीय तापमान
label-humidity = सापेक्ष आर्द्रता
label-raw-range = रॉ मानों का परास
label-temperature-range = तापमान परास
thermal-temperature = { $value } { $unit }
thermal-metres = { $value } m
thermal-percent = { PERCENT($value) }
thermal-range = { $low } – { $high }
slide-levels = { $count }: { $sizes }
label-wavelength = तरंगदैर्घ्य
xtal-angstrom = { $value } Å
label-photon-energy = फ़ोटॉन ऊर्जा
xtal-kev = { $value } keV
label-detector-distance = डिटेक्टर की दूरी
xtal-mm = { $value } mm
label-beam-centre = बीम केंद्र
xtal-beam-centre = x { $x }, y { $y } px
label-detector-swing = डिटेक्टर 2θ
xtal-degrees = { $value }°
label-phi = फ़ाई (φ)
label-omega = ओमेगा (ω)
label-chi = काई (χ)
label-kappa = कप्पा (κ)
label-oscillation = दोलन
xtal-oscillation = { $start }° + { $width }°
xtal-oscillation-axis = { $axis } के परितः { $start }° + { $width }°
label-overload = ओवरलोड
label-resolution = रिज़ॉल्यूशन
xtal-resolution = किनारे पर { $edge } Å, कोनों में { $corner } Å
label-geometry = ज्यामिति
xtal-curved = वक्र इमेज प्लेट: q, d या रिज़ॉल्यूशन वलय नहीं
xtal-incomplete = अपूर्ण हेडर: q, d या रिज़ॉल्यूशन वलय नहीं
fields-science-header = { $format } हेडर
fields-asdf-tree = ASDF ट्री
label-asdf-model = डेटा मॉडल
label-asdf-version = फ़ाइल संस्करण
label-asdf-standard = ASDF मानक
label-asdf-library = लिखने वाली लाइब्रेरी
fields-root-keys = ROOT कुंजियाँ
label-root-version = ROOT संस्करण
label-root-compression = संपीड़न
label-root-keys = कुंजियाँ
label-root-class = क्लास
label-root-name = नाम
label-root-title = शीर्षक
label-root-entries = प्रविष्टियाँ
label-root-sum-weights = भारों का योग
label-root-points = बिंदु
label-root-axis = अक्ष { $axis }
root-axis-fixed = { $quantity }: { $bins ->
        [one] { $bins } बिन
       *[other] { $bins } बिन
    }, { $min } से { $max }
root-axis-variable = { $quantity }: { $bins ->
        [one] { $bins } परिवर्ती बिन
       *[other] { $bins } परिवर्ती बिन
    }, { $min } से { $max }
label-root-mean-rms = माध्य और RMS { $axis }
root-mean-rms = { $mean } ± { $rms }
label-root-trees = ट्री
root-tree = { $name } ({ $entries ->
        [one] { $entries } प्रविष्टि
       *[other] { $entries } प्रविष्टियाँ
    })
label-casa-type = छवि प्रकार
casa-type-image = पुनर्स्थापित छवि
casa-type-residual = अवशिष्ट
casa-type-model = मॉडल
casa-type-pb = प्राथमिक बीम
casa-type-mask = CLEAN मास्क
casa-type-psf = बिंदु प्रसार फलन
casa-type-sumwt = भारों का योग
casa-type-weight = भार
label-casa-beam = रिस्टोरिंग बीम
casa-beam = { $major }″ × { $minor }″, PA { $pa }°
label-casa-plane-beams = प्रति तल बीम
casa-plane-beams = { $count ->
        [one] { $count } बीम
       *[other] { $count } बीम
    }, दीर्घ अक्ष { $min }″ से { $max }″
label-casa-rest-frequency = विराम आवृत्ति
casa-ghz = { $ghz } GHz
label-casa-spectral-frame = स्पेक्ट्रमी फ़्रेम
label-casa-velocity = वेग की परिभाषा
casa-velocity-radio = रेडियो
casa-velocity-optical = ऑप्टिकल
casa-velocity-relativistic = आपेक्षिकीय
label-casa-mask = डिफ़ॉल्ट मास्क
label-casa-storage = संग्रहण
casa-storage-big = { $manager }, बिग-एंडियन
casa-storage-little = { $manager }, लिटिल-एंडियन
label-ugrid-name = मेश
label-ugrid-convention = कन्वेंशन
label-ugrid-nodes = नोड
label-ugrid-faces = फलक
label-ugrid-edges = किनारे
label-ugrid-shapes = फलकों की आकृतियाँ
label-ugrid-coordinates = निर्देशांक
label-ugrid-values = मानों का स्थान
label-ugrid-split = आरेखण के लिए विभाजित
ugrid-triangles = { $count ->
    [one] { $count } त्रिभुज
   *[other] { $count } त्रिभुज
}
ugrid-quads = { $count ->
    [one] { $count } चतुर्भुज
   *[other] { $count } चतुर्भुज
}
ugrid-polygons = { $count ->
    [one] { $max } नोड वाला { $count } बहुभुज
   *[other] अधिकतम { $max } नोड वाले { $count } बहुभुज
}
ugrid-lonlat = देशांतर और अक्षांश
ugrid-projected = प्रक्षेपित x और y
ugrid-projected-unit = प्रक्षेपित x और y ({ $unit })
ugrid-on-faces = फलक (एकसमान रंग में)
ugrid-on-nodes = नोड (फलकों पर अंतर्वेशित)
ugrid-grid-only = कोई नहीं: छवि प्रति फलक नोड की संख्या दिखाती है
ugrid-split = { $count ->
    [one] 180° देशांतर रेखा या ध्रुव पर { $count } फलक
   *[other] 180° देशांतर रेखा या ध्रुव पर { $count } फलक
}
label-annotation-file = फ़ाइल
annotation-source = { $file } ({ $format })
label-annotation-shapes = आकृतियाँ
label-annotation-groups = समूह
label-annotation-skipped = छोड़ी गईं
annotation-polygon = बहुभुज
annotation-polyline = रेखा
annotation-rectangle = आयत
annotation-ellipse = दीर्घवृत्त
annotation-point = बिंदु
annotation-points = बिंदु समूह
annotation-ruler = रूलर
annotation-arrow = तीर
annotation-more = और { $count } अन्य
fields-annotations-header = { $file } में एनोटेशन
label-drawing-version = संस्करण
label-drawing-units = इकाइयाँ
label-drawing-extents = विस्तार
label-drawing-sheet = शीट
label-drawing-layouts = लेआउट
label-drawing-layers = लेयर
label-drawing-entities = एंटिटी
label-drawing-codepage = कोड पेज
label-drawing-missing-fonts = प्रतिस्थापित फ़ॉन्ट
drawing-missing-font = { $file } (शैलियाँ { $styles }), { $substitute } से आरेखित
drawing-missing-bigfont = { $file } (शैलियाँ { $styles }), वैकल्पिक फ़ॉन्ट से आरेखित
label-survey-crs = निर्देशांक प्रणाली
survey-crs-none = निर्दिष्ट नहीं
label-survey-project = प्रोजेक्ट का नाम
label-survey-application = लिखने वाला ऐप्लिकेशन
label-survey-surface = सतह
survey-surface = { $name }: { $points ->
        [one] { $points } बिंदु
       *[other] { $points } बिंदु
    }, { $triangles ->
        [one] { $triangles } त्रिभुज
       *[other] { $triangles } त्रिभुज
    }; समतल क्षेत्रफल { $area } { $unit }², सतह क्षेत्रफल { $area3d } { $unit }²; निम्नतम बिंदु से ऊपर { $volume } { $unit }³; ऊँचाई { $zmin }–{ $zmax } { $unit }; समोच्च रेखाओं का अंतराल { $interval } { $unit }
label-survey-alignment = संरेखण
survey-alignment = { $name }: { $length } { $unit }, स्टेशन { $start } से { $end }
label-drawing-shx-fonts = SHX फ़ॉन्ट
label-drawing-warnings = समस्याएँ
label-plot-paper = काग़ज़
plot-page-of = { $pages } में से { $page }
label-plot-page = पृष्ठ
label-plot-pens = उपयोग किए गए पेन
label-plot-job = प्रिंटर जॉब
label-plot-items = आरेखित आइटम
drawing-extents = { $width } × { $height } { $unit }
drawing-extents-unitless = { $width } × { $height }
drawing-model-space = मॉडल
drawing-layers-off = { $num }, { $off } बंद या फ़्रीज़
drawing-units = { $code ->
    [1] इंच
    [2] फ़ुट
    [3] मील
    [4] मिलीमीटर
    [5] सेंटीमीटर
    [6] मीटर
    [7] किलोमीटर
    [8] माइक्रोइंच
    [9] मिल
    [10] गज
    [11] ऐंग्स्ट्रॉम
    [12] नैनोमीटर
    [13] माइक्रॉन
    [14] डेसीमीटर
    [15] डेकामीटर
    [16] हेक्टोमीटर
    [17] गीगामीटर
    [18] खगोलीय इकाई
    [19] प्रकाश वर्ष
    [20] पारसेक
    [21] US सर्वेक्षण फ़ुट
   *[other] इकाई रहित
}
fields-drawing-entities = { $format } एंटिटी

## IC layouts (GDSII)

label-layout-library = लाइब्रेरी
label-layout-units = इकाइयाँ
layout-units = { $db } डेटाबेस इकाई, { $user } उपयोगकर्ता इकाई
label-layout-cell = सेल
label-layout-cells = सेल की संख्या
label-layout-top-cells = शीर्ष सेल
layout-top-cells-more = { $names } और { $more } अन्य
label-layout-layers = लेयर
label-layout-shapes = आकृतियाँ
label-layout-texts = लेबल
label-layout-references = संदर्भ
layout-references = { $refs } ({ $placements } { $placements ->
    [one] प्लेसमेंट
   *[other] प्लेसमेंट
})
label-layout-flat-shapes = समतल करने पर आकृतियाँ
label-layout-bounds = सीमाएँ
layout-bounds = { $x0 }, { $y0 } से { $x1 }, { $y1 } µm

## Circuit boards and schematics (Gerber, Excellon, KiCad)

group-board = बोर्ड
group-schematic = स्कीमैटिक
label-pcb-view = दृश्य
label-pcb-project = प्रोजेक्ट
label-pcb-revision = संशोधन
label-pcb-date = दिनांक
label-pcb-generator = निर्माण टूल
label-pcb-size = बोर्ड का आकार
label-pcb-thickness = मोटाई
label-pcb-copper-layers = कॉपर लेयर
label-pcb-sheets = शीट
label-pcb-layers = लेयर
pcb-layer-role = { $name } ({ $role })
label-pcb-components = फ़ुटप्रिंट
label-pcb-symbols = प्रतीक
label-pcb-nets = नेट
label-pcb-tracks = ट्रैक
label-pcb-wires = तार
label-pcb-vias = वाया
label-pcb-holes = छिद्र
pcb-holes = { $holes }, { $sizes } { $sizes ->
    [one] आकार में
   *[other] आकारों में
}
label-pcb-apertures = अपर्चर
pcb-role-inner-copper = आंतरिक कॉपर { $n }
pcb-role-top-copper = ऊपरी कॉपर
pcb-role-bottom-copper = निचला कॉपर
pcb-role-top-solder-mask = ऊपरी सोल्डर मास्क
pcb-role-bottom-solder-mask = निचला सोल्डर मास्क
pcb-role-top-silkscreen = ऊपरी सिल्कस्क्रीन
pcb-role-bottom-silkscreen = निचली सिल्कस्क्रीन
pcb-role-top-paste = ऊपरी पेस्ट
pcb-role-bottom-paste = निचला पेस्ट
pcb-role-top-solder-paste = ऊपरी सोल्डर पेस्ट
pcb-role-bottom-solder-paste = निचला सोल्डर पेस्ट
pcb-role-top-adhesive = ऊपरी एडहेसिव
pcb-role-bottom-adhesive = निचला एडहेसिव
pcb-role-top-courtyard = ऊपरी कोर्टयार्ड
pcb-role-bottom-courtyard = निचला कोर्टयार्ड
pcb-role-top-fabrication = ऊपरी फ़ैब्रिकेशन
pcb-role-bottom-fabrication = निचला फ़ैब्रिकेशन
pcb-role-board-outline = बोर्ड की आउटलाइन
pcb-role-plated-drill = प्लेटेड ड्रिल
pcb-role-non-plated-drill = नॉन-प्लेटेड ड्रिल
pcb-role-drill = ड्रिल
pcb-role-drill-holes = ड्रिल छिद्र
pcb-role-mechanical = मैकेनिकल
pcb-role-margin = मार्जिन
pcb-role-drawings = ड्रॉइंग
pcb-role-comments = टिप्पणियाँ
pcb-role-engineering-change-1 = इंजीनियरिंग परिवर्तन 1
pcb-role-engineering-change-2 = इंजीनियरिंग परिवर्तन 2
pcb-role-vias = वाया
pcb-role-other = अन्य
pcb-role-unknown = अज्ञात
label-pcb-macros = अपर्चर मैक्रो

## Spectra (JCAMP-DX, SPC, mzML, mzXML, Bruker NMR)

group-spectrum = स्पेक्ट्रम
label-spectrum-format = फ़ॉर्मेट
label-spectrum-technique = तकनीक
label-spectrum-title = शीर्षक
label-spectrum-page = पृष्ठ
spectrum-page-of = { $pages } में से { $page }: { $name }
spectrum-axis = { $title } ({ $unit })
label-spectrum-x = X अक्ष
label-spectrum-y = Y अक्ष
label-spectrum-nucleus = नाभिक
label-spectrum-frequency = स्पेक्ट्रोमीटर आवृत्ति
label-spectrum-solvent = विलायक
label-spectrum-pulse-program = पल्स प्रोग्राम
label-spectrum-spectra = स्पेक्ट्रम की संख्या
label-spectrum-points = बिंदु
label-spectrum-instrument = उपकरण
label-spectrum-origin = मूल स्रोत
label-spectrum-date = मापन का दिनांक
label-spectrum-processing = प्रोसेसिंग
spectrum-technique-ir = अवरक्त
spectrum-technique-raman = रमन
spectrum-technique-uv-vis = UV-Vis
spectrum-technique-fluorescence = प्रतिदीप्ति
spectrum-technique-nmr = NMR
spectrum-technique-ms = मास स्पेक्ट्रम
spectrum-technique-chromatogram = क्रोमैटोग्राम
spectrum-technique-other = स्पेक्ट्रम

## 3D models (STL, OBJ, PLY, glTF, 3MF)

group-mesh = 3D मॉडल
label-triangles = त्रिभुज
label-vertices = शीर्ष
label-materials = मटीरियल
label-textures = टेक्सचर
label-up-axis = ऊर्ध्व अक्ष
mesh-textures-missing = { $count } ({ $missing } अनुपलब्ध)

## Molecular structures (PDB, mmCIF, CIF, SDF, XYZ)

group-structure = संरचना
label-structure-id = प्रविष्टि
label-structure-classification = वर्गीकरण
label-structure-method = विधि
label-structure-resolution = रिज़ॉल्यूशन
structure-resolution = { $value } Å
label-structure-deposited = जमा करने का दिनांक
label-structure-formula = सूत्र
label-structure-chains = शृंखलाएँ
label-structure-residues = रेज़िड्यू
label-structure-atoms = परमाणु
structure-atoms-cell = { $count } (असममित इकाई में { $asymmetric })
label-structure-bonds = आबंध
label-structure-models = मॉडल
label-structure-records = रिकॉर्ड
structure-first-of = { $count } (पहला दिखाया गया)
label-structure-ligands = लिगैंड
structure-ligands-more = { $list } और { $more } अन्य
label-structure-cell = एकक कोष्ठिका
structure-cell = a = { $a } Å, b = { $b } Å, c = { $c } Å, α = { $alpha }°, β = { $beta }°, γ = { $gamma }°
label-structure-space-group = स्पेस ग्रुप
label-structure-secondary = द्वितीयक संरचना
structure-ss-file = फ़ाइल से
structure-ss-computed = बैकबोन से परिकलित

## HDF4 and HDF-EOS2

group-hdf4 = HDF4
label-hdf4-library = लाइब्रेरी
label-hdf4-datasets = डेटासेट
label-hdf4-images = रास्टर छवियाँ
label-hdf4-vgroups = समूह
label-hdf4-vdatas = तालिकाएँ
group-hdf-eos = HDF-EOS
label-eos-version = संस्करण
label-eos-structures = संरचनाएँ
eos-grids = { $count ->
    [one] { $count } ग्रिड ({ $names })
   *[other] { $count } ग्रिड ({ $names })
}
eos-swaths = { $count ->
    [one] { $count } स्वाथ ({ $names })
   *[other] { $count } स्वाथ ({ $names })
}
eos-points = { $count ->
    [one] { $count } बिंदु संरचना
   *[other] { $count } बिंदु संरचनाएँ
}
label-eos-structure = संरचना
label-eos-projection = प्रक्षेप
label-eos-grid-size = ग्रिड का आकार
eos-grid-size = { $width } × { $height }
label-eos-corners = कोने
label-eos-product = उत्पाद
label-eos-time = समय
eos-time = { $begin } से { $end }

## Planetary images (VICAR, PDS3, PDS4: NASA and ESA mission data)

group-planetary = ग्रहीय छवि
label-planetary-target = लक्ष्य
label-planetary-mission = मिशन
label-planetary-spacecraft = अंतरिक्ष यान
label-planetary-start = प्रारंभ समय
label-planetary-stop = समाप्ति समय
label-planetary-product = उत्पाद ID
label-planetary-projection = मानचित्र प्रक्षेप
label-planetary-resolution = रिज़ॉल्यूशन
planetary-metres-per-pixel = { $metres } m प्रति पिक्सेल
planetary-pixels-per-degree = { $pixels } पिक्सेल प्रति डिग्री
label-planetary-centre = प्रक्षेप केंद्र
planetary-lat-lon = { $lat }°, { $lon }°
label-planetary-coverage = कवरेज
planetary-coverage = अक्षांश { $south }° से { $north }°, देशांतर { $west }° से { $east }°
label-planetary-radius = पिंड की त्रिज्या
planetary-km = { $km } km

## OMERO (images opened from an OMERO server or the Image Data Resource)

group-omero = OMERO
label-omero-server = सर्वर
omero-server-user = { $server } ({ $user } के रूप में)
omero-server-public = { $server } (सार्वजनिक)
label-omero-image = छवि
omero-image = { $name } (ID { $id })
label-omero-project = प्रोजेक्ट
label-omero-screen = स्क्रीन
label-omero-owner = स्वामी
omero-owner-group = { $owner } ({ $group })
label-omero-acquired = अधिग्रहण का दिनांक
label-omero-dimensions = आयाम
omero-size = { $width } × { $height }
omero-z = { $count ->
    [one] { $count } Z तल
   *[other] { $count } Z तल
}
omero-c = { $count ->
    [one] { $count } चैनल
   *[other] { $count } चैनल
}
omero-t = { $count ->
    [one] { $count } समय बिंदु
   *[other] { $count } समय बिंदु
}
label-omero-physical = पिक्सेल आकार
label-omero-channels = चैनल
omero-channel-hidden = { $channel } (छिपा हुआ)
label-omero-fetched = प्राप्त करने का रूप
omero-fetched-tiles = { $width } × { $height } की { $encoding } टाइलें, { $levels ->
    [one] { $levels } स्तर
   *[other] { $levels } स्तर
}
omero-fetched-whole = { $encoding } के रूप में संपूर्ण तल

## Reflectance transformation images (PTM, RTI, Relight)

group-rti = परावर्तन रूपांतरण
label-rti-basis = आधार
label-rti-order = कोटि
label-rti-terms = गुणांक
label-rti-colour = रंग विन्यास
label-rti-planes = तल
label-rti-scale = स्केल
label-rti-bias = बायस

## Point clouds

group-points = पॉइंट क्लाउड
label-points = बिंदु
points-subsampled = { $total } में से { $loaded }
label-point-format = बिंदु फ़ॉर्मेट
label-crs = निर्देशांक प्रणाली
label-attributes = विशेषताएँ
points-channel-rgb = RGB
points-channel-intensity = तीव्रता
points-channel-classification = वर्गीकरण
points-channel-returns = रिटर्न
label-classes = वर्ग
label-scans = स्कैन
point-class-0 = कभी वर्गीकृत नहीं
point-class-1 = अवर्गीकृत
point-class-2 = भूमि
point-class-3 = निम्न वनस्पति
point-class-4 = मध्यम वनस्पति
point-class-5 = उच्च वनस्पति
point-class-6 = भवन
point-class-7 = निम्न बिंदु (नॉइज़)
point-class-8 = मॉडल का मुख्य बिंदु
point-class-9 = जल
point-class-10 = रेलमार्ग
point-class-11 = सड़क की सतह
point-class-12 = अतिव्यापन
point-class-13 = गार्ड तार
point-class-14 = चालक तार
point-class-15 = ट्रांसमिशन टावर
point-class-16 = तार कनेक्टर
point-class-17 = पुल का डेक
point-class-18 = उच्च नॉइज़
point-class-19 = ऊपरी संरचना
point-class-20 = उपेक्षित भूमि
point-class-21 = हिम
point-class-22 = कालिक अपवर्जन
point-class-other = वर्ग { $class }

## Gaussian splats

group-splats = गॉसियन स्प्लैट
label-splats = स्प्लैट
splats-shown-of = { $total } में से { $shown }
label-splat-harmonics = दृश्य-निर्भर रंग
splats-harmonics-none = कोई नहीं
splats-format-antialiased = { $format }, एंटी-एलियासिंग के साथ प्रशिक्षित

## Warnings

warn-not-diagnostic = निदान के लिए नहीं। Specular एक सामान्य छवि व्यूअर है, चिकित्सा उपकरण नहीं: इसका प्रदर्शन निदान के लिए कैलिब्रेट नहीं किया गया है।

warn-gps = इस फ़ाइल में वह स्थान दर्ज है जहाँ यह छवि ली गई थी। यदि इसे निजी रखना है, तो साझा करने से पहले स्थान की जानकारी हटाएँ।
warn-null-island = GPS स्थिति ठीक 0°, 0° है; संभवतः कैमरे को स्थिति नहीं मिली थी, इसलिए स्थान संभवतः गलत है।
warn-date-future = कैप्चर का दिनांक भविष्य का है; संभवतः कैमरे की घड़ी गलत सेट थी।
warn-icc-damaged = एम्बेडेड रंग प्रोफ़ाइल क्षतिग्रस्त है और पढ़ी नहीं जा सकी।
warn-metadata-failed = Specular में त्रुटि के कारण मेटाडेटा पढ़ा नहीं जा सका। छवि स्वयं ठीक है।
warn-orientation-conflict = EXIF और XMP में अभिविन्यास भिन्न है (EXIF: { $exif }, XMP: { $xmp })। EXIF मान का उपयोग किया गया है।
warn-exif-damaged = कुछ EXIF डेटा पढ़ा नहीं जा सका ({ $error }); शेष दिखाया गया है।
warn-xmp-damaged = XMP मेटाडेटा का स्वरूप गलत है ({ $error }); उसका केवल एक भाग पढ़ा जा सका।

## About box

geonames-attribution = स्थान के नाम: GeoNames (www.geonames.org), Creative Commons Attribution 4.0 (CC BY 4.0, https://creativecommons.org/licenses/by/4.0/) के अंतर्गत लाइसेंस प्राप्त। ऑफ़लाइन खोज Grant Miner के reverse_geocoder क्रेट (MIT या Apache-2.0) द्वारा। डेटा को शहरों की सूची में बदला गया है; यह बिना किसी वारंटी के, जैसा है वैसा ही प्रदान किया गया है।

## TIFF and DNG structure values (All fields)

subfile-type = { $value ->
    [0] पूर्ण-रिज़ॉल्यूशन छवि
    [1] कम-रिज़ॉल्यूशन छवि
    [2] बहु-पृष्ठ छवि का एक पृष्ठ
    [4] पारदर्शिता मास्क
   *[other] अन्य
}
predictor = { $value ->
    [1] कोई नहीं
    [2] क्षैतिज अंतर
    [3] फ़्लोटिंग-पॉइंट अंतर
   *[other] अन्य
}
extra-samples = { $value ->
    [0] निर्दिष्ट नहीं
    [1] पूर्व-गुणित अल्फ़ा
    [2] सीधा अल्फ़ा
   *[other] अन्य
}
sample-format = { $value ->
    [1] अचिह्नित पूर्णांक
    [2] चिह्नित पूर्णांक
    [3] फ़्लोटिंग पॉइंट
    [4] अपरिभाषित
   *[other] अन्य
}

## Geospatial (GeoTIFF, GeoJSON, Shapefile, GeoPackage, KML/KMZ, GPX)

group-geospatial = भू-स्थानिक
label-geo-crs = निर्देशांक प्रणाली
label-geo-datum = डेटम
label-geo-projection = प्रक्षेप
label-geo-unit = इकाइयाँ
label-geo-bounds = सीमाएँ
label-geo-lonlat-bounds = देशांतर और अक्षांश
label-geo-pixel-size = पिक्सेल आकार
label-geo-overviews = ओवरव्यू
label-geo-nodata = डेटा-रहित मान
label-geo-raster-type = रास्टर प्रकार
label-geo-vertical = ऊर्ध्वाधर डेटम
label-geo-citation = संदर्भ
label-geo-features = फ़ीचर
label-geo-vertices = शीर्ष
label-geo-layer = लेयर
label-geo-layers = लेयर की संख्या
label-geo-tiles = टाइल
label-geo-encoding = टेक्स्ट एन्कोडिंग
label-geo-warnings = समस्याएँ
label-geo-sidecars = सहायक फ़ाइलें
geo-projection-unsupported = { $method } (निर्देशांक समर्थित नहीं)
label-geo-to-wgs84 = WGS 84 में रूपांतरण
geo-to-wgs84-same = आवश्यक नहीं
geo-to-wgs84-helmert = डेटम शिफ़्ट (Helmert)
geo-to-wgs84-by-area = डेटम शिफ़्ट (Helmert, क्षेत्र के अनुसार चयनित)
geo-to-wgs84-unknown = अज्ञात: निर्देशांक फ़ाइल के अपने डेटम पर हैं
geo-crs-epsg = { $name } (EPSG:{ $code })
geo-crs-unknown = निर्दिष्ट नहीं
geo-bounds = { $x0 }, { $y0 } से { $x1 }, { $y1 }
geo-lonlat-bounds = देशांतर { $west }° से { $east }°, अक्षांश { $south }° से { $north }°
geo-pixel-size = { $x } × { $y }
geo-overviews = { $n ->
    [one] { $n } ओवरव्यू: { $sizes }
   *[other] { $n } ओवरव्यू: { $sizes }
}
geo-pixel-is-point = पिक्सेल बिंदु हैं
geo-layer = { $features ->
    [one] { $features } फ़ीचर
   *[other] { $features } फ़ीचर
}, { $fields ->
    [one] { $fields } फ़ील्ड
   *[other] { $fields } फ़ील्ड
}
geo-tiles = { $table }, ज़ूम { $zoom }, { $tiles ->
    [one] { $tiles } टाइल
   *[other] { $tiles } टाइलें
}
fields-geo-geokeys = GeoTIFF कुंजियाँ
fields-geo-gdal = GDAL मेटाडेटा
fields-geo-wkt = निर्देशांक प्रणाली (WKT)
fields-geo-projjson = निर्देशांक प्रणाली (PROJJSON)
fields-geo-tileset = टाइल सेट
label-geo-attribution = श्रेय
fields-geo-header = हेडर
label-gifti-version = GIFTI संस्करण
label-gifti-role = सामग्री
gifti-role-surface = सतह
gifti-role-labels = प्रति शीर्ष लेबल
gifti-role-data = प्रति शीर्ष मान
label-gifti-arrays = डेटा ऐरे
label-gifti-encoding = एन्कोडिंग
label-gifti-vertices = शीर्ष
label-gifti-triangles = त्रिभुज
label-gifti-structure = संरचना
label-gifti-geometry = ज्यामितीय प्रकार
label-gifti-transform = निर्देशांक
gifti-transform = { $from } ({ $to } में रूपांतरण आवश्यक नहीं)
gifti-transform-applied = { $from } → { $to } (लागू)
label-gifti-surface = प्रदर्शन की सतह
label-gifti-array = ऐरे
label-gifti-intent = Intent
label-gifti-data-type = डेटा प्रकार
label-gifti-labels = लेबल तालिका
label-cifti-version = CIFTI संस्करण
label-cifti-intent = Intent
label-cifti-matrix = मैट्रिक्स
cifti-matrix = { $rows } × { $columns }
label-cifti-maps = मैप
cifti-maps-scalars = { $count ->
        [one] { $count } अदिश मैप
       *[other] { $count } अदिश मैप
    }
cifti-maps-labels = { $count ->
        [one] { $count } लेबल मैप
       *[other] { $count } लेबल मैप
    }
cifti-maps-series = { $count ->
        [one] { $count } समय बिंदु
       *[other] { $count } समय बिंदु
    }
cifti-maps-parcels = { $count ->
        [one] { $count } पार्सल
       *[other] { $count } पार्सल
    }
cifti-maps-other = { $count }
label-cifti-dense = कनेक्टिविटी
cifti-dense = { $seeds ->
        [one] { $seeds } सीड
       *[other] { $seeds } सीड
    }, प्रति सीड { $size } पढ़ा जाता है
label-cifti-series = शृंखला
cifti-series = { $start } से, प्रत्येक { $step } ({ $unit })
label-cifti-models = मस्तिष्क मॉडल
label-cifti-parcels = पार्सल
label-cifti-structures = संरचनाएँ
label-cifti-voxels = सबकॉर्टिकल वोक्सेल
label-cifti-surface = सतह
cifti-surface-found = { $structure }: { $vertices ->
        [one] { $vertices } शीर्ष
       *[other] { $vertices } शीर्ष
    }, { $file }
cifti-surface-missing = { $structure }: { $vertices ->
        [one] { $vertices } शीर्ष
       *[other] { $vertices } शीर्षों
    } वाली सतह आवश्यक है (फ़ाइल के साथ नहीं मिली)
label-cifti-shown = प्रदर्शन का रूप
cifti-shown-surfaces = रंगीन सतहें
cifti-shown-voxels = सबकॉर्टिकल वोक्सेल का वॉल्यूम
cifti-shown-connectivity = चयनित सीड की कनेक्टिविटी
label-cifti-left-out = छोड़े गए मैप
label-tract-format = फ़ॉर्मेट
label-tract-streamlines = स्ट्रीमलाइन
tract-streamlines-shown = { $count } ({ $shown } प्रदर्शित)
label-tract-points = बिंदु
label-tract-mean-length = औसत लंबाई
tract-mm = { $value } mm
label-tract-scalars = प्रति बिंदु अदिश मान
label-tract-properties = प्रति स्ट्रीमलाइन गुण
label-tract-grid = ग्रिड
label-tract-voxel-size = वोक्सेल आकार
label-tract-voxel-order = वोक्सेल क्रम
label-tract-space = निर्देशांक
tract-space-vox-to-ras = voxel-to-RAS मैट्रिक्स से
tract-space-voxel-order = वोक्सेल क्रम से (voxel-to-RAS मैट्रिक्स नहीं है)
tract-space-scanner = स्कैनर स्पेस
label-tract-step = चरण का आकार

## File headers (DPX, Cineon, XWD, MIFF, TIM, WSQ, JBIG)

group-header = फ़ाइल हेडर
label-header-created = निर्माण का समय
label-header-creator = निर्माता
label-header-copyright = कॉपीराइट
label-header-project = प्रोजेक्ट
label-header-comment = टिप्पणी
label-header-device = डिवाइस
label-header-timecode = टाइम कोड
label-header-edge-code = एज कोड
label-header-frame-rate = फ़्रेम दर
label-header-frame = फ़्रेम
label-header-film = फ़िल्म
label-header-transfer = ट्रांसफ़र फलन
label-header-colorimetric = वर्णमिति
label-header-window = विंडो
label-header-resolution = रिज़ॉल्यूशन
label-header-compression = संपीड़न
label-header-profile = प्रोफ़ाइल
label-header-level = स्तर
label-header-decomposition = वेवलेट स्तर
label-header-colour-transform = रंग रूपांतरण
label-header-artboards = आर्टबोर्ड
label-header-not-drawn = आरेखित नहीं
label-header-approximated = लगभग आरेखित
label-header-encoding = वर्ण सेट
label-header-lines = पंक्तियाँ
label-header-line-ends = पंक्ति अंत
label-header-words = शब्द
label-header-pages = पृष्ठ
label-header-pictures = चित्र
label-header-pictures-not-shown = न दिखाए गए चित्र
label-header-tables = तालिकाएँ
label-header-rows = पंक्तियाँ
label-header-columns = स्तंभ
label-header-delimiter = विभाजक
label-header-column-names = स्तंभों के नाम
label-header-cues = सबटाइटल प्रविष्टियाँ
label-header-cue-span = सबटाइटल की अवधि

## Fonts (TTF, OTF, TTC/OTC, WOFF, WOFF2)

group-font = फ़ॉन्ट
label-font-family = परिवार
label-font-style = शैली
label-font-face = फ़ेस
font-face-of = { $count } में से { $index }
label-font-version = संस्करण
label-font-designer = डिज़ाइनर
label-font-manufacturer = निर्माता
label-font-glyphs = ग्लिफ़
label-font-outlines = आउटलाइन
font-outlines-truetype = TrueType (द्विघात)
font-outlines-cff = PostScript (CFF, त्रिघात)
font-outlines-cff2 = PostScript (CFF2, त्रिघात)
font-outlines-bitmap = केवल बिटमैप
font-outlines-none = कोई नहीं
label-font-embedding = एम्बेडिंग
font-embedding-installable = एम्बेड और इंस्टॉल किया जा सकता है।
font-embedding-restricted = एम्बेड नहीं किया जा सकता।
font-embedding-preview-print = केवल देखने और प्रिंट करने के लिए एम्बेड किया जा सकता है।
font-embedding-editable = संपादित किए जाने वाले दस्तावेज़ों में एम्बेड किया जा सकता है।
font-embedding-no-subsetting = केवल संपूर्ण फ़ॉन्ट, उपसमुच्चय नहीं।
font-embedding-bitmap-only = केवल बिटमैप के रूप में।
label-font-axes = वेरिएशन अक्ष
font-axis = { $name } { $min }–{ $max } ({ $default })
label-font-instances = नामित शैलियाँ
label-font-colour = रंगीन ग्लिफ़
font-colour-colr0 = COLR लेयर
font-colour-colr1 = COLR v1 ग्रेडिएंट
font-colour-sbix = बिटमैप (sbix)
font-colour-cbdt = बिटमैप (CBDT)
font-colour-svg = SVG
label-font-weight = मोटाई
label-font-units-per-em = प्रति em इकाइयाँ
label-font-tables = तालिकाएँ
label-font-licence = लाइसेंस
label-font-licence-url = लाइसेंस URL
label-font-copyright = कॉपीराइट
label-font-trademark = ट्रेडमार्क

## Office documents (Word, Excel, PowerPoint, iWork, OpenDocument)

group-document = दस्तावेज़
label-document-kind = प्रकार
document-kind-word = Word दस्तावेज़
document-kind-excel = Excel कार्यपुस्तिका
document-kind-powerpoint = PowerPoint प्रस्तुति
document-kind-pages = Pages दस्तावेज़
document-kind-numbers = Numbers स्प्रेडशीट
document-kind-keynote = Keynote प्रस्तुति
document-kind-odf-text = OpenDocument टेक्स्ट
document-kind-odf-spreadsheet = OpenDocument स्प्रेडशीट
document-kind-odf-presentation = OpenDocument प्रस्तुति
document-kind-odf-graphics = OpenDocument ड्रॉइंग
document-kind-odf-other = OpenDocument फ़ाइल
document-kind-playlist = प्लेलिस्ट
label-playlist-items = आइटम
document-template = टेम्पलेट
document-macros = मैक्रो सहित
document-legacy = Office 97–2003 फ़ॉर्मेट
label-document-preview = पूर्वावलोकन
document-preview-image = { $format } छवि
document-preview-none = इस फ़ाइल में नहीं है
label-document-subject = विषय
label-document-author = लेखक
label-document-description = विवरण
label-document-category = श्रेणी
label-document-last-saved-by = अंतिम बार सहेजने वाला
label-document-created = निर्माण का समय
label-document-modified = संशोधन का दिनांक
label-document-printed = अंतिम बार प्रिंट किया गया
label-document-pages = पृष्ठ
label-document-slides = स्लाइड
label-document-hidden-slides = छिपी हुई स्लाइड
label-document-notes = नोट्स पृष्ठ
label-document-sheets = शीट
label-document-words = शब्द
label-document-characters = वर्ण
label-document-paragraphs = अनुच्छेद
label-document-lines = पंक्तियाँ
label-document-editing-time = संपादन समय
document-minutes = { $minutes } मिनट
label-document-revision = संशोधन संख्या
label-document-application = सहेजने वाला ऐप्लिकेशन
label-document-company = कंपनी
label-document-template = टेम्पलेट

## Books (EPUB)

group-book = पुस्तक
label-book-authors = लेखक
label-book-publisher = प्रकाशक
label-book-date = प्रकाशन का दिनांक
label-book-language = भाषा
label-book-pages = पृष्ठ
label-book-contents = विषय-सूची की प्रविष्टियाँ
label-book-layout = लेआउट
book-layout-reflowable = रीफ़्लो योग्य
book-layout-fixed = निश्चित लेआउट
book-right-to-left = दाएँ से बाएँ
label-book-version = फ़ॉर्मेट
book-version = EPUB { $version }
label-book-fonts = एम्बेडेड फ़ॉन्ट
book-fonts-obfuscated = { $count } ({ $obfuscated } अस्पष्टीकृत)
label-book-subjects = विषय
label-book-identifier = पहचानकर्ता
label-book-rights = अधिकार

unit-symbol-mm = मिमी
unit-symbol-cm = सेमी
unit-symbol-m = मी
unit-symbol-km = किमी
unit-symbol-mm2 = मिमी²
unit-symbol-cm2 = सेमी²
unit-symbol-m2 = मी²
unit-symbol-km2 = किमी²
unit-symbol-ha = हेक्टेयर
unit-symbol-ft = फ़ुट
unit-symbol-ft2 = फ़ुट²
unit-symbol-mi = मील
unit-symbol-mi2 = मील²
unit-symbol-ac = एकड़
