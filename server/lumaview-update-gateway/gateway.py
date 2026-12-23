#!/usr/bin/env python3
"""
LumaView Update Gateway (stdlib-only, low-memory, anti-abuse).
Runs behind a reverse proxy on 127.0.0.1:18491 under a configured route prefix.

Defenses:
  1. HMAC-SHA256 + 60s timestamp window + nonce replay protection (404 on invalid requests)
  2. One-time, 60s-TTL, client-IP-bound download tickets (/dl/<token>)
  3. Per-IP rate limits (check & ticket), max global concurrency, per-stream bandwidth cap
  4. Daily global egress circuit breaker (protects shared host bandwidth)
"""

import collections
import datetime
import hashlib
import hmac
import http.server
import json
import os
import secrets
import threading
import time
import urllib.parse

BIND_HOST = os.environ.get("LUMAVIEW_BIND_HOST", "127.0.0.1")
BIND_PORT = int(os.environ.get("LUMAVIEW_BIND_PORT", "18491"))
RELEASES_DIR = os.environ.get("LUMAVIEW_RELEASES_DIR", "/opt/lumaview-updates/releases")
APP_KEY = os.environ.get("LUMAVIEW_UPDATE_APP_KEY", "").encode("utf-8")

TS_WINDOW_SECS = 60
TICKET_TTL_SECS = 60
MAX_CHECK_PER_5MIN = 20
MAX_TICKET_PER_HOUR = 6
MAX_CONCURRENT_DOWNLOADS = 3
MAX_CONCURRENT_CONNECTIONS = 16
MAX_SEEN_NONCES = 4096
SOCKET_TIMEOUT_SECS = 10
MAX_TRACKED_IPS = 2048
STREAM_RATE_BYTES_PER_SEC = int(os.environ.get("LUMAVIEW_RATE_BPS", str(1536 * 1024)))
DAILY_BYTES_CAP = int(os.environ.get("LUMAVIEW_DAILY_CAP_BYTES", str(2 * 1024 * 1024 * 1024)))

state_lock = threading.Lock()
seen_nonces: dict[str, float] = {}
check_hits: dict[str, collections.deque] = collections.defaultdict(collections.deque)
ticket_hits: dict[str, collections.deque] = collections.defaultdict(collections.deque)
tickets: dict[str, dict] = {}
active_downloads = 0
daily_counter = {"day": "", "bytes": 0}
STATE_DIRECTORY = os.environ.get("STATE_DIRECTORY")


def reset_day(day: str) -> None:
    if day != daily_counter["day"]:
        daily_counter.update(day=day, bytes=0)


def restore_quota() -> None:
    reset_day(today_key())
    if not STATE_DIRECTORY:
        return
    try:
        with open(os.path.join(STATE_DIRECTORY, "quota.json"), encoding="utf-8") as f:
            saved = json.load(f)
    except FileNotFoundError:
        return
    if saved["day"] == daily_counter["day"]:
        daily_counter["bytes"] = max(0, int(saved["bytes"]))


def account_bytes(day: str, delta: int) -> None:
    # Called with state_lock held. Reserve the complete response before sending,
    # refund unsent bytes afterwards. Interrupted processes err on the safe side.
    if day != daily_counter["day"]:
        return
    daily_counter["bytes"] += delta
    if STATE_DIRECTORY:
        path = os.path.join(STATE_DIRECTORY, "quota.json")
        with open(path + ".tmp", "w", encoding="utf-8") as f:
            json.dump(daily_counter, f)
        os.replace(path + ".tmp", path)


def today_key() -> str:
    return datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d")


def cleanup_state(now: float) -> None:
    expired_nonces = [k for k, exp in seen_nonces.items() if exp <= now]
    for k in expired_nonces:
        seen_nonces.pop(k, None)
    expired_tickets = [k for k, v in tickets.items() if v["exp"] <= now or v["used"]]
    for k in expired_tickets:
        tickets.pop(k, None)
    if len(check_hits) > MAX_TRACKED_IPS:
        for ip, q in list(check_hits.items()):
            while q and now - q[0] > 300.0:
                q.popleft()
            if not q:
                check_hits.pop(ip, None)
    if len(ticket_hits) > MAX_TRACKED_IPS:
        for ip, q in list(ticket_hits.items()):
            while q and now - q[0] > 3600.0:
                q.popleft()
            if not q:
                ticket_hits.pop(ip, None)


def is_safe_version(ver: str) -> bool:
    return bool(ver) and len(ver) <= 32 and all(c.isascii() and (c.isdigit() or c == ".") for c in ver)


def rate_allow(bucket: dict[str, collections.deque], ip: str, window: float, limit: int, now: float) -> bool:
    q = bucket[ip]
    while q and now - q[0] > window:
        q.popleft()
    if len(q) >= limit:
        return False
    q.append(now)
    return True


def verify_hmac(method: str, route: str, extra: str, headers) -> bool:
    if not APP_KEY:
        return False
    ts_str = (headers.get("X-RD-TS") or "").strip()
    nonce = (headers.get("X-RD-Nonce") or "").strip()
    sig = (headers.get("X-RD-Sig") or "").strip().lower()
    if not ts_str.isdigit() or len(nonce) < 8 or len(sig) != 64:
        return False

    now = time.time()
    ts = int(ts_str)
    if abs(now - ts) > TS_WINDOW_SECS:
        return False

    payload = f"{method}\n{route}\n{ts_str}\n{nonce}\n{extra}".encode("utf-8")
    expected = hmac.new(APP_KEY, payload, hashlib.sha256).hexdigest()
    if not hmac.compare_digest(expected, sig):
        return False

    nonce_key = f"{method}:{route}:{nonce}"
    with state_lock:
        cleanup_state(now)
        if nonce_key in seen_nonces or len(seen_nonces) >= MAX_SEEN_NONCES:
            return False
        seen_nonces[nonce_key] = now + TS_WINDOW_SECS * 2
    return True


def client_ip(handler: http.server.BaseHTTPRequestHandler) -> str:
    xff = handler.headers.get("X-Forwarded-For", "").strip()
    if xff:
        # Use the rightmost hop added/overwritten by the local reverse proxy.
        return xff.split(",")[-1].strip()
    return handler.client_address[0]


def load_manifest() -> dict | None:
    path = os.path.join(RELEASES_DIR, "manifest.json")
    try:
        with open(path, "r", encoding="utf-8") as f:
            manifest = json.load(f)
        return manifest if isinstance(manifest, dict) else None
    except (OSError, ValueError):
        return None


class UpdateHandler(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    timeout = SOCKET_TIMEOUT_SECS

    def log_message(self, fmt: str, *args) -> None:
        msg = fmt % args
        if "/dl/" in msg:
            msg = msg.split("/dl/")[0] + "/dl/<redacted>"
        print(f"[lumaview-update] {client_ip(self)} {msg}", flush=True)

    def send_json(self, code: int, obj: dict) -> None:
        data = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(data)))
        self.send_header("Cache-Control", "no-store")
        self.end_headers()
        self.wfile.write(data)

    def send_stealth_404(self) -> None:
        self.send_response(404)
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_GET(self) -> None:
        parsed = urllib.parse.urlsplit(self.path)
        path = parsed.path

        if path == "/healthz":
            self.send_json(200, {"ok": True})
            return

        if path == "/v1/check":
            qs = urllib.parse.parse_qs(parsed.query)
            ver = (qs.get("v", [""])[0]).strip()
            if not verify_hmac("GET", "/v1/check", ver, self.headers):
                self.send_stealth_404()
                return

            ip = client_ip(self)
            with state_lock:
                if not rate_allow(check_hits, ip, 300.0, MAX_CHECK_PER_5MIN, time.time()):
                    self.send_json(429, {"error": "rate_limited"})
                    return

            manifest = load_manifest()
            if not manifest:
                self.send_json(503, {"error": "no_release_published"})
                return
            self.send_json(200, manifest)
            return

        if path.startswith("/dl/"):
            token = path[4:].strip()
            ip = client_ip(self)
            now = time.time()

            global active_downloads
            with state_lock:
                cleanup_state(now)
                t = tickets.get(token)
                if not t or t["used"] or t["exp"] <= now or t["ip"] != ip:
                    self.send_stealth_404()
                    return
                day = today_key()
                reset_day(day)
                if daily_counter["bytes"] >= DAILY_BYTES_CAP:
                    self.send_json(429, {"error": "daily_quota_exceeded"})
                    return
                if active_downloads >= MAX_CONCURRENT_DOWNLOADS:
                    self.send_json(429, {"error": "busy"})
                    return
                t["used"] = True
                version = t["version"]
                active_downloads += 1

            reserved = sent_bytes = 0
            try:
                if not is_safe_version(version):
                    self.send_stealth_404()
                    return
                safe_name = f"LumaView-{version}.exe.gz"
                file_path = os.path.join(RELEASES_DIR, safe_name)
                if not os.path.isfile(file_path):
                    self.send_stealth_404()
                    return

                size = os.path.getsize(file_path)
                with state_lock:
                    day = today_key()
                    reset_day(day)
                    over_limit = daily_counter["bytes"] + size > DAILY_BYTES_CAP
                    if not over_limit:
                        account_bytes(day, size)
                        reserved = size
                if over_limit:
                    self.send_json(429, {"error": "daily_quota_exceeded"})
                    return
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(size))
                self.send_header("Cache-Control", "no-store")
                self.end_headers()

                chunk_size = 64 * 1024
                sent_bytes = 0
                start_t = time.monotonic()
                with open(file_path, "rb") as f:
                    while True:
                        chunk = f.read(chunk_size)
                        if not chunk:
                            break
                        self.wfile.write(chunk)
                        sent_bytes += len(chunk)
                        expected_elapsed = sent_bytes / STREAM_RATE_BYTES_PER_SEC
                        actual_elapsed = time.monotonic() - start_t
                        if expected_elapsed > actual_elapsed:
                            time.sleep(expected_elapsed - actual_elapsed)

            except (BrokenPipeError, ConnectionResetError):
                pass
            finally:
                with state_lock:
                    active_downloads = max(0, active_downloads - 1)
                    if reserved > sent_bytes:
                        account_bytes(day, sent_bytes - reserved)
            return

        self.send_stealth_404()

    def do_POST(self) -> None:
        parsed = urllib.parse.urlsplit(self.path)
        if parsed.path != "/v1/ticket":
            self.send_stealth_404()
            return

        raw_len = (self.headers.get("Content-Length") or "").strip()
        if not raw_len.isdigit():
            self.send_stealth_404()
            return
        length = int(raw_len)
        if length <= 0 or length > 4096:
            self.send_stealth_404()
            return
        raw = self.rfile.read(length)
        try:
            body = json.loads(raw.decode("utf-8"))
            req_ver = str(body.get("version", "")).strip()
        except Exception:
            self.send_stealth_404()
            return

        if not is_safe_version(req_ver) or not verify_hmac("POST", "/v1/ticket", req_ver, self.headers):
            self.send_stealth_404()
            return

        manifest = load_manifest()
        if not manifest or manifest.get("version") != req_ver:
            self.send_json(404, {"error": "version_not_found"})
            return

        ip = client_ip(self)
        now = time.time()
        with state_lock:
            cleanup_state(now)
            day = today_key()
            reset_day(day)
            if daily_counter["bytes"] >= DAILY_BYTES_CAP:
                self.send_json(429, {"error": "daily_quota_exceeded"})
                return
            if not rate_allow(ticket_hits, ip, 3600.0, MAX_TICKET_PER_HOUR, now):
                self.send_json(429, {"error": "rate_limited"})
                return
            token = secrets.token_hex(24)
            tickets[token] = {
                "ip": ip,
                "version": req_ver,
                "exp": now + TICKET_TTL_SECS,
                "used": False,
            }

        self.send_json(200, {"download_url": f"/dl/{token}"})


class BoundedThreadingHTTPServer(http.server.ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, server_address, handler_cls, max_connections: int = MAX_CONCURRENT_CONNECTIONS):
        self._conn_sem = threading.BoundedSemaphore(max_connections)
        super().__init__(server_address, handler_cls)

    def process_request(self, request, client_address) -> None:
        if not self._conn_sem.acquire(blocking=False):
            try:
                request.sendall(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            except OSError:
                pass
            self.shutdown_request(request)
            return
        super().process_request(request, client_address)

    def process_request_thread(self, request, client_address) -> None:
        try:
            super().process_request_thread(request, client_address)
        finally:
            self._conn_sem.release()


if __name__ == "__main__":
    if not APP_KEY:
        raise SystemExit("LUMAVIEW_UPDATE_APP_KEY is required")
    restore_quota()
    server = BoundedThreadingHTTPServer((BIND_HOST, BIND_PORT), UpdateHandler)
    print(f"[lumaview-update] listening on {BIND_HOST}:{BIND_PORT} dir={RELEASES_DIR}", flush=True)
    server.serve_forever()
