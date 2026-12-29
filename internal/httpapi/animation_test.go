package httpapi

import (
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"testing"
	"time"

	"imagetoolbox/internal/animation"
	"imagetoolbox/internal/inspect"
)

func TestAnimationEndpoints(t *testing.T) {
	h := mustNew(t, Config{NoAuth: true})
	input := formFile{"input", "test.gif", testAnimatedGIF(t, 3)}
	post := func(op string, fields map[string]string, status int, files ...formFile) []byte {
		t.Helper()
		w := httptest.NewRecorder()
		h.ServeHTTP(w, newMultipartRequest(t, http.MethodPost, "/api/v1/"+op, fields, files...))
		if w.Code != status {
			t.Fatalf("%s: HTTP %d: %.200s", op, w.Code, w.Body.String())
		}
		return w.Body.Bytes()
	}
	for _, tc := range []struct {
		op     string
		fields map[string]string
		kind   string
		w, h   int
	}{
		{"compress", nil, "gif", 8, 8},
		{"resize", map[string]string{"width": "4"}, "gif", 4, 4},
		{"rotate", map[string]string{"angle": "90"}, "gif", 8, 8},
		{"crop", map[string]string{"anchor": "left", "width": "50%"}, "gif", 4, 8},
		{"watermark", map[string]string{"scale": "0.5"}, "gif", 8, 8},
		{"grayscale", map[string]string{"levels": "4"}, "apng", 8, 8},
		{"convert", map[string]string{"to": "webp", "lossless": "true"}, "webp", 8, 8},
		{"convert", map[string]string{"to": "apng"}, "apng", 8, 8},
	} {
		t.Run(tc.op+"-"+tc.kind, func(t *testing.T) {
			files := []formFile{input}
			if tc.op == "watermark" {
				files = append(files, formFile{"image", "logo.png", testPNG(t, 2, 2)})
			}
			data := post(tc.op, tc.fields, 200, files...)
			path := filepath.Join(t.TempDir(), "out."+tc.kind)
			if err := os.WriteFile(path, data, 0600); err != nil {
				t.Fatal(err)
			}
			s, err := animation.Open(path, animation.Runtime{})
			if err != nil || s == nil || s.Format != tc.kind || s.Width != tc.w || s.Height != tc.h || s.Duration() != 300*time.Millisecond || len(s.Frames) != 3 {
				t.Fatalf("%+v %v", s, err)
			}
			if err = s.Validate(); err != nil {
				t.Fatal(err)
			}
		})
	}
	var result inspect.Result
	if err := json.Unmarshal(post("inspect", map[string]string{"frames": "true"}, 200, input), &result); err != nil {
		t.Fatal(err)
	}
	if result.Image == nil || result.Image.AnimationInfo == nil || len(result.Image.Frames) != 3 || result.Image.DurationMS != 300 {
		t.Fatal(result)
	}
	post("convert", map[string]string{"to": "jpeg"}, 415, input)
	post("convert", map[string]string{"to": "jpeg", "frame": "0"}, 200, input)
	post("watermark", nil, 415, input, formFile{"image", "logo.gif", input.content})
	h = mustNew(t, Config{NoAuth: true, MaxWorkingBytes: 100})
	post("inspect", map[string]string{"full-decode": "true"}, 413, input)
	post("resize", map[string]string{"width": "4"}, 413, input)
}
