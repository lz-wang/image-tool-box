package compress

import (
	"errors"
	"fmt"
	"os/exec"
	"path/filepath"
	"runtime"
	"strings"
)

// NativeErrorKind 分类原生压缩器的执行失败。
type NativeErrorKind int

const (
	// NativeErrDependency：原生程序缺少运行时动态库依赖——dyld 加载
	// 失败（macOS）、glibc 符号缺失或 ld.so 找不到共享库（Linux）。
	// 发布产物链接错误或用户环境缺库，均为确定性故障。
	NativeErrDependency NativeErrorKind = iota + 1

	// NativeErrUnavailable：原生程序无法启动（架构不匹配、可执行文件
	// 不可用等），进程从未真正运行。
	NativeErrUnavailable

	// NativeErrExecution：原生程序启动后以失败退出（普通压缩失败，
	// 如输入数据损坏）。
	NativeErrExecution
)

// NativeError 是结构化原生执行错误：保留工具名、失败类别、原始错误与
// 标准错误输出，供 transport 层（internal/cmd）映射稳定错误码。
type NativeError struct {
	Tool   string
	Kind   NativeErrorKind
	Stderr string
	Err    error
}

func (e *NativeError) Error() string {
	switch e.Kind {
	case NativeErrDependency:
		return dependencyMessage(e.Tool, e.Stderr)
	case NativeErrUnavailable:
		if detail := strings.TrimSpace(e.Stderr); detail != "" {
			return fmt.Sprintf("%s 无法启动（架构不匹配或可执行文件不可用）: %v: %s", e.Tool, e.Err, detail)
		}
		return fmt.Sprintf("%s 无法启动（架构不匹配或可执行文件不可用）: %v", e.Tool, e.Err)
	default:
		if detail := strings.TrimSpace(e.Stderr); detail != "" {
			return fmt.Sprintf("%s 执行失败: %s", e.Tool, detail)
		}
		return fmt.Sprintf("%s 执行失败: %v", e.Tool, e.Err)
	}
}

// Unwrap 保留原始错误供 errors.Is / errors.As。
func (e *NativeError) Unwrap() error { return e.Err }

// dependencyMessage 生成依赖缺失的用户指引：优先给出缺失库名，
// 旧版本故障附带升级与（macOS lcms2 场景下的）临时安装建议。
func dependencyMessage(tool, stderr string) string {
	detail := strings.TrimSpace(stderr)
	switch {
	case strings.Contains(detail, "GLIBC_"):
		return fmt.Sprintf("当前 Linux 运行环境无法满足内置压缩器 %s 的 glibc 依赖；官方 Linux 构建兼容基线为 glibc >= 2.28: %s", tool, detail)
	case strings.Contains(detail, "dyld"), strings.Contains(detail, "loading shared libraries"):
		message := fmt.Sprintf("%s 缺少运行时动态库依赖: %s", tool, detail)
		if lib := missingLibraryName(detail); lib != "" {
			message = fmt.Sprintf("%s 无法加载动态库 %s: %s", tool, lib, detail)
		}
		if runtime.GOOS == "darwin" && strings.Contains(strings.ToLower(missingLibraryName(detail)), "lcms2") {
			return message + "\n请升级 itb 至修复版本；旧版本临时方案: brew install little-cms2"
		}
		return message + "\n请升级 itb 至修复版本"
	default:
		return fmt.Sprintf("%s 缺少运行时动态库依赖: %s\n请升级 itb 至修复版本", tool, detail)
	}
}

// missingLibraryName 从 dyld / ld.so 错误输出中提取缺失库的文件名；
// 无法识别时返回空串。
func missingLibraryName(stderr string) string {
	for _, prefix := range []string{"Library not loaded: ", "loading shared libraries: "} {
		if idx := strings.Index(stderr, prefix); idx >= 0 {
			rest := stderr[idx+len(prefix):]
			if end := strings.IndexAny(rest, " :\n"); end > 0 {
				return filepath.Base(rest[:end])
			}
		}
	}
	return ""
}

// isDependencyFailure 依据 stderr 特征识别动态库加载失败。
func isDependencyFailure(stderr string) bool {
	if strings.Contains(stderr, "GLIBC_") && strings.Contains(strings.ToLower(stderr), "not found") {
		return true
	}
	if strings.Contains(stderr, "dyld") {
		lower := strings.ToLower(stderr)
		return strings.Contains(lower, "not loaded") || strings.Contains(lower, "not found") ||
			strings.Contains(lower, "no such file") || strings.Contains(lower, "image not found")
	}
	return strings.Contains(stderr, "error while loading shared libraries")
}

func runCommand(cmd *exec.Cmd) error {
	var stderr strings.Builder
	cmd.Stderr = &stderr
	if err := cmd.Run(); err != nil {
		return commandError(cmd, err, stderr.String())
	}
	return nil
}

// commandError 把原生命令失败包装为结构化 NativeError：
//   - 依赖缺失特征（dyld / glibc / ld.so）→ NativeErrDependency；
//   - 非 ExitError（进程从未启动）→ NativeErrUnavailable；
//   - 其余（进程运行后失败退出）→ NativeErrExecution。
func commandError(cmd *exec.Cmd, err error, stderr string) error {
	kind := NativeErrExecution
	if isDependencyFailure(stderr) {
		kind = NativeErrDependency
	} else {
		var exitErr *exec.ExitError
		if !errors.As(err, &exitErr) {
			kind = NativeErrUnavailable
		}
	}
	return &NativeError{
		Tool:   filepath.Base(cmd.Path),
		Kind:   kind,
		Stderr: stderr,
		Err:    err,
	}
}
