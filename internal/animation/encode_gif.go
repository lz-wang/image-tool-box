package animation

import (
	"bytes"
	"compress/lzw"
	"encoding/binary"
	"fmt"
	"image"
	"image/color"
	"math/bits"
	"time"
)

func (e *streamEncoder) gifHeader(b *bytes.Buffer) {
	b.WriteString("GIF89a")
	binary.Write(b, le, uint16(e.w))
	binary.Write(b, le, uint16(e.h))
	b.Write([]byte{0xf0, 0, 0, 0, 0, 0, 0, 0, 0})
	if e.loop != 1 {
		b.WriteString("\x21\xff\x0bNETSCAPE2.0\x03\x01")
		binary.Write(b, le, uint16(max(e.loop-1, 0)))
		b.WriteByte(0)
	}
}

// Reserve index zero for transparent pixels. Use exact per-frame colors when
// possible. Otherwise quantize to a bounded RGB grid or a grayscale ramp.
func indexed(im image.Image, quality int) ([]byte, []color.NRGBA) {
	b := im.Bounds()
	colors := []color.NRGBA{{}}
	indexes := map[color.NRGBA]byte{}
	pixels := make([]byte, b.Dx()*b.Dy())
	maxColors := min(255, 32+quality*3)
	gray := true
	read := func(i int) color.NRGBA {
		c := color.NRGBAModel.Convert(im.At(i%b.Dx(), i/b.Dx())).(color.NRGBA)
		if c.A < 128 {
			return color.NRGBA{}
		}
		c.A = 255
		return c
	}
	add := func(i int, c color.NRGBA) {
		if c.A == 0 {
			return
		}
		idx, ok := indexes[c]
		if !ok {
			idx = byte(len(colors))
			colors = append(colors, c)
			indexes[c] = idx
		}
		pixels[i] = idx
	}
	for i := range pixels {
		c := read(i)
		if c.R != c.G || c.R != c.B {
			gray = false
		}
		if len(colors) <= maxColors+1 {
			add(i, c)
		}
	}
	if len(colors) <= maxColors+1 {
		return pixels, colors
	}
	clear(indexes)
	colors = colors[:1]
	levels := min(6, 3+quality/25)
	if gray {
		levels = maxColors
	}
	q := func(x byte) byte { return byte(((int(x)*(levels-1) + 127) / 255) * 255 / (levels - 1)) }
	for i := range pixels {
		c := read(i)
		if c.A != 0 {
			add(i, color.NRGBA{q(c.R), q(c.G), q(c.B), 255})
		}
	}
	return pixels, colors
}

func (e *streamEncoder) gifFrame(im image.Image, d time.Duration) error {
	delay := d.Round(10*time.Millisecond) / (10 * time.Millisecond)
	if delay > 65535 || delay < 0 || d > 0 && delay == 0 {
		return fmt.Errorf("%w: GIF cannot represent %s", ErrInvalid, d)
	}
	pix, pal := indexed(im, e.opts.Quality)
	depth := max(2, bits.Len(uint(len(pal)-1)))
	var packet, raw bytes.Buffer
	// Clear the previous canvas, including the area behind transparent pixels.
	packet.Write([]byte{0x21, 0xf9, 4, 9, byte(delay), byte(delay >> 8), 0, 0, 0x2c, 0, 0, 0, 0})
	binary.Write(&packet, le, uint16(e.w))
	binary.Write(&packet, le, uint16(e.h))
	packet.WriteByte(0x80 | byte(depth-1))
	for _, c := range pal {
		packet.Write([]byte{c.R, c.G, c.B})
	}
	packet.Write(make([]byte, 3*((1<<depth)-len(pal))))
	packet.WriteByte(byte(depth))
	enc := lzw.NewWriter(&raw, lzw.LSB, depth)
	if _, err := enc.Write(pix); err != nil {
		return err
	}
	if err := enc.Close(); err != nil {
		return err
	}
	for raw.Len() > 0 {
		n := min(255, raw.Len())
		packet.WriteByte(byte(n))
		packet.Write(raw.Next(n))
	}
	packet.WriteByte(0)
	_, err := e.out.Write(packet.Bytes())
	return err
}
