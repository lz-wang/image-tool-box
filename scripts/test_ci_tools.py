"""Offline checks for CI-only binary caches."""

from pathlib import Path
import runpy
import tempfile
import unittest

tools = runpy.run_path(str(Path(__file__).with_name("ci-tools.py")))


class ToolCacheTest(unittest.TestCase):
    def test_round_trip_and_corruption(self):
        for kind, names in tools["TOOLS"].items():
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as tmp:
                source = Path(tmp)
                stage, dest = source / "stage", source / "destination"
                for name in (*names, "unrelated"):
                    (source / name).write_bytes(name.encode())
                    (source / name).chmod(0o755)
                tools["save"](stage, source, names)
                self.assertTrue(tools["restore"](stage, dest, names))
                self.assertEqual(set(names), {p.name for p in dest.iterdir()})
                self.assertFalse((stage / "unrelated").exists())
                (stage / names[-1]).write_bytes(b"corrupt")
                self.assertFalse(tools["restore"](stage, dest, names))
                self.assertEqual((dest / names[-1]).read_bytes(), names[-1].encode())
                (stage / names[-1]).unlink()
                self.assertFalse(tools["restore"](stage, dest, names))


if __name__ == "__main__":
    unittest.main()
