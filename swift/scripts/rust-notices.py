"""Writes the Rust section of ThirdPartyNotices.txt from Cargo.lock and the pinned toolchain.

--check changes nothing and fails when the committed section is out of date.
"""

import difflib
import html
import json
import re
import subprocess
import sys
from collections import defaultdict
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
NOTICES = ROOT / "swift/Resources/ThirdPartyNotices.txt"
COMMAND = "python3 swift/scripts/rust-notices.py"
TARGET = "aarch64-apple-darwin"
SHIPPED = ["kanban-cli", "kanban-hook", "kanban-ffi"]

STD_OWN_CRATES = {
    "alloc", "compiler_builtins", "core", "panic_abort", "panic_unwind", "proc_macro", "profiler_builtins",
    "rustc_std_workspace_alloc", "rustc_std_workspace_core", "rustc_std_workspace_std", "std", "std_detect",
    "sysroot", "test", "unwind",
}

RULE = "=" * 72
THIN_RULE = "-" * 72
HEADING = f"{RULE}\nRust crates and the Rust standard library\n{RULE}\n"
INTRO = """
The app, kan, and kanban-hook contain code from the open source packages below.
Where a package offers a choice of licenses that includes MIT, Kanban uses it under MIT.
Each license text follows the names of the packages it applies to.

Kanban uses the crates unchanged. The source code of each crate, including those under the
Mozilla Public License, is at https://crates.io/crates/<name>. Cargo.lock in
https://github.com/benny123tw/kanban names the exact versions.

swift/scripts/rust-notices.py writes this section, so edit the script instead.
"""

LICENSE_FILE = re.compile(r"(un)?licen[cs]e|copying|copyright|notice", re.I)
SOURCE_SUFFIXES = {".rs", ".c", ".h", ".inl", ".S", ".pl"}
NOT_LINKED = {"tests", "benches", "examples"}
COMMENT = re.compile(r"^\s*(//|/?\*|#|@|;)")
COPYRIGHT = re.compile(
    r"(?:Portions )?copyright (?:\(c\)|©|ⓒ|\d{4}|(?-i:[A-Z][a-z]+ [A-Z][a-z]+)).*", re.I
)
MPL_HEADER = re.compile(r"/\* (This Source Code Form is subject to the terms of the Mozilla.*?) ?\*/", re.S)


def run(*command):
    return subprocess.run(command, cwd=ROOT, check=True, stdout=subprocess.PIPE, encoding="utf-8").stdout


def read(path):
    return path.read_text(encoding="utf-8", errors="replace")


def linked_packages():
    # `cargo metadata` unifies features over the whole workspace, so its graph holds crates
    # that no shipped binary links. `cargo tree` resolves the shipped packages alone.
    tree = run(
        "cargo", "tree", "--locked", "--target", TARGET, "-e", "normal,no-proc-macro",
        *(arg for name in SHIPPED for arg in ("-p", name)), "--prefix", "none", "-f", "{p}",
    )
    linked = {tuple(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    metadata = json.loads(
        run("cargo", "metadata", "--locked", "--filter-platform", TARGET, "--format-version", "1")
    )
    packages = {(p["name"], "v" + p["version"]): p for p in metadata["packages"]}
    return [packages[key] for key in sorted(linked) if packages[key]["source"]]


def package_files(root):
    for path in sorted(root.rglob("*")):
        if path.is_file() and not NOT_LINKED.intersection(path.relative_to(root).parts):
            yield path


def offers_mit(expression):
    return " AND " not in expression and "MIT" in re.split(r" OR |/", expression)


def license_texts(package, rust_mit):
    """The texts of a package, as pairs of a label and the text."""
    root = Path(package["manifest_path"]).parent
    expression = package["license"] or ""
    files = [p for p in package_files(root) if p.suffix not in SOURCE_SUFFIXES and LICENSE_FILE.match(p.name)]
    if offers_mit(expression):
        files = [p for p in files if "MIT" in p.name.upper()] or files
    if files:
        return [(p.relative_to(root).as_posix() if len(files) > 1 else "", read(p)) for p in files]
    if expression == "MPL-2.0":
        header = MPL_HEADER.search(read(root / "src/lib.rs"))
        if header:
            return [("", re.sub(r"\n \* ?", "\n", header[1]))]
    if offers_mit(expression):
        return [("its package has no license file or copyright line", rust_mit)]
    sys.exit(f"{package['name']} {package['version']} ({expression}) has no license file. "
             f"Find its terms, then teach {Path(__file__).name} where they are.")


def source_copyrights(package, texts):
    """Copyright lines in the comments of a package that its license files leave out."""
    known = " ".join(" ".join(text.split()) for _, text in texts)
    found = set()
    for path in package_files(Path(package["manifest_path"]).parent):
        if path.suffix not in SOURCE_SUFFIXES:
            continue
        for line in read(path).splitlines():
            match = COMMENT.match(line) and COPYRIGHT.search(line)
            if match:
                notice = " ".join(match[0].split()).replace(" See the COPYRIGHT", "")
                if notice.rstrip(".") not in known:
                    found.add(notice)
    return found


def crate_texts(document):
    """The MIT texts per crate in one of the toolchain's COPYRIGHT files."""
    crates = defaultdict(set)
    for block in document.split("<h3>📦 ")[1:]:
        name = re.match(r"(.+?)-\d", block)[1]
        for file, text in re.findall(r"<code>([^<]*)</code></summary>\s*<pre>(.*?)</pre>", block, re.S):
            if "MIT" in file.upper():
                crates[name].add(html.unescape(text))
    return crates


def standard_library(sysroot, rust_mit):
    """The texts and copyright lines of the standard library and the crates inside it."""
    documents = sysroot / "share/doc/rust"
    library = read(documents / "COPYRIGHT-library.html")
    # COPYRIGHT-library.html leaves out some crates that std uses for backtraces, but
    # COPYRIGHT.html, for the whole toolchain, names other versions of them.
    crates = {**crate_texts(read(documents / "COPYRIGHT.html")), **crate_texts(library)}

    texts = [("Rust standard library", "", rust_mit),
             ("Rust standard library", "Unicode data", read(documents / "licenses/Unicode-3.0.txt"))]
    archives = (sysroot / f"lib/rustlib/{TARGET}/lib").glob("lib*.rlib")
    for archive in sorted({p.name[3:].rsplit("-", 1)[0] for p in archives} - STD_OWN_CRATES):
        name = next((name for name in crates if name.replace("-", "_") == archive), None)
        if name is None:
            sys.exit(f"The toolchain has no MIT license text for {archive}, which its standard library contains.")
        texts += ((name, "in the Rust standard library", text) for text in sorted(crates[name]))

    in_tree = library.split('id="in-tree-files"')[1].split('id="out-of-tree-dependencies"')[0]
    copyrights = set()
    for block in in_tree.split("<b>File/Directory:</b>")[1:]:
        if "fuchsia" not in block:
            copyrights.update(f"Copyright {html.unescape(c)}" for c in re.findall(r"<b>Copyright:</b> (.*?)</p>", block))
    return texts, copyrights


def rust_section():
    sysroot = Path(run("rustc", "--print", "sysroot").strip())
    rust_mit = read(sysroot / "share/doc/cargo/LICENSE-MIT")
    texts, copyrights = standard_library(sysroot, rust_mit)
    extra = defaultdict(set, {"Rust standard library": copyrights})
    for package in linked_packages():
        found = license_texts(package, rust_mit)
        texts += ((package["name"], label, text) for label, text in found)
        extra[package["name"]] |= source_copyrights(package, found)

    groups = {}
    for name, label, text in texts:
        if not text.strip():
            sys.exit(f"A license text of {name} is empty.")
        lines = "\n".join(line.rstrip() for line in text.splitlines()).strip("\n")
        names, _ = groups.setdefault(" ".join(text.split()), (set(), lines))
        names.add(f"{name} ({label})" if label else name)

    section = [HEADING + INTRO]
    for names, text in sorted((sorted(names, key=str.lower), text) for names, text in groups.values()):
        section.append(f"{THIN_RULE}\n" + "\n".join(names) + f"\n{THIN_RULE}\n\n{text}\n")
    section.append(f"{THIN_RULE}\nCopyright lines in source files\n{THIN_RULE}\n\n"
                   "These packages name further copyright holders in their source files. The license of\n"
                   "the package, above, applies to them.\n")
    for name in sorted(filter(extra.get, extra), key=str.lower):
        section.append(name + "\n" + "".join(f"  {line}\n" for line in sorted(extra[name])))
    return "\n".join(section)


def main():
    if sys.argv[1:] not in ([], ["--check"]):
        sys.exit(f"Usage: {COMMAND} [--check]")
    committed = read(NOTICES)
    updated = committed.split(HEADING)[0].rstrip("\n") + "\n\n" + rust_section()
    if not sys.argv[1:]:
        NOTICES.write_text(updated, encoding="utf-8")
    elif committed != updated:
        sys.stdout.writelines(difflib.unified_diff(
            committed.splitlines(True), updated.splitlines(True), "committed", "from Cargo.lock"))
        sys.exit(f"::error::{NOTICES.relative_to(ROOT)} is out of date. Run {COMMAND} and commit the result.")


main()
