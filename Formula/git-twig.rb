class GitTwig < Formula
  desc "Lightweight Git worktrees using native copy-on-write files"
  homepage "https://github.com/leostera/git-twig"
  version "0.9.0"
  license "MIT"
  head "https://github.com/leostera/git-twig.git", branch: "main"

  depends_on "git"
  depends_on "rust" => :build if build.head?

  on_macos do
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.9.0/git-twig-v0.9.0-aarch64-apple-darwin.tar.gz"
      sha256 "0aef6cbbe3407221126dfda84d26166f9ccdf71cff9bd2a020df15ba8a465d91"
    end
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.9.0/git-twig-v0.9.0-x86_64-apple-darwin.tar.gz"
      sha256 "63b1339629030d001dffb747d8a5b96a4d1f57ef29e56682ea564eccaebca126"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.9.0/git-twig-v0.9.0-x86_64-unknown-linux-musl.tar.gz"
      sha256 "261e7d97e26ecdf04cb34cfb2d1de0f7442cb2791a9fbba1b2a82453b77025fa"
    end
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.9.0/git-twig-v0.9.0-aarch64-unknown-linux-musl.tar.gz"
      sha256 "0ed537bd996b04e0c8c96c20946d5b81c50886cf056b41a2789d5ce3229e487b"
    end
  end

  def install
    if build.head?
      system "cargo", "install", "--locked", "--path", "crates/git-twig", "--root", prefix
      man1.install "crates/git-twig/man/git-twig.1"
    else
      bin.install "git-twig"
      man1.install "git-twig.1"
    end
  end

  def caveats
    <<~EOS
      To onboard your coding agent, ask it to run `git twig skill` and follow it.
      It explains when and how to create worktrees with Twig.
    EOS
  end

  test do
    assert_match "git-twig", shell_output("#{bin}/git-twig --version")
  end
end

