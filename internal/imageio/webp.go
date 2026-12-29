package imageio

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"image"
	"io"

	"github.com/deepteams/webp"
	"github.com/deepteams/webp/animation"
	"github.com/deepteams/webp/mux"
	"golang.org/x/image/vp8"
	"golang.org/x/image/vp8l"
)

// ValidateWebP decodes one frame at a time. It returns the number of animation
// frames on success, or zero for a still image. It never retains decoded frames.
func ValidateWebP(r io.Reader) (int, error) {
	data, err := io.ReadAll(io.LimitReader(r, webp.MaxInputSize+1))
	if err != nil {
		return 0, err
	}
	if len(data) > webp.MaxInputSize {
		return 0, fmt.Errorf("webp: input exceeds %d bytes", webp.MaxInputSize)
	}
	// The demuxer accepts partial streams, including a missing final ANMF.
	if len(data) < 12 || binary.LittleEndian.Uint32(data[4:8]) != uint32(len(data)-8) {
		return 0, fmt.Errorf("webp: invalid RIFF length")
	}
	d, err := mux.NewDemuxer(data)
	if err != nil {
		return 0, err
	}
	canvas := d.GetFeatures()
	_, animErr := d.GetChunk(mux.FourCCANIM)
	if canvas.HasAnimation != (animErr == nil) || (!canvas.HasAnimation && d.NumFrames() != 1) {
		return 0, mux.ErrInvalidANIM
	}
	if !canvas.HasAnimation {
		// Keep the existing decoder for still images, including its ALPH handling.
		_, err := webp.Decode(bytes.NewReader(data))
		return 0, err
	}
	for i := range d.NumFrames() {
		frame, err := d.Frame(i)
		if err != nil {
			return 0, err
		}
		if _, err := DecodeWebPFrame(frame, canvas); err != nil {
			return 0, fmt.Errorf("webp: frame %d: %w", i+1, err)
		}
	}
	return d.NumFrames(), nil
}

// DecodeWebPFrame checks the coded dimensions before decoding the pixel data.
func DecodeWebPFrame(frame *mux.FrameInfo, canvas mux.Features) (image.Image, error) {
	if frame.OffsetX+frame.Width > canvas.Width || frame.OffsetY+frame.Height > canvas.Height {
		return nil, animation.ErrFrameOutOfRect
	}
	// Check the coded dimensions against ANMF before allocating pixels.
	data := frame.Data
	if len(data) == 0 {
		return nil, mux.ErrFrameEmpty
	}
	if data[0] == 0x2f { // VP8L signature
		cfg, err := vp8l.DecodeConfig(bytes.NewReader(data))
		if err != nil {
			return nil, err
		}
		if cfg.Width != frame.Width || cfg.Height != frame.Height || frame.AlphaData != nil {
			return nil, mux.ErrInvalidFrame
		}
		return vp8l.Decode(bytes.NewReader(data))
	}
	dec := vp8.NewDecoder()
	dec.Init(bytes.NewReader(data), len(data))
	header, err := dec.DecodeFrameHeader()
	if err != nil {
		return nil, err
	}
	if !header.KeyFrame || !header.ShowFrame || header.VersionNumber > 3 {
		return nil, mux.ErrInvalidFrame
	}
	if header.Width != frame.Width || header.Height != frame.Height {
		return nil, mux.ErrInvalidFrame
	}
	im, err := dec.DecodeFrame()
	if err != nil {
		return nil, err
	}
	if frame.AlphaData == nil {
		return im, nil
	}
	alpha, err := decodeWebPAlpha(frame.AlphaData, frame.Width, frame.Height)
	if err != nil {
		return nil, fmt.Errorf("alpha: %w", err)
	}
	return &image.NYCbCrA{YCbCr: *im, A: alpha, AStride: frame.Width}, nil
}

func decodeWebPAlpha(data []byte, w, h int) ([]byte, error) {
	if len(data) < 1 || data[0]&0xc0 != 0 {
		return nil, mux.ErrInvalidFrame
	}
	a := make([]byte, w*h)
	switch data[0] & 3 {
	case 0:
		if len(data)-1 != len(a) {
			return nil, mux.ErrInvalidFrame
		}
		copy(a, data[1:])
	case 1:
		header := [5]byte{0x2f}
		binary.LittleEndian.PutUint32(header[1:], uint32(w-1)|uint32(h-1)<<14)
		im, err := vp8l.Decode(io.MultiReader(bytes.NewReader(header[:]), bytes.NewReader(data[1:])))
		if err != nil {
			return nil, err
		}
		n, ok := im.(*image.NRGBA)
		if !ok {
			return nil, mux.ErrInvalidFrame
		}
		for i := range a {
			a[i] = n.Pix[i*4+1]
		}
	default:
		return nil, mux.ErrInvalidFrame
	}
	// The first row predicts from the left. The first column uses the row above.
	filter := data[0] >> 2 & 3
	if filter != 0 {
		for i := 1; i < len(a); i++ {
			switch {
			case i < w:
				a[i] += a[i-1]
			case i%w == 0:
				a[i] += a[i-w]
			case filter == 1:
				a[i] += a[i-1]
			case filter == 2:
				a[i] += a[i-w]
			default:
				a[i] += byte(max(0, min(255, int(a[i-1])+int(a[i-w])-int(a[i-w-1]))))
			}
		}
	}
	return a, nil
}
