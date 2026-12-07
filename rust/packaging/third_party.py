import json
import os
import re
import subprocess
import sys

TARGETS = {
    "Linux": ["x86_64-unknown-linux-gnu"],
    "Windows": ["x86_64-pc-windows-gnu", "x86_64-pc-windows-msvc"],
    "macOS": ["x86_64-apple-darwin", "aarch64-apple-darwin"],
}
LICENSE_FILE = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)([-_.].*)?$", re.I)
HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(HERE)
ROOT = "cp2077-save-manager"


def metadata(target):
    out = subprocess.run(
        ["cargo", "metadata", "--offline", "--locked", "--format-version", "1", "--filter-platform", target],
        cwd=CRATE, capture_output=True, text=True, check=True,
    )
    return json.loads(out.stdout)


def shipped(meta):
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    root = meta["resolve"]["root"]
    seen, todo = set(), [root]
    while todo:
        node = nodes[todo.pop()]
        for dep in node["deps"]:
            kinds = {k.get("kind") for k in dep.get("dep_kinds", [])}
            if kinds and kinds <= {"dev"}:
                continue
            if dep["pkg"] not in seen:
                seen.add(dep["pkg"])
                todo.append(dep["pkg"])
    return seen


def license_texts(pkg):
    folder = os.path.dirname(pkg["manifest_path"])
    names = sorted(n for n in os.listdir(folder) if LICENSE_FILE.match(n) and os.path.isfile(os.path.join(folder, n)))
    extra = pkg.get("license_file")
    if extra and os.path.basename(extra) not in names and os.path.isfile(os.path.join(folder, extra)):
        names.append(extra)
    texts = []
    for name in names:
        with open(os.path.join(folder, name), encoding="utf-8", errors="replace") as f:
            text = f.read().replace("\r\n", "\n").strip()
        if text:
            texts.append((os.path.basename(name), text))
    return texts


def lock_packages():
    with open(os.path.join(CRATE, "Cargo.lock"), encoding="utf-8") as f:
        body = f.read()
    found = []
    for block in body.split("[[package]]")[1:]:
        name = re.search(r'^name = "([^"]+)"', block, re.M)
        version = re.search(r'^version = "([^"]+)"', block, re.M)
        if name and version and name.group(1) != ROOT:
            found.append("{} {}".format(name.group(1), version.group(1)))
    return sorted(found)


def main():
    crates, texts, text_index = {}, [], {}
    for os_name, targets in TARGETS.items():
        for target in targets:
            meta = metadata(target)
            packages = {p["id"]: p for p in meta["packages"]}
            for pkg_id in sorted(shipped(meta)):
                pkg = packages[pkg_id]
                key = (pkg["name"], pkg["version"])
                entry = crates.get(key)
                if entry is None:
                    refs = []
                    for name, text in license_texts(pkg):
                        if text not in text_index:
                            text_index[text] = len(texts)
                            texts.append({"file": name, "text": text})
                        refs.append(text_index[text])
                    entry = {
                        "name": pkg["name"],
                        "version": pkg["version"],
                        "license": pkg.get("license") or ("see " + os.path.basename(pkg["license_file"]) if pkg.get("license_file") else ""),
                        "url": pkg.get("repository") or pkg.get("homepage") or "https://crates.io/crates/" + pkg["name"],
                        "os": [],
                        "texts": refs,
                    }
                    crates[key] = entry
                if os_name not in entry["os"]:
                    entry["os"].append(os_name)
    ordered = sorted(crates.values(), key=lambda c: (c["name"].lower(), c["version"]))
    os.makedirs(os.path.join(CRATE, "assets"), exist_ok=True)
    with open(os.path.join(CRATE, "assets", "third_party.json"), "w", encoding="utf-8") as f:
        json.dump({"crates": ordered, "texts": texts}, f, ensure_ascii=False, separators=(",", ":"))
        f.write("\n")
    with open(os.path.join(CRATE, "assets", "third_party.lock"), "w", encoding="utf-8") as f:
        f.write("\n".join(lock_packages()) + "\n")
    lines = [
        "# Third-party licenses",
        "",
        "Cyberpunk 2077 Save Manager is built with these open-source Rust crates. Each one keeps its own license. Every crate is listed with the license files it ships; each license text is printed once under License texts and linked from the crates that ship it. Generated from Cargo.lock by `packaging/third_party.py`.",
        "",
        "## Crates",
        "",
    ]
    for c in ordered:
        refs = ", ".join("[{}](#text-{})".format(texts[r]["file"], r + 1) for r in c["texts"]) or "the published crate ships no license file"
        only = "" if len(c["os"]) == len(TARGETS) else " {} only.".format(" and ".join(c["os"]))
        lines.append("- **{} {}**: {} ({}). License files: {}.{}".format(
            c["name"], c["version"], c["license"] or "license not stated in the crate", c["url"], refs, only).replace("..", "."))
    lines.append("")
    lines.append("## License texts")
    lines.append("")
    for i, t in enumerate(texts):
        users = ["{} {}".format(c["name"], c["version"]) for c in ordered if i in c["texts"]]
        lines.append('<a id="text-{}"></a>'.format(i + 1))
        lines.append("")
        lines.append("### {}. {}".format(i + 1, t["file"]))
        lines.append("")
        lines.append("Shipped by: " + ", ".join(users))
        lines.append("")
        lines.append("```text")
        lines.append(t["text"].replace("```", "'''"))
        lines.append("```")
        lines.append("")
    with open(os.path.join(CRATE, "THIRD-PARTY-LICENSES.md"), "w", encoding="utf-8") as f:
        f.write("\n".join(lines).rstrip() + "\n")
    missing = [c["name"] for c in ordered if not c["texts"]]
    print("{} crates, {} license texts, {} crates without a license file".format(len(ordered), len(texts), len(missing)))
    if missing:
        print("without a file: " + ", ".join(missing))
    return 0


if __name__ == "__main__":
    sys.exit(main())
