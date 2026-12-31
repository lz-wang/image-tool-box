import os
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import webdav


@patch.dict(os.environ, WEBDAV_SERVER="https://example.invalid/dav", WEBDAV_USERNAME="test", WEBDAV_PASSWORD="test")
class WebDAVTest(unittest.TestCase):
    @patch("webdav.send", side_effect=[404, 405, 207, 201])
    def test_parallel_creation(self, send):
        with tempfile.TemporaryDirectory() as folder:
            file = Path(folder) / "a b.zip"
            file.write_bytes(b"archive")
            webdav.upload("test dir", [file])
        self.assertEqual([c.args[0] for c in send.call_args_list], ["PROPFIND", "MKCOL", "PROPFIND", "PUT"])
        self.assertEqual(send.call_args.args[1], "https://example.invalid/dav/test%20dir/a%20b.zip")

    @patch("webdav.send", side_effect=[207, 403])
    def test_reject_invalid_input_and_failed_upload(self, send):
        with self.assertRaises(SystemExit):
            webdav.upload("../target", [Path(__file__)])
        send.assert_not_called()
        with self.assertRaisesRegex(SystemExit, "403"):
            webdav.upload("target", [Path(__file__)])
