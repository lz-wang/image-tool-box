package animation

import (
	"bytes"
	"encoding/binary"
	"hash/crc32"
	"image"
	"image/png"
	"io"
	"time"
)

var be = binary.BigEndian

const signature = "\x89PNG\r\n\x1a\n"

func pngChunk(dst *bytes.Buffer, tag string, data []byte) {
	start := dst.Len()
	binary.Write(dst, be, uint32(len(data)))
	dst.WriteString(tag)
	dst.Write(data)
	binary.Write(dst, be, crc32.ChecksumIEEE(dst.Bytes()[start+4:]))
}

// Reuse the PNG decoder for each patch. Preserve palette and transparency
// information for indexed PNGs. IDAT may be a poster outside the animation.
func (s *Sequence) parsePNG(b []byte) error {
	if len(b) < 33 || string(b[:8]) != signature {
		return ErrInvalid
	}
	var ihdr []byte
	var shared bytes.Buffer
	var parts [][]byte
	var current *Frame
	count, seq := 0, 0
	idat, closed := false, false
	finish := func() error {
		if len(parts) == 0 {
			return ErrInvalid
		}
		w, h := s.Width, s.Height
		if current != nil {
			w, h = current.Rect.Dx(), current.Rect.Dy()
		}
		data := parts
		decode := func() (image.Image, error) {
			var buf bytes.Buffer
			buf.WriteString(signature)
			header := bytes.Clone(ihdr)
			be.PutUint32(header, uint32(w))
			be.PutUint32(header[4:], uint32(h))
			pngChunk(&buf, "IHDR", header)
			buf.Write(shared.Bytes())
			for _, part := range data {
				pngChunk(&buf, "IDAT", part)
			}
			pngChunk(&buf, "IEND", nil)
			return png.Decode(&buf)
		}
		parts = nil
		if current == nil {
			s.fallback = decode
			return nil
		}
		current.decode = decode
		return s.add(*current)
	}
	for pos := 8; pos < len(b); {
		if len(b)-pos < 12 {
			return io.ErrUnexpectedEOF
		}
		n := int(be.Uint32(b[pos:]))
		if n > len(b)-pos-12 {
			return io.ErrUnexpectedEOF
		}
		tag := string(b[pos+4 : pos+8])
		data := b[pos+8 : pos+8+n]
		if crc32.ChecksumIEEE(b[pos+4:pos+8+n]) != be.Uint32(b[pos+8+n:]) {
			return ErrInvalid
		}
		if tag != "IHDR" && ihdr == nil {
			return ErrInvalid
		}
		if idat && tag != "IDAT" {
			closed = true
		}
		if tag == "fcTL" || tag == "fdAT" {
			if count == 0 || n < 4 || int(be.Uint32(data)) != seq {
				return ErrInvalid
			}
			seq++
		}
		pos += n + 12
		switch tag {
		case "IHDR":
			if ihdr != nil || n != 13 {
				return ErrInvalid
			}
			ihdr = data
			s.HighBitDepth = data[8] == 16
			s.Width = int(be.Uint32(data))
			s.Height = int(be.Uint32(data[4:]))
		case "PLTE", "tRNS":
			if idat || n > 768 || shared.Len() > 2048 {
				return ErrInvalid
			}
			pngChunk(&shared, tag, data)
		case "acTL":
			if n != 8 || count != 0 || idat {
				return ErrInvalid
			}
			count = int(be.Uint32(data))
			s.Loop = int(be.Uint32(data[4:]))
			if s.Loop > 0x7fffffff {
				return ErrInvalid
			}
			if err := s.runtime.Admit(s.Width, s.Height, count, s.bytes); err != nil {
				return err
			}
		case "fcTL":
			if n != 26 || data[24] > 2 || data[25] > 1 {
				return ErrInvalid
			}
			if idat || current != nil {
				if err := finish(); err != nil {
					return err
				}
			}
			w, h := int(be.Uint32(data[4:])), int(be.Uint32(data[8:]))
			x, y := int(be.Uint32(data[12:])), int(be.Uint32(data[16:]))
			if !idat && (w != s.Width || h != s.Height || x != 0 || y != 0) {
				return ErrInvalid
			}
			num, den := be.Uint16(data[20:]), be.Uint16(data[22:])
			if den == 0 {
				den = 100
			}
			current = &Frame{Rect: image.Rect(x, y, x+w, y+h), Delay: time.Second * time.Duration(num) / time.Duration(den), numerator: num, denominator: den,
				Disposal: []string{"none", "background", "previous"}[data[24]], Blend: []string{"source", "over"}[data[25]]}
		case "IDAT":
			if closed || count == 0 {
				return ErrInvalid
			}
			idat = true
			parts = append(parts, data)
		case "fdAT":
			if !idat || current == nil {
				return ErrInvalid
			}
			parts = append(parts, data[4:])
		case "IEND":
			if n != 0 || !idat || current == nil || pos != len(b) {
				return ErrInvalid
			}
			if err := finish(); err != nil {
				return err
			}
			if len(s.Frames) != count {
				return ErrInvalid
			}
			return nil
		default:
			if tag[0]&32 == 0 {
				return ErrInvalid
			}
		}
		if len(parts) > 65536 {
			return ErrLimit
		}
	}
	return io.ErrUnexpectedEOF
}
