# 交给 Microsoft Edge 运行的组件

下面这些文件按发布时的原样用 gzip 压缩，编入 `ariadne.exe`。它们只在无窗口的 Microsoft Edge 里运行，
页面不能访问网络和用户的文件；校验值是解压以后的 SHA-256。

| 文件 | 来源 | 许可证 |
|---|---|---|
| `mermaid.min.js.gz` | [Mermaid](https://github.com/mermaid-js/mermaid) 12.4.1，npm 包 `mermaid` 的 `dist/mermaid.min.js` | [MIT](licenses/mermaid-MIT.txt)；其中附带的库见文件末尾的说明 |
| `ruffle.js.gz`、`ruffle_web_bg.wasm.gz` | [Ruffle](https://github.com/ruffle-rs/ruffle) 0.8.0，`ruffle-0.8.0-web-selfhosted.zip` | [MIT](licenses/ruffle-MIT.txt) 或 [Apache-2.0](licenses/Apache-2.0.txt) |
| `pdf.min.mjs.gz`、`pdf.worker.min.mjs.gz` | [PDF.js](https://github.com/mozilla/pdf.js) 6.5.438，npm 包 `pdfjs-dist` 的 `build` | [Apache-2.0](licenses/Apache-2.0.txt) |
| `xfa.css` | 同上，`web/pdf_viewer.css` 里显示 XFA 表单的部分 | 同上 |
| `LiberationSans-*.ttf.gz` | 同上，`standard_fonts` 里的 Liberation Sans 1.07.4；XFA 表单里没有嵌入的字体用它代替，未作修改 | [GPL-2.0，附字体例外条款](licenses/LiberationSans.txt) |

用在哪里：Mermaid 在 `src/mermaid.rs`，Ruffle 在 `src/flash.rs`，PDF.js 在 `src/xfa.rs`（只用来排 XFA
动态表单，别的 PDF 不用它）；装载 `pdf.worker.min.mjs` 时，`src/xfa/lay.js` 会改掉其中两处使表单无法
排版的错误，压缩包里的文件仍是原样。

```text
9b5293fd4b93ee841010d1089147c585d2a29a7f9605070d2a0d8d3c32f90820  mermaid.min.js
3abfdeee9373e3ad654973d31cbb255d75dfdcbf44124d5d9882f026d99bc8b7  ruffle.js
ab23c8d226603425f4f4b620aa035c64df46dba9e8149e7e33ef54e0a25547cb  ruffle_web_bg.wasm（原名 ruffle_web_bg.QDRSAAAZ.wasm）
3a88402882cfa3e7e72c2c9b5149f52f0f88baf1c5b62aa11a41abdbc2072440  pdf.min.mjs
1e64c8240e54735ec5913b37acd5134747799cb8c6bb3777c70adbc01232d2aa  pdf.worker.min.mjs
f8ace1f892b2bd9dc1792ba7f097fa7588f84fed48321480e04de5390828221f  LiberationSans-Regular.ttf
361c61b82d575c5c35fd9157fda8b0194bcfcd0d88ea8521a4fb5dd53d33dddc  LiberationSans-Bold.ttf
832b4406dbef23628800d3aaad21048534ac84d7e3ad955be83b8172ed8ef512  LiberationSans-Italic.ttf
a224075ac17495ad0a3af3bc0a419ac0704a8b3fd1095456201fb9b095fc281d  LiberationSans-BoldItalic.ttf
```
