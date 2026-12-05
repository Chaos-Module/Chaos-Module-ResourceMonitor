"""Generate the Cube icon for the resource monitor."""

from pathlib import Path
import struct
import sys


def main(destination: Path) -> None:
    size = 90
    pixels = bytearray(struct.pack("<IHHI", 0x1019, size, size, size * 4))
    for y in range(size):
        for x in range(size):
            if (2 * x - 89) ** 2 + (2 * y - 89) ** 2 > size ** 2:
                color = (0, 0, 0, 0)
            elif any(left <= x < left + 10 and top <= y < 66
                     for left, top in ((24, 48), (40, 36), (56, 24))):
                color = (233, 245, 251, 255)
            else:
                color = (62, 42, 34, 255)
            pixels.extend(color)
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(pixels)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
