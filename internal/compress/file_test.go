package compress

import (
	"bytes"
	"context"
	"encoding/binary"
	"errors"
	"hash/crc32"
	"image"
	"image/png"
	"os"
	"path/filepath"
	"testing"

	"imagetoolbox/internal/imageio"
)

func TestFileOptionsNormalizeAndValidate(t *testing.T) {
	tests := []struct {
		name    string
		opts    FileOptions
		want    int
		wantErr bool
	}{
		{name: "default quality", want: DefaultQuality},
		{name: "minimum quality", opts: FileOptions{Quality: 1}, want: 1},
		{name: "maximum quality", opts: FileOptions{Quality: 100}, want: 100},
		{name: "negative quality", opts: FileOptions{Quality: -1}, want: -1, wantErr: true},
		{name: "quality above maximum", opts: FileOptions{Quality: 101}, want: 101, wantErr: true},
	}

	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			tt.opts.Normalize()
			if tt.opts.Quality != tt.want {
				t.Fatalf("quality = %d, want %d", tt.opts.Quality, tt.want)
			}
			if err := tt.opts.Validate(); (err != nil) != tt.wantErr {
				t.Fatalf("Validate() error = %v, wantErr %v", err, tt.wantErr)
			}
		})
	}
}

func TestCompressFileRejectsSameFileBeforeStartingCommands(t *testing.T) {
	dir := t.TempDir()
	input := filepath.Join(dir, "input.jpg")
	if err := os.WriteFile(input, []byte("not an image"), 0o600); err != nil {
		t.Fatal(err)
	}

	_, err := CompressFile(context.Background(), input, input, FileOptions{})
	if !errors.Is(err, imageio.ErrSameFile) {
		t.Fatalf("CompressFile() error = %v, want imageio.ErrSameFile", err)
	}
}

func TestCompressFileStopsBeforeStartingCommandsWhenContextIsCancelled(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	_, err := CompressFile(ctx, "missing.png", "output.png", FileOptions{})
	if !errors.Is(err, context.Canceled) {
		t.Fatalf("CompressFile() error = %v, want context.Canceled", err)
	}
}

func TestAnimationPreserve16BitPNG(t *testing.T) {
	var raw, apng bytes.Buffer
	im := image.NewNRGBA64(image.Rect(0, 0, 32, 32))
	im.Pix[1] = 1
	if err := png.Encode(&raw, im); err != nil {
		t.Fatal(err)
	}
	b := raw.Bytes()
	apng.Write(b[:33])
	chunk := func(name string, data []byte) {
		binary.Write(&apng, binary.BigEndian, uint32(len(data)))
		block := append([]byte(name), data...)
		apng.Write(block)
		binary.Write(&apng, binary.BigEndian, crc32.ChecksumIEEE(block))
	}
	chunk("acTL", []byte{0, 0, 0, 1, 0, 0, 0, 0})
	ctrl := make([]byte, 26)
	ctrl[7] = 32
	ctrl[11] = 32
	chunk("fcTL", ctrl)
	// Make an otherwise identical 8-bit encoding smaller than this file.
	chunk("tEXt", append([]byte("note\x00"), bytes.Repeat([]byte("x"), 1024)...))
	apng.Write(b[33:])
	dir := t.TempDir()
	src, dst := filepath.Join(dir, "src.png"), filepath.Join(dir, "dst.png")
	if err := os.WriteFile(src, apng.Bytes(), 0600); err != nil {
		t.Fatal(err)
	}
	result, err := CompressFile(context.Background(), src, dst, FileOptions{})
	if err != nil || result.InputSHA256 != result.OutputSHA256 || result.Processor != "animation-original" {
		t.Fatalf("%+v: %v", result, err)
	}
}
