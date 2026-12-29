package animation

import (
	"bytes"
	"encoding/binary"
	"image"
	"time"

	"imagetoolbox/internal/imageio"
)

func webpChunk(b *bytes.Buffer, tag string, data []byte) {
	b.WriteString(tag)
	binary.Write(b, le, uint32(len(data)))
	b.Write(data)
	if len(data)%2 != 0 {
		b.WriteByte(0)
	}
}

func put24(dst []byte, v int) { dst[0] = byte(v); dst[1] = byte(v >> 8); dst[2] = byte(v >> 16) }

func (e *streamEncoder) webpHeader(b *bytes.Buffer) {
	b.WriteString("RIFF\x00\x00\x00\x00WEBP")
	var x [10]byte
	x[0] = 0x02 // set the alpha flag after inspecting the encoded frames
	put24(x[4:], e.w-1)
	put24(x[7:], e.h-1)
	webpChunk(b, "VP8X", x[:])
	var anim [6]byte
	le.PutUint16(anim[4:], uint16(e.loop))
	webpChunk(b, "ANIM", anim[:])
}

func (e *streamEncoder) webpFrame(im image.Image, delay time.Duration) error {
	var raw, frame, packet bytes.Buffer
	if err := imageio.Encode(&raw, im, imageio.FormatWEBP, imageio.SaveOptions{Lossless: e.opts.Lossless, Quality: e.opts.Quality}); err != nil {
		return err
	}
	b := im.Bounds()
	var ctrl [16]byte
	for i, v := range []int{b.Min.X / 2, b.Min.Y / 2, b.Dx() - 1, b.Dy() - 1, int(delay.Round(time.Millisecond).Milliseconds())} {
		if v > 0xffffff || v < 0 {
			return ErrLimit
		}
		put24(ctrl[i*3:], v)
	}
	ctrl[15] = 2 // replace the patch, including transparent pixels
	frame.Write(ctrl[:])
	if raw.Len() < 12 {
		return ErrInvalid
	}
	for chunks := raw.Bytes()[12:]; len(chunks) >= 8; {
		size := int(le.Uint32(chunks[4:]))
		end := 8 + size + size%2
		if end > len(chunks) {
			return ErrInvalid
		}
		tag := string(chunks[:4])
		if tag == "ALPH" || tag == "VP8L" && size >= 5 && chunks[12]&0x10 != 0 {
			e.webpAlpha = true
		}
		switch tag {
		case "ALPH":
			// Store the source alpha plane directly. Some compressed ALPH streams
			// from the still encoder do not round-trip through the VP8L decoder.
			a := make([]byte, 1+b.Dx()*b.Dy())
			for i := range a[1:] {
				_, _, _, v := im.At(b.Min.X+i%b.Dx(), b.Min.Y+i/b.Dx()).RGBA()
				a[1+i] = uint8(v >> 8)
			}
			webpChunk(&frame, "ALPH", a)
		case "VP8 ", "VP8L":
			frame.Write(chunks[:end])
		}
		chunks = chunks[end:]
	}
	webpChunk(&packet, "ANMF", frame.Bytes())
	_, err := e.out.Write(packet.Bytes())
	return err
}
