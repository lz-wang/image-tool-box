package animation

import (
	"errors"
	"image"
	"imagetoolbox/internal/imageio"
	"os"
	"path/filepath"
	"testing"
	"time"
)

func TestRoundtrip(t *testing.T) {
	input := gifFixture(t)
	s, err := Open(input, Runtime{})
	if err != nil {
		t.Fatal(err)
	}
	for _, kind := range []string{"webp", "apng", "png", "gif"} {
		t.Run(kind, func(t *testing.T) {
			path := filepath.Join(t.TempDir(), "result."+kind)
			if err := s.Save(path, EncodeOptions{Lossless: true}); err != nil {
				t.Fatal(err)
			}
			other, err := Open(path, Runtime{})
			if err != nil {
				t.Fatal(err)
			}
			p, q := s.Player(), other.Player()
			for i := range s.Frames {
				a, err := p.Next()
				if err != nil {
					t.Fatal(err)
				}
				b, err := q.Next()
				if err != nil {
					t.Fatal(err)
				}
				for y := range s.Height {
					for x := range s.Width {
						if a.NRGBAAt(x, y) != b.NRGBAAt(x, y) {
							t.Fatalf("frame %d pixel %d,%d: %v vs %v", i, x, y, a.NRGBAAt(x, y), b.NRGBAAt(x, y))
						}
					}
				}
			}
			if kind != "gif" && other.Frames[1].Rect == image.Rect(0, 0, s.Width, s.Height) {
				t.Fatal("expected a patch")
			}
			if err := s.Save(path, EncodeOptions{Apply: func(image.Image) (image.Image, error) { return nil, ErrInvalid }}); err == nil {
				t.Fatal("missing error")
			}
			if _, err = os.Stat(path); err != nil {
				t.Fatal(err)
			}
		})
	}
}

func TestEditSequence(t *testing.T) {
	src := gifFixture(t)
	dir := t.TempDir()
	frames := filepath.Join(dir, "frames")
	if err := Edit("split", src, frames, EditOptions{}); err != nil {
		t.Fatal(err)
	}
	if err := Edit("split", src, frames, EditOptions{}); err == nil {
		t.Fatal("existing directory")
	}
	if err := Edit("create", frames, filepath.Join(frames, "frame-000000.png"), EditOptions{FPS: 12}); !errors.Is(err, imageio.ErrSameFile) {
		t.Fatal(err)
	}
	for _, tc := range []struct {
		op, src, ext string
		opts         EditOptions
		count, loop  int
		total        time.Duration
	}{
		{"create", frames, "gif", EditOptions{FPS: 12}, 3, 0, 250 * time.Millisecond},
		{"speed", src, "webp", EditOptions{Factor: 2}, 3, 3, 300 * time.Millisecond},
		{"trim", src, "apng", EditOptions{Start: 150 * time.Millisecond, Duration: 200 * time.Millisecond}, 2, 3, 200 * time.Millisecond},
		{"loop", src, "gif", EditOptions{Loop: 1}, 3, 1, 600 * time.Millisecond},
		{"reverse", src, "png", EditOptions{}, 3, 3, 600 * time.Millisecond},
	} {
		t.Run(tc.op, func(t *testing.T) {
			output := filepath.Join(dir, tc.op+"."+tc.ext)
			if err := Edit(tc.op, tc.src, output, tc.opts); err != nil {
				t.Fatal(err)
			}
			s, err := Open(output, Runtime{})
			if err != nil {
				t.Fatal(err)
			}
			if len(s.Frames) != tc.count || s.Loop != tc.loop || s.Duration() != tc.total {
				t.Fatal(s)
			}
			if tc.op == "reverse" && s.Frames[0].Delay != 300*time.Millisecond {
				t.Fatal("wrong reverse order")
			}
		})
	}
	at := 100 * time.Millisecond
	dst := filepath.Join(dir, "first.png")
	if err := Edit("extract", src, dst, EditOptions{Time: &at}); err != nil {
		t.Fatal(err)
	}
	im, err := imageio.OpenStatic(dst)
	if err != nil {
		t.Fatal(err)
	}
	_, g, _, _ := im.At(1, 0).RGBA()
	if g != 65535 {
		t.Fatal("offset frame not composited")
	}
}
