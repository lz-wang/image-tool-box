package animation

import (
	"errors"
	"image"
	"image/color"
	"os"
	"path/filepath"
	"testing"
	"time"

	"imagetoolbox/internal/imageio"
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

func TestAlphaAndPatchRoundtrip(t *testing.T) {
	for _, kind := range []string{"apng", "webp", "gif", "lossy.webp"} {
		t.Run(kind, func(t *testing.T) {
			s := &Sequence{Width: 17, Height: 19}
			for i := range 3 {
				f := Frame{Rect: image.Rect(0, 0, 17, 19), Delay: 100 * time.Millisecond, Blend: "source"}
				f.decode = func() (image.Image, error) {
					im := image.NewNRGBA(f.Rect)
					a := uint8(255)
					if kind != "gif" {
						a = 127
					}
					im.SetNRGBA(3+i, 5, color.NRGBA{R: 200, G: 147, B: 91, A: a})
					return im, nil
				}
				if err := s.add(f); err != nil {
					t.Fatal(err)
				}
			}
			path := filepath.Join(t.TempDir(), "sequence."+kind)
			if err := s.Save(path, EncodeOptions{Lossless: kind != "lossy.webp"}); err != nil {
				t.Fatal(err)
			}
			seq, err := Open(path, Runtime{})
			if err != nil {
				t.Fatal(err)
			}
			p := seq.Player()
			for i := range seq.Frames {
				im, err := p.Next()
				if err != nil {
					t.Fatal(err)
				}
				expected := uint8(127)
				if kind == "gif" {
					expected = 255
				}
				if im.NRGBAAt(2+i, 5).A != 0 || im.NRGBAAt(3+i, 5).A != expected {
					t.Fatalf("frame %d: %+v %+v", i, im.NRGBAAt(2+i, 5), im.NRGBAAt(3+i, 5))
				}
			}
		})
	}
}

func TestAnimationLimits(t *testing.T) {
	rt := Runtime{}
	for _, v := range [][3]int{{1, 1, MaxFrames + 1}, {2000, 2000, 200}, {65536, 1, 1}, {8192, 8192, 1}} {
		if !errors.Is(rt.Admit(v[0], v[1], v[2], 0), ErrLimit) {
			t.Fatal(v)
		}
	}
	src := gifFixture(t)
	if err := Edit("speed", src, filepath.Join(t.TempDir(), "out.webp"), EditOptions{Factor: 0.00001}); !errors.Is(err, ErrLimit) {
		t.Fatal(err)
	}
}
