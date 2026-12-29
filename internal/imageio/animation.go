package imageio

import (
	"encoding/binary"
	"io"
	"os"
)

// AnimationFormat reports animation containers, including single-frame GIFs.
// Inspect chunks by boundary. A text chunk may itself contain the bytes "acTL".
func AnimationFormat(path string) (string, error) {
	f, err := os.Open(path)
	if err != nil {
		return "", err
	}
	defer f.Close()
	var h [21]byte
	n, err := io.ReadFull(f, h[:])
	if err != nil && err != io.ErrUnexpectedEOF && err != io.EOF {
		return "", err
	}
	switch {
	case string(h[:6]) == "GIF87a" || string(h[:6]) == "GIF89a":
		return "gif", nil
	case n == 21 && string(h[:4]) == "RIFF" && string(h[8:16]) == "WEBPVP8X" && h[20]&2 != 0:
		return "webp", nil
	case string(h[:8]) == "\x89PNG\r\n\x1a\n":
		for off := int64(8); ; {
			if _, err = f.ReadAt(h[:8], off); err != nil {
				return "", err
			}
			switch string(h[4:8]) {
			case "acTL":
				return "apng", nil
			case "IDAT", "IEND":
				return "", nil
			}
			off += 12 + int64(binary.BigEndian.Uint32(h[:4]))
		}
	}
	return "", nil
}
