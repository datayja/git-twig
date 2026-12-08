class GitTwig < Formula
  desc "Lightweight Git worktrees using native copy-on-write files"
  homepage "https://github.com/leostera/git-twig"
  version "0.7.0"
  license "MIT"
  head "https://github.com/leostera/git-twig.git", branch: "main"

  depends_on "git"
  depends_on "rust" => :build if build.head?

  on_macos do
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.7.0/git-twig-v0.7.0-aarch64-apple-darwin.tar.gz"
      sha256 "357291e8edda4cfaac5ef408e244878ee1212f18fdac6ee931268ef2c43778b9"
    end
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.7.0/git-twig-v0.7.0-x86_64-apple-darwin.tar.gz"
      sha256 "748ba250764b9ea864938c92e7d54646468c5e069438fa997a077f961a257f5c"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.7.0/git-twig-v0.7.0-x86_64-unknown-linux-musl.tar.gz"
      sha256 "19aad799a8cf685d7afb34e41a2286a20aed467975da4c354a9cc7270b81eb58"
    end
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.7.0/git-twig-v0.7.0-aarch64-unknown-linux-musl.tar.gz"
      sha256 "df867ae52f9ace436b472d01b8731557e306a3333dba837d31348cb285806711"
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

