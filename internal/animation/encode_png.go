package animation

import (
	"bytes"
	"image"
	"image/color"
	"image/png"
	"time"
)

func (e *streamEncoder) pngHeader(buf *bytes.Buffer) {
	buf.WriteString(signature)
	var h [13]byte
	be.PutUint32(h[:], uint32(e.w))
	be.PutUint32(h[4:], uint32(e.h))
	h[8], h[9] = 8, 6
	pngChunk(buf, "IHDR", h[:])
	be.PutUint32(h[:], uint32(e.count))
	be.PutUint32(h[4:], uint32(e.loop))
	pngChunk(buf, "acTL", h[:8])
}

// PNG optimizes opaque frames to RGB. Force the same RGBA layout for all patches.
type rgbaFrame struct{ image.Image }

func (r rgbaFrame) Opaque() bool            { return false }
func (r rgbaFrame) ColorModel() color.Model { return color.NRGBAModel }

func absDuration(d time.Duration) time.Duration {
	if d < 0 {
		return -d
	}
	return d
}
func fraction(f Frame) (uint16, uint16) {
	if f.denominator != 0 && time.Second*time.Duration(f.numerator)/time.Duration(f.denominator) == f.Delay {
		return f.numerator, f.denominator
	}
	if f.Delay <= 0 {
		return 0, 1000
	}
	// Recover short rational periods (for example 1/24 s) from nanosecond rounding.
	if hz := time.Duration((time.Second + f.Delay/2) / f.Delay); hz > 0 && hz <= 65535 && absDuration(time.Second/hz-f.Delay) <= 1 {
		return 1, uint16(hz)
	}
	// Keep exact integer millisecond values, including long display times.
	if f.Delay%time.Millisecond == 0 {
		a, b := f.Delay.Milliseconds(), int64(1000)
		for b != 0 {
			a, b = b, a%b
		}
		if num := f.Delay.Milliseconds() / a; num <= 65535 {
			return uint16(num), uint16(1000 / a)
		}
	}
	den := min(int64(65535), int64(65535*time.Second/f.Delay))
	num := (int64(f.Delay)*den + int64(time.Second)/2) / int64(time.Second)
	return uint16(max(1, num)), uint16(den)
}
func (e *streamEncoder) pngFrame(im image.Image, f Frame, idat, poster bool) error {
	var raw, packet bytes.Buffer
	enc := png.Encoder{CompressionLevel: png.BestCompression}
	if err := enc.Encode(&raw, rgbaFrame{im}); err != nil {
		return err
	}
	if !poster {
		var h [26]byte
		b := im.Bounds()
		for i, v := range []int{int(e.seq), b.Dx(), b.Dy(), b.Min.X, b.Min.Y} {
			be.PutUint32(h[i*4:], uint32(v))
		}
		e.seq++
		num, den := fraction(f)
		be.PutUint16(h[20:], num)
		be.PutUint16(h[22:], den)
		pngChunk(&packet, "fcTL", h[:])
	}
	for chunks := raw.Bytes()[8:]; len(chunks) >= 12; {
		size := int(be.Uint32(chunks))
		if string(chunks[4:8]) == "IDAT" {
			if idat {
				packet.Write(chunks[:12+size])
			} else {
				data := chunks[4 : 8+size]
				be.PutUint32(data, e.seq)
				e.seq++
				pngChunk(&packet, "fdAT", data)
			}
		}
		chunks = chunks[size+12:]
	}
	_, err := e.out.Write(packet.Bytes())
	return err
}
