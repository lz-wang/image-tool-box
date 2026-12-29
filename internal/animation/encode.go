package animation

import (
	"bytes"
	"fmt"
	"image"
	"image/draw"
	"os"
	"path/filepath"
	"strings"
	"time"

	"imagetoolbox/internal/imageio"
)

type Transform func(image.Image) (image.Image, error)

type EncodeOptions struct {
	Quality       int
	Lossless      bool
	Width, Height int
	Apply         Transform
}

func Target(path string) (string, error) {
	switch strings.ToLower(filepath.Ext(path)) {
	case ".gif":
		return "gif", nil
	case ".webp":
		return "webp", nil
	case ".png", ".apng":
		return "apng", nil
	}
	return "", fmt.Errorf("%w: choose GIF, WebP or APNG, or extract one frame", imageio.ErrUnsupportedFormat)
}

// Stage also protects existing files against a failed encoder or a damaged last frame.
func Stage(path string, write func(*os.File) error) error {
	if err := os.MkdirAll(filepath.Dir(path), 0755); err != nil {
		return &imageio.OutputError{Err: err}
	}
	f, err := os.CreateTemp(filepath.Dir(path), ".itb-animation-*")
	if err != nil {
		return &imageio.OutputError{Err: err}
	}
	defer os.Remove(f.Name())
	defer f.Close()
	if err = write(f); err != nil {
		return err
	}
	if st, e := os.Stat(path); e == nil && st.Mode().IsRegular() {
		err = f.Chmod(st.Mode().Perm())
	}
	if err == nil {
		err = f.Close()
	}
	if err == nil {
		err = os.Rename(f.Name(), path)
	}
	if err != nil {
		return &imageio.OutputError{Err: err}
	}
	return nil
}

// ForTransform keeps the existing static GIF contract for single-image inputs.
func ForTransform(input, output string, rt Runtime) (*Sequence, error) {
	if err := imageio.RejectSameFile(input, output); err != nil {
		return nil, err
	}
	s, err := Open(input, rt)
	if err == nil && s != nil && s.Format == "gif" && len(s.Frames) == 1 {
		return nil, fmt.Errorf("%w: single-frame gif", imageio.ErrUnsupportedFormat)
	}
	return s, err
}

func (s *Sequence) Save(path string, opts EncodeOptions) error {
	kind, err := Target(path)
	if err != nil {
		return err
	}
	return Stage(path, func(f *os.File) error { return s.Encode(f, kind, opts) })
}

// streamEncoder keeps only one previous canvas for lossless rectangle optimization.
type streamEncoder struct {
	out               *os.File
	w, h, loop, count int
	seq               uint32
	kind              string
	opts              EncodeOptions
	prev              *image.NRGBA
	webpAlpha         bool
}

func (s *Sequence) Encode(out *os.File, kind string, o EncodeOptions) error {
	if o.Width == 0 && o.Height == 0 {
		o.Width = s.Width
		o.Height = s.Height
	}
	if o.Quality == 0 {
		o.Quality = 100
	}
	if o.Quality < 1 || o.Quality > 100 || s.Loop < 0 || s.Duration() > MaxDuration {
		return ErrInvalid
	}
	if kind == "apng" && s.Loop > 0x7fffffff {
		return ErrInvalid
	}
	if err := s.runtime.Admit(o.Width, o.Height, len(s.Frames), s.bytes+8*int64(s.Width)*int64(s.Height)); err != nil {
		return err
	}
	e := streamEncoder{out: out, w: o.Width, h: o.Height, loop: s.Loop, count: len(s.Frames), kind: kind, opts: o}
	var header bytes.Buffer
	switch kind {
	case "gif":
		if s.Loop > 65536 {
			return ErrInvalid
		}
		e.gifHeader(&header)
	case "apng":
		e.pngHeader(&header)
	case "webp":
		if s.Loop > 65535 || e.w > 16383 || e.h > 16383 {
			return ErrLimit
		}
		e.webpHeader(&header)
	default:
		return imageio.ErrUnsupportedFormat
	}
	if _, err := out.Write(header.Bytes()); err != nil {
		return &imageio.OutputError{Err: err}
	}
	render := func(im image.Image) (image.Image, error) {
		var err error
		if o.Apply != nil {
			im, err = o.Apply(im)
			if err != nil {
				return nil, err
			}
		}
		if im.Bounds() != image.Rect(0, 0, e.w, e.h) {
			return nil, fmt.Errorf("%w: unexpected output size", ErrInvalid)
		}
		return im, nil
	}
	poster := kind == "apng" && s.fallback != nil
	if poster {
		im, err := s.fallback()
		if err != nil {
			return err
		}
		im, err = render(im)
		if err != nil {
			return err
		}
		if err = e.pngFrame(im, Frame{}, true, true); err != nil {
			return err
		}
	}
	// Quantize the cumulative timeline so rounding does not drift over long sequences.
	var elapsed, encoded time.Duration
	delays := make([]time.Duration, len(s.Frames))
	player := s.Player()
	for i, fr := range s.Frames {
		if kind == "gif" || kind == "webp" {
			unit := time.Millisecond
			if kind == "gif" {
				unit *= 10
			}
			elapsed += fr.Delay
			d := elapsed.Round(unit) - encoded
			if fr.Delay > 0 && d <= 0 {
				return fmt.Errorf("%w: frame %d is too short for %s", ErrInvalid, i+1, kind)
			}
			fr.Delay = d
			encoded += d
		}
		delays[i] = fr.Delay
		canvas, err := player.Next()
		if err != nil {
			return err
		}
		im, err := render(canvas)
		if err != nil {
			return err
		}
		if err = s.runtime.check(); err != nil {
			return err
		}
		if kind == "apng" || kind == "webp" && o.Lossless {
			im = e.changed(im)
		}
		switch kind {
		case "gif":
			err = e.gifFrame(im, fr.Delay)
		case "webp":
			err = e.webpFrame(im, fr.Delay)
		case "apng":
			err = e.pngFrame(im, fr, i == 0 && !poster, false)
		}
		if err != nil {
			return fmt.Errorf("encode frame %d: %w", i+1, err)
		}
		if n, err := out.Seek(0, 1); err != nil {
			return err
		} else if n > MaxInput {
			return ErrLimit
		}
	}
	switch kind {
	case "gif":
		if _, err := out.Write([]byte{0x3b}); err != nil {
			return err
		}
	case "apng":
		var end bytes.Buffer
		pngChunk(&end, "IEND", nil)
		if _, err := out.Write(end.Bytes()); err != nil {
			return err
		}
	case "webp":
		n, err := out.Seek(0, 1)
		if err != nil {
			return err
		}
		if e.webpAlpha {
			if _, err = out.WriteAt([]byte{0x12}, 20); err != nil {
				return err
			}
		}
		var size [4]byte
		le.PutUint32(size[:], uint32(n-8))
		if _, err = out.WriteAt(size[:], 4); err != nil {
			return err
		}
	}
	return s.verify(out.Name(), &e, delays)
}

func (s *Sequence) verify(path string, e *streamEncoder, delays []time.Duration) error {
	check, err := Open(path, s.runtime)
	if err != nil {
		return fmt.Errorf("verify animation: %w", err)
	}
	if check == nil || check.Format != e.kind || check.Width != e.w || check.Height != e.h || check.Loop != e.loop || len(check.Frames) != e.count {
		return fmt.Errorf("%w: animation metadata changed", ErrInvalid)
	}
	for i, f := range check.Frames {
		d := delays[i]
		if e.kind == "apng" {
			n, den := fraction(s.Frames[i])
			d = time.Second * time.Duration(n) / time.Duration(den)
		}
		if f.Delay != d {
			return fmt.Errorf("%w: frame %d duration changed", ErrInvalid, i+1)
		}
	}
	return check.Validate()
}

func (e *streamEncoder) changed(im image.Image) image.Image {
	b := im.Bounds()
	cur, ok := im.(*image.NRGBA)
	if !ok {
		cur = image.NewNRGBA(b)
		draw.Draw(cur, b, im, b.Min, draw.Src)
	}
	r := b
	if e.prev != nil {
		minx, miny, maxx, maxy := b.Dx(), b.Dy(), -1, -1
		for y := range b.Dy() {
			a := cur.Pix[y*cur.Stride:][:4*b.Dx()]
			p := e.prev.Pix[y*e.prev.Stride:][:len(a)]
			if bytes.Equal(a, p) {
				continue
			}
			miny = min(y, miny)
			maxy = y
			for x := range b.Dx() {
				if !bytes.Equal(a[4*x:4*x+4], p[4*x:4*x+4]) {
					minx = min(minx, x)
					maxx = max(maxx, x)
				}
			}
		}
		if maxx < 0 {
			r = image.Rect(0, 0, 1, 1)
		} else {
			if e.kind == "webp" {
				minx &^= 1
				miny &^= 1
			}
			r = image.Rect(minx, miny, maxx+1, maxy+1)
		}
	} else {
		e.prev = image.NewNRGBA(b)
	}
	draw.Draw(e.prev, b, cur, b.Min, draw.Src)
	return cur.SubImage(r)
}
