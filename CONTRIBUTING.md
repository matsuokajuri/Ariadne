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

另外三个包也是 Ariadne 自己的：

| 位置 | 内容 |
|---|---|
| `app/ariadne-read` | 读各种文档：文字、代码、网页、办公文档、字体、STEP、IGES、DWG、EPS |
| `app/ariadne-codecs` | 解码库里没有的声音和视频：WMV、WMA、TrueHD、RealVideo、RealAudio、DNxHD，别的不认识的交给 FFmpeg（`any.rs`） |
| `app/ariadne-ffmpeg` | 把 `third_party/ffmpeg` 编成静态库 |

EPS、PS 和旧版 AI 由 Ghostscript 渲染，使用 `pwsh app/ghostscript.ps1` 编译；未编译时，相关测试将自动跳过。

Ariadne 是[只读的查看器](AGENTS.md)：不接受编辑、转换和导出功能，也不得在用户的文件夹中生成任何文件。

界面文字使用规范的书面用语，例如“无法打开”“未找到”“全部启用”，避免口语化表达。

提交前请运行以下命令，自动检查的内容与此相同：

```powershell
cargo fmt -p ariadne -p ariadne-read -p ariadne-codecs --check
cargo clippy -p ariadne -p ariadne-read -p ariadne-codecs --all-targets --all-features -- -D warnings
cargo test -p ariadne -p ariadne-read -p ariadne-codecs
```

新增的 `unsafe` 代码须说明其安全性，并登记到 [UNSAFE.md](UNSAFE.md)。`crates/` 主要为 Specular 的代码，请尽量减少改动，以便合并上游更新。

贡献内容采用所在部分的许可证：`app/ariadne`、`app/ariadne-read` 和 `app/ariadne-codecs` 为 [GPL-3.0](LICENSE)，来自 Specular 的其余部分为 [MIT](LICENSE-MIT)。
