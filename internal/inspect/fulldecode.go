package inspect

import (
	"bytes"
	"fmt"
	"image"
	"imagetoolbox/internal/animation"
	"os"
	"time"

	"imagetoolbox/internal/imageio"
)

// Publish frame metadata only after checking the entire sequence.
func applyFullDecode(path string, info *ImageInfo, opts Options) error {
	info.FullDecodeOK = new(false)
	seq, err := animation.Open(path, opts.Runtime)
	if err != nil {
		return err
	}
	if seq != nil {
		if err := seq.Validate(); err != nil {
			return err
		}
		info.FrameCount = len(seq.Frames)
		info.Animated = seq.Format != "gif" || info.FrameCount > 1
		a := &AnimationInfo{CanvasWidth: seq.Width, CanvasHeight: seq.Height, LoopCount: seq.Loop, DurationMS: float64(seq.Duration()) / float64(time.Millisecond)}
		if a.DurationMS > 0 {
			a.AverageFPS = 1000 * float64(info.FrameCount) / a.DurationMS
		}
		for i, f := range seq.Frames {
			if f.Delay != seq.Frames[0].Delay {
				a.VariableFrameRate = true
			}
			if opts.Frames {
				ms := float64(f.Delay) / float64(time.Millisecond)
				a.FrameDelaysMS = append(a.FrameDelaysMS, ms)
				a.Frames = append(a.Frames, FrameInfo{i, f.Rect.Min.X, f.Rect.Min.Y, f.Rect.Dx(), f.Rect.Dy(), ms, f.Blend, f.Disposal})
			}
		}
		info.AnimationInfo = a
	} else {
		f, err := os.Open(path)
		if err != nil {
			return fmt.Errorf("打开图片失败: %w", err)
		}
		defer f.Close()
		if info.Format == "webp" {
			_, err = imageio.ValidateWebP(f)
		} else {
			_, _, err = image.Decode(f)
		}
		if err != nil {
			return err
		}
		info.Animated = false
	}
	info.AnimationKnown = true
	info.FullDecodeOK = new(true)
	return nil
}

// webpAnimation 从 RIFF/WEBP 文件头嗅探动画标记：动画 WebP 的第一个
// chunk 必然是 VP8X，其 flags 字节的 bit1（0x02）是 Animation 位；
// 纯 VP8/VP8L 静态图没有 VP8X，同样可以断言非动画。
// known 为 false 表示 header 不足以判断（不是 WebP 或太短）。
func webpAnimation(header []byte) (animated, known bool) {
	// 布局：0-3 "RIFF"、4-7 size、8-11 "WEBP"、12-15 第一个 chunk
	// 四字符、16-19 chunk size、20 起 chunk payload（VP8X 首字节是 flags）
	if len(header) < 21 {
		return false, false
	}
	if !bytes.HasPrefix(header, []byte("RIFF")) || !bytes.Equal(header[8:12], []byte("WEBP")) {
		return false, false
	}
	if !bytes.Equal(header[12:16], []byte("VP8X")) {
		return false, true
	}
	return header[20]&0x02 != 0, true
}
