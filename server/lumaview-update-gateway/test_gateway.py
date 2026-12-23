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
