import gzip
import io
import tarfile
import tempfile
import unittest
from pathlib import Path

from device_packages import unsign


def part(name, contents, timestamps):
    output = io.BytesIO()
    with tarfile.open(fileobj=output, mode="w:", format=tarfile.PAX_FORMAT) as archive:
        member = tarfile.TarInfo(name)
        member.size = len(contents)
        if timestamps:
            member.pax_headers = {"ctime": "0", "atime": "0"}
        archive.addfile(member, io.BytesIO(contents))
    return gzip.compress(output.getvalue())


class DevicePackageTest(unittest.TestCase):
    def test_abuild_timestamp_headers_and_plain_headers(self):
        info = b"pkgname = cheip-device-example\npkgver = 1-r0\narch = noarch\n"
        with tempfile.TemporaryDirectory() as tmp:
            source, dest = (Path(tmp) / name for name in ("input.apk", "output.apk"))
            for timestamps in (False, True):
                with self.subTest(timestamps=timestamps):
                    rest = part(".PKGINFO", info, timestamps) + part("etc/example", b"", timestamps)
                    source.write_bytes(part(".SIGN.RSA.test.pub", b"test", timestamps) + rest)
                    unsign(source, dest, "example")
                    self.assertEqual(dest.read_bytes(), rest)
                    with self.assertRaisesRegex(SystemExit, "pkgname"):
                        unsign(source, dest, "another-device")


if __name__ == "__main__":
    unittest.main()
