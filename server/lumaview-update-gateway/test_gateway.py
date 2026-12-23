import json
import os
import tempfile
import unittest

import gateway


class ReleaseStateTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.old = (gateway.STATE_DIRECTORY, gateway.RELEASES_DIR, gateway.daily_counter)
        gateway.STATE_DIRECTORY = gateway.RELEASES_DIR = temp.name
        gateway.daily_counter = {"day": "", "bytes": 0}
        gateway.restore_quota()

    def tearDown(self):
        gateway.STATE_DIRECTORY, gateway.RELEASES_DIR, gateway.daily_counter = self.old

    def test_quota_survives_restart_and_partial_transfer(self):
        day = gateway.today_key()
        gateway.account_bytes(day, 100)
        gateway.account_bytes(day, -40)
        gateway.daily_counter.update(day="", bytes=0)
        gateway.restore_quota()
        self.assertEqual(gateway.daily_counter["bytes"], 60)
        gateway.reset_day("next day")
        gateway.account_bytes(day, -10)
        self.assertEqual(gateway.daily_counter["bytes"], 0)

    def test_manifest_switch(self):
        path = os.path.join(gateway.RELEASES_DIR, "manifest.json")
        self.assertIsNone(gateway.load_manifest())
        with open(path, "w", encoding="utf-8") as f:
            f.write("{")
        self.assertIsNone(gateway.load_manifest())
        for version in ["1.0.0", "1.0.1"]:
            with open(path + ".new", "w", encoding="utf-8") as f:
                json.dump({"version": version}, f)
            os.replace(path + ".new", path)
            self.assertEqual(gateway.load_manifest()["version"], version)


class HardeningTests(unittest.TestCase):
    def test_client_ip_uses_rightmost_forwarded_hop(self):
        class DummyHandler:
            headers = {"X-Forwarded-For": "198.51.100.7, 203.0.113.42"}
            client_address = ("127.0.0.1", 50000)

        self.assertEqual(gateway.client_ip(DummyHandler()), "203.0.113.42")

        class NoHeaderHandler:
            headers = {}
            client_address = ("127.0.0.1", 50000)

        self.assertEqual(gateway.client_ip(NoHeaderHandler()), "127.0.0.1")

    def test_safe_version_rejects_traversal_and_junk(self):
        self.assertTrue(gateway.is_safe_version("0.10.3"))
        for bad in ["", "../1.0.0", "1.0.0/../../etc", "1.0.0-alpha", "1" * 33]:
            self.assertFalse(gateway.is_safe_version(bad))

    def test_verify_hmac_enforces_nonce_cap(self):
        import hashlib, hmac, time

        old_key = gateway.APP_KEY
        old_cap = gateway.MAX_SEEN_NONCES
        old_nonces = dict(gateway.seen_nonces)
        try:
            gateway.APP_KEY = b"test-secret-key"
            gateway.MAX_SEEN_NONCES = 2
            gateway.seen_nonces.clear()

            def headers(nonce):
                ts = str(int(time.time()))
                payload = f"GET\n/v1/check\n{ts}\n{nonce}\n0.10.3".encode("utf-8")
                sig = hmac.new(gateway.APP_KEY, payload, hashlib.sha256).hexdigest()
                return {"X-RD-TS": ts, "X-RD-Nonce": nonce, "X-RD-Sig": sig}

            self.assertTrue(gateway.verify_hmac("GET", "/v1/check", "0.10.3", headers("nonce-0001")))
            self.assertTrue(gateway.verify_hmac("GET", "/v1/check", "0.10.3", headers("nonce-0002")))
            self.assertFalse(gateway.verify_hmac("GET", "/v1/check", "0.10.3", headers("nonce-0003")))
        finally:
            gateway.APP_KEY = old_key
            gateway.MAX_SEEN_NONCES = old_cap
            gateway.seen_nonces.clear()
            gateway.seen_nonces.update(old_nonces)

    def test_non_numeric_content_length_returns_404(self):
        import io

        status_codes = []

        class FakeHandler(gateway.UpdateHandler):
            def __init__(self):
                self.path = "/v1/ticket"
                self.headers = {"Content-Length": "abc"}
                self.rfile = io.BytesIO(b"")
                self.wfile = io.BytesIO()
                self.client_address = ("127.0.0.1", 12345)

            def send_response(self, code, message=None):
                status_codes.append(code)

            def send_header(self, keyword, value):
                pass

            def end_headers(self):
                pass

        FakeHandler().do_POST()
        self.assertEqual(status_codes, [404])
