# 参与开发

有问题、有想法、发现放不了的文件，都请[提一个 issue](https://github.com/matsuokajuri/Ariadne/issues)。安全问题不要公开提，见 [SECURITY.md](SECURITY.md)。

## 反馈问题时请写上

- 做了什么、看到了什么、本来以为会怎样；
- Windows 版本和显卡型号；
- 是哪种文件。能附上文件或一小段最好，但请先确认可以公开。

解码方面的问题，先用原版 [Specular](https://github.com/amazynk/specular) 打开同一个文件试试。如果它也不行，那是解码库的问题，两边都需要知道，请在 issue 里写明。

## 改代码

怎么编译见 [README](README.md#自己编译)。界面和操作都在 `app/ariadne`：

| 位置 | 内容 |
|---|---|
| `ui/*.slint` | 界面：窗口、各个页面、按钮和颜色 |
| `src/input.rs` | 所有按键和滚轮的意思。只在这里决定，别处不判断按键 |
| `src/app.rs` | 打开文件、切换页面、连接界面和播放 |
| `src/playing.rs`、`src/sound.rs` | 播放、暂停、快进和声音 |
| `src/roll.rs`、`src/lyrics.rs`、`src/subs.rs` | MIDI 卷帘、歌词、字幕 |

提交之前请跑一遍，自动检查跑的也是这些：

```powershell
cargo fmt -p ariadne --check
cargo clippy -p ariadne --all-targets --all-features -- -D warnings
cargo test -p ariadne
```

新加的 `unsafe` 要写清楚为什么安全，并登记到 [UNSAFE.md](UNSAFE.md)。`crates/` 里大多是 Specular 的代码，尽量少改，这样以后好合并它的更新。

你的贡献同样按 [MIT 许可证](LICENSE)发布。
