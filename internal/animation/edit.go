package animation

import (
	"fmt"
	"image"
	"image/color"
	"math"
	"os"
	"path/filepath"
	"strings"
	"time"

	"imagetoolbox/internal/imageio"
)

type EditOptions struct {
	Runtime         Runtime
	Index           *int
	Time            *time.Duration
	FPS, Factor     float64
	Loop            int
	Start, Duration time.Duration
}

func Edit(op, src, dst string, o EditOptions) error {
	if op == "create" {
		return create(src, dst, o)
	}
	if err := imageio.RejectSameFile(src, dst); err != nil {
		return err
	}
	s, err := Open(src, o.Runtime)
	if err != nil {
		return err
	}
	if s == nil {
		return fmt.Errorf("%w: expected GIF, animated WebP or APNG", ErrInvalid)
	}
	switch op {
	case "extract":
		return s.Extract(dst, o.Index, o.Time, imageio.SaveOptions{Quality: 100, Lossless: true, Background: color.NRGBA{255, 255, 255, 255}})
	case "split":
		return s.Split(dst)
	case "loop":
		if o.Loop < 0 || o.Loop > 65535 {
			return fmt.Errorf("%w: loop must be 0..65535", ErrInvalid)
		}
		s.Loop = o.Loop
	case "speed":
		if o.Factor <= 0 || math.IsInf(o.Factor, 0) || math.IsNaN(o.Factor) {
			return fmt.Errorf("%w: factor must be finite and positive", ErrInvalid)
		}
		for i, f := range s.Frames {
			ns := float64(f.Delay) / o.Factor
			if ns > float64(MaxDuration) {
				return ErrLimit
			}
			if f.Delay > 0 && ns < 1 {
				return fmt.Errorf("%w: speed outside time range", ErrInvalid)
			}
			s.Frames[i].Delay = time.Duration(math.Round(ns))
		}
	case "trim":
		if err = s.trim(o.Start, o.Duration); err != nil {
			return err
		}
	case "reverse":
		return s.reverse(dst)
	default:
		return ErrInvalid
	}
	return s.Save(dst, EncodeOptions{Lossless: true})
}

func create(src, dst string, o EditOptions) error {
	if err := imageio.RejectSameFile(src, dst); err != nil {
		return err
	}
	if o.FPS <= 0 || o.FPS > 1000 || math.IsNaN(o.FPS) || o.Loop < 0 || o.Loop > 65535 {
		return fmt.Errorf("%w: check fps and loop", ErrInvalid)
	}
	entries, err := os.ReadDir(src)
	if err != nil {
		return err
	}
	s := &Sequence{Loop: o.Loop, runtime: o.Runtime}
	for _, entry := range entries {
		if err := o.Runtime.check(); err != nil {
			return err
		}
		if entry.IsDir() {
			continue
		}
		switch strings.ToLower(filepath.Ext(entry.Name())) {
		case ".jpg", ".jpeg", ".png", ".webp":
		default:
			continue
		}
		path := filepath.Join(src, entry.Name())
		if err = imageio.RejectSameFile(path, dst); err != nil {
			return err
		}
		stat, err := os.Stat(path)
		if err != nil {
			return err
		}
		if !stat.Mode().IsRegular() || stat.Size() > MaxInput {
			return ErrLimit
		}
		s.bytes = max(s.bytes, 2*stat.Size())
		if kind, err := imageio.AnimationFormat(path); err != nil {
			return err
		} else if kind != "" {
			return fmt.Errorf("%w: expected a still image in %s", ErrInvalid, entry.Name())
		}
		info, err := imageio.Probe(path)
		if err != nil {
			return err
		}
		if len(s.Frames) == 0 {
			s.Width, s.Height = info.Width, info.Height
		}
		if info.Width != s.Width || info.Height != s.Height {
			return fmt.Errorf("%w: inconsistent frame size in %s", ErrInvalid, entry.Name())
		}
		i := len(s.Frames)
		timestamp := func(n int) time.Duration { return time.Duration(math.Round(float64(n) * float64(time.Second) / o.FPS)) }
		if float64(i+1)/o.FPS > MaxDuration.Seconds() {
			return ErrLimit
		}
		f := Frame{Rect: image.Rect(0, 0, s.Width, s.Height), Blend: "source", Disposal: "none", Delay: timestamp(i+1) - timestamp(i),
			decode: func() (image.Image, error) { return imageio.OpenStatic(path) }}
		if err = s.add(f); err != nil {
			return err
		}
	}
	if len(s.Frames) < 2 {
		return fmt.Errorf("%w: provide at least two still images", ErrInvalid)
	}
	return s.Save(dst, EncodeOptions{Lossless: true})
}

// Keep the dependency chain for partial frames before the selected interval.
func (s *Sequence) trim(start, duration time.Duration) error {
	total := s.Duration()
	if start < 0 || start >= total || duration <= 0 {
		return fmt.Errorf("%w: invalid time range", ErrInvalid)
	}
	end := start + min(duration, total-start)
	var frames []Frame
	var t time.Duration
	original := *s
	p := original.Player()
	for i, fr := range original.Frames {
		next := t + fr.Delay
		if t < end && (next > start || fr.Delay == 0 && t >= start) {
			f := Frame{Rect: image.Rect(0, 0, s.Width, s.Height), Blend: "source", Disposal: "none", Delay: min(next, end) - max(t, start)}
			f.decode = func() (image.Image, error) {
				for p.index < i {
					if _, err := p.Next(); err != nil {
						return nil, err
					}
				}
				return p.Next()
			}
			frames = append(frames, f)
		}
		t = next
	}
	s.Frames = frames
	return nil
}

// Reverse needs random access to composited frames. Spool pixels in a private
// file instead of keeping every decoded canvas resident.
func (s *Sequence) reverse(dst string) error {
	tmp, err := os.CreateTemp("", "itb-reverse-*")
	if err != nil {
		return err
	}
	defer os.Remove(tmp.Name())
	defer tmp.Close()
	var frames []Frame
	p := s.Player()
	for i, fr := range s.Frames {
		im, err := p.Next()
		if err != nil {
			return err
		}
		if _, err = tmp.Write(im.Pix); err != nil {
			return err
		}
		offset := int64(i) * int64(len(im.Pix))
		fr.Rect = im.Bounds()
		fr.Blend = "source"
		fr.Disposal = "none"
		fr.decode = func() (image.Image, error) {
			im := image.NewNRGBA(image.Rect(0, 0, s.Width, s.Height))
			_, err := tmp.ReadAt(im.Pix, offset)
			return im, err
		}
		frames = append(frames, fr)
	}
	for i := range frames {
		s.Frames[i] = frames[len(frames)-1-i]
	}
	return s.Save(dst, EncodeOptions{Lossless: true})
}
