"""检查实验环境拒绝条件和探针输出协议，不启动 Wine 或访问设备。"""
import os
from pathlib import Path
import sys
import unittest
from unittest.mock import Mock

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "voice"))
from run_trial import check_environment, wait_line  # noqa: E402


class VoiceTrialTest(unittest.TestCase):
    def setUp(self):
        self.env = dict(
            WINEPREFIX="/tmp/test",
            DISPLAY=":137",
            PULSE_SERVER="unix:/tmp/test/native",
            PULSE_SOURCE="synthetic",
            WINEDLLOVERRIDES="winealsa.drv,wineoss.drv=d",
        )
        self.sources = ["synthetic", "test_out.monitor"]

    def test_isolated_setup(self):
        check_environment(self.env, 1, self.sources)

    def test_missing_isolation(self):
        for key in self.env:
            with self.subTest(key=key), self.assertRaises(ValueError):
                check_environment({**self.env, key: ""}, 1, self.sources)
        with self.assertRaises(ValueError):
            check_environment(self.env, 2, self.sources)

    def test_extra_or_missing_device(self):
        for names in ([], ["synthetic"], self.sources + ["microphone"]):
            with self.subTest(names=names), self.assertRaises(ValueError):
                check_environment(self.env, 1, names)

    @unittest.skipUnless(sys.platform == "linux", "Linux pipe selectors")
    def test_marker_and_unexpected_eof(self):
        reader, writer = os.pipe()
        with os.fdopen(writer, "wb") as stream:
            stream.write(b"rpc_exports=ok\nstart_rc=0\n")
        with os.fdopen(reader, "rb", buffering=0) as stream:
            process = Mock(stdout=stream)
            wait_line(process, b"start_rc=", 1)
            with self.assertRaises(RuntimeError):
                wait_line(process, b"observed_mask=", 1)
