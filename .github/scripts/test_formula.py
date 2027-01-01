"""Exercise the Homebrew update gate with local release fixtures."""

from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

from release_assets import archives, digest


class FormulaTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.dist = Path(folder.name)
        self.current = self.dist / "current.rb"
        self.output = self.dist / "candidate.rb"
        for name in archives("1.10.0"):
            path = self.dist / name
            path.write_bytes(name.encode())
            (self.dist / (name + ".sha256")).write_text(f"{digest(path)}  {name}\n")
        self.check_update(True)
        self.formula = self.output.read_text()
        self.assertIn('version "1.10.0"', self.formula)
        self.assertEqual(self.formula.count("/download/v1.10.0/"), 4)

    def check_update(self, publish, error=None):
        self.output.unlink(missing_ok=True)
        script = Path(__file__).resolve().parents[2] / "tools/formula.py"
        result = subprocess.run(
            [sys.executable, "-B", script, "--dist", self.dist, "--version", "1.10.0",
             "--current", self.current, "--output", self.output],
            text=True, capture_output=True, timeout=10,
        )
        if error:
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(error, result.stderr)
            self.assertEqual(result.stdout, "")
        else:
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(result.stdout.strip(), f"publish={str(publish).lower()}")
        self.assertEqual(self.output.exists(), publish)

    def test_numeric_upgrade_and_skip(self):
        for version, publish in [("1.9.0", True), ("1.10.0", False), ("1.11.0", False)]:
            current = self.formula.replace("1.10.0", version)
            self.current.write_text(current)
            self.check_update(publish)
            self.assertEqual(self.current.read_text(), current)

    def test_reject_conflicts_and_mismatched_versions(self):
        self.current.write_text(self.formula.replace('sha256 "', 'sha256 "0', 1))
        self.check_update(False, "same version")
        self.current.write_text(self.formula.replace("1.10.0", "1.9.0", 1))
        self.check_update(False, "matching release URLs")
        self.current.write_text(self.formula.replace("1.10.0", "1.9.0") + "# local change\n")
        self.check_update(False, "local Formula changes")
