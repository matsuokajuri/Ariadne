"""Packs draw.io's stencils and the drawing code of its shapes into library.gz.

python make.py WEBAPP OUT      (WEBAPP: src/main/webapp of a draw.io checkout, see README.md)

One line a stencil:  = name TAB width height aspect line-width TAB background TAB foreground
One line a script:   ! name TAB defaults TAB code
"""

import gzip
import re
import sys
from pathlib import Path
from xml.etree import ElementTree

STENCILS = ["stencils/aws4.xml", "stencils/cisco19.xml", "stencils/flowchart.xml",
            "stencils/basic.xml", "stencils/arrows.xml", "stencils/cisco/*.xml"]
SCRIPTS = ["mxAWS4", "mxArrows", "mxBasic", "mxCisco19", "mxFlowchart"]


def num(v):
    s = f"{float(v):.3f}".rstrip("0").rstrip(".")
    return "0" if s in ("-0", "") else re.sub(r"^(-?)0\.", r"\1.", s)


def steps(node):
    """The steps of a stencil: a letter and its values each."""
    out = []
    for e in node:
        a = e.attrib
        n = lambda *names: ",".join(num(a.get(k, 0)) for k in names)
        match e.tag:
            case "path":
                out += ["P", *steps(e)]
            case "move":
                out.append("M" + n("x", "y"))
            case "line":
                out.append("L" + n("x", "y"))
            case "curve":
                out.append("C" + n("x1", "y1", "x2", "y2", "x3", "y3"))
            case "quad":
                out.append("Q" + n("x1", "y1", "x2", "y2"))
            case "arc":
                out.append("A" + n("rx", "ry", "x-axis-rotation", "large-arc-flag", "sweep-flag", "x", "y"))
            case "close":
                out.append("Z")
            case "rect":
                out.append("R" + n("x", "y", "w", "h"))
            case "roundrect":
                out.append("O" + n("x", "y", "w", "h", "arcsize"))
            case "ellipse":
                out.append("E" + n("x", "y", "w", "h"))
            case "fill" | "stroke" | "fillstroke":
                out.append({"fill": "f", "stroke": "s", "fillstroke": "b"}[e.tag])
            case "fillcolor" | "strokecolor" | "fontcolor":
                out.append({"f": "c", "s": "k", "o": "t"}[e.tag[0 if e.tag[1] != "o" else 1]] + a["color"])
            case "fontsize":
                out.append("z" + num(a["size"]))
            case "strokewidth":
                out.append("w" + num(a["width"]) + (",1" if a.get("fixed") == "1" else ""))
            case "dashed":
                out.append("d" + a["dashed"])
            case "dashpattern":
                if re.fullmatch(r"[\d. ]+", a.get("pattern", "")):
                    out.append("p" + ",".join(map(num, a["pattern"].split())))
            case "linejoin":
                out.append("j" + a["join"])
            case "linecap":
                out.append("e" + a["cap"])
            case "miterlimit":
                out.append("m" + num(a["limit"]))
            case "alpha" | "fillalpha" | "strokealpha":
                out.append({"alpha": "a", "fillalpha": "x", "strokealpha": "y"}[e.tag] + num(a["alpha"]))
            case "save":
                out.append("S")
            case "restore":
                out.append("U")
            case "text":
                words = a["str"].replace("\\", "").replace(" ", "\\")
                out.append("T" + n("x", "y") + f",{a.get('align', 'left')},{a.get('valign', 'top')},{words}")
            case "fontfamily":
                pass
            case tag:
                raise SystemExit(f"unknown step {tag}")
    return out


def stencils(root):
    for pattern in STENCILS:
        for f in sorted(root.glob(pattern)):
            r = ElementTree.parse(f).getroot()
            for s in r.iter("shape"):
                name = f"{r.get('name')}.{s.get('name').replace(' ', '_')}".lower()
                fixed = "f" if s.get("aspect") == "fixed" else "v"
                width = s.get("strokewidth", "1")
                parts = [" ".join(steps(s.find(k) if s.find(k) is not None else []))
                         for k in ("background", "foreground")]
                size = f"{num(s.get('w', 100))} {num(s.get('h', 100))} {fixed} "
                size += "-" if width == "inherit" else num(width)
                yield "\t".join([f"={name}", size, *parts])


def block(t, i):
    """The end of the braces that open at t[i]."""
    depth, j = 0, i
    while True:
        c = t[j]
        if c in "\"'":
            j = t.index(c, j + 1)
        depth += {"{": 1, "}": -1}.get(c, 0)
        j += 1
        if depth == 0:
            return j


def squeeze(code):
    out = ""
    for k in re.findall(r"'[^']*'|\"[^\"]*\"|[A-Za-z_$][\w$]*|\d+\.?\d*|\.\d+|[=!]==?|[<>]=|&&|\|\||\+\+|\S", code):
        out += (" " if re.search(r"[\w$]$", out) and re.match(r"[\w$]", k) else "") + k
    return out


def scripts(root):
    for f in SCRIPTS:
        t = (root / "shapes" / f"{f}.js").read_text(encoding="utf-8")
        t = re.sub(r"/\*.*?\*/", "", t, flags=re.S)
        t = re.sub(r"(?m)(^|[^:'\"])//.*$", r"\1", t)
        for m in re.finditer(r"registerShape\((\w+)\.prototype\.cst\.(\w+),", t):
            cls = m[1]
            names = re.search(cls + r"\.prototype\.cst\s*=\s*\{(.*?)\}", t, re.S)[1]
            name = re.search(m[2] + r"\s*:\s*'([^']+)'", names)[1]
            paint = re.search(cls + r"\.prototype\.paintVertexShape\s*=\s*function\s*\(c, x, y, w, h\)\s*", t)
            if not paint:
                continue
            code = t[paint.end():block(t, paint.end())]
            made = re.search(r"function\s+" + cls + r"\s*\([^)]*\)\s*", t)
            made = t[made.end():block(t, made.end())]
            values = {k: v for k, v in re.findall(r"this\.(\w+)\s*=\s*([\d.]+);", made)
                      if re.search(rf"\bthis\.{k}\b", code)}
            yield "\t".join([f"!{name}", ",".join(f"{k}={v}" for k, v in values.items()), squeeze(code)])


root, out = Path(sys.argv[1]), Path(sys.argv[2])
lines = [*stencils(root), *scripts(root)]
text = "\n".join(lines) + "\n"
out.write_bytes(gzip.compress(text.encode(), 9, mtime=0))
print(len(lines), len(text), out.stat().st_size)
