import json
import plistlib
import stat
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest.mock import patch

import renew as r


class Tests(unittest.TestCase):
    def setUp(self):
        self.work = tempfile.TemporaryDirectory()
        self.addCleanup(self.work.cleanup)
        self.root = Path(self.work.name)
        self.ipa = self.root / "sample.ipa"
        self.make()
        changes = patch.multiple(r, HOME=self.root, BLOCK=self.root / "review",
                                 STATE=self.root / "state.json")
        changes.start()
        self.addCleanup(changes.stop)

    def make(self, extra=None):
        with zipfile.ZipFile(self.ipa, "w") as z:
            z.writestr("Payload/Test.app/Info.plist",
                       plistlib.dumps({"CFBundleIdentifier": "org.example.demo"}))
            if extra:
                z.writestr(extra, b"test")

    def config(self):
        return dict(source=r.inspect_ipa(self.ipa), ipa=str(self.ipa),
                    sha=r.digest(self.ipa), expires=0, profile="old", path="old",
                    bid="example", entitlements="example")

    def test_source(self):
        self.assertEqual(self.config()["source"], "org.example.demo")

    def test_unsafe_inputs(self):
        link = zipfile.ZipInfo("Payload/Test.app/link")
        link.external_attr = (stat.S_IFLNK | 0o777) << 16
        for entry in (link, "../escape", "/root", "Payload/Other.app/bin",
                      "Payload/Test.app/INFO.PLIST"):
            self.make(entry)
            with self.assertRaises(r.Stop):
                r.inspect_ipa(self.ipa)

    def test_window(self):
        with patch("time.time", return_value=10):
            self.assertTrue(r.due({"expires": 10 + r.WINDOW}))
            with patch.object(r, "read") as read:
                r.renew({"expires": 11 + r.WINDOW})
                read.assert_not_called()

    def test_different_device_state(self):
        c = self.config()
        with patch.object(r, "read", return_value={"profile": "changed"}), \
                patch.object(r, "helper") as signer:
            self.assertRaises(r.Stop, r.renew, c)
            signer.assert_not_called()

    def test_new_file(self):
        c = self.config()
        self.make("Payload/Test.app/extra")
        with patch.object(r, "read", return_value={"profile": "old"}), \
                patch.object(r, "helper") as signer:
            self.assertRaises(r.Stop, r.renew, c)
            signer.assert_not_called()

    def test_failure_pauses(self):
        c = self.config()
        with patch.object(r, "read", return_value={"expires": 0}), \
                patch.object(r, "helper", side_effect=r.Stop("failed")) as signer:
            for _ in range(2):
                self.assertRaises(r.Stop, r.renew, c)
            self.assertEqual(signer.call_count, 1)
            self.assertTrue(r.BLOCK.exists())

    def test_upgrade(self):
        c = self.config()
        post = dict(profile="new", expires=123, path="new", bid=c["bid"],
                    entitlements=c["entitlements"])

        def sign(config, mode, folder):
            self.assertEqual(mode, "sign")
            (folder / "Input.ipa_extracted/Payload/Test.app").mkdir(parents=True)

        with patch.object(r, "read", side_effect=[c, c, post]), \
                patch.object(r, "helper", side_effect=sign), \
                patch.object(r, "validate", return_value={"UUID": "new"}), \
                patch.object(r, "expiry", return_value=123), patch.object(r, "tool"), \
                patch.object(r, "upgrade") as upgrade, patch("time.sleep"):
            r.renew(c)
            upgrade.assert_awaited_once()
            self.assertEqual(json.loads(r.STATE.read_text())["profile"], "new")
            self.assertFalse(r.BLOCK.exists())


if __name__ == "__main__":
    unittest.main()
