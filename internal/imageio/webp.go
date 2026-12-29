package imageio

import (
	"bytes"
	"encoding/binary"
	"fmt"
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
		if err := validateWebPFrame(frame, canvas); err != nil {
			return 0, fmt.Errorf("webp: frame %d: %w", i+1, err)
		}
	}
	return d.NumFrames(), nil
}

func validateWebPFrame(frame *mux.FrameInfo, canvas mux.Features) error {
	if frame.OffsetX+frame.Width > canvas.Width || frame.OffsetY+frame.Height > canvas.Height {
		return animation.ErrFrameOutOfRect
	}
	// Check the coded dimensions against ANMF before allocating pixels.
	data := frame.Data
	if len(data) == 0 {
		return mux.ErrFrameEmpty
	}
	if data[0] == 0x2f { // VP8L signature
		cfg, err := vp8l.DecodeConfig(bytes.NewReader(data))
		if err != nil {
			return err
		}
		if cfg.Width != frame.Width || cfg.Height != frame.Height || frame.AlphaData != nil {
			return mux.ErrInvalidFrame
		}
		_, err = vp8l.Decode(bytes.NewReader(data))
		return err
	}
	dec := vp8.NewDecoder()
	dec.Init(bytes.NewReader(data), len(data))
	header, err := dec.DecodeFrameHeader()
	if err != nil {
		return err
	}
	if !header.KeyFrame || !header.ShowFrame || header.VersionNumber > 3 {
		return mux.ErrInvalidFrame
	}
	if header.Width != frame.Width || header.Height != frame.Height {
		return mux.ErrInvalidFrame
	}
	if frame.AlphaData != nil {
		if err := validateWebPAlpha(frame.AlphaData, frame.Width, frame.Height); err != nil {
			return fmt.Errorf("alpha: %w", err)
		}
	}
	_, err = dec.DecodeFrame()
	return err
}

func validateWebPAlpha(data []byte, width, height int) error {
	if len(data) < 1 {
		return io.ErrUnexpectedEOF
	}
	switch data[0] & 3 {
	case 0:
		if len(data)-1 != width*height {
			return mux.ErrInvalidFrame
		}
		return nil
	case 1:
		// Compressed ALPH omits the VP8L signature and dimensions. Restore
		// them from the checked VP8 header before decoding the alpha plane.
		header := [5]byte{0x2f}
		binary.LittleEndian.PutUint32(header[1:], uint32(width-1)|uint32(height-1)<<14)
		_, err := vp8l.Decode(io.MultiReader(bytes.NewReader(header[:]), bytes.NewReader(data[1:])))
		return err
	default:
		return mux.ErrInvalidFrame
	}
}
