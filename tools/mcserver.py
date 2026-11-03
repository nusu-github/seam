"""Drive a headless Minecraft Java Edition server for data pack tests.

    mcserver.py setup <server-dir>
        Download the server jar of VERSION from Mojang's manifest (SHA-1
        verified), accept the EULA, write server.properties for a flat,
        quiet test world.

    mcserver.py setup-carpet <server-dir>
        The second test server, for facts that need players: the Fabric
        server launcher (FABRIC_LOADER, FABRIC_INSTALLER) as server.jar,
        Carpet for VERSION from Modrinth into mods/ (SHA-512 verified),
        the EULA, and server.properties on CARPET_PORT with room for
        CARPET_PLAYERS fake players. The first `run` lets the launcher
        fetch the vanilla server jar. The shipped pack stays vanilla.

    mcserver.py run <server-dir> <scenario.txt> [--pack <dir>]... [--report <base>] [--fresh-world] [--allow-warn]
        Install the packs into world/datapacks (replacing earlier seam-*
        packs; a pack directory must be named seam-*), start the server,
        send the scenario's commands one by one, record every console
        line, stop the server, and write
        <base>.md (commands with their output and PASS/FAIL marks) and
        <base>.log (the whole console). While the server runs, its JVM's
        process id is in <server-dir>/mcserver.pid. <base> defaults to
        <server-dir>/reports/<scenario name without .txt>, inside the
        ignored server directory. --fresh-world deletes world/ first, for
        scenarios about a player's first join or a world's first load.
        The run fails on a failed expectation and on any console ERROR or
        WARN line outside BASELINE_CONSOLE (a function that does not load,
        say); --allow-warn lets extra WARN lines pass.

    mcserver.py kill <server-dir>
        Kill the JVM that `run` started for this server directory and
        left behind (the driver was killed or timed out), by the process
        id in <server-dir>/mcserver.pid, and no other Java process.

Scenario lines: a command; `# text` (kept as a heading); `!wait <seconds>`;
`!expect <text>`; `!client <name> <verb>` (a real player, see mcclient.py);
`!sprint-timeout <seconds>` (for the sprints after it, default SPRINT_TIMEOUT);
`!allow-console <text>` (console lines that contain <text> are expected
in this scenario, anywhere in it, even a function that does not load).

A `tick sprint <time>` that has not reported "Sprint completed" when the
next command, `!client` or `!expect` comes (or the scenario ends) is
waited for, and its report goes under it; the next command would cut it
short and its ms per tick would average in whatever ran after it. One
that does not finish within the timeout is stopped and counts as a FAIL.
`tick sprint stop` is sent without waiting. A sprint started by a
function is not seen.

Output goes to the step that collects it. A command or `!client` line
collects the console lines from when it is sent until none arrives for
0.4 s; a `!wait` collects what arrives while it waits. `!expect <text>`
passes when a line of the latest such block contains <text>, so output
that comes later (`schedule`d work, a `tick` or `every` entry, an
`await`) is checked by a `!wait` long enough for it and an `!expect`
after the wait; a command sent before then would collect it instead.

Time between steps is wall-clock time, not ticks: each command waits for
its 0.4 s of quiet, so two consecutive commands land at least 8 ticks
apart, and `!wait` sleeps. A scenario whose result depends on a count of
ticks (a `schedule` delay, `every`, an `await` of a time, a coroutine)
races this gap; with a short delay the scheduled work can run before the
next line arrives, and the report shows a plausible wrong value (the
Bookshelf schedule check read `cb_at_entity` 1 with 5 ticks, 0 with 40).
Such a scenario starts with `tick freeze`: commands still run while the
game is frozen, and scheduled work moves only on `tick step <n>`. A
`tick step` returns before its ticks have run (20 a second), so a
`!wait` longer than n / 20 s follows it before the results are read
(`tools/scenarios/every.txt`, `sweep.txt`).
"""

import hashlib
import os
import pathlib
import queue
import re
import shutil
import subprocess
import sys
import threading
import time

import mcclient

MANIFEST = "https://piston-meta.mojang.com/mc/game/version_manifest_v2.json"
VERSION = "26.3"
PORT = 25599
# `run` installs only packs whose directory has this prefix, and removes
# every such pack of an earlier run first.
PACK_PREFIX = "seam-"
# A `tick sprint` reports its ms per tick only when it finishes; `run`
# waits this long for that before the next step, then stops it as a FAIL.
SPRINT_START = "The game is sprinting"
SPRINT_DONE = "Sprint completed"
SPRINT_TIMEOUT = 600.0
# Console lines at WARN or above, and the JVM's own warnings, which it
# prints before the logger starts.
CONSOLE_PROBLEM = re.compile(r"^\[[^\]]*\] \[[^\]]*/(WARN|ERROR|FATAL)\]: |^WARNING: |^ERROR: ")
# What a clean run prints whatever the packs, on the vanilla `server` and
# the Carpet `server-carpet` (26.3, JDK 25, Windows): the JVM's notices on
# native access (JNA) and `sun.misc.Unsafe` (JOML), the Windows
# performance-counter lookup, the world loader's empty key layers, the
# offline-mode banner, and a pack of an earlier run that is gone.
BASELINE_CONSOLE = [
    re.compile(pattern)
    for pattern in (
        r"^WARNING: A restricted method in java\.lang\.System has been called$",
        r"^WARNING: java\.lang\.System::load has been called by com\.sun\.jna\.Native ",
        r"^WARNING: Use --enable-native-access=ALL-UNNAMED to avoid a warning ",
        r"^WARNING: Restricted methods will be blocked in a future release ",
        r"^WARNING: A terminally deprecated method in sun\.misc\.Unsafe has been called$",
        r"^WARNING: sun\.misc\.Unsafe::objectFieldOffset has been called by org\.joml\.",
        r"^WARNING: Please consider reporting this to the maintainers of class org\.joml\.",
        r"^WARNING: sun\.misc\.Unsafe::objectFieldOffset will be removed in a future release$",
        r"/(ERROR|WARN)\]: Unable to locate English counter names in registry Perflib ",
        r"/ERROR\]: No key layers in MapLike\[\{\}\]$",
        r"/WARN\]: \*\*\*\* SERVER IS RUNNING IN OFFLINE/INSECURE MODE!$",
        r"/WARN\]: The server will make no attempt to authenticate usernames\. ",
        r"/WARN\]: While this makes the game possible to play without internet access, ",
        r'/WARN\]: To change this, set "online-mode" to "true" in the server\.properties file\.$',
        r"/WARN\]: Missing data pack file/",
    )
]
# A function or data pack that does not load is never baseline.
LOAD_FAILURE = re.compile(
    r"Failed to load function |Failed to (re)?load data ?packs?|Couldn't (load|parse) "
)
# The process id of the server JVM while `run` drives it.
PID_FILE = "mcserver.pid"
PLAYERS = 2

# The second test server (Fabric + Carpet): fake players for the facts about
# advancement rewards, criteria objectives, logins and dialogs.
FABRIC_META = "https://meta.fabricmc.net/v2"
FABRIC_LOADER = "0.20.1"
FABRIC_INSTALLER = "1.1.2"
MODRINTH = "https://api.modrinth.com/v2"
CARPET_PROJECT = "carpet"
CARPET_PORT = 25598
CARPET_PLAYERS = 12
ADOPTIUM = pathlib.Path(
    r"C:\Program Files\Eclipse Adoptium\jdk-25.0.4.101-hotspot\bin\java.exe"
)
USER_AGENT = {"User-Agent": "seam-compiler-dev/0.1"}

PROPERTIES = """# seam test server (written by mcserver.py)
server-port={port}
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
max-players={players}
view-distance=4
simulation-distance=4
spawn-protection=0
max-tick-time=-1
# The server stops ticking after 60 s with nobody on it by default (#277).
pause-when-empty-seconds=-1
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


def checksum(path: pathlib.Path, algorithm: str) -> str:
    digest = hashlib.new(algorithm)
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            digest.update(chunk)
    return digest.hexdigest()


def sha1(path: pathlib.Path) -> str:
    return checksum(path, "sha1")


def download(url: str, target: pathlib.Path) -> None:
    import requests

    with requests.get(url, headers=USER_AGENT, stream=True, timeout=600) as r:
        r.raise_for_status()
        with open(target, "wb") as f:
            f.writelines(r.iter_content(1 << 20))


def write_server_files(server: pathlib.Path, port: int, players: int) -> None:
    (server / "eula.txt").write_text("eula=true\n", encoding="utf-8", newline="\n")
    (server / "server.properties").write_text(
        PROPERTIES.format(port=port, players=players), encoding="utf-8", newline="\n"
    )


def setup(server: pathlib.Path) -> None:
    import requests

    server.mkdir(parents=True, exist_ok=True)
    manifest = requests.get(MANIFEST, headers=USER_AGENT, timeout=60).json()
    entry = next(v for v in manifest["versions"] if v["id"] == VERSION)
    meta = requests.get(entry["url"], headers=USER_AGENT, timeout=60).json()
    download_info = meta["downloads"]["server"]
    jar = server / "server.jar"
    if jar.exists() and sha1(jar) == download_info["sha1"]:
        print("server.jar already present, sha1 ok")
    else:
        download(download_info["url"], jar)
        got = sha1(jar)
        if got != download_info["sha1"]:
            jar.unlink()
            sys.exit(f"sha1 mismatch: {got} != {download_info['sha1']}")
        print(f"downloaded server.jar: {jar.stat().st_size / 1e6:.1f} MB, sha1 ok")
    write_server_files(server, PORT, PLAYERS)
    print(f"version {VERSION}, java {meta['javaVersion']['majorVersion']} required")


def launcher_versions(jar: pathlib.Path) -> dict[str, str]:
    """The `install.properties` of a Fabric server launcher jar."""
    import zipfile

    try:
        with zipfile.ZipFile(jar) as z:
            text = z.read("install.properties").decode("utf-8")
    except (OSError, KeyError, zipfile.BadZipFile):
        return {}
    pairs = (line.split("=", 1) for line in text.splitlines() if "=" in line)
    return {k.strip(): v.strip() for k, v in pairs}


def setup_carpet(server: pathlib.Path) -> None:
    """Fabric + Carpet: the second test server, for facts that need players.

    The launcher jar downloads the vanilla server of VERSION on its first
    start (so the first `run` takes longer); Carpet adds `/player <name>
    spawn` and the other fake-player commands the `facts-events-*`,
    `facts-leave-*` and `facts-opt-*` scenarios use. The output of the
    compiler is unchanged: this server only observes.
    """
    import requests

    server.mkdir(parents=True, exist_ok=True)
    (server / "mods").mkdir(exist_ok=True)

    jar = server / "server.jar"
    wanted = {"fabric-loader-version": FABRIC_LOADER, "game-version": VERSION}
    have = launcher_versions(jar)
    if all(have.get(k) == v for k, v in wanted.items()):
        print(
            f"server.jar already present: Fabric launcher {FABRIC_INSTALLER}, loader {have['fabric-loader-version']}"
        )
    else:
        url = f"{FABRIC_META}/versions/loader/{VERSION}/{FABRIC_LOADER}/{FABRIC_INSTALLER}/server/jar"
        download(url, jar)
        have = launcher_versions(jar)
        if not all(have.get(k) == v for k, v in wanted.items()):
            jar.unlink()
            sys.exit(f"the launcher jar from {url} declares {have}, not {wanted}")
        print(
            f"downloaded server.jar: Fabric launcher {FABRIC_INSTALLER}, loader {FABRIC_LOADER}, game {VERSION}"
        )

    versions = requests.get(
        f"{MODRINTH}/project/{CARPET_PROJECT}/version",
        params={"game_versions": f'["{VERSION}"]', "loaders": '["fabric"]'},
        headers=USER_AGENT,
        timeout=60,
    ).json()
    releases = [v for v in versions if v["version_type"] == "release"] or versions
    if not releases:
        sys.exit(f"Modrinth lists no Carpet build for {VERSION}")
    newest = max(releases, key=lambda v: v["date_published"])
    file = next((f for f in newest["files"] if f["primary"]), newest["files"][0])
    mod = server / "mods" / file["filename"]
    if mod.exists() and checksum(mod, "sha512") == file["hashes"]["sha512"]:
        print(f"{mod.name} already present, sha512 ok")
    else:
        for old in (server / "mods").glob("fabric-carpet-*.jar"):
            old.unlink()
        download(file["url"], mod)
        got = checksum(mod, "sha512")
        if got != file["hashes"]["sha512"]:
            mod.unlink()
            sys.exit(f"sha512 mismatch for {mod.name}")
        print(f"downloaded {mod.name} (Carpet {newest['version_number']}), sha512 ok")

    write_server_files(server, CARPET_PORT, CARPET_PLAYERS)
    print(
        f"port {CARPET_PORT}, max-players {CARPET_PLAYERS}; the first `run` downloads the vanilla {VERSION} server"
    )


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
        self.pid_file = server / PID_FILE
        self.pid_file.write_text(f"{self.proc.pid}\n", encoding="utf-8", newline="\n")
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

    def until(self, text: str, timeout: float) -> tuple[list[str], bool]:
        """Lines up to the first that contains `text`, and whether it came
        within `timeout` seconds."""
        out: list[str] = []
        deadline = time.time() + timeout
        while time.time() < deadline:
            try:
                line = self.lines.get(timeout=1)
            except queue.Empty:
                continue
            if line is None:
                raise RuntimeError("the server exited")
            self.log.append(line)
            out.append(line)
            if text in line:
                return out, True
        return out, False

    def wait_for(self, text: str, timeout: float) -> str:
        out, found = self.until(text, timeout)
        if not found:
            raise TimeoutError(f"no {text!r} within {timeout}s")
        return out[-1]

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
            self.proc.wait()
        self.pid_file.unlink(missing_ok=True)
        self.drain(settle=0.5, limit=5)


def recorded_jvm(server: pathlib.Path) -> int | None:
    """The pid in <server>/mcserver.pid when that process is a live Java
    process; a pid file of a process that is gone is removed."""
    pid_file = server / PID_FILE
    try:
        pid = int(pid_file.read_text(encoding="utf-8").strip())
    except (OSError, ValueError):
        return None
    if os.name == "nt":
        out = subprocess.run(
            ["tasklist", "/FI", f"PID eq {pid}", "/FO", "CSV", "/NH"],
            capture_output=True,
            text=True,
        ).stdout
        alive = out.lower().startswith('"java')
    else:
        out = subprocess.run(
            ["ps", "-p", str(pid), "-o", "comm="], capture_output=True, text=True
        ).stdout
        alive = "java" in out
    if not alive:
        pid_file.unlink(missing_ok=True)
        return None
    return pid


def kill(server: pathlib.Path) -> int:
    pid = recorded_jvm(server)
    if pid is None:
        print(f"no server JVM recorded in {server / PID_FILE} is running")
        return 0
    if os.name == "nt":
        subprocess.run(["taskkill", "/PID", str(pid), "/T", "/F"], check=True)
    else:
        import signal

        os.kill(pid, signal.SIGKILL)
    (server / PID_FILE).unlink(missing_ok=True)
    print(f"killed the server JVM {pid} of {server}")
    return 0


def server_port(server: pathlib.Path) -> int:
    """`server-port` of the server's server.properties."""
    for line in (server / "server.properties").read_text(encoding="utf-8").splitlines():
        if line.startswith("server-port="):
            return int(line.partition("=")[2])
    return 25565


def strip_prefix(line: str) -> str:
    """`[12:34:56] [Server thread/INFO]: text` to `text`."""
    if line.startswith("[") and "]: " in line:
        head, _, text = line.partition("]: ")
        if "/INFO" in head:
            return text
        return head.split("[", 2)[-1] + ": " + text
    return line


def console_problems(
    log: list[str], allowed: list[str]
) -> tuple[list[tuple[str, bool]], list[str], list[str]]:
    """The console's problem lines as (extra lines with whether each is an
    error, lines a scenario allowed, baseline lines). A line's first
    continuation (an exception's message) is kept with it."""
    extra: list[tuple[str, bool]] = []
    allowed_lines: list[str] = []
    baseline: list[str] = []
    for i, line in enumerate(log):
        problem = CONSOLE_PROBLEM.match(line)
        if not problem:
            continue
        text = line
        following = log[i + 1].strip() if i + 1 < len(log) else ""
        if following and not log[i + 1].startswith("[") and not CONSOLE_PROBLEM.match(log[i + 1]):
            text += " | " + following
        if any(a in text for a in allowed):
            allowed_lines.append(text)
        elif not LOAD_FAILURE.search(line) and any(b.search(line) for b in BASELINE_CONSOLE):
            baseline.append(text)
        else:
            error = problem.group(1) in ("ERROR", "FATAL") or line.startswith("ERROR: ")
            extra.append((text, error))
    return extra, allowed_lines, baseline


def run(
    server: pathlib.Path,
    scenario: pathlib.Path,
    packs: list[pathlib.Path],
    report: pathlib.Path,
    fresh_world: bool = False,
    allow_warn: bool = False,
) -> int:
    pid = recorded_jvm(server)
    if pid is not None:
        print(
            f"the server JVM {pid} of an earlier run is still alive; stop it with"
            f" `python tools/mcserver.py kill {server}`",
            file=sys.stderr,
        )
        return 1
    if fresh_world and (server / "world").exists():
        shutil.rmtree(server / "world")
    datapacks = server / "world" / "datapacks"
    datapacks.mkdir(parents=True, exist_ok=True)
    for old in datapacks.iterdir():
        if old.name.startswith(PACK_PREFIX):
            if old.is_dir():
                shutil.rmtree(old)
            else:
                old.unlink()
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
        clients: dict[str, mcclient.Client] = {}
        # The command and output block of a `tick sprint` that has not
        # reported yet.
        sprint: tuple[str, list[str]] | None = None
        sprint_timeout = SPRINT_TIMEOUT
        allowed: list[str] = []

        def collected(block: list[str]) -> None:
            nonlocal sprint
            if sprint is not None and any(SPRINT_DONE in output for output in block):
                sprint = None

        def finish_sprint() -> None:
            nonlocal sprint, failures
            if sprint is None:
                return
            command, block = sprint
            sprint = None
            started = time.time()
            got, done = srv.until(SPRINT_DONE, sprint_timeout)
            if done:
                block.append(
                    f"(the runner waited {time.time() - started:.0f}s for the sprint to finish)"
                )
                block.extend(strip_prefix(output) for output in got)
                return
            block.extend(strip_prefix(output) for output in got)
            srv.send("tick sprint stop")
            block.extend(strip_prefix(output) for output in srv.drain())
            failures += 1
            results.append(("sprint", command, sprint_timeout))

        for raw in scenario.read_text(encoding="utf-8").splitlines():
            line = raw.strip()
            if not line:
                continue
            if line.startswith("#"):
                results.append(("#", line.lstrip("# ")))
            elif line.startswith("!wait"):
                seconds = float(line.split()[1])
                time.sleep(seconds)
                last = [strip_prefix(output) for output in srv.drain(settle=0.2)]
                collected(last)
                results.append(("wait", seconds, last))
            elif line.startswith("!allow-console"):
                allowed.append(line[len("!allow-console") :].strip())
            elif line.startswith("!sprint-timeout"):
                sprint_timeout = float(line.split()[1])
            elif line.startswith("!expect"):
                finish_sprint()
                text = line[len("!expect") :].strip()
                ok = any(text in output for output in last)
                failures += not ok
                results.append(("expect", text, ok))
            elif line.startswith("!client"):
                finish_sprint()
                said = mcclient.scenario_line(clients, server_port(server), line)
                last = said + [strip_prefix(output) for output in srv.drain()]
                collected(last)
                results.append(("cmd", line, last))
            else:
                if line.startswith("tick sprint stop"):
                    sprint = None
                else:
                    finish_sprint()
                srv.send(line)
                last = [strip_prefix(output) for output in srv.drain()]
                collected(last)
                results.append(("cmd", line, last))
                if re.match(r"tick sprint \d", line) and any(
                    SPRINT_START in output for output in last
                ):
                    sprint = (line, last)
                    collected(last)
        finish_sprint()
    except (RuntimeError, TimeoutError, OSError, ValueError, IndexError) as error:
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
            lines += [f"(wait {item[1]}s)"]
            lines += [f"    {output}" for output in item[2]]
            lines += [""]
        elif item[0] == "expect":
            lines += [f"{'PASS' if item[2] else 'FAIL'}: expected `{item[1]}`", ""]
        elif item[0] == "sprint":
            lines += [
                f"FAIL: `{item[1]}` did not finish within {item[2]:.0f}s and was"
                " stopped; its ms per tick is invalid",
                "",
            ]
        else:
            lines += [f"> {item[1]}"]
            lines += [f"    {output}" for output in item[2]] or ["    (no output)"]
            lines += [""]
    extra, allowed_lines, baseline = console_problems(srv.log, allowed)
    errors = sum(1 for _, error in extra if error)
    warnings = len(extra) - errors
    console_failures = errors + (0 if allow_warn else warnings)
    lines += ["## Console errors and warnings", ""]
    if extra:
        lines += ["Not in the baseline:", ""]
        lines += [f"    {'ERROR' if error else 'WARN '} {text}" for text, error in extra]
        lines += [""]
    if allowed_lines:
        lines += ["Allowed by the scenario:", ""]
        lines += [f"    {text}" for text in allowed_lines] + [""]
    lines += [f"{len(baseline)} baseline line(s) (BASELINE_CONSOLE), in the .log", ""]
    summary = (
        f"{failures} failed expectation(s); {errors} console error(s) and"
        f" {warnings} warning(s) not in the baseline"
        + (" (warnings allowed)" if allow_warn and warnings else "")
        + f"; {len(allowed_lines)} allowed, {len(baseline)} baseline"
    )
    lines += ["## Summary", "", summary, ""]
    report.with_suffix(".md").write_text(
        "\n".join(lines), encoding="utf-8", newline="\n"
    )
    report.with_suffix(".log").write_text(
        "\n".join(srv.log) + "\n", encoding="utf-8", newline="\n"
    )
    print(f"report: {report.with_suffix('.md')}")
    print(summary)
    for item in results:
        if item[0] == "expect" and not item[2]:
            print(f"FAIL: {item[1]}")
        elif item[0] == "sprint":
            print(f"FAIL: `{item[1]}` did not finish within {item[2]:.0f}s")
    for text, error in extra:
        if error or not allow_warn:
            print(f"FAIL: console {'ERROR' if error else 'WARN'}: {text}")
    return 1 if failures or console_failures else 0


def main(argv: list[str]) -> int:
    if len(argv) >= 3 and argv[1] == "setup":
        setup(pathlib.Path(argv[2]))
        return 0
    if len(argv) >= 3 and argv[1] == "setup-carpet":
        setup_carpet(pathlib.Path(argv[2]))
        return 0
    if len(argv) >= 3 and argv[1] == "kill":
        return kill(pathlib.Path(argv[2]))
    if len(argv) >= 4 and argv[1] == "run":
        server = pathlib.Path(argv[2])
        scenario = pathlib.Path(argv[3])
        packs: list[pathlib.Path] = []
        report = server / "reports" / scenario.stem
        rest = argv[4:]
        fresh_world = False
        allow_warn = False
        while rest:
            flag = rest.pop(0)
            if flag == "--pack":
                packs.append(pathlib.Path(rest.pop(0)))
            elif flag == "--report":
                report = pathlib.Path(rest.pop(0))
            elif flag == "--fresh-world":
                fresh_world = True
            elif flag == "--allow-warn":
                allow_warn = True
            else:
                sys.exit(f"unknown flag {flag}")
        for pack in packs:
            if not pack.name.startswith(PACK_PREFIX):
                sys.exit(
                    f"--pack {pack}: the directory must be named {PACK_PREFIX}*, so that"
                    f" the next run replaces it; copy or build it as"
                    f" {pack.parent / (PACK_PREFIX + pack.name)}"
                )
            if not pack.is_dir():
                sys.exit(f"--pack {pack}: not a directory")
        return run(server, scenario, packs, report, fresh_world, allow_warn)
    print(__doc__)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv))
