package animation

import (
	"image"
	"image/color"
	"time"

	"github.com/deepteams/webp/mux"
	"imagetoolbox/internal/imageio"
)

func (s *Sequence) parseWebP(b []byte) error {
	if len(b) < 30 || int(le.Uint32(b[4:])) != len(b)-8 {
		return mux.ErrInvalidRIFF
	}
	// The demuxer accepts a partial stream. Require every chunk to fit.
	seen := false
	count := 0
	for i := 12; i < len(b); {
		if len(b)-i < 8 {
			return mux.ErrTruncated
		}
		size := int(le.Uint32(b[i+4:]))
		switch string(b[i : i+4]) {
		case "ANIM":
			if seen || size != 6 {
				return mux.ErrInvalidANIM
			}
			seen = true
		case "ANMF":
			if !seen || size < 16 {
				return mux.ErrInvalidANMF
			}
			count++
		}
		i += 8 + size + size%2
		if i > len(b) {
			return mux.ErrTruncated
		}
	}
	d, err := mux.NewDemuxer(b)
	if err != nil {
		return err
	}
	c := d.GetFeatures()
	if !c.HasAnimation || !seen || d.NumFrames() != count {
		return mux.ErrInvalidANIM
	}
	s.Width, s.Height, s.Loop = c.Width, c.Height, d.LoopCount()
	bg := d.BackgroundColor()
	s.background = color.NRGBA{byte(bg >> 16), byte(bg >> 8), byte(bg), byte(bg >> 24)}
	for i := range d.NumFrames() {
		fr, err := d.Frame(i)
		if err != nil {
			return err
		}
		f := Frame{Rect: image.Rect(fr.OffsetX, fr.OffsetY, fr.OffsetX+fr.Width, fr.OffsetY+fr.Height), Delay: time.Duration(fr.Duration) * time.Millisecond, Blend: "over", Disposal: "none"}
		if fr.BlendMode == mux.BlendNone {
			f.Blend = "source"
		}
		if fr.DisposeMode == mux.DisposeBackground {
			f.Disposal = "background"
		}
		f.decode = func() (image.Image, error) { return imageio.DecodeWebPFrame(fr, c) }
		if err = s.add(f); err != nil {
			return err
		}
	}
	return nil
}
