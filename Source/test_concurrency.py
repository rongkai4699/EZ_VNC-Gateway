"""Exercise real Agent/Gateway binaries in isolated loopback folders; no services."""
import argparse
from pathlib import Path
from concurrent.futures import ThreadPoolExecutor
import json, os, queue, shutil, socket, socketserver, subprocess, tempfile, threading, time, uuid

ROOT = Path(__file__).resolve().parents[1]
parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--tunnel", type=Path, help="Use the same built tunnel for both roles")
args = parser.parse_args()
AGENT = args.tunnel or ROOT / "Release/bin/tunnel/VncTunnel.exe"
GATEWAY = args.tunnel or ROOT / "Release/bin/tunnel/VncTunnel.exe"
work = Path(tempfile.gettempdir()) / ("vnc-agent-capacity-" + uuid.uuid4().hex)
work.mkdir()
processes = []
handles = []
release = threading.Event()
lock = threading.Lock()
active = 0
peak = 0

class Target(socketserver.BaseRequestHandler):
    def handle(self):
        global active, peak
        with lock:
            active += 1
            peak = max(peak, active)
        try:
            self.request.settimeout(30)
            self.request.sendall(b"RFB 003.008\n")
            while True:
                data = self.request.recv(65536)
                if not data: break
                self.request.sendall(data)
        finally:
            with lock: active -= 1

class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]

def launch(name, executable, config):
    folder = work / name
    folder.mkdir()
    target = folder / "VncTunnel.exe"
    try: os.link(executable, target)
    except OSError: shutil.copyfile(executable, target)
    (folder / "config.json").write_text(json.dumps(config), encoding="utf-8")
    log = (folder / "output.txt").open("wb")
    handles.append(log)
    process = subprocess.Popen([str(target)], cwd=folder, stdout=log, stderr=subprocess.STDOUT,
                               creationflags=subprocess.CREATE_NO_WINDOW)
    processes.append(process)
    return process

def exact(sock, length):
    data = bytearray()
    while len(data) < length:
        part = sock.recv(length - len(data))
        if not part: raise RuntimeError("Tunnel closed early")
        data.extend(part)
    return bytes(data)

try:
    target = Server(("127.0.0.1", 0), Target)
    threading.Thread(target=target.serve_forever, daemon=True).start()
    tunnel, viewer = port(), port()
    cfg = dict(Role="A", UseHttp=True, Token="capacity-fixture-key", TunnelPort=tunnel,
               ViewerListenAddress="127.0.0.1", LocalPort=viewer)
    a = launch("A", GATEWAY, cfg)
    deadline = time.monotonic() + 20
    while True:
        try:
            with socket.create_connection(("127.0.0.1", tunnel), timeout=.2): break
        except OSError:
            assert a.poll() is None, "Gateway exited"
            assert time.monotonic() < deadline, "Gateway startup timed out"
            time.sleep(.1)
    bcfg = dict(Role="B", UseHttp=True, Token=cfg["Token"], TunnelPort=tunnel,
                AHost="127.0.0.1", CHost="127.0.0.1", CPort=target.server_address[1])
    # Omit TunnelWorkers to test the new default of sixteen.
    b = launch("B", AGENT, bcfg)
    ready = queue.Queue()
    def session(index):
        try:
            with socket.create_connection(("127.0.0.1", viewer), timeout=15) as sock:
                sock.settimeout(15)
                assert exact(sock, 12) == b"RFB 003.008\n"
                payload = bytes((index + i) % 251 for i in range(196608))
                sock.sendall(payload)
                assert exact(sock, len(payload)) == payload
                ready.put((index, None))
                release.wait(20)
        except Exception as error:
            ready.put((index, type(error).__name__ + ": " + str(error)))
            raise
    with ThreadPoolExecutor(max_workers=16) as pool:
        futures = [pool.submit(session, i) for i in range(16)]
        try:
            results = [ready.get(timeout=20) for _ in range(16)]
            assert all(error is None for _, error in results), results
            assert peak == 16, ("Concurrent target connections", peak)
            with socket.create_connection(("127.0.0.1", viewer), timeout=2) as extra:
                extra.settimeout(2)
                try: assert extra.recv(1) == b"", "Gateway accepted a seventeenth channel"
                except ConnectionResetError: pass
        finally:
            release.set()
        for future in futures: future.result()
    assert a.poll() is None and b.poll() is None
    assert "16 HTTP workers" in (work / "B/output.txt").read_text(encoding="utf-8", errors="replace")
    for invalid in [0, 17]:
        invalid_cfg = dict(bcfg, TunnelWorkers=invalid)
        process = launch("invalid-" + str(invalid), AGENT, invalid_cfg)
        assert process.wait(timeout=10) == 1
        assert "TunnelWorkers must be between 1 and 16" in (work / ("invalid-" + str(invalid)) / "output.txt").read_text(encoding="utf-8", errors="replace")
    print("PASS: sixteen simultaneous real HTTP tunnels, large payload integrity, Gateway channel 17 rejected, invalid capacity rejected.")
finally:
    release.set()
    for process in processes:
        if process.poll() is None: process.terminate()
    for process in processes:
        try: process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill(); process.wait()
    for handle in handles: handle.close()
    if 'target' in globals(): target.shutdown(); target.server_close()
    assert work.resolve().parent == Path(tempfile.gettempdir()).resolve()
    shutil.rmtree(work)
