"""离线验证私有桌面和音频交付约束，不访问本机输入设备或剪贴板。"""
import io
import unittest
from pathlib import Path
from unittest.mock import Mock, patch

import linux_voice as voice


class VoiceTests(unittest.TestCase):
    def test_audio_requires_active_vendor_stream(self):
        with patch("subprocess.check_output") as pactl:
            for stream, active in [
                (b'[]', False),
                (b'[{"properties":{"application.name":"other"}}]', False),
                (b'[{"properties":{"application.name":"ImeService.exe"},"corked":true}]', False),
                (b'[{"properties":{"application.name":"ImeService.exe"},"corked":false}]', True),
            ]:
                pactl.return_value = stream
                self.assertEqual(voice.recording(), active)

    def test_control_fails_closed_on_eof_cancel_and_unknown(self):
        with patch("select.select", return_value=([0], [], [])), patch("os.read") as read:
            for command in [b"", b"cancel\n", b"stop", b"stop\nstop\n"]:
                read.return_value = command
                with self.assertRaises(RuntimeError):
                    voice.control(0)
            read.return_value = b"stop\n"
            self.assertEqual(voice.control(0), "stop")
        with patch("select.select", return_value=([], [], [])):
            self.assertIsNone(voice.control(0))

    def test_retries_only_before_keypress(self):
        service = Mock()
        service.poll.return_value = None
        first, second = Mock(), Mock()
        first.stdout = io.BytesIO()
        first.wait.return_value = 3
        second.stdout = io.BytesIO(b"host_focus=ready\r\n")
        with patch("linux_voice.control", return_value=None), patch("subprocess.Popen") as spawn, \
                patch("select.select") as wait:
            spawn.side_effect = [first, second]
            wait.side_effect = [([first.stdout], [], []), ([second.stdout], [], [])]
            self.assertIs(voice.start_host("wine", Path("/"), service), second)
            self.assertEqual(spawn.call_count, 2)

    def test_host_cancel_never_starts_recording(self):
        service = Mock()
        service.poll.return_value = None
        with patch("linux_voice.control", return_value=None), patch("subprocess.Popen") as spawn, \
                patch("select.select", return_value=([0], [], [])):
            with self.assertRaises(RuntimeError):
                voice.start_host("wine", Path("/"), service)
            self.assertEqual(spawn.call_count, 1)

    def simulate(self, result, *, active=False, status=0, cancel=False, late_idle=False,
                 cancel_after_result=False):
        helper = Mock()
        helper.poll.return_value = None
        helper.communicate.return_value = (result, None)
        helper.returncode = status
        display = Mock()
        display.poll.return_value = None
        output = io.BytesIO()
        key = Mock()
        commands = [None] * 4 + [RuntimeError("Cancelled") if cancel else "stop", None]
        if cancel_after_result:
            commands.append(RuntimeError("Cancelled"))
        audio = iter([False, False, True, active or late_idle])
        ticks = iter(range(1000))
        with patch("linux_voice.check_build"), patch("linux_voice.start_host", return_value=helper), \
                patch("linux_voice.start_service", return_value=helper), patch("subprocess.run"), \
                patch("linux_voice.alt_key", return_value=key), patch("sys.stdout", buffer=output), \
                patch("linux_voice.recording", side_effect=lambda: next(audio, active)), \
                patch("time.monotonic", side_effect=lambda: next(ticks)), \
                patch("select.select", return_value=([helper.stdout], [], [])), \
                patch("linux_voice.control", side_effect=commands + [None] * 30):
            try:
                voice.capture(Path("/"), "wine", display)
            finally:
                self.assertEqual([call.args for call in key.call_args_list], [(True,), (False,)])
        return output.getvalue()

    def test_cancel_while_opening_display_never_presses_alt(self):
        helper = Mock()
        helper.poll.return_value = None
        with patch("linux_voice.check_build"), patch("linux_voice.start_host", return_value=helper), \
                patch("linux_voice.start_service", return_value=helper), patch("subprocess.run"), \
                patch("linux_voice.recording", return_value=False), patch("linux_voice.alt_key") as key, \
                patch("linux_voice.control", side_effect=[None, None, None, RuntimeError("Cancelled")]):
            with self.assertRaisesRegex(RuntimeError, "Cancelled"):
                voice.capture(Path("/"), "wine", helper)
            key.return_value.assert_not_called()

    def test_only_final_text_after_mic_release(self):
        reply = "final 风".encode()
        self.assertEqual(self.simulate(reply), reply)
        self.assertEqual(self.simulate(reply, late_idle=True), reply)
        with self.assertRaisesRegex(RuntimeError, "Cancelled"):
            self.simulate(reply, late_idle=True, cancel_after_result=True)
        for opts in [dict(active=True), dict(status=1), dict(cancel=True)]:
            with self.assertRaises(RuntimeError):
                self.simulate(reply, **opts)

    def test_rejects_malformed_result(self):
        for bad in [b"", b"partial ab", b"final  ", b"final a\nfinal b", b"final a\x00b",
                    b"final " + b"x" * 65537, b"final \xff", b"final a\tb", b"final a\x1bb",
                    b"final a\x7fb"]:
            with self.assertRaises((ValueError, RuntimeError)):
                self.simulate(bad)

    def test_restart_only_if_service_exited_before_capture(self):
        with patch("linux_voice.control", return_value=None), patch("subprocess.Popen") as spawn, \
                patch("subprocess.run") as query:
            query.return_value.returncode = 0
            spawn.return_value.poll.side_effect = [1, None]
            self.assertIs(voice.start_service("wine", Path("/")), spawn.return_value)
            self.assertEqual(spawn.call_count, 2)
            query.return_value.returncode = 1
            with self.assertRaises(RuntimeError):
                voice.start_service("wine", Path("/"))
            self.assertEqual(spawn.call_count, 2)

    def test_prepare_refuses_existing_prefix(self):
        with patch("linux_voice.check_build"), patch("subprocess.run") as execute:
            with self.assertRaises(ValueError):
                voice.prepare(Path.cwd(), Path.cwd(), Path(__file__), "wine")
            execute.assert_not_called()


if __name__ == "__main__":
    unittest.main()
