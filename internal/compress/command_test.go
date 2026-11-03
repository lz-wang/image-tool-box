package compress

import (
	"errors"
	"os/exec"
	"strings"
	"testing"
)

func pngquantCommand() *exec.Cmd {
	return exec.Command("/cache/itb/bins/darwin-arm64/abc/pngquant")
}

// TestCommandErrorClassification 锁定原生执行失败的三类结构化分类：
// 依赖缺失（dyld / glibc / ld.so）、无法启动、普通执行失败。
func TestCommandErrorClassification(t *testing.T) {
	tests := []struct {
		name       string
		err        error
		stderr     string
		wantKind   NativeErrorKind
		wantInMsg  []string
		notInMsg   string
	}{
		{
			name:      "dyld library not loaded",
			err:       errors.New("signal: abort trap"),
			stderr:    "dyld[97306]: Library not loaded: /usr/local/opt/little-cms2/lib/liblcms2.2.dylib\n  Referenced from: /cache/.../pngquant\n  Reason: image not found",
			wantKind:  NativeErrDependency,
			wantInMsg: []string{"pngquant", "liblcms2.2.dylib", "升级"},
		},
		{
			name:      "dyld symbol not found",
			err:       errors.New("signal: abort trap"),
			stderr:    "dyld[1]: Symbol not found: _cmsCreateTransform, referenced from: pngquant",
			wantKind:  NativeErrDependency,
			wantInMsg: []string{"pngquant", "升级"},
			notInMsg:  "brew install little-cms2",
		},
		{
			name:      "glibc symbol missing",
			err:       errors.New("exit status 1"),
			stderr:    "pngquant: /lib64/libc.so.6: version `GLIBC_2.28' not found (required by pngquant)",
			wantKind:  NativeErrDependency,
			wantInMsg: []string{"glibc >= 2.28", "pngquant"},
		},
		{
			name:      "ld.so shared object missing",
			err:       errors.New("exit status 127"),
			stderr:    "pngquant: error while loading shared libraries: liblcms2.so.2: cannot open shared object file: No such file or directory",
			wantKind:  NativeErrDependency,
			wantInMsg: []string{"liblcms2.so.2", "升级"},
		},
		{
			name:      "cannot start (no ExitError)",
			err:       errors.New("fork/exec /cache/itb/bins/darwin-arm64/abc/oxipng: exec format error"),
			wantKind:  NativeErrUnavailable,
			wantInMsg: []string{"oxipng", "无法启动"},
		},
		{
			name:      "ordinary native failure",
			err:       &exec.ExitError{},
			stderr:    "pngquant: cannot load file",
			wantKind:  NativeErrExecution,
			wantInMsg: []string{"pngquant", "cannot load file"},
		},
		{
			name:      "ordinary native failure without stderr",
			err:       &exec.ExitError{},
			wantKind:  NativeErrExecution,
			wantInMsg: []string{"pngquant 执行失败"},
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			cmd := pngquantCommand()
			if tt.name == "cannot start (no ExitError)" {
				cmd = exec.Command("/cache/itb/bins/darwin-arm64/abc/oxipng")
			}
			err := commandError(cmd, tt.err, tt.stderr)

			var native *NativeError
			if !errors.As(err, &native) {
				t.Fatalf("commandError() = %T, want *NativeError", err)
			}
			if native.Kind != tt.wantKind {
				t.Fatalf("kind = %v, want %v", native.Kind, tt.wantKind)
			}
			if !errors.Is(err, tt.err) {
				t.Fatal("NativeError must unwrap to the original error")
			}
			for _, want := range tt.wantInMsg {
				if !strings.Contains(err.Error(), want) {
					t.Fatalf("message %q missing %q", err.Error(), want)
				}
			}
			if tt.notInMsg != "" && strings.Contains(err.Error(), tt.notInMsg) {
				t.Fatalf("message %q must not contain %q", err.Error(), tt.notInMsg)
			}
		})
	}
}

// TestCommandErrorToolNameFromPath 工具名取自可执行文件路径的 basename。
func TestCommandErrorToolNameFromPath(t *testing.T) {
	cmd := exec.Command("/cache/itb/bins/darwin-arm64/abc/djpeg-static")
	err := commandError(cmd, &exec.ExitError{}, "not a JPEG file")
	var native *NativeError
	if !errors.As(err, &native) {
		t.Fatalf("got %T, want *NativeError", err)
	}
	if native.Tool != "djpeg-static" {
		t.Fatalf("tool = %q, want djpeg-static", native.Tool)
	}
	if native.Stderr != "not a JPEG file" {
		t.Fatalf("stderr = %q, want preserved raw stderr", native.Stderr)
	}
}

// TestDependencyMessagePlatformMatrix 锁定依赖缺失消息的平台差异：
// brew 临时方案仅出现在 darwin + lcms2 场景；任何平台都必须给出
// 升级建议。直接驱动 dependencyMessageFor，使双平台行为在任何
// 开发机（含 Linux CI）上都可验证。
func TestDependencyMessagePlatformMatrix(t *testing.T) {
	lcms2Stderr := "dyld[97306]: Library not loaded: /usr/local/opt/little-cms2/lib/liblcms2.2.dylib\n  Reason: image not found"
	libpngStderr := "dyld[97306]: Library not loaded: /opt/homebrew/opt/libpng/lib/libpng16.16.dylib\n  Reason: image not found"
	glibcStderr := "pngquant: /lib64/libc.so.6: version `GLIBC_2.28' not found (required by pngquant)"

	tests := []struct {
		name      string
		goos      string
		stderr    string
		wantIn    []string
		notIn     string
	}{
		{
			name:   "darwin lcms2 carries brew workaround",
			goos:   "darwin",
			stderr: lcms2Stderr,
			wantIn: []string{"pngquant", "liblcms2.2.dylib", "升级 itb", "brew install little-cms2"},
		},
		{
			name:   "linux lcms2 has upgrade advice only",
			goos:   "linux",
			stderr: lcms2Stderr,
			wantIn: []string{"pngquant", "liblcms2.2.dylib", "升级 itb"},
			notIn:  "brew install little-cms2",
		},
		{
			name:   "darwin non-lcms2 has upgrade advice only",
			goos:   "darwin",
			stderr: libpngStderr,
			wantIn: []string{"pngquant", "libpng16.16.dylib", "升级 itb"},
			notIn:  "brew install little-cms2",
		},
		{
			name:   "windows lcms2 has upgrade advice only",
			goos:   "windows",
			stderr: lcms2Stderr,
			wantIn: []string{"升级 itb"},
			notIn:  "brew install little-cms2",
		},
		{
			name:   "glibc message identical across platforms",
			goos:   "linux",
			stderr: glibcStderr,
			wantIn: []string{"glibc >= 2.28", "GLIBC_2.28"},
			notIn:  "brew install little-cms2",
		},
	}
	for _, tt := range tests {
		t.Run(tt.name, func(t *testing.T) {
			msg := dependencyMessageFor(tt.goos, "pngquant", tt.stderr)
			for _, want := range tt.wantIn {
				if !strings.Contains(msg, want) {
					t.Fatalf("message %q missing %q", msg, want)
				}
			}
			if tt.notIn != "" && strings.Contains(msg, tt.notIn) {
				t.Fatalf("message %q must not contain %q", msg, tt.notIn)
			}
		})
	}
}

// TestRunCommandRealFailure 用真实子进程验证 runCommand 产生结构化错误。
func TestRunCommandRealFailure(t *testing.T) {
	cmd := exec.Command("sh", "-c", "echo boom >&2; exit 3")
	err := runCommand(cmd)
	if err == nil {
		t.Fatal("runCommand must fail")
	}
	var native *NativeError
	if !errors.As(err, &native) {
		t.Fatalf("got %T, want *NativeError", err)
	}
	if native.Kind != NativeErrExecution {
		t.Fatalf("kind = %v, want NativeErrExecution", native.Kind)
	}
	if !strings.Contains(native.Stderr, "boom") {
		t.Fatalf("stderr = %q, want captured stderr", native.Stderr)
	}
	if native.Tool != "sh" {
		t.Fatalf("tool = %q, want sh", native.Tool)
	}
	var exitErr *exec.ExitError
	if !errors.As(err, &exitErr) {
		t.Fatal("NativeError must unwrap to the real *exec.ExitError")
	}
}
