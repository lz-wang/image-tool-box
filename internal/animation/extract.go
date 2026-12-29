package animation

import (
	"fmt"
	"image"
	"os"
	"path/filepath"
	"time"

	"imagetoolbox/internal/imageio"
)

// FrameAt uses zero-based indices. Time selects the interval [start,end).
func (s *Sequence) FrameAt(index *int, at *time.Duration) (image.Image, error) {
	if (index == nil) == (at == nil) {
		return nil, fmt.Errorf("%w: specify one frame index or time", ErrInvalid)
	}
	pos := -1
	if at != nil {
		if *at < 0 {
			return nil, ErrInvalid
		}
		var end time.Duration
		for i, f := range s.Frames {
			end += f.Delay
			if *at < end {
				pos = i
				break
			}
		}
	} else {
		pos = *index
	}
	if pos < 0 || pos >= len(s.Frames) {
		return nil, fmt.Errorf("%w: selection outside sequence", ErrInvalid)
	}
	p := s.Player()
	for range pos {
		if _, err := p.Next(); err != nil {
			return nil, err
		}
	}
	return p.Next()
}

func (s *Sequence) Extract(output string, index *int, at *time.Duration, o imageio.SaveOptions) error {
	format, err := imageio.FormatFromPath(output)
	if err != nil {
		return err
	}
	im, err := s.FrameAt(index, at)
	if err != nil {
		return err
	}
	return Stage(output, func(f *os.File) error { return imageio.Encode(f, im, format, o) })
}

// Split publishes only a complete directory and never merges with existing files.
func (s *Sequence) Split(dir string) error {
	dir = filepath.Clean(dir)
	if _, err := os.Lstat(dir); err == nil {
		return fmt.Errorf("%w: output directory exists", ErrInvalid)
	} else if !os.IsNotExist(err) {
		return err
	}
	parent := filepath.Dir(dir)
	if err := os.MkdirAll(parent, 0755); err != nil {
		return err
	}
	tmp, err := os.MkdirTemp(parent, ".itb-split-*")
	if err != nil {
		return err
	}
	defer os.RemoveAll(tmp)
	p := s.Player()
	for i := range s.Frames {
		im, err := p.Next()
		if err != nil {
			return err
		}
		if err = imageio.Save(filepath.Join(tmp, fmt.Sprintf("frame-%06d.png", i)), im, imageio.SaveOptions{}); err != nil {
			return err
		}
	}
	if err := s.runtime.check(); err != nil {
		return err
	}
	return os.Rename(tmp, dir)
}
