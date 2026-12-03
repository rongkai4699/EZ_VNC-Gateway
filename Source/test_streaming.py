"""Loopback tests and optional latency measurements using the portable binaries."""
import argparse
from collections import deque
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import json
import os
import random
import select
import shutil
import socket
import socketserver
import statistics
import subprocess
import tempfile
import threading
import time

ROOT = Path(__file__).resolve().parents[1]
NEW = ROOT / "Release/bin/tunnel/VncTunnel.exe"
LEGACY = ROOT / "Legacy/VncTunnel.exe"
HOST = "127.0.0.1"
KEY = "loopback-stream-fixture"
PAYLOAD = bytes(range(256)) * 8192


def exact(sock, size):
    result = bytearray()
    while len(result) < size:
        data = sock.recv(min(65536, size - len(result)))
        if not data:
            raise EOFError("Tunnel ended before delivering all bytes")
        result.extend(data)
    return result


class Echo(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            self.request.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            self.request.settimeout(15)
            self.request.sendall(b"RFB 003.008\n")
            while action := self.request.recv(1):
                if action == b"P":
                    self.request.sendall(b"p")
                elif action == b"B":
                    self.request.sendall(PAYLOAD)
                elif action == b"X":
                    sender = threading.Thread(target=self.request.sendall, args=(PAYLOAD,))
                    sender.start()
                    assert exact(self.request, len(PAYLOAD)) == PAYLOAD
                    sender.join(timeout=20)
                    assert not sender.is_alive()
                    self.request.sendall(b"x")
        except (OSError, EOFError):
            pass


class DelayLink(socketserver.BaseRequestHandler):
    def handle(self):
        try:
            with socket.create_connection((HOST, self.server.destination), timeout=3) as remote:
                client = self.request
                for sock in (client, remote):
                    sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
                    sock.settimeout(5)
                queues = {client: deque(), remote: deque()}
                other = {client: remote, remote: client}
                request_tail = b""
                while True:
                    now = time.perf_counter()
                    for sock, queue in queues.items():
                        while queue and queue[0][0] <= now:
                            _, data = queue.popleft()
                            sock.sendall(data)
                    deadlines = [queue[0][0] for queue in queues.values() if queue]
                    timeout = max(0, min(deadlines) - time.perf_counter()) if deadlines else .25
                    sources = [sock for sock in queues if len(queues[other[sock]]) < 128]
                    if not sources:
                        time.sleep(timeout)
                        continue
                    ready, _, _ = select.select(sources, [], [], timeout)
                    for sock in ready:
                        data = sock.recv(65536)
                        if not data:
                            return
                        if self.server.block_upgrade and sock == client:
                            # The Agent may reuse a keep-alive connection after /v7/work.
                            request = request_tail + data
                            if b"GET /v8/session/" in request:
                                client.sendall(b"HTTP/1.1 426 Upgrade Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                                return
                            request_tail = request[-20:]
                        queues[other[sock]].append((time.perf_counter() + self.server.delay, data))
        except (OSError, EOFError):
            pass


class Listener(socketserver.ThreadingTCPServer):
    daemon_threads = True


def serve(handler, destination=0, delay=0, block_upgrade=False):
    server = Listener((HOST, 0), handler)
    server.destination, server.delay, server.block_upgrade = destination, delay, block_upgrade
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return server


def free_port():
    with socket.socket() as sock:
        sock.bind((HOST, 0))
        return sock.getsockname()[1]


def launch(work, binary, settings, children, handles):
    folder = work / settings["Role"]
    folder.mkdir()
    executable = folder / "VncTunnel.exe"
    try:
        os.link(binary, executable)
    except OSError:
        shutil.copyfile(binary, executable)
    (folder / "config.json").write_text(json.dumps(settings), encoding="utf-8")
    log = (folder / "output.log").open("wb")
    handles.append(log)
    process = subprocess.Popen([str(executable)], cwd=folder, stdin=subprocess.DEVNULL,
                               stdout=log, stderr=subprocess.STDOUT,
                               creationflags=subprocess.CREATE_NO_WINDOW)
    children.append(process)
    return process


def exercise(work, name, gateway, agent, *, delay=0, blocked=False, agent_stream=True,
             expected="WebSocket forwarding session", benchmark=False, duplex=False):
    folder = work / name
    folder.mkdir()
    viewer_port, tunnel_port = free_port(), free_port()
    echo = serve(Echo)
    link = serve(DelayLink, tunnel_port, delay, blocked)
    children, handles = [], []
    try:
        process = launch(folder, gateway, dict(Role="A", UseHttp=True, Token=KEY,
                         LocalPort=viewer_port, TunnelPort=tunnel_port, ViewerListenAddress=HOST),
                         children, handles)
        deadline = time.perf_counter() + 15
        while True:
            try:
                with socket.create_connection((HOST, tunnel_port), timeout=.25):
                    break
            except OSError:
                assert process.poll() is None and time.perf_counter() < deadline
                time.sleep(.05)
        launch(folder, agent, dict(Role="B", UseHttp=True, Token=KEY, AHost=HOST,
               TunnelPort=link.server_address[1], CHost=HOST, CPort=echo.server_address[1],
               TunnelWorkers=8, EnableStreaming=agent_stream), children, handles)
        with socket.create_connection((HOST, viewer_port), timeout=15) as viewer:
            viewer.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
            assert exact(viewer, 12) == b"RFB 003.008\n"
            if benchmark:
                randomizer = random.Random(612)
                times = []
                for _ in range(16):
                    time.sleep(randomizer.uniform(.085, .255))
                    start = time.perf_counter()
                    viewer.sendall(b"P")
                    assert exact(viewer, 1) == b"p"
                    times.append((time.perf_counter() - start) * 1000)
            start = time.perf_counter()
            viewer.sendall(b"B")
            assert exact(viewer, len(PAYLOAD)) == PAYLOAD
            throughput = len(PAYLOAD) * 8 / (time.perf_counter() - start) / 1e6
            if duplex:
                viewer.sendall(b"X")
                with ThreadPoolExecutor(max_workers=1) as pool:
                    sent = pool.submit(viewer.sendall, PAYLOAD)
                    assert exact(viewer, len(PAYLOAD)) == PAYLOAD
                    assert exact(viewer, 1) == b"x"
                    sent.result(timeout=15)
        agent_log = (folder / "B/output.log").read_text(encoding="utf-8", errors="replace")
        assert expected in agent_log, (name, agent_log[-1500:])
        if blocked:
            assert "WebSocket upgrade unavailable; using v7 HTTP polling" in agent_log
        if benchmark:
            print(f"PASS: {name} at {delay * 2000:g} ms nominal RTT: "
                  f"median {statistics.median(times):.1f} ms, max {max(times):.1f} ms, "
                  f"2 MiB {throughput:.2f} Mbps", flush=True)
        else:
            print("PASS:", name, flush=True)
    finally:
        for process in reversed(children):
            if process.poll() is None:
                process.terminate()
        for process in children:
            process.wait(timeout=5)
        for handle in handles:
            handle.close()
        for server in (link, echo):
            server.shutdown()
            server.server_close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--tunnel", type=Path, default=NEW)
    parser.add_argument("--legacy", type=Path, default=LEGACY)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="vnc-tunnel-stream-") as directory:
        work = Path(directory).resolve()
        assert work.parent == Path(tempfile.gettempdir()).resolve()
        exercise(work, "new stream", args.tunnel, args.tunnel, delay=.05, benchmark=True, duplex=True)
        exercise(work, "v7 forced", args.tunnel, args.tunnel, delay=.05, agent_stream=False,
                 expected="HTTP forwarding session", benchmark=True)
        exercise(work, "upgrade blocked", args.tunnel, args.tunnel, blocked=True,
                 expected="HTTP forwarding session")
        if args.legacy.is_file():
            exercise(work, "old Gateway", args.legacy, args.tunnel, expected="HTTP forwarding session")
            exercise(work, "old Agent", args.tunnel, args.legacy, expected="HTTP forwarding session")
        else:
            print("SKIP: pass --legacy with a v7 binary to test legacy interoperability.")
