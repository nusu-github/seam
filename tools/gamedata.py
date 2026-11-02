"""Embed the command tree and the registries of Java Edition in `seam-mc`.

    gamedata.py generate <server-dir> [--out crates/seam-mc/data]
        Run the data generator of <server-dir>/server.jar (`--reports`) and
        write <out>/<version>/commands.json, the Brigadier command tree
        reduced to what the compiler reads (node type, children, parser,
        properties, executable, redirect), and registries.json, the
        code-defined registries the compiler checks ids against. Both carry
        a `_source` record: the game version, the jar's SHA-1 and the date.
        The jar is the one `mcserver.py setup` downloads; Java 25 is found as
        mcserver.py finds it.

    gamedata.py check-latest [--data crates/seam-mc/data]
        Compare the embedded game versions with the latest release in
        Mojang's manifest and exit 1 when a newer release exists, so that a
        weekly workflow notices a game update (#13).

    gamedata.py grammar [--data crates/seam-mc/data] [--check]
        Write the vanilla command names of the newest embedded version into
        the two patterns of the VS Code grammar that recognise a command
        line (editors/vscode/syntaxes/seam.tmLanguage.json, #49), so that
        the editor and the compiler agree on what a command is; `generate`
        does this too. `--check` exits 1 when the grammar is out of date.

The two files are game data of Minecraft (see NOTICE), regenerated, never
edited by hand.
"""

from __future__ import annotations

import datetime
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import urllib.request
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import mcserver  # noqa: E402  (java(), sha1(), MANIFEST, USER_AGENT)

# The code-defined registries that command arguments name through a
# `minecraft:resource*` parser, or through the id part of an item stack, a
# block state or a particle, and the two that scoreboard criteria name.
# Data-driven registries (enchantments, damage
# types, biomes, ...) are not in the generator's registries.json and are
# never checked (spec 3.11).
REGISTRIES = [
    "minecraft:attribute",
    "minecraft:block",
    "minecraft:custom_stat",
    "minecraft:entity_type",
    "minecraft:item",
    "minecraft:mob_effect",
    "minecraft:particle_type",
    "minecraft:point_of_interest_type",
    "minecraft:stat_type",
]

NODE_KEYS = ("type", "parser", "properties", "executable", "redirect")


def minimise(node: dict) -> dict:
    """The node with only the keys the compiler reads, children sorted."""
    out = {key: node[key] for key in NODE_KEYS if key in node}
    if "children" in node:
        out["children"] = {
            name: minimise(child) for name, child in sorted(node["children"].items())
        }
    return out


def jar_version(jar: pathlib.Path) -> str:
    with zipfile.ZipFile(jar) as z:
        names = z.namelist()
        if "version.json" in names:
            return json.loads(z.read("version.json"))["id"]
        # The bundler jar lists its server jar as `<sha256>\t<version>\t<path>`.
        listing = z.read("META-INF/versions.list").decode("utf-8")
        return listing.split()[1]


def write_json(path: pathlib.Path, value: dict) -> None:
    text = json.dumps(value, separators=(",", ":"), ensure_ascii=False) + "\n"
    path.write_text(text, encoding="utf-8", newline="\n")
    print(f"wrote {path} ({path.stat().st_size / 1024:.0f} KB)")


def generate(server: pathlib.Path, out: pathlib.Path) -> int:
    jar = server / "server.jar"
    if not jar.exists():
        sys.exit(f"no {jar}; run `python tools/mcserver.py setup {server}` first")
    version = jar_version(jar)
    with tempfile.TemporaryDirectory(prefix="seam-gamedata-") as tmp:
        log = pathlib.Path(tmp) / "generator.log"
        with open(log, "w", encoding="utf-8") as sink:
            subprocess.run(
                [
                    mcserver.java(),
                    "-DbundlerMainClass=net.minecraft.data.Main",
                    "-jar",
                    str(jar.resolve()),
                    "--reports",
                    "--output",
                    tmp,
                ],
                check=True,
                cwd=tmp,
                stdout=sink,
                stderr=subprocess.STDOUT,
            )
        reports = pathlib.Path(tmp) / "reports"
        tree = json.loads((reports / "commands.json").read_text(encoding="utf-8"))
        registries = json.loads((reports / "registries.json").read_text(encoding="utf-8"))
    source = {
        "game_version": version,
        "jar_sha1": mcserver.sha1(jar),
        "generated": datetime.date.today().isoformat(),
        "generator": "java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar --reports",
    }
    target = out / version
    target.mkdir(parents=True, exist_ok=True)
    write_json(target / "commands.json", {"_source": source, "tree": minimise(tree)})
    missing = [name for name in REGISTRIES if name not in registries]
    if missing:
        sys.exit(f"registries missing from the report: {missing}")
    kept = {name: sorted(registries[name]["entries"]) for name in REGISTRIES}
    write_json(target / "registries.json", {"_source": source, "registries": kept})
    roots = len(tree["children"])
    print(f"game version {version}: {roots} root commands, {len(kept)} registries")
    if GRAMMAR.exists():
        grammar(out, GRAMMAR, check=False)
    return 0


GRAMMAR = pathlib.Path("editors/vscode/syntaxes/seam.tmLanguage.json")

# The `begin` patterns of the grammar's two command rules, with `__C__` for
# the alternation of command names (syntax 6.1): a statement that starts
# with a command name is a command unless the name is followed by an
# assignment operator or directly by `(`, `.` or `[`; and `result of` /
# `success of` take a command to the end of the line. Four names are also
# Seam keywords, and the keyword wins where the parser reads it: `return`
# always (the vanilla `return` is not available, syntax 6.1), `tick`
# before `{`, `tag` before an identifier (a field), `summon` before a class
# name (UpperCamelCase by convention).
COMMAND_LINE_BEGIN = (
    r"^\s*(?!return\b)(?!tick\s*\{)(?!tag\s+[A-Za-z_])(?!summon\s+[A-Z])"
    r"(?!(?:__C__)\s*(?:[-+*/%]?=(?!=)))(?!(?:__C__)[(.\[])\b(__C__)\b"
)
COMMAND_RESULT_BEGIN = r"\b(result|success)\s+(of)\s+(__C__)\b"


def grammar(data: pathlib.Path, path: pathlib.Path, check: bool) -> int:
    version = sorted(p.name for p in data.iterdir() if p.is_dir())[-1]
    tree = json.loads((data / version / "commands.json").read_text(encoding="utf-8"))["tree"]
    # Longer names first, so that `ban-ip` is not read as `ban`.
    names = sorted(tree["children"], key=lambda name: (-len(name), name))
    alternation = "|".join(re.escape(name) for name in names)
    doc = json.loads(path.read_text(encoding="utf-8"))
    rules = doc["repository"]
    wanted = {
        "command-line": COMMAND_LINE_BEGIN.replace("__C__", alternation),
        "command-result": COMMAND_RESULT_BEGIN.replace("__C__", alternation),
    }
    stale = [rule for rule, begin in wanted.items() if rules[rule].get("begin") != begin]
    if check:
        if stale:
            print(f"{path} is out of date ({', '.join(stale)}): run `gamedata.py grammar`")
            return 1
        print(f"{path} names the {len(names)} commands of {version}")
        return 0
    for rule, begin in wanted.items():
        rules[rule]["begin"] = begin
    path.write_text(json.dumps(doc, indent=2, ensure_ascii=False) + "\n", encoding="utf-8", newline="\n")
    print(f"{path}: {len(names)} command names of {version}")
    return 0


def check_latest(data: pathlib.Path) -> int:
    request = urllib.request.Request(mcserver.MANIFEST, headers=mcserver.USER_AGENT)
    with urllib.request.urlopen(request, timeout=60) as response:
        manifest = json.load(response)
    latest = manifest["latest"]["release"]
    embedded = sorted(p.name for p in data.iterdir() if p.is_dir())
    for version in embedded:
        source = json.loads((data / version / "commands.json").read_text(encoding="utf-8"))
        recorded = source["_source"]["game_version"]
        if recorded != version:
            print(f"{version}/commands.json records game version {recorded}")
            return 1
    if latest in embedded:
        print(f"latest release {latest} is embedded ({', '.join(embedded)})")
        return 0
    print(
        f"latest release is {latest}; embedded: {', '.join(embedded)}. "
        "Run the scenarios on it, then `gamedata.py generate` and raise "
        "max_format (design D1)."
    )
    return 1


def main(argv: list[str]) -> int:
    if len(argv) >= 2 and argv[0] == "generate":
        out = pathlib.Path("crates/seam-mc/data")
        rest = argv[2:]
        while rest:
            flag = rest.pop(0)
            if flag == "--out":
                out = pathlib.Path(rest.pop(0))
            else:
                sys.exit(f"unknown argument {flag}")
        return generate(pathlib.Path(argv[1]), out)
    if argv and argv[0] == "check-latest":
        data = pathlib.Path("crates/seam-mc/data")
        rest = argv[1:]
        while rest:
            flag = rest.pop(0)
            if flag == "--data":
                data = pathlib.Path(rest.pop(0))
            else:
                sys.exit(f"unknown argument {flag}")
        return check_latest(data)
    if argv and argv[0] == "grammar":
        data = pathlib.Path("crates/seam-mc/data")
        check = False
        rest = argv[1:]
        while rest:
            flag = rest.pop(0)
            if flag == "--data":
                data = pathlib.Path(rest.pop(0))
            elif flag == "--check":
                check = True
            else:
                sys.exit(f"unknown argument {flag}")
        return grammar(data, GRAMMAR, check)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
