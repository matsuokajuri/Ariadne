//! 谱图上的话：坐标轴、方法、说明。读取的库都用英文写，这里换成界面的语言；不认识的照原样。

use ariadne_lang::sentences;

/// 坐标轴叫什么。
pub fn axis(title: &str) -> String {
    let own = match title {
        "Wavenumber" => t!("波数"),
        "Wavelength" => t!("波长"),
        "Raman shift" => t!("拉曼位移"),
        "Chemical shift" => t!("化学位移"),
        "Chemical shift F1" => return format!("{} F1", t!("化学位移")),
        "Chemical shift F2" => return format!("{} F2", t!("化学位移")),
        "Frequency" => t!("频率"),
        "Time" => t!("时间"),
        "Retention time" => t!("保留时间"),
        "Energy" => t!("能量"),
        "Angle" => t!("角度"),
        "Temperature" => t!("温度"),
        "Length" => t!("长度"),
        "Channel" => t!("通道"),
        "Diode" => t!("二极管"),
        "Data point" => t!("数据点"),
        "Spectrum" => t!("谱图序号"),
        "Optical path difference" => t!("光程差"),
        "Transmittance" => t!("透射率"),
        "Absorbance" => t!("吸光度"),
        "Reflectance" => t!("反射率"),
        "Kubelka-Munk" => return "Kubelka–Munk".into(),
        "Interferogram" => t!("干涉图"),
        "Intensity" => t!("强度"),
        "Relative intensity" => t!("相对强度"),
        "Abundance" => t!("丰度"),
        "Relative abundance" => t!("相对丰度"),
        "Counts" => t!("计数"),
        "Signal" => t!("信号"),
        "Voltage" => t!("电压"),
        "Current" => t!("电流"),
        "Power" => t!("功率"),
        "Phase" => t!("相位"),
        "Magnitude" => t!("幅度"),
        "Percent" => t!("百分比"),
        "Level" => t!("电平"),
        "Refractive index" => t!("折射率"),
        "Extinction coefficient" => t!("消光系数"),
        "Real" => t!("实部"),
        "Imaginary" => t!("虚部"),
        "Complex" => t!("复数"),
        "Single beam" => t!("单光束"),
        "Emission" => t!("发射"),
        "Photoacoustic" => t!("光声信号"),
        own => return own.to_owned(),
    };
    own.into()
}

/// 量的是什么。
pub fn method(name: &str) -> String {
    let own = match name {
        "Infrared" => t!("红外光谱"),
        "Raman" => t!("拉曼光谱"),
        "UV-Vis" => t!("紫外可见光谱"),
        "Fluorescence" => t!("荧光光谱"),
        "NMR" => t!("核磁共振"),
        "Mass spectrum" => t!("质谱"),
        "Chromatogram" => t!("色谱"),
        "X-ray diffraction" => t!("X 射线衍射"),
        "Spectrum" => t!("谱图"),
        own => return own.to_owned(),
    };
    own.into()
}

/// 这一页是怎么来的：处理过的、省去的。不值得说的（“按文件保存的样子”）去掉。
pub fn notes(all: &[String]) -> String {
    let own = all.iter().flat_map(|n| n.split("; ")).filter_map(note);
    sentences(&own.collect::<Vec<_>>())
}

fn note(s: &str) -> Option<String> {
    let s = s.trim().trim_end_matches('.');
    // `前` 和 `后` 中间的那一段。
    let between = |a: &str, b: &str| s.strip_prefix(a)?.split_once(b).map(|p| p.0.to_owned());
    if s.starts_with("Processed spectrum as stored") || s.starts_with("Processed 2-D spectrum as") {
        return None;
    }
    if let Some(part) = between("Shown at ", " of its ") {
        return Some(tf!("点数过多，按 {part} 显示", part));
    }
    if let Some(n) = between(
        "Processed by Specular from the FID: exponential window ",
        " Hz",
    ) {
        return Some(tf!("由自由感应衰减信号计算，指数窗 {n} Hz", n));
    }
    if s.starts_with("Phase set automatically") {
        return Some(t!("相位已自动校正").into());
    }
    if let Some(n) = between("Shifts converted from Hz to ppm at ", " MHz") {
        return Some(tf!("化学位移由 Hz 换算为 ppm（{n} MHz）", n));
    }
    if let Some(n) = between("Built from the total ion current of ", " MS1") {
        return Some(tf!("由一级质谱的总离子流绘制：{n}", n));
    }
    if let Some(n) = s.strip_suffix(" spectra could not be read") {
        return Some(tf!("无法读取的谱图：{n}", n));
    }
    let own = match s {
        "The first FID of the series" => t!("仅显示系列中的第一个自由感应衰减信号"),
        "Only the first steps are drawn" | "Only the first parameters are drawn" => {
            t!("内容过多，仅显示一部分")
        }
        "The imaginary part is not shown" => t!("虚部未显示"),
        "Only part of the points is drawn" => t!("点数过多，已省略一部分"),
        "Positive" => t!("正离子模式"),
        "Negative" => t!("负离子模式"),
        "Centroided" => t!("棒状图"),
        "Profile" => t!("连续谱"),
        s if s.starts_with("Peak assignments") => return None,
        s if s.starts_with("Spectra from ") => t!("谱图过多，仅统计了一部分"),
        s => {
            // `Precursor m/z 445.12, charge 2+`、`Base peak m/z …`、`RT 1.2 min`、`MS2`。
            if let Some(v) = s.strip_prefix("Precursor m/z ") {
                let v = v.replace(", charge ", "  ");
                return Some(tf!("母离子 m/z {v}", v));
            }
            if let Some(v) = s.strip_prefix("Base peak m/z ") {
                return Some(tf!("基峰 m/z {v}", v));
            }
            if let Some(v) = s.strip_prefix("RT ") {
                return Some(tf!("保留时间 {v}", v));
            }
            return Some(s.to_owned());
        }
    };
    Some(own.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_worth_saying() {
        let all = |s: &[&str]| notes(&s.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>());
        assert_eq!(all(&["Processed spectrum as stored (pdata/1)."]), "");
        let said = all(&["MS2", "Precursor m/z 445.12, charge 2+", "Centroided"]);
        assert!(
            said.contains("MS2") && said.contains("445.12  2+"),
            "{said}"
        );
        let said = all(&[
            "Built from the total ion current of 30 MS1 spectra; 2 spectra could not be read",
        ]);
        assert!(said.contains("30") && said.contains('2'), "{said}");
        assert_eq!(axis("Foo"), "Foo");
    }
}
