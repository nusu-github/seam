"""Drive a headless Minecraft Java Edition server for data pack tests.

    mcserver.py setup <server-dir>
        Download the server jar of VERSION from Mojang's manifest (SHA-1
        verified), accept the EULA, write server.properties for a flat,
        quiet test world.

    mcserver.py run <server-dir> <scenario.txt> [--pack <dir>]... [--report <base>]
        Install the packs into world/datapacks (replacing earlier seam-*
        packs), start the server, send the scenario's commands one by one,
        record every console line, stop the server, and write
        <base>.md (commands with their output and PASS/FAIL marks) and
        <base>.log (the whole console).

Scenario lines: a command; `# text` (kept as a heading); `!wait <seconds>`;
`!expect <text>` (passes when the previous command's output contains it).
"""

import hashlib
import os
import pathlib
import queue
import shutil
import subprocess
import sys
import threading
import time

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
VERSION = "26.3"
ADOPTIUM = pathlib.Path(
    r"C:\Program Files\Eclipse Adoptium\jdk-25.0.4.101-hotspot\bin\java.exe"
)
USER_AGENT = {"User-Agent": "seam-compiler-dev/0.1"}

PROPERTIES = """# seam test server (written by mcserver.py)
server-port=25599
online-mode=false
enforce-secure-profile=false
level-name=world
level-type=minecraft\\:flat
generate-structures=false
spawn-monsters=false
spawn-animals=false
spawn-npcs=false
difficulty=normal
gamemode=creative
max-players=2
view-distance=4
simulation-distance=4
spawn-protection=0
max-tick-time=-1
enable-command-block=true
function-permission-level=4
sync-chunk-writes=false
enable-jmx-monitoring=false
enable-rcon=false
enable-query=false
enable-status=true
white-list=false
log-ips=false
motd=seam test server
"""


def java() -> str:
    """`JAVA_HOME`, then the Adoptium JDK 25 of the development machine, then `PATH`."""
    home = os.environ.get("JAVA_HOME")
    if home:
        return str(pathlib.Path(home) / "bin" / "java")
    if ADOPTIUM.exists():
        return str(ADOPTIUM)
    return "java"


def sha1(path: pathlib.Path) -> str:
    digest = hashlib.sha1()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def setup(server: pathlib.Path) -> None:
    import requests

    server.mkdir(parents=True, exist_ok=True)
    manifest = requests.get(MANIFEST, headers=USER_AGENT, timeout=60).json()
    entry = next(v for v in manifest["versions"] if v["id"] == VERSION)
    meta = requests.get(entry["url"], headers=USER_AGENT, timeout=60).json()
    download = meta["downloads"]["server"]
    jar = server / "server.jar"
    if jar.exists() and sha1(jar) == download["sha1"]:
        print("server.jar already present, sha1 ok")
    else:
        with requests.get(
            download["url"], headers=USER_AGENT, stream=True, timeout=600
        ) as r:
            r.raise_for_status()
            with open(jar, "wb") as f:
                f.writelines(r.iter_content(1 << 20))
        got = sha1(jar)
        if got != download["sha1"]:
            jar.unlink()
            sys.exit(f"sha1 mismatch: {got} != {download['sha1']}")
        print(f"downloaded server.jar: {jar.stat().st_size / 1e6:.1f} MB, sha1 ok")
    (server / "eula.txt").write_text("eula=true\n", encoding="utf-8", newline="\n")
    (server / "server.properties").write_text(
        PROPERTIES, encoding="utf-8", newline="\n"
    )
    print(f"version {VERSION}, java {meta['javaVersion']['majorVersion']} required")


class Server:
    def __init__(self, server: pathlib.Path):
        self.proc = subprocess.Popen(
            [
                java(),
                "-Xms1G",
                "-Xmx2G",
                "-Dstdout.encoding=UTF-8",
                "-jar",
                "server.jar",
                "nogui",
            ],
            cwd=server,
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            text=True,
            encoding="utf-8",
            errors="replace",
            bufsize=1,
        )
        self.lines: queue.Queue[str | None] = queue.Queue()
        self.log: list[str] = []
        threading.Thread(target=self._pump, daemon=True).start()

    def _pump(self) -> None:
        assert self.proc.stdout is not None
        for line in self.proc.stdout:
            self.lines.put(line.rstrip("\r\n"))
        self.lines.put(None)

    def drain(self, settle: float = 0.4, limit: float = 5.0) -> list[str]:
        """Lines until none arrives for `settle` seconds, at most `limit`."""
        out: list[str] = []
        deadline = time.time() + limit
        while time.time() < deadline:
            try:
                line = self.lines.get(timeout=settle)
            except queue.Empty:
                break
            if line is None:
                break
            out.append(line)
            self.log.append(line)
        return out

    def wait_for(self, text: str, timeout: float) -> str:
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                line = self.lines.get(timeout=1)
            except queue.Empty:
                continue
            if line is None:
                raise RuntimeError("the server exited")
            self.log.append(line)
            if text in line:
                return line
        raise TimeoutError(f"no {text!r} within {timeout}s")

    def send(self, command: str) -> None:
        assert self.proc.stdin is not None
        self.proc.stdin.write(command + "\n")
        self.proc.stdin.flush()

    def stop(self) -> None:
        try:
            self.send("stop")
            self.proc.wait(timeout=120)
        except (OSError, ValueError, subprocess.TimeoutExpired):
            self.proc.kill()
        self.drain(settle=0.5, limit=5)


def strip_prefix(line: str) -> str:
    """`[12:34:56] [Server thread/INFO]: text` to `text`."""
    if line.startswith("[") and "]: " in line:
        head, _, text = line.partition("]: ")
        if "/INFO" in head:
            return text
        return head.split("[", 2)[-1] + ": " + text
    return line


def run(
    server: pathlib.Path,
    scenario: pathlib.Path,
    packs: list[pathlib.Path],
    report: pathlib.Path,
) -> int:
    datapacks = server / "world" / "datapacks"
    datapacks.mkdir(parents=True, exist_ok=True)
    for old in datapacks.iterdir():
        if old.name.startswith("seam-"):
            shutil.rmtree(old)
    for pack in packs:
        shutil.copytree(pack, datapacks / pack.name)
    started = time.time()
    srv = Server(server)
    results: list[tuple] = []
    failures = 0
    try:
        done = srv.wait_for("Done (", timeout=300)
        results.append(
            (
                "#",
                f"server ready after {time.time() - started:.0f}s: {strip_prefix(done)}",
            )
        )
        time.sleep(1.0)
        srv.drain(settle=0.3, limit=2)
        last: list[str] = []
        for raw in scenario.read_text(encoding="utf-8").splitlines():
            line = raw.strip()
            if not line:
                continue
            if line.startswith("#"):
                results.append(("#", line.lstrip("# ")))
            elif line.startswith("!wait"):
                seconds = float(line.split()[1])
                time.sleep(seconds)
                srv.drain(settle=0.2, limit=1)
                results.append(("wait", seconds))
            elif line.startswith("!expect"):
                text = line[len("!expect") :].strip()
                ok = any(text in output for output in last)
                failures += not ok
                results.append(("expect", text, ok))
            else:
                srv.send(line)
                last = [strip_prefix(output) for output in srv.drain()]
                results.append(("cmd", line, last))
    except (RuntimeError, TimeoutError, OSError, ValueError) as error:
        results.append(("#", f"ABORTED: {error!r}"))
        failures += 1
    finally:
        srv.stop()

    report.parent.mkdir(parents=True, exist_ok=True)
    installed = ", ".join(pack.name for pack in packs) or "no pack"
    lines = [f"# {scenario.name} on {installed}", ""]
    for item in results:
        if item[0] == "#":
            lines += [f"## {item[1]}", ""]
        elif item[0] == "wait":
            lines += [f"(wait {item[1]}s)", ""]
        elif item[0] == "expect":
            lines += [f"{'PASS' if item[2] else 'FAIL'}: expected `{item[1]}`", ""]
        else:
            lines += [f"> {item[1]}"]
            lines += [f"    {output}" for output in item[2]] or ["    (no output)"]
            lines += [""]
    errors = [l for l in srv.log if "ERROR" in l or "WARN" in l]
    lines += (
        ["## Console errors and warnings", ""] + [f"    {l}" for l in errors] + [""]
    )
    lines += [
        "## Summary",
        "",
        f"{failures} failed expectation(s); {len(errors)} console error/warning line(s)",
        "",
    ]
    report.with_suffix(".md").write_text(
        "\n".join(lines), encoding="utf-8", newline="\n"
    )
    report.with_suffix(".log").write_text(
        "\n".join(srv.log) + "\n", encoding="utf-8", newline="\n"
    )
    print(f"report: {report.with_suffix('.md')}")
    print(
        f"{failures} failed expectation(s); {len(errors)} console error/warning line(s)"
    )
    for item in results:
        if item[0] == "expect" and not item[2]:
            print(f"FAIL: {item[1]}")
    return 1 if failures else 0


def main(argv: list[str]) -> int:
    if len(argv) >= 3 and argv[1] == "setup":
        setup(pathlib.Path(argv[2]))
        return 0
    if len(argv) >= 4 and argv[1] == "run":
        server = pathlib.Path(argv[2])
        scenario = pathlib.Path(argv[3])
        packs: list[pathlib.Path] = []
        report = pathlib.Path(argv[3]).with_suffix("")
        rest = argv[4:]
        while rest:
            flag = rest.pop(0)
            if flag == "--pack":
                packs.append(pathlib.Path(rest.pop(0)))
            elif flag == "--report":
                report = pathlib.Path(rest.pop(0))
            else:
                sys.exit(f"unknown flag {flag}")
        return run(server, scenario, packs, report)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
