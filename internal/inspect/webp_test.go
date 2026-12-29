package inspect

import (
	"bytes"
	"encoding/binary"
	"fmt"
	"image"
	"image/color"
	"image/draw"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"

	"github.com/deepteams/webp"
	"github.com/deepteams/webp/animation"
	"github.com/deepteams/webp/mux"
)

func animatedWebP(t *testing.T, lossless bool) []byte {
	t.Helper()
	var buf bytes.Buffer
	enc := animation.NewEncoder(&buf, 32, 24, &animation.EncodeOptions{Lossless: lossless, Quality: 80})
	for i := range 3 {
		img := image.NewNRGBA(image.Rect(0, 0, 32, 24))
		fill := color.NRGBA{R: uint8(80 * i), G: 100, A: 255}
		draw.Draw(img, img.Bounds(), image.NewUniform(fill), image.Point{}, draw.Src)
		if err := enc.AddFrame(img, 100*time.Millisecond); err != nil {
			t.Fatal(err)
		}
	}
	if err := enc.Close(); err != nil {
		t.Fatal(err)
	}
	return buf.Bytes()
}

func writeWebP(t *testing.T, data []byte) string {
	t.Helper()
	path := filepath.Join(t.TempDir(), "image.webp")
	if err := os.WriteFile(path, data, 0o600); err != nil {
		t.Fatal(err)
	}
	return path
}

func webPFrame(t *testing.T, data []byte, number int) *mux.FrameInfo {
	t.Helper()
	d, err := mux.NewDemuxer(data)
	if err != nil {
		t.Fatal(err)
	}
	frame, err := d.Frame(number - 1)
	if err != nil {
		t.Fatal(err)
	}
	return frame
}

func TestWebPFullDecode(t *testing.T) {
	for _, tc := range []struct {
		name     string
		lossless bool
	}{
		{"VP8", false},
		{"VP8L", true},
	} {
		t.Run(tc.name, func(t *testing.T) {
			path := writeWebP(t, animatedWebP(t, tc.lossless))
			result, err := File(path, Options{FullDecode: true, Strict: true})
			if err != nil {
				t.Fatal(err)
			}
			img := result.Image
			if !img.AnimationKnown || !img.Animated || img.FrameCount != 3 || img.FullDecodeOK == nil || !*img.FullDecodeOK {
				t.Fatalf("expected 3 decoded frames, got %+v", img)
			}
		})
	}

	t.Run("static", func(t *testing.T) {
		var buf bytes.Buffer
		if err := webp.Encode(&buf, image.NewNRGBA(image.Rect(0, 0, 8, 8)), webp.DefaultOptions()); err != nil {
			t.Fatal(err)
		}
		result, err := File(writeWebP(t, buf.Bytes()), Options{FullDecode: true, Strict: true})
		if err != nil {
			t.Fatal(err)
		}
		img := result.Image
		if !img.AnimationKnown || img.Animated || img.FrameCount != 0 || img.FullDecodeOK == nil || !*img.FullDecodeOK {
			t.Fatalf("expected static WebP, got %+v", img)
		}
	})
}

func TestWebPFullDecodeRejectsDamagedAnimation(t *testing.T) {
	for _, tc := range []struct {
		name     string
		frame    int
		lossless bool
	}{
		{"second VP8 frame", 2, false},
		{"last VP8 frame", 3, false},
		{"second VP8L frame", 2, true},
		{"missing last frame", 0, false},
	} {
		t.Run(tc.name, func(t *testing.T) {
			data := animatedWebP(t, tc.lossless)
			if tc.frame == 0 {
				// Keep the declared RIFF size but remove an entire ANMF chunk.
				data = data[:bytes.LastIndex(data, []byte("ANMF"))]
			} else {
				// Keep both the container and coded dimensions intact. Only
				// decoding the compressed pixel data can detect this damage.
				frame := webPFrame(t, data, tc.frame)
				headerSize := 10
				if tc.lossless {
					headerSize = 5
				}
				for i := headerSize; i < len(frame.Data); i++ {
					frame.Data[i] = 0xff
				}
			}
			path := writeWebP(t, data)
			header, err := File(path, Options{Strict: true})
			if err != nil {
				t.Fatal(err)
			}
			if !header.Image.Animated || !header.Image.AnimationKnown || header.Image.FullDecodeOK != nil || header.Image.FrameCount != 0 {
				t.Fatalf("unexpected header-only result: %+v", header.Image)
			}
			result, err := File(path, Options{FullDecode: true})
			if err != nil {
				t.Fatal(err)
			}
			img := result.Image
			if img.FullDecodeOK == nil || *img.FullDecodeOK || img.FrameCount != 0 || len(result.Warnings) == 0 {
				t.Fatalf("expected failure without a partial count, got %+v warnings=%v", img, result.Warnings)
			}
			if tc.frame > 0 && !strings.Contains(result.Warnings[0], fmt.Sprintf("frame %d:", tc.frame)) {
				t.Errorf("missing frame number in %q", result.Warnings)
			}
			if _, err := File(path, Options{FullDecode: true, Strict: true}); err == nil || !strings.Contains(err.Error(), "完整解码失败") {
				t.Errorf("expected strict decode failure, got %v", err)
			}
		})
	}
}

func TestWebPAnimationAlpha(t *testing.T) {
	// A compressed ALPH chunk contains VP8L data without the 5-byte header.
	vp8 := webPFrame(t, animatedWebP(t, false), 1)
	vp8l := webPFrame(t, animatedWebP(t, true), 1)
	for _, tc := range []struct {
		name  string
		alpha []byte
	}{
		{"raw", make([]byte, 1+vp8.Width*vp8.Height)},
		{"compressed", append([]byte{1}, vp8l.Data[5:]...)},
	} {
		t.Run(tc.name, func(t *testing.T) {
			chunk := make([]byte, 8+len(tc.alpha)+len(tc.alpha)%2)
			copy(chunk, "ALPH")
			binary.LittleEndian.PutUint32(chunk[4:], uint32(len(tc.alpha)))
			copy(chunk[8:], tc.alpha)
			m := mux.NewMuxer()
			for _, payload := range [][]byte{vp8.Data, append(chunk, vp8.Data...)} {
				if err := m.AddFrame(payload, &mux.FrameOptions{Duration: 100}); err != nil {
					t.Fatal(err)
				}
			}
			var buf bytes.Buffer
			if err := m.Assemble(&buf); err != nil {
				t.Fatal(err)
			}
			opts := Options{Strict: true, FullDecode: true}
			if _, err := File(writeWebP(t, buf.Bytes()), opts); err != nil {
				t.Fatal(err)
			}
			webPFrame(t, buf.Bytes(), 2).AlphaData[0] = 3 // reserved compression method
			if _, err := File(writeWebP(t, buf.Bytes()), opts); err == nil {
				t.Fatal("accepted corrupt alpha in second frame")
			}
		})
	}
}
