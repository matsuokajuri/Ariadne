"""列出编进 ariadne.exe 的全部第三方代码和它们的许可证，写到 app/THIRD-PARTY.md。

用法（在仓库根目录）：python app/third-party.py
依赖有增减时重新生成。只读 cargo 已经下载好的源码，不联网。
"""

import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
NAMES = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense|ofl)", re.I)

HEAD = """# Ariadne 使用的第三方代码

<!-- 由 app/third-party.py 生成，请勿手动修改。 -->

以下库已编入 `ariadne.exe`，分别适用各自的许可证。来自 Specular 的部分（MIT）及其附带的数据和字体见
[`packaging/THIRD-PARTY.md`](../packaging/THIRD-PARTY.md)；FFmpeg 见
[`third_party/ffmpeg`](../third_party/ffmpeg)；MIDI 音色库 MuseScore General（MIT）见
[`app/ariadne/sounds`](ariadne/sounds)；Ghostscript 为独立程序，见[主页](../README.md#许可证)。

不经 cargo 取得、另附说明的还有：

- AVS2、AVS3 和 EVC 视频解码器 [davs2](../third_party/davs2)（GPL-2.0-or-later）、
  [uavs3d](../third_party/uavs3d)（BSD-3-Clause）和 [xevd](../third_party/xevd)（BSD-3-Clause）；
- Mermaid（MIT）、Ruffle（MIT 或 Apache-2.0）、PDF.js（Apache-2.0）和 Liberation Sans 字体
  （GPL-2.0，附字体例外条款），见 [`app/ariadne-read/components`](ariadne-read/components)；
- draw.io 的图形库（Apache-2.0、CC BY 4.0），见
  [`library`](../crates/formats/specular-diagram/src/drawio/library)；
- 玻璃材质和控件、菜单的动画逐行移植自
  [Liquid Glass UI](https://github.com/bilalgursen/liquid-glass) 及其所引的项目（MIT），见
  [`liquid-glass.txt`](ariadne/licenses/liquid-glass.txt)；
- 歌词的滚动和逐字显示效果移植自 [Lyriplume](https://github.com/matsuokajuri/Lyriplume)（MIT），见
  [`lyriplume.txt`](ariadne/licenses/lyriplume.txt)；
- 参照其他项目写成的部分：Publisher 参照 libmspub（MPL-2.0），PowerPoint 95 和 4.0 参照 libmwaw
  （MPL-2.0 或 LGPL-2.1-or-later），Project 参照 mpp-reader（LGPL-3.0-or-later），具体见各文件开头。

"""


def cargo(*args):
    r = subprocess.run(["cargo", *args, "--offline"], cwd=ROOT, check=True, capture_output=True)
    return r.stdout.decode("utf-8")


def crates():
    # 只在编译时用的（过程宏、构建脚本）不会进到程序里。
    tree = cargo("tree", "-p", "ariadne", "-e", "normal,no-proc-macro", "--prefix", "none",
                 "--target", "x86_64-pc-windows-msvc", "-f", "{p}")
    used = set(re.findall(r"^(\S+) v(\S+)", tree, re.M))
    meta = json.loads(cargo("metadata", "--format-version", "1"))
    own = set(meta["workspace_members"])
    found = [p for p in meta["packages"] if p["id"] not in own and (p["name"], p["version"]) in used]
    return sorted(found, key=lambda p: (p["name"], p["version"]))


def texts(package):
    folder = Path(package["manifest_path"]).parent
    files = [f for f in folder.iterdir() if f.is_file() and NAMES.match(f.name)]
    for sub in ("LICENSES", "licenses", "license"):
        if (folder / sub).is_dir():
            files += [f for f in (folder / sub).iterdir() if f.is_file()]
    if package.get("license_file"):
        files.append(folder / package["license_file"])
    found = {}
    for f in sorted(set(files)):
        t = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n")
        t = "\n".join(l.rstrip() for l in t.split("\n")).strip("\n")
        if t and len(t) < 200_000:
            found[" ".join(t.split())] = t
    return found


def main():
    every = crates()
    same = defaultdict(list)
    whole = {}
    rows = []
    for p in every:
        name = f"{p['name']} {p['version']}"
        found = texts(p)
        for key, text in found.items():
            whole.setdefault(key, text)
            same[key].append(name)
        link = p.get("repository") or f"https://crates.io/crates/{p['name']}"
        note = "" if found else "（未附许可证全文）"
        rows.append(f"| [{p['name']}]({link}) | {p['version']} | {p.get('license') or '见全文'}{note} |")
    parts = [HEAD, f"## 共 {len(every)} 个\n\n| 名称 | 版本 | 许可证 |\n|---|---|---|\n",
             "\n".join(rows), "\n\n## 许可证全文\n"]
    for key in sorted(same, key=lambda k: (-len(same[k]), same[k])):
        fence = "`" * max(3, 1 + max((len(m) for m in re.findall(r"`+", whole[key])), default=0))
        parts.append(f"\n### {'、'.join(same[key])}\n\n{fence}text\n{whole[key]}\n{fence}\n")
    path = ROOT / "app" / "THIRD-PARTY.md"
    path.write_text("".join(parts), encoding="utf-8", newline="\n")
    print(f"{len(every)} 个库，{len(whole)} 份许可证，写到 {path.relative_to(ROOT)}", file=sys.stderr)


if __name__ == "__main__":
    main()
