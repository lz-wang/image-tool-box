package animation

import (
	"bytes"
	"context"
	"errors"
	"image"
	"image/color"
	"image/gif"
	"image/png"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func fixture(t *testing.T, data []byte) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "input.bin")
	if err := os.WriteFile(path, data, 0600); err != nil {
		t.Fatal(err)
	}
	return path
}

func gifFixture(t *testing.T) string {
	t.Helper()
	palette := color.Palette{color.Transparent, color.RGBA{255, 0, 0, 255}, color.RGBA{0, 255, 0, 255}}
	g := &gif.GIF{Config: image.Config{ColorModel: palette, Width: 4, Height: 3}, LoopCount: 2, Delay: []int{10, 20, 30}, Disposal: []byte{1, 3, 2}}
	for i, r := range []image.Rectangle{image.Rect(0, 0, 4, 3), image.Rect(1, 0, 2, 1), image.Rect(2, 1, 4, 3)} {
		p := image.NewPaletted(r, palette)
		for j := range p.Pix {
			p.Pix[j] = byte(min(i+1, 2))
		}
		g.Image = append(g.Image, p)
	}
	var buf bytes.Buffer
	if err := gif.EncodeAll(&buf, g); err != nil {
		t.Fatal(err)
	}
	return fixture(t, buf.Bytes())
}

func TestGIFPlayer(t *testing.T) {
	path := gifFixture(t)
	s, err := Open(path, Runtime{})
	if err != nil {
		t.Fatal(err)
	}
	if s.Loop != 3 || s.Duration() != 600*time.Millisecond {
		t.Fatal(s)
	}
	p := s.Player()
	for i, want := range []uint8{0, 255, 0} {
		im, err := p.Next()
		if err != nil {
			t.Fatal(err)
		}
		if im.NRGBAAt(1, 0).G != want || im.NRGBAAt(0, 0).R != 255 {
			t.Fatalf("frame %d", i)
		}
	}
	if _, err = Open(path, Runtime{MaxWorkingBytes: 8}); !errors.Is(err, ErrLimit) {
		t.Fatal(err)
	}
	ctx, cancel := context.WithCancel(context.Background())
	seq, err := Open(path, Runtime{Context: ctx})
	if err != nil {
		t.Fatal(err)
	}
	cancel()
	if !errors.Is(seq.Validate(), context.Canceled) {
		t.Fatal("missing cancellation")
	}
}

func TestAPNGPosterAndDamage(t *testing.T) {
	var src bytes.Buffer
	if err := png.Encode(&src, image.NewNRGBA(image.Rect(0, 0, 3, 2))); err != nil {
		t.Fatal(err)
	}
	b := src.Bytes()
	for _, damage := range []bool{false, true} {
		var dst bytes.Buffer
		dst.Write(b[:33])
		pngChunk(&dst, "acTL", []byte{0, 0, 0, 2, 0, 0, 0, 4})
		dst.Write(b[33 : len(b)-12])
		for i := range 2 {
			ctrl := make([]byte, 26)
			ctrl[3] = byte(i * 2)
			ctrl[7] = 3
			ctrl[11] = 2
			ctrl[21] = 1
			ctrl[23] = 4
			pngChunk(&dst, "fcTL", ctrl)
			data := append([]byte{0, 0, 0, byte(i*2 + 1)}, b[41:len(b)-16]...)
			if damage && i == 1 {
				data[5] ^= 0xff
			}
			pngChunk(&dst, "fdAT", data)
		}
		pngChunk(&dst, "IEND", nil)
		seq, err := Open(fixture(t, dst.Bytes()), Runtime{})
		if err != nil {
			t.Fatal(err)
		}
		if seq.fallback == nil || seq.Loop != 4 || seq.Duration() != 500*time.Millisecond {
			t.Fatal(seq)
		}
		if err = seq.Validate(); (err != nil) != damage {
			t.Fatalf("damaged=%v: %v", damage, err)
		}
	}
}
