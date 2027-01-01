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
- ビルドの引数 `BUILD_RUNTIME` (既定 0) を 1 にすると、ランタイム (`cirka_rt.lib`・`libcirka_rt.a`) も作る。**ランタイムは、移植 (FEAT-0053・FEAT-0054、P2C-2 の 2 回目) が入るまで、CI でもビルドも検査もしない** (`--runtime` を付けない)。
- Rust のバージョンは `rust-toolchain.toml` から読む。`scripts/build-cross.sh` が `RUST_CHANNEL` として渡し、Dockerfile がそれを入れて `RUSTUP_TOOLCHAIN` に固定し、`rustc --version` が違えばビルドを失敗させる (ベースイメージの環境変数で別のコンパイラが使われないように)。
- Windows のリンクは `/ignore:4099` を付ける (CRT のライブラリに PDB がなく、`lld-link` が LNK4099 を大量に出して本物の警告を埋めるため)。
- 成果物の検査 (`scripts/check-cross-artifacts.py`): macOS の arm64 のスライスにはコード署名 (`LC_CODE_SIGNATURE`) が要る。コンテキストは `.dockerignore` (`target/`・`_build/`・`docs/artifacts/`・`.env`・`.git/` を除く)。
- Docker のあるホストで動かす (開発用コンテナの中ではない)。出力は `docs/artifacts/cross/<os>/` (git 管理外)。
- CI では `ci-cross:` の制御行があるときだけ動く ([10-testing.md](../docs/design/10-testing.md) §6.3)。
- 詳細とライセンス (Microsoft の CRT・SDK、Apple の SDK) は [15-gpu-and-remote.md](../docs/design/15-gpu-and-remote.md) §3.2。

## Dockerfile.windows-mingw-trial

mingw-w64 (UCRT) でのリンクの 2 つの形を比べる、FEAT-0351 の最初の試し ([23-distribution.md](../docs/design/23-distribution.md) §4.2)。
`scripts/build-cross.sh windows-mingw-trial` (CI は `ci-cross: windows-mingw-trial`) が使う。

- どのステージも `ubuntu:24.04` から始め、cargo-xwin のイメージも xwin のキャッシュも使わない。C の側は `dist/pins.toml` の `[llvm-mingw]`
  (URL・大きさ・SHA-256 を取得の直後に確かめる) だけ。
- 成果物は `mingw-trial/` (`bin-i/`・`bin-ii/`・`expected/`・`stdin/`・形ごとの `manifest-i.tsv` と `manifest-ii.tsv` (その形でリンクできた
  実行ファイルだけ)・`manifest-units-i.tsv`・`facts/`・`gnullvm/cirka.exe`)。中身は `scripts/build-mingw-trial.sh` の先頭に書いてある。
- `gnullvm/cirka.exe` は import 表を読むためだけにある (23 §4.4。`facts/gnullvm/cirka.exe.imports.txt`)。Windows のホストで動かすものではなく、
  どのマニフェストにも載せない。
- 実行ファイルが import する llvm-mingw の DLL (`libunwind.dll` など) は、その実行ファイルの隣に写す (Windows での実行が 0xC0000135 で止まらない
  ように)。import は事実として `facts/` に残り、写した DLL と理由は `facts/shipped-dlls.tsv` にある。

## Dockerfile.windows-mingw

mingw の形 ((ii)) で、本物のドライバが Windows のプログラムをリンクする、FEAT-0351 の単位 2 ([23-distribution.md](../docs/design/23-distribution.md) §4.2・§8.1)。
`scripts/build-cross.sh windows-mingw` (CI は `ci-cross: windows-mingw`) が使う。`--runtime`・`--tests` は付けない。

- 試しの `tool`・`llvm-mingw`・`rust` のステージに、インストール後の配置を作る `layout` (`scripts/build-mingw-layout.sh`) と、LLVM のない素の
  `ubuntu:24.04` でリンクする `link` (`scripts/build-win-tests-mingw.sh`) を足す。どのステージも cargo-xwin のイメージも xwin のキャッシュも
  使わない。`link` のステージは `libstdc++6`・`zlib1g`・`libzstd1` と配置だけを持ち、`CIRKA_CLANG`・`CIRKA_RUNTIME_DIR`・`CIRKA_WINDOWS_SDK_DIR` を外してリンクする。
- 単位 3 でステージ `compilers` を足した。`tool` から始まり (`rust` に依存しない)、`rustup target add x86_64-pc-windows-gnullvm` (`x86_64-pc-windows-gnu` への代わりの道はない) と llvm-mingw の clang (リンカ) で `cirka.exe`・`achc.exe` を作る。`+crt-static` (`libunwind` を静的に入れる) と `strip=debuginfo` (DWARF を捨てる) を付ける ([23-distribution.md](../docs/design/23-distribution.md) §4.4)。
- 成果物は `tests-win/` と `cirka.exe`・`achc.exe` (`tests-win/` は `manifest.tsv`・`bin/`・`expected/`・`stdin/`。`build-win-tests.sh` と同じ形と名前なので、`scripts/win-run-tests.ps1` がそのまま動かせる)。
- `scripts/check-cross-artifacts.py windows-mingw DIR --list tests/cirkalang/windows-smoke.txt` が検査する。
- FEAT-0347 R6a で、`artifact` の後ろにステージ `z3` (`FROM llvm-mingw`) と `z3-artifact` (`FROM scratch`) を足した。Windows の z3 を、`dist/pins.toml` の `[z3-4.8.16-source]` のソース (大きさと SHA-256 とメンバーを展開の前に確かめる) から、llvm-mingw の clang と z3 の CMake でビルドする (`-static`。UCRT は DLL のまま)。成果物は `z3-build.txt` (1 行目が `built`・`failed`・`skipped`。ビルドの失敗ではイメージのビルドは止まらない。`failed` には `errors:` の行とエラーの行が続く) と、`built` のときの `z3.exe`・`LICENSE.txt`。`scripts/build-cross.sh windows-z3` (`--target z3-artifact`) だけがビルドし、`check-cross-artifacts.py windows-z3` が検査する。D2 のステージはどれも z3 を名指さないので、`windows-mingw` (`--target artifact`) が作るものは変わらない ([23-distribution.md](../docs/design/23-distribution.md) §8.3)。

## Dockerfile.dist-tools

`scripts/dist-archive.sh` を動かす道具のイメージ (FEAT-0347 R5c、[23-distribution.md](../docs/design/23-distribution.md) §10.2)。`ci.yml` のジョブ `dist`
(`ci-dist: archives`) が `docker build -f docker/Dockerfile.dist-tools -t cirka-dist-tools docker` で作り、アーカイブの組み立てをその中で行う。レジストリには置かない。

- メインの `Dockerfile` と同じ基底 (`ubuntu:24.04`) に、python3・xz-utils・ca-certificates と、apt.llvm.org の `llvm-23` (`llvm-lipo` のため) だけを入れる。
  鍵の扱いとソースの行はメインの `Dockerfile` と同じで、試験 (`tests/cross_build.rs`) が 2 つの一致を見る。
- ソースは入れない。ジョブがチェックアウト・products・キャッシュ・出力をマウントする。
