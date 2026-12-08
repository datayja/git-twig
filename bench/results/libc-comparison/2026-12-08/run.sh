#!/bin/sh
# musl vs glibc: same commit, paired native creates on fresh XFS. Raw JSON lines.
set -eu
out=/work/musl-vs-glibc
mkdir -p "$out"
log() { echo "$(date -u +%FT%TZ) $*" >> "$out/progress.log"; }
log start
git config --global --add safe.directory '*'
apt-get update -qq >/dev/null && apt-get install -y -qq xfsprogs bc file >/dev/null
rustup target add x86_64-unknown-linux-musl >/dev/null 2>&1
cd /tmp && git clone -q https://github.com/leostera/git-twig src && cd src && git checkout -q de9dfb4
commit=$(git rev-parse HEAD)
cargo build -q --release --locked -p git-twig --target x86_64-unknown-linux-gnu
cargo build -q --release --locked -p git-twig --target x86_64-unknown-linux-musl
for libc in gnu musl; do
  mkdir -p /bin-$libc && cp target/x86_64-unknown-linux-$libc/release/git-twig /bin-$libc/
done
log built
truncate -s 40G /tmp/xfs.img && mkfs.xfs -q -m reflink=1 /tmp/xfs.img && mkdir -p /mnt/xfs && mount -o loop /tmp/xfs.img /mnt/xfs
for pin in linux:23c62304dde29abe92013d85910d03a77dada35d openclaw:410c0dda40702e25263b49b8b7d0786a5e49e366 pulumi:430261138aa08539cd598b9269bfe8f82fd49b78; do
  repo=${pin%%:*}; commit_pin=${pin#*:}
  git clone -q --no-checkout /work/inputs/$repo.git /mnt/xfs/$repo
  git -C /mnt/xfs/$repo checkout -q --detach "$commit_pin"
  test "$(git -C /mnt/xfs/$repo rev-parse HEAD)" = "$commit_pin"
done
log cloned
meta="{\"commit\":\"$commit\",\"rustc\":\"$(rustc --version)\",\"git\":\"$(git --version)\",\"kernel\":\"$(uname -r)\",\"gnu\":\"$(sha256sum /bin-gnu/git-twig | cut -c1-64)\",\"musl\":\"$(sha256sum /bin-musl/git-twig | cut -c1-64)\",\"gnuFile\":\"$(file -b /bin-gnu/git-twig | cut -c1-60)\",\"muslFile\":\"$(file -b /bin-musl/git-twig | cut -c1-60)\"}"
echo "$meta" > "$out/provenance.json"
create() { # libc repo label
  dest=/mnt/xfs/wt-$1-$2-$3
  sync
  start=$(date +%s.%N)
  status=0; ( cd /mnt/xfs/$2 && PATH=/bin-$1:$PATH TWIG_TRACE=1 git twig new --detach "$dest" HEAD > /tmp/create.out 2>&1 ) || status=$?
  end=$(date +%s.%N)
  native=false; grep -q 'Linux reflink CoW: verified tracked files' /tmp/create.out && native=true
  sstart=$(date +%s.%N); git -C "$dest" status --porcelain > /tmp/status.out 2>&1 || true; send=$(date +%s.%N)
  clean=true; [ -s /tmp/status.out ] && clean=false
  echo "{\"libc\":\"$1\",\"repo\":\"$2\",\"round\":\"$3\",\"createS\":$(echo "$end - $start" | bc),\"firstStatusS\":$(echo "$send - $sstart" | bc),\"exit\":$status,\"native\":$native,\"clean\":$clean}" >> "$out/results.jsonl"
  cp /tmp/create.out "/work/musl-vs-glibc/create-$1-$2-$3.log"
  git -C /mnt/xfs/$2 worktree remove --force "$dest" || true; git -C /mnt/xfs/$2 worktree prune
}
for repo in linux openclaw pulumi; do
  create gnu $repo warmup; create musl $repo warmup
  for r in 1 2 3 4 5; do
    if [ $((r % 2)) -eq 1 ]; then create gnu $repo $r; create musl $repo $r; else create musl $repo $r; create gnu $repo $r; fi
  done
  log "done $repo"
done
umount /mnt/xfs
log finished
