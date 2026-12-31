import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import release_assets as assets


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        self.folder = Path(root.name)
        for name in sorted(assets.archives("1.2.3")):
            path = self.folder / name
            path.write_bytes(b"test")
            (self.folder / (name + ".sha256")).write_text(f"{assets.digest(path)}  {name}\n")
        self.files = assets.validate(self.folder, "1.2.3")

    def test_archive_names_and_checksum_binding(self):
        names = {
            "itb_1.2.3_linux_amd64.tar.gz", "itb_1.2.3_linux_arm64.tar.gz",
            "itb_1.2.3_macos_amd64.tar.gz", "itb_1.2.3_macos_arm64.tar.gz",
            "itb_1.2.3_windows_amd64.zip", "itb_1.2.3_windows_arm64.zip",
        }
        self.assertEqual(assets.archives("1.2.3"), names)
        self.assertEqual(len(self.files), 12)
        first, second = sorted(names)[:2]
        checksum = self.folder / (first + ".sha256")
        for bad in [f"{assets.digest(self.folder / first)}  {second}\n", checksum.read_text() * 2]:
            checksum.write_text(bad)
            with self.assertRaisesRegex(SystemExit, "Checksum mismatch"):
                assets.validate(self.folder, "1.2.3")

    def test_reject_extra_missing_and_changed(self):
        extra = self.folder / "unexpected"
        extra.write_text("extra")
        with self.assertRaises(SystemExit):
            assets.validate(self.folder, "1.2.3")
        extra.unlink()
        path = self.folder / next(iter(assets.archives("1.2.3")))
        path.write_bytes(b"changed")
        with self.assertRaises(SystemExit):
            assets.validate(self.folder, "1.2.3")
        path.unlink()
        with self.assertRaises(SystemExit):
            assets.validate(self.folder, "1.2.3")

    @patch("release_assets.existing")
    @patch("release_assets.subprocess.run")
    def test_resume_and_verify(self, run, existing):
        remote = {path.name: path.read_bytes() for path in self.files[:-1]}
        def view(*args):
            return {"assets": [{"name": name} for name in remote]}
        def command(argv, **kwargs):
            if argv[2] == "download":
                for name, data in remote.items():
                    (Path(argv[-1]) / name).write_bytes(data)
            else:
                self.assertEqual(argv[2], "upload")
                self.assertEqual(argv[6:], [self.files[-1]])
                remote[self.files[-1].name] = self.files[-1].read_bytes()
        existing.side_effect = view
        run.side_effect = command
        assets.publish(self.files, "owner/repo", "v1.2.3", [])
        self.assertEqual(run.call_count, 3)
        assets.publish(self.files, "owner/repo", "v1.2.3", [])
        self.assertEqual(run.call_count, 4)
        remote[self.files[0].name] = b"conflict"
        with self.assertRaisesRegex(SystemExit, "Refusing"):
            assets.publish(self.files, "owner/repo", "v1.2.3", [])
        self.assertEqual(run.call_count, 5)
