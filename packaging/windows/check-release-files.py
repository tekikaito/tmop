"""Checks the Windows files a signed release is about to publish (release.yml, #436).

    python3 packaging/windows/check-release-files.py <dist> <tag>

Per architecture, the bare exe and the TMOP.exe in every zip must be the same file and carry an
Authenticode signature. Whether Windows trusts that signature is checked where the files are built
(check-signatures.ps1), because only Windows can tell.
"""
import pathlib
import struct
import sys
import zipfile


def is_signed(pe: bytes) -> bool:
    """True if the PE file has a certificate table (data directory 4) that lies inside the file."""
    try:
        header = struct.unpack_from("<I", pe, 0x3C)[0]
        magic = struct.unpack_from("<H", pe, header + 24)[0]
        if pe[header:header + 4] != b"PE\0\0" or magic != 0x20B:
            return False
        offset, size = struct.unpack_from("<II", pe, header + 24 + 112 + 4 * 8)
    except struct.error:
        return False
    return size > 0 and offset > 0 and offset + size <= len(pe)


def problems(dist: pathlib.Path, tag: str) -> list:
    found = []
    zips = {
        "x64": [f"TMOP-{tag}-windows-x64.zip", f"TMOP-{tag}-windows-x64-server.zip", "TMOP-windows-x64-server.zip"],
        "arm64": [f"TMOP-{tag}-windows-arm64.zip"],
    }
    for arch, names in zips.items():
        bare = (dist / f"TMOP-windows-{arch}.exe").read_bytes()
        if not is_signed(bare):
            found.append(f"TMOP-windows-{arch}.exe is not signed")
        for name in names:
            with zipfile.ZipFile(dist / name) as z:
                if z.read("TMOP.exe") != bare:
                    found.append(f"TMOP.exe in {name} is not the same as TMOP-windows-{arch}.exe")
    return found


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    result = problems(pathlib.Path(sys.argv[1]), sys.argv[2])
    for line in result:
        print(f"::error::{line}")
    if result:
        sys.exit(1)
    print("Every Windows file holds the signed TMOP.exe of its architecture.")
