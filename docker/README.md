# docker/

開発用コンテナ (`compose.yaml`) の設定ファイル。

## seccomp.json

コンテナの seccomp プロファイル。Docker の既定のプロファイルに、規則を 1 つだけ足したもの (FEAT-0084)。

- 元: [moby/profiles](https://github.com/moby/profiles) の `seccomp/default.json`、タグ `seccomp/v0.2.3`
  (Docker 29.8.0 が組み込んでいる版。Apache License 2.0)。
- 変更: `personality` の引数 `262144` (`PER_LINUX | ADDR_NO_RANDOMIZE`) を許す規則を、既存の `personality` の規則の後に追加した。
  ほかは元のまま。

追加の理由: Ubuntu 24.04 の既定の高エントロピーの ASLR (`vm.mmap_rnd_bits=32`) では、ThreadSanitizer (LLVM 18) は
`personality(2)` で ASLR を切って自分を再実行する。既定のプロファイルはこの引数を許さないため、TSan のプログラムが起動できない
(05-runtime.md §9.7、10-testing.md)。ASLR を切るのは TSan で計装したプロセスだけで、ほかのプロセスには影響しない。

Docker を更新して既定のプロファイルが変わったら、新しい版の `default.json` に同じ規則を足して置き換える。

## Dockerfile.windows / Dockerfile.macos

`cirka`・`achc` を Windows (`x86_64-pc-windows-msvc`、cargo-xwin) と macOS (universal2、cargo-zigbuild) 向けにクロスビルドする
Dockerfile (FEAT-0053、FEAT-0054、ADR-252)。開発用コンテナ (`compose.yaml`) とは別で、**`scripts/build-cross.sh <windows|macos>` が使う**。

- ベースイメージは `messense/cargo-xwin`・`messense/cargo-zigbuild` で、ダイジェストで固定している (利用者の veil-proxy と同じ)。更新するときは両方の Dockerfile と `tests/cross_build.rs` が見る固定 (`@sha256:` の 64 桁) を直す。
- ステージは `tool-builder` → `cacher` → `builder` → `artifact` (`FROM scratch`)。`cacher` は Microsoft の CRT・Windows SDK (Windows) と zig のキャッシュ (macOS) を取得する。ソースの変更ではやり直さない。
- ビルドの引数 `BUILD_RUNTIME` (既定 0) を 1 にすると、ランタイム (`cirka_rt.lib`・`libcirka_rt.a`) も作る。ランタイムの移植が終わるまで無効にしておく。
- Rust のバージョンは `rust-toolchain.toml` から読む。コンテキストは `.dockerignore` (`target/`・`_build/`・`docs/artifacts/`・`.env`・`.git/` を除く)。
- Docker のあるホストで動かす (開発用コンテナの中ではない)。出力は `docs/artifacts/cross/<os>/` (git 管理外)。
- CI では `ci-cross:` の制御行があるときだけ動く ([10-testing.md](../docs/design/10-testing.md) §6.2)。
- 詳細とライセンス (Microsoft の CRT・SDK、Apple の SDK) は [15-gpu-and-remote.md](../docs/design/15-gpu-and-remote.md) §3.2。
