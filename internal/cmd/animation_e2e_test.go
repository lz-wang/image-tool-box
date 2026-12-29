package cmd

import (
	"bytes"
	"encoding/binary"
	"encoding/json"
	"hash/crc32"
	"image"
	"image/color"
	"image/gif"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

func TestAnimationE2E(t *testing.T) {
	exe, dir := buildE2EBinary(t), t.TempDir()
	run := func(success bool, args ...string) string {
		t.Helper()
		out, stderr, rc := runE2E(t, exe, dir, args...)
		if (rc == 0) != success {
			t.Fatalf("%v: %d %s %s", args, rc, out, stderr)
		}
		return out
	}
	read := func(name string) []byte {
		t.Helper()
		b, err := os.ReadFile(filepath.Join(dir, name))
		if err != nil {
			t.Fatal(err)
		}
		return b
	}
	write := func(name string, b []byte) {
		t.Helper()
		if err := os.WriteFile(filepath.Join(dir, name), b, 0600); err != nil {
			t.Fatal(err)
		}
	}
	palette := color.Palette{color.Black, color.White}
	var buf bytes.Buffer
	g := &gif.GIF{Delay: []int{8, 12, 20}, LoopCount: 1}
	for i := range 3 {
		im := image.NewPaletted(image.Rect(0, 0, 32, 24), palette)
		im.SetColorIndex(i, i, 1)
		g.Image = append(g.Image, im)
	}
	if err := gif.EncodeAll(&buf, g); err != nil {
		t.Fatal(err)
	}
	write("a.gif", buf.Bytes())
	run(true, "convert", "--lossless", "a.gif", "b.webp")
	run(true, "convert", "b.webp", "c.png")
	for _, name := range []string{"a.gif", "b.webp", "c.png"} {
		out := run(true, "compress", "--in-place", "--format", "json", name)
		doc := decodeSingleJSON(t, out)
		if !strings.HasPrefix(doc["processor"].(string), "animation-") {
			t.Fatal(doc)
		}
		info := decodeSingleJSON(t, run(true, "inspect", "--format", "json", "--strict", "--frames", name))["image"].(map[string]any)
		if info["frame_count"] != json.Number("3") || info["loop_count"] != json.Number("2") || info["duration_ms"] != json.Number("400") || info["variable_frame_rate"] != true {
			t.Fatal(info)
		}
	}
	run(true, "animation", "extract", "--frame", "0", "c.png", "still.png")
	run(false, "convert", "b.webp", "lost.jpg")
	run(false, "compare", "--psnr", "b.webp", "still.png")
	run(true, "animation", "split", "a.gif", "frames")
	run(true, "animation", "create", "--fps", "10", "frames", "original.apng")
	run(true, "animation", "speed", "--factor", "2", "original.apng", "fast.webp")
	run(true, "animation", "trim", "--duration", "100ms", "fast.webp", "short.gif")
	run(true, "animation", "loop", "--loop", "3", "short.gif", "loop.gif")
	run(true, "animation", "reverse", "loop.gif", "reverse.gif")
	run(false, "compare", "--psnr", "short.gif", "loop.gif")
	write("frames/frame-000002.png", read("still.png"))
	run(true, "animation", "create", "frames", "changed.apng")
	if out := run(true, "compare", "--psnr", "original.apng", "changed.apng"); strings.Contains(out, "+Inf") || !strings.Contains(out, "Frames: 3") {
		t.Fatal(out)
	}
	if out := run(true, "compare", "--psnr", "original.apng", "original.apng"); !strings.Contains(out, "+Inf") {
		t.Fatal(out)
	}
	// Keep valid chunk checksums. Only the second frame's zlib data is invalid.
	damaged := read("c.png")
	offset := bytes.Index(damaged, []byte("fdAT"))
	if offset < 4 {
		t.Fatal("missing fdAT")
	}
	size := int(binary.BigEndian.Uint32(damaged[offset-4:]))
	damaged[offset+8] ^= 0xff
	binary.BigEndian.PutUint32(damaged[offset+4+size:], crc32.ChecksumIEEE(damaged[offset:offset+4+size]))
	write("broken.png", damaged)
	run(false, "inspect", "--strict", "--full-decode", "broken.png")
	info := decodeSingleJSON(t, run(true, "inspect", "--frames", "--format", "json", "broken.png"))["image"].(map[string]any)
	if info["full_decode_ok"] != false || info["frame_count"] != nil || info["frames"] != nil {
		t.Fatal(info)
	}
	run(false, "compress", "--in-place", "broken.png")
	write("protected.png", []byte("keep"))
	run(false, "resize", "--width", "16", "broken.png", "protected.png")
	if !bytes.Equal(read("broken.png"), damaged) || string(read("protected.png")) != "keep" {
		t.Fatal("lost existing data")
	}
	run(false, "animation", "split", "broken.png", "incomplete")
	if _, err := os.Stat(filepath.Join(dir, "incomplete")); !os.IsNotExist(err) {
		t.Fatal("published partial frames")
	}
}
