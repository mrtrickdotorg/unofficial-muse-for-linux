#!/usr/bin/env python3
"""Typed, credential-contained adapter for an external community muse-mcp install.

One stdin request/one stdout response. Never start an MCP process or expose a raw
route. Imports of the community library are deferred until explicit execution.
"""


import json
import fcntl
import hashlib
import os
import re
import sys
from datetime import datetime, timezone
from html.parser import HTMLParser
from contextlib import contextmanager
from pathlib import Path
import secrets
import stat
import threading


MAX_REQUEST = 1024 * 1024
MAX_RESPONSE = 4 * 1024 * 1024


# Requests whose upstream calls are cheap only on a reused connection. One
# handshake costs 1.5-2.2s and a call on an open connection ~0.1s, so these are
# the operations where the reuse pays for itself.
SHARED_GATEWAY_OPS = frozenset({"send", "watch", "tasks", "delete_task", "tasks_run", "scoped_update", "chat_delete", "message_react", "space_share", "start_session", "session_op", "idea_execute", "idea_engagement", "idea_feedback", "feed_react", "feed_unit_delete", "feed_prompt_update",
                   "feed_unit_tap", "feed_units_seen", "feed_prompts_delete",
                   "feed_regenerate", "feed_reorder", "artifact_pin", "file_delete", "goal_delete", "goal_rename", "goal_set_complete", "goal_get", "goal_create", "goal_add_subgoal", "goals_tracking", "idea_detail", "mark_seen", "space_unshare", "space_delete",                    "space_save", "space_saved_delete", "connector_disconnect", "custom_connector_delete", "attach_probe", "send_images"})

# The session mutations the recorded route table names, with the
# body shapes its own consumer sends (docs/PROTOCOL.md in the pin):
# rename is a flat {session_id, title}; the rest ride
# {method: "/api/session/<kind>", session_id}.
SESSION_OP_KINDS = frozenset({"pin", "unpin", "archive", "unarchive", "delete", "rename"})


ERROR_CODES = frozenset({"auth_required", "account_changed", "vm_unavailable", "timeout", "invalid_request",
    "unsupported_method", "insecure_config", "bridge_unavailable", "bridge_failure", "protocol_error", "response_too_large"})


class BridgeFailure(Exception):
    def __init__(self, code, uncertain=False, detail=None):
        self.code = code if code in ERROR_CODES else "bridge_failure"
        self.uncertain = bool(uncertain)
        # Self-authored context only, bounded: never child output or an exception
        # message, so a credential can never reach the app's status line.
        self.detail = str(detail)[:300] if detail else None
        super().__init__(self.code)


def mode_text(mode):
    return format(mode & 0o777, "04o")


def insecure(detail):
    """Refuse a configuration path, naming the mode and path it saw.

    The detail is self-authored (a mode and a local path), bounded by
    BridgeFailure, and never any file content or credential. The app shows
    it so a refused session names the path that is actually unsafe.
    """
    raise BridgeFailure("insecure_config", detail=detail)


def venv_built_for(prefix):
    """The Python version a venv was created with, from its pyvenv.cfg."""
    try:
        text = (Path(prefix) / "pyvenv.cfg").read_text(encoding="utf-8", errors="replace")
    except OSError:
        return None
    for line in text.splitlines():
        key, separator, value = line.partition("=")
        if not separator or key.strip() not in ("version", "version_info"):
            continue
        parts = value.strip().split(" ")[0].split(".")
        if len(parts) >= 2 and parts[0].isdigit() and parts[1].isdigit():
            return "{}.{}".format(parts[0], parts[1])
    return None


def import_detail(exc, paths=None):
    """Interpreter facts for a failed community import, bounded and text-free.

    `paths` must be the search path from before any fallback was attempted, so
    the report describes the state the launcher produced.
    """
    import sys
    entries = sys.path if paths is None else paths
    site_packages = any("site-packages" in entry for entry in entries
                        if isinstance(entry, str))
    missing = getattr(exc, "name", None)
    running = "{}.{}".format(*sys.version_info[:2])
    version = "python" + running
    roots = [Path(sys.prefix)] if sys.prefix else []
    if len(Path(sys.executable).parents) > 2:
        roots.append(Path(sys.executable).parents[2])
    installed = bool(missing) and any(
        (site_dir / missing).exists()
        for root in roots
        for site_dir in [root / "lib" / version / "site-packages",
                         root / "lib64" / version / "site-packages"]
        + sorted(root.glob("lib*/python*/site-packages")))
    # The app can run in another environment than the one that built the venv
    # (a container has its own Python). pyvenv.cfg records the building
    # interpreter, so only that is evidence of a split: a venv may hold several
    # version directories and still be perfectly usable.
    built = venv_built_for(sys.prefix)
    built_for = ("; venv_built_for={}".format(built)
                 if built and built != running else "")
    if built_for:
        # A venv built by another interpreter cannot load its compiled wheels
        # (cffi's backend is built per version), so point at the cure instead of
        # reporting an installation that is in fact complete.
        origin = (built_for + "; rebuild the venv with Python {} by running "
                  "setup-account-bridge.sh in this environment").format(running)
    else:
        origin = "; prefix={}".format(sys.prefix or "?")
    return ("{}; missing={}; installed_in_venv={}; running={}{}"
            "; site_packages_on_sys_path={}").format(
        type(exc).__name__, missing or "-", installed, running,
        origin, site_packages)[:300]


def checked(value, expected):
    if isinstance(value, dict) and value.get("ok") is False:
        error = value.get("error", {}) if isinstance(value.get("error"), dict) else {}
        code = str(error.get("code", "")).lower()
        code = {"invalid_argument": "invalid_request", "invalid_thread": "invalid_request",
                "gateway_error": "bridge_failure"}.get(code, code)
        status = error.get("status")
        if isinstance(status, int) and not isinstance(status, bool) and 100 <= status <= 599:
            raise BridgeFailure(code, detail="HTTP {}".format(status))
        raise BridgeFailure(code)
    if not isinstance(value, expected):
        raise BridgeFailure("protocol_error")
    return value


def classify_exception(exc, uncertain=False):
    if isinstance(exc, BridgeFailure):
        exc.uncertain = exc.uncertain or uncertain
        return exc
    if isinstance(exc, TimeoutError):
        return BridgeFailure("timeout", uncertain)
    if type(exc).__name__ == "AuthError":
        return BridgeFailure("auth_required", uncertain)
    if type(exc).__name__ == "VMUnavailableError":
        return BridgeFailure("vm_unavailable", uncertain)
    # The pinned client's GatewayError carries the HTTP status. A route the pin
    # does not know and a service refusal both land here, and without the status
    # they read identically ("gateway request failed"), which once hid a stale
    # adapter for hours. The status is a number this bridge authored: no service
    # text, no headers, nothing a credential could ride in.
    status = getattr(exc, "status", None)
    if isinstance(status, int) and not isinstance(status, bool) and 100 <= status <= 599:
        return BridgeFailure("bridge_failure", uncertain, detail="HTTP {}".format(status))
    return BridgeFailure("bridge_failure", uncertain)


def optional_text(value):
    return str(value) if isinstance(value, (str, int, float)) and not isinstance(value, bool) else None


def required_text(value):
    return optional_text(value) or ""


def content_text(value):
    """Defense in depth for content from the two direct read-only task routes."""
    text = optional_text(value)
    if text is None:
        return None
    text = re.sub(r'(?i)(["\']?(?:set-cookie|cookie)["\']?\s*[:=]\s*)[^\r\n]+',
                  r'\1[REDACTED]', text)
    text = re.sub(r'(?i)(Bearer\s+)[^\s,;"\']+', r'\1[REDACTED]', text)
    text = re.sub(r'(?i)((?:access[_-]?token|auth[_-]?token|hatch[_-]?token|token|hatch_sess|datr|api[_-]?key|password|secret|credential)["\']?\s*[:=]\s*["\']?)[^\s"\'&,;]+',
                  r'\1[REDACTED]', text)
    return text


def object_rows(rows):
    rows = checked(rows, list)
    if any(not isinstance(row, dict) for row in rows):
        raise BridgeFailure("protocol_error")
    return rows


def timing_log(config_dir, line):
    """Append one timing line to <config_dir>/op-timing.log.

    Deliberately content-free: op names, durations and row counts only --
    never message text, conversation ids, or credentials. This is the
    instrument that ended the Nov 10 guessing about where a round trip
    goes: the service answered in ~3s while the app took minutes, and
    every layer's own account of itself looked fine.
    """
    if not config_dir:
        return
    try:
        import time
        path = os.path.join(str(config_dir), "op-timing.log")
        with open(path, "a") as handle:
            handle.write("{} {}\n".format(int(time.time() * 1000), line))
    except OSError:
        pass


_WIDGET_PROBED = set()


def _key_paths(value, prefix="", depth=0, out=None):
    """Every key path in a decoded JSON value, values never included:
    dict keys joined with dots, a list shown as [] over its first item's
    shape. The widget probe logs these so an unrecorded payload shape
    can be learned without logging any content."""
    if out is None:
        out = []
    if depth > 5:
        return out
    if isinstance(value, dict):
        for key in sorted(value.keys()):
            path = "{}.{}".format(prefix, key) if prefix else str(key)
            out.append(path)
            _key_paths(value[key], path, depth + 1, out)
    elif isinstance(value, list) and value:
        _key_paths(value[0], prefix + "[]", depth + 1, out)
    return out


def _probe_widget_payload(config_dir, raw):
    """Reconnaissance for the in-app option buttons (Patrick, Nov 11):
    the service's route table records no widget route, so the clickable
    options an assistant message carries must ride inside the history
    payload, in a field this projection has never read. When a row's
    text carries a widget token, record the raw event's key structure
    — keys only, never values; the row is already redacted upstream —
    once per distinct shape, so the field can be identified from the
    timing log and read properly afterwards."""
    if not config_dir:
        return
    signature = ",".join(_key_paths(raw))
    if signature in _WIDGET_PROBED:
        return
    _WIDGET_PROBED.add(signature)
    timing_log(config_dir, "widget-probe keys=" + signature[:1900])


_HISTORY_PROBED = set()

# Keys the history projection already consumes (or knows are envelope),
# at the raw-event level and inside its payload. A shape probe that
# fired on these would log every ordinary conversation's shape and
# bury the one it exists to find.
_HISTORY_RAW_KNOWN = {
    "agent_id", "chat_context", "display_text", "display_text_ready",
    "display_text_updated_at_ms", "event", "event_name", "message_id",
    "occurred_at_ms", "parent_agent_id", "parent_message_id", "payload",
    "status",
}
_HISTORY_PAYLOAD_KNOWN = {
    "agent_id", "chat_context", "chat_event_seq", "content", "data",
    "display_text", "display_text_ready", "display_text_updated_at_ms",
    "fallback_text", "host_message_id", "id", "is_thread", "kind",
    "message_id", "metadata", "parent_agent_id", "reply_to_message_id",
    "reply_to_text", "role", "seq", "session_id", "source", "state",
    "status", "transcript_surface", "visibility", "widgets",
}


def _probe_history_shape(config_dir, raw, payload):
    """Reconnaissance for message attachments (Patrick, Nov 13,
    2026): the route table records no upload or attachment route,
    and the history projection reads only text, status and widget
    options out of a row, so whatever an attached file looks like
    on the service rides inside the raw event unread -- the app
    today shows an attachment as nothing at all. When a row's raw
    event carries a key outside the known envelope, record its key
    structure -- keys only, never values -- once per distinct
    shape, so the attachment fields can be identified from the
    timing log and projected properly afterwards, the same way
    the widget options were found."""
    if not config_dir:
        return
    interesting = (
        any(key not in _HISTORY_RAW_KNOWN for key in raw)
        or any(key not in _HISTORY_PAYLOAD_KNOWN for key in payload)
    )
    if not interesting or len(_HISTORY_PROBED) > 12:
        return
    signature = ",".join(_key_paths(raw))
    if signature in _HISTORY_PROBED:
        return
    _HISTORY_PROBED.add(signature)
    timing_log(config_dir, "history-probe keys=" + signature[:1900])


_SUBAGENTS_PROBED = False


def _probe_subagents(config_dir, client, config):
    """Reconnaissance for the right panel's agent-activity feed: the
    web panel lists what the agent did today, which this service
    exposes (if anywhere) through subagents.list — a route that
    answered gateway probes in November, but whose response shape the
    community client never recorded. Log its key paths (keys only,
    never values) so the feed can be built against the real shape.
    Runs on a daemon thread off the tasks answer it rides along with,
    and any failure is the probe's alone."""
    global _SUBAGENTS_PROBED
    if _SUBAGENTS_PROBED or not config_dir:
        return
    _SUBAGENTS_PROBED = True

    def run():
        try:
            with client._gateway(config) as gateway:
                payload = gateway.call_json("subagents.list", timeout=20)
        except Exception:
            return
        signature = ",".join(_key_paths(payload))
        timing_log(config_dir, "subagents-probe keys=" + signature[:1900])

    threading.Thread(target=run, daemon=True).start()


_FEED_PROBED = False


def _feed_units(payload):
    """Up to a few raw unit dicts from a feed payload, for shape probing."""
    units = []
    if isinstance(payload, dict) and isinstance(payload.get("days"), list):
        for day in payload["days"]:
            if not isinstance(day, dict):
                continue
            editions = day.get("editions")
            if not isinstance(editions, list):
                continue
            for edition in editions:
                if not isinstance(edition, dict):
                    continue
                rows = edition.get("units")
                if isinstance(rows, list):
                    units.extend(u for u in rows if isinstance(u, dict))
    elif isinstance(payload, dict):
        for key in ("units", "items", "results", "data"):
            if isinstance(payload.get(key), list):
                units.extend(u for u in payload[key] if isinstance(u, dict))
                break
    elif isinstance(payload, list):
        units.extend(u for u in payload if isinstance(u, dict))
    return units[:6]


def _probe_feed_shapes(config_dir, client, config, payload):
    """Reconnaissance for the web-parity Feed page (Patrick, Nov 12):
    the web feed renders a per-post emoji, a hero image and a prompt
    card, none of whose field names the community client ever recorded.
    Log the key paths of the list payload and of the first few units
    (keys only, never values — later units carry optional fields like
    attachments that the first may lack), and, on a daemon thread once
    per host process, the prompt and status payloads' key paths, so
    the page can be built against the real shapes."""
    global _FEED_PROBED
    if _FEED_PROBED or not config_dir:
        return
    _FEED_PROBED = True
    timing_log(config_dir, "feed-probe keys=" + ",".join(_key_paths(payload))[:1900])
    seen = set()
    for unit in _feed_units(payload):
        signature = ",".join(_key_paths(unit))
        if signature and signature not in seen:
            seen.add(signature)
            timing_log(config_dir, "feed-probe unit keys=" + signature[:1900])
        if len(seen) >= 3:
            break

    def run():
        for route, label in (("feed.prompt.get", "feed-prompt-probe"),
                             ("feed.status", "feed-status-probe")):
            try:
                with client._gateway(config) as gateway:
                    answer = gateway.call_json(route, timeout=20)
            except Exception:
                continue
            signature = ",".join(_key_paths(answer))
            if signature:
                timing_log(config_dir, label + " keys=" + signature[:1900])

    threading.Thread(target=run, daemon=True).start()


def _widget_options(payload):
    """The options a history row's widget offers, when it offers any.

    Shape confirmed by the widget probe (Nov 12, 2026):
    payload.widgets[] entries carry data.options (a list of plain
    strings) and, once the reader has answered, state.data.selectedText.
    Only the first options-bearing widget projects; other widget kinds
    stay invisible here rather than guessed at.
    """
    widgets = payload.get("widgets")
    if not isinstance(widgets, list):
        return None
    for widget in widgets:
        if not isinstance(widget, dict):
            continue
        data = widget.get("data") if isinstance(widget.get("data"), dict) else {}
        options = data.get("options")
        if not isinstance(options, list):
            continue
        texts = [text for text in (optional_text(o) for o in options) if text]
        if not texts:
            continue
        state = widget.get("state") if isinstance(widget.get("state"), dict) else {}
        sdata = state.get("data") if isinstance(state.get("data"), dict) else {}
        return {"options": texts[:12],
                "selected": optional_text(sdata.get("selectedText"))}
    return None


def _nonneg_int(value):
    return value if isinstance(value, int) and not isinstance(value, bool) \
        and value >= 0 else None


def _message_attachments(payload):
    """Project a message's attachments (probe, Nov 13, 2026: they
    ride in `payload.metadata.attachments` with filename, mime_type,
    kind, bytes_len, width/height for images, caption, transcription,
    a service-side path and a sha256). The path and the hash stay
    behind -- the card shows what the reader needs (name, type,
    size, dimensions, caption) -- and strings pass the content
    redactor like every other display string. A row with no
    attachments projects nothing, keeping the wire shape unchanged
    for ordinary messages."""
    metadata = payload.get("metadata") if isinstance(
        payload.get("metadata"), dict) else {}
    raw_list = metadata.get("attachments") if isinstance(
        metadata.get("attachments"), list) else []
    attachments = []
    for item in raw_list[:8]:
        if not isinstance(item, dict):
            continue
        filename = content_text(item.get("filename"))
        if not filename:
            continue
        attachment = {
            "filename": filename,
            "mime_type": optional_text(item.get("mime_type")),
            "kind": optional_text(item.get("kind")),
            "bytes_len": _nonneg_int(item.get("bytes_len")),
            "width": _nonneg_int(item.get("width")),
            "height": _nonneg_int(item.get("height")),
            "caption": content_text(item.get("caption")),
        }
        digest = item.get("sha256")
        if isinstance(digest, str) and len(digest) == 64 and all(
                char in "0123456789abcdefABCDEF" for char in digest):
            attachment["sha256"] = digest.lower()
        transcription = content_text(item.get("transcription"))
        if transcription:
            attachment["transcription"] = transcription[:500]
        if attachment["caption"]:
            attachment["caption"] = attachment["caption"][:500]
        attachments.append(attachment)
    return attachments


# Clipboard image sends (Nov 14, 2026). The app stages pasted
# images as files under <config_dir>/paste-staging/ -- the host's
# 1 MiB frame could never carry one -- and names them in the
# request; the bridge reads the bytes, writes them service-side,
# and sends one message whose items carry the files. The remote
# copies land under pasted-images/, so a chat's attachments never
# collide with anything the reader keeps.
PASTE_STAGING_DIR = "paste-staging"
PASTE_REMOTE_DIR = "pasted-images"
MAX_PASTE_IMAGES = 4
MAX_PASTE_IMAGE_BYTES = 8 * 1024 * 1024
PASTE_EXTENSIONS = {"png": "png", "jpg": "jpeg", "jpeg": "jpeg",
                    "gif": "gif", "webp": "webp"}


def _paste_name_ok(name):
    if not isinstance(name, str) or not name.startswith("pasted-"):
        return False
    stem, dot, ext = name.rpartition(".")
    if not dot or ext not in PASTE_EXTENSIONS or len(name) > 128:
        return False
    return all(ch.isalnum() and ch.isascii() or ch == "-" for ch in stem)


def _binary_write_bodies(path, data):
    """The verified fs.write body for binary content (Nov 18, 2026).

    Learned live, not guessed: the service's validation now requires
    {path, data_base64, overwrite, append, create_parent} and refuses
    the older {content, encoding} shapes with a 422 naming the
    missing field. A 68-byte PNG written in this shape stats back
    at exactly 68 bytes; the probe below keeps the one-candidate
    list so the verdict machinery still names what ran.
    """
    import base64
    encoded = base64.b64encode(data).decode("ascii")
    return [
        {"path": path, "data_base64": encoded, "overwrite": True,
         "append": False, "create_parent": True},
    ]


def _binary_write_body(path, data, node_id):
    body = _binary_write_bodies(path, data)[0]
    if isinstance(node_id, str) and node_id:
        body["node_id"] = node_id
    return body


# A 1x1 transparent PNG (68 bytes), the binary leg's test card:
# its stored form is verifiable from the history projection
# alone (bytes_len, width, height all ride the attachment).
PROBE_PNG_B64 = ("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAACklEQVR4"
                 "2mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=")


def history_rows(rows, config_dir=None):
    rows = object_rows(rows)
    latest = {}
    for row in rows:
        message_id = required_text(row.get("message_id"))
        if not message_id:
            continue
        seq = row.get("seq")
        seq = seq if isinstance(seq, int) and not isinstance(seq, bool) and seq >= 0 else 0
        raw = row.get("raw") if isinstance(row.get("raw"), dict) else {}
        payload = raw.get("payload") if isinstance(raw.get("payload"), dict) else {}
        message = {
            "message_id": message_id, "seq": seq,
            "role": required_text(row.get("role")), "text": required_text(row.get("text")),
            "timestamp": optional_text(row.get("timestamp")),
            "status": optional_text(row.get("status") or payload.get("status") or raw.get("status")),
        }
        # The turn this message answers, when the service recorded one. The
        # live shape (Nov 21, 2026) carries the id at the payload's top level
        # and on the raw event, with the quoted text either as
        # `reply_to_text` or inside `reply_to_target`; older rows may carry
        # only the text. Both are display context, capped like any text.
        reply_id = payload.get("reply_to_message_id") or raw.get("reply_to_message_id")
        if isinstance(reply_id, str) and reply_id:
            message["reply_to_message_id"] = reply_id[:4096]
        reply_text = payload.get("reply_to_text")
        if not isinstance(reply_text, str) or not reply_text:
            target = payload.get("reply_to_target")
            reply_text = target.get("text") if isinstance(target, dict) else None
        if isinstance(reply_text, str) and reply_text:
            message["reply_to_text"] = reply_text[:4096]
        widget = _widget_options(payload)
        if widget:
            message["options"] = widget["options"]
            if widget["selected"]:
                message["selected_option"] = widget["selected"]
        attachments = _message_attachments(payload)
        if attachments:
            message["attachments"] = attachments
        if config_dir and "[[hatch_widget" in message["text"] and raw:
            _probe_widget_payload(config_dir, raw)
        if config_dir and raw:
            _probe_history_shape(config_dir, raw, payload)
        if message_id not in latest or seq >= latest[message_id]["seq"]:
            latest[message_id] = message
    return sorted(latest.values(), key=lambda row: (row["seq"], row["message_id"]))


def secure_directory(path):
    """Open each directory component with O_NOFOLLOW, pinning the final fd."""
    path = Path(path)
    if not path.is_absolute() or ".." in path.parts:
        raise BridgeFailure("invalid_request")
    fd = os.open("/", os.O_RDONLY | os.O_DIRECTORY)
    try:
        current = Path("/")
        for part in path.parts[1:]:
            current = current / part
            try:
                next_fd = os.open(part, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW, dir_fd=fd)
            except FileNotFoundError:
                raise
            except OSError:
                insecure("symlink {}: open without following a symlink is required".format(current))
            os.close(fd)
            fd = next_fd
            info = os.fstat(fd)
            mode = mode_text(info.st_mode)
            if info.st_uid not in (0, os.getuid()):
                insecure("{} {}: the folder must be owned by you or root".format(mode, current))
            if info.st_mode & 0o022:
                insecure("{} {}: group or other write is refused".format(mode, current))
        info = os.fstat(fd)
        mode = mode_text(info.st_mode)
        if info.st_uid != os.getuid():
            insecure("{} {}: the folder must be owned by you".format(mode, path))
        if info.st_mode & 0o077:
            insecure("{} {}: owner-only 0700 is required".format(mode, path))
        result, fd = fd, None
        return result
    finally:
        if fd is not None:
            os.close(fd)


def secure_file(directory_fd, name, private, path=None):
    label = str(path) if path is not None else name
    try:
        fd = os.open(name, os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory_fd)
    except FileNotFoundError:
        raise
    except OSError:
        insecure("read {}: open without following a symlink is required".format(label))
    try:
        info = os.fstat(fd)
        mode = mode_text(info.st_mode)
        if not stat.S_ISREG(info.st_mode):
            insecure("{} {}: a regular file is required".format(mode, label))
        if info.st_uid != os.getuid():
            insecure("{} {}: owned by uid {}, not you".format(mode, label, info.st_uid))
        if info.st_nlink != 1:
            insecure("{} {}: {} hard links; one is required".format(mode, label, info.st_nlink))
        if info.st_mode & (0o077 if private else 0o022):
            if private:
                insecure("{} {}: private 0600 is required".format(mode, label))
            insecure("{} {}: group or other write is refused".format(mode, label))
        if info.st_size > MAX_REQUEST:
            insecure("size {}: the file is larger than the 1 MiB limit".format(label))
        result, fd = fd, None
        return result
    finally:
        if fd is not None:
            os.close(fd)


def compatible_cookie_descriptor(source_fd, path=None):
    """Adapt HttpOnly Netscape rows in memory, never modifying the user's jar.

    The installed loader skips all # comments, including Netscape's HttpOnly
    prefix. Only that pseudo-comment prefix is removed. Credentials stay inside
    this child; a sealed private memfd keeps subsequent upstream reads pinned.
    """
    data = os.pread(source_fd, MAX_REQUEST + 1, 0)
    if len(data) > MAX_REQUEST:
        insecure("size {}: the session jar is larger than the 1 MiB limit".format(
            path if path is not None else "session jar"))
    data = b"".join(line[len(b"#HttpOnly_"):] if line.startswith(b"#HttpOnly_") else line
                    for line in data.splitlines(keepends=True))
    fd = os.memfd_create("muse-account-session", os.MFD_CLOEXEC | os.MFD_ALLOW_SEALING)
    try:
        os.fchmod(fd, 0o600)
        with os.fdopen(os.dup(fd), "wb") as output:
            output.write(data)
        os.lseek(fd, 0, os.SEEK_SET)
        # Linux UAPI fcntl.h values; standalone Python builds may omit the
        # symbolic constants even when the running kernel supports memfd seals.
        fcntl.fcntl(fd, getattr(fcntl, "F_ADD_SEALS", 1024 + 9),
                    getattr(fcntl, "F_SEAL_WRITE", 0x0008)
                    | getattr(fcntl, "F_SEAL_GROW", 0x0004)
                    | getattr(fcntl, "F_SEAL_SHRINK", 0x0002)
                    | getattr(fcntl, "F_SEAL_SEAL", 0x0001))
        result, fd = fd, None
        return result
    finally:
        if fd is not None:
            os.close(fd)


class _PinnedConfig(dict):
    """Keep the checked source descriptor out of upstream client settings."""

    source_fd: int


@contextmanager
def secure_config(config_dir, *, restore_missing=False):
    """Read nonsecret settings and pin credentials within this child only.

    Do not call upstream load_config: it writes defaults and trusts environment.
    The HttpOnly compatibility copy is sealed memory, never a persistent file.
    Connect may restore a missing jar only after its parent is pinned and checked.
    """
    directory_fd = cookie_dir_fd = cookie_fd = source_fd = None
    try:
        keyring_id = os.fspath(config_dir)
        config_dir = Path(config_dir)
        directory_fd = secure_directory(config_dir)
        settings = {}
        try:
            settings_fd = secure_file(directory_fd, "config.json", private=False,
                path=config_dir / "config.json")
        except FileNotFoundError:
            settings_fd = None
        if settings_fd is not None:
            with os.fdopen(settings_fd, encoding="utf-8") as file:
                settings = json.loads(file.read(MAX_REQUEST + 1))
            if not isinstance(settings, dict):
                raise BridgeFailure("invalid_request")
        cookie_path = settings.get("cookies_file", str(config_dir / "cookies.txt"))
        if not isinstance(cookie_path, str) or not cookie_path:
            raise BridgeFailure("invalid_request")
        cookie_path = Path(cookie_path)
        if not cookie_path.is_absolute():
            cookie_path = config_dir / cookie_path
        cookie_dir_fd = secure_directory(cookie_path.parent)
        try:
            source_fd = secure_file(cookie_dir_fd, cookie_path.name, private=True, path=cookie_path)
        except FileNotFoundError:
            if not restore_missing:
                raise
            _restore_missing_session(keyring_id, cookie_dir_fd, cookie_path.name)
            source_fd = secure_file(cookie_dir_fd, cookie_path.name, private=True, path=cookie_path)
        cookie_fd = compatible_cookie_descriptor(source_fd, cookie_path)
        config = _PinnedConfig(cookies_file=f"/proc/self/fd/{cookie_fd}",
                               node_id=required_text(settings.get("node_id")) or secrets.token_hex(8))
        config.source_fd = source_fd
        if settings.get("vm_id"):
            config["vm_id"] = required_text(settings["vm_id"])
        yield config
    except BridgeFailure as failure:
        if failure.code == "insecure_config":
            prefix = "session folder {}".format(config_dir)
            failure.detail = (prefix + ("; " + failure.detail if failure.detail else ""))[:300]
        raise
    except FileNotFoundError:
        raise BridgeFailure("auth_required") from None
    except (OSError, UnicodeError):
        raise BridgeFailure("insecure_config", detail="session folder {}: could not be read "
            "safely".format(config_dir)) from None
    except (ValueError, TypeError):
        raise BridgeFailure("invalid_request") from None
    finally:
        for fd in (cookie_fd, source_fd, cookie_dir_fd, directory_fd):
            if fd is not None:
                os.close(fd)


# The per-area subscribes the shipped 12.1 client holds open (one per
# area, verified in NoiseChannel::sendGatewayApplicationFrame): the only
# subscription methods this bridge will open. Dotted spellings are the
# canonical ones the web UI sends; the service tolerates dashed aliases,
# but the bridge always sends what the web sends.
SUBSCRIBE_METHODS = frozenset({
    "chat.subscribe", "activity.subscribe", "fs.subscribe",
    "files.subscribe", "identity.subscribe", "skills.subscribe",
    "spaces.subscribe", "theme.subscribe", "reset.subscribe",
    "navigation.subscribe",
})


def validate_reply_to(request):
    """The quoted turn a send answers, when the caller staged one.

    The id is the service's own message id, under the same bounds the
    reaction path uses. Absence is a plain send, and that path must stay
    exactly what shipped before, so nothing is filled in here.
    """
    reply_to = request.get("reply_to")
    if reply_to is None:
        return
    if (not isinstance(reply_to, str) or not 1 <= len(reply_to) <= 256
            or "\x00" in reply_to):
        raise BridgeFailure("invalid_request")


SYSTEM_READ_ROUTES = (
    "chat.history",
    "config.get",
    "vm.health",
    "vm.enrollment_health",
    "messenger.fb-check",
    "messenger.pin_status",
    "podcasts.episodes.list",
    "podcasts.feed.get",
    "feed.infinite",
    "redteam.mocks.get",
    "redteam.sidecar.tail",
    "check",
    "wallet.get",
)


def validate_request(request):
    if not isinstance(request, dict):
        raise BridgeFailure("invalid_request")
    op = request.get("op")
    allowed = {"connect": set(), "identity": set(),
               "history": {"thread", "limit"},
               "history_window": {"thread", "anchor_seq", "before_limit",
                                 "after_limit"},
               "stream_events": {"message_id", "reply_to_message_id",
                                "limit"},
               "subscribe": {"method", "body", "limit"},
               "model_get": set(),
               "model_set": {"model"},
               "grants": {"limit", "cursor", "include_revoked"},
               "scoped_permissions": {"scope_type", "scope_id",
                                     "connectors"},
               "scoped_update": {"scope_type", "scope_id",
                                "expected_revision", "connector", "method",
                                "mode", "display_name"},
               "tasks_run": {"job_id"},
               "chat_delete": {"target", "message_id"},
               "message_react": {"message_id", "emoji"},
               "watch": {"thread", "limit", "timeout", "after"},
               "activity": {"timeout"},
               "cancel": set(),
               "approvals": set(),
               "approval_history": set(),
               "decide": {"approval_id", "decision"},
               "permissions": set(),
               "revoke": {"permission_id"},
               "policy_settings": set(),
               "settings_update": {"connector_default", "network_default",
                                   "protocols"},
               "connector_reset": {"connector"},
               "delete_task": {"job_id"},
               "start_session": set(),
               "session_op": {"session_id", "kind", "title"},
               "idea_execute": {"idea_id"},
               "idea_engagement": {"id"},
               "idea_feedback": {"id"},
               "feed_react": {"unit_id", "reaction"},
               "feed_unit_delete": {"unit_id"},
               "feed_prompt_update": {"prompt"},
               "artifact_pin": {"artifact_ref", "pinned"},
               "file_delete": {"path"},
               "goal_delete": {"goal_id"},
               "goal_rename": {"goal_id", "title"},
               "goal_set_complete": {"goal_id", "completed"},
               "goal_get": {"goal_id"},
               "goal_create": {"title", "summary", "description", "emoji"},
               "goal_add_subgoal": {"parent_goal_id", "title", "summary",
                                    "description", "emoji"},
               "goals_tracking": set(),
               "idea_detail": {"idea_id"},
               "mark_seen": {"thread_id"},
               "space_share": {"slug", "share_type", "disclosure_confirmation"},
               "space_unshare": {"slug"},
               "space_delete": {"slug"},
               "space_save": {"slug"},
               "space_saved_delete": {"slug"},
               "space_export": {"slug"},
               "space_share_status": {"slug"},
               "space_share_review": {"slug"},
               "space_cvm_render": {"slug"},
               "space_share_fix": {"slug"},
               "connector_disconnect": {"connector_id"},
               "custom_connector_delete": {"name"},
               "onboarding_state": set(),
               "onboarding_identity": set(),
               "onboarding_questions": set(),
               "onboarding_tasks": set(),
               "onboarding_variants": set(),
               "chat_themes": set(),
               "system_read": {"route"},
               "ideas_reset": set(),
               "onboarding_reset": set(),
               "onboarding_complete": set(),
               "memory_consolidate": set(),
               "memory_reindex": set(),
               "chat_theme_set": {"theme_id"},
               "invite_badge_seen": {"badge_version"},
               "product_training_set": {"training_enabled"},
               "chat_unread": set(),
               "channels_status": set(),
               "billing": set(),
               "invite_badge": set(),
               "peers_status": set(),
               "shared_agents": set(),
               "shared_agent_definition": {"shared_agent_id"},
               "shared_agent_shares": {"shared_agent_id"},
               "product_improvements": set(),
               "memory_search": {"query"},
               "memory_get": {"memory_uri"},
               "meeting_transcript": {"chat_id"},
               "games_host_status": set(),
               "search": {"query"},
               "tasks": set(),
               "voices": set(),
               "activity_log": set(),
               "connectors": set(),
               "connector_detail": {"id"},
               "artifacts": {"cursor", "seen_refs"},
               "ideas": set(),
               "goals": set(),
               "feed": set(),
               "feed_search": {"q"},
               "feed_unit": {"unit_id"},
               "feed_unit_tap": {"unit_id", "kind"},
               "feed_units_seen": {"unit_ids"},
               "feed_prompts_delete": {"prompt_id"},
               "feed_regenerate": set(),
               "feed_reorder": {"unit_id", "position", "prompt_id"},
               "send": {"thread", "message", "reply_to", "device_id",
                        "expect_vm_id", "expect_identity_name"},
               "send_images": {"thread", "message", "images", "reply_to",
                               "device_id", "expect_vm_id",
                               "expect_identity_name"},
               "attach_probe": {"thread"},
               "stream_probe": {"thread"},
               "dictate": {"pcm_b64", "sample_rate_hz"},
               "link_preview": {"url", "profile"},
               "credentials_catalog": set(),
               "credentials_list": set(),
               "connectors_list": {"surface"},
               "connectors_get": {"connector_id"}}
    if not isinstance(op, str) or op not in allowed:
        raise BridgeFailure("invalid_request")
    if set(request) - ({"op", "config_dir"} | allowed[op]):
        raise BridgeFailure("invalid_request")
    directory = request.get("config_dir")
    if not isinstance(directory, str) or not directory.startswith("/") or "\x00" in directory:
        raise BridgeFailure("invalid_request")
    thread = request.get("thread")
    if thread is not None and (not isinstance(thread, str) or not thread.strip()
                               or len(thread) > 4096 or "\x00" in thread):
        raise BridgeFailure("invalid_request")
    if op == "attach_probe" and thread is None:
        # The probe writes and sends, so it needs a named thread:
        # it exists to run in a designated scratch chat, never in
        # whichever conversation happens to be open in the app.
        raise BridgeFailure("invalid_request")
    if op == "stream_probe" and thread is None:
        # The stream probe listens to one thread's events; the
        # main chat's stream is the activity read's job.
        raise BridgeFailure("invalid_request")
    if op in ("history", "watch"):
        limit = request.get("limit")
        if not isinstance(limit, int) or isinstance(limit, bool) or not 1 <= limit <= 200:
            raise BridgeFailure("invalid_request")
    if op == "message_react":
        # The id is the service's own, taken from the thread's
        # history; the emoji is one glyph. The body is the
        # live-probed shape (Nov 18, 2026): reactions.toggle with
        # {message_id, emoji}, verified on then off with the
        # reactions array re-read both ways.
        message_id = request.get("message_id")
        if (not isinstance(message_id, str) or not 1 <= len(message_id) <= 256
                or "\x00" in message_id):
            raise BridgeFailure("invalid_request")
        emoji = request.get("emoji")
        if (not isinstance(emoji, str) or not 1 <= len(emoji.strip()) <= 16
                or "\x00" in emoji):
            raise BridgeFailure("invalid_request")
    if op == "history_window":
        # The web UI pages with an anchor plus a bounded window on each side
        # instead of re-reading a long conversation in full.
        anchor = request.get("anchor_seq")
        if not isinstance(anchor, int) or isinstance(anchor, bool) or anchor < 0:
            raise BridgeFailure("invalid_request")
        for key in ("before_limit", "after_limit"):
            bound = request.get(key)
            if (not isinstance(bound, int) or isinstance(bound, bool)
                    or not 1 <= bound <= 200):
                raise BridgeFailure("invalid_request")
    if op == "stream_events":
        # The web UI replays a turn from exactly one anchor: the message
        # id or the id it replies to. Both at once, or neither, is a
        # malformed request, not a wider replay.
        anchors = [request.get("message_id"), request.get("reply_to_message_id")]
        if sum(isinstance(a, str) and 1 <= len(a) <= 4096 and "\x00" not in a
               for a in anchors) != 1:
            raise BridgeFailure("invalid_request")
        limit = request.get("limit")
        if not isinstance(limit, int) or isinstance(limit, bool) or not 1 <= limit <= 200:
            raise BridgeFailure("invalid_request")
    if op == "subscribe":
        # One bounded listen on exactly one per-area subscription. The
        # method must be one the shipped client holds open; a well-formed
        # name outside that set is unsupported_method (the shipped
        # client's own local answer), while a malformed method is still
        # an invalid request.
        method = request.get("method")
        if (not isinstance(method, str) or not 1 <= len(method) <= 128
                or "\x00" in method):
            raise BridgeFailure("invalid_request")
        if method not in SUBSCRIBE_METHODS:
            raise BridgeFailure("unsupported_method")
        limit = request.get("limit")
        if not isinstance(limit, int) or isinstance(limit, bool) or not 1 <= limit <= 200:
            raise BridgeFailure("invalid_request")
        body = request.get("body")
        if body is not None:
            if not isinstance(body, dict):
                raise BridgeFailure("invalid_request")
            for key, value in body.items():
                if (not isinstance(key, str) or not 1 <= len(key) <= 64
                        or "\x00" in key):
                    raise BridgeFailure("invalid_request")
                if isinstance(value, bool):
                    continue
                if isinstance(value, int):
                    if not -10 ** 9 <= value <= 10 ** 9:
                        raise BridgeFailure("invalid_request")
                    continue
                if isinstance(value, str):
                    if not 1 <= len(value) <= 1024 or "\x00" in value:
                        raise BridgeFailure("invalid_request")
                    continue
                if isinstance(value, list):
                    if (len(value) > 64 or any(
                            not isinstance(item, str)
                            or not 1 <= len(item) <= 1024
                            or "\x00" in item for item in value)):
                        raise BridgeFailure("invalid_request")
                    continue
                raise BridgeFailure("invalid_request")
    if op == "dictate":
        # voice.dictation (Mac route table, POST /api/voice/dictation
        # ?sample_rate_hz={...}): raw audio bytes in the body, the
        # rate in the query the path template names. Only the two
        # rates the client records; anything else is guesswork.
        import base64 as _b64
        encoded = request.get("pcm_b64")
        try:
            pcm = _b64.b64decode(encoded, validate=True) if isinstance(
                encoded, str) else None
        except Exception:
            pcm = None
        if not pcm or len(pcm) > 8 * 1024 * 1024:
            raise BridgeFailure("invalid_request")
        rate = request.get("sample_rate_hz")
        if rate not in (8000, 16000):
            raise BridgeFailure("invalid_request")
    if op == "link_preview":
        # link_preview (Mac route table, POST /api/link-preview):
        # the url goes out as JSON, the card fields ride back. Only
        # http(s) urls travel; the profile overrides per the web's
        # `{url, profile?}` body shape.
        url = request.get("url")
        if (not isinstance(url, str) or not 1 <= len(url) <= 2048
                or "\x00" in url
                or not (url.startswith("https://")
                        or url.startswith("http://"))):
            raise BridgeFailure("invalid_request")
        profile = request.get("profile")
        if (profile is not None
                and (not isinstance(profile, str)
                     or not 1 <= len(profile) <= 256
                     or "\x00" in profile)):
            raise BridgeFailure("invalid_request")
    if op == "model_set":
        # The id is the service's own, taken from a model.get listing or
        # the picker; anything else would be selecting a guess.
        model = request.get("model")
        if (not isinstance(model, str) or not 1 <= len(model) <= 256
                or "\x00" in model):
            raise BridgeFailure("invalid_request")
    if op == "grants":
        # The issued-access inventory behind the Policy page. The web UI
        # pages it with an opaque cursor and an include_revoked flag.
        limit = request.get("limit")
        if not isinstance(limit, int) or isinstance(limit, bool) or not 1 <= limit <= 200:
            raise BridgeFailure("invalid_request")
        cursor = request.get("cursor")
        if cursor is not None and (not isinstance(cursor, str)
                                   or not 1 <= len(cursor) <= 4096
                                   or "\x00" in cursor):
            raise BridgeFailure("invalid_request")
        revoked = request.get("include_revoked", False)
        if not isinstance(revoked, bool):
            raise BridgeFailure("invalid_request")
    if op == "scoped_permissions":
        # One connector scope's allow/ask/deny map. Identifiers travel short
        # and NUL-free like thread ids; connectors arrive as a small list
        # and leave as the comma string the route takes.
        for key in ("scope_type", "scope_id"):
            value = request.get(key)
            if (not isinstance(value, str) or not 1 <= len(value) <= 256
                    or "\x00" in value):
                raise BridgeFailure("invalid_request")
        connectors = request.get("connectors")
        if connectors is not None:
            if (not isinstance(connectors, list) or len(connectors) > 32
                    or any(not isinstance(c, str) or not 1 <= len(c) <= 128
                           or "\x00" in c for c in connectors)):
                raise BridgeFailure("invalid_request")
            if not connectors:
                connectors = None
    if op == "tasks_run":
        # The id is the service's own, taken from the schedule listing it
        # published; anything else would be running a guess.
        job_id = request.get("job_id")
        if (not isinstance(job_id, str) or not 1 <= len(job_id) <= 256
                or "\x00" in job_id):
            raise BridgeFailure("invalid_request")
    if op == "scoped_update":
        # The write half of the scoped model. The revision is the read's:
        # a stale page must fail loudly rather than overwrite a newer one.
        for key in ("scope_type", "scope_id", "connector", "method"):
            value = request.get(key)
            if (not isinstance(value, str) or not 1 <= len(value) <= 256
                    or "\x00" in value):
                raise BridgeFailure("invalid_request")
        revision = request.get("expected_revision")
        if (not isinstance(revision, int) or isinstance(revision, bool)
                or revision < 0):
            raise BridgeFailure("invalid_request")
        if request.get("mode") not in ("allow", "ask", "deny"):
            raise BridgeFailure("invalid_request")
        name = request.get("display_name")
        if (not isinstance(name, str) or not 1 <= len(name) <= 256
                or "\x00" in name):
            raise BridgeFailure("invalid_request")
    if op == "chat_delete":
        # One row or one turn, named by the history listing's own id.
        if request.get("target") not in ("message", "turn"):
            raise BridgeFailure("invalid_request")
        message_id = request.get("message_id")
        if (not isinstance(message_id, str)
                or not 1 <= len(message_id) <= 4096
                or "\x00" in message_id):
            raise BridgeFailure("invalid_request")
    if op in ("watch", "activity"):
        timeout = request.get("timeout")
        if not isinstance(timeout, int) or isinstance(timeout, bool) or not 1 <= timeout <= 60000:
            raise BridgeFailure("invalid_request")
        # A status read is a bounded listen, not a long-poll: keep it short so
        # the shared control connection cannot be pinned for a whole minute.
        if op == "activity" and timeout > 30000:
            raise BridgeFailure("invalid_request")
        if "after" in request:
            after = request["after"]
            if not isinstance(after, str) or not 1 <= len(after) <= 256:
                raise BridgeFailure("invalid_request")
    if "expect_vm_id" in request or "expect_identity_name" in request:
        for key in ("expect_vm_id", "expect_identity_name"):
            value = request.get(key)
            if not isinstance(value, str) or not value or len(value) > 256 or "\x00" in value:
                raise BridgeFailure("invalid_request")
    if "device_id" in request:
        device = request["device_id"]
        if not isinstance(device, str) or re.fullmatch(r"[A-Za-z0-9_-]{1,128}", device) is None:
            raise BridgeFailure("invalid_request")
    if op == "decide":
        approval_id = request.get("approval_id")
        if (not isinstance(approval_id, str) or not 1 <= len(approval_id) <= 256
                or "\x00" in approval_id):
            raise BridgeFailure("invalid_request")
        # Refuse an outcome the service never published rather than guessing a
        # mapping: a decision is a write, and a wrong word is not recoverable.
        if request.get("decision") not in DECISIONS:
            raise BridgeFailure("invalid_request")
    if op == "revoke":
        # The id is the service's own, taken from the active listing it
        # published; anything else would be revoking a guess.
        permission_id = request.get("permission_id")
        if (not isinstance(permission_id, str) or not 1 <= len(permission_id) <= 256
                or "\x00" in permission_id):
            raise BridgeFailure("invalid_request")
    if op == "connector_reset":
        # The name is the service's own, taken from the settings it
        # published; it becomes one path segment of the reset route,
        # so it is held to a path segment's alphabet.
        connector = request.get("connector")
        if (not isinstance(connector, str)
                or not _CONNECTOR_NAME.fullmatch(connector)):
            raise BridgeFailure("invalid_request")
    if op == "settings_update":
        # Shape only: the service owns the policy vocabulary and
        # names it in its refusals, so a wrong word dies there,
        # not here. At least one of the three must ride, as the
        # service requires; confidential_vm stays unoffered (the
        # service answers it exists only on confidential VMs).
        present = 0
        for key in ("connector_default", "network_default"):
            value = request.get(key)
            if value is None:
                continue
            present += 1
            if (not isinstance(value, str) or not 1 <= len(value.strip()) <= 32
                    or "\x00" in value):
                raise BridgeFailure("invalid_request")
        protocols = request.get("protocols")
        if protocols is not None:
            present += 1
            if not isinstance(protocols, dict) or not 1 <= len(protocols) <= 64:
                raise BridgeFailure("invalid_request")
            try:
                compact = json.dumps(protocols)
            except (TypeError, ValueError):
                raise BridgeFailure("invalid_request")
            if len(compact) > 4096:
                raise BridgeFailure("invalid_request")
            for name, mode in protocols.items():
                if (not isinstance(name, str) or not 1 <= len(name.strip()) <= 64
                        or "\x00" in name
                        or not isinstance(mode, str) or not 1 <= len(mode.strip()) <= 32
                        or "\x00" in mode):
                    raise BridgeFailure("invalid_request")
        if present == 0:
            raise BridgeFailure("invalid_request")
    if op == "delete_task":
        # The id is the service's own, taken from the schedule listing it
        # published; anything else would be deleting a guess.
        job_id = request.get("job_id")
        if (not isinstance(job_id, str) or not 1 <= len(job_id) <= 256
                or "\x00" in job_id):
            raise BridgeFailure("invalid_request")
    if op in ("goal_delete", "goal_get", "feed_unit_delete",
                "idea_engagement", "idea_feedback"):
        # The id is the service's own, taken from the listing
        # it published; anything else would be touching a guess.
        # The feed route is the same evidence class as the goal
        # one: a path-only DELETE from the recorded route table.
        # The idea verbs are the live-probed shapes (Nov 18, 2026):
        # engagement carries {event_type: feedback_up} ("More like
        # this"), feedback carries {feedback: feedback_down} ("Not
        # interested", which dismisses the card).
        field = {"goal_delete": "goal_id", "goal_get": "goal_id",
                 "feed_unit_delete": "unit_id",
                 "idea_engagement": "id", "idea_feedback": "id"}[op]
        value = request.get(field)
        if (not isinstance(value, str) or not 1 <= len(value) <= 256
                or "\x00" in value):
            raise BridgeFailure("invalid_request")
    if op == "goal_rename":
        # The id is the service's own, taken from the goals
        # listing; the title is the reader's own words. The body
        # is the live-probed shape (Nov 18, 2026): PATCH
        # /goals/{id} {title}, verified rename and restore on a
        # scratch goal that was deleted after.
        goal_id = request.get("goal_id")
        title = request.get("title")
        if (not isinstance(goal_id, str) or not 1 <= len(goal_id) <= 256
                or "\x00" in goal_id):
            raise BridgeFailure("invalid_request")
        if (not isinstance(title, str) or not 1 <= len(title.strip()) <= 256
                or "\x00" in title):
            raise BridgeFailure("invalid_request")
    if op == "goal_set_complete":
        # The id is the service's own, taken from the goals
        # listing; the flag is a real boolean, never a truthy
        # string. The body is the live-probed shape (Nov 18,
        # 2026): PATCH /goals/{id} {status: completed|active},
        # verified both ways on a scratch goal deleted after.
        goal_id = request.get("goal_id")
        if (not isinstance(goal_id, str) or not 1 <= len(goal_id) <= 256
                or "\x00" in goal_id):
            raise BridgeFailure("invalid_request")
        if not isinstance(request.get("completed"), bool):
            raise BridgeFailure("invalid_request")
    if op in ("goal_add_subgoal", "goal_create"):
        # The parent id is the service's own, taken from the goals
        # listing (subgoal only); the words are the reader's own.
        # The body is the live-probed shape (Nov 18, 2026): POST
        # /goals with {title, summary, description, emoji} plus
        # {parent_goal_id} for a subgoal, verified on scratch goals
        # that were deleted after. Field caps mirror the listing
        # projector: overlong text fails here, never at the service.
        if op == "goal_add_subgoal":
            parent_goal_id = request.get("parent_goal_id")
            if (not isinstance(parent_goal_id, str)
                    or not 1 <= len(parent_goal_id) <= 256
                    or "\x00" in parent_goal_id):
                raise BridgeFailure("invalid_request")
        for key, limit in (("title", 256), ("summary", 500),
                           ("description", 4000), ("emoji", 16)):
            value = request.get(key)
            if (not isinstance(value, str)
                    or not 1 <= len(value.strip()) <= limit
                    or "\x00" in value):
                raise BridgeFailure("invalid_request")
    if op == "idea_detail":
        # The id is the service's own, taken from the ideas
        # listing it published; anything else would be reading a
        # guess. Read-only: the shaped detail, never raw payload.
        idea_id = request.get("idea_id")
        if (not isinstance(idea_id, str) or not 1 <= len(idea_id) <= 256
                or "\x00" in idea_id):
            raise BridgeFailure("invalid_request")
    if op == "feed_prompt_update":
        # The reader's own words, replacing the feed prompt. The
        # body is the live-probed shape (Nov 18, 2026): PATCH
        # /api/feed/prompt {prompt}, verified change and restore
        # with the prompt re-read both ways.
        prompt = request.get("prompt")
        if (not isinstance(prompt, str) or not 1 <= len(prompt.strip()) <= 4000
                or "\x00" in prompt):
            raise BridgeFailure("invalid_request")
    if op == "artifact_pin":
        # The reference is the service's own, taken from the Library
        # listing it published; the flag is a real boolean, never a
        # truthy string. The body is the live-probed shape (Nov 18,
        # 2026): {artifact_ref, pinned}, verified pin and unpin with
        # the state re-read from the listing both ways.
        artifact_ref = request.get("artifact_ref")
        if (not isinstance(artifact_ref, str) or not 1 <= len(artifact_ref) <= 256
                or "\x00" in artifact_ref):
            raise BridgeFailure("invalid_request")
        if not isinstance(request.get("pinned"), bool):
            raise BridgeFailure("invalid_request")
    if op == "file_delete":
        # The path is the service's own, taken from the Library
        # listing it published; anything else would be deleting a
        # guess. Absolute paths are refused service-side, so one
        # carrying a leading slash fails here first.
        path = request.get("path")
        if (not isinstance(path, str) or not 1 <= len(path) <= 1024
                or "\x00" in path or path.startswith("/")):
            raise BridgeFailure("invalid_request")
    if op == "mark_seen":
        # The id is the service's own, taken from the sessions
        # listing it published; anything else would be marking a
        # guess as read.
        thread_id = request.get("thread_id")
        if (not isinstance(thread_id, str) or not 1 <= len(thread_id) <= 256
                or "\x00" in thread_id):
            raise BridgeFailure("invalid_request")
    if op == "search":
        # The reader's own words, sent to the service's search
        # route; the length bound keeps one request one request.
        query = request.get("query")
        if (not isinstance(query, str) or not 1 <= len(query) <= 512
                or "\x00" in query):
            raise BridgeFailure("invalid_request")
    if op in ("memory_search", "memory_get"):
        # The memory routes take their arguments in a JSON body: a live
        # probe (Nov 14, 2026) refused `q`, query parameters and an empty
        # body, and refused an empty query, so exactly the field the
        # service named is sent. The get address must be one a hit
        # published (`memory://...`), never a path assembled here.
        if op == "memory_search":
            query = request.get("query")
            if (not isinstance(query, str) or not 1 <= len(query) <= 512
                    or "\x00" in query):
                raise BridgeFailure("invalid_request")
        else:
            uri = request.get("memory_uri")
            if (not isinstance(uri, str) or not uri.startswith("memory://")
                    or not 1 <= len(uri) <= 2048 or "\x00" in uri):
                raise BridgeFailure("invalid_request")
    if op == "connectors_list":
        # The surface token is the app's own naming for where the
        # connector row sits; it is one short word, never a path.
        surface = request.get("surface")
        if surface is not None and (not isinstance(surface, str)
                                    or not 1 <= len(surface) <= 128
                                    or "/" in surface or "\x00" in surface):
            raise BridgeFailure("invalid_request")
    if op == "connectors_get":
        connector_id = request.get("connector_id")
        if (not isinstance(connector_id, str) or not 1 <= len(connector_id) <= 128
                or "/" in connector_id or "\x00" in connector_id):
            raise BridgeFailure("invalid_request")
    if op in ("space_share", "space_unshare", "space_delete", "space_save",
              "space_saved_delete", "space_export", "space_share_status",
              "space_share_review", "space_cvm_render", "space_share_fix"):
        # The slug is the service's own, taken from the Library
        # listing's open target; it is one path segment, so a
        # slash would be aiming the route somewhere else.
        slug = request.get("slug")
        if (not isinstance(slug, str) or not 1 <= len(slug) <= 256
                or "\x00" in slug or "/" in slug):
            raise BridgeFailure("invalid_request")
    if op == "custom_connector_delete":
        # A custom connector's name, as its own list published it
        # (`custom.<slug>`).
        name = request.get("name")
        if (not isinstance(name, str) or not 1 <= len(name) <= 256
                or "\x00" in name):
            raise BridgeFailure("invalid_request")
    if op == "connector_disconnect":
        # The connector id is the service's own from `connectors.list`;
        # it is one path segment, so a slash would aim elsewhere.
        connector_id = request.get("connector_id")
        if (not isinstance(connector_id, str) or not 1 <= len(connector_id) <= 256
                or "\x00" in connector_id or "/" in connector_id):
            raise BridgeFailure("invalid_request")
    if op == "space_share":
        # The web's own share dialog always names a share_type
        # ("cloudflare" at the call site); the service enforces
        # the value itself, so shape only is checked here.
        share_type = request.get("share_type")
        if (not isinstance(share_type, str)
                or not 1 <= len(share_type.strip()) <= 64
                or "\x00" in share_type):
            raise BridgeFailure("invalid_request")
        confirmation = request.get("disclosure_confirmation")
        if confirmation is not None:
            # The round-trip object the service issued: forwarded
            # back verbatim on Publish, never displayed. The token
            # is the web's own 64-hex shape; anything else is
            # refused before it can ride.
            token = confirmation.get("token") if isinstance(
                confirmation, dict) else None
            try:
                compact = json.dumps(confirmation)
            except (TypeError, ValueError):
                raise BridgeFailure("invalid_request")
            if (not isinstance(token, str)
                    or not re.fullmatch(r"[a-f0-9]{64}", token)
                    or len(compact) > 4096):
                raise BridgeFailure("invalid_request")
    if op == "artifacts" and "cursor" in request:
        # A paging request hands back the opaque cursor the last
        # page issued, plus the references already shown so the
        # continuation can be proven rather than assumed.
        cursor = request.get("cursor")
        if (not isinstance(cursor, str) or not 1 <= len(cursor) <= 2048
                or "\x00" in cursor):
            raise BridgeFailure("invalid_request")
        seen_refs = request.get("seen_refs")
        if (not isinstance(seen_refs, list) or len(seen_refs) > 500
                or any(not isinstance(ref, str) or len(ref) > 300
                       or "\x00" in ref for ref in seen_refs)):
            raise BridgeFailure("invalid_request")
    if op == "idea_execute":
        # The id is the service's own, taken from the idea-cards
        # listing it published; anything else would be executing a
        # guess. The body is the recorded consumer's: the id again
        # (the route also takes it as a path param) and mode "full".
        idea_id = request.get("idea_id")
        if (not isinstance(idea_id, str) or not 1 <= len(idea_id) <= 256
                or "\x00" in idea_id):
            raise BridgeFailure("invalid_request")
    if op == "feed_react":
        # The unit id comes from the feed listing the service
        # published, and the reaction is one short visible glyph
        # string -- the recorded consumer sends exactly
        # {"reaction": <that string>}.
        unit_id = request.get("unit_id")
        if (not isinstance(unit_id, str) or not 1 <= len(unit_id) <= 256
                or "\x00" in unit_id):
            raise BridgeFailure("invalid_request")
        reaction = request.get("reaction")
        if (not isinstance(reaction, str) or not 1 <= len(reaction) <= 16
                or any(ord(c) < 32 for c in reaction)):
            raise BridgeFailure("invalid_request")
    if op == "feed_search":
        # A search is a query string the user typed: trimmed, bounded, and
        # free of control characters. The service rejects an empty q itself
        # (400 "feed search needs `q` or `category`"), so an empty one is
        # refused here -- before a gateway exists.
        query = request.get("q")
        if (not isinstance(query, str) or not query.strip()
                or len(query.strip()) > 200
                or any(ord(c) < 32 for c in query)):
            raise BridgeFailure("invalid_request")
    if op == "feed_unit_tap":
        # The tap kind is the enum the service itself named when an
        # invalid kind was refused (Dec 2, 2026): unknown values are
        # rejected here, before a gateway exists.
        unit_id = request.get("unit_id")
        if (not isinstance(unit_id, str) or not 1 <= len(unit_id) <= 128
                or re.fullmatch(r"[A-Za-z0-9_.:-]+", unit_id) is None
                or "\x00" in unit_id):
            raise BridgeFailure("invalid_request")
        if request.get("kind") not in FEED_TAP_KINDS:
            raise BridgeFailure("invalid_request")
    if op == "feed_units_seen":
        # Seen markers: the service's own params are unit_ids (or
        # views), and the ids must look like the listing's.
        unit_ids = request.get("unit_ids")
        if not isinstance(unit_ids, list) or not 1 <= len(unit_ids) <= 50:
            raise BridgeFailure("invalid_request")
        for unit_id in unit_ids:
            if (not isinstance(unit_id, str)
                    or not 1 <= len(unit_id) <= 128
                    or re.fullmatch(r"[A-Za-z0-9_.:-]+", unit_id) is None
                    or "\x00" in unit_id):
                raise BridgeFailure("invalid_request")
    if op == "feed_reorder":
        # The service's own parameter names, from its validation refusal
        # (Dec 2, 2026): unit_id, position, prompt_id. The prompt id is
        # optional; an unknown field is refused here rather than sent.
        unit_id = request.get("unit_id")
        if (not isinstance(unit_id, str) or not 1 <= len(unit_id) <= 128
                or re.fullmatch(r"[A-Za-z0-9_.:-]+", unit_id) is None
                or "\x00" in unit_id):
            raise BridgeFailure("invalid_request")
        position = request.get("position")
        if not isinstance(position, int) or isinstance(position, bool) \
                or not 0 <= position <= 10_000:
            raise BridgeFailure("invalid_request")
        if "prompt_id" in request:
            prompt_id = request.get("prompt_id")
            if (not isinstance(prompt_id, str)
                    or not 1 <= len(prompt_id) <= 128
                    or re.fullmatch(r"[A-Za-z0-9_.:-]+", prompt_id) is None):
                raise BridgeFailure("invalid_request")
    if op == "feed_prompts_delete":
        # A path-only DELETE: the id names the prompt, no body.
        prompt_id = request.get("prompt_id")
        if (not isinstance(prompt_id, str) or not 1 <= len(prompt_id) <= 128
                or re.fullmatch(r"[A-Za-z0-9_.:-]+", prompt_id) is None
                or "\x00" in prompt_id):
            raise BridgeFailure("invalid_request")
    if op == "feed_unit":
        # One unit's detail, named by the id the feed listing published.
        # Bounded and character-checked before a gateway exists, so a page
        # cannot use this read to probe arbitrary paths.
        unit_id = request.get("unit_id")
        if (not isinstance(unit_id, str) or not 1 <= len(unit_id) <= 128
                or re.fullmatch(r"[A-Za-z0-9_.:-]+", unit_id) is None
                or "\x00" in unit_id):
            raise BridgeFailure("invalid_request")
    if op == "session_op":
        # Same rule: the id comes from the session listing the
        # service published, the kind from the recorded route table,
        # and a title belongs to rename alone -- required there,
        # refused everywhere else, so no op can smuggle fields into
        # another op's body.
        session_id = request.get("session_id")
        if (not isinstance(session_id, str) or not 1 <= len(session_id) <= 256
                or "\x00" in session_id):
            raise BridgeFailure("invalid_request")
        kind = request.get("kind")
        if kind not in SESSION_OP_KINDS:
            raise BridgeFailure("invalid_request")
        title = request.get("title")
        if kind == "rename":
            if (not isinstance(title, str) or not title.strip()
                    or len(title) > 300 or "\x00" in title):
                raise BridgeFailure("invalid_request")
        elif title is not None:
            raise BridgeFailure("invalid_request")
    if op == "connector_detail":
        # The id comes from the held connector listing, never from a page
        # that made one up: lower-case ids with dots, dashes and underscores
        # are what the service publishes.
        connector_id = request.get("id")
        if (not isinstance(connector_id, str) or not 1 <= len(connector_id) <= 128
                or re.fullmatch(r"[a-z0-9_.-]+", connector_id) is None
                or "\x00" in connector_id):
            raise BridgeFailure("invalid_request")
    if op == "send":
        message = request.get("message")
        if not isinstance(message, str) or not message.strip() or len(message.encode("utf-8")) > 512 * 1024:
            raise BridgeFailure("invalid_request")
        validate_reply_to(request)
    if op == "send_images":
        # An image send may carry no text at all -- the web sends
        # image-only messages -- but it must carry at least one
        # staged image, and every name must be one the client
        # could have staged: a bare pasted-<token>.<ext> basename,
        # never a path.
        message = request.get("message")
        if not isinstance(message, str) or len(message.encode("utf-8")) > 512 * 1024:
            raise BridgeFailure("invalid_request")
        images = request.get("images")
        if not isinstance(images, list) or not 1 <= len(images) <= MAX_PASTE_IMAGES:
            raise BridgeFailure("invalid_request")
        for name in images:
            if not _paste_name_ok(name):
                raise BridgeFailure("invalid_request")
        validate_reply_to(request)


def provides_checkout(site_dir):
    """True when this site-packages exposes the community checkout.

    The installer links the checkout with a `.pth` entry instead of installing
    a `muse_mcp` package, so a directory holding no `muse_mcp` of its own can
    still be exactly the one that provides it.
    """
    try:
        if (site_dir / "muse_mcp").exists():
            return True
        for entry in sorted(site_dir.glob("*.pth")):
            try:
                lines = entry.read_text(encoding="utf-8", errors="replace").splitlines()
            except OSError:
                continue
            for line in lines:
                line = line.strip()
                if not line or line.startswith(("#", "import ", "import\t")):
                    continue
                if (Path(line) / "muse_mcp").exists():
                    return True
    except OSError:
        return False
    return False


def ensure_paths(prefix=None, version=None):
    """Restore the venv's site-packages and its `.pth` entries if missing.

    A launcher can start this interpreter with the venv prefix set while site
    handling stayed incomplete. `site.addsitedir` then does exactly what the
    interpreter would have done: add the directory and process its `.pth`, so
    both the community checkout and its dependencies become importable.
    """
    import site
    import sys
    prefix = Path(prefix or sys.prefix)
    version = version or "python{}.{}".format(*sys.version_info[:2])
    candidates = [prefix / "lib" / version / "site-packages",
                  prefix / "lib64" / version / "site-packages"]
    if not any(candidate.is_dir() for candidate in candidates):
        # The venv was built by another interpreter version, which is what a
        # container with its own Python produces. Its pure-Python and abi3
        # dependencies still load; a compiled-only one fails by module name
        # instead of the whole bridge reporting itself missing.
        candidates = [site_dir for site_dir in sorted(prefix.glob("lib*/python*/site-packages"))
                      if provides_checkout(site_dir)]
    for candidate in candidates:
        if candidate.is_dir() and str(candidate) not in sys.path:
            site.addsitedir(str(candidate))


def fallback_paths(prefix=None, executable=None):
    """What the pinned install provides when site handling did not run.

    A venv normally exposes the community checkout through a `.pth` entry and
    its dependencies through site-packages. A launcher that starts this
    interpreter without that processing leaves both off `sys.path`, which looks
    exactly like an uninstalled bridge. Both still exist on disk beside the
    interpreter, so the bridge can add them itself.
    """
    import sys
    prefix = Path(prefix or sys.prefix)
    executable = Path(executable or sys.executable)
    version = "python{}.{}".format(*sys.version_info[:2])
    roots = [prefix.parent, prefix]
    if len(executable.parents) > 2:
        roots.append(executable.parents[2])
    paths = []
    for root in roots:
        for candidate in (root / "source",
                          root / ".venv" / "lib" / version / "site-packages",
                          root / "lib" / version / "site-packages"):
            text = str(candidate)
            if candidate.is_dir() and text not in paths:
                paths.append(text)
    return paths


def write_report(exc):
    """Record what this process actually sees when the import fails.

    Local-only (0700 directory, 0600 file, paths and module names, never file
    contents or credentials). The status line cannot carry this much, and the
    same message kept firing for states that look identical from outside.
    """
    import sys
    try:
        directory = Path.home() / ".local/state/unofficial-muse-for-linux"
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        version = "python{}.{}".format(*sys.version_info[:2])
        site_dirs = {}
        for candidate in (Path(sys.prefix) / "lib" / version / "site-packages",
                          Path(sys.prefix) / "lib64" / version / "site-packages"):
            readable = candidate.is_dir()
            site_dirs[str(candidate)] = {
                "exists": candidate.exists(),
                "listable": readable,
                "entries": sorted(os.listdir(candidate))[:40] if readable else [],
            }
        report = {
            "kind": type(exc).__name__,
            "missing": getattr(exc, "name", None),
            "python": sys.version,
            "executable": sys.executable,
            "prefix": sys.prefix,
            "base_prefix": sys.base_prefix,
            "flags": {"no_site": bool(sys.flags.no_site),
                      "isolated": bool(sys.flags.isolated)},
            "uid": os.getuid(),
            "cwd": os.getcwd(),
            "sys_path": list(sys.path),
            "site_dirs": site_dirs,
        }
        target = directory / "bridge-report.json"
        descriptor = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
        with os.fdopen(descriptor, "w", encoding="utf-8") as handle:
            json.dump(report, handle, indent=2)
    except Exception:
        pass


def import_client():
    """Return (MuseClient, None) or (None, why the import could not complete)."""
    import sys
    search_path = tuple(sys.path)
    # Repair incomplete site handling before the first attempt: a launcher can
    # set the venv prefix yet leave its site-packages unprocessed.
    ensure_paths()
    try:
        from muse_mcp.client import MuseClient
        return MuseClient, None
    except (ImportError, OSError) as exc:
        first = exc
    added = False
    for path in fallback_paths():
        if path not in sys.path:
            sys.path.append(path)
            added = True
    if added:
        try:
            from muse_mcp.client import MuseClient
            return MuseClient, None
        except (ImportError, OSError) as exc:
            write_report(exc)
            return None, import_detail(exc, search_path)
    write_report(first)
    return None, import_detail(first, search_path)


@contextmanager
def shared_gateway(client, config):
    """Hold one upstream connection for a whole request, when supported.

    Every gateway call otherwise pays its own Noise handshake: measured at
    1.5-2.2s, against ~0.1s for a call on an already-open connection, and one
    request makes up to four calls (a send reads history, dispatches and reads
    history again to confirm).
    """
    scope = getattr(client, "gateway_scope", None)
    if scope is None:
        yield
        return
    with scope(config):
        yield


def _source_roots_with_manifest():
    """Installed community source roots carrying an integrity manifest:
    an import-path directory holding both `muse_mcp` and the installer's
    `.manifest-sha256`. Roots without a manifest are legacy installs,
    reported nowhere and never failed."""
    roots = []
    for entry in sys.path:
        if not entry:
            continue
        root = Path(entry)
        try:
            if (root / "muse_mcp").is_dir() and (root / ".manifest-sha256").is_file():
                resolved = str(root.resolve())
                if resolved not in roots:
                    roots.append(resolved)
        except OSError:
            continue
    return roots


def verify_source_manifests():
    """Recompute every installer manifest and fail closed on mismatch,
    so a post-install modification of the fetched source cannot ride
    into a request. Covers every recorded file plus any new executable
    shape (`.py`, `.pth`, `.so`) the manifest does not name. Returns
    the verified root count; zero means legacy installs only."""
    verified = 0
    for root in _source_roots_with_manifest():
        base = Path(root)
        expected = {}
        for line in (base / ".manifest-sha256").read_text(encoding="utf-8").splitlines():
            if line.startswith("symlink:"):
                name, _, target = line[len("symlink:"):].partition("->")
                expected[name] = ("link", target)
            else:
                digest, _, name = line.partition("  ")
                if digest and name:
                    expected[name] = ("file", digest)
        if not expected:
            raise BridgeFailure("bridge_unavailable", detail="empty integrity manifest")
        for name, (kind, want) in expected.items():
            target = base / name
            if kind == "link":
                if not target.is_symlink() or os.readlink(target) != want:
                    raise BridgeFailure(
                        "bridge_unavailable",
                        detail="installed community source failed its integrity check")
            elif not target.is_file() or hashlib.sha256(target.read_bytes()).hexdigest() != want:
                raise BridgeFailure(
                    "bridge_unavailable",
                    detail="installed community source failed its integrity check")
        for found in base.rglob("*"):
            if not found.is_file() or found.name == ".manifest-sha256":
                continue
            if found.suffix in {".py", ".pth", ".so"}:
                try:
                    rel = found.relative_to(base).as_posix()
                except ValueError:
                    continue
                if rel not in expected:
                    raise BridgeFailure(
                        "bridge_unavailable",
                        detail="unrecorded executable file in the community source")
        verified += 1
    return verified


def community_client(config):
    MuseClient, detail = import_client()
    if MuseClient is None:
        raise BridgeFailure("bridge_unavailable", detail=detail) from None
    # Tamper-evident dependency: a post-install modification of the
    # fetched source fails the request before any of it runs. Legacy
    # installs without a manifest skip silently.
    verify_source_manifests()
    class AwaitedMuseClient(MuseClient):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            self._shared_gateway = None

        @contextmanager
        def gateway_scope(self, config):
            if self._shared_gateway is not None:
                yield self._shared_gateway
                return
            with super()._gateway(config) as gateway:
                self._shared_gateway = gateway
                try:
                    yield gateway
                finally:
                    self._shared_gateway = None

        @contextmanager
        def _gateway(self, config):
            if self._shared_gateway is not None:
                yield self._shared_gateway
                return
            with super()._gateway(config) as gateway:
                yield gateway

        @contextmanager
        def gateway_fresh(self, config):
            # A live listener must never share the request's connection: the
            # transport keeps one frame consumer per connection, so a
            # background subscribe reader would steal frames that belong to
            # the probes' streams and corrupt the stateful Noise decrypt.
            # The shipped 12.1 client likewise opens a dedicated socket for
            # its session subscription.
            with super()._gateway(config) as gateway:
                yield gateway

        def send(self, message, thread=None, wait_seconds=0, fire_and_forget=True,
                 device_id=None, reply_to=None):
            # Dispatch only: open the chat stream, write the prompt, return.
            # An earlier version read the stream's response to its end to
            # keep the connection alive until the server processed the
            # request — but that response IS the agent's turn, so every send
            # waited out the whole reply before the app even learned the
            # dispatch had completed, and a quiet stream could hold it far
            # longer. The write itself is synchronous, and this send runs
            # inside the bridge's send operation, whose confirmation loop
            # keeps reading history on this same connection for seconds
            # after the dispatch: the connection closing instantly after
            # the write — the failure that once lost a live prompt — cannot
            # happen on this path. History below, not this transport
            # response, proves persistence.
            body = {"items": [{"type": "text", "text": message}],
                    "node_id": config["node_id"], "capabilities": {}}
            if device_id is not None:
                body["device_id"] = device_id
            if thread is not None:
                body["session_id"] = thread
            if reply_to is not None:
                # The quoted turn rides the stream params the way the shipped
                # 12.1 client sends it: one id, never the quote's text.
                # Verified live (Nov 21, 2026): the landed row carried that id
                # back as reply_to_message_id, with the service's own
                # reply_to_target for the quoted text beside it.
                body["in_reply_to"] = reply_to
            # The dispatch rides the connection this request already holds: it
            # served only this send (the identity check, then the baseline
            # read), so the write is not exposed to unrelated traffic, and the
            # whole send pays one handshake instead of two.
            with self._gateway(config) as gateway:
                gateway._open("chat.stream", body=body)
            return {"ok": True, "sent": True}
    return AwaitedMuseClient(config_loader=lambda: config)


def status_facts(client):
    """Account facts from the aggregate `status` route, for older clients."""
    status = checked(client.status(), dict)
    if status.get("authenticated") is not True:
        raise BridgeFailure("auth_required")
    if not isinstance(status.get("vm_id"), str) or not status["vm_id"]:
        raise BridgeFailure("protocol_error")
    identity = checked(status.get("identity", {}), dict)
    return {"identity_name": required_text(identity.get("name")),
            "vm_id": status["vm_id"]}


def session_facts(client, config):
    """Prove the saved session still belongs to one account, cheaply.

    `status` runs `sessions.list`, `chat.unread_count`, `identity` and
    `vm.health`; measured, `sessions.list` alone can take ten seconds. A send
    preflight needs only the identity and the VM its connection resolved, so it
    asks for exactly that on the connection the request already holds.
    """
    gateway = getattr(client, "_gateway", None)
    if gateway is None:
        return status_facts(client)
    with gateway(config) as connection:
        identity = connection.call_json("identity")
        vm_id = getattr(connection, "vm_id", None)
    if not isinstance(identity, dict):
        raise BridgeFailure("protocol_error")
    if not isinstance(vm_id, str) or not vm_id:
        raise BridgeFailure("protocol_error")
    return {"identity_name": required_text(identity.get("name")), "vm_id": vm_id}


_BROWSER_PROBED = False


def _probe_browser_shapes(config_dir, records):
    """One-shot reconnaissance for the agent-browser surface (Nov 14, 2026).

    Every browser route is addressed by a task id
    (/api/browser-task/{task_id}/...), and no recorded source --
    route consumer, document, or existing projection -- publishes
    one, so a browser page has nothing honest to address yet. The
    live event stream is the remaining candidate: this records
    its vocabulary (event names and payload key names only, never
    values) once per process, plus the key names of any event
    that mentions a browser, so where a task id travels -- if the
    stream carries one at all -- is settled by evidence.
    """
    global _BROWSER_PROBED
    if _BROWSER_PROBED or not config_dir:
        return
    _BROWSER_PROBED = True
    try:
        events = set()
        browser_keys = set()
        for record in records:
            if not isinstance(record, dict):
                continue
            event = record.get("event")
            if not isinstance(event, str):
                continue
            events.add(event)
            payload = record.get("payload")
            keys = set(payload) if isinstance(payload, dict) else set()
            if "browser" in event.lower() or any(
                    "browser" in str(key).lower() for key in keys):
                browser_keys.update(str(key) for key in keys)
        timing_log(config_dir,
                   "browser-probe events={} browser_keys={}".format(
                       ",".join(sorted(events))[:1200],
                       ",".join(sorted(browser_keys))[:600]))
    except Exception:  # noqa: BLE001 - a probe never fails its read
        pass


def _project_live_events(records, limit=200):
    """Project raw subscribe/stream records to the allowlisted event shape.

    Shared by the activity read and the stream replay: only whitelisted
    fields leave this function, because a live payload can carry more than
    a status line or a fragment.
    """
    rows = []
    for record in records or []:
        if not isinstance(record, dict):
            continue
        event = record.get("event")
        if not isinstance(event, str) or not 1 <= len(event) <= 64:
            continue
        payload = record.get("payload")
        if not isinstance(payload, dict):
            payload = {}
        text = payload.get("display_text") or payload.get("text") or payload.get("content")
        seq = record.get("seq")
        rows.append({
            "event": event,
            "seq": seq if isinstance(seq, int) and not isinstance(seq, bool) else None,
            "text": text[:200] if isinstance(text, str) else None,
            "status": optional_text(payload.get("status") or payload.get("activity_text")),
            "session_id": optional_text(payload.get("session_id")),
        })
        if len(rows) >= limit:
            break
    return rows


def _project_link_preview(payload):
    """Project a link-preview answer: the card fields the service
    returned, each capped like every other display string. Unknown
    fields are not dropped silently -- the key list names them, so a
    richer answer stays describable."""
    card = {}
    for key in ("title", "description", "image_url", "url", "site_name"):
        value = payload.get(key)
        card[key] = value[:500] if isinstance(value, str) and value else None
    card["keys"] = sorted(key for key in payload if isinstance(key, str))[:32]
    return card


def _project_dictation(raw):
    """Project a dictation answer: the transcript when the service
    heard words, else the key list so the shape stays describable.
    Non-dict answers (noise mode may answer nothing) project as heard
    nothing; content stays on the service side of this frame."""
    if not isinstance(raw, dict):
        return {"transcript": None, "keys": []}
    transcript = None
    for key in ("transcript", "text"):
        value = raw.get(key)
        if isinstance(value, str) and value.strip():
            transcript = value.strip()[:2000]
            break
    keys = sorted(key for key in raw if isinstance(key, str))[:32]
    return {"transcript": transcript, "keys": keys}


def _project_model(payload):
    """Project the model.get/model.set answer to the composer's shape.

    The service lists `available_models` as **objects**, not ids: a live
    answer on Dec 2, 2026 was `[{"id": "auto/auto", "provider": "auto",
    "model": "auto", "context_window_tokens": 350000, "display_name":
    "Auto", "preview_model": false}]`. The projection used to keep only bare
    strings, so every entry was dropped and both composers were handed an
    empty listing -- one held selection, no alternative ever offered. Each
    entry now leaves as the id a pick names and the name to print; a bare
    string is still accepted for a caller that sends one. Only those two
    fields leave this function, and the newest generation still wins.
    """
    generation = payload.get("generation")
    if isinstance(generation, bool) or not isinstance(generation, int):
        generation = None
    models = payload.get("available_models")
    available = []
    for entry in models if isinstance(models, list) else []:
        if isinstance(entry, str):
            if entry and "\x00" not in entry:
                available.append({"id": entry, "display_name": None})
            continue
        if not isinstance(entry, dict):
            continue
        model_id = entry.get("id")
        if not isinstance(model_id, str) or not model_id or "\x00" in model_id:
            continue
        available.append({"id": model_id,
                          "display_name": optional_text(entry.get("display_name"))})
    return {
        "generation": generation,
        "selected_model": optional_text(payload.get("selected_model")),
        "default_model": optional_text(payload.get("default_model")),
        "available_models": available,
        "display_name": optional_text(payload.get("display_name")),
    }


def activity_rows(client, config, timeout_ms, config_dir=None):
    """Bounded live-status read: what the agent is doing, not what it said.

    The pinned CLI records that threaded replies never arrive as live events
    and that live chat events use `delta.*` shapes, so a status surface listens
    here while the transcript keeps polling history. Only whitelisted fields
    leave this function: a live payload can carry more than a status line, and
    an allowlist is the difference between showing progress and echoing chat.
    """
    gateway = getattr(client, "_gateway", None)
    if gateway is None:
        raise BridgeFailure("bridge_unavailable")
    seconds = timeout_ms / 1000.0
    with gateway(config) as connection:
        records = connection.subscribe_json(
            "chat.subscribe", body={"capabilities": {}},
            max_records=200, idle_timeout=min(6.0, seconds), overall_timeout=seconds)
    _probe_browser_shapes(config_dir, records)
    return {"events": _project_live_events(records)}


def _attach_probe_binary(client, config, thread, config_dir, baseline_ids):
    """The attach probe's binary leg (Nov 14, 2026): one 1x1 PNG
    per candidate fs.write encoding, each sent as a file item in
    the scratch thread, each verdict read back from the landed
    row's own attachment projection -- byte count and dimensions
    are the proof, so a candidate that stores its base64 as text
    convicts itself. One verdict per candidate; the winner is
    the encoding real image sends may use."""
    import base64
    import time
    data = base64.b64decode(PROBE_PNG_B64)
    node_id = config.get("node_id")
    by_candidate = {}
    pending = {}
    for index, template in enumerate(_binary_write_bodies("unused", data)):
        remote = "attach-probe-bin-{}.png".format(index)
        body = dict(template, path=remote)
        if isinstance(node_id, str) and node_id:
            body["node_id"] = node_id
        try:
            with client._gateway(config) as gateway:
                gateway.call_json("fs.write", body=body, timeout=15)
        except Exception:  # noqa: BLE001 - a refusal is a verdict
            by_candidate[index] = {"candidate": index,
                                   "verdict": "write_refused",
                                   "bytes_len": None}
            continue
        text = "Attach probe binary candidate {}".format(index)
        stream = {"items": [{"type": "text", "text": text},
                            {"type": "file", "path": remote}],
                  "capabilities": {}, "session_id": thread}
        if isinstance(node_id, str) and node_id:
            stream["node_id"] = node_id
        try:
            with client._gateway(config) as gateway:
                gateway._open("chat.stream", body=stream)
        except Exception:  # noqa: BLE001 - a refusal is a verdict
            by_candidate[index] = {"candidate": index,
                                   "verdict": "send_refused",
                                   "bytes_len": None}
            continue
        by_candidate[index] = {"candidate": index, "verdict": "unverified",
                               "bytes_len": None}
        pending[text] = (index, remote)
    if pending:
        deadline = time.monotonic() + 10.0
        while time.monotonic() < deadline and pending:
            rows = history_rows(client.history(thread=thread, limit=25),
                                config_dir=config_dir)
            for row in rows:
                key = row["text"].strip()
                if (key not in pending or row["role"] != "user"
                        or row["message_id"] in baseline_ids):
                    continue
                index, remote = pending.pop(key)
                found = None
                for attachment in row.get("attachments") or []:
                    if attachment.get("filename") in (
                            remote, remote.rpartition("/")[2]):
                        found = attachment
                entry = by_candidate[index]
                if found is None:
                    entry["verdict"] = "no_attachment"
                elif (found.get("bytes_len") == len(data)
                        and found.get("width") == 1
                        and found.get("height") == 1):
                    entry["verdict"] = "stored_exact"
                    entry["bytes_len"] = found.get("bytes_len")
                else:
                    entry["verdict"] = "stored_other"
                    entry["bytes_len"] = found.get("bytes_len")
            if pending:
                time.sleep(0.4)
    verdicts = [by_candidate[index] for index in sorted(by_candidate)]
    winner = next((v["candidate"] for v in verdicts
                   if v["verdict"] == "stored_exact"), None)
    timing_log(config_dir, "attach-probe binary winner={} verdicts={}".format(
        winner, ",".join("{}:{}".format(v["candidate"], v["verdict"])
                         for v in verdicts)))
    return verdicts


def stream_probe_rows(client, config, thread, config_dir=None):
    """One bounded listen on the per-thread event stream (probe,
    Nov 14, 2026).

    Side-chat replies reach this app only as history rows whose
    text the service updates in coarse jumps -- a row once sat at
    12 characters for ~50 s -- because the account-wide live read
    never carries threaded replies. `chat.stream_events` is a
    recorded subscription nobody here has opened; this learns
    whether it carries a thread's reply deltas, and what its
    events are called. Candidate bodies are tried in order (the
    send path names a thread `session_id`; the subscription may
    want `thread_id`, or the pair with empty capabilities, or the
    bare capabilities the account subscribe uses); the first one
    the service accepts is the recorded shape. Only event names
    and key names are logged -- never text, never ids beyond the
    thread the caller named. A refusal at every candidate is a
    result, not an error.
    """
    import time
    gateway_factory = getattr(client, "_gateway", None)
    if gateway_factory is None:
        raise BridgeFailure("bridge_unavailable")
    candidates = [
        {"session_id": thread},
        {"thread_id": thread},
        {"session_id": thread, "capabilities": {}},
        {"capabilities": {}},
    ]
    for index, body in enumerate(candidates):
        began = time.monotonic()
        try:
            with gateway_factory(config) as connection:
                records = connection.subscribe_json(
                    "chat.stream_events", body=body,
                    max_records=100, idle_timeout=3.5, overall_timeout=10.0)
        except Exception as error:  # noqa: BLE001 - a refusal is a result
            timing_log(config_dir, "stream-probe body={} refused {}".format(
                index, type(error).__name__))
            continue
        kinds = {}
        seen_kinds = set()
        for record in records:
            if not isinstance(record, dict):
                continue
            kind = record.get("event") or record.get("type") or record.get("kind")
            kind = kind if isinstance(kind, str) and 1 <= len(kind) <= 64 else "<none>"
            kinds[kind] = kinds.get(kind, 0) + 1
            if kind not in seen_kinds:
                seen_kinds.add(kind)
                payload = record.get("payload")
                payload_keys = (sorted(payload)[:24] if isinstance(payload, dict)
                                else [])
                timing_log(config_dir,
                           "stream-probe kind={} keys={} payload_keys={}".format(
                               kind,
                               ",".join(sorted(record)[:24]),
                               ",".join(str(k) for k in payload_keys)))
        delta_kinds = sum(count for name, count in kinds.items()
                          if "delta" in name)
        timing_log(config_dir,
                   "stream-probe body={} accepted events={} kinds={} "
                   "delta_events={} ms={}".format(
                       index, sum(kinds.values()),
                       ",".join("{}:{}".format(name, kinds[name])
                                for name in sorted(kinds))[:600],
                       delta_kinds,
                       int((time.monotonic() - began) * 1000)))
        return {"thread": thread, "accepted": True,
                "events": sum(kinds.values())}
    return {"thread": thread, "accepted": False, "events": 0}


_ATTACH_FETCH_PROBED = False

_IMAGE_MAGICS = ((b"\x89PNG\r\n\x1a\n", "png"), (b"\xff\xd8\xff", "jpeg"),
                 (b"GIF8", "gif"), (b"RIFF", "webp"))


def _image_magic(data):
    for prefix, name in _IMAGE_MAGICS:
        if data.startswith(prefix):
            if name == "webp" and data[8:12] != b"WEBP":
                continue
            return name
    return "none"


def _probe_attachment_fetch(config_dir, client, config, raw_rows):
    """One-shot reconnaissance for inline image previews (Nov 14,
    2026).

    A message's image attachments reach the app as name, size and
    dimensions only; the payload's service-side path stays behind
    the bridge by design, so no client can show the picture. The
    gateway records an `fs.read` route -- the likely fetch the web
    uses. The first history read in this process that carries an
    image attachment tries it, once: candidate bodies in order,
    and the log records only the reference's key name, the
    answer's form (JSON key names, or byte count) and whether the
    bytes carry the image format's magic -- never the path, never
    the bytes. A refusal is a result. A failure here must never
    fail the history read that carries it, so everything is
    swallowed.
    """
    global _ATTACH_FETCH_PROBED
    if _ATTACH_FETCH_PROBED or not config_dir:
        return
    try:
        target = None
        for row in raw_rows or []:
            raw = row.get("raw") if isinstance(row, dict) else None
            payload = raw.get("payload") if isinstance(raw, dict) else None
            metadata = (payload.get("metadata")
                        if isinstance(payload, dict) else None)
            attachments = (metadata.get("attachments")
                           if isinstance(metadata, dict) else None)
            if not isinstance(attachments, list):
                continue
            for item in attachments:
                if not isinstance(item, dict):
                    continue
                mime = item.get("mime_type")
                if not (isinstance(mime, str) and mime.startswith("image/")):
                    continue
                for key in ("path", "file_path", "uri", "url", "handle"):
                    value = item.get(key)
                    if isinstance(value, str) and value:
                        target = (key, value, mime)
                        break
                if target:
                    break
            if target:
                break
        if target is None:
            return  # stay armed for a read that carries an image
        _ATTACH_FETCH_PROBED = True
        key, path, mime = target
        node_id = config.get("node_id") if isinstance(config, dict) else None
        candidates = [{"path": path}]
        if isinstance(node_id, str) and node_id:
            candidates.append({"path": path, "node_id": node_id})
        for index, body in enumerate(candidates):
            try:
                with client._gateway(config) as gateway:
                    raw = gateway.request("fs.read", body=body, timeout=20)
            except Exception as error:  # noqa: BLE001 - a refusal is a result
                timing_log(config_dir,
                           "attach-fetch body={} refused {}".format(
                               index, type(error).__name__))
                continue
            _form, detail = _describe_fetch_answer(raw)
            timing_log(config_dir,
                       "attach-fetch body={} refkey={} mime={} {}".format(
                           index, key, mime, detail))
            return
    except Exception:  # noqa: BLE001 - a probe never fails its read
        pass


def _describe_fetch_answer(raw):
    """(form, content-free description) for one fs.read answer."""
    import base64
    import json as _json
    if isinstance(raw, (bytes, bytearray)):
        try:
            parsed = _json.loads(bytes(raw).decode("utf-8"))
        except (ValueError, UnicodeDecodeError):
            parsed = None
        if isinstance(parsed, dict):
            longest = ""
            for value in parsed.values():
                if isinstance(value, str) and len(value) > len(longest):
                    longest = value
            magic = "none"
            if longest:
                try:
                    decoded = base64.b64decode(
                        longest + "=" * (-len(longest) % 4), validate=False)
                    magic = _image_magic(decoded)
                except Exception:  # noqa: BLE001 - shape only
                    magic = "none"
            return "json", "form=json keys={} b64_bytes={} magic={}".format(
                ",".join(sorted(parsed)[:24]),
                (len(longest) * 3) // 4 if longest else 0, magic)
        return "bytes", "form=bytes bytes={} magic={}".format(
            len(raw), _image_magic(bytes(raw)))
    return "other", "form=other"


# Live statuses that close a turn. The shipped 12.1 client holds one
# chat.subscribe for the session and treats these as the end of the agent's
# turn; a watch that only fingerprints history sleeps through them.
TERMINAL_LIVE_STATUSES = frozenset({
    "completed", "complete", "done", "interrupted", "cancelled", "failed",
})


def live_terminal_status(records):
    """The first terminal live status in subscribe records, if any.

    A bare status string is presence, not a finished turn: only the statuses
    the service uses to close a turn count. Anything else (notably a working
    pulse) keeps the caller polling.
    """
    for record in records or []:
        if not isinstance(record, dict):
            continue
        payload = record.get("payload")
        if not isinstance(payload, dict):
            continue
        status = payload.get("status") or payload.get("activity_text")
        if isinstance(status, str) and status.strip().lower() in TERMINAL_LIVE_STATUSES:
            return status.strip()
    return None


def transcript_awaits_reply(rows):
    """Whether the transcript still shows an unfinished assistant turn.

    Guards the live-status shortcut against stale backlog: a subscribe opened
    mid-watch replays recent events, and a terminal status from an already
    settled turn must not end the watch.
    """
    if not rows:
        return False
    last = rows[-1]
    if not isinstance(last, dict) or last.get("role") != "assistant":
        return False
    status = last.get("status")
    return not (isinstance(status, str)
                and status.strip().lower() in TERMINAL_LIVE_STATUSES)


def cookie_header(config):
    """The jar as a Cookie header, for a service that wants text not a path.

    `secure_config` sealed an HttpOnly-compatible copy at this descriptor, so the
    jar is read from memory here and nothing is written back to disk.
    """
    path = config.get("cookies_file")
    if not isinstance(path, str) or not path:
        raise BridgeFailure("invalid_request")
    try:
        with open(path, encoding="utf-8", errors="replace") as file:
            text = file.read(MAX_REQUEST)
    except OSError:
        raise BridgeFailure("auth_required") from None
    pairs = []
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        fields = line.split("\t")
        if len(fields) == 7 and fields[5] and fields[6]:
            pairs.append("{}={}".format(fields[5], fields[6]))
    if not pairs:
        raise BridgeFailure("auth_required")
    return "; ".join(pairs)


# A skipped notification must never be accepted as a reply. The parent loop
# matches on `stream_id`, and a fresh gateway's requests start at 0, so an
# unmarked empty frame was indistinguishable from a reply carrying no body and
# surfaced as `{}` — which `approval_rows` could only report as a failure, and
# that a caller could misread as "nothing is pending".
SKIPPED_FRAME_STREAM = (1 << 63) - 1


def skipped_frame(pinned):
    """An empty frame whose stream id no request can own."""
    frame = pinned.ServiceFrame()
    frame.stream_id = SKIPPED_FRAME_STREAM
    return frame


def sentinel_gateway_class(pinned):
    """A gateway to the sentinel service, which is the only one with approvals.

    `muse_mcp.client`, which this bridge otherwise imports, always addresses the
    daemon service, so `egress.approvals` dies there with a frame mismatch.
    `muse.py` routes by the route's declared service, but its reader parses every
    frame as a `ServiceResponse`. Two different things on that wire are not one:
    a notification, which is not a reply at all, and a chunk of a reply too
    large for a single Noise frame. Only the reader is replaced here: it
    reassembles chunks before parsing, and skips whatever still is not a reply,
    because the parent request loop already ignores frames whose `stream_id` was
    not the one it sent.
    """

    class SentinelGateway(pinned.Gateway):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            # A live `egress.permissions` body is ~496 KB, so the sentinel service
            # splits one reply across Noise transport chunks sharing a
            # `chunk_id`. Parsing a mid-frame chunk as a whole `ServiceResponse`
            # raises `Wire format was corrupt`; the old guard skipped it, the
            # assembled body lost the bytes in between, and the damage surfaced
            # far away as `non-JSON response` out of `call_json`.
            self._chunk_parts = {}  # chunk_id -> {chunk_index: payload}

        def _complete_payload(self, transport):
            """The frame's payload, once every chunk of it has arrived."""
            payload = bytes(transport.payload)
            total = getattr(transport, "total_chunks", 1)
            total = total if isinstance(total, int) and total > 1 else 1
            if total == 1:
                return payload
            chunk_id = getattr(transport, "chunk_id", 0)
            index = getattr(transport, "chunk_index", 0)
            index = index if isinstance(index, int) and index >= 0 else 0
            parts = self._chunk_parts.setdefault(chunk_id, {})
            parts[index] = payload
            if len(parts) < total:
                return None
            del self._chunk_parts[chunk_id]
            # Arrival order is not guaranteed; `chunk_index` is.
            return b"".join(parts[i] for i in sorted(parts))

        def _read_frame(self):
            # A chunk that only completes a frame is not a frame, so keep reading
            # instead of handing the parent loop something it would discard.
            while True:
                with self._recv_lock:
                    data, _flags = self.ws.recv()
                    point = bytes(self.noise.decrypt(bytes(data)))
                transport = pinned.NoiseTransportFrame()
                transport.ParseFromString(point)
                payload = self._complete_payload(transport)
                if payload is None:
                    continue
                # A notification is neither a `ServiceResponse` nor a
                # `ServiceFrame`. It can fail at the outer parse or at the inner
                # one, so both are guarded; neither failure is a reply to our
                # request, and the parent loop ignores stream ids it did not
                # send, so an empty frame is skipped instead of being fatal.
                try:
                    response = pinned.ServiceResponse()
                    response.ParseFromString(payload)
                    frame = pinned.ServiceFrame()
                    frame.ParseFromString(response.payload)
                except Exception:  # noqa: BLE001 - a notification is not a reply
                    return skipped_frame(pinned)
                return frame

    return SentinelGateway


def sentinel_gateway(config):
    """Open one sentinel connection for a single read."""
    import sys

    for path in fallback_paths():
        if path not in sys.path:
            sys.path.append(path)
    try:
        import muse as pinned
    except (ImportError, OSError) as exc:
        raise BridgeFailure("bridge_unavailable", detail=import_detail(exc, sys.path)) from None
    gateway = sentinel_gateway_class(pinned)
    return gateway(cookies=cookie_header(config), vm_id=config.get("vm_id"))


ARTIFACT_FIELDS = ("artifact_ref", "title", "kind", "format", "status", "placement",
                   "path", "target_kind", "slug", "saved_space", "updated_at_ms",
                   "pinned", "can_open", "can_share")


def artifact_rows(payload):
    """Project the Library listing into what a Linux client can act on.

    `artifacts.list` answers 50 edges per page with opaque cursors, so only the
    fields a list and a viewer need travel: the reference the service itself
    uses, the name a person sees, and the capability flags that say what the
    service would allow. A row without a reference or a name fails closed: an
    unnamed artifact can be neither shown nor opened, and silently dropping it
    would understate the Library.

    The page's last cursor travels as `next_cursor`: paging is impossible
    without handing it back verbatim, so the client holds it between presses
    as an opaque token -- never displayed, never logged, never interpreted.
    A space row's handle is its open target's slug (the recorded shape:
    `open_target {kind: space, slug}`), projected alongside the target kind
    so the page can offer the space actions the routes allow.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    total = payload.get("total_count")
    edges = payload.get("edges")
    if not isinstance(total, int) or isinstance(total, bool) or total < 0:
        raise BridgeFailure("protocol_error")
    if not isinstance(edges, list) or len(edges) > 200:
        raise BridgeFailure("protocol_error")
    rows = []
    for edge in edges:
        node = edge.get("node") if isinstance(edge, dict) else None
        if not isinstance(node, dict):
            raise BridgeFailure("protocol_error")
        reference = required_text(node.get("artifact_ref"))
        name = required_text(node.get("display_name"))
        if not reference or not name:
            raise BridgeFailure("protocol_error")
        target = node.get("open_target") if isinstance(node.get("open_target"), dict) else {}
        capabilities = node.get("capabilities") if isinstance(node.get("capabilities"), dict) else {}
        updated = node.get("updated_at_ms")
        rows.append({
            "artifact_ref": reference,
            "title": name,
            "kind": optional_text(node.get("type")),
            "format": optional_text(node.get("format")),
            "status": optional_text(node.get("status")),
            "placement": optional_text(node.get("placement")),
            "path": optional_text(target.get("path")),
            "target_kind": optional_text(target.get("kind")),
            "slug": optional_text(target.get("slug")),
            # A saved (bookmarked) space is the node whose own `source`
            # says so; the listing's live space nodes carry
            # `source: "space"`. Nothing here guesses from ownership or
            # placement, so a listing that never marks one shows no
            # saved-delete control rather than aiming a delete at a
            # space the reader owns.
            "saved_space": optional_text(node.get("source"))
            in ("saved_space", "saved"),
            "updated_at_ms": updated if isinstance(updated, int)
            and not isinstance(updated, bool) else None,
            "pinned": node.get("is_pinned") is True,
            "can_open": capabilities.get("can_open") is True,
            "can_share": capabilities.get("can_share") is True,
        })
    page = payload.get("page_info") if isinstance(payload.get("page_info"), dict) else {}
    last_cursor = None
    if edges and isinstance(edges[-1], dict):
        cursor = edges[-1].get("cursor")
        if isinstance(cursor, str) and cursor:
            last_cursor = cursor
    return {"total_count": total, "has_more": page.get("has_next_page") is True,
            "next_cursor": last_cursor, "artifacts": rows}


_SPACES_PROBED = False


def _probe_spaces_shapes(config_dir, gateway):
    """One-shot reconnaissance for the spaces surface (Nov 13, 2026).

    `spaces.list` answered a live probe on Nov 6, but its row shape
    was never written down, and the delete routes cannot be routed
    honestly without knowing which fields carry ownership and
    sharing state. Record the key structure only -- the top level
    and the first row's key names, never values -- once per
    process. A failure here must never fail the Library read that
    carries it, so everything is swallowed.
    """
    global _SPACES_PROBED
    if _SPACES_PROBED or not config_dir:
        return
    _SPACES_PROBED = True
    try:
        payload = gateway.call_json("spaces.list", timeout=8)
        parts = []
        rows = None
        if isinstance(payload, dict):
            parts.append("top:" + ",".join(sorted(payload.keys())))
            for key in ("spaces", "items", "results", "data"):
                if isinstance(payload.get(key), list):
                    rows = payload[key]
                    break
        elif isinstance(payload, list):
            rows = payload
        if isinstance(rows, list):
            parts.append("rows={}".format(len(rows)))
            if rows and isinstance(rows[0], dict):
                parts.append("row:" + ",".join(sorted(rows[0].keys())))
        timing_log(config_dir, "spaces-probe " + " | ".join(parts)[:600])
    except Exception:
        pass


def _artifacts_next_page(gateway, cursor, seen_refs):
    """Fetch the page after `cursor`, proving it continues the list.

    The route's paging parameter is recorded nowhere -- the payload
    carries cursors, but no consumer in the pinned source ever
    sends one back. So this is a probe with a proof, not a guess
    shipped as fact: try the two conventional names as read-only
    calls, and accept a response only when its rows demonstrably
    continue the accumulated list (at least one reference the
    reader has not seen). A parameter the service ignores answers
    with the first page again, which fails the proof; a parameter
    it rejects fails the call. Returns (page, total) with the page
    None when neither candidate continued the list; the total is
    the last candidate's own, for the caller's summary.
    """
    seen = set(seen_refs)
    total_hint = None
    for param in ("after", "cursor"):
        try:
            payload = gateway.call_json(
                "artifacts.list", query={param: cursor}, timeout=20)
            page = artifact_rows(payload)
        except Exception:
            continue
        total_hint = page["total_count"]
        refs = {row["artifact_ref"] for row in page["artifacts"]}
        if refs - seen:
            page["paging"] = "continued"
            return page, total_hint
    return None, total_hint


LISTING_ID_KEYS = ("id", "goal_id", "unit_id", "idea_card_id", "ideaCardId", "card_id", "idea_id")
LISTING_TITLE_KEYS = ("title", "name", "headline")
LISTING_BODY_KEYS = ("body", "description", "summary", "text", "content", "detail", "snippet", "subtitle")
LISTING_KIND_KEYS = ("kind", "type", "status", "state")
LISTING_STAMP_KEYS = ("updated_at", "created_at", "published_at", "date",
                      "updated_at_ms", "created_at_ms")
LISTING_MAX_ROWS = 200
LISTING_MAX_CONTAINER = 500


def project_listing_rows(entries, total_hint=None, extras=None):
    """Project flattened (row, kind fallback, stamp fallback) entries.

    `extras`, when given, is called with each recognized row's source
    dict and returns surface-specific display fields to merge in (the
    feed's kicker and category); it owns its own cleaning and caps.

    Every text value passes the credential redaction applied to task
    content and is length-capped here, so nothing unbounded or
    secret-shaped can ride into the window. A row with neither a title
    nor a body cannot be shown honestly, so it is skipped AND counted:
    the caller reports the skip count, which keeps an unrecognized
    service shape visible instead of masquerading as an empty list.
    """
    rows = []
    skipped = 0
    for entry, kind_fallback, stamp_fallback in entries:
        node = entry.get("node") if isinstance(entry, dict) else None
        row = node if isinstance(node, dict) else entry
        if not isinstance(row, dict):
            skipped += 1
            continue
        title = None
        for key in LISTING_TITLE_KEYS:
            title = content_text(row.get(key))
            if title:
                break
        body = None
        for key in LISTING_BODY_KEYS:
            body = content_text(row.get(key))
            if body:
                break
        if not title and not body:
            skipped += 1
            continue
        if not title:
            title = body[:80]
        identifier = None
        for key in LISTING_ID_KEYS:
            identifier = optional_text(row.get(key))
            if identifier:
                break
        kind = None
        for key in LISTING_KIND_KEYS:
            kind = optional_text(row.get(key))
            if kind:
                break
        stamp = None
        for key in LISTING_STAMP_KEYS:
            stamp = optional_text(row.get(key))
            if stamp:
                break
        projected = {
            "id": identifier,
            "title": title[:300],
            "body": body[:4000] if body else None,
            "kind": kind or kind_fallback,
            "stamp": stamp or stamp_fallback,
        }
        if extras is not None:
            projected.update(extras(row))
        rows.append(projected)
        if len(rows) >= LISTING_MAX_ROWS:
            break
    return {
        "total": total_hint if total_hint is not None else len(entries),
        "recognized": len(rows),
        "skipped": skipped,
        "items": rows,
    }


def listing_container(payload, container_keys):
    """Resolve a listing payload to (flat entries, reported total).

    Accepts a bare list or the first list found under the surface's
    known container keys. Anything else — or an absurd size — fails
    closed rather than reading as an empty surface.
    """
    if isinstance(payload, dict):
        reported = payload.get("total_count", payload.get("total"))
        total = reported if isinstance(reported, int) and not isinstance(
            reported, bool) and reported >= 0 else None
        for key in container_keys:
            if isinstance(payload.get(key), list):
                container = payload[key]
                break
        else:
            raise BridgeFailure("protocol_error")
    else:
        total = None
        container = payload
    if not isinstance(container, list) or len(container) > LISTING_MAX_CONTAINER:
        raise BridgeFailure("protocol_error")
    return [(entry, None, None) for entry in container], total


def listing_rows(payload, container_keys, extras=None):
    """Project a flat read-only listing (goals) into display rows."""
    entries, total = listing_container(payload, container_keys)
    return project_listing_rows(entries, total, extras=extras)


#: The most export HTML a preview answer may carry raw. The
#: host's frame is one JSON line of at most a megabyte, and the
#: encoded length is measured exactly before the answer is sent
#: (see _space_export_answer); this raw cap keeps even a
#: quote-dense export comfortably inside it.
EXPORT_PREVIEW_CAP = 512 * 1024
EXPORT_LINE_CAP = 950_000


def _space_export_answer(slug, raw):
    """Shape one raw export body into the preview answer.

    The export route answers binary, so what it carried is
    reported honestly: its byte size always; its text only when
    it decoded as UTF-8 and the whole encoded answer fits the
    host's frame. An oversized or non-text export still proves
    the route answers -- it just does not travel, and the page
    says so with the size instead of failing.
    """
    size = len(raw)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        return {"slug": slug, "format": "binary", "size": size,
                "truncated": False, "html": None}
    fmt = "html" if text.lstrip()[:64].lower().startswith("<") else "text"
    answer = {"slug": slug, "format": fmt, "size": size,
              "truncated": False, "html": text}
    if size > EXPORT_PREVIEW_CAP or len(
            json.dumps(answer, ensure_ascii=True).encode("utf-8")) > EXPORT_LINE_CAP:
        answer["truncated"] = True
        answer["html"] = None
    return answer


_SEARCH_PROBED = False


def _probe_search_shapes(config_dir, payload, param):
    """One-shot reconnaissance for the search surface (Nov 13, 2026).

    `chat.search` is a recorded GET whose parameter name and
    answer shape no consumer in the pinned source records; the
    dispatch probes the parameter (see below), and this records
    the answer's key structure -- the top level and the first
    row's key names, never values -- plus which parameter the
    service answered, once per process. A failure here must never
    fail the search that carries it, so everything is swallowed.
    """
    global _SEARCH_PROBED
    if _SEARCH_PROBED or not config_dir:
        return
    _SEARCH_PROBED = True
    try:
        parts = ["param:" + str(param)]
        rows = None
        if isinstance(payload, dict):
            parts.append("top:" + ",".join(sorted(payload.keys())))
            for key in ("results", "items", "matches", "hits",
                        "conversations", "threads", "data"):
                if isinstance(payload.get(key), list):
                    rows = payload[key]
                    break
        elif isinstance(payload, list):
            rows = payload
        if isinstance(rows, list):
            parts.append("rows={}".format(len(rows)))
            if rows and isinstance(rows[0], dict):
                first = rows[0]
                parts.append("row:" + ",".join(sorted(first.keys())))
                # The row's own dicts carry the conversation and the
                # matched event; their key names are the shape the
                # projection needs, and key names are not content.
                for key in sorted(first.keys()):
                    value = first.get(key)
                    if isinstance(value, dict):
                        parts.append("{}:".format(key)
                                     + ",".join(sorted(value.keys())[:24]))
                    elif isinstance(value, list) and value \
                            and isinstance(value[0], dict):
                        parts.append("{0}[]:".format(key)
                                     + ",".join(sorted(value[0].keys())[:24]))
        timing_log(config_dir, "search-probe " + " | ".join(parts)[:900])
    except Exception:
        pass


def _search_hit_rows(payload):
    """Project the recorded `chat.search` answer into openable rows.

    The live shape (Nov 23, 2026; key names from the probe, no values):
    `{"has_more": bool, "hits": [{chat_event, session, snippet}]}`, where
    `session` is the conversation (`session_id`, `title`, `pinned`,
    `archived`, `is_thread`) and `chat_event` the matched message
    (`session_id`, `display_text`, `role`, `occurred_at_ms`, ...). A hit
    therefore carries no top-level id, which is why the generic
    alias hunt below found none: every result was dropped as unopenable
    and the page could only count the matches. Here a hit becomes the
    conversation it belongs to -- the session's own id, so pressing the
    row opens that chat -- titled by the session and lined with the
    matched snippet, which is the one thing a search result is for.
    """
    hits = payload["hits"]
    if len(hits) > LISTING_MAX_CONTAINER:
        raise BridgeFailure("protocol_error")
    entries = []
    for hit in hits:
        if not isinstance(hit, dict):
            continue
        session = hit.get("session") if isinstance(hit.get("session"), dict) else {}
        event = hit.get("chat_event") if isinstance(hit.get("chat_event"), dict) else {}
        thread = optional_text(session.get("session_id")) or optional_text(
            event.get("session_id"))
        if not thread:
            # Nothing to open: the same refusal to list a conversation the
            # row cannot open that the generic projection makes.
            continue
        snippet = content_text(hit.get("snippet")) or content_text(
            event.get("display_text"))
        row = {"id": thread, "snippet": snippet}
        title = content_text(session.get("title"))
        if title:
            row["title"] = title
        entries.append((row, None, None))
    return project_listing_rows(
        entries,
        len(hits),
        extras=lambda row: {
            "kicker": (content_text(row.get("snippet")) or "")[:200] or None,
        },
    )


def search_rows(payload):
    """Project a chat.search answer into openable result rows.

    The recorded shape is flattened by `_search_hit_rows`; any other
    answer falls back to the tolerant listing container hunt, because a
    shape this build does not recognise must not read as an empty
    surface. What is NOT tolerated either way is a result with no
    conversation to open -- its id may ride under any of the usual alias
    keys, and a row carrying none is dropped here rather than listed as
    a conversation it cannot open.
    """
    if isinstance(payload, dict) and isinstance(payload.get("hits"), list):
        return _search_hit_rows(payload)
    entries, total = listing_container(
        payload, ("results", "items", "matches", "hits",
                  "conversations", "threads", "data"))
    normalized = []
    for row, kind_fallback, stamp_fallback in entries:
        if isinstance(row, dict) and not optional_text(row.get("id")):
            row = dict(row)
            for alias in ("session_id", "thread_id", "chat_id", "conversation_id"):
                if optional_text(row.get(alias)):
                    row["id"] = row[alias]
                    break
        normalized.append((row, kind_fallback, stamp_fallback))
    result = project_listing_rows(normalized, total)
    result["items"] = [item for item in result["items"] if item.get("id")]
    result["recognized"] = len(result["items"])
    return result


MEMORY_HIT_FIELDS = ("memory_uri", "text", "path", "line_start", "line_end",
                     "source_kind", "status")


def credential_catalog_rows(payload):
    """Project a credentials.catalog / credentials.list answer into safe rows.

    Never called live yet (M2, Nov 30, 2026): the routes are recorded in the
    14.1 registry (`credentials.catalog` GET `/v1/credentials/catalog`,
    `credentials.list` GET `/v1/credentials/list`, service `authd`) and the
    container keys are taken in the same order-list convention as
    `listing_rows` — the container the service actually answers with is
    whichever named key is present. A row travels as display fields only:
    ids, labels, domains, usernames and timestamps. Anything whose key looks
    like a secret — password, token, secret, key, cookie, value — is dropped
    before it can ride, and unknown display-ish fields are counted, not
    echoed, so a future shape change surfaces as a count instead of a leak.
    """
    rows = []
    skipped = 0
    secret_names = ("password", "token", "secret", "cookie",
                    "cookies", "value", "key", "credential",
                    "auth", "payload", "raw")
    if isinstance(payload, list):
        entries = payload
    elif isinstance(payload, dict):
        entries = next((payload[k] for k in
                        ("catalog", "credentials", "items", "entries",
                         "data", "results")
                        if isinstance(payload.get(k), list)), None)
    else:
        raise BridgeFailure("protocol_error")
    if entries is None:
        if isinstance(payload, dict) and "error" in payload:
            # The service's own statement about state, passed through — the
            # same bridge_failure vocabulary the spaces refusals use; the
            # reader sees "refused", never a guess.
            raise BridgeFailure("bridge_failure")
        raise BridgeFailure("protocol_error")
    if len(entries) > 200:
        raise BridgeFailure("protocol_error")
    display = ("id", "title", "name", "domain", "host", "url",
               "username", "created_at", "updated_at", "kind",
               "icon_key", "status")
    for entry in entries:
        if not isinstance(entry, dict):
            skipped += 1
            continue
        unknown = 0
        leaked = False
        row = {}
        for key, value in entry.items():
            if key in display:
                row[key] = optional_text(value)
            elif any(s in key.lower() for s in secret_names):
                # A secret-like key is never projected, however it is
                # spelled; the count below says a secret was withheld.
                leaked = True
                unknown += 1
            else:
                unknown += 1
        if not row:
            skipped += 1
            continue
        row["skipped_fields"] = unknown
        row["secret_fields_withheld"] = leaked
        rows.append(row)
    return {"rows": rows, "skipped": skipped,
            "projected_at": "14.1-recon"}


def connectors_rows(payload):
    """Project a connectors.list / connectors.get answer.

    The row fields are recorded from the 14.1 shipped consumer, which reads
    `e.connectors` (an array) and rows by `e.id`, `e.name`, `e.iconKey`.
    Only those display fields ride; any other key is counted, not echoed.
    A connector row is identity, never consent: nothing here connects,
    unlinks or grants.
    """
    if isinstance(payload, list):
        entries = payload
    elif isinstance(payload, dict):
        entries = payload.get("connectors")
    else:
        raise BridgeFailure("protocol_error")
    if entries is None:
        if isinstance(payload, dict) and "error" in payload:
            # The P7 blocker (500 internal_error) is the service's
            # statement; it surfaces as itself, never as a success.
            raise BridgeFailure("bridge_failure")
        raise BridgeFailure("protocol_error")
    if not isinstance(entries, list) or len(entries) > 200:
        raise BridgeFailure("protocol_error")
    rows = []
    for entry in entries:
        if not isinstance(entry, dict):
            continue
        connector_id = required_text(entry.get("id"))
        if not connector_id:
            continue
        row = {
            "id": connector_id,
            "name": optional_text(entry.get("name")),
            "icon_key": optional_text(entry.get("iconKey")),
        }
        for key in ("connected", "status", "installed"):
            if entry.get(key) is not None:
                row[key] = entry[key]
        unknown = len([k for k in entry if k not in
                       ("id", "name", "iconKey", "connected",
                        "status", "installed")])
        row["skipped_fields"] = unknown
        rows.append(row)
    return {"rows": rows, "skipped": len(entries) - len(rows),
            "projected_at": "14.1-recon"}


def memory_hits(payload):
    """Project a memory.search answer into citeable passages.

    The body shape is recorded from a live probe (Nov 14, 2026): POST
    `{"query": ...}` answers `{"ok": true, "hits": [...]}`, each hit carrying
    `memory_uri`, `text`, a `citation` (`path`, `line_start`, `line_end`,
    `source_kind`) and `metadata` (`status`, ...). Only what a reader can act
    on travels: the address the get route needs, the text itself, and where
    it came from. A hit with no address or no text is counted as `skipped`
    rather than listed as something that cannot be opened or read.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    hits = payload.get("hits")
    if hits is None:
        hits = []
    if not isinstance(hits, list) or len(hits) > 200:
        raise BridgeFailure("protocol_error")
    rows = []
    skipped = 0
    for hit in hits:
        if not isinstance(hit, dict):
            skipped += 1
            continue
        uri = required_text(hit.get("memory_uri"))
        passage = content_text(hit.get("text"))
        citation = hit.get("citation") if isinstance(hit.get("citation"), dict) else {}
        metadata = hit.get("metadata") if isinstance(hit.get("metadata"), dict) else {}
        if not uri or not passage:
            skipped += 1
            continue
        start = citation.get("line_start")
        end = citation.get("line_end")
        rows.append({
            "memory_uri": uri,
            "text": passage,
            "path": optional_text(citation.get("path")),
            "line_start": start if isinstance(start, int)
            and not isinstance(start, bool) else None,
            "line_end": end if isinstance(end, int)
            and not isinstance(end, bool) else None,
            "source_kind": optional_text(citation.get("source_kind")),
            "status": optional_text(metadata.get("status")),
        })
    return {"hits": rows, "recognized": len(rows), "skipped": skipped}


def memory_entry(payload):
    """Project a memory.get answer, keeping a not-found answer honest.

    The route answers `ok: false` with a `reason` for an address it no longer
    holds. That is a real answer about state, not a failed read, so it
    projects as `found: false` instead of raising; the reason stays upstream,
    because the window states the fact and never the service's wording.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    uri = optional_text(payload.get("memory_uri"))
    if payload.get("ok") is not True:
        if payload.get("ok") is not False:
            raise BridgeFailure("protocol_error")
        return {"found": False, "memory_uri": uri, "path": None,
                "line_start": None, "line_end": None, "text": None}
    start = payload.get("line_start")
    end = payload.get("line_end")
    return {"found": True, "memory_uri": uri,
            "path": optional_text(payload.get("path")),
            "line_start": start if isinstance(start, int)
            and not isinstance(start, bool) else None,
            "line_end": end if isinstance(end, int)
            and not isinstance(end, bool) else None,
            "text": content_text(payload.get("text"))}


def _iso_from_epoch(value):
    """ISO-8601 (UTC) for a numeric epoch stamp — seconds or
    milliseconds, told apart by magnitude — or the text itself when
    it already is a timestamp. Anything else projects as None."""
    if isinstance(value, str) and value.strip():
        return value.strip()
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        return None
    seconds = value / 1000.0 if value > 10**11 else float(value)
    if seconds <= 0:
        return None
    try:
        return datetime.fromtimestamp(seconds, tz=timezone.utc).isoformat()
    except (OverflowError, OSError, ValueError):
        return None


class _WidgetTextExtractor(HTMLParser):
    """Visible text lines from a feed widget's HTML.

    The web renders a widget attachment as live HTML; this client has
    no web engine, so the bridge extracts what the widget SAYS —
    block elements break lines, script/style content never surfaces,
    entities are decoded by the parser. A timeline or countdown
    widget degrades to its labels in order, which carries the
    information even without the styling.
    """

    BLOCK = {"address", "article", "aside", "blockquote", "br", "div",
             "dl", "dt", "dd", "fieldset", "figcaption", "figure",
             "footer", "form", "h1", "h2", "h3", "h4", "h5", "h6",
             "header", "hr", "li", "main", "nav", "ol", "p", "pre",
             "section", "table", "td", "th", "tr", "ul"}
    SKIP = {"script", "style", "noscript", "template"}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.lines = []
        self._current = []
        self._skip = 0
        self._anchor = None

    def _flush(self):
        text = " ".join("".join(self._current).split())
        self._current = []
        if text:
            self.lines.append(text)

    def handle_starttag(self, tag, attrs):
        if tag in self.SKIP:
            self._skip += 1
        elif tag == "a" and not self._skip:
            # A link stays a link: its text is buffered and re-emitted
            # as markdown, so the card's rich rendering makes it live.
            href = dict(attrs).get("href") or ""
            if href.startswith(("https://", "http://")) \
                    and not any(c in href for c in " \t\r\n)"):
                self._anchor = (href, [])
        elif tag in self.BLOCK:
            self._flush()

    def handle_endtag(self, tag):
        if tag in self.SKIP and self._skip:
            self._skip -= 1
        elif tag == "a" and self._anchor is not None:
            href, parts = self._anchor
            self._anchor = None
            text = " ".join("".join(parts).split())
            if text:
                self._current.append(f"[{text}]({href})")
        elif tag in self.BLOCK:
            self._flush()

    def handle_data(self, data):
        if self._skip:
            return
        if self._anchor is not None:
            self._anchor[1].append(data)
        else:
            self._current.append(data)

    def text_lines(self):
        self._flush()
        return self.lines


def _widget_text(html):
    """The readable lines of a widget attachment's HTML, joined for
    display — or None when the value is not markup at all (a bare
    reference this client cannot resolve renders as nothing rather
    than as a stray token on the card)."""
    if "<" not in html[:500]:
        return None
    parser = _WidgetTextExtractor()
    try:
        parser.feed(html[:200_000])
    except Exception:
        return None
    lines = []
    for line in parser.text_lines():
        cleaned = content_text(line)
        if cleaned and (not lines or lines[-1] != cleaned):
            lines.append(cleaned[:300])
        if len(lines) >= 40:
            break
    if not lines:
        return None
    return "\n".join(lines)[:1500]


def _feed_extras(unit):
    """The feed-only display fields, under the gateway's own names —
    the shape the feed probe confirmed on Nov 12, 2026: each unit
    carries kicker, category, an `emoji` avatar, a per-unit
    `created_at_ms`, and an optional `attachment` holding either a
    `hero_image_url` (the card's picture) or a `widget_html` (a rich
    card the web renders live; here its readable text is projected
    as `widget_text`). A unit without a field projects without it."""
    extras = {}
    body_md = content_text(unit.get("body_md"))
    if body_md:
        # The unit's description, in markdown: the web renders it
        # above the card's image with its links live, and the app's
        # rich label does the same from this text. It rides as the
        # row's body -- the generic listing keys do not know the
        # feed's `body_md` name, which is why cards showed titles
        # and pictures but no descriptions until now -- capped like
        # every projected body.
        extras["body"] = body_md[:4000]
    kicker = content_text(unit.get("kicker"))
    if kicker:
        extras["kicker"] = kicker[:160]
    # The unit's service action (the gateway's `action` object, with
    # kind/label/state keys): actionable units render the labeled
    # button instead of Discuss. A unit without one projects neither
    # key, and the row reads Love + Discuss.
    action = unit.get("action") if isinstance(unit.get("action"), dict) else {}
    action_label = content_text(action.get("label"))
    if action_label:
        extras["action_label"] = action_label[:80]
    action_kind = optional_text(action.get("kind"))
    if action_kind:
        extras["action_kind"] = action_kind[:40]
    # Why the service created this unit (the gateway's
    # `why_did_i_see_this`): shown from the row's ⋯ menu.
    why = content_text(unit.get("why_did_i_see_this"))
    if why:
        extras["why"] = why[:2000]
    category = content_text(unit.get("category"))
    if category:
        extras["category"] = category[:80]
    emoji = content_text(unit.get("emoji"))
    if emoji:
        extras["icon"] = emoji[:16]
    attachment = unit.get("attachment") if isinstance(
        unit.get("attachment"), dict) else {}
    hero = optional_text(attachment.get("hero_image_url"))
    if hero and hero.startswith(("https://", "http://")):
        extras["image_url"] = hero[:2000]
    # A hero_image attachment also names the social post it came from
    # and that source's icon. The reference client renders both from
    # these payload fields rather than fetching a route, so they ride
    # along with the card.
    source_name = content_text(attachment.get("social_source_name"))
    if source_name:
        extras["social_source_name"] = source_name[:80]
    source_icon = optional_text(attachment.get("social_source_icon_url"))
    if source_icon and source_icon.startswith(("https://", "http://")):
        extras["social_source_icon_url"] = source_icon[:2000]
    widget_html = attachment.get("widget_html")
    if isinstance(widget_html, str) and widget_html.strip():
        text = _widget_text(widget_html)
        if text:
            extras["widget_text"] = text
        if "<" in widget_html[:500]:
            # The raw markup rides along for the client's live frame:
            # it renders in a navigation-locked WebView (links hand
            # off to the browser, nothing navigates), with
            # widget_text as the fallback view. Capped so one unit
            # cannot flood the listing.
            extras["widget_html"] = widget_html[:300_000]
    stamp = _iso_from_epoch(unit.get("created_at_ms"))
    if stamp:
        # Overrides the day-date fallback: the card shows the unit's
        # own relative time, like the web feed.
        extras["stamp"] = stamp
    return extras


FEED_TAP_KINDS = frozenset({
    # The enum the service named when it refused an unknown kind.
    "tap_image", "tap_video", "tap_social_source", "tap_link", "tap_info",
})

_IDEAS_PROBED = False


def _shape_of(value, depth=0):
    """Content-free shape: types and lengths only, never values. A
    string reports its length, a list its length plus its first
    element's shape, anything else its type name. Lengths leak at
    most how much text a field holds, never the text itself."""
    if isinstance(value, bool):
        return "bool"
    if isinstance(value, (int, float)):
        return "num"
    if value is None:
        return "null"
    if isinstance(value, str):
        return "str[{}]".format(len(value))
    if isinstance(value, list):
        if not value or depth > 0:
            return "list[{}]".format(len(value))
        return "list[{}]{{{}}}".format(len(value), _shape_of(value[0], depth + 1))
    if isinstance(value, dict):
        return "dict"
    return type(value).__name__


def _probe_ideas_shapes(config_dir, payload):
    """One-shot reconnaissance for the idea-card icon (Patrick,
    Nov 13, 2026): the web draws an icon on every card; the recorded
    consumer reads only id/title/section off the list rows, so the
    field carrying the icon -- if the list payload carries one at
    all -- is unknown. Record the key structure only -- sections'
    and cards' key names, never values -- once per process, so the
    next look at his timing log names the field from evidence."""
    global _IDEAS_PROBED
    if _IDEAS_PROBED or not config_dir:
        return
    _IDEAS_PROBED = True
    try:
        signatures = []
        if isinstance(payload, dict):
            signatures.append("top:" + ",".join(sorted(payload.keys())))
            sections = payload.get("sections")
            cards_seen = 0
            shapes = None
            if isinstance(sections, list):
                for section in sections:
                    if not isinstance(section, dict):
                        continue
                    sig = "section:" + ",".join(sorted(section.keys()))
                    if sig not in signatures:
                        signatures.append(sig)
                    presentation = section.get("presentation")
                    if isinstance(presentation, dict):
                        sig = "section-presentation:" + ",".join(
                            sorted(presentation.keys()))
                        if sig not in signatures and len(signatures) < 7:
                            signatures.append(sig)
                    cards = section.get("cards")
                    if not isinstance(cards, list):
                        cards = section.get("ideas")
                    if isinstance(cards, list):
                        for card in cards:
                            if not isinstance(card, dict):
                                continue
                            cards_seen += 1
                            sig = "card:" + ",".join(sorted(card.keys()))
                            if sig not in signatures and len(signatures) < 7:
                                signatures.append(sig)
                            # The card's icon, if the payload
                            # carries one at all, can only live in
                            # the card's presentation object (the
                            # top-level keys are settled: no emoji,
                            # no icon_url -- op-timing-18, Nov 13,
                            # 2026). Record its key names too.
                            presentation = card.get("presentation")
                            if isinstance(presentation, dict):
                                sig = "card-presentation:" + ",".join(
                                    sorted(presentation.keys()))
                                if sig not in signatures and len(signatures) < 7:
                                    signatures.append(sig)
                            if shapes is None:
                                shapes = "card-shapes:" + ",".join(
                                    "{}={}".format(key, _shape_of(value))
                                    for key, value in sorted(card.items())
                                )
            signatures.append("cards={}".format(cards_seen))
            if shapes is not None:
                signatures.append(shapes)
        timing_log(config_dir, "ideas-probe " + " | ".join(signatures)[:1500])
    except Exception:
        pass


def _ideas_extras(row):
    """Display fields for an idea card beyond the shared shape --
    the icon the web draws at the card's left edge, under the same
    two names the feed payload carries them by (an `emoji` and an
    `icon_url`): the shared listing shape has slots for both.
    Unknown until the shape probe names the fields from a live
    payload; absent fields simply leave the slots empty."""
    extras = {}
    icon = row.get("emoji")
    if isinstance(icon, str) and icon.strip():
        extras["icon"] = icon.strip()[:16]
    image = row.get("icon_url")
    if isinstance(image, str) and image.startswith(("https://", "http://")):
        extras["image_url"] = image.strip()[:2000]
    return extras


def ideas_rows(payload):
    """Project the idea-cards listing: cards nest inside sections.

    The service answers `{sections: [{title, cards|ideas: [...]}]}` — the
    shape the community client itself reads — so the section title rides
    along as each card's kind when the card names none of its own. A flat
    cards/items payload is still accepted, in case the shape flattens.
    """
    if isinstance(payload, dict) and isinstance(payload.get("sections"), list):
        sections = payload["sections"]
        if len(sections) > LISTING_MAX_CONTAINER:
            raise BridgeFailure("protocol_error")
        entries = []
        for section in sections:
            if not isinstance(section, dict):
                continue
            cards = section.get("cards")
            if not isinstance(cards, list):
                cards = section.get("ideas")
            if not isinstance(cards, list):
                continue
            heading = optional_text(section.get("title"))
            entries.extend((card, heading, None) for card in cards)
        reported = payload.get("total_count", payload.get("total"))
        total = reported if isinstance(reported, int) and not isinstance(
            reported, bool) and reported >= 0 else None
        return project_listing_rows(entries, total, _ideas_extras)
    return listing_rows(payload, ("cards", "idea_cards", "items", "results", "data"))


def feed_rows(payload):
    """Project the feed listing: units nest inside days and editions.

    The service answers `{days: [{local_date, editions: [{kind, units:
    [...]}]}]}` — again the shape the community client itself reads — so
    the day's date and the edition's kind ride along as each unit's stamp
    and kind fallbacks. A flat units/items payload is still accepted.
    """
    if isinstance(payload, dict) and isinstance(payload.get("days"), list):
        days = payload["days"]
        if len(days) > LISTING_MAX_CONTAINER:
            raise BridgeFailure("protocol_error")
        entries = []
        for day in days:
            if not isinstance(day, dict):
                continue
            date = optional_text(day.get("local_date")) or optional_text(day.get("date"))
            editions = day.get("editions")
            if not isinstance(editions, list):
                continue
            for edition in editions:
                if not isinstance(edition, dict):
                    continue
                kind = optional_text(edition.get("kind")) or optional_text(
                    edition.get("edition"))
                units = edition.get("units")
                if not isinstance(units, list):
                    continue
                entries.extend((unit, kind, date) for unit in units)
        reported = payload.get("total_count", payload.get("total"))
        total = reported if isinstance(reported, int) and not isinstance(
            reported, bool) and reported >= 0 else None
        return project_listing_rows(entries, total, extras=_feed_extras)
    return listing_rows(payload, ("units", "items", "results", "data"),
                        extras=_feed_extras)


def _feed_prompt_info(gateway):
    """The feed's prompt card, read on the feed's own pass: what
    generates the feed (feed.prompt.get) and whether a new edition is
    being generated right now (feed.status). Both route shapes were
    confirmed by the feed probe on Nov 12, 2026. Fail-soft by design:
    a feed that cannot describe its prompt is still a feed, so any
    failure projects as no card rather than a failed read."""
    info = {}
    try:
        payload = gateway.call_json("feed.prompt.get", timeout=8)
        prompt = payload.get("prompt") if isinstance(payload, dict) else None
        if isinstance(prompt, dict):
            text = content_text(prompt.get("free_text")) or content_text(
                prompt.get("full_prompt"))
            info["feed_prompt"] = {
                "text": text[:2000] if text else None,
                "enabled": bool(prompt.get("enabled", False)),
                "prompt_id": (optional_text(prompt.get("prompt_id")) or "")[:128],
            }
    except Exception:
        pass
    try:
        payload = gateway.call_json("feed.status", timeout=8)
        if isinstance(payload, dict):
            info["feed_status"] = {
                "refresh_in_progress": bool(
                    payload.get("refresh_in_progress", False)),
                "next_edition_kind": optional_text(
                    payload.get("next_edition_kind")),
            }
    except Exception:
        pass
    return info


ACTIVITY_DAY_LIMIT = 60
ACTIVITY_ROW_LIMIT = 200
ACTIVITY_TEXT_LIMIT = 500


CONNECTOR_LIMIT = 300
CUSTOM_CONNECTOR_LIMIT = 100
CONNECTOR_HOST_LIMIT = 20
CONNECTOR_TEXT_LIMIT = 500
CONNECTOR_SECTION_LIMIT = 20
CONNECTOR_GROUP_LIMIT = 50
CONNECTOR_METHOD_LIMIT = 200
PERMISSION_MODES = frozenset({"allow", "ask", "deny"})


def _connector_result(payload):
    """The body a connector route answered, with or without the envelope."""
    if not isinstance(payload, dict):
        return {}
    result = payload.get("result")
    return result if isinstance(result, dict) else payload


def _connector_text(value, limit=CONNECTOR_TEXT_LIMIT):
    """One projected string, capped: no icon URL, token or unknown key travels."""
    text = content_text(value)
    if text is None:
        return ""
    return text[:limit]


def connector_row(row):
    """One connector in the Settings page's own vocabulary.

    The live probe (Dec 2, 2026) answered connectors.list with 177 rows of
    {id, name, description, icon, icon_url, supports_multiple_accounts,
    is_custom, management_kind, needs_reauth, state, consent}. Only the eight
    fields the page shows are kept; icon URLs and consent copy stay here. A
    row with no id or no name is skipped rather than invented.
    """
    if not isinstance(row, dict):
        return None
    connector_id = _connector_text(row.get("id"), 128)
    name = _connector_text(row.get("name"), 200)
    if not connector_id or not name:
        return None
    return {
        "id": connector_id,
        "name": name,
        "description": _connector_text(row.get("description")),
        "management_kind": _connector_text(row.get("management_kind"), 64),
        "state": _connector_text(row.get("state"), 64),
        "needs_reauth": row.get("needs_reauth") is True,
        "is_custom": row.get("is_custom") is True,
        "supports_multiple_accounts": row.get("supports_multiple_accounts") is True,
    }


def connector_catalog(payload):
    """Project connectors.list: bounded rows, service order, no invention."""
    rows = _connector_result(payload).get("connectors")
    out = []
    for row in rows if isinstance(rows, list) else []:
        projected = connector_row(row)
        if projected is None:
            continue
        out.append(projected)
        if len(out) >= CONNECTOR_LIMIT:
            break
    return out


def custom_connector_rows(payload):
    """Project custom_connectors.list: name, hosts, schema, mode and two flags.

    A custom connector's hosts are the only network fact the page shows; the
    list is capped at 100 rows and 20 hosts of 200 characters each.
    """
    rows = _connector_result(payload).get("connectors")
    out = []
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, dict):
            continue
        name = _connector_text(row.get("name"), 200)
        if not name:
            continue
        hosts = []
        raw_hosts = row.get("hosts")
        for host in raw_hosts if isinstance(raw_hosts, list) else []:
            text = _connector_text(host, 200)
            if not text:
                continue
            hosts.append(text)
            if len(hosts) >= CONNECTOR_HOST_LIMIT:
                break
        out.append({
            "name": name,
            "hosts": hosts,
            "schema": _connector_text(row.get("schema"), 64),
            "mode": _connector_text(row.get("mode"), 64),
            "connected": row.get("connected") is True,
            "disabled": row.get("disabled") is True,
        })
        if len(out) >= CUSTOM_CONNECTOR_LIMIT:
            break
    return out


def connector_action(payload):
    """Project connect_info's `action`: a type and, only for http(s), a url.

    The live probe answered {action: {type: "oauth", url: "https://..."}}; the
    URL is how 14.1 starts a sign-in, so it travels only when it is a plain
    http(s) address, bounded at 4000 characters.
    """
    action = _connector_result(payload).get("action")
    if not isinstance(action, dict):
        return None
    kind = _connector_text(action.get("type"), 64)
    if not kind:
        return None
    out = {"type": kind, "url": ""}
    url = action.get("url")
    if (isinstance(url, str) and len(url) <= 4000
            and url.startswith(("https://", "http://"))):
        out["url"] = url
    return out


def connector_sections(payload):
    """Project permissions: sections of groups of methods, bounded.

    The page names the service's own permission labels and the mode each
    method is in; a mode option outside the three the service uses is
    dropped, and so is any method with no key.
    """
    sections = _connector_result(payload).get("sections")
    out = []
    for section in sections if isinstance(sections, list) else []:
        if not isinstance(section, dict):
            continue
        groups = []
        raw_groups = section.get("groups")
        for group in raw_groups if isinstance(raw_groups, list) else []:
            if not isinstance(group, dict):
                continue
            methods = []
            raw_methods = group.get("methods")
            for method in raw_methods if isinstance(raw_methods, list) else []:
                if not isinstance(method, dict):
                    continue
                key = _connector_text(method.get("key"), 128)
                if not key:
                    continue
                options = []
                raw_options = method.get("mode_options")
                for option in raw_options if isinstance(raw_options, list) else []:
                    if isinstance(option, str) and option in PERMISSION_MODES:
                        options.append(option)
                    if len(options) >= 8:
                        break
                methods.append({
                    "key": key,
                    "label": _connector_text(method.get("label"), 200),
                    "mode": _connector_text(method.get("mode"), 32),
                    "mode_options": options,
                })
                if len(methods) >= CONNECTOR_METHOD_LIMIT:
                    break
            groups.append({
                "label": _connector_text(group.get("label"), 200),
                "methods": methods,
            })
            if len(groups) >= CONNECTOR_GROUP_LIMIT:
                break
        out.append({
            "label": _connector_text(section.get("label"), 200),
            "groups": groups,
        })
        if len(out) >= CONNECTOR_SECTION_LIMIT:
            break
    return out


def _activity_result(payload):
    """The body activity.list answered, with or without the envelope."""
    if not isinstance(payload, dict):
        return {}
    result = payload.get("result")
    return result if isinstance(result, dict) else payload


def _activity_text(value):
    """One projected string, capped so a runaway payload cannot fill a
    window. The service's own words; no details, ids or tokens travel."""
    text = content_text(value)
    if text is None:
        return ""
    if len(text) > ACTIVITY_TEXT_LIMIT:
        text = text[:ACTIVITY_TEXT_LIMIT]
    return text


def activity_days(payload):
    """Project activity.list for the read-only Activity log.

    The live probe (Dec 2, 2026) answered
    {ok, result: {days: [{date, count, activities: [{timestamp, type,
    title, status_title, subtitle, status, task_label, details,
    message_id, ...}]}]}}. One row per day with the service's own count,
    one row per activity with the page's whole vocabulary; details,
    message ids and anything unknown stay here. A day with no date is
    skipped, an activity with neither title nor status title is skipped,
    and the whole answer is bounded (60 days, 200 activities per day).
    """
    days = _activity_result(payload).get("days")
    out = []
    for day in days if isinstance(days, list) else []:
        if not isinstance(day, dict):
            continue
        date = optional_text(day.get("date"))
        if not date or len(date) > 32:
            continue
        rows = day.get("activities")
        activities = []
        for row in rows if isinstance(rows, list) else []:
            if not isinstance(row, dict):
                continue
            title = _activity_text(row.get("title"))
            status_title = _activity_text(row.get("status_title"))
            if not title and not status_title:
                continue
            activities.append({
                "timestamp": _activity_text(row.get("timestamp")),
                "type": _activity_text(row.get("type")),
                "title": title,
                "status_title": status_title,
                "subtitle": _activity_text(row.get("subtitle")),
                "status": _activity_text(row.get("status")),
                "task_label": _activity_text(row.get("task_label")),
            })
            if len(activities) >= ACTIVITY_ROW_LIMIT:
                break
        count = day.get("count")
        if not isinstance(count, int) or isinstance(count, bool) or count < 0:
            count = len(activities)
        out.append({"date": date, "count": count, "activities": activities})
        if len(out) >= ACTIVITY_DAY_LIMIT:
            break
    return out


def _voice_result(payload):
    """The body both voice reads answered, with or without the envelope.

    The live probe (Dec 2, 2026) answered {ok, result: {...}} for GET
    /api/voice/available-voices and GET /api/voice/active-voice; a flat body
    is read as itself so the two shapes cost one helper, not two readers.
    """
    if not isinstance(payload, dict):
        return {}
    result = payload.get("result")
    return result if isinstance(result, dict) else payload


def voice_rows(payload):
    """Project voice.available_voices for the read-only picker.

    One row per voice with the service's own words (id, name, description,
    gender, accent, tone); the probe counted 952 of them. A row with no id or
    no name is skipped rather than invented, anything the page has no field
    for is dropped here, and the list is bounded so a runaway answer cannot
    fill a window.
    """
    rows = _voice_result(payload).get("voices")
    if not isinstance(rows, list):
        return []
    out = []
    for row in rows[:2000]:
        if not isinstance(row, dict):
            continue
        voice_id = optional_text(row.get("id"))
        name = optional_text(row.get("name"))
        if not voice_id or not name:
            continue
        out.append({
            "id": voice_id,
            "name": name,
            "description": content_text(row.get("description")) or "",
            "gender": content_text(row.get("gender")) or "",
            "accent": content_text(row.get("accent")) or "",
            "tone": content_text(row.get("tone")) or "",
        })
    return out


def suggested_voice_rows(payload):
    """Project the five suggested voices: an id and a name, nothing more."""
    rows = _voice_result(payload).get("suggested")
    out = []
    for row in rows if isinstance(rows, list) else []:
        if not isinstance(row, dict):
            continue
        voice_id = optional_text(row.get("id"))
        name = optional_text(row.get("name"))
        if not voice_id or not name:
            continue
        out.append({"id": voice_id, "name": name})
        if len(out) >= 8:
            break
    return out


def current_voice_row(payload):
    """Project voice.active_voice: the voice the account has now.

    Nothing here picks a voice -- the answer is the service's own state. A
    read with no voice id is no current voice (None), never an invented one.
    """
    result = _voice_result(payload)
    voice_id = optional_text(result.get("voice_id"))
    if not voice_id:
        return None
    return {
        "voice_id": voice_id,
        "voice_name": optional_text(result.get("voice_name")) or "",
        "sample_line": content_text(result.get("sample_line")) or "",
        "source": optional_text(result.get("source")) or "",
    }


def agent_rows(payload):
    """Project subagents.list for the side panel's Today list.

    Shape confirmed by the subagents probe (Nov 12, 2026):
    {active: [...], recent: [...], active_count, recent_count}, each
    run carrying prompt, status, created_at, completed_at and a
    final_response. Active runs lead; both lists keep the service's
    own order. Content passes the same redaction and caps as task
    content."""
    if not isinstance(payload, dict):
        return []
    rows = []
    for key in ("active", "recent"):
        entries = payload.get(key)
        if not isinstance(entries, list):
            continue
        for entry in entries:
            if not isinstance(entry, dict):
                continue
            prompt = content_text(entry.get("prompt"))
            if not prompt:
                continue
            final = content_text(entry.get("final_response"))
            rows.append({
                "prompt": prompt[:300],
                "status": optional_text(entry.get("status")),
                "created_at": _iso_from_epoch(entry.get("created_at")),
                "completed_at": _iso_from_epoch(entry.get("completed_at")),
                "final_response": final[:600] if final else None,
            })
            if len(rows) >= 8:
                return rows
    return rows


def approval_rows(payload):
    """Project pending approvals, keeping the service's own vocabulary.

    The Mac five-outcome words (`allow_once` ... `deny`) are the service's, so
    they travel unchanged instead of being translated into a parallel dialect.
    Only what a person needs in order to decide is kept: what is asking, for
    what, and every detail row the request published about itself.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    pending = payload.get("pending_approvals")
    if not isinstance(pending, list):
        raise BridgeFailure("protocol_error")
    rows = []
    for item in pending:
        if not isinstance(item, dict):
            raise BridgeFailure("protocol_error")
        display = item.get("display") if isinstance(item.get("display"), dict) else {}
        details = []
        for row in display.get("detail_rows") or []:
            if not isinstance(row, dict):
                continue
            label = optional_text(row.get("label") or row.get("name"))
            value = optional_text(row.get("value") or row.get("text"))
            if label and value:
                details.append({"label": label[:80], "value": value[:400]})
        approval_id = item.get("approval_id")
        if not isinstance(approval_id, str) or not approval_id.strip():
            # An approval with no id cannot be decided safely or at all.
            raise BridgeFailure("protocol_error")
        rows.append({
            "approval_id": approval_id,
            "kind": optional_text(item.get("kind") or item.get("action")),
            "decision": optional_text(item.get("decision")),
            "always_scope": optional_text(item.get("always_scope")),
            "attention_mode": optional_text(item.get("attention_mode")),
            "title": optional_text(display.get("title")) or "",
            "summary": optional_text(display.get("summary")) or "",
            "details": details,
        })
    return {"pending": rows}


DECISIONS = ("allow_once", "allow_task", "allow_site", "allow_always", "deny")


def decision_history_rows(payload):
    """Project the decision log, keeping only what answers "what did it do".

    `egress.approval.history` answers up to 50 decided items, but each
    item is a full evidence bundle: local binary paths and cmdlines,
    payload previews, resume tokens, rich explanations. None of that
    crosses here. A row carries the decision's own identity and time,
    what it asked for, the outcome and who decided it, and the reason
    and matched rule behind the outcome -- capped, like listing text.
    A row with no approval_id cannot be referred to, so it is dropped
    rather than failing the other forty-nine.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    items = payload.get("items")
    if not isinstance(items, list):
        raise BridgeFailure("protocol_error")

    def capped(value, limit):
        text = optional_text(value)
        return text[:limit] if text else None

    def moment(value):
        return value if isinstance(value, int) and not isinstance(value, bool) else None

    rows = []
    for item in items:
        if not isinstance(item, dict):
            continue
        approval_id = item.get("approval_id")
        if not isinstance(approval_id, str) or not approval_id.strip():
            continue
        rows.append({
            "approval_id": approval_id,
            "requested_at_ms": moment(item.get("requested_at_ms")),
            "decided_at_ms": moment(item.get("decided_at_ms")),
            "display_name": capped(item.get("display_name"), 120),
            "action_label": capped(item.get("action_label"), 160),
            "decision": capped(item.get("decision"), 32),
            "decided_by": capped(item.get("decided_by"), 64),
            "status": capped(item.get("status"), 32),
            "host": capped(item.get("host"), 253),
            "method": capped(item.get("method"), 32),
            "path": capped(item.get("path"), 400),
            "decision_reason": capped(item.get("decision_reason"), 500),
            "matched_policy": capped(item.get("matched_policy"), 256),
        })
    return {"decisions": rows}


def decision_answer(approval_id, decision, answer):
    """What came back from a decision, without overstating it.

    A 2xx means the service accepted the decision; it does not mean the approved
    action then succeeded, so nothing here claims an effect. The service's own
    word for the outcome travels unchanged when it supplies one.
    """
    if not isinstance(answer, dict):
        raise BridgeFailure("protocol_error")
    return {
        "approval_id": approval_id,
        "requested": decision,
        "accepted": True,
        "decision": optional_text(answer.get("decision")),
    }


#: A connector's name as the reset route takes it: one path
#: segment of letters, digits, dots, underscores and dashes.
_CONNECTOR_NAME = re.compile(r"[A-Za-z0-9][A-Za-z0-9._-]{0,127}")

#: Bounds on the settings projection: enough pairs to show a
#: policy, few enough that the answer stays a display, and a
#: value cap so one long string cannot crowd out the rest.
SETTINGS_MAX_ENTRIES = 64
SETTINGS_VALUE_CAP = 200


def _settings_scalar(value):
    """Render one scalar settings value as display text, or None."""
    if isinstance(value, bool):
        return "true" if value else "false"
    if isinstance(value, (int, float)):
        return str(value)
    if isinstance(value, str):
        return value[:SETTINGS_VALUE_CAP]
    return None


def settings_rows(payload):
    """Project the service's durable policy settings for display.

    Only scalar leaves travel, flattened one level (a section's
    values as "section.key"); the protocols list rides as one
    "protocol.<key>" entry per row. Anything deeper, any other
    list, or a null is counted as withheld rather than summarized
    into words the service never said. Connector names are the keys of the
    settings' own "connectors" section when it carries one --
    the only names a reset may address, because they are the
    names the service itself published.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    entries = []
    withheld = 0

    def add(label, value):
        nonlocal withheld
        text = _settings_scalar(value)
        if text is None:
            withheld += 1
        elif len(entries) < SETTINGS_MAX_ENTRIES:
            entries.append({"label": label, "value": text})
        else:
            withheld += 1

    for key, value in payload.items():
        if not isinstance(key, str):
            withheld += 1
            continue
        if key == "connectors" and isinstance(value, dict):
            # The connectors section is represented by its names
            # (below) and their reset rows, not flattened pairs.
            continue
        if key == "protocols" and isinstance(value, list):
            # One entry per protocol row: the key the service
            # updates by, and the mode word the editor flips.
            # Anything but a {key, mode} row stays withheld.
            for row in value:
                if not isinstance(row, dict):
                    withheld += 1
                    continue
                name = row.get("key")
                mode = row.get("mode")
                if isinstance(name, str) and name.strip() and isinstance(mode, str):
                    add(f"protocol.{name.strip()}", mode)
                else:
                    withheld += 1
            continue
        if isinstance(value, dict):
            for sub_key, sub_value in value.items():
                if isinstance(sub_key, str):
                    add(f"{key}.{sub_key}", sub_value)
                else:
                    withheld += 1
        else:
            add(key, value)
    connectors = []
    raw_connectors = payload.get("connectors")
    if isinstance(raw_connectors, dict):
        connectors = sorted(
            name for name in raw_connectors
            if isinstance(name, str) and _CONNECTOR_NAME.fullmatch(name))
    return {"entries": entries, "connectors": connectors,
            "withheld": withheld}


_SETTINGS_PROBED = False


def _probe_settings_shapes(config_dir, payload):
    """One-shot reconnaissance for the policy settings (Nov 14, 2026).

    `permissions.settings` is a recorded GET no consumer in the
    pinned source calls, so its body's shape is unrecorded; this
    records the key structure -- top-level keys and one level of
    section keys, never values -- once per process. A failure
    here must never fail the read that carries it.
    """
    global _SETTINGS_PROBED
    if _SETTINGS_PROBED or not config_dir:
        return
    _SETTINGS_PROBED = True
    try:
        parts = []
        if isinstance(payload, dict):
            for key, value in payload.items():
                if isinstance(value, dict):
                    subs = ",".join(sorted(str(k) for k in value))[:400]
                    parts.append(f"{key}{{{subs}}}")
                else:
                    parts.append(str(key))
        timing_log(config_dir, "settings-probe keys=" + "|".join(parts)[:1900])
    except Exception:  # noqa: BLE001 - a probe never fails its read
        pass


def permission_rows(payload):
    """Project the grants the service says are still in force.

    The active listing is the only evidence of what an earlier "always" left
    behind, so it is projected as-is: the service's id (the only thing a
    revocation can name), its own kind/lifetime words, the subject the grant
    covers, its expiry, and whether the service itself marks it revocable.
    A grant with no id can be neither revoked nor safely acted on, so it fails
    closed like an approval with no id, rather than being silently dropped
    from a list whose whole point is completeness.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    items = payload.get("items")
    if not isinstance(items, list) or len(items) > 200:
        raise BridgeFailure("protocol_error")
    rows = []
    for item in items:
        if not isinstance(item, dict):
            raise BridgeFailure("protocol_error")
        permission_id = item.get("permission_id")
        if not isinstance(permission_id, str) or not permission_id.strip():
            raise BridgeFailure("protocol_error")
        display = item.get("display") if isinstance(item.get("display"), dict) else {}
        expires = item.get("expires_at_ms")
        rows.append({
            "permission_id": permission_id,
            "kind": optional_text(item.get("kind")),
            "lifetime": optional_text(item.get("lifetime")),
            "mode": optional_text(item.get("mode")),
            "policy_subject": optional_text(item.get("policy_subject")),
            "expires_at_ms": expires if isinstance(expires, int)
            and not isinstance(expires, bool) else None,
            "revocable": item.get("revocable") is True,
            "title": optional_text(display.get("summary_title")) or "",
        })
    return {"grants": rows}


def revoke_answer(permission_id, answer):
    """What came back from a revocation, without overstating it.

    Acceptance is not disappearance: whether the grant is actually gone is a
    fact only a fresh read of the active listing holds, so the caller re-reads
    and reports that. The service's own `revoked` word travels when it gives
    one; nothing here invents it.
    """
    if not isinstance(answer, dict):
        raise BridgeFailure("protocol_error")
    revoked = answer.get("revoked")
    return {
        "permission_id": permission_id,
        "accepted": True,
        "revoked": revoked if isinstance(revoked, bool) else None,
    }


def delete_answer(job_id, answer):
    """What came back from a schedule deletion, without overstating it.

    Acceptance is not absence: whether the schedule is actually gone is a
    fact only a fresh read of the listing holds, so the caller re-reads and
    reports that. The service's own `deleted` word travels when it gives
    one; nothing here invents it.
    """
    if not isinstance(answer, dict):
        raise BridgeFailure("protocol_error")
    deleted = answer.get("deleted")
    return {
        "job_id": job_id,
        "accepted": True,
        "deleted": deleted if isinstance(deleted, bool) else None,
    }


def started_session_id(answer):
    """The id a `session.start` answer carries, when it carries one.

    The start route's answer shape is the service's own; the id is
    read from the places such an answer puts it (flat, or nested
    under its session row) and nowhere else. None means the answer
    did not name the chat it started -- the caller then proves the
    id against the session listing instead of guessing.
    """
    if not isinstance(answer, dict):
        return None
    for candidate in (answer.get("session_id"), answer.get("id")):
        if isinstance(candidate, str) and candidate:
            return candidate
    session = answer.get("session")
    if isinstance(session, dict):
        for candidate in (session.get("session_id"), session.get("id")):
            if isinstance(candidate, str) and candidate:
                return candidate
    return None


def updated_at_text(session):
    millis = session.get("updated_at_ms")
    if isinstance(millis, (int, float)) and not isinstance(millis, bool):
        import time
        return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime(millis / 1000.0))
    return optional_text(session.get("updated_at"))


_SESSIONS_PROBED = False


def _thread_flag(row):
    """Whether a sessions.list row is a conversation thread.

    The recorded consumer reads `is_thread` off each row; the web
    sidebar lists threads, and seeded surfaces that ride the same
    list (the "Learn about ..." walkthrough) are not threads --
    the app listed them as chats until it read this flag (Patrick,
    Nov 13, 2026). Absent or null reads as a thread: the sidebar
    showed every row before the flag was read, and a missing flag
    must not be able to empty it."""
    value = row.get("is_thread")
    return True if value is None else bool(value)


def _unread_count(row):
    """A sessions.list row's unread count, for the sidebar badge.

    The probe-confirmed row shape carries `unread_count`; anything
    that is not a plain non-negative int (absent, bool, a string)
    reads as zero, so a shape drift dims the badge instead of
    breaking the list."""
    value = row.get("unread_count")
    if isinstance(value, int) and not isinstance(value, bool) and value >= 0:
        return value
    return 0


def _is_primary(row):
    """A sessions.list row's primary flag, for the side-chats split.

    The probe-confirmed row shape carries `is_primary`; only an
    explicit false reads as a side chat. Absent, null or anything
    else reads as primary, so a shape drift keeps the chat in the
    main list instead of exiling it to a section the reader never
    opens.
    """
    return False if row.get("is_primary") is False else True


def _snippet_text(value):
    """A sessions.list row's snippet, for the thread rows.

    The probe-confirmed row shape carries `snippet`; collapsed to
    one line and capped so a row can never stretch the list, with
    the same credential redaction the listing text gets. Absent or
    blank reads as no snippet, never as an empty row.
    """
    text = content_text(value)
    if text is None:
        return None
    text = " ".join(text.split())
    return text[:500] if text else None


def session_rows(client, config, config_dir=None):
    """Project the conversation list from `sessions.list` itself.

    `status()` also runs `chat.unread_count` and `vm.health`, and a failing
    `vm.health` leaves a held connection answering the *next* request with a
    gateway error. The snapshot only needs the identity and this list, so it
    asks for exactly those and reads the route that answers in ~0.1s.
    """
    gateway_scope = getattr(client, "_gateway", None)
    if gateway_scope is None:
        return [{
            "session_id": required_text(row.get("session_id")),
            "title": required_text(row.get("title")),
            "archived": bool(row.get("archived", False)),
            "pinned": bool(row.get("pinned", False)),
            "is_thread": _thread_flag(row),
            "unread_count": _unread_count(row),
            "is_primary": _is_primary(row),
            "updated_at": optional_text(row.get("updated_at")),
            "snippet": _snippet_text(row.get("snippet")),
        } for row in object_rows(client.threads(include_archived=True))]
    with gateway_scope(config) as gateway:
        data = gateway.call_json("sessions.list")
    sessions = data.get("sessions", []) if isinstance(data, dict) else None
    if not isinstance(sessions, list):
        raise BridgeFailure("protocol_error")
    global _SESSIONS_PROBED
    if not _SESSIONS_PROBED and config_dir:
        _SESSIONS_PROBED = True
        nonthread = sum(1 for s in sessions
                        if isinstance(s, dict) and not _thread_flag(s))
        keys = ",".join(sorted(sessions[0].keys())) if sessions and isinstance(
            sessions[0], dict) else ""
        timing_log(config_dir, "sessions-shape rows={} nonthread={} keys={}".format(
            len(sessions), nonthread, keys)[:600])
    rows = []
    for session in sessions:
        if not isinstance(session, dict):
            raise BridgeFailure("protocol_error")
        rows.append({
            "session_id": required_text(session.get("session_id")),
            "title": required_text(session.get("title")),
            "archived": bool(session.get("archived", False)),
            "pinned": bool(session.get("pinned", False)),
            "is_thread": _thread_flag(session),
            "unread_count": _unread_count(session),
            "is_primary": _is_primary(session),
            "updated_at": updated_at_text(session),
            "snippet": _snippet_text(session.get("snippet")),
        })
    return rows


def error_response(error):
    response = {"ok": False, "error": {"code": error.code, "uncertain": error.uncertain}}
    detail = getattr(error, "detail", None)
    if detail:
        response["error"]["detail"] = detail
    return response


def _session_cookie_line(config_dir, maximum=65536, *, source_fd=None):
    """Read the session jar's single cookie row (M5).

    The jar is the validated private file the login helper writes (`cookies.txt`,
    `# Netscape HTTP Cookie File` + JAR_MARKER + one `muse.ai` / `hatch_sess`
    row). Only that row is read; anything else in the file is ignored.
    Connect supplies the descriptor already checked by secure_config, so
    configured jars and HttpOnly rows are read without reopening a pathname.
    """
    import os
    if (not isinstance(config_dir, str) or not config_dir.startswith("/")
            or "\x00" in config_dir):
        raise BridgeFailure("bridge_failure")
    try:
        if source_fd is not None:
            raw = os.pread(source_fd, maximum + 1, 0)
        else:
            with open(os.path.join(config_dir, "cookies.txt"), "rb") as fh:
                raw = fh.read(maximum + 1)
    except OSError as error:
        raise BridgeFailure("bridge_failure", detail=repr(error)) from None
    if len(raw) > maximum:
        raise BridgeFailure("protocol_error")
    lines = raw.decode("ascii", errors="replace").splitlines()
    if not lines or lines[0] != "# Netscape HTTP Cookie File":
        raise BridgeFailure("protocol_error")
    for line in lines:
        parts = line.split("\t")
        if (len(parts) == 7 and parts[0].removeprefix("#HttpOnly_") in ("muse.ai", ".muse.ai")
                and parts[2] == "/" and parts[3] == "TRUE" and parts[5] == "hatch_sess"):
            return {"http_only": parts[0].startswith("#HttpOnly_"),
                    "expires": parts[4], "value": parts[6]}
    raise BridgeFailure("protocol_error")


class _SecretServiceKeyring:
    """Live backend over the Secret Service (org.freedesktop.secrets).

    secretstorage/jeepney are optional imports: seats without them degrade to
    `no_keyring` explicitly rather than failing the login path.
    """

    LABEL = "Unofficial Muse session"
    ATTR = "unofficial-muse-session"

    def status(self, config_dir):
        backend = self._connect()
        if backend is None:
            return {"available": False, "has": False}
        conn, collection = backend
        try:
            items = collection.search_items({self.ATTR: config_dir})
            return {"available": True, "has": bool(items)}
        except Exception:
            return {"available": True, "has": False}

    def save(self, config_dir, cookie):
        backend = self._connect()
        if backend is None:
            return False
        conn, collection = backend
        try:
            items = collection.search_items({self.ATTR: config_dir})
            for item in items:
                item.delete()
            collection.create_item(
                self.LABEL,
                {self.ATTR: config_dir, "http_only": "1" if cookie["http_only"] else "0",
                 "expires": cookie["expires"]},
                cookie["value"].encode("utf-8"), replace=True)
            return True
        except Exception:
            return False

    def load(self, config_dir):
        backend = self._connect()
        if backend is None:
            return None
        conn, collection = backend
        try:
            items = collection.search_items({self.ATTR: config_dir})
            if not items:
                return None
            item = items[0]
            secret = item.get_secret()
            if isinstance(secret, bytes):
                secret = secret.decode("utf-8", errors="replace")
            return {"value": secret,
                    "http_only": item.get_attributes().get("http_only") == "1",
                    "expires": item.get_attributes().get("expires", "0")}
        except Exception:
            return None

    def clear(self, config_dir):
        backend = self._connect()
        if backend is None:
            return False
        conn, collection = backend
        try:
            for item in collection.search_items({self.ATTR: config_dir}):
                item.delete()
            return True
        except Exception:
            return False

    def _connect(self):
        try:
            import secretstorage
            conn = secretstorage.dbus_init()
            if not secretstorage.check_service_availability(conn):
                return None
            return conn, secretstorage.get_default_collection(conn)
        except Exception:
            return None


def _keyring(config_dir):
    """Best-effort live keyring, or None when the service is absent."""
    try:
        if not isinstance(config_dir, str) or not config_dir.startswith("/") or "\x00" in config_dir:
            return None
        live = _SecretServiceKeyring()
        status = live.status(config_dir)
        if not status.get("available"):
            return None
        return live
    except Exception:
        return None


def keyring_mirror_session(config_dir, backend=None, *, source_fd=None):
    """Mirror the just-read session cookie into the OS keychain (M5).

    The file stays the runtime channel the client reads; the keychain becomes
    the durable copy. Best-effort by design: a keyring that refuses must never
    fail a session the file already proves — it returns False, the caller
    records nothing, and the next connect retries the mirror.
    """
    try:
        cookie = _session_cookie_line(config_dir, source_fd=source_fd)
    except BridgeFailure:
        return False
    live = backend or _keyring(config_dir)
    if live is None:
        return False
    try:
        return bool(live.save(config_dir, cookie))
    except Exception:
        return False


def keyring_restore_session(config_dir, backend=None):
    """Materialize the jar from the keychain when it is missing (M5).

    Returns one of: "restored" (the file now exists with the keychain's
    secret), "no_session" (keychain has no entry for this directory),
    "no_keyring" (no Secret Service), or "unchanged" (the jar already exists
    and is never overwritten). Refusal states are the caller's to surface;
    a restored file is written with the same header/row layout the login
    helper's check_existing_jar validates, so the normal read path accepts it
    on the next open.
    """
    if (not isinstance(config_dir, str) or not config_dir.startswith("/")
            or "\x00" in config_dir):
        return "no_keyring"
    directory = secure_directory(config_dir)
    try:
        return _restore_missing_session(config_dir, directory, "cookies.txt", backend)
    finally:
        os.close(directory)


def _restore_missing_session(config_dir, directory, name, backend=None):
    """Publish to an already validated directory without replacing any entry."""
    try:
        os.stat(name, dir_fd=directory, follow_symlinks=False)
    except FileNotFoundError:
        pass
    else:
        return "unchanged"
    live = backend or _keyring(config_dir)
    if live is None:
        return "no_keyring"
    try:
        stored = live.load(config_dir)
    except Exception:
        return "no_keyring"
    if not isinstance(stored, dict):
        return "no_session"
    value = stored.get("value")
    expiry = stored.get("expires")
    if (not isinstance(value, str) or len(value) > 16384
            or not re.fullmatch(r"[\x21\x23-\x2b\x2d-\x3a\x3c-\x5b\x5d-\x7e]+", value)
            or not isinstance(expiry, str) or not re.fullmatch(r"[0-9]{1,20}", expiry)):
        return "no_session"
    prefix = b"#HttpOnly_muse.ai" if stored.get("http_only") is True else b"muse.ai"
    data = (b"# Netscape HTTP Cookie File\n# Unofficial Muse for Linux isolated sign-in\n"
            + prefix + b"\tFALSE\t/\tTRUE\t"
            + expiry.encode("ascii")
            + b"\thatch_sess\t"
            + value.encode("ascii") + b"\n")
    temporary = ".cookies-" + secrets.token_hex(16)
    fd = os.open(temporary, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW,
                 0o600, dir_fd=directory)
    try:
        with os.fdopen(fd, "wb") as stream:
            os.fchmod(stream.fileno(), 0o600)
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        try:
            os.link(temporary, name, src_dir_fd=directory, dst_dir_fd=directory,
                    follow_symlinks=False)
        except FileExistsError:
            return "unchanged"
    finally:
        os.unlink(temporary, dir_fd=directory)
    os.fsync(directory)
    return "restored"


def keyring_clear_session(config_dir, backend=None):
    """Remove the keychain entry for this directory; idempotent (M5)."""
    live = backend or _keyring(config_dir)
    if live is None:
        return "no_keyring"
    return "cleared" if live.clear(config_dir) else "failed"


def handle_request(request, client_factory=None):
    try:
        validate_request(request)
        with secure_config(request["config_dir"], restore_missing=request["op"] == "connect") as config:
            client = (client_factory or community_client)(config)
            if request["op"] in SHARED_GATEWAY_OPS:
                with shared_gateway(client, config):
                    data = Adapter(client, config).dispatch(request)
            else:
                data = Adapter(client, config).dispatch(request)
            return {"ok": True, "data": data}
    except Exception as exc:
        return error_response(classify_exception(exc))


# The attach probe (Patrick, Nov 14, 2026): one designated run in a
# scratch chat that tries the only evidence-derived candidate for
# sending a file with a message. The stored shape is recorded --
# an attachment rides in a message's metadata as filename,
# mime_type, kind, bytes_len, a service-side path and a sha256 --
# and the send's shape is recorded for text (items of typed
# entries plus node_id), but no consumer anywhere writes a file
# service-side or sends a non-text item, so fs.write's body and
# the file item's form are the two unknowns. The probe writes one
# small file, sends one message referencing it in the named
# thread, and proves the outcome from the thread's own history:
# whether the message landed, and whether the service stored an
# attachment with it. Each step's verdict is logged and answered;
# a refusal is a result, not an error, and nothing is retried.
ATTACH_PROBE_PATH = "attach-probe.txt"
ATTACH_PROBE_TEXT = (
    "Attach probe: a small service-side file referenced by one "
    "message in a scratch chat, so the desktop app can learn "
    "whether a send can carry a file in this shape. Nothing real "
    "is touched.")
ATTACH_PROBE_MESSAGE = (
    "Attach probe: the file attach-probe.txt rides with this "
    "message so the desktop app can verify whether the service "
    "stores it as an attachment. Scratch chat; safe to delete.")


def _ensure_goals_create_route():
    """Teach this process the goal-creation route, once.

    The pinned route table predates it: `goal_prompt` is the
    table's only creation route and the service answers it with a
    410 naming POST /goals instead. The entry below is not
    guessed: POST /goals with {title, summary, description,
    emoji} was verified live (Nov 18, 2026), and
    {+ parent_goal_id} creates a subgoal, verified on a scratch
    parent and child that were both deleted after. `setdefault`
    keeps this a no-op the day the pin records the route itself.
    """
    try:
        import muse as pinned
    except (ImportError, OSError):
        return
    routes = getattr(pinned, "ROUTES", None)
    if isinstance(routes, dict):
        routes.setdefault("goals.create",
                          {"method": "goals.create",
                           "http": "POST", "path": "/goals"})


# The disclosure flags the web's share dialog reads. Fixed names
# per the 12.1 bundle; anything else the service sends is dropped
# rather than shown.
SHARE_DISCLOSURE_FLAGS = ("contains_personal_information",
                          "contains_chat_history",
                          "contains_user_shared_media",
                          "contains_secrets_or_credentials")


def _space_share_answer(payload, slug):
    """Shape one spaces.share answer into what the Share control needs.

    The service answers {ok, url?, share_type?, disclosure_confirmation?}.
    A present url is the published link; a disclosure_confirmation
    (token plus the disclosure the reader must accept) means the
    service wants an explicit Publish round-trip first, exactly as
    the web's dialog does. The token rides back opaquely on the
    confirm press and is never display text.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    url = payload.get("url")
    url_text = (url if isinstance(url, str) and url.strip()
                and len(url) <= 2000 else None)
    share_type = payload.get("share_type")
    share_type_text = (share_type if isinstance(share_type, str)
                       and share_type.strip()
                       and len(share_type) <= 64 else None)
    raw_dc = payload.get("disclosure_confirmation")
    needs_disclosure = (isinstance(raw_dc, dict)
                        and isinstance(raw_dc.get("token"), str)
                        and re.fullmatch(r"[a-f0-9]{64}",
                                         raw_dc["token"]) is not None)
    summary = None
    flags = []
    confirmation = None
    if needs_disclosure:
        text = raw_dc.get("summary")
        summary = (text if isinstance(text, str) and text.strip()
                   and len(text) <= 2000 else None)
        seen = raw_dc.get("disclosure")
        if isinstance(seen, dict):
            flags = [name for name in SHARE_DISCLOSURE_FLAGS
                     if seen.get(name) is True]
        try:
            compact = json.dumps(raw_dc)
        except (TypeError, ValueError):
            raise BridgeFailure("protocol_error")
        if len(compact) > 4096:
            raise BridgeFailure("protocol_error")
        confirmation = raw_dc
    accepted = (payload.get("ok") is True
                and (url_text is not None or needs_disclosure))
    if payload.get("ok") is True and not accepted:
        raise BridgeFailure("protocol_error")
    return {"slug": slug, "accepted": accepted, "url": url_text,
            "share_type": share_type_text,
            "needs_disclosure": needs_disclosure, "disclosure_summary": summary,
            "disclosure_flags": flags, "disclosure_confirmation": confirmation}


def _ensure_spaces_share_route():
    """Teach this process the space-sharing route, once.

    The pinned route table names the share family's reads
    (review, status), its fix POST and the unshare DELETE, but
    not the publish POST itself. The entry below is not
    guessed: the web's own share dialog calls
    `spaces.share` with {slug, share_type,
    require_disclosure_confirmation, disclosure_confirmation?}
    (shareType "cloudflare" at the call site), and the service
    answered a wrong share_type with a 400 naming the expected
    "cloudflare" -- the route resolves and the body keys land.
    `setdefault` keeps this a no-op the day the pin records
    the route itself.
    """
    try:
        import muse as pinned
    except (ImportError, OSError):
        return
    routes = getattr(pinned, "ROUTES", None)
    if isinstance(routes, dict):
        routes.setdefault("spaces.share",
                          {"method": "spaces.share",
                           "http": "POST", "path": "/spaces/share/{slug}"})


def _idea_detail_answer(payload):
    """Shape one api.idea-cards.detail answer into what the dialog
    needs: the content block and the included items.

    The service answers {card: {content: {title, summary,
    buildSummary}, items: [{content: {...}}]}}; only the display
    text travels, length-capped like the listing rows. Anything
    else stays service-side.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    card = payload.get("card")
    if not isinstance(card, dict):
        raise BridgeFailure("protocol_error")

    def text(value, limit):
        if not isinstance(value, str):
            return None
        value = value.strip()
        return value[:limit] if value else None

    def content_of(node):
        if not isinstance(node, dict):
            return {"title": None, "summary": None, "build_summary": None}
        build = node.get("buildSummary", node.get("build_summary"))
        return {
            "title": text(node.get("title"), 300),
            "summary": text(node.get("summary"), 2000),
            "build_summary": text(build, 4000),
        }
    content = content_of(card.get("content"))
    items = []
    raw_items = card.get("items")
    if isinstance(raw_items, list):
        for entry in raw_items[:30]:
            if not isinstance(entry, dict):
                continue
            shaped = content_of(entry.get("content"))
            if shaped["title"] or shaped["summary"]:
                items.append(shaped)
    return {"content": content, "items": items}


def _goal_detail_answer(payload):
    """Shape one goals.get answer into what the detail view needs.

    The service answers {goal, updates, associations}; only the
    display fields travel, length-capped like the listing rows.
    An update carries its title, summary, description and date; an
    association carries its type and the linked row's title (its
    details' own `title`). Anything else stays service-side.
    """
    if not isinstance(payload, dict):
        raise BridgeFailure("protocol_error")
    goal = payload.get("goal")
    if not isinstance(goal, dict):
        raise BridgeFailure("protocol_error")

    def text(value, limit):
        if not isinstance(value, str):
            return None
        value = value.strip()
        return value[:limit] if value else None
    shaped_goal = {
        "goal_id": goal.get("goal_id"),
        "title": text(goal.get("title"), 300),
        "status": goal.get("status") if isinstance(goal.get("status"), str) else None,
        "summary": text(goal.get("summary"), 2000),
        "description": text(goal.get("description"), 4000),
        "momentum": goal.get("momentum") if isinstance(goal.get("momentum"), str) else None,
        "momentum_status": (goal.get("momentum_status")
                            if isinstance(goal.get("momentum_status"), str) else None),
        "emoji": text(goal.get("emoji"), 16),
        "parent_goal_id": (goal.get("parent_goal_id")
                           if isinstance(goal.get("parent_goal_id"), str) else None),
    }
    updates = []
    raw_updates = payload.get("updates")
    if isinstance(raw_updates, list):
        for entry in raw_updates[:50]:
            if not isinstance(entry, dict):
                continue
            updates.append({
                "update_id": entry.get("update_id"),
                "title": text(entry.get("title"), 300),
                "summary": text(entry.get("summary"), 2000),
                "description": text(entry.get("description"), 4000),
                "effective_at": (entry.get("effective_at")
                                 if isinstance(entry.get("effective_at"), str)
                                 else None),
            })
    associations = []
    raw_links = payload.get("associations")
    if isinstance(raw_links, list):
        for entry in raw_links[:50]:
            if not isinstance(entry, dict):
                continue
            details = entry.get("details")
            linked = details.get("title") if isinstance(details, dict) else None
            associations.append({
                "association_type": (entry.get("association_type")
                                     if isinstance(entry.get("association_type"), str)
                                     else None),
                "title": text(linked, 300),
            })
    return {"goal": shaped_goal, "updates": updates,
            "associations": associations}


class Adapter:
    def __init__(self, client, config, confirmation_window=8.0):
        self.client = client
        self.config = config
        # Wall clock, not a read count. Reads are cheap on a held connection
        # (~0.1s), so a fixed attempt count gave up ~1s after dispatch and
        # reported an uncertain delivery while the service was still persisting
        # the prompt.
        self.confirmation_window = confirmation_window

    def dispatch(self, request):
        self.send_started = False
        try:
            return self._dispatch(request)
        except Exception as exc:
            raise classify_exception(exc, self.send_started) from None

    def _dispatch(self, request):
        if request["op"] == "connect":
            facts = session_facts(self.client, self.config)
            # Mirror the checked jar (including its original HttpOnly marker),
            # not a fresh path lookup or a different, default jar.
            source_fd = getattr(self.config, "source_fd", None)
            if source_fd is not None:
                keyring_mirror_session(request.get("config_dir"), source_fd=source_fd)
            return {
                "identity_name": facts["identity_name"],
                "vm_id": facts["vm_id"],
                "threads": session_rows(self.client, self.config,
                                        request.get("config_dir")),
            }
        if request["op"] == "identity":
            # The same verification as `connect` minus `sessions.list`, which the
            # service can take ten seconds to answer. A send preflight only has
            # to prove the saved session still belongs to the same account.
            return session_facts(self.client, self.config)
        if request["op"] == "history":
            raw_rows = self.client.history(thread=request.get("thread"), limit=request["limit"])
            rows = history_rows(raw_rows, config_dir=request.get("config_dir"))
            _probe_attachment_fetch(request.get("config_dir"), self.client,
                                    self.config, raw_rows)
            return rows
        if request["op"] == "history_window":
            # Windowed transcript paging the way the web UI reads it: an
            # anchor seq plus a bounded window on each side, projected
            # through the same history_rows allowlist as a full read.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "chat.history_window",
                    body={"anchor_seq": request["anchor_seq"],
                          "before_limit": request["before_limit"],
                          "after_limit": request["after_limit"]},
                    query={"session_id": request.get("thread")}
                    if request.get("thread") else None,
                    timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            rows = history_rows(payload.get("chat_events"),
                                config_dir=request.get("config_dir"))
            newest = payload.get("newest_seq")
            return {
                "messages": rows,
                "has_older": bool(payload.get("has_older", False)),
                "has_newer": bool(payload.get("has_newer", False)),
                "newest_seq": newest if isinstance(newest, int)
                and not isinstance(newest, bool) else None,
                "transcript_revision": optional_text(
                    payload.get("transcript_revision")),
            }
        if request["op"] == "stream_events":
            # Turn replay the way the web UI performs it: exactly one
            # anchor (the message or what it replies to), the 'all' lane,
            # projected through the same event allowlist as the activity
            # read. Read-only: a replay never dispatches.
            body = {"stream_lane": "all", "limit": request["limit"]}
            if request.get("message_id") is not None:
                body["message_id"] = request["message_id"]
            else:
                body["reply_to_message_id"] = request["reply_to_message_id"]
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "chat.stream_events", body=body, timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            return {"events": _project_live_events(
                payload.get("events"))}
        if request["op"] == "subscribe":
            # One bounded per-area listen the way the shipped client
            # holds them: exactly the named method, a small scalar body,
            # projected through the same event allowlist as activity.
            with self.client._gateway(self.config) as gateway:
                records = gateway.subscribe_json(
                    request["method"], body=request.get("body") or {},
                    max_records=request["limit"],
                    idle_timeout=3.5, overall_timeout=20.0)
            if not isinstance(records, list):
                raise BridgeFailure("protocol_error")
            return {"events": _project_live_events(records)}
        if request["op"] == "model_get":
            # The selected-model read the web UI performs on load ({}):
            # the service's generation wins over anything cached, so the
            # answer carries the generation plus the scalar selection.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("model.get", timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            return _project_model(payload)
        if request["op"] == "model_set":
            # Name one model; the service answers with the generation its
            # own store settled on. The caller keeps the answer only when
            # its generation is newer than what it already holds.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "model.set", body={"model": request["model"]},
                    timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            return _project_model(payload)
        if request["op"] == "link_preview":
            # The Hatch chat card (title, description, artwork) behind
            # the service's own validator. The response shape is not
            # recorded, so the projection keeps whatever scalar fields
            # arrive and names the keys; a thin answer is a thin card,
            # never a failed row.
            body = {"url": request["url"]}
            if request.get("profile") is not None:
                body["profile"] = request["profile"]
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "link_preview", body=body, timeout=30)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            return _project_link_preview(payload)
        if request["op"] == "dictate":
            # Voice dictation: the recorded bytes go out raw with the
            # rate in the query, per the route template. Dictation is
            # a noise-mode route, so an empty answer is a real one --
            # heard nothing -- not a transport failure. A refusal
            # raises like any other route; the caller reports the code,
            # never a transcript it did not hear.
            import base64 as _b64dict
            pcm = _b64dict.b64decode(request["pcm_b64"], validate=True)
            with self.client._gateway(self.config) as gateway:
                raw = gateway.request(
                    "voice.dictation", body=pcm,
                    path_params={"sample_rate_hz": str(
                        request["sample_rate_hz"])},
                    timeout=60)
            timing_log(request.get("config_dir"),
                       "dictate rate:%s bytes:%d answered:%s" % (
                           request["sample_rate_hz"], len(pcm),
                           isinstance(raw, dict)))
            return _project_dictation(raw)
        if request["op"] == "grants":
            # Paged issued-access inventory, projected to the scalar fields
            # the web UI's own validator reads. The cursor travels opaque:
            # per-row secrets and unlisted fields stay in the bridge.
            body = {"limit": request["limit"],
                    "include_revoked": request.get("include_revoked", False)}
            if request.get("cursor") is not None:
                body["cursor"] = request["cursor"]
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "grants.list", body=body, timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            grants = []
            for item in payload.get("items") or []:
                if not isinstance(item, dict):
                    continue
                caps = item.get("capabilities")
                grants.append({
                    "grant_id": required_text(item.get("grant_id")),
                    "subject_kind": required_text(item.get("subject_kind")),
                    "subject_id": required_text(item.get("subject_id")),
                    "capabilities": [required_text(c) for c in caps]
                    if isinstance(caps, list) else [],
                    "revision": item.get("revision")
                    if isinstance(item.get("revision"), int)
                    and not isinstance(item.get("revision"), bool) else None,
                    "not_before_ms": item.get("not_before_ms"),
                    "expires_at_ms": item.get("expires_at_ms"),
                    "revoked_at_ms": item.get("revoked_at_ms"),
                    "provenance": optional_text(item.get("provenance")),
                    "created_at_ms": item.get("created_at_ms"),
                })
            cursor = payload.get("nextCursor")
            cursor = cursor if isinstance(cursor, str) and cursor else None
            return {"grants": grants, "next_cursor": cursor,
                    "has_more": cursor is not None}
        if request["op"] == "scoped_permissions":
            # One scope's allow/ask/deny map, the read half of the scoped
            # grant model the web UI's Policy page renders. The response
            # must echo the requested scope: a mix-up between scopes must
            # never surface as the wrong scope's permissions.
            body = {"scope_type": request["scope_type"],
                    "scope_id": request["scope_id"]}
            connectors = request.get("connectors")
            if connectors:
                body["connectors"] = ",".join(connectors)
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "egress.permissions.scoped", body=body, timeout=20)
            if not isinstance(payload, dict):
                raise BridgeFailure("protocol_error")
            scope = payload.get("scope")
            if (not isinstance(scope, dict)
                    or scope.get("scope_type") != request["scope_type"]
                    or scope.get("scope_id") != request["scope_id"]):
                raise BridgeFailure("protocol_error")
            groups = []
            action_groups = payload.get("action_groups")
            if isinstance(action_groups, dict):
                for key in sorted(action_groups):
                    group = action_groups[key]
                    if not isinstance(group, dict):
                        continue
                    methods = group.get("methods")
                    groups.append({
                        "key": key,
                        "label": optional_text(group.get("label")),
                        "category": optional_text(group.get("category")),
                        "methods": [m for m in methods
                                    if isinstance(m, str) and m]
                        if isinstance(methods, list) else [],
                    })
            return {"scope": {"scope_type": request["scope_type"],
                              "scope_id": request["scope_id"]},
                    "groups": groups}
        if request["op"] == "tasks_run":
            # Run one listed schedule, once. Whether a run appears is
            # proven by re-reading tasks.runs: the web UI itself treats a
            # failed dispatch with a queued run as a success.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "tasks.run",
                    path_params={"job_id": request["job_id"]},
                    timeout=20)
            return {"job_id": request["job_id"], "accepted": True}
        if request["op"] == "scoped_update":
            # One connector+method mode change, guarded by the revision the
            # read published. The caller proves the change by re-reading
            # the scope, never by this answer alone.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "egress.permissions.scoped.update",
                    body={"scope_type": request["scope_type"],
                          "scope_id": request["scope_id"],
                          "expected_revision": request["expected_revision"],
                          "connector": request["connector"],
                          "method": request["method"],
                          "mode": request["mode"],
                          "display_name": request["display_name"]},
                    timeout=20)
            return {"scope_type": request["scope_type"],
                    "scope_id": request["scope_id"],
                    "method": request["method"], "mode": request["mode"],
                    "accepted": True}
        if request["op"] == "chat_delete":
            # One message or one turn, the web UI's delete_message vs
            # delete_turn. Acceptance is not absence: the caller re-reads
            # history to prove the row is gone.
            method = ("chat.delete_message"
                      if request["target"] == "message"
                      else "chat.delete_turn")
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(method, body={}, timeout=20)
            return {"target": request["target"],
                    "message_id": request["message_id"], "accepted": True}
        if request["op"] == "message_react":
            # One press toggles one emoji on one message, never
            # retried here. The body is the live-probed shape (Nov
            # 18, 2026): reactions.toggle with {message_id, emoji},
            # verified on then off with the service's reactions
            # array re-read both ways. The answer carries the
            # resulting state, so the reader learns recorded vs
            # removed without a re-read.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "reactions.toggle",
                    body={"message_id": request["message_id"],
                          "emoji": request["emoji"]},
                    timeout=20,
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            reacted = any(
                isinstance(entry, dict) and entry.get("emoji") == request["emoji"]
                for entry in answer.get("reactions", [])
            ) if isinstance(answer.get("reactions"), list) else False
            return {"message_id": request["message_id"],
                    "accepted": True, "reacted": reacted}
        if request["op"] == "tasks":
            with self.client._gateway(self.config) as gateway:
                schedules = gateway.call_json("tasks.list")["schedules"]
                runs = gateway.call_json("tasks.runs")["runs"]
                # Agent activity rides the same read (one snapshot for
                # the Tasks page and the side panel), fail-soft: the
                # schedules must not fail because the activity read did.
                try:
                    agents = agent_rows(
                        gateway.call_json("subagents.list", timeout=20))
                except Exception:
                    agents = []
            answer = {
                "schedules": [{
                    "id": required_text(row.get("id")), "title": required_text(row.get("title")),
                    "enabled": bool(row.get("enabled", False)),
                    "timezone": optional_text(row.get("timezone")),
                    "next_run_at_utc": row.get("next_run_at_utc"),
                } for row in schedules],
                "runs": [{
                    "run_id": required_text(row.get("run_id")), "job_id": required_text(row.get("job_id")),
                    "status": required_text(row.get("status")),
                    "result_summary": content_text(row.get("result_summary")),
                    "error_text": content_text(row.get("error_text")),
                    "scheduled_for_utc": row.get("scheduled_for_utc"),
                } for row in runs],
                "agents": agents,
            }
            _probe_subagents(request.get("config_dir"), self.client, self.config)
            return answer
        if request["op"] == "voices":
            # The voice inventory (Mac route table, GET
            # /api/voice/available-voices and GET /api/voice/active-voice):
            # two reads and nothing written -- no voice selected, no call
            # started or ended. Both answers are the service's own, and the
            # projection is the page's whole vocabulary, so no raw payload
            # reaches a window. A refused read raises like any other route
            # instead of answering with an empty inventory.
            with self.client._gateway(self.config) as gateway:
                offered = gateway.call_json(
                    "voice.available_voices", timeout=20)
                current = gateway.call_json("voice.active_voice", timeout=20)
            return {
                "voices": voice_rows(offered),
                "suggested": suggested_voice_rows(offered),
                "current": current_voice_row(current),
            }
        if request["op"] == "activity_log":
            # The Activity log (Mac route table, GET /api/activity/list),
            # probed live Dec 2, 2026: one read and nothing written -- no
            # subscribe, no stream, no event acknowledged. The projection is
            # the page's whole vocabulary, so details, message ids and any
            # unknown field stay in the bridge. A refused read raises like
            # any other route instead of answering an empty log.
            with self.client._gateway(self.config) as gateway:
                answered = gateway.call_json("activity.list", timeout=20)
            return {"days": activity_days(answered)}
        if request["op"] == "connectors":
            # The Settings→Connectors listing (Mac route table: GET
            # /connectors and POST /v1/custom-connectors/list), probed live
            # Dec 2, 2026: 177 connectors and the account's custom ones. Two
            # reads, nothing written -- no link, no unlink, no disconnect. A
            # custom list that fails is reported as empty rather than failing
            # the whole page: the connector listing is what the page shows.
            with self.client._gateway(self.config) as gateway:
                listed = gateway.call_json("connectors.list", timeout=20)
                try:
                    custom = gateway.call_json(
                        "custom_connectors.list", body={}, timeout=20)
                except Exception:
                    custom = {}
            return {"connectors": connector_catalog(listed),
                    "custom": custom_connector_rows(custom)}
        if request["op"] == "connector_detail":
            # One connector's page: GET /connectors/{id},
            # GET /connectors/{id}/connect/info and
            # GET /connectors/{id}/permissions -- three reads on one
            # connection, nothing written. The connect info's OAuth URL is
            # how 14.1 starts a sign-in; the app shows it, it never follows it.
            connector_id = request["id"]
            with self.client._gateway(self.config) as gateway:
                detail = gateway.call_json(
                    "connectors.get", path_params={"id": connector_id}, timeout=20)
                info = gateway.call_json(
                    "connectors.connect_info", path_params={"id": connector_id},
                    timeout=20)
                permissions = gateway.call_json(
                    "connectors.permissions", path_params={"id": connector_id},
                    timeout=20)
            return {
                "connector": connector_row(_connector_result(detail)),
                "action": connector_action(info),
                "sections": connector_sections(permissions),
            }
        if request["op"] == "delete_task":
            # A write on the shared gateway: one deletion, never retried here.
            # The id is one the schedule listing published, and whether the
            # schedule is gone afterwards is proven by re-reading that
            # listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "tasks.delete",
                    path_params={"job_id": request["job_id"]},
                )
            return delete_answer(request["job_id"], answer)
        if request["op"] == "start_session":
            # One press, one new side chat, never retried here. The
            # body is the shape the recorded route table's own
            # consumer sends: a fresh, persistent session with no
            # title -- the service names the chat from its first
            # message, as it does on the web. The id the caller
            # lands in is proven, not echoed: the start answer's own
            # id when it carries one, otherwise the single session
            # the listing gained across the call.
            before = {row["session_id"]
                      for row in session_rows(self.client, self.config)}
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "session.start",
                    body={"method": "/api/session/start",
                          "params": {"origin": "fresh",
                                     "lifecycle": "persistent"}},
                )
            session_id = started_session_id(answer)
            if session_id is None:
                fresh = [row["session_id"]
                         for row in session_rows(self.client, self.config)
                         if row["session_id"] not in before]
                if len(fresh) == 1:
                    session_id = fresh[0]
            if session_id is None:
                raise BridgeFailure("protocol_error")
            return {"session_id": session_id}
        if request["op"] == "session_op":
            # One menu press, one session mutation, never retried
            # here. The body is the recorded shape for the kind:
            # rename flat, the rest under their /api/session method.
            # The answer claims acceptance only -- the caller's
            # refresh of the session listing is what proves the new
            # state, never this echo.
            kind = request["kind"]
            if kind == "rename":
                body = {"session_id": request["session_id"],
                        "title": request["title"]}
            else:
                body = {"method": f"/api/session/{kind}",
                        "session_id": request["session_id"]}
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(f"session.{kind}", body=body)
            return {"session_id": request["session_id"], "kind": kind,
                    "accepted": True}
        if request["op"] == "artifacts":
            # Reads of the Library listing. Listing is never consent: nothing
            # here opens, shares or deletes. Without a cursor this is the
            # first page; with one, it is the proven continuation the
            # paging helper accepts (see _artifacts_next_page) -- when
            # neither candidate parameter continues the list, the
            # answer says paging is unavailable instead of repeating
            # the first page as though it were the second.
            with self.client._gateway(self.config) as gateway:
                if "cursor" not in request:
                    payload = gateway.call_json("artifacts.list", timeout=20)
                    _probe_spaces_shapes(request.get("config_dir"), gateway)
                    return artifact_rows(payload)
                page, total_hint = _artifacts_next_page(
                    gateway, request["cursor"], request.get("seen_refs") or [])
                if page is not None:
                    return page
                return {"total_count": total_hint or 0, "has_more": False,
                        "next_cursor": None, "artifacts": [],
                        "paging": "unavailable"}
        if request["op"] == "search":
            # A read on the reader's own words. The route is
            # recorded; its query parameter's name is not -- no
            # consumer in the pinned source calls it. So the
            # parameter is probed, not guessed: the conventional
            # names in turn, and the first the service answers
            # without error is the one used. If both are refused,
            # the refusal is the answer and surfaces as itself.
            with self.client._gateway(self.config) as gateway:
                payload = None
                used = None
                refusal = None
                for param in ("q", "query"):
                    try:
                        payload = gateway.call_json(
                            "chat.search",
                            query={param: request["query"]}, timeout=20)
                        used = param
                        break
                    except Exception as error:  # noqa: BLE001 - re-raised below
                        refusal = error
                if payload is None:
                    raise refusal
            _probe_search_shapes(request.get("config_dir"), payload, used)
            return search_rows(payload)
        if request["op"] == "space_unshare":
            # A write on the shared gateway: stop sharing one space,
            # once. The route is a path-only DELETE (the slug from
            # the listing's own open target). The answer's shape is
            # not recorded, so acceptance is the call not failing;
            # whether the space now reads as unshared is proven by
            # re-reading, not by this answer.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "spaces.unshare",
                    path_params={"slug": request["slug"]},
                )
            return {"slug": request["slug"], "accepted": True}
        if request["op"] == "space_delete":
            # A write on the shared gateway: delete one space, once.
            # The route is a path-only DELETE, the same evidence class
            # as spaces.unshare and goals.delete. The table also carries
            # a saved-space variant, and a row's ownership fields are
            # not settled here, so this sends the recorded
            # spaces.delete shape and does not guess: a row the service
            # refuses stays refused, with the listing read again after
            # it, rather than being retried on another route. Acceptance
            # is the call not failing; that the space is gone is proven
            # by that re-read.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "spaces.delete",
                    path_params={"slug": request["slug"]},
                )
            return {"slug": request["slug"], "accepted": True}
        if request["op"] == "space_share_status":
            # Read one space's share state, once. The route is a path-only
            # GET (probed live Dec 2, 2026: it answers for a real slug and
            # for an unknown one alike, with `url: null` where nothing is
            # published, so no slug needs a special case here). Only the
            # fields a reader can see travel; the raw payload does not.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "spaces.share.status",
                    path_params={"slug": request["slug"]},
                    timeout=20,
                )
            body = payload.get("result") if isinstance(payload, dict) else None
            if not isinstance(body, dict):
                body = payload if isinstance(payload, dict) else {}
            return {
                "slug": body.get("slug") if isinstance(body.get("slug"), str)
                else request["slug"],
                "url": body.get("url") if isinstance(body.get("url"), str) else None,
                "audience_shortcode": body.get("audience_shortcode")
                if isinstance(body.get("audience_shortcode"), str) else None,
                "audience_policy_source": body.get("audience_policy_source")
                if isinstance(body.get("audience_policy_source"), str) else None,
                "serve_published_version": body.get("serve_published_version") is True,
                "published_manifest_sha256": body.get("published_manifest_sha256")
                if isinstance(body.get("published_manifest_sha256"), str) else None,
                "ok": body.get("ok") is not False,
            }
        if request["op"] == "onboarding_state":
            # Read the onboarding state, once. Path-only GET (probed Dec 2,
            # 2026): `{bootstrap_mode, questions:[...]}`; only the flag and
            # a count travel.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("onboarding.state", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            questions = body.get("questions")
            return {
                "bootstrap_mode": body.get("bootstrap_mode") is True,
                "question_count": len(questions)
                if isinstance(questions, list) else 0,
            }
        if request["op"] == "onboarding_identity":
            # Read the assistant-name suggestions, once. Path-only GET
            # (probed Dec 2, 2026): `{assistant_names:[...]}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("onboarding.identity", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            names = body.get("assistant_names")
            names = [name for name in names if isinstance(name, str)][:64] \
                if isinstance(names, list) else []
            return {"assistant_names": names, "name_count": len(names)}
        if request["op"] == "onboarding_questions":
            # Read the onboarding questions, once. Path-only GET (probed
            # Dec 2, 2026): `{bootstrap_mode, questions:[{id,title,body,
            # question,options,media}]}`; only ids, prompts and option
            # counts travel.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "onboarding.questions", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            rows = body.get("questions")
            projected = []
            for row in rows if isinstance(rows, list) else []:
                if not isinstance(row, dict) or len(projected) >= 32:
                    continue
                options = row.get("options")
                projected.append({
                    "id": row.get("id") if isinstance(row.get("id"), str) else "",
                    "question": row.get("question")
                    if isinstance(row.get("question"), str) else "",
                    "option_count": len(options)
                    if isinstance(options, list) else 0,
                })
            return {
                "bootstrap_mode": body.get("bootstrap_mode") is True,
                "questions": projected,
            }
        if request["op"] == "onboarding_tasks":
            # Read the onboarding task suggestions, once. Path-only GET
            # (probed Dec 2, 2026): `{tasks:[{id,title,summary,icon_uri}]}`;
            # the icon URI stays behind.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("onboarding.tasks", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            rows = body.get("tasks")
            projected = []
            for row in rows if isinstance(rows, list) else []:
                if not isinstance(row, dict) or len(projected) >= 32:
                    continue
                projected.append({
                    "id": row.get("id") if isinstance(row.get("id"), str) else "",
                    "title": row.get("title")
                    if isinstance(row.get("title"), str) else "",
                })
            return {"tasks": projected}
        if request["op"] == "onboarding_variants":
            # Read the onboarding variant names, once. Path-only GET (probed
            # Dec 2, 2026): `{variants:[...]}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("onboarding.variants", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            variants = body.get("variants")
            variants = [item for item in variants if isinstance(item, str)][:64] \
                if isinstance(variants, list) else []
            return {"variants": variants, "variant_count": len(variants)}
        if request["op"] == "chat_themes":
            # Read the selected chat theme and the theme order, once.
            # Path-only GET (probed Dec 2, 2026): `{selected_theme_id,
            # order:[...], options:{id:{colors...}}}`; colors stay behind.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("chat.themes", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            order = body.get("order")
            order = [item for item in order if isinstance(item, str)][:64] \
                if isinstance(order, list) else []
            return {
                "selected_theme_id": body.get("selected_theme_id")
                if isinstance(body.get("selected_theme_id"), str) else "",
                "order": order,
            }
        if request["op"] == "onboarding_complete":
            # Finish onboarding, once. Probed live Dec 2, 2026: `POST
            # /onboarding/complete` with `{}` → `{ok:true,
            # completed_at:"2026-12-02T15:49:05Z", entry_context_accepted:true,
            # entry_context_status:"not_requested"}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "onboarding.complete", body={}, timeout=30)
            body = payload if isinstance(payload, dict) else {}
            return {
                "ok": body.get("ok") is True,
                "completed_at": body.get("completed_at")
                if isinstance(body.get("completed_at"), str) else "",
            }
        if request["op"] in ("ideas_reset", "onboarding_reset",
                             "memory_consolidate", "memory_reindex"):
            # Four authorized writes, each one POST with an empty JSON body,
            # probed live Dec 2, 2026: ideas.reset `{ok:true,
            # ideas_deleted:362, feeds_deleted:1, ...}`; onboarding.reset
            # `{ok:true}`; both memory routes `{accepted:false,
            # status:"internalized", summary:"… self-improvement
            # maintenance"}`.
            route = {"ideas_reset": "api.ideas.reset",
                     "onboarding_reset": "onboarding.reset",
                     "memory_consolidate": "memory.consolidate",
                     "memory_reindex": "memory.reindex"}[request["op"]]
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(route, body={}, timeout=60)
            body = payload if isinstance(payload, dict) else {}
            projected = {"ok": body.get("ok") is True}
            for key in ("accepted", "status", "summary", "ideas_deleted",
                        "feeds_deleted"):
                value = body.get(key)
                if isinstance(value, bool):
                    projected[key] = value
                elif isinstance(value, int) and not isinstance(value, bool):
                    projected[key] = value
                elif isinstance(value, str):
                    projected[key] = value[:160]
            return projected
        if request["op"] == "system_read":
            # The desktop/agent-VM GETs that answer this account: one
            # whitelisted route per press, projected to top-level scalars.
            # Probed live Dec 2, 2026 (each answered 200).
            route = request.get("route")
            if route not in SYSTEM_READ_ROUTES:
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(route, timeout=20)
            body = payload if isinstance(payload, dict) else {}
            inner = body.get("result")
            if isinstance(inner, dict):
                body = inner
            fields = []
            for key in sorted(body):
                value = body[key]
                if isinstance(value, bool):
                    fields.append({"key": str(key)[:64], "value": "true" if value else "false"})
                elif isinstance(value, (int, float)) and not isinstance(value, bool):
                    fields.append({"key": str(key)[:64], "value": str(value)[:160]})
                elif isinstance(value, str):
                    fields.append({"key": str(key)[:64], "value": value[:160]})
                if len(fields) >= 12:
                    break
            return {"route": route, "fields": fields}
        if request["op"] == "chat_theme_set":
            # Change the chat theme, once. Body and answer probed Dec 2,
            # 2026: `{theme_id:"default"}` → `{result:"ok",
            # selected_theme_id:"default"}`; a body without the field is
            # refused 400 "missing field `theme_id`".
            theme_id = request.get("theme_id")
            if (not isinstance(theme_id, str) or not 1 <= len(theme_id) <= 64
                    or any(ch not in "abcdefghijklmnopqrstuvwxyz0123456789_-"
                           for ch in theme_id)):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "chat.themes.set", body={"theme_id": theme_id}, timeout=20)
            body = payload if isinstance(payload, dict) else {}
            return {"selected_theme_id": body.get("selected_theme_id")
                    if isinstance(body.get("selected_theme_id"), str)
                    else theme_id}
        if request["op"] == "invite_badge_seen":
            # Mark the invite badge seen at one version, once. Probed Dec 2,
            # 2026: `{badge_version:0}` → `{seen_badge_version:0}`; the only
            # field is `badge_version`.
            version = request.get("badge_version")
            if (not isinstance(version, int) or isinstance(version, bool)
                    or not 0 <= version <= 1_000_000):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "invite.badge.seen", body={"badge_version": version},
                    timeout=20)
            body = payload if isinstance(payload, dict) else {}
            seen = body.get("seen_badge_version")
            return {"seen_badge_version": seen
                    if isinstance(seen, int) and not isinstance(seen, bool)
                    else version}
        if request["op"] == "product_training_set":
            # Set the training preference, once. Probed Dec 2, 2026:
            # `{training_enabled:false}` → `{result:"ok", training_enabled:
            # false, training_objection:{...}}`; a body without the field is
            # refused 400 "missing field `training_enabled`".
            enabled = request.get("training_enabled")
            if not isinstance(enabled, bool):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "product_improvements.set",
                    body={"training_enabled": enabled}, timeout=20)
            body = payload if isinstance(payload, dict) else {}
            return {"training_enabled": body.get("training_enabled") is True}
        if request["op"] == "chat_unread":
            # Read the unread counter, once. Path-only GET (probed Dec 2,
            # 2026): `{seen_at_ms, thread_id, unread_count}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("chat.unread_count", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            count = body.get("unread_count")
            return {
                "thread_id": body.get("thread_id")
                if isinstance(body.get("thread_id"), str) else "",
                "unread_count": count
                if isinstance(count, int) and not isinstance(count, bool) else 0,
                "seen_at_ms": body.get("seen_at_ms")
                if isinstance(body.get("seen_at_ms"), int)
                and not isinstance(body.get("seen_at_ms"), bool) else None,
            }
        if request["op"] == "channels_status":
            # Read the channel inventory, once. Path-only GET (probed Dec 2,
            # 2026): two rows with `provider`, `status`, `linked`,
            # `enabled`, `running`, `next_action`, `supports` and
            # `token_configured`; the raw payload does not travel.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("channels.status", timeout=20)
            rows = payload.get("channels") if isinstance(payload, dict) else None
            projected = []
            for row in rows if isinstance(rows, list) else []:
                if not isinstance(row, dict) or len(projected) >= 32:
                    continue
                supports = row.get("supports")
                projected.append({
                    "provider": row.get("provider")
                    if isinstance(row.get("provider"), str) else "",
                    "status": row.get("status")
                    if isinstance(row.get("status"), str) else "",
                    "linked": row.get("linked") is True,
                    "enabled": row.get("enabled") is True,
                    "running": row.get("running") is True,
                    "next_action": row.get("next_action")
                    if isinstance(row.get("next_action"), str) else "",
                    "token_configured": row.get("token_configured") is True,
                    "supports": [item for item in supports
                                 if isinstance(item, str)][:8]
                    if isinstance(supports, list) else [],
                })
            return {"channels": projected}
        if request["op"] == "billing":
            # Read the account's own payment-method inventory, once. The
            # route answers `{result: {payment_methods: [...]}}` (probe Dec
            # 2, 2026), and the generic scalar projection drops that nested
            # list, so this read names the rows instead of painting nothing.
            # Changing a plan or a card is `wallet.set`, whose body is
            # recorded nowhere; nothing here writes.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("wallet.get", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            inner = body.get("result")
            if isinstance(inner, dict):
                body = inner
            rows = body.get("payment_methods")
            projected = []
            for row in rows if isinstance(rows, list) else []:
                if not isinstance(row, dict) or len(projected) >= 12:
                    continue
                kinds = row.get("supported_credentials")
                projected.append({
                    "name": (content_text(row.get("display_name"))
                             or content_text(row.get("payment_method"))
                             or "")[:80],
                    "method": (content_text(row.get("payment_method")) or "")[:40],
                    "credentials": [item[:40] for item in kinds
                                    if isinstance(item, str)][:6]
                    if isinstance(kinds, list) else [],
                })
            return {"payment_methods": projected}
        if request["op"] == "invite_badge":
            # Read the invite badge, once. Path-only GET (probed Dec 2,
            # 2026): `{has_unseen_invite_redemptions, badge_version,
            # seen_badge_version}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("invite.badge.get", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            return {
                "has_unseen_invite_redemptions":
                body.get("has_unseen_invite_redemptions") is True,
                "badge_version": body.get("badge_version")
                if isinstance(body.get("badge_version"), int)
                and not isinstance(body.get("badge_version"), bool) else 0,
                "seen_badge_version": body.get("seen_badge_version")
                if isinstance(body.get("seen_badge_version"), int)
                and not isinstance(body.get("seen_badge_version"), bool) else 0,
            }
        if request["op"] == "peers_status":
            # Read the Connections availability, once. Path-only GET
            # (15.1 registry; probed Dec 6, 2026: 200 with
            # availability "disabled" on this seat). The listing reads
            # answer 503 while it is disabled, so this is the only
            # Connections read the client makes.
            with self.client._gateway(self.config) as gateway:
                body = gateway.call_json("peers.status", timeout=20)
            body = body if isinstance(body, dict) else {}
            features = body.get("features")
            features = features if isinstance(features, dict) else {}
            presets = body.get("presets")
            presets = presets if isinstance(presets, list) else []
            allowed = body.get("allowed_operations")
            allowed = allowed if isinstance(allowed, list) else []
            invite_presets = body.get("invite_presets")
            invite_presets = invite_presets if isinstance(invite_presets, list) else []

            def projected_preset(row):
                row = row if isinstance(row, dict) else {}
                caps = row.get("capabilities")
                caps = caps if isinstance(caps, list) else []
                names = [cap.get("name") for cap in caps if isinstance(cap, dict)]
                return {
                    "id": (content_text(row.get("id")) or "")[:40],
                    "capabilities": [name[:40] for name in names
                                     if isinstance(name, str)][:12],
                }

            return {
                "supported": body.get("supported") is True,
                "availability": (content_text(body.get("availability")) or "")[:32],
                "allowed_operations": [item[:64] for item in allowed
                                       if isinstance(item, str)][:16],
                "features": {str(key)[:40]: value is True
                             for key, value in list(features.items())[:20]},
                "presets": [projected_preset(row) for row in presets][:8],
                "invite_presets": [item[:40] for item in invite_presets
                                   if isinstance(item, str)][:8],
                "chat_pairing": body.get("chat_pairing") is True,
                "invite_open": body.get("invite_open") is True,
                "invite_inbox": body.get("invite_inbox") is True,
                "invite_decline": body.get("invite_decline") is True,
            }
        if request["op"] == "shared_agents":
            # Read the Shared Agents catalog, once. Two path-only GETs from
            # the pinned route table (16.0 registry: `/shared-agents/capabilities`
            # then `/shared-agents`), in the order the Mac client reads them:
            # the capability answer gates the listing, and a 404 there means
            # the service has no Shared Agents surface for this account.
            with self.client._gateway(self.config) as gateway:
                try:
                    answer = gateway.call_json(
                        "shared_agents.capabilities", timeout=20)
                except Exception as exc:
                    if getattr(exc, "status", None) == 404:
                        return {"supported": False, "version": 0,
                                "features": [], "agents": []}
                    raise
                body = answer if isinstance(answer, dict) else {}
                version = body.get("version")
                version = version if isinstance(version, int) and not isinstance(
                    version, bool) else 0
                features = body.get("features")
                features = features if isinstance(features, list) else []
                supported = body.get("supported") is True
                if not supported:
                    return {"supported": False, "version": version,
                            "features": [name[:40] for name in features
                                         if isinstance(name, str)][:16],
                            "agents": []}
                listing = gateway.call_json("shared_agents.list", timeout=20)

            def projected_agent(row):
                row = row if isinstance(row, dict) else {}
                presentation = row.get("presentation")
                presentation = presentation if isinstance(presentation, dict) else {}
                identifier = content_text(row.get("shared_agent_id"))
                name = content_text(row.get("display_name"))
                if identifier is None or name is None:
                    return None
                avatar = presentation.get("avatar_source")
                accent = presentation.get("accent_color")
                created = row.get("created_at_ms")
                created = created if isinstance(created, int) and not isinstance(
                    created, bool) and created >= 0 else 0
                return {
                    "id": identifier[:64],
                    "name": name[:120],
                    "description": (content_text(row.get("description")) or "")[:600],
                    "state": "archived" if row.get("state") == "archived"
                             else "running",
                    "avatar": "owner_identity" if avatar != "none" else "none",
                    "accent": accent[:24] if isinstance(accent, str) else "blue",
                    "created_at_ms": created,
                }

            rows = listing.get("shared_agents") if isinstance(listing, dict) else None
            rows = rows if isinstance(rows, list) else []
            agents = []
            for row in rows:
                projected = projected_agent(row)
                if projected is not None:
                    agents.append(projected)
                if len(agents) >= 25:
                    break
            return {"supported": True, "version": version,
                    "features": [name[:40] for name in features
                                 if isinstance(name, str)][:16],
                    "agents": agents}
        if request["op"] == "shared_agent_definition":
            # Read one shared agent's definition, once: its instructions and
            # the exact scope it can reach (16.0 registry: GET
            # `/shared-agents/{shared_agent_id}/definition`). The id comes from
            # the listing row, so it is validated before it reaches a path.
            identifier = request.get("shared_agent_id")
            if (not isinstance(identifier, str)
                    or re.fullmatch(r"[A-Za-z0-9_-]{1,64}", identifier) is None):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "shared_agents.definition",
                    body={"shared_agent_id": identifier}, timeout=20)
            body = answer if isinstance(answer, dict) else {}
            inner = body.get("shared_agent")
            if isinstance(inner, dict):
                body = inner
            scope = []
            rows = body.get("scope_items")
            for row in rows if isinstance(rows, list) else []:
                row = row if isinstance(row, dict) else {}
                # The Mac client's validator requires all five: an item that
                # cannot name what it is and where it points is not shown.
                present = [content_text(row.get(key)) for key in
                           ("scope_item_id", "kind", "mode", "resource_id",
                            "display_name")]
                if any(value is None for value in present):
                    continue
                kind, mode, name = present[1], present[2], present[4]
                scope.append({
                    "kind": kind[:40],
                    "mode": mode[:40],
                    "name": name[:160],
                    "summary": (content_text(row.get("summary")) or "")[:400],
                })
                if len(scope) >= 50:
                    break
            capabilities = body.get("capability_descriptors")
            instructions = body.get("instructions")
            return {
                "shared_agent_id": identifier,
                "instructions": (instructions[:4000]
                                 if isinstance(instructions, str) else ""),
                "scope": scope,
                "capability_count": len(capabilities)
                if isinstance(capabilities, list) else 0,
            }
        if request["op"] == "meeting_transcript":
            # One conversation's meeting transcript, once (16.0 registry:
            # GET /api/meetings/{chat_id}/transcript). The line shape is the
            # Mac client's own validator: cursor, kind, speaker, and text for
            # speech; `at_s` is the recording offset, when the service sent one.
            chat_id = request.get("chat_id")
            if (not isinstance(chat_id, str)
                    or re.fullmatch(r"[A-Za-z0-9_-]{1,128}", chat_id) is None):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                try:
                    answer = gateway.call_json(
                        "meetings.transcript", body={"chat_id": chat_id}, timeout=20)
                except Exception as exc:
                    # The Mac client reads 404 as "this conversation has no
                    # transcript", not as a failure.
                    if getattr(exc, "status", None) == 404:
                        return {"status": "none", "next_cursor": 0, "lines": []}
                    raise
            body = answer if isinstance(answer, dict) else {}
            lines = []
            rows = body.get("lines")
            for row in rows if isinstance(rows, list) else []:
                row = row if isinstance(row, dict) else {}
                cursor = row.get("cursor")
                kind = row.get("kind")
                speaker = content_text(row.get("speaker"))
                if (not isinstance(cursor, int) or isinstance(cursor, bool)
                        or kind not in ("speech", "joined", "left")
                        or speaker is None):
                    continue
                line = {"cursor": cursor, "kind": kind, "speaker": speaker[:120]}
                text = row.get("text")
                if kind == "speech":
                    if not isinstance(text, str) or not text.strip():
                        continue
                    line["text"] = text[:4000]
                at_s = row.get("at_s")
                if isinstance(at_s, (int, float)) and not isinstance(at_s, bool):
                    line["at_s"] = at_s
                lines.append(line)
                if len(lines) >= 200:
                    break
            next_cursor = body.get("next_cursor")
            next_cursor = next_cursor if isinstance(next_cursor, int) and not isinstance(
                next_cursor, bool) else 0
            status = body.get("status")
            return {"status": (content_text(status) or "")[:40],
                    "next_cursor": next_cursor, "lines": lines[:200]}
        if request["op"] == "games_host_status":
            # The games host's availability, once (16.0 registry:
            # GET /api/game/host/status). The Mac client treats 404 as
            # "unavailable" rather than an error, and the host token it may
            # carry never leaves this process.
            with self.client._gateway(self.config) as gateway:
                try:
                    answer = gateway.call_json("muse_games.host_status", timeout=20)
                except Exception as exc:
                    if getattr(exc, "status", None) == 404:
                        return {"state": "unavailable"}
                    raise
            body = answer if isinstance(answer, dict) else {}
            state = body.get("state")
            if state not in ("ready", "starting", "unavailable"):
                state = "starting" if isinstance(body.get("token"), str) else "unavailable"
            return {"state": state}
        if request["op"] == "shared_agent_shares":
            # One shared agent's shares, once (16.0 registry: GET
            # `/shared-agents/{shared_agent_id}/shares`). Read-only: the
            # create/revoke writes stay on the service until this client can
            # show the scope a share would grant. The shareid is the service's
            # own handle; states are the Mac validator's three words.
            identifier = request.get("shared_agent_id")
            if (not isinstance(identifier, str)
                    or re.fullmatch(r"[A-Za-z0-9_-]{1,64}", identifier) is None):
                raise BridgeFailure("invalid_request")
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "shared_agents.shares.list",
                    body={"shared_agent_id": identifier}, timeout=20)
            body = answer if isinstance(answer, dict) else {}
            shares = []
            rows = body.get("shares")
            for row in rows if isinstance(rows, list) else []:
                row = row if isinstance(row, dict) else {}
                share_id = content_text(row.get("share_id"))
                state = row.get("state")
                created = row.get("created_at_ms")
                if (share_id is None
                        or state not in ("pending", "active", "revoked")
                        or not isinstance(created, int) or isinstance(created, bool)):
                    continue
                shares.append({"id": share_id[:64], "state": state,
                               "created_at_ms": created})
                if len(shares) >= 100:
                    break
            can_create = body.get("can_create_share")
            return {
                "shared_agent_id": identifier,
                "definition_locked": body.get("definition_locked") is True,
                "can_create_share": can_create if isinstance(can_create, bool) else None,
                "has_more": body.get("has_more") is True,
                "shares": shares,
            }
        if request["op"] == "product_improvements":
            # Read the product-improvement preference, once. Path-only GET
            # (probed Dec 2, 2026): `{training_enabled, training_objection:
            # {status, objected_at_ms}}`.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "product_improvements.get", timeout=20)
            body = payload if isinstance(payload, dict) else {}
            objection = body.get("training_objection")
            objection = objection if isinstance(objection, dict) else {}
            return {
                "training_enabled": body.get("training_enabled") is True,
                "objection_status": objection.get("status")
                if isinstance(objection.get("status"), str) else "",
                "objected_at_ms": objection.get("objected_at_ms")
                if isinstance(objection.get("objected_at_ms"), int)
                and not isinstance(objection.get("objected_at_ms"), bool) else None,
            }
        if request["op"] == "space_share_fix":
            # Repair one space's published share, once. The route is a
            # path-only POST (probed Dec 2, 2026: an unknown slug answered
            # 404 "space has no share to fix; share it first with POST
            # /spaces/share/{slug}"), so the slug is the whole request.
            # Acceptance is the call not failing; the listing read again
            # after it is what shows the repaired row.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "spaces.share.fix",
                    path_params={"slug": request["slug"]},
                    timeout=20,
                )
            return {"slug": request["slug"], "accepted": True}
        if request["op"] == "space_cvm_render":
            # Render one space's runtime page, once, read-only. The route
            # is a binary GET (probed live Dec 2, 2026): a real slug
            # answered HTML bytes (417554 and 107935 bytes for the two
            # TypeScript/static spaces), and an unknown slug was refused
            # 404 "space source directory was not found". The body is
            # bounded by the same preview cap the HTML export uses.
            with self.client._gateway(self.config) as gateway:
                raw = gateway.request(
                    "spaces.cvm.render",
                    path_params={"slug": request["slug"]},
                    timeout=25,
                )
            if not isinstance(raw, (bytes, bytearray)):
                raise BridgeFailure("protocol_error")
            return _space_export_answer(request["slug"], bytes(raw))
        if request["op"] == "space_share_review":
            # Read one space's content review and disclosure flags, once.
            # The route is a path-only GET (probed live Dec 2, 2026): a
            # real slug answered a review with `status`, counts and an
            # empty `findings`, and an unknown slug was refused 404
            # "space source directory was not found". Only the visible
            # fields travel; a finding is counted, never copied raw.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "spaces.share.review",
                    path_params={"slug": request["slug"]},
                    timeout=20,
                )
            body = payload.get("result") if isinstance(payload, dict) else None
            if not isinstance(body, dict):
                body = payload if isinstance(payload, dict) else {}
            review = body.get("review") if isinstance(body.get("review"), dict) else {}
            disclosure = body.get("disclosure") if isinstance(body.get("disclosure"), dict) else {}
            findings = review.get("findings")
            return {
                "slug": review.get("slug") if isinstance(review.get("slug"), str)
                else request["slug"],
                "status": review.get("status")
                if isinstance(review.get("status"), str) else "",
                "checked_files": review.get("checked_files")
                if isinstance(review.get("checked_files"), int)
                and not isinstance(review.get("checked_files"), bool) else 0,
                "scanned_bytes": review.get("scanned_bytes")
                if isinstance(review.get("scanned_bytes"), int)
                and not isinstance(review.get("scanned_bytes"), bool) else 0,
                "reviewed_at": review.get("reviewed_at")
                if isinstance(review.get("reviewed_at"), str) else None,
                "findings_count": len(findings) if isinstance(findings, list) else 0,
                "contains_personal_information":
                disclosure.get("contains_personal_information") is True,
                "contains_chat_history": disclosure.get("contains_chat_history") is True,
                "contains_user_shared_media":
                disclosure.get("contains_user_shared_media") is True,
                "contains_secrets_or_credentials":
                disclosure.get("contains_secrets_or_credentials") is True,
            }
        if request["op"] == "custom_connector_delete":
            # Remove one custom connector, once. Probes (Dec 2, 2026): the
            # body requires `name` (an unknown field alone answered
            # "missing field `name`"), an extra field beside a name is
            # ignored, and a non-`custom.` or missing name is refused
            # before anything changes ("must start with `custom.`", then
            # "does not exist"). So the body is the name the custom list
            # published and nothing else.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "custom_connectors.delete",
                    body={"name": request["name"]},
                )
            return {"name": request["name"], "accepted": True}
        if request["op"] == "connector_disconnect":
            # Disconnect one connector, once. A probe (Dec 2, 2026) showed
            # the route wants a JSON body (no body: "requires
            # Content-Type: application/json") and whose only field is the
            # optional `session_id` (an unknown field was refused with
            # "expected `session_id`"); an empty body with an unknown id
            # answered 404 "unknown connector", before anything changed.
            # So `{}` is the whole request besides the path id.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "connectors.disconnect",
                    path_params={"id": request["connector_id"]},
                    body={},
                )
            return {"connector_id": request["connector_id"], "accepted": True}
        if request["op"] == "space_save":
            # A write on the shared gateway: save one space once. The
            # route is a path-only POST (`spaces.save`); a probe with a
            # missing slug answered 404 "shared artifact not found", so
            # the route takes no body and this sends none. Acceptance is
            # the call not failing; the re-read says whether the saved
            # row appears.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "spaces.save",
                    path_params={"slug": request["slug"]},
                )
            return {"slug": request["slug"], "accepted": True}
        if request["op"] == "space_saved_delete":
            # A write on the shared gateway: delete one *saved* space
            # once. The recorded route is the DELETE whose query is part
            # of the template (`/spaces/v2/{slug}?source=saved_space`),
            # so only the slug travels: sending source again was refused
            # with "duplicate field `source`" (probe Dec 2, 2026).
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "spaces.saved.delete",
                    path_params={"slug": request["slug"]},
                )
            return {"slug": request["slug"], "accepted": True}
        if request["op"] == "space_share":
            # One press publishes or continues the disclosure
            # round-trip, never retried here. The body is the
            # live-probed shape: the web's dialog calls
            # spaces.share with {slug, share_type,
            # require_disclosure_confirmation} first and re-calls
            # with {disclosure_confirmation} on Publish; the
            # service named the expected "cloudflare" share_type
            # itself on a wrong value. The answer carries the
            # published link or the disclosure the reader must
            # accept; a publish the service cannot serve (no
            # built source on the space) fails here, and the row
            # says so instead of claiming a link.
            _ensure_spaces_share_route()
            body = {"share_type": request["share_type"],
                    "require_disclosure_confirmation": True}
            if request.get("disclosure_confirmation") is not None:
                body["disclosure_confirmation"] = request[
                    "disclosure_confirmation"]
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "spaces.share",
                    body=body,
                    path_params={"slug": request["slug"]},
                    timeout=20,
                )
            return _space_share_answer(answer, request["slug"])
        if request["op"] == "space_export":
            # A read: the space's own HTML export, for an in-app
            # preview. The route is recorded as a binary GET, so
            # it is taken through the gateway's raw request --
            # call_json would refuse the non-JSON body. What
            # crosses back is bounded by _space_export_answer:
            # an oversized export reports its size and its
            # truncation instead of breaking the frame it
            # travels in. The probe line records the size and
            # shape only, never the content.
            with self.client._gateway(self.config) as gateway:
                raw = gateway.request(
                    "spaces.export_html",
                    path_params={"slug": request["slug"]}, timeout=25)
            answer = _space_export_answer(request["slug"], raw)
            timing_log(request.get("config_dir"),
                       "export-probe size:%d format:%s truncated:%s"
                       % (answer["size"], answer["format"],
                          answer["truncated"]))
            return answer
        if request["op"] == "memory_search":
            # A read on the reader's own words, through the service's own
            # memory search. Nothing here writes; no recorded memory route
            # edits or forgets an entry, so this cannot change what the
            # agent remembers.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "memory.search", body={"query": request["query"]}, timeout=25)
            return memory_hits(payload)
        if request["op"] == "memory_get":
            # A read of one passage, addressed by the `memory_uri` a hit
            # published. A not-found answer projects as such; it is the
            # service's statement about state, not a transport failure.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "memory.get", body={"memory_uri": request["memory_uri"]},
                    timeout=25)
            return memory_entry(payload)
        if request["op"] == "credentials_catalog":
            # A read of the account's saved-login catalog (M2, Nov 30, 2026).
            # The route is recorded in the 14.1 registry: GET
            # /v1/credentials/catalog, service authd, noiseOnly. Reading is
            # never consent: nothing here captures, registers or deletes.
            # The projection (`credential_catalog_rows`) withholds every
            # secret-like field and counts the rest, so a shape change
            # surfaces as a number instead of a leak.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("credentials.catalog", timeout=20)
            return credential_catalog_rows(payload)
        if request["op"] == "credentials_list":
            # The same read surface through the list route (GET
            # /v1/credentials/list): the catalog and the list answer the
            # same projection and the same withholding rule.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("credentials.list", timeout=20)
            return credential_catalog_rows(payload)
        if request["op"] == "connectors_list":
            # A read of the service's connector marketplace (M4, Nov 30,
            # 2026). The 14.1 shipped consumer calls connectors.list with
            # {surface, capabilities}; the capabilities value it ships is
            # the literal "credential_forms_v1". The surface is the
            # caller's own token (validated above), and when none is given
            # only the recorded capabilities half rides, so a refusal stays
            # the service's and is surfaced as itself. The P7 blocker
            # answer (500 internal_error) is precisely the refusal pattern
            # this read exists to re-probe; nothing connector-shaped is
            # built until it answers.
            body = {"capabilities": "credential_forms_v1"}
            if request.get("surface") is not None:
                body["surface"] = request["surface"]
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("connectors.list", body=body,
                                            timeout=20)
            return connectors_rows(payload)
        if request["op"] == "connectors_get":
            # A read of one connector by the id a list row published
            # (GET /connectors/{id}). Identity, never consent.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "connectors.get",
                    path_params={"id": request["connector_id"]}, timeout=20)
            return connectors_rows(payload)
        if request["op"] == "ideas":
            # Read-only: the idea cards the service recorded a list route
            # for. Executing or rating a card is a write and stays out of
            # this client until it gets its own explicit press.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("api.idea-cards.list", timeout=20)
            _probe_ideas_shapes(request.get("config_dir"), payload)
            return ideas_rows(payload)
        if request["op"] == "goals":
            # Read-only: the account's goals as the recorded list route
            # reports them. Editing or deleting a goal is a write and is
            # not offered here.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("goals.list", timeout=20)
            return listing_rows(payload, ("goals", "items", "results", "data"))
        if request["op"] == "feed_unit_delete":
            # A write on the shared gateway: one deletion, never
            # retried here. The route is a path-only DELETE, the
            # same evidence class as the goal deletion. Whether
            # the unit is gone afterwards is proven by re-reading
            # the feed listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.unit.delete",
                    path_params={"unit_id": request["unit_id"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            deleted = answer.get("deleted")
            return {"unit_id": request["unit_id"], "accepted": True,
                    "deleted": deleted if isinstance(deleted, bool) else None}
        if request["op"] == "artifact_pin":
            # A write on the shared gateway: one pin-state change,
            # never retried here. The body is the live-probed shape
            # (Nov 18, 2026): {artifact_ref, pinned}, verified pin
            # and unpin with the state re-read from the listing
            # both ways. Whether the row now shows the state is
            # proven by re-reading the Library, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "artifacts.pin",
                    body={"artifact_ref": request["artifact_ref"],
                          "pinned": request["pinned"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"artifact_ref": request["artifact_ref"],
                    "accepted": True, "pinned": request["pinned"]}
        if request["op"] == "file_delete":
            # A write on the shared gateway: one deletion, never
            # retried here. The body is the live-probed shape (Nov
            # 18, 2026): {path, recursive:false}, verified by
            # writing a scratch file, deleting it, and reading a
            # 404 on the stat after. Whether the row is gone is
            # proven by re-reading the Library, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "fs.delete",
                    body={"path": request["path"], "recursive": False},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"path": request["path"], "accepted": True}
        if request["op"] == "goal_delete":
            # A write on the shared gateway: one deletion, never
            # retried here. The route is a path-only DELETE, the
            # same shape as the schedule deletion. Whether the goal
            # is gone afterwards is proven by re-reading the goals
            # listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "goals.delete",
                    path_params={"id": request["goal_id"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            deleted = answer.get("deleted")
            return {"goal_id": request["goal_id"], "accepted": True,
                    "deleted": deleted if isinstance(deleted, bool) else None}
        if request["op"] == "idea_engagement":
            # A write on the shared gateway: one "More like this",
            # never retried here. The body is the live-probed shape
            # (Nov 18, 2026): {event_type: feedback_up}, the
            # engagement enum's own positive literal. Whether the
            # idea now ranks higher is the service's business, never
            # this answer's.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "api.ideas.engagement",
                    path_params={"id": request["id"]},
                    body={"event_type": "feedback_up"},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"id": request["id"], "accepted": True}
        if request["op"] == "idea_feedback":
            # A write on the shared gateway: one "Not interested",
            # never retried here. The body is the live-probed shape
            # (Nov 18, 2026): {feedback: feedback_down}, which
            # dismisses the card. Whether the card is gone is proven
            # by re-reading the ideas listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "api.ideas.feedback",
                    path_params={"id": request["id"]},
                    body={"feedback": "feedback_down"},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"id": request["id"], "accepted": True}
        if request["op"] == "goal_rename":
            # A write on the shared gateway: one rename, never
            # retried here. The body is the live-probed shape (Nov
            # 18, 2026): PATCH /goals/{id} {title}, verified rename
            # and restore on a scratch goal deleted after. Whether
            # the row shows the new title is proven by re-reading
            # the goals listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "goals.update",
                    path_params={"id": request["goal_id"]},
                    body={"title": request["title"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"goal_id": request["goal_id"], "accepted": True,
                    "title": request["title"]}
        if request["op"] == "goal_set_complete":
            # A write on the shared gateway: one status flip, never
            # retried here. The body is the live-probed shape (Nov
            # 18, 2026): PATCH /goals/{id} {status:
            # completed|active}, verified both ways on a scratch
            # goal deleted after. Whether the row shows the state is
            # proven by re-reading the goals listing.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "goals.update",
                    path_params={"id": request["goal_id"]},
                    body={"status": ("completed" if request["completed"]
                                     else "active")},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"goal_id": request["goal_id"], "accepted": True,
                    "completed": request["completed"]}
        if request["op"] == "goal_get":
            # Read-only: one goals.get for the detail view. The id
            # is the service's own, taken from the goals listing.
            # The answer is the shaped detail (goal, updates,
            # associations), never the raw payload.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "goals.get",
                    path_params={"id": request["goal_id"]},
                )
            return _goal_detail_answer(payload)
        if request["op"] == "goal_add_subgoal":
            # A write on the shared gateway: one subgoal creation,
            # never retried here. The body is the live-probed shape
            # (Nov 18, 2026): POST /goals with {title, summary,
            # description, emoji, parent_goal_id}, verified on a
            # scratch parent and child that were both deleted after.
            # The creation route postdates the pinned table, so it
            # is registered (not guessed) before the call. Whether
            # the child exists is proven by re-reading the goals
            # listing, not by this answer.
            _ensure_goals_create_route()
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "goals.create",
                    body={"title": request["title"],
                          "summary": request["summary"],
                          "description": request["description"],
                          "emoji": request["emoji"],
                          "parent_goal_id": request["parent_goal_id"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            goal_id = answer.get("goal_id")
            if not isinstance(goal_id, str) or not goal_id:
                raise BridgeFailure("protocol_error")
            return {"goal_id": goal_id,
                    "parent_goal_id": request["parent_goal_id"],
                    "accepted": True}
        if request["op"] == "goal_create":
            # A write on the shared gateway: one top-level goal,
            # never retried here. Same live-probed shape as the
            # subgoal creation (Nov 18, 2026) minus the parent link,
            # verified on a scratch goal deleted after. Registered,
            # not guessed, like its sibling above.
            _ensure_goals_create_route()
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "goals.create",
                    body={"title": request["title"],
                          "summary": request["summary"],
                          "description": request["description"],
                          "emoji": request["emoji"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            goal_id = answer.get("goal_id")
            if not isinstance(goal_id, str) or not goal_id:
                raise BridgeFailure("protocol_error")
            return {"goal_id": goal_id, "accepted": True}
        if request["op"] == "goals_tracking":
            # Read-only: the assistant-tracking goals for the web's
            # Tracking section. The source filter is the recorded
            # consumer's own shape (goals.list {source}), verified
            # live (Nov 18, 2026): 45 tracking rows against 1 user
            # goal. Projected like the main listing.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "goals.list", body={"source": "assistant_tracking"},
                    timeout=20,
                )
            return listing_rows(payload, ("goals", "items", "results", "data"))
        if request["op"] == "idea_detail":
            # Read-only: one idea card's detail for the dialog's
            # "What's included" and "How it works" sections. The id
            # is the service's own, taken from the ideas listing.
            # The answer is the shaped detail (content, items),
            # never the raw payload.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "api.idea-cards.detail",
                    path_params={"ideaCardId": request["idea_id"]},
                )
            return _idea_detail_answer(payload)
        if request["op"] == "feed_prompt_update":
            # A write on the shared gateway: one prompt replacement,
            # never retried here. The body is the live-probed shape
            # (Nov 18, 2026): PATCH /api/feed/prompt {prompt},
            # verified change and restore with the prompt re-read
            # both ways. Whether the card shows the new words is
            # proven by re-reading the feed, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.prompt.update",
                    body={"prompt": request["prompt"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"accepted": True}
        if request["op"] == "mark_seen":
            # A write on the shared gateway: mark one conversation
            # read, once, in the recorded consumer's own shape --
            # the thread id as a path param and no body. The
            # answer's shape is not recorded, so acceptance is the
            # call not failing; whether the thread now reads as
            # seen is proven by re-reading the sessions listing.
            with self.client._gateway(self.config) as gateway:
                gateway.call_json(
                    "chat.mark_seen",
                    path_params={"thread_id": request["thread_id"]},
                )
            return {"thread_id": request["thread_id"], "accepted": True}
        if request["op"] == "idea_execute":
            # A write on the shared gateway: one execution, never
            # retried here -- a retry could start the card's work
            # twice. The body is the recorded consumer's own. What
            # the execution becomes (a run, a chat) is the service's
            # side to show; this answer claims only acceptance plus
            # the session id when the answer itself carries one.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "api.idea-cards.execute",
                    path_params={"ideaCardId": request["idea_id"]},
                    body={"ideaCardId": request["idea_id"], "mode": "full"},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"idea_id": request["idea_id"], "accepted": True,
                    "session_id": optional_text(answer.get("session_id"))}
        if request["op"] == "feed_react":
            # A write on the shared gateway: one reaction, never
            # retried here. The recorded consumer's body is exactly
            # {"reaction": <glyph>}; whether the unit now shows it
            # is proven by re-reading the feed, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.unit.reaction",
                    path_params={"unit_id": request["unit_id"]},
                    body={"reaction": request["reaction"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"unit_id": request["unit_id"], "accepted": True,
                    "reaction": request["reaction"]}
        if request["op"] == "feed_unit_tap":
            # A write on the shared gateway: one tap, never retried here.
            # The body is the contract the service's own validation named
            # (Dec 2, 2026): {"kind": <one of tap_image, tap_video,
            # tap_social_source, tap_link, tap_info>}. Whether the tap
            # registered is proven by the unit's own counters, not by
            # this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.unit.tap",
                    path_params={"unit_id": request["unit_id"]},
                    body={"kind": request["kind"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"unit_id": request["unit_id"], "accepted": True,
                    "kind": request["kind"]}
        if request["op"] == "feed_units_seen":
            # A write on the shared gateway: one seen marker for the ids
            # named, never retried here. `unit_ids` is the service's own
            # parameter (an empty body was refused with "provide at least
            # one unit id in `unit_ids` or `views`", Dec 2, 2026).
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.units.seen",
                    body={"unit_ids": list(request["unit_ids"])},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            updated = answer.get("updated")
            return {"unit_ids": list(request["unit_ids"]), "accepted": True,
                    "updated": updated if isinstance(updated, int) else None}
        if request["op"] == "feed_reorder":
            # A write on the shared gateway: one reorder, never retried
            # here. The body uses exactly the fields the service named.
            body = {"unit_id": request["unit_id"],
                    "position": request["position"]}
            if "prompt_id" in request:
                body["prompt_id"] = request["prompt_id"]
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json("feed.reorder", body=body)
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {"unit_id": request["unit_id"],
                    "position": request["position"], "accepted": True}
        if request["op"] == "feed_regenerate":
            # A write on the shared gateway: one generation request, never
            # retried here. The service accepted an empty body (Dec 2,
            # 2026) and answered {run_id, already_in_progress, queued,
            # prompt_enabled}; whether the run filled the feed is proven
            # by re-reading the listing, not by this answer.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json("feed.regenerate", body={})
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            run_id = answer.get("run_id")
            return {"accepted": True,
                    "run_id": run_id if isinstance(run_id, str) else None,
                    "already_in_progress": bool(answer.get("already_in_progress")),
                    "queued": bool(answer.get("queued"))}
        if request["op"] == "feed_prompts_delete":
            # A write on the shared gateway: one path-only DELETE, never
            # retried here. An unknown id answers 404 (observed Dec 2,
            # 2026), so this op cannot delete anything by mistake.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json(
                    "feed.prompts.delete",
                    path_params={"prompt_id": request["prompt_id"]},
                )
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            deleted = answer.get("deleted")
            return {"prompt_id": request["prompt_id"], "accepted": True,
                    "deleted": deleted if isinstance(deleted, bool) else None}
        if request["op"] == "feed":
            # Read-only: the feed units the recorded list route returns.
            # Reactions, reordering and regeneration are writes and stay
            # on the Muse side.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json("feed.list", timeout=20)
                prompt_info = _feed_prompt_info(gateway)
            _probe_feed_shapes(request.get("config_dir"), self.client,
                               self.config, payload)
            rows = feed_rows(payload)
            rows.update(prompt_info)
            return rows
        if request["op"] == "feed_search":
            # Read-only: the service's own search over the feed, one page of
            # at most 20 units. The query travels as the recorded route's
            # query string (`q`, optional `limit`), never in a body.
            query = request["q"].strip()
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "feed.search",
                    query={"q": query, "limit": 20},
                    timeout=20,
                )
            units = payload.get("units") if isinstance(payload, dict) else payload
            if not isinstance(units, list):
                raise BridgeFailure("protocol_error")
            if len(units) > 500:
                raise BridgeFailure("protocol_error")
            rows = []
            for unit in units:
                if not isinstance(unit, dict):
                    continue
                unit_id = required_text(unit.get("unit_id"))
                title = required_text(unit.get("title"))
                if not unit_id or not title:
                    continue
                rows.append({
                    "unit_id": unit_id[:256],
                    "title": title[:300],
                    "kicker": (content_text(unit.get("kicker")) or "")[:200],
                    "body_md": (content_text(unit.get("body_md")) or "")[:4000],
                    "category": (content_text(unit.get("category")) or "")[:120],
                    "emoji": (content_text(unit.get("emoji")) or "")[:16],
                    "edition_kind": (content_text(unit.get("edition_kind")) or "")[:40],
                    "edition_local_date": (
                        content_text(unit.get("edition_local_date")) or ""
                    )[:40],
                    "seen": unit.get("seen_at_ms") is not None,
                    "origin": (content_text(unit.get("origin")) or "")[:40],
                })
                if len(rows) >= 20:
                    break
            return {"query": query, "units": rows}
        if request["op"] == "feed_unit":
            # Read-only: one unit's detail, by the id the listing published.
            # The route takes the id as a path param and answers {unit: {...}};
            # the widget markup, icon and internal ids stay on the service.
            with self.client._gateway(self.config) as gateway:
                payload = gateway.call_json(
                    "feed.unit",
                    path_params={"unit_id": request["unit_id"]},
                    timeout=20,
                )
            unit = payload.get("unit") if isinstance(payload, dict) else None
            if not isinstance(unit, dict):
                raise BridgeFailure("protocol_error")
            attachment = unit.get("attachment")
            attachment_kind = (
                required_text(attachment.get("kind"))[:40]
                if isinstance(attachment, dict) else ""
            )
            attachment = attachment if isinstance(attachment, dict) else {}
            hero = optional_text(attachment.get("hero_image_url"))
            hero_url = hero[:2000] if hero and hero.startswith(
                ("https://", "http://")) else ""
            source_name = (content_text(attachment.get("social_source_name"))
                           or "")[:80]
            source_icon = optional_text(attachment.get("social_source_icon_url"))
            source_icon_url = source_icon[:2000] if source_icon and (
                source_icon.startswith(("https://", "http://"))) else ""
            position = unit.get("position")
            if not isinstance(position, int) or isinstance(position, bool):
                position = 0
            return {"unit": {
                "unit_id": (required_text(unit.get("unit_id")) or request["unit_id"])[:128],
                "title": (content_text(unit.get("title")) or "")[:300],
                "kicker": (content_text(unit.get("kicker")) or "")[:200],
                "body_md": (content_text(unit.get("body_md")) or "")[:4000],
                "category": (content_text(unit.get("category")) or "")[:120],
                "emoji": (content_text(unit.get("emoji")) or "")[:16],
                "edition_kind": (content_text(unit.get("edition_kind")) or "")[:40],
                "edition_local_date": (
                    content_text(unit.get("edition_local_date")) or ""
                )[:40],
                "position": position,
                "seen": unit.get("seen_at_ms") is not None,
                "origin": (content_text(unit.get("origin")) or "")[:40],
                "why": (content_text(unit.get("why_did_i_see_this")) or "")[:1000],
                "attachment_kind": attachment_kind,
                "image_url": hero_url,
                "social_source_name": source_name,
                "social_source_icon_url": source_icon_url,
            }}
        if request["op"] == "approvals":
            # Read-only, and deliberately on its own connection: listing what the
            # agent is asking for must never decide it, and the sentinel service
            # is not the daemon connection the rest of this adapter shares.
            gateway = sentinel_gateway(self.config)
            try:
                payload = gateway.call_json("egress.approvals", timeout=20)
            finally:
                gateway.close()
            return approval_rows(payload)
        if request["op"] == "approval_history":
            # Read-only, on its own sentinel connection like the
            # pending list: a decided past can never become a
            # pending choice, but it shares the service and the
            # narrow projection discipline.
            gateway = sentinel_gateway(self.config)
            try:
                payload = gateway.call_json("egress.approval.history", timeout=20)
            finally:
                gateway.close()
            return decision_history_rows(payload)
        if request["op"] == "decide":
            # A write on the sentinel service: one decision, one connection, and
            # never retried here. The caller shows the request and presses once.
            gateway = sentinel_gateway(self.config)
            try:
                answer = gateway.call_json(
                    "egress.approval.decide",
                    path_params={"approval_id": request["approval_id"]},
                    body={"decision": request["decision"]},
                    timeout=20,
                )
            finally:
                gateway.close()
            return decision_answer(request["approval_id"], request["decision"], answer)
        if request["op"] == "permissions":
            # Read-only, on the sentinel service like the approvals it came
            # from: listing a grant never revokes it, and the projection keeps
            # the raw listing (which runs to hundreds of KB) inside the bridge.
            gateway = sentinel_gateway(self.config)
            try:
                payload = gateway.call_json("egress.permissions.active", timeout=20)
            finally:
                gateway.close()
            return permission_rows(payload)
        if request["op"] == "revoke":
            # A write on the sentinel service: one revocation, one connection,
            # never retried here. The id is one the active listing published,
            # and whether the grant is gone afterwards is proven by re-reading
            # that listing, not by this answer.
            gateway = sentinel_gateway(self.config)
            try:
                answer = gateway.call_json(
                    "egress.permissions.revoke",
                    body={"permission_id": request["permission_id"]},
                    timeout=20,
                )
            finally:
                gateway.close()
            return revoke_answer(request["permission_id"], answer)
        if request["op"] == "policy_settings":
            # Read-only, on the sentinel service like the grants it
            # sits beside: the durable settings are the policy the
            # grants were issued under. The projection keeps the
            # raw body inside the bridge; only scalar leaves and
            # the connectors section's own names travel.
            gateway = sentinel_gateway(self.config)
            try:
                payload = gateway.call_json("permissions.settings", timeout=20)
            finally:
                gateway.close()
            _probe_settings_shapes(request.get("config_dir"), payload)
            return settings_rows(payload)
        if request["op"] == "settings_update":
            # A write on the sentinel service: one PATCH, one
            # connection, never retried here. The body is the
            # live-probed shape (Nov 19, 2026): the service names
            # the required keys itself, write-backs of current
            # values land unchanged, and wrong enum words die in
            # its 422s. The answer is projected like a fresh
            # read, so what travels proves the new state.
            body = {}
            for key in ("connector_default", "network_default", "protocols"):
                value = request.get(key)
                if value is not None:
                    body[key] = value
            gateway = sentinel_gateway(self.config)
            try:
                payload = gateway.call_json("permissions.settings.update",
                                            body=body, timeout=20)
            finally:
                gateway.close()
            return settings_rows(payload)
        if request["op"] == "connector_reset":
            # A write on the sentinel service: reset one connector's
            # grants, once, by the name the settings themselves
            # published. The route is a path-only DELETE, so one
            # armed press maps to one reset; whether the connector
            # then reads as reset is proven by re-reading the
            # settings, not by this answer. Editing the settings
            # themselves stays unbuilt: the update route's PATCH
            # body is recorded nowhere.
            gateway = sentinel_gateway(self.config)
            try:
                gateway.call_json(
                    "egress.permissions.connector.reset",
                    path_params={"connector": request["connector"]},
                    timeout=20,
                )
            finally:
                gateway.close()
            return {"connector": request["connector"], "accepted": True}
        if request["op"] == "activity":
            return activity_rows(self.client, self.config, request["timeout"],
                                 config_dir=request.get("config_dir"))
        if request["op"] == "cancel":
            # The service answers whether anything was actually stopped. A press
            # is a request, never proof, so `cancelled` travels as data and the
            # caller has to report what came back.
            with self.client._gateway(self.config) as gateway:
                answer = gateway.call_json("chat.cancel")
            if not isinstance(answer, dict):
                raise BridgeFailure("protocol_error")
            return {
                "cancelled": answer.get("cancelled") is True,
                "message_id": optional_text(answer.get("message_id")),
            }
        if request["op"] == "watch":
            # Hold the request open on one connection and re-read cheaply: a
            # fresh history read per tick costs a handshake, which is what made
            # an answer take seconds to appear.
            import contextlib
            import queue
            import time
            timeout = request["timeout"] / 1000.0
            began = time.monotonic()
            deadline = began + timeout
            # A caller that already knows the newest message it has seen sends
            # it as `after`: the first read then answers at once when anything
            # newer is already there, so nothing that arrived while the request
            # was being set up is skipped.
            after = request.get("after")
            timing_log(request.get("config_dir"),
                       "bridge watch begin limit={} after={}".format(
                           request["limit"], after is not None))
            # Ticks probe the tail with a small read: the full window of a
            # long conversation is heavy to re-read twice a second, and the
            # probe only has to notice a change. The rows a watch returns are
            # always a read at the requested limit.
            probe_limit = min(request["limit"], 25)

            def probe():
                return history_rows(self.client.history(
                    thread=request.get("thread"), limit=probe_limit), config_dir=request.get("config_dir"))

            full_ms = []

            def full():
                if probe_limit == request["limit"]:
                    return None
                started = time.monotonic()
                rows = history_rows(self.client.history(
                    thread=request.get("thread"), limit=request["limit"]), config_dir=request.get("config_dir"))
                full_ms.append(int((time.monotonic() - started) * 1000))
                return rows

            probes = [0]

            def done(why, rows):
                timing_log(request.get("config_dir"),
                           "bridge watch return why={} ms={} probes={} "
                           "full_ms={} rows={}".format(
                               why, int((time.monotonic() - began) * 1000),
                               probes[0], full_ms[0] if full_ms else "-",
                               len(rows)))
                return rows

            def fingerprint(rows):
                # A reply being produced mutates in place: same message id and
                # seq while its text grows and its status flips at the end.
                # Keying the wait on the id alone made a watch sleep through
                # the whole reply and answer only at its deadline, which is
                # why a finished answer could take the better part of a minute
                # to reach the screen after it existed.
                if not rows:
                    return None
                last = rows[-1]
                return (len(rows), last["message_id"], last["seq"],
                        last["status"], last["text"])

            baseline = None
            # A live chat.subscribe listener on its own connection, the way
            # the shipped client holds one subscription for the session: a
            # finished turn is visible as a terminal live status even when
            # the transcript read has not caught up yet. The listener must
            # not share the probes' connection (one frame consumer per
            # connection), so it opens a fresh one. A client without either
            # opener (older fakes) simply gets today's history polling.
            fresh = getattr(self.client, "gateway_fresh", None)
            shared = getattr(self.client, "_gateway", None)
            open_live = fresh if fresh is not None else shared
            live = queue.Queue()

            def listen(live_gateway):
                try:
                    live.put(live_gateway.subscribe_json(
                        "chat.subscribe", body={"capabilities": {}},
                        max_records=200, idle_timeout=timeout,
                        overall_timeout=timeout))
                except Exception:
                    # A dead listener degrades to history polling, which is
                    # today's behavior; the history path still classifies a
                    # dead connection the usual way.
                    pass

            def live_status():
                try:
                    records = live.get_nowait()
                except queue.Empty:
                    return None
                return live_terminal_status(records)

            outcome = None
            open_context = (open_live(self.config) if open_live is not None
                            else contextlib.nullcontext(None))
            with open_context as live_gateway:
                worker = None
                if live_gateway is not None:
                    worker = threading.Thread(target=listen, args=(live_gateway,),
                                              daemon=True)
                    worker.start()
                while True:
                    rows = probe()
                    probes[0] += 1
                    mark = fingerprint(rows)
                    if baseline is None:
                        if after is not None and (mark is None or mark[1] != after):
                            outcome = done("after", full() or rows)
                            break
                        baseline = mark
                    elif mark != baseline:
                        outcome = done("change", full() or rows)
                        break
                    status = live_status()
                    if status is not None and transcript_awaits_reply(rows):
                        # Confirm with a fresh full read: the status arrived
                        # ahead of the transcript, so answer on new rows.
                        started = time.monotonic()
                        rows = history_rows(self.client.history(
                            thread=request.get("thread"), limit=request["limit"]),
                            config_dir=request.get("config_dir"))
                        full_ms.append(int((time.monotonic() - started) * 1000))
                        outcome = done("status", rows)
                        break
                    if time.monotonic() >= deadline:
                        outcome = done("deadline", full() or rows)
                        break
                    time.sleep(0.4)
                # Leaving the block closes the listener's connection, which
                # releases its blocked subscribe read; the daemon thread then
                # exits on its own.
                if worker is not None:
                    worker.join(2.0)
            return outcome
        if request["op"] == "send":
            import time
            send_began = time.monotonic()
            thread = request.get("thread")
            message = request["message"]
            if "expect_vm_id" in request:
                # Verify the session in the same request as the dispatch, so a
                # send pays one account check instead of a whole `connect`,
                # which also lists every conversation.
                facts = session_facts(self.client, self.config)
                if (facts["vm_id"] != request["expect_vm_id"]
                        or facts["identity_name"]
                        != request["expect_identity_name"]):
                    raise BridgeFailure("account_changed")
            # Confirming a send only needs the rows around the new message, and
            # on a held connection a read costs ~0.1s.
            baseline = history_rows(self.client.history(thread=thread, limit=25), config_dir=request.get("config_dir"))
            baseline_seq = max((r["seq"] for r in baseline), default=0)
            baseline_ids = {r["message_id"] for r in baseline}
            self.send_started = True
            device = {"device_id": request["device_id"]} if "device_id" in request else {}
            # Both stay absent when the caller named neither, so a plain send
            # calls the client exactly as it did before reply targets existed.
            reply = {"reply_to": request["reply_to"]} if "reply_to" in request else {}
            result = checked(self.client.send(
                message=message, thread=thread, fire_and_forget=True,
                wait_seconds=0, **device, **reply), dict)
            if result.get("sent") is not True:
                raise BridgeFailure("protocol_error", uncertain=True)
            deadline = time.monotonic() + self.confirmation_window
            while True:
                rows = history_rows(self.client.history(thread=thread, limit=25), config_dir=request.get("config_dir"))
                for row in rows:
                    # The text comparison ignores surrounding whitespace: the
                    # service's stored display text is not guaranteed to be
                    # byte-identical to what was typed, and an exact match
                    # that never lands reports every healthy send as
                    # unconfirmed.
                    if (row["seq"] > baseline_seq and row["message_id"] not in baseline_ids
                            and row["role"] == "user"
                            and row["text"].strip() == message.strip()):
                        timing_log(request.get("config_dir"),
                                   "bridge send return confirmed ms={}".format(
                                       int((time.monotonic() - send_began) * 1000)))
                        return {"sent": True, "confirmed": True, "message_id": row["message_id"]}
                if time.monotonic() >= deadline:
                    break
                time.sleep(0.2)
            timing_log(request.get("config_dir"),
                       "bridge send return unconfirmed ms={}".format(
                           int((time.monotonic() - send_began) * 1000)))
            return {"sent": bool(result.get("sent")), "confirmed": False, "message_id": None}
        if request["op"] == "attach_probe":
            import time
            thread = request["thread"]
            config_dir = request.get("config_dir")
            baseline = history_rows(
                self.client.history(thread=thread, limit=25),
                config_dir=config_dir)
            baseline_ids = {row["message_id"] for row in baseline}
            node_id = self.config.get("node_id")
            fs_write = "refused"
            try:
                write_body = {"path": ATTACH_PROBE_PATH,
                              "text": ATTACH_PROBE_TEXT,
                              "overwrite": True, "append": False,
                              "create_parent": True}
                if isinstance(node_id, str) and node_id:
                    write_body["node_id"] = node_id
                with self.client._gateway(self.config) as gateway:
                    gateway.call_json("fs.write", body=write_body, timeout=15)
                fs_write = "accepted"
            except Exception as error:  # noqa: BLE001 - the refusal is the result
                timing_log(config_dir, "attach-probe fs_write refused {}".format(
                    type(error).__name__))
            sent = False
            message_seen = False
            attachment_seen = False
            if fs_write == "accepted":
                body = {"items": [{"type": "text", "text": ATTACH_PROBE_MESSAGE},
                                  {"type": "file", "path": ATTACH_PROBE_PATH}],
                        "capabilities": {}, "session_id": thread}
                if isinstance(node_id, str) and node_id:
                    body["node_id"] = node_id
                try:
                    with self.client._gateway(self.config) as gateway:
                        gateway._open("chat.stream", body=body)
                    sent = True
                except Exception as error:  # noqa: BLE001 - the refusal is the result
                    timing_log(config_dir, "attach-probe send refused {}".format(
                        type(error).__name__))
            if sent:
                deadline = time.monotonic() + 8.0
                while time.monotonic() < deadline:
                    rows = history_rows(
                        self.client.history(thread=thread, limit=25),
                        config_dir=config_dir)
                    for row in rows:
                        if (row["message_id"] in baseline_ids
                                or row["role"] != "user"
                                or row["text"].strip() != ATTACH_PROBE_MESSAGE):
                            continue
                        message_seen = True
                        for attachment in row.get("attachments") or []:
                            if attachment.get("filename") == ATTACH_PROBE_PATH:
                                attachment_seen = True
                    if message_seen:
                        break
                    time.sleep(0.4)
            timing_log(config_dir,
                       "attach-probe fs_write={} sent={} message={} attachment={}".format(
                           fs_write, sent, message_seen, attachment_seen))
            binary = _attach_probe_binary(self.client, self.config, thread,
                                          config_dir, baseline_ids)
            return {"thread": thread, "fs_write": fs_write, "sent": sent,
                    "message_seen": message_seen,
                    "attachment_seen": attachment_seen,
                    "binary": binary}
        if request["op"] == "send_images":
            import time
            send_began = time.monotonic()
            thread = request.get("thread")
            message = request["message"]
            config_dir = request.get("config_dir")
            if "expect_vm_id" in request:
                facts = session_facts(self.client, self.config)
                if (facts["vm_id"] != request["expect_vm_id"]
                        or facts["identity_name"]
                        != request["expect_identity_name"]):
                    raise BridgeFailure("account_changed")
            staged = []
            for name in request["images"]:
                data = b""
                if config_dir:
                    try:
                        data = (Path(config_dir) / PASTE_STAGING_DIR
                                / name).read_bytes()
                    except OSError:
                        data = b""
                ext = name.rpartition(".")[2]
                if (not data or len(data) > MAX_PASTE_IMAGE_BYTES
                        or _image_magic(data) != PASTE_EXTENSIONS[ext]):
                    raise BridgeFailure("invalid_request")
                staged.append((name, "{}/{}".format(PASTE_REMOTE_DIR, name),
                               data, hashlib.sha256(data).hexdigest()))
            baseline = history_rows(
                self.client.history(thread=thread, limit=25),
                config_dir=config_dir)
            baseline_seq = max((r["seq"] for r in baseline), default=0)
            baseline_ids = {r["message_id"] for r in baseline}
            timing_log(config_dir,
                       "send-images staged count={} baseline ms={}".format(
                           len(staged),
                           int((time.monotonic() - send_began) * 1000)))
            node_id = self.config.get("node_id")
            try:
                with self.client._gateway(self.config) as gateway:
                    for _name, remote, data, _digest in staged:
                        gateway.call_json(
                            "fs.write",
                            body=_binary_write_body(remote, data, node_id),
                            timeout=15)
            except Exception as error:  # noqa: BLE001 - nothing dispatched
                timing_log(config_dir,
                           "send-images fs_write refused {} ms={}".format(
                               type(error).__name__,
                               int((time.monotonic() - send_began) * 1000)))
                raise BridgeFailure(
                    "bridge_failure", uncertain=False,
                    detail="the service refused the image write ({})".format(
                        type(error).__name__)) from None
            timing_log(config_dir, "send-images writes ok ms={}".format(
                int((time.monotonic() - send_began) * 1000)))
            items = []
            if message.strip():
                items.append({"type": "text", "text": message})
            items += [{"type": "file", "path": remote}
                      for _name, remote, _data, _digest in staged]
            body = {"items": items, "capabilities": {}}
            if isinstance(node_id, str) and node_id:
                body["node_id"] = node_id
            if thread:
                body["session_id"] = thread
            if request.get("reply_to") is not None:
                body["in_reply_to"] = request["reply_to"]
            try:
                with self.client._gateway(self.config) as gateway:
                    gateway._open("chat.stream", body=body)
            except Exception as error:  # noqa: BLE001 - it may have landed
                timing_log(config_dir,
                           "send-images dispatch refused {} ms={}".format(
                               type(error).__name__,
                               int((time.monotonic() - send_began) * 1000)))
                raise BridgeFailure(
                    "protocol_error", uncertain=True,
                    detail="the image send dispatch was refused ({})".format(
                        type(error).__name__)) from None
            timing_log(config_dir, "send-images dispatched ms={}".format(
                int((time.monotonic() - send_began) * 1000)))
            # The window is a hard cap on the whole confirmation,
            # not just a check between polls: one slow history
            # read mid-turn must not stretch this op past its
            # host budget and take the shared connection with it
            # (Patrick's first live attempt, Nov 14, 2026: the op
            # died at its budget and the queued history read died
            # at its own).
            deadline = time.monotonic() + self.confirmation_window + 10.0
            while True:
                rows = history_rows(
                    self.client.history(thread=thread, limit=25),
                    config_dir=config_dir)
                for row in rows:
                    if (row["seq"] <= baseline_seq
                            or row["message_id"] in baseline_ids
                            or row.get("role") != "user"
                            or row.get("text", "").strip() != message.strip()):
                        continue
                    attachments = row.get("attachments") or []
                    if not any(a.get("filename") in {remote, name}
                               for a in attachments
                               for name, remote, _data, _digest in staged):
                        continue
                    stored = {a.get("filename"): a for a in attachments}
                    mismatch = any(
                        (found := stored.get(remote) or stored.get(name)) is None
                        or found.get("bytes_len") != len(data)
                        or found.get("sha256") != digest
                        for name, remote, data, digest in staged)
                    return {"sent": True, "confirmed": not mismatch,
                            "message_id": row.get("message_id"),
                            "stored_mismatch": mismatch}
                if time.monotonic() >= deadline:
                    break
                time.sleep(0.2)
            timing_log(config_dir,
                       "bridge send-images return unconfirmed ms={}".format(
                           int((time.monotonic() - send_began) * 1000)))
            return {"sent": True, "confirmed": False, "message_id": None,
                    "stored_mismatch": False}
        if request["op"] == "stream_probe":
            return stream_probe_rows(self.client, self.config, request["thread"],
                                     config_dir=request.get("config_dir"))
        raise BridgeFailure("invalid_request")


def parse_pairs(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise BridgeFailure("invalid_request")
        result[key] = value
    return result


def main():
    import sys
    # Quiet both Python and native dependency diagnostics before any imports or
    # credential access. Only the saved response descriptor can reach stdout.
    response_fd = os.dup(sys.stdout.fileno())
    with open(os.devnull, "w") as quiet:
        os.dup2(quiet.fileno(), sys.stdout.fileno())
        os.dup2(quiet.fileno(), sys.stderr.fileno())
    request = None
    try:
        raw = sys.stdin.buffer.read(MAX_REQUEST + 1)
        if len(raw) > MAX_REQUEST:
            raise BridgeFailure("invalid_request")
        try:
            request = json.loads(raw, object_pairs_hook=parse_pairs)
        except (ValueError, UnicodeError):
            raise BridgeFailure("invalid_request") from None
        response = handle_request(request)
        encoded = json.dumps(response, ensure_ascii=True, allow_nan=False).encode("utf-8")
        if len(encoded) > MAX_RESPONSE:
            encoded = json.dumps(error_response(BridgeFailure("response_too_large",
                isinstance(request, dict) and request.get("op") == "send"))).encode("utf-8")
    except Exception as exc:
        encoded = json.dumps(error_response(classify_exception(exc))).encode("utf-8")
    try:
        with os.fdopen(response_fd, "wb") as output:
            output.write(encoded + b"\n")
    except OSError:
        pass


if __name__ == "__main__":
    main()
