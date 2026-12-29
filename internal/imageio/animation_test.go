package imageio

import (
	"bytes"
	"encoding/binary"
	"hash/crc32"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"testing"
)

func TestAnimationFormatPNGChunks(t *testing.T) {
	var src bytes.Buffer
	if err := png.Encode(&src, image.NewNRGBA(image.Rect(0, 0, 1, 1))); err != nil {
		t.Fatal(err)
	}
	for _, tc := range []struct{ name, want string }{{"tEXt", ""}, {"acTL", "apng"}} {
		t.Run(tc.name, func(t *testing.T) {
			var b bytes.Buffer
			b.Write(src.Bytes()[:33])
			data := []byte(tc.name + "acTL0000")
			binary.Write(&b, binary.BigEndian, uint32(8))
			b.Write(data)
			binary.Write(&b, binary.BigEndian, crc32.ChecksumIEEE(data))
			b.Write(src.Bytes()[33:])
			path := filepath.Join(t.TempDir(), "disguised.jpg")
			if err := os.WriteFile(path, b.Bytes(), 0600); err != nil {
				t.Fatal(err)
			}
			if got, err := AnimationFormat(path); err != nil || got != tc.want {
				t.Fatalf("%s: %v", got, err)
			}
			if _, err := OpenStatic(path); (err != nil) != (tc.want != "") {
				t.Fatalf("OpenStatic: %v", err)
			}
		})
	}
}
