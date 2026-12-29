// Package animation decodes frame rectangles lazily and renders them on a shared canvas.
package animation

import (
	"context"
	"errors"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"io"
	"os"
	"time"

	"imagetoolbox/internal/imageio"
)

const (
	MaxFrames         = 10000
	MaxPixels   int64 = 500_000_000
	MaxDuration       = time.Hour
	MaxInput          = 256 << 20
)

var ErrLimit = errors.New("animation exceeds resource limit")
var ErrInvalid = errors.New("invalid animation")

type Runtime struct {
	Context         context.Context
	MaxWorkingBytes int64
}

func (rt Runtime) check() error {
	if rt.Context != nil {
		return rt.Context.Err()
	}
	return nil
}

func (rt Runtime) budget() int64 {
	if rt.MaxWorkingBytes > 0 {
		return rt.MaxWorkingBytes
	}
	return 512 << 20
}

func (rt Runtime) Admit(w, h, n int, extra int64) error {
	if err := rt.check(); err != nil {
		return err
	}
	if w < 1 || h < 1 || n < 1 {
		return fmt.Errorf("%w: empty image or sequence", ErrInvalid)
	}
	if w > 65535 || h > 65535 || n > MaxFrames || int64(w)*int64(h) > MaxPixels/int64(n) || extra > rt.budget()-24*int64(w)*int64(h) {
		return fmt.Errorf("%w: %dx%d, %d frames", ErrLimit, w, h, n)
	}
	return nil
}

// Loop counts total plays, with zero for infinite playback. Delay is the raw
// display time, without any minimum delay a particular viewer might impose.
type Sequence struct {
	Format              string
	HighBitDepth        bool // 16-bit PNG samples cannot be losslessly reduced to the 8-bit canvas.
	Width, Height, Loop int
	Frames              []Frame
	background          color.NRGBA
	fallback            func() (image.Image, error)
	runtime             Runtime
	bytes               int64
}

type Frame struct {
	Rect                   image.Rectangle
	Delay                  time.Duration
	Blend                  string
	Disposal               string
	decode                 func() (image.Image, error)
	numerator, denominator uint16 // retain exact APNG timing when unchanged
}

func (s *Sequence) Duration() time.Duration {
	var d time.Duration
	for _, f := range s.Frames {
		d += f.Delay
	}
	return d
}

func (s *Sequence) add(f Frame) error {
	if f.Rect.Empty() || !f.Rect.In(image.Rect(0, 0, s.Width, s.Height)) {
		return fmt.Errorf("%w: frame %d outside canvas", ErrInvalid, len(s.Frames)+1)
	}
	if err := s.runtime.Admit(s.Width, s.Height, len(s.Frames)+1, s.bytes); err != nil {
		return err
	}
	s.Frames = append(s.Frames, f)
	return nil
}

// Open returns nil for a static format. Container parsing never retains
// decoded pixel buffers. Check every compressed frame before committing output.
func Open(path string, rt Runtime) (*Sequence, error) {
	if err := rt.check(); err != nil {
		return nil, err
	}
	kind, err := imageio.AnimationFormat(path)
	if err != nil || kind == "" {
		return nil, err
	}
	f, err := os.Open(path)
	if err != nil {
		return nil, err
	}
	defer f.Close()
	st, err := f.Stat()
	if err != nil {
		return nil, err
	}
	if !st.Mode().IsRegular() {
		return nil, ErrInvalid
	}
	if st.Size() > MaxInput || st.Size() > rt.budget()/2 {
		return nil, ErrLimit
	}
	data := make([]byte, st.Size())
	if _, err = io.ReadFull(f, data); err != nil {
		return nil, err
	}
	s := &Sequence{Format: kind, runtime: rt, bytes: int64(len(data)) * 2}
	switch kind {
	case "gif":
		err = s.parseGIF(data)
	case "apng":
		err = s.parsePNG(data)
	case "webp":
		err = s.parseWebP(data)
	}
	if err != nil {
		return nil, fmt.Errorf("%s: %w", kind, err)
	}
	if len(s.Frames) == 0 {
		return nil, ErrInvalid
	}
	if s.Duration() > MaxDuration {
		return nil, ErrLimit
	}
	if s.fallback != nil {
		if _, err = s.fallback(); err != nil {
			return nil, fmt.Errorf("default PNG image: %w", err)
		}
	}
	return s, nil
}

type Player struct {
	s        *Sequence
	canvas   *image.NRGBA
	previous *image.NRGBA
	index    int
}

func (s *Sequence) Player() *Player { return &Player{s: s} }

// Next returns a borrowed canvas. It remains valid until the next call.
func (p *Player) Next() (*image.NRGBA, error) {
	s := p.s
	if err := s.runtime.check(); err != nil {
		return nil, err
	}
	if p.index >= len(s.Frames) {
		return nil, io.EOF
	}
	if p.canvas == nil {
		p.canvas = image.NewNRGBA(image.Rect(0, 0, s.Width, s.Height))
		if s.background.A != 0 {
			draw.Draw(p.canvas, p.canvas.Bounds(), image.NewUniform(s.background), image.Point{}, draw.Src)
		}
	} else {
		prev := s.Frames[p.index-1]
		switch prev.Disposal {
		case "background":
			draw.Draw(p.canvas, prev.Rect, image.NewUniform(s.background), image.Point{}, draw.Src)
		case "previous":
			draw.Draw(p.canvas, prev.Rect, p.previous, prev.Rect.Min, draw.Src)
			p.previous = nil
		}
	}
	f := s.Frames[p.index]
	im, err := f.decode()
	if err != nil {
		return nil, fmt.Errorf("frame %d: %w", p.index+1, err)
	}
	if im.Bounds().Size() != f.Rect.Size() {
		return nil, fmt.Errorf("%w: frame %d size mismatch", ErrInvalid, p.index+1)
	}
	if f.Disposal == "previous" {
		p.previous = image.NewNRGBA(f.Rect)
		draw.Draw(p.previous, f.Rect, p.canvas, f.Rect.Min, draw.Src)
	}
	op := draw.Src
	if f.Blend == "over" {
		op = draw.Over
	}
	draw.Draw(p.canvas, f.Rect, im, im.Bounds().Min, op)
	p.index++
	return p.canvas, nil
}

func (s *Sequence) Validate() error {
	p := s.Player()
	for range s.Frames {
		if _, err := p.Next(); err != nil {
			return err
		}
	}
	return s.runtime.check()
}
