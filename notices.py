"""Writes THIRD-PARTY-NOTICES.txt: every library inside the app, with its license texts. Run it after changing dependencies."""
import collections, json, pathlib, re, subprocess

TARGET = "x86_64-pc-windows-msvc"
run = lambda *a: subprocess.run(["cargo", *a], check=True, capture_output=True, encoding="utf-8").stdout
tree = run("tree", "-p", "kanban", "--target", TARGET, "-e", "normal", "--prefix", "none", "-f", "{p}")
used = {tuple(re.match(r"(\S+) v(\S+)", l).groups()) for l in tree.splitlines() if l}
packages = [p for p in json.loads(run("metadata", "--format-version", "1", "--filter-platform", TARGET))["packages"] if (p["name"], p["version"]) in used and p["source"]]

texts, without = collections.defaultdict(list), []
for p in sorted(packages, key=lambda p: p["name"]):
    root = pathlib.Path(p["manifest_path"]).parent
    name = f"{p['name']} {p['version']}"
    files = sorted(f for f in root.rglob("*") if f.is_file() and re.match(r"(licen[sc]e|copying|copyright|notice|unlicense|ofl)", f.name, re.I) and f.suffix.lower() in ("", ".txt", ".md") or f.is_file() and re.match(r"licen[sc]e-", f.name, re.I) and f.suffix.lower() not in (".rs", ".toml", ".html"))
    for f in files:
        text = "\n".join(l.rstrip() for l in f.read_text("utf-8", "replace").strip().splitlines())
        if name not in texts[text]:
            texts[text].append(name)
    if not files:
        without.append(name)

line = "=" * 100
out = ["Puffling is built with the open-source libraries below. Thank you to everyone who made them.", "The MPL-2.0 libraries are used unchanged; their source is at the links given.", "", line, "LIBRARIES", line]
for p in sorted(packages, key=lambda p: p["name"]):
    out.append(f"{p['name']} {p['version']} - {p['license'] or 'see its license file'} - {p['repository'] or 'https://crates.io/crates/' + p['name']}")

# Some libraries ship no license file; theirs is the standard text, found in another library's copy.
def standard(start):
    files = sorted(f for f in (pathlib.Path.home() / ".cargo/registry/src").glob("*/*/LICENSE*") if f.is_file())
    return next(t for t in (f.read_text("utf-8", "replace").strip() for f in files) if t.startswith(start) and "END OF TERMS" in t or t.startswith(start) and start.startswith("Mozilla"))
mpl, apache = standard("Mozilla Public License Version 2.0"), standard("Apache License")
own = {f"{p['name']} {p['version']}": p for p in packages}
mit = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""
for name in without:
    kind, by = own[name]["license"], ", ".join(re.sub(r"\s*<.*?>", "", a) for a in own[name]["authors"]) or "its contributors"
    if "Apache-2.0" in kind:
        texts[apache].append(name)
    elif kind == "MPL-2.0":
        texts[mpl].append(name)
    elif kind == "MIT":
        texts[f"MIT License\n\nCopyright (c) {by}\n\n{mit}"].append(name)
    elif kind == "BSL-1.0":
        texts[next(t for t in texts if t.startswith("Boost Software License"))].append(name)
    elif kind != "CC0-1.0":  # CC0 asks for nothing
        raise SystemExit(f"{name} has no license text: {kind}")

out += ["", line, "SOUNDS", line, "The card sounds are made from Casino Audio by Kenney (www.kenney.nl), given away under CC0 1.0: https://creativecommons.org/publicdomain/zero/1.0/"]

for text, names in texts.items():
    out += ["", line, ", ".join(names), line, text]
pathlib.Path("THIRD-PARTY-NOTICES.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
print(len(packages), "libraries,", len(texts), "different texts; no license file inside:", ", ".join(without))
