"""A one-connection WebSocket server on 127.0.0.1, standing in for the outpunch server (our own
code).

It completes the RFC 6455 handshake, reads the client's first message (the auth message), runs
`on_auth`, then holds the connection open: it never answers unless `on_auth` does, so the client
waits for its auth response for as long as the server holds. Standard library only. A class
because it is genuinely stateful: a listener, a server thread and one accepted connection."""

from __future__ import annotations

import base64
import contextlib
import hashlib
import json
import socket
import struct
import threading
from collections.abc import Callable
from types import TracebackType

GUID = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
IO_TIMEOUT = 10.0


class HoldingServer:
    def __init__(self, on_auth: Callable[[HoldingServer], None] | None = None) -> None:
        self._on_auth = on_auth
        self._listener = socket.socket()
        self._listener.bind(("127.0.0.1", 0))
        self._listener.listen()
        self._port: int = self._listener.getsockname()[1]
        self._conn: socket.socket | None = None
        self._closing = False
        # Set once the auth message was read and `on_auth` returned; the caller's thread uses the
        # connection only after waiting for it (`on_auth` itself runs on the server thread).
        self.handled = threading.Event()
        self.auth: dict[str, object] | None = None
        self.error: BaseException | None = None
        # Set by `drop`, before it shuts the connection down.
        self.dropped = threading.Event()
        self._thread = threading.Thread(target=self._serve, daemon=True)
        self._thread.start()

    @property
    def url(self) -> str:
        return f"ws://127.0.0.1:{self._port}/ws"

    def __enter__(self) -> HoldingServer:
        return self

    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc: BaseException | None,
        tb: TracebackType | None,
    ) -> None:
        self.close()

    def wait_handled(self, timeout: float) -> bool:
        """True once the client's auth message arrived and `on_auth` ran, within `timeout`."""
        return self.handled.wait(timeout)

    def send_text(self, text: str) -> None:
        """Send one unmasked text frame to the client."""
        payload = text.encode()
        n = len(payload)
        if n < 126:
            header = struct.pack("!BB", 0x81, n)
        elif n < 1 << 16:
            header = struct.pack("!BBH", 0x81, 126, n)
        else:
            header = struct.pack("!BBQ", 0x81, 127, n)
        self._connection().sendall(header + payload)

    def is_open(self) -> bool:
        """Whether the client's side is still open now: no EOF or reset waiting to be read."""
        conn = self._connection()
        conn.setblocking(False)
        try:
            return conn.recv(1, socket.MSG_PEEK) != b""
        except BlockingIOError:
            return True
        except ConnectionResetError:
            return False
        finally:
            conn.settimeout(IO_TIMEOUT)

    def wait_closed(self, timeout: float) -> bool:
        """True if the client closed the connection (EOF or reset) within `timeout`. Frames the
        client sends meanwhile are read and dropped."""
        conn = self._connection()
        conn.settimeout(timeout)
        try:
            while conn.recv(4096) != b"":
                pass
            return True
        except ConnectionResetError:
            return True
        except TimeoutError:
            return False
        finally:
            conn.settimeout(IO_TIMEOUT)

    def drop(self) -> None:
        """Shut the connection down both ways, so a client waiting on it reads EOF. A bound for
        tests whose client would otherwise wait for an auth reply forever."""
        self.dropped.set()
        if self._conn is not None:
            with contextlib.suppress(OSError):
                self._conn.shutdown(socket.SHUT_RDWR)

    def close(self) -> None:
        self._closing = True
        if self._conn is None and self._thread.is_alive():
            # One more connection wakes a blocked accept, which then sees `_closing`.
            try:
                socket.create_connection(("127.0.0.1", self._port), timeout=IO_TIMEOUT).close()
            except OSError:
                pass
        self._thread.join(IO_TIMEOUT)
        if self._conn is not None:
            self._conn.close()
        self._listener.close()

    def _connection(self) -> socket.socket:
        if self._conn is None:
            raise RuntimeError("the server has no connection yet")
        return self._conn

    def _serve(self) -> None:
        try:
            conn, _ = self._listener.accept()
            if self._closing:
                conn.close()
                return
            conn.settimeout(IO_TIMEOUT)
            self._conn = conn
            _handshake(conn)
            self.auth = json.loads(_read_frame(conn))
            if self._on_auth is not None:
                self._on_auth(self)
            self.handled.set()
        except BaseException as e:  # noqa: BLE001 - reported to the test through `error`
            self.error = e


def auth_error(server: HoldingServer, message: str) -> None:
    """Reject the client's auth with `message`, as the outpunch server does."""
    server.send_text(json.dumps({"type": "auth_error", "message": message}))


def _handshake(conn: socket.socket) -> None:
    request = b""
    while b"\r\n\r\n" not in request:
        chunk = conn.recv(4096)
        if not chunk:
            raise ConnectionError("client closed during the handshake")
        request += chunk
    headers = dict(
        (name.strip().lower(), value.strip())
        for name, _, value in (
            line.partition(":") for line in request.decode("latin-1").split("\r\n")[1:]
        )
    )
    key = headers.get("sec-websocket-key", "")
    accept = base64.b64encode(hashlib.sha1((key + GUID).encode()).digest()).decode()
    conn.sendall(
        (
            "HTTP/1.1 101 Switching Protocols\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Accept: {accept}\r\n\r\n"
        ).encode()
    )


def _read_frame(conn: socket.socket) -> str:
    """One client frame's payload, unmasked, as text."""
    second = _recv_exact(conn, 2)[1]
    n = second & 0x7F
    if n == 126:
        (n,) = struct.unpack("!H", _recv_exact(conn, 2))
    elif n == 127:
        (n,) = struct.unpack("!Q", _recv_exact(conn, 8))
    mask = _recv_exact(conn, 4) if second & 0x80 else b"\0\0\0\0"
    payload = _recv_exact(conn, n)
    return bytes(b ^ mask[i % 4] for i, b in enumerate(payload)).decode()


def _recv_exact(conn: socket.socket, n: int) -> bytes:
    data = b""
    while len(data) < n:
        chunk = conn.recv(n - len(data))
        if not chunk:
            raise ConnectionError("client closed mid-frame")
        data += chunk
    return data
