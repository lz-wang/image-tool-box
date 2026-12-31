# Image Tool Box

Verify the archive against its matching SHA-256 file before extraction.
Extract the archive into a new directory. Run `./itb --version` on macOS or Linux.
In PowerShell, run `.\itb.exe --version`. Put the executable in a directory on your PATH.
The optional scripts in `completions/` support Bash, Zsh, Fish and PowerShell.

Run `itb --help` before updating scripts from v0.12.
Use `itb inspect input.png --strict --full-decode --json` to check a file.
Use `-o` for a separate output file. Keep the originals and verify legacy WebP images.
Remote HTTP access requires an ITB_API_TOKEN and an HTTPS reverse proxy.

先按同名校验文件核对 SHA-256，再解压到新目录。macOS 和 Linux 执行 `./itb --version`。
Windows PowerShell 执行 `.\itb.exe --version`。将程序放入 PATH 中的目录。
按需加载 `completions/` 中对应终端的补全脚本。

从 v0.12 升级时，先按 `itb --help` 调整调用脚本。用 `-o` 指定独立输出。
保留原图并单独核对历史 WebP。远程服务须配置 ITB_API_TOKEN 和 HTTPS 反向代理。

[Documentation and migration guide](https://github.com/lz-wang/image-tool-box#readme)
