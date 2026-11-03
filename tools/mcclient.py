"""A minimal Java Edition client for the facts a fake player cannot show.

A Carpet bot disconnects when it dies, so it never respawns; it cannot use
the death screen, cannot be kicked or time out as a client does, and
`mcserver.py` cannot run it on the vanilla server. This client speaks just
enough of protocol 777 (26.3, offline mode) to stay connected as a player:
it logs in, passes the configuration phase, answers keep-alives and
teleports, and sends commands and respawn requests. It reads nothing of the
world, and it does not move.

The scenario lines of `mcserver.py run` drive it:

    !client <name> join            connect and wait until in play
    !client <name> quit            close the connection
    !client <name> respawn         click Respawn on the death screen
    !client <name> cmd <command>   type `/<command>` (unsigned)
    !client <name> mute            stop answering keep-alives (a timeout)

A `!client <name> state` line prints the client's view (dead or alive, the
last health the server sent, the kick reason), for `!expect`.

The packet ids are of 26.3, from the server's data generator
(`java -DbundlerMainClass=net.minecraft.data.Main -jar server.jar --reports`,
`reports/packets.json`).
"""

from __future__ import annotations

import socket
import struct
import threading
import time
import uuid
import zlib

PROTOCOL = 777

# Handshake and login.
SB_INTENTION = 0x00
SB_LOGIN_HELLO = 0x00
SB_LOGIN_ACK = 0x03
CB_LOGIN_DISCONNECT = 0x00
CB_LOGIN_FINISHED = 0x02
CB_LOGIN_COMPRESSION = 0x03
# Configuration.
CB_CFG_DISCONNECT = 0x02
CB_CFG_FINISH = 0x03
CB_CFG_KEEP_ALIVE = 0x04
CB_CFG_PING = 0x05
CB_CFG_KNOWN_PACKS = 0x0F
CB_CFG_CODE_OF_CONDUCT = 0x14
SB_CFG_FINISH = 0x03
SB_CFG_KEEP_ALIVE = 0x04
SB_CFG_PONG = 0x05
SB_CFG_KNOWN_PACKS = 0x07
SB_CFG_ACCEPT_CODE_OF_CONDUCT = 0x09
# Play.
CB_DISCONNECT = 0x20
CB_KEEP_ALIVE = 0x2D
CB_PING = 0x3E
CB_COMBAT_KILL = 0x45
CB_POSITION = 0x49
CB_RESPAWN = 0x54
CB_START_CONFIGURATION = 0x78
CB_SET_HEALTH = 0x6A
SB_ACCEPT_TELEPORT = 0x00
SB_CHAT_COMMAND = 0x07
SB_CLIENT_COMMAND = 0x0C
SB_CONFIGURATION_ACK = 0x10
SB_KEEP_ALIVE = 0x1C
SB_PLAYER_LOADED = 0x2C
SB_PONG = 0x2D


def varint(value: int) -> bytes:
    value &= 0xFFFFFFFF
    out = bytearray()
    while True:
        byte = value & 0x7F
        value >>= 7
        if value:
            out.append(byte | 0x80)
        else:
            out.append(byte)
            return bytes(out)


def read_varint(data: bytes, pos: int = 0) -> tuple[int, int]:
    value = 0
    for shift in range(0, 35, 7):
        byte = data[pos]
        pos += 1
        value |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return value, pos
    raise ValueError("varint too long")


def string(text: str) -> bytes:
    raw = text.encode("utf-8")
    return varint(len(raw)) + raw


class Client:
    def __init__(self, name: str, port: int, timeout: float = 30.0):
        self.name = name
        self.sock = socket.create_connection(("127.0.0.1", port), timeout=timeout)
        self.sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
        self.buffer = b""
        self.threshold = -1
        self.lock = threading.Lock()
        self.in_play = threading.Event()
        self.closed = threading.Event()
        self.muted = False
        self.dead = False
        self.health: float | None = None
        self.reason = ""
        self.send(
            SB_INTENTION,
            varint(PROTOCOL) + string("127.0.0.1") + struct.pack(">H", port) + varint(2),
        )
        offline = uuid.uuid3(uuid.NAMESPACE_OID, "OfflinePlayer:" + name)
        self.send(SB_LOGIN_HELLO, string(name) + offline.bytes)
        threading.Thread(target=self._pump, daemon=True).start()
        if not self.in_play.wait(timeout):
            raise TimeoutError(f"{name} did not reach the play state: {self.reason}")

    def send(self, packet: int, payload: bytes = b"") -> None:
        body = varint(packet) + payload
        if self.threshold >= 0:
            if len(body) >= self.threshold:
                body = varint(len(body)) + zlib.compress(body)
            else:
                body = varint(0) + body
        with self.lock:
            self.sock.sendall(varint(len(body)) + body)

    def _read(self) -> tuple[int, bytes]:
        while True:
            try:
                length, pos = read_varint(self.buffer)
                if len(self.buffer) >= pos + length:
                    break
            except IndexError:
                pass
            chunk = self.sock.recv(1 << 16)
            if not chunk:
                raise ConnectionError("closed by the server")
            self.buffer += chunk
        body = self.buffer[pos : pos + length]
        self.buffer = self.buffer[pos + length :]
        if self.threshold >= 0:
            size, start = read_varint(body)
            body = zlib.decompress(body[start:]) if size else body[start:]
        packet, start = read_varint(body)
        return packet, body[start:]

    def _pump(self) -> None:
        try:
            state = self._login
            while state:
                packet, data = self._read()
                state = state(packet, data)
        except (OSError, ConnectionError, ValueError, zlib.error) as error:
            self.reason = self.reason or repr(error)
        finally:
            self.closed.set()
            self.dead = False

    def _login(self, packet: int, data: bytes):
        if packet == CB_LOGIN_COMPRESSION:
            self.threshold, _ = read_varint(data)
        elif packet == CB_LOGIN_FINISHED:
            self.send(SB_LOGIN_ACK)
            return self._configuration
        elif packet == CB_LOGIN_DISCONNECT:
            self.reason = data.decode("utf-8", "replace")
            return None
        return self._login

    def _configuration(self, packet: int, data: bytes):
        if packet == CB_CFG_KNOWN_PACKS:
            self.send(SB_CFG_KNOWN_PACKS, varint(0))
        elif packet == CB_CFG_KEEP_ALIVE:
            self.send(SB_CFG_KEEP_ALIVE, data)
        elif packet == CB_CFG_PING:
            self.send(SB_CFG_PONG, data)
        elif packet == CB_CFG_CODE_OF_CONDUCT:
            self.send(SB_CFG_ACCEPT_CODE_OF_CONDUCT)
        elif packet == CB_CFG_DISCONNECT:
            self.reason = data.decode("utf-8", "replace")
            return None
        elif packet == CB_CFG_FINISH:
            self.send(SB_CFG_FINISH)
            return self._play
        return self._configuration

    def _play(self, packet: int, data: bytes):
        if packet == CB_KEEP_ALIVE:
            if not self.muted:
                self.send(SB_KEEP_ALIVE, data)
        elif packet == CB_PING:
            self.send(SB_PONG, data)
        elif packet == CB_POSITION:
            # id, position, delta, yaw, pitch, relatives; the answer repeats
            # the id, the position and the rotation.
            teleport, start = read_varint(data)
            position = data[start : start + 24]
            rotation = data[start + 48 : start + 56]
            self.send(SB_ACCEPT_TELEPORT, varint(teleport) + position + rotation)
            if not self.in_play.is_set():
                self.send(SB_PLAYER_LOADED)
                self.in_play.set()
        elif packet == CB_SET_HEALTH:
            self.health = struct.unpack(">f", data[:4])[0]
            self.dead = self.health <= 0
        elif packet == CB_COMBAT_KILL:
            self.dead = True
        elif packet == CB_RESPAWN:
            self.dead = False
            # The client reports itself loaded after every respawn.
            self.send(SB_PLAYER_LOADED)
        elif packet == CB_START_CONFIGURATION:
            self.send(SB_CONFIGURATION_ACK)
            return self._configuration
        elif packet == CB_DISCONNECT:
            self.reason = data.decode("utf-8", "replace")
            return None
        return self._play

    def command(self, text: str) -> None:
        self.send(SB_CHAT_COMMAND, string(text))

    def respawn(self) -> None:
        self.send(SB_CLIENT_COMMAND, varint(0))

    def quit(self) -> None:
        try:
            self.sock.shutdown(socket.SHUT_RDWR)
        except OSError:
            pass
        self.sock.close()
        self.closed.wait(5)

    def state(self) -> str:
        if self.closed.is_set():
            return f"{self.name} is disconnected: {self.reason}"
        life = "dead" if self.dead else "alive"
        return f"{self.name} is {life}, health {self.health}"


def scenario_line(clients: dict[str, Client], port: int, line: str) -> list[str]:
    """One `!client <name> <verb> [<command>]` line; its output for the report."""
    parts = line.split(maxsplit=3)
    if len(parts) < 3:
        raise ValueError(f"expected `!client <name> <verb>`: {line}")
    _, name, verb = parts[:3]
    if verb == "join":
        clients[name] = Client(name, port)
        time.sleep(0.5)
        return [f"{name} is in play"]
    client = clients.get(name)
    if client is None:
        raise ValueError(f"no client {name}; `!client {name} join` first")
    if verb == "quit":
        client.quit()
        del clients[name]
        return []
    if verb == "respawn":
        client.respawn()
    elif verb == "cmd":
        if len(parts) < 4:
            raise ValueError(f"expected `!client {name} cmd <command>`")
        client.command(parts[3])
    elif verb == "mute":
        client.muted = True
    elif verb != "state":
        raise ValueError(f"unknown client verb `{verb}`")
    time.sleep(0.3)
    return [client.state()]
