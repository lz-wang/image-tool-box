"""Exercise the Make entry points without building or publishing anything."""

import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


class MakeTests(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        shutil.copyfile(Path(__file__).resolve().parents[2] / "Makefile", self.root / "Makefile")

    def make(self, *args):
        return subprocess.run(
            ["make", *args], cwd=self.root, text=True, capture_output=True, timeout=10
        )

    def test_dry_run_does_not_execute_verifiers(self):
        result = self.make("-n", "ci", "package", "PYTHON=false", "CARGO=false")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("scripts/verify-skill.py", result.stdout)
        self.assertIn(".github/scripts/release_assets.py", result.stdout)

    def test_version_uses_locked_package_and_propagates_failure(self):
        cargo = self.root / "cargo"
        for suffix in ("itb@1.2.3", "1.2.3"):
            cargo.write_text(
                '#!/bin/sh\n[ "$*" = "pkgid --locked" ] || exit 1\n'
                f'echo "path+file:///tmp/itb#{suffix}"\n'
            )
            cargo.chmod(0o700)
            result = self.make("-s", "version", "CARGO=./cargo")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout, "v1.2.3\n")
        self.assertNotEqual(self.make("-s", "version", "CARGO=false").returncode, 0)
