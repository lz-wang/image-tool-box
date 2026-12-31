"""Write the Homebrew formula after checking all four Unix release assets."""

import argparse
from pathlib import Path

from package import VERSION, digest


def formula(dist):
    yield f'''class Itb < Formula
  desc "Image processing command-line toolbox"
  homepage "https://github.com/lz-wang/image-tool-box"
  version "{VERSION}"
  license :cannot_represent'''
    for system in ["macos", "linux"]:
        yield f"\n  on_{system} do"
        for cpu, scope in [("arm64", "arm"), ("amd64", "intel")]:
            path = dist / f"itb_{VERSION}_{system}_{cpu}.tar.gz"
            sha = digest(path.read_bytes())
            if (dist / (path.name + ".sha256")).read_text().splitlines() != [
                f"{sha}  {path.name}"
            ]:
                raise ValueError("Archive checksum mismatch")
            yield f'''    on_{scope} do
      url "https://github.com/lz-wang/image-tool-box/releases/download/v{VERSION}/{path.name}"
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


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--dist", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.write_text("\n".join(formula(args.dist)) + "\n")
