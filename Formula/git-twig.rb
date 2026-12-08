class GitTwig < Formula
  desc "Lightweight Git worktrees using native copy-on-write files"
  homepage "https://github.com/leostera/git-twig"
  version "0.8.0"
  license "MIT"
  head "https://github.com/leostera/git-twig.git", branch: "main"

  depends_on "git"
  depends_on "rust" => :build if build.head?

  on_macos do
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.8.0/git-twig-v0.8.0-aarch64-apple-darwin.tar.gz"
      sha256 "578a91eddbcb2ff8dc68c754adbdb4a578aa98049e200ff882fbde6a46b4c982"
    end
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.8.0/git-twig-v0.8.0-x86_64-apple-darwin.tar.gz"
      sha256 "cdc988e5fe9633fc64d402a7735fc8f7b655973cd4d7cc9236844dd09c27a229"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/leostera/git-twig/releases/download/v0.8.0/git-twig-v0.8.0-x86_64-unknown-linux-musl.tar.gz"
      sha256 "aa5ba25594ec10469d4019b8a951508d7f5c0b1f82d562e871afe662afc06639"
    end
    on_arm do
      url "https://github.com/leostera/git-twig/releases/download/v0.8.0/git-twig-v0.8.0-aarch64-unknown-linux-musl.tar.gz"
      sha256 "8d6ab85192569a3c72be2a348dda72c925fcd4869585009c322f5dd0573d1872"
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

