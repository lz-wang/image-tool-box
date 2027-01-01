"""Write the Homebrew formula after checking all four Unix release assets."""

import argparse
from pathlib import Path
import re

from package import VERSION, digest


def formula(dist, version=VERSION):
    yield f'''class Itb < Formula
  desc "Image processing command-line toolbox"
  homepage "https://github.com/lz-wang/image-tool-box"
  version "{version}"
  license :cannot_represent'''
    for system in ["macos", "linux"]:
        yield f"\n  on_{system} do"
        for cpu, scope in [("arm64", "arm"), ("amd64", "intel")]:
            path = dist / f"itb_{version}_{system}_{cpu}.tar.gz"
            sha = digest(path.read_bytes())
            if (dist / (path.name + ".sha256")).read_text().splitlines() != [
                f"{sha}  {path.name}"
            ]:
                raise ValueError("Archive checksum mismatch")
            yield f'''    on_{scope} do
      url "https://github.com/lz-wang/image-tool-box/releases/download/v{version}/{path.name}"
      sha256 "{sha}"
    end'''
        yield "  end"
    yield """
  def install
    bin.install "itb"
    bash_completion.install "completions/itb.bash" => "itb"
    zsh_completion.install "completions/_itb"
    fish_completion.install "completions/itb.fish"
    pkgshare.install "completions/_itb.ps1"
  end

  test do
    assert_equal "itb v#{version}", shell_output("#{bin}/itb --version").strip
    assert_path_exists bash_completion/"itb"
    assert_path_exists zsh_completion/"_itb"
    assert_path_exists fish_completion/"itb.fish"
    assert_path_exists pkgshare/"_itb.ps1"
  end
end"""


def should_update(current, candidate, version):
    if not current.exists():
        return True
    previous = current.read_text()
    if previous == candidate:
        return False
    versions = re.findall(r'^  version "(\d+\.\d+\.\d+)"$', previous, re.M)
    urls = re.findall(r'/releases/download/v([^/"]+)/', previous)
    if len(versions) != 1 or urls != [versions[0]] * 4:
        raise SystemExit("Expected one Formula version and four matching release URLs")
    old = tuple(map(int, versions[0].split(".")))
    new = tuple(map(int, version.split(".")))
    if old == new:
        raise SystemExit("Refusing to overwrite a different Formula for the same version")
    if old > new:
        return False

    def without_digests(text):
        return re.sub(r'^      sha256 "[0-9a-f]{64}"$', "      sha256", text, flags=re.M)

    if without_digests(previous.replace(versions[0], version)) != without_digests(candidate):
        raise SystemExit("Review local Formula changes before updating")
    return True


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--version", default=VERSION, help="Verified release version without v")
    parser.add_argument("--current", type=Path, help="Check the Tap Formula before updating it")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", args.version):
        parser.error("Expected X.Y.Z")
    candidate = "\n".join(formula(args.dist, args.version)) + "\n"
    if args.current:
        publish = should_update(args.current, candidate, args.version)
        print(f"publish={str(publish).lower()}")
        if not publish:
            raise SystemExit(0)
    args.output.write_text(candidate)
