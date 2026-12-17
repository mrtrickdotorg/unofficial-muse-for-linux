#!/usr/bin/env python3
"""Long-lived account host: held gateway connections behind a private socket.

Every account action used to spawn a Python process and pay three HTTPS
token/VM lookups plus a Noise XX handshake before its first byte. Measured on
this machine: 3.0s for a fresh connection against 0.06s for a call on one that
is already open. This host opens the connections once and serves the same
allowlisted operations over a private Unix socket, so the bridge keeps its op
semantics (and its refusals) while the desktop stops paying a handshake per
action. The one-shot bridge stays available and is still the fallback.

The host deliberately reuses `muse_account_bridge.Adapter`: one place decides
what an operation may do, so the socket cannot become a second, weaker door.
"""
import argparse
import importlib.util
import json
import os
import signal
import socket
import struct
import sys
import threading
import time
from contextlib import ExitStack

MAX_LINE = 1024 * 1024
# Long enough that a break in use does not cold-start the gateway: every
# restart pays the VM handshake again (op-timing, Dec 1, 2026: the first
# reads of a session took 2-10s, then 0.1s once warm).
MAX_IDLE = 1800.0
RUNTIME_DIR_NAME = "unofficial-muse-for-linux"
WAIT_OPS = frozenset({"watch"})
# Background work: polls nobody is staring at. When one of these is
# queued behind a request the user is actively waiting for (a history
# read behind a four-second activity poll), the user's request goes
# first -- see PriorityGate. An op already running is never
# interrupted; priority only orders the queue.
BACKGROUND_OPS = frozenset({"activity"})
STREAM_OPS = frozenset({"subscribe", "stream_probe"})
# What the reader's screen is waiting for right now: the transcript read, the
# send, and the session check a send preflights with. These jump the queued
# panel fills (tasks, policy, approvals, model) instead of waiting behind them.
REALTIME_OPS = frozenset({"history", "send", "identity", "connect"})
# Independent, read-only panel fills. A page opening beside the chat (or the
# shell probe's signed-in pass) asks for these at the same time, and none of
# them changes account state. Each held gateway connection still consumes one
# frame consumer, so spreading these across a small pool of dedicated
# connections is what lets the fills run together instead of queueing on
# control behind one another.
INDEPENDENT_READ_OPS = frozenset({
    "approval_history", "approvals", "artifacts",
    "billing", "channels_status", "chat_themes", "chat_unread",
    "connector_detail", "connectors", "connectors_get", "connectors_list",
    "credentials_catalog", "credentials_list", "feed", "feed_search",
    "feed_unit", "games_host_status", "goal_get", "goals", "goals_tracking",
    "grants", "idea_detail", "ideas", "invite_badge", "meeting_transcript",
    "memory_get", "memory_search", "model_get", "onboarding_identity",
    "onboarding_questions", "onboarding_state", "onboarding_tasks",
    "onboarding_variants", "peers_status", "permissions", "policy_settings",
    "product_improvements", "scoped_permissions", "search",
    "shared_agent_definition", "shared_agent_shares", "shared_agents",
    "space_share_status", "system_read", "tasks", "voices",
})
# One connection per independent read that a single first-paint pass fires at
# once (connectors, connections, shared agents, games, plus the held snapshot
# or activity read). Four extra connections cover the parallel panel fills;
# activity_log keeps the control connection so all five can run at once.
READ_POOL_SIZE = 4


def lane_for(op):
    if op in REALTIME_OPS:
        return "realtime"
    if op in BACKGROUND_OPS:
        return "background"
    return "user"


RETRY_CODES = frozenset({"bridge_failure", "timeout", "auth_required"})
REFUSED = {"ok": False, "error": {"code": "invalid_request", "uncertain": False}}


def fnv1a64(data):
    """FNV-1a, so Rust and Python derive the same socket name."""
    value = 0xCBF29CE484222325
    for byte in data:
        value ^= byte
        value = (value * 0x100000001B3) & 0xFFFFFFFFFFFFFFFF
    return value


def runtime_root(environ=None):
    environ = os.environ if environ is None else environ
    base = environ.get("XDG_RUNTIME_DIR")
    if base:
        return os.path.join(base, RUNTIME_DIR_NAME)
    cache = environ.get("XDG_CACHE_HOME") or os.path.join(environ.get("HOME", ""), ".cache")
    return os.path.join(cache, RUNTIME_DIR_NAME)


def socket_path(config_dir, environ=None):
    name = "account-{:016x}.sock".format(fnv1a64(os.fsencode(str(config_dir))))
    return os.path.join(runtime_root(environ), name)


def bridge_module():
    here = os.path.dirname(os.path.abspath(__file__))
    spec = importlib.util.spec_from_file_location(
        "_muse_account_bridge_host", os.path.join(here, "muse_account_bridge.py"))
    if spec is None or spec.loader is None:
        raise RuntimeError("bridge unavailable")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def cookie_digest(path):
    if not path:
        return None
    try:
        with open(path, "rb") as handle:
            return fnv1a64(handle.read())
    except OSError:
        return None


def peer_uid(connection):
    if not hasattr(socket, "SO_PEERCRED"):
        return None
    raw = connection.getsockopt(socket.SOL_SOCKET, socket.SO_PEERCRED,
                               struct.calcsize("3i"))
    _, uid, _ = struct.unpack("3i", raw)
    return uid


def authorized(connection):
    """Only this user may drive the account, even inside a shared runtime dir."""
    uid = peer_uid(connection)
    return uid is None or uid == os.getuid()


# How long one dispatch on a held connection may run before it is treated
# as stuck, per bridge op. The transport's own request timeout is only
# checked between frames, so a held connection whose peer vanished without
# closing it (an idle connection dropped by an intermediary) blocks its
# reader indefinitely -- no error ever reaches the retry logic below, and
# every later request queues behind the lock. Nov 10 field evidence: the
# service answered a test message in ~3s while the app sat on a wedged
# held connection for over two minutes. The watchdog in dispatch() is the
# bound: on expiry it closes the connection from another thread, which is
# what makes the stuck call let go.
OP_BUDGETS = {"watch": 75.0, "send": 30.0, "activity": 20.0,
              "stream_probe": 45.0,
              "attach_probe": 45.0, "send_images": 75.0}
DEFAULT_BUDGET = 25.0


def op_budget(op):
    return OP_BUDGETS.get(op, DEFAULT_BUDGET)


class PriorityGate:
    """One holder at a time, but the queue is not first-come-first-served.

    Three lanes. `realtime` is what the reader's screen is waiting for right
    now: the transcript read and the send. `user` is a press that fills a
    panel. `background` is a poll nobody is staring at. A background request
    that arrives while user work waits must not take the connection first,
    and neither may a panel fill jump a transcript read: op-timing (Dec 1,
    2026) shows a launch firing tasks/policy/identity/connect ahead of the
    chat's own history read, which then started seconds late. A holder is
    never preempted -- priority orders only who goes NEXT. Sustained
    realtime traffic can delay the other lanes; that is the intent, and each
    caller's own deadline retires a starved request cleanly.
    """

    def __init__(self):
        self._condition = threading.Condition()
        self._held = False
        self.realtime_waiting = 0
        self.user_waiting = 0
        self.background_waiting = 0

    def acquire(self, lane):
        with self._condition:
            if lane == "realtime":
                self.realtime_waiting += 1
                try:
                    while self._held:
                        self._condition.wait()
                finally:
                    self.realtime_waiting -= 1
            elif lane == "background":
                self.background_waiting += 1
                try:
                    while (self._held or self.user_waiting > 0
                           or self.realtime_waiting > 0):
                        self._condition.wait()
                finally:
                    self.background_waiting -= 1
            else:
                self.user_waiting += 1
                try:
                    while self._held or self.realtime_waiting > 0:
                        self._condition.wait()
                finally:
                    self.user_waiting -= 1
            self._held = True

    def release(self):
        with self._condition:
            self._held = False
            self._condition.notify_all()

    def load(self):
        """How many requests are using or queued for this connection."""
        with self._condition:
            return (int(self._held) + self.realtime_waiting
                    + self.user_waiting + self.background_waiting)


class Connection:
    """One held gateway connection; exactly one request uses it at a time.

    The upstream transport keeps one frame consumer per connection: two threads
    reading at once split frames and corrupt the stateful Noise decrypt
    (docs/PROTOCOL.md). The gate is that rule, not an optimisation.
    """

    def __init__(self, bridge, config_dir):
        self.bridge = bridge
        self.config_dir = config_dir
        self.gate = PriorityGate()
        self.stack = None
        self.client = None
        self.digest = None
        self.opened = 0
        self.active_token = None

    def close(self):
        stack, self.stack = self.stack, None
        self.client = None
        self.digest = None
        if stack is not None:
            try:
                stack.close()
            except Exception:
                pass

    def warm(self):
        """Open this connection before the first independent read asks for it.

        Called on a background thread when the host starts, in the background
        lane so a real request waiting on the gate goes first. A missing or
        unreadable cookie jar is left for the request to report as before.
        """
        self.gate.acquire("background")
        try:
            with self.bridge.secure_config(self.config_dir) as config:
                digest = cookie_digest(config.get("cookies_file"))
                if self.client is None or digest != self.digest:
                    self.close()
                    self._open(config, digest)
        except Exception:
            self.close()
        finally:
            self.gate.release()

    def dispatch(self, request):
        self.gate.acquire(lane_for(request.get("op")))
        try:
            token = object()
            self.active_token = token
            try:
                outcome = {}

                def run():
                    try:
                        outcome["data"] = self._dispatch_guarded(request, token)
                    except BaseException as exc:  # delivered to the caller below
                        outcome["error"] = exc

                worker = threading.Thread(target=run, daemon=True)
                worker.start()
                worker.join(op_budget(request.get("op")))
                if worker.is_alive():
                    # The gateway call is stuck on a connection whose peer
                    # vanished: no error will ever arrive to classify.
                    # Closing the transport is what makes it let go, and
                    # dropping the token first means the abandoned worker
                    # can never dispatch on the fresh connection afterwards
                    # (a replayed send would duplicate the user's message).
                    self.active_token = None
                    self.close()
                    worker.join(5)
                    raise self.bridge.BridgeFailure(
                        "timeout", uncertain=request.get("op") == "send")
                if "error" in outcome:
                    raise outcome["error"]
                return outcome["data"]
            finally:
                if self.active_token is token:
                    self.active_token = None
        finally:
            self.gate.release()

    def _dispatch_guarded(self, request, token):
        try:
            return self._dispatch(request, token)
        except Exception as exc:
            error = self.bridge.classify_exception(exc)
            if error.code not in RETRY_CODES:
                raise error from None
            # The held connection is no longer trustworthy.
            self.close()
            if error.uncertain:
                # The service may already have run it: never replay.
                raise error from None
            # Nothing reached the service (the bridge clears `uncertain`
            # until it dispatches), so reconnecting and asking once more is
            # safe even for a send.
            try:
                return self._dispatch(request, token)
            except Exception as retry_exc:
                retry_error = self.bridge.classify_exception(retry_exc)
                if retry_error.code in RETRY_CODES:
                    self.close()
                raise retry_error from None

    def _dispatch(self, request, token):
        if self.active_token is not token:
            # This attempt belongs to a dispatch the watchdog already
            # abandoned; whatever connection is held now is not its to use.
            raise self.bridge.BridgeFailure("bridge_failure")
        with self.bridge.secure_config(
            self.config_dir, restore_missing=request["op"] == "connect"
        ) as config:
            digest = cookie_digest(config.get("cookies_file"))
            if self.client is None or digest != self.digest:
                self.close()
                self._open(config, digest)
            return self.bridge.Adapter(self.client, config).dispatch(request)

    def _open(self, config, digest):
        client = self.bridge.community_client(config)
        stack = ExitStack()
        # Held open for the life of the connection: this is the whole point.
        stack.enter_context(client.gateway_scope(config))
        self.stack, self.client, self.digest = stack, client, digest
        self.opened += 1


class Host:
    def __init__(self, config_dir, bridge=None, warm_reads=False):
        self.bridge = bridge or bridge_module()
        self.config_dir = config_dir
        self.background = Connection(self.bridge, config_dir)
        self.control = Connection(self.bridge, config_dir)
        self.waiting = Connection(self.bridge, config_dir)
        self.stream = Connection(self.bridge, config_dir)
        self.reads = tuple(
            Connection(self.bridge, config_dir) for _ in range(READ_POOL_SIZE)
        )
        self._reads_lock = threading.Lock()
        self._reads_turn = 0
        self.touched = time.monotonic()
        if warm_reads:
            # Opening these together with the control connection means the
            # first panel fills do not pay a handshake each when the pages
            # mount after sign-in.
            for connection in self.reads:
                threading.Thread(target=connection.warm, daemon=True).start()

    def touch(self):
        self.touched = time.monotonic()

    def idle_for(self):
        return time.monotonic() - self.touched

    def connection(self, op):
        # A long wait must not queue a send behind it.
        if op in WAIT_OPS:
            return self.waiting
        # A background poll must not queue a click behind it either.
        # An activity answer takes ~4s of gateway time (op-timing-7,
        # Nov 13, 2026) and a running call is never preempted, so on
        # the shared connection every history read waited behind
        # whichever poll was in flight -- the crawl felt switching
        # chats while a run was live, with identity's median wait
        # tripling in the same log. Background work gets its own
        # held connection, the way the wait already does; the gate
        # stays as the one-holder rule on each connection.
        # Chat status subscriptions are not message reads, but the session keeps
        # one open: each bounded listen holds a gateway 4-10s (op-timing,
        # Dec 1, 2026: 18 listens in two minutes, 103s of gateway time). On the
        # shared connection a send or a transcript read waited behind one, so
        # the tap gets a connection of its own.
        if op in STREAM_OPS:
            return self.stream
        if op in BACKGROUND_OPS:
            return self.background
        if op in INDEPENDENT_READ_OPS:
            return self._read_connection()
        return self.control

    def _read_connection(self):
        """Pick the least-loaded pool connection, rotating ties."""
        with self._reads_lock:
            start = self._reads_turn % len(self.reads)
            best = None
            best_load = None
            best_index = start
            for offset in range(len(self.reads)):
                index = (start + offset) % len(self.reads)
                candidate = self.reads[index]
                load = candidate.gate.load()
                if best is None or load < best_load:
                    best, best_load, best_index = candidate, load, index
            self._reads_turn = (best_index + 1) % len(self.reads)
            return best

    def connection_name(self, connection):
        if connection is self.waiting:
            return "waiting"
        if connection is self.stream:
            return "stream"
        if connection is self.background:
            return "background"
        for index, held in enumerate(self.reads):
            if connection is held:
                return "read{}".format(index)
        return "control"

    def handle_line(self, line):
        self.touch()
        try:
            if len(line) > MAX_LINE:
                raise self.bridge.BridgeFailure("invalid_request")
            try:
                request = json.loads(line, object_pairs_hook=self.bridge.parse_pairs)
            except (ValueError, UnicodeDecodeError):
                raise self.bridge.BridgeFailure("invalid_request") from None
            if not isinstance(request, dict):
                raise self.bridge.BridgeFailure("invalid_request")
            # The host serves exactly one session directory; a caller may name
            # it (the one-shot bridge requires one) but can never redirect it.
            request["config_dir"] = self.config_dir
            self.bridge.validate_request(request)
            connection = self.connection(request["op"])
            began = time.monotonic()
            try:
                data = connection.dispatch(request)
            except Exception as exc:
                error = self.bridge.classify_exception(exc)
                self.bridge.timing_log(
                    self.config_dir,
                    "host op={} conn={} ms={} ok=0 code={}".format(
                        request["op"],
                        self.connection_name(connection),
                        int((time.monotonic() - began) * 1000), error.code))
                raise
            self.bridge.timing_log(
                self.config_dir,
                "host op={} conn={} ms={} ok=1".format(
                    request["op"],
                    self.connection_name(connection),
                    int((time.monotonic() - began) * 1000)))
            return {"ok": True, "data": data}
        except Exception as exc:
            return self.bridge.error_response(self.bridge.classify_exception(exc))

    def close(self):
        self.control.close()
        self.waiting.close()
        self.background.close()
        self.stream.close()
        for connection in self.reads:
            connection.close()


def encode(reply):
    return json.dumps(reply, ensure_ascii=True, allow_nan=False).encode("utf-8") + b"\n"


def serve_client(host, connection):
    try:
        if not authorized(connection):
            return
        reader = connection.makefile("rb")
        writer = connection.makefile("wb")
        while True:
            line = reader.readline(MAX_LINE + 2)
            if not line:
                return
            if not line.endswith(b"\n"):
                # Bounded read: an unterminated request is refused, not buffered.
                writer.write(encode(REFUSED))
                writer.flush()
                return
            writer.write(encode(host.handle_line(line)))
            writer.flush()
    except OSError:
        return
    finally:
        try:
            connection.close()
        except OSError:
            pass


def serve(host, path, stop, idle_seconds=None, accept_timeout=0.5):
    directory = os.path.dirname(path)
    os.makedirs(directory, mode=0o700, exist_ok=True)
    os.chmod(directory, 0o700)
    listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        listener.bind(path)
    except OSError:
        listener.close()
        return
    pid_path = path + ".pid"
    try:
        os.chmod(path, 0o600)
        listener.listen(8)
        host.bridge.timing_log(
            host.config_dir,
            "host serve start pid={} watchdog=on".format(os.getpid()))
        # The client kills a wedged host by this pid (SIGTERM is a clean
        # shutdown here: it sets the stop event the accept loop watches).
        try:
            with open(pid_path, "w") as handle:
                handle.write(str(os.getpid()))
        except OSError:
            pass
        listener.settimeout(accept_timeout)
        while not stop.is_set():
            if idle_seconds is not None and host.idle_for() >= idle_seconds:
                break
            try:
                connection, _ = listener.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(target=serve_client, args=(host, connection),
                             daemon=True).start()
    finally:
        listener.close()
        for stale in (path, pid_path):
            try:
                os.unlink(stale)
            except OSError:
                pass


def already_served(path):
    """True when a live host answers; otherwise the path is stale and removed."""
    if not os.path.exists(path):
        return False
    probe = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        probe.connect(path)
        return True
    except OSError:
        try:
            os.unlink(path)
        except OSError:
            pass
        return False
    finally:
        probe.close()


def parse_arguments(argv=None):
    parser = argparse.ArgumentParser(description="Serve Muse account reads over a private socket.")
    parser.add_argument("--config-dir", required=True)
    parser.add_argument("--idle-seconds", type=float, default=MAX_IDLE)
    parser.add_argument(
        "--no-warm-reads",
        dest="warm_reads",
        action="store_false",
        default=True,
        help="open read-pool connections on first use instead of at startup",
    )
    return parser.parse_args(argv)


def main(argv=None):
    args = parse_arguments(argv)
    # Dependency output never reaches a protocol path, and there is no log to
    # leak credentials into: the socket envelope is the only reporting channel.
    quiet = os.open(os.devnull, os.O_WRONLY)
    try:
        for descriptor in (1, 2):
            os.dup2(quiet, descriptor)
    finally:
        os.close(quiet)
    config_dir = os.path.abspath(os.path.expanduser(args.config_dir))
    path = socket_path(config_dir)
    if already_served(path):
        return 0
    stop = threading.Event()

    def cancel(_signum, _frame):
        stop.set()

    signal.signal(signal.SIGTERM, cancel)
    signal.signal(signal.SIGINT, cancel)
    parent = os.getppid()

    def watch_parent():
        while not stop.is_set():
            if os.getppid() != parent:
                stop.set()
                return
            stop.wait(1.0)

    # No stdin watcher: the launcher gives the host /dev/null, which would look
    # like an immediate EOF. The parent-death signal and this ppid check are the
    # lifetime contract; the idle timeout is the backstop.
    threading.Thread(target=watch_parent, daemon=True).start()
    host = Host(config_dir, warm_reads=args.warm_reads)
    try:
        serve(host, path, stop, idle_seconds=args.idle_seconds or None)
    finally:
        host.close()
    return 0


if __name__ == "__main__":
    sys.exit(main())
