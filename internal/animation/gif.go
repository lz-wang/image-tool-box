package animation

import (
	"bytes"
	"encoding/binary"
	"image"
	"image/color"
	"image/gif"
	"io"
	"time"
)

var le = binary.LittleEndian

func paletteBytes(flags byte) int {
	if flags&128 == 0 {
		return 0
	}
	return 6 << int(flags&7)
}

// Keep the compressed sub-blocks and decode one image descriptor at a time.
// gif.DecodeAll would retain every frame before resource admission.
func (s *Sequence) parseGIF(b []byte) error {
	if len(b) < 13 {
		return io.ErrUnexpectedEOF
	}
	s.Width = int(le.Uint16(b[6:]))
	s.Height = int(le.Uint16(b[8:]))
	s.Loop = 1
	pos := 13 + paletteBytes(b[10])
	if pos > len(b) {
		return io.ErrUnexpectedEOF
	}
	prefix := b[:pos]
	if off := 13 + int(b[11])*3; off+3 <= pos {
		s.background = color.NRGBA{b[off], b[off+1], b[off+2], 255}
	}
	var gce []byte
	for pos < len(b) {
		start := pos
		pos++
		switch b[start] {
		case 0x3b:
			return nil
		case 0x21:
			if pos >= len(b) {
				return io.ErrUnexpectedEOF
			}
			label := b[pos]
			pos++
			end, err := blocksEnd(b, pos)
			if err != nil {
				return err
			}
			ext := b[start:end]
			switch label {
			case 0xf9:
				if len(ext) != 8 || ext[2] != 4 {
					return ErrInvalid
				}
				gce = ext
				if gce[3]&1 != 0 {
					s.background = color.NRGBA{}
				}
			case 0xff:
				if len(ext) >= 19 && (string(ext[3:14]) == "NETSCAPE2.0" || string(ext[3:14]) == "ANIMEXTS1.0") && ext[14] == 3 && ext[15] == 1 {
					s.Loop = int(le.Uint16(ext[16:]))
					if s.Loop > 0 {
						s.Loop++
					}
				}
			}
			pos = end
		case 0x2c:
			if pos+9 > len(b) {
				return io.ErrUnexpectedEOF
			}
			d := b[pos:]
			x, y, w, h := int(le.Uint16(d)), int(le.Uint16(d[2:])), int(le.Uint16(d[4:])), int(le.Uint16(d[6:]))
			pos += 10 + paletteBytes(d[8])
			end, err := blocksEnd(b, pos)
			if err != nil {
				return err
			}
			ctrl, chunk := gce, b[start:end]
			gce = nil
			f := Frame{Rect: image.Rect(x, y, x+w, y+h), Blend: "over", Disposal: "none"}
			if ctrl != nil {
				f.Delay = time.Duration(le.Uint16(ctrl[4:])) * 10 * time.Millisecond
				switch ctrl[3] >> 2 & 7 {
				case gif.DisposalBackground:
					f.Disposal = "background"
				case gif.DisposalPrevious:
					f.Disposal = "previous"
				}
			}
			f.decode = func() (image.Image, error) {
				return gif.Decode(io.MultiReader(bytes.NewReader(prefix), bytes.NewReader(ctrl), bytes.NewReader(chunk), bytes.NewReader([]byte{0x3b})))
			}
			if err := s.add(f); err != nil {
				return err
			}
			pos = end
		default:
			return ErrInvalid
		}
	}
	return io.ErrUnexpectedEOF
}

func blocksEnd(b []byte, p int) (int, error) {
	for p < len(b) {
		n := int(b[p])
		p++
		if n == 0 {
			return p, nil
		}
		p += n
	}
	return 0, io.ErrUnexpectedEOF
}
