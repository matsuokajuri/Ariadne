# 参与开发

如有问题、建议或遇到无法打开的文件，请[提交 issue](https://github.com/matsuokajuri/Ariadne/issues)。安全问题请勿公开提交，见 [SECURITY.md](SECURITY.md)。

## 反馈问题时请提供

- 操作步骤、实际结果和预期结果；
- Windows 版本和显卡型号；
- 文件格式。如有可能，请附上文件或片段，并事先确认可以公开。

对于解码问题，请先使用原版 [Specular](https://github.com/amazynk/specular) 打开同一文件。如果问题同样存在，则属于解码库的问题，请在 issue 中注明。

## 代码结构

编译方法见 [README](README.md#编译)。界面和操作位于 `app/ariadne`：

| 位置 | 内容 |
|---|---|
| `ui/*.slint` | 界面：窗口、各个页面、按钮和颜色 |
| `src/input.rs` | 所有按键和滚轮的意思。只在这里决定，别处不判断按键 |
| `src/app.rs` | 打开文件、切换页面、连接界面和播放 |
| `src/playing.rs`、`src/sound.rs` | 播放、暂停、快进和声音 |
| `src/roll.rs`、`src/lyrics.rs`、`src/subs.rs` | MIDI 卷帘、歌词、字幕 |
| `src/scene.rs`、`src/sharp.rs` | 能转着看的三维模型，放大也清楚的图纸 |

另外四个包也是 Ariadne 自己的：

| 位置 | 内容 |
|---|---|
| `app/ariadne-read` | 读各种文档：文字、代码、网页、办公文档、字体、STEP、IGES、DWG、EPS |
| `app/ariadne-codecs` | 解码库里没有的声音和视频：WMV、WMA、TrueHD、RealVideo、RealAudio、DNxHD，别的不认识的交给 FFmpeg（`any.rs`） |
| `app/ariadne-lang` | 界面文字的译文，见[翻译](#翻译) |
| `app/ariadne-ffmpeg` | 把 `third_party/ffmpeg` 编成静态库 |

EPS、PS 和旧版 AI 由 Ghostscript 渲染，使用 `pwsh app/ghostscript.ps1` 编译；未编译时，相关测试将自动跳过。

Ariadne 是[只读的查看器](AGENTS.md)：不接受编辑、转换和导出功能，也不得在用户的文件夹中生成任何文件。

界面文字使用规范的书面用语，例如“无法打开”“未找到”“全部启用”，避免口语化表达。

## 翻译

代码中直接书写简体中文原文，译文位于 [`app/ariadne-lang/locales`](app/ariadne-lang/locales)，每种语言一个 PO 文件，可使用文本编辑器或 [Poedit](https://poedit.net) 修改：

- `{n}` 等花括号中的内容是显示时填入的数值，须原样保留，位置可以调整。
- `{n|1 page|# pages}` 表示根据数值选择不同的说法，`#` 是该数值。各语言需要几种说法，见 `app/ariadne-lang/src/lib.rs` 中的 `Plural`。
- `msgctxt` 说明文字出现的场合，不需要翻译。

照片和文档的详细信息使用另一套词表：`crates/specular-metadata/i18n/<语言>/metadata.ftl`。

在代码中新增界面文字时：

| 写法 | 用途 |
|---|---|
| `t!("打开文件")` | 取译文 |
| `t!("粗细", "中")` | 同一原文在不同场合译法不同时，在前面注明场合 |
| `tf!("第 {n} 页", n)` | 取译文并填入数值 |
| `key!("打开文件")` | 用于 `const` 表，显示时再调用 `.text()` |
| `T.t("打开文件")`、`T.f("第 {n} 页", n)` | 用于 `.slint` 文件 |

然后运行以下命令，将新增的原文加入每个 PO 文件，并补全 19 种语言的译文。如有遗漏，测试将给出提示。

```powershell
$env:ARIADNE_UPDATE_LOCALES = 1; cargo test -p ariadne-lang --test locales; $env:ARIADNE_UPDATE_LOCALES = $null
```

README 同样有 20 种语言：中文为 `README.md`，英文为 `README.en.md`，其余位于 [`translations`](translations)。修改 `README.md` 后，请同步修改其他语言的版本；结构、按键、命令或链接不一致时，测试将给出提示。截图位于 `.github/assets/ariadne`，中文以外的版本使用其中的 `en` 文件夹，设置界面的截图则每种语言各有一份。

## 提交前的检查

提交前请运行以下命令，自动检查的内容与此相同：

```powershell
cargo fmt -p ariadne -p ariadne-read -p ariadne-codecs -p ariadne-lang --check
cargo clippy -p ariadne -p ariadne-read -p ariadne-codecs -p ariadne-lang --all-targets --all-features -- -D warnings
cargo test -p ariadne -p ariadne-read -p ariadne-codecs -p ariadne-lang
```

新增的 `unsafe` 代码须说明其安全性，并登记到 [UNSAFE.md](UNSAFE.md)。`crates/` 主要为 Specular 的代码，请尽量减少改动，以便合并上游更新。

贡献内容采用所在部分的许可证：`app` 目录下以 `ariadne` 开头的包为 [GPL-3.0](LICENSE)，来自 Specular 的其余部分为 [MIT](LICENSE-MIT)。
