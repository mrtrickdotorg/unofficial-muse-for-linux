"""Offline host behavior: no network, no credentials, no real session."""
import importlib.util
import itertools
import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[1]


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, ROOT / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


_socket_counter = itertools.count()


def short_runtime_dir(cleanup):
    """A short per-test XDG_RUNTIME_DIR base for the host socket.

    AF_UNIX paths cap at 107 usable chars, so a long TMPDIR (or a deep
    HOME) blows the socket budget when the runtime dir nests under a
    temp dir. Both ends derive the same path from this base, so
    shortening only the base keeps client and host in agreement.
    """
    tag = "umfl-sock-{}-{}".format(os.getpid(), next(_socket_counter))
    for base in ("/tmp", tempfile.gettempdir()):
        path = pathlib.Path(base, tag)
        try:
            path.mkdir(mode=0o700)
        except OSError:
            continue
        cleanup(lambda: shutil.rmtree(path, ignore_errors=True))
        return str(path)
    raise AssertionError("no writable temp base for the host socket")


class FakeBridge:
    """The bridge's adapter and refusals, with a client that never connects."""

    def __init__(self, rows, cookies_file):
        from contextlib import contextmanager
        self.rows = rows
        self.cookies_file = cookies_file
        self.clients = 0
        self.thread_calls = 0
        self.fail_threads_next = False
        self.history_calls = 0
        self.fail_history_next = False
        self.fail_send_next = False
        self.sends = []
        self.session_dirs = []
        self._contextmanager = contextmanager
        self.bridge = load("account_bridge_for_host", "muse_account_bridge.py")
        self.BridgeFailure = self.bridge.BridgeFailure
        self.timing_log = self.bridge.timing_log
        self.parse_pairs = self.bridge.parse_pairs
        self.classify_exception = self.bridge.classify_exception
        self.error_response = self.bridge.error_response
        self.validate_request = self.bridge.validate_request
        self.__dict__["validate_request"] = self.validate_request
        self.Adapter = self.bridge.Adapter

    def secure_config(self, config_dir, *, restore_missing=False):
        self.session_dirs.append(str(config_dir))
        bridge = self

        @self._contextmanager
        def scope():
            yield {"cookies_file": bridge.cookies_file, "node_id": "test"}

        return scope()

    def community_client(self, config):
        self.clients += 1
        fake = self

        class Client:
            def status(self):
                return {"ok": True, "authenticated": True, "vm_id": "vm-1",
                        "identity": {"name": "Test User"}}

            def history(self, thread=None, limit=20):
                fake.history_calls += 1
                if fake.fail_history_next:
                    fake.fail_history_next = False
                    raise RuntimeError("SECRET")
                rows = list(fake.rows)
                if fake.sends:
                    rows.append({"message_id": "new", "seq": 2, "role": "user",
                                 "text": "hello"})
                return rows

            def send(self, message, thread=None, fire_and_forget=True,
                     wait_seconds=0, device_id=None):
                fake.sends.append({"message": message, "thread": thread})
                if fake.fail_send_next:
                    fake.fail_send_next = False
                    raise RuntimeError("SECRET")
                return {"ok": True, "sent": True}

            def threads(self, include_archived=False):
                fake.thread_calls += 1
                if fake.fail_threads_next:
                    fake.fail_threads_next = False
                    raise RuntimeError("SECRET")
                return [{"session_id": "thread-1", "title": "Example",
                         "archived": False, "updated_at": "2026-10-17T00:00:00Z"}]

            @fake._contextmanager
            def gateway_scope(self, config):
                # The host holds this open for the connection's lifetime.
                yield object()

        return Client()


class HostTests(unittest.TestCase):
    def host(self, warm_reads=False):
        tmp = tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or pathlib.Path.home())
        self.addCleanup(tmp.cleanup)
        root = pathlib.Path(tmp.name)
        jar = root / "cookies.txt"
        jar.write_bytes(b"first")
        fake = FakeBridge([{"message_id": "m1", "seq": 1, "role": "user", "text": "hi"}], str(jar))
        module = load("account_host_under_test", "muse_account_host.py")
        host = module.Host(str(root), bridge=fake, warm_reads=warm_reads)
        self.addCleanup(host.close)
        return module, host, fake, jar, root

    def test_connect_restores_a_missing_jar_before_opening_the_gateway(self):
        from unittest.mock import Mock, patch

        _, host, fake, jar, root = self.host()
        jar.unlink()
        fake.secure_config = fake.bridge.secure_config
        keyring = Mock()
        keyring.load.return_value = {
            "value": "OFFLINE-FIXTURE", "http_only": False, "expires": "1800000000",
        }
        # The bridge tests cover path validation. Open just this test's private
        # directory so the host test is independent of the runner's TMPDIR.
        def fixture_directory(path):
            self.assertEqual(pathlib.Path(path), root)
            return os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)

        with patch.object(fake.bridge, "_keyring", return_value=keyring), \
             patch.object(fake.bridge, "secure_directory", side_effect=fixture_directory):
            reply = host.handle_line(b'{"op":"connect"}')
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 1)
        self.assertEqual(jar.stat().st_mode & 0o777, 0o600)
        keyring.load.assert_called_once_with(str(root))

    def test_repeated_requests_share_one_held_connection(self):
        _, host, fake, _jar, _ = self.host()
        for _ in range(3):
            reply = host.handle_line(json.dumps({"op": "history", "limit": 20}).encode())
            self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 1)

    def test_a_wait_gets_its_own_connection_so_a_send_never_queues_behind_it(self):
        _, host, fake, _jar, _ = self.host()
        host.handle_line(json.dumps({"op": "history", "limit": 20}).encode())
        host.handle_line(json.dumps({"op": "watch", "limit": 20, "timeout": 1}).encode())
        self.assertEqual(fake.clients, 2)

    def test_chat_status_subscribe_uses_the_background_connection(self):
        _, host, fake, _jar, _ = self.host()

        class OkAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                return {"ok": True}

        fake.Adapter = OkAdapter
        fake.validate_request = lambda request: None
        reply = host.handle_line(json.dumps({
            "op": "subscribe", "method": "chat.subscribe",
            "body": {"capabilities": {}}, "limit": 20,
        }).encode())
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 1)
        self.assertIs(host.connection("subscribe"), host.stream)
        self.assertIsNot(host.connection("subscribe"), host.control)
        self.assertIsNot(host.connection("subscribe"), host.background)
        self.assertIs(host.connection("activity"), host.background)

    def test_a_background_poll_gets_its_own_connection_so_a_click_never_queues_behind_it(self):
        # op-timing-7 (Nov 13, 2026): an activity answer holds the
        # gateway ~4.1s and a running call is never preempted, so on
        # the shared connection every history read queued behind the
        # poll in flight. The poll now opens a second held
        # connection of its own, and the timing line names it.
        import pathlib
        _module, host, fake, _jar, root = self.host()

        class OkAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                return {"ok": True}

        fake.Adapter = OkAdapter
        host.handle_line(json.dumps({"op": "history", "limit": 20}).encode())
        self.assertEqual(fake.clients, 1)
        reply = host.handle_line(json.dumps({"op": "activity", "timeout": 1000}).encode())
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 2)
        log = pathlib.Path(root, "op-timing.log").read_text()
        self.assertIn("host op=activity conn=background", log)
        self.assertIn("host op=history conn=control", log)

    def test_a_pre_dispatch_failure_reconnects_and_dispatches_exactly_once(self):
        # A held connection that has gone stale must not cost the message: the
        # baseline read fails before anything is dispatched, so one retry on a
        # fresh connection is safe and still sends a single time.
        _, host, fake, _jar, _ = self.host()
        fake.fail_history_next = True
        reply = host.handle_line(json.dumps({"op": "send", "message": "hello"}).encode())
        self.assertTrue(reply["ok"], reply)
        self.assertTrue(reply["data"]["confirmed"])
        self.assertEqual(len(fake.sends), 1, "one dispatch, not two")
        self.assertEqual(fake.clients, 2, "the stale connection was replaced")

    def test_an_uncertain_failure_is_never_retried(self):
        _, host, fake, _jar, _ = self.host()
        fake.fail_send_next = True
        reply = host.handle_line(json.dumps({"op": "send", "message": "hello"}).encode())
        self.assertFalse(reply["ok"])
        self.assertTrue(reply["error"]["uncertain"])
        self.assertEqual(len(fake.sends), 1)
        self.assertNotIn("SECRET", str(reply))

    def test_a_stuck_gateway_call_times_out_recovers_and_never_replays(self):
        # The Nov 10 lockup shape: a held connection whose peer vanished
        # blocks its reader with no error at all, so nothing reaches the
        # classify/retry path. The watchdog must bound the call, and the
        # abandoned worker -- which wakes later and tries its guarded
        # retry -- must never dispatch on the fresh connection.
        module, host, fake, _jar, _ = self.host()
        release = threading.Event()
        calls = []

        class BlockingAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                calls.append(request["op"])
                if len(calls) == 1:
                    release.wait(2)
                    raise RuntimeError("SECRET")
                return {"recovered": True}

        fake.Adapter = BlockingAdapter
        module.OP_BUDGETS["history"] = 0.3
        started = time.monotonic()
        with self.assertRaises(fake.BridgeFailure) as caught:
            host.control.dispatch({"op": "history"})
        self.assertEqual(caught.exception.code, "timeout")
        self.assertFalse(caught.exception.uncertain)
        self.assertLess(time.monotonic() - started, 10)
        # Let the abandoned worker wake and attempt its retry; then prove
        # the next request succeeds on the fresh connection and the stuck
        # request was dispatched exactly once in total.
        release.set()
        time.sleep(0.5)
        self.assertEqual(host.control.dispatch({"op": "history"}),
                         {"recovered": True})
        self.assertEqual(calls, ["history", "history"])

    def test_a_stuck_send_times_out_as_uncertain(self):
        # A send abandoned by the watchdog may already have reached the
        # service, so its timeout is reported uncertain, never replayed.
        module, host, fake, _jar, _ = self.host()

        class BlockingAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                threading.Event().wait(2)
                return {"sent": True}

        fake.Adapter = BlockingAdapter
        module.OP_BUDGETS["send"] = 0.3
        with self.assertRaises(fake.BridgeFailure) as caught:
            host.control.dispatch({"op": "send", "message": "hello"})
        self.assertEqual(caught.exception.code, "timeout")
        self.assertTrue(caught.exception.uncertain)

    def test_the_snapshot_shares_the_control_connection_and_recovers_from_a_failure(self):
        _, host, fake, _jar, _ = self.host()
        host.handle_line(b'{"op": "connect"}')
        reply = host.handle_line(b'{"op": "connect"}')
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 1)
        self.assertEqual(len(reply["data"]["threads"]), 1)
        # A failure before anything was dispatched is retried on a fresh
        # connection, so the user sees an answer rather than an error.
        fake.fail_threads_next = True
        reply = host.handle_line(b'{"op": "connect"}')
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, 2)
        self.assertNotIn("SECRET", str(reply))

    def test_a_changed_cookie_jar_replaces_the_held_connection(self):
        _, host, fake, jar, _ = self.host()
        host.handle_line(json.dumps({"op": "history", "limit": 20}).encode())
        jar.write_bytes(b"second")
        host.handle_line(json.dumps({"op": "history", "limit": 20}).encode())
        self.assertEqual(fake.clients, 2)

    def test_a_request_cannot_redirect_the_session_directory(self):
        _, host, fake, _jar, root = self.host()
        reply = host.handle_line(json.dumps(
            {"op": "history", "limit": 20, "config_dir": "/elsewhere"}).encode())
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.session_dirs, [str(root)])

    def test_bad_framing_is_answered_never_raised(self):
        _, host, _fake, _jar, _ = self.host()
        for line in (b"{oops", b'["op"]', b'{"op": "raw", "method": "chat.stream"}',
                     b'{"op": "history", "limit": 20, "extra": 1}'):
            with self.subTest(line=line):
                reply = host.handle_line(line)
                self.assertFalse(reply["ok"])
                self.assertEqual(reply["error"]["code"], "invalid_request")

    def test_the_socket_name_is_a_published_fnv_1a_64_and_stable(self):
        module = load("account_host_fnv", "muse_account_host.py")
        self.assertEqual(module.fnv1a64(b""), 0xCBF29CE484222325)
        self.assertEqual(module.fnv1a64(b"a"), 0xAF63DC4C8601EC8C)
        self.assertEqual(module.fnv1a64(b"foobar"), 0x85944171F73967E8)
        environ = {"XDG_RUNTIME_DIR": "/run/user/1000", "HOME": "/home/x"}
        first = module.socket_path("/home/x/.config/account", environ)
        self.assertEqual(first, module.socket_path("/home/x/.config/account", environ))
        self.assertTrue(first.startswith("/run/user/1000/unofficial-muse-for-linux/account-"))
        self.assertNotEqual(first, module.socket_path("/home/x/.config/other", environ))

    def test_the_socket_is_private_and_serves_a_request(self):
        module, host, fake, _jar, root = self.host()
        runtime = short_runtime_dir(self.addCleanup)
        environ = {"XDG_RUNTIME_DIR": runtime, "HOME": str(root)}
        path = pathlib.Path(module.socket_path(str(root), environ))
        stop = threading.Event()
        thread = threading.Thread(target=module.serve, args=(host, str(path), stop), daemon=True)
        thread.start()
        for _ in range(200):
            if path.exists():
                break
            time.sleep(0.02)
        self.assertTrue(path.exists(), "the host never bound its socket")
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)
        self.assertEqual(path.parent.stat().st_mode & 0o777, 0o700)
        client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        client.settimeout(10)
        client.connect(str(path))
        client.sendall(json.dumps({"op": "history", "limit": 20}).encode() + b"\n")
        data = b""
        while not data.endswith(b"\n"):
            data += client.recv(65536)
        self.assertTrue(json.loads(data)["ok"])
        self.assertEqual(fake.clients, 1)
        client.close()
        stop.set()
        thread.join(10)
        self.assertFalse(path.exists(), "an idle host must remove its socket")
        self.assertFalse(module.already_served(str(path)))

    def test_an_oversized_line_is_refused_and_the_connection_closed(self):
        module, host, _fake, _jar, root = self.host()
        runtime = short_runtime_dir(self.addCleanup)
        environ = {"XDG_RUNTIME_DIR": runtime, "HOME": str(root)}
        path = pathlib.Path(module.socket_path(str(root), environ))
        stop = threading.Event()
        thread = threading.Thread(target=module.serve, args=(host, str(path), stop), daemon=True)
        thread.start()
        for _ in range(200):
            if path.exists():
                break
            time.sleep(0.02)
        client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
        client.settimeout(10)
        client.connect(str(path))
        client.sendall(b"x" * (module.MAX_LINE + 8) + b"\n")
        data = b""
        while not data.endswith(b"\n"):
            chunk = client.recv(65536)
            if not chunk:
                break
            data += chunk
        self.assertEqual(json.loads(data)["error"]["code"], "invalid_request")
        client.close()
        stop.set()
        thread.join(10)

    def test_independent_page_reads_run_together_on_the_read_pool(self):
        # The signed-in shell asks for connectors, connections, shared agents,
        # games and activity at once. Each held connection has one frame
        # consumer, so these must land on distinct held connections to overlap
        # instead of serialising behind one another on control.
        module, host, fake, _jar, root = self.host()
        active = 0
        peak = 0
        enough = threading.Event()
        lock = threading.Lock()

        class BarrierAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                nonlocal active, peak
                with lock:
                    active += 1
                    peak = max(peak, active)
                    if active == 5:
                        enough.set()
                enough.wait(5)
                with lock:
                    active -= 1
                return {"ok": True}

        fake.Adapter = BarrierAdapter
        ops = ["connectors", "peers_status", "shared_agents",
               "games_host_status", "activity_log"]
        replies = {}

        def run(op):
            replies[op] = host.handle_line(json.dumps({"op": op}).encode())

        threads = [threading.Thread(target=run, args=(op,)) for op in ops]
        for thread in threads:
            thread.start()
        self.assertTrue(enough.wait(5), "independent reads never overlapped")
        for thread in threads:
            thread.join(5)
        for op in ops:
            self.assertTrue(replies[op]["ok"], replies[op])
        self.assertEqual(peak, 5)
        self.assertIs(host.connection("activity_log"), host.control)
        self.assertIsNot(host.connection("connectors"), host.control)
        self.assertIsNot(host.connection("connectors"), host.background)
        log = (root / "op-timing.log").read_text()
        read_connections = set()
        for line in log.splitlines():
            if "host op=" in line and " conn=read" in line:
                read_connections.add(line.split(" conn=")[1].split()[0])
        self.assertEqual(len(read_connections), module.READ_POOL_SIZE)
        self.assertIn("host op=activity_log conn=control", log)

    def test_the_host_can_be_started_without_warming_the_read_pool(self):
        module = load("account_host_cli", "muse_account_host.py")
        default = module.parse_arguments(["--config-dir", "/tmp/account"])
        cold = module.parse_arguments(["--config-dir", "/tmp/account", "--no-warm-reads"])
        self.assertTrue(default.warm_reads)
        self.assertFalse(cold.warm_reads)

    def test_host_can_warm_the_read_pool_before_the_first_read(self):
        module, host, fake, _jar, _root = self.host(warm_reads=True)
        deadline = time.monotonic() + 5
        while fake.clients < module.READ_POOL_SIZE and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(fake.clients, module.READ_POOL_SIZE)

        class OkAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                return {"ok": True}

        fake.Adapter = OkAdapter
        reply = host.handle_line(b'{"op":"connectors"}')
        self.assertTrue(reply["ok"], reply)
        self.assertEqual(fake.clients, module.READ_POOL_SIZE)

    def test_a_user_request_jumps_a_queued_background_poll(self):
        # The Nov 12 click-latency shape: an activity poll holds the
        # connection for seconds, a second poll queues behind it, and
        # then the user's history read arrives. When the holder lets
        # go, the read must run before the queued poll -- otherwise a
        # click that lands mid-poll pays two poll durations for data
        # nobody was waiting on.
        _module, host, fake, _jar, _root = self.host()
        order = []
        first_release = threading.Event()

        class RecordingAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                order.append(request["op"])
                if len(order) == 1:
                    first_release.wait(5)
                return {"ok": True}

        fake.Adapter = RecordingAdapter
        connection = host.control

        def run(request):
            try:
                connection.dispatch(request)
            except Exception:
                pass

        holder = threading.Thread(target=run, args=({"op": "activity"},))
        holder.start()
        deadline = time.monotonic() + 5
        while len(order) < 1 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(order, ["activity"], "the holder never dispatched")

        queued_poll = threading.Thread(target=run, args=({"op": "activity"},))
        queued_poll.start()
        user_read = threading.Thread(target=run, args=({"op": "policy_settings"},))
        user_read.start()
        # Both must be parked on the gate before the holder lets go,
        # or the order asserted below proves nothing.
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if (connection.gate.background_waiting == 1
                    and connection.gate.user_waiting == 1):
                break
            time.sleep(0.01)
        self.assertEqual(connection.gate.background_waiting, 1)
        self.assertEqual(connection.gate.user_waiting, 1)
        first_release.set()
        for thread in (holder, queued_poll, user_read):
            thread.join(5)
        self.assertEqual(order, ["activity", "policy_settings", "activity"])

    def test_a_transcript_read_jumps_a_queued_panel_fill(self):
        # op-timing (Dec 1, 2026): at launch the app queued tasks, policy and
        # identity ahead of the chat's own history read. The transcript read is
        # what the reader is looking at, so it takes the connection next.
        _module, host, fake, _jar, _root = self.host()
        order = []
        first_release = threading.Event()

        class RecordingAdapter:
            def __init__(self, client, config):
                pass

            def dispatch(self, request):
                order.append(request["op"])
                if len(order) == 1:
                    first_release.wait(5)
                return {"ok": True}

        fake.Adapter = RecordingAdapter
        connection = host.control

        def run(request):
            try:
                connection.dispatch(request)
            except Exception:
                pass

        holder = threading.Thread(target=run, args=({"op": "policy_settings"},))
        holder.start()
        deadline = time.monotonic() + 5
        while len(order) < 1 and time.monotonic() < deadline:
            time.sleep(0.01)
        self.assertEqual(order, ["policy_settings"], "the holder never dispatched")

        panel = threading.Thread(target=run, args=({"op": "tasks"},))
        panel.start()
        transcript = threading.Thread(target=run, args=({"op": "history"},))
        transcript.start()
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            if (connection.gate.user_waiting == 1
                    and connection.gate.realtime_waiting == 1):
                break
            time.sleep(0.01)
        self.assertEqual(connection.gate.user_waiting, 1)
        self.assertEqual(connection.gate.realtime_waiting, 1)
        first_release.set()
        for thread in (holder, panel, transcript):
            thread.join(5)
        self.assertEqual(order, ["policy_settings", "history", "tasks"])

    def test_the_host_survives_a_null_stdin_and_removes_its_socket_on_sigterm(self):
        # The launcher gives the host /dev/null for stdin, so stdin EOF must not
        # mean "stop": the session lease, not an empty pipe, owns the lifetime.
        module = load("account_host_exit", "muse_account_host.py")
        with tempfile.TemporaryDirectory(dir=os.environ.get("TMPDIR") or pathlib.Path.home()) as tmp:
            root = pathlib.Path(tmp)
            runtime = short_runtime_dir(self.addCleanup)
            config = root / "cfg"
            config.mkdir(mode=0o700)
            environ = dict(os.environ, XDG_RUNTIME_DIR=runtime)
            path = pathlib.Path(module.socket_path(str(config), {"XDG_RUNTIME_DIR": runtime}))
            process = subprocess.Popen(
                [sys.executable, "-I", str(ROOT / "muse_account_host.py"),
                 "--config-dir", str(config), "--idle-seconds", "60"],
                stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL, env=environ)
            try:
                for _ in range(250):
                    if path.exists():
                        break
                    time.sleep(0.02)
                self.assertTrue(path.exists(), "the host never created its socket")
                time.sleep(0.3)
                self.assertIsNone(process.poll(), "a null stdin must not stop the host")
                process.terminate()
                self.assertEqual(process.wait(timeout=15), 0)
                self.assertFalse(path.exists())
            finally:
                if process.poll() is None:
                    process.kill()
                    process.wait(5)


if __name__ == "__main__":
    unittest.main()
