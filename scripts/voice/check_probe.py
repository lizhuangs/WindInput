"""在 Windows 或独立 Wine 前缀下对已编译探针做黑盒检查。"""
import argparse
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("probe", type=Path)
    parser.add_argument("dll", type=Path)
    parser.add_argument("--wine", default="wine64")
    parser.add_argument("--service", choices=("running", "absent"), required=True)
    args = parser.parse_args()
    dll = args.dll.resolve(strict=True)
    command = [str(args.probe.resolve(strict=True))]
    if os.name == "nt":
        drive = None
    else:
        prefix = os.environ.get("WINEPREFIX")
        if not prefix:
            parser.error("Set WINEPREFIX to an isolated prefix")
        drive = (Path(prefix) / "drive_c").resolve(strict=True)
        if not dll.is_relative_to(drive):
            parser.error("Place the DLL under WINEPREFIX/drive_c")
        command.insert(0, args.wine)

    def windows_path(path):
        return str(path) if drive is None else "C:/" + path.relative_to(drive).as_posix()

    def check(code, expected, *argv):
        result = subprocess.run(
            command + list(argv), capture_output=True, timeout=45, check=False
        )
        output = result.stdout if code == 0 else result.stderr
        if result.returncode != code or not re.search(expected, output, re.MULTILINE):
            raise RuntimeError(f"Expected {code} / {expected!r}, got {result.returncode}")

    path = windows_path(dll)
    check(1, rb"^usage:", path, "--start")
    check(1, rb"^usage:", path, "--trial-stop")
    check(1, rb"^usage:", path, "--trial-cancel")
    check(1, rb"^absolute_drive_path_required", "relative.dll")
    with tempfile.TemporaryDirectory(dir=drive) as temp:
        fake = Path(temp) / "invalid.dll"
        check(2, rb"^open_failed=", windows_path(fake))
        # 同长度的全零文件也必须在加载 DLL 前被拒绝。
        fake.write_bytes(bytes(3513744))
        check(2, rb"^build_check_failed", windows_path(fake))
    check(0, rb"^rpc_exports=ok\r?\n\Z", path)
    if args.service == "absent":
        check(5, rb"^pipe_unavailable=2\r?$", path, "--query")
    else:
        for _ in range(20):
            check(0, rb"^voice_state=0x[0-9A-F]{4}\r?$", path, "--query")
    print(f"probe checks passed (service={args.service})")


if __name__ == "__main__":
    try:
        main()
    except (OSError, RuntimeError, subprocess.TimeoutExpired) as error:
        sys.exit(str(error))
