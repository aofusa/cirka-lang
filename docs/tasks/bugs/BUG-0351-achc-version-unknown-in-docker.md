# BUG-0351: Docker の中で作った `achc` の `--version` が `aCHC unknown` を出す

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0351 (D2) の単位 5。Windows 11 での `achc.exe --version` (CI 53013135637 の `cross-windows-mingw`)
- 関連: FEAT-0347, FEAT-0348, FEAT-0351

## 現象

D2 の単位 3 の `achc.exe` (gnullvm。Docker の中でビルドしたもの) を Windows 11 で `--version` を付けて起動すると、`aCHC unknown` を出し、終了コード 0 で終わる。同じ成果物の `cirka.exe --version` は `CirkaLang v0.1.1-dev` を出す。

## 再現手順

```sh
# Docker の中で achc をビルドする (例: D2 の windows-mingw の形)
scripts/build-cross.sh windows-mingw --out out/windows-mingw
# Windows のホストで
out\windows-mingw\achc.exe --version    # aCHC unknown
```

## 期待される動作

配る `achc` は自分の版 (クレートの版と、作ったコミット) を示す。配布のワークフロー (FEAT-0347) と公開のイメージ (FEAT-0348) の前に直す。

## 原因

`crates/achc/build.rs` は `git rev-parse --short HEAD` の出力を `ACHC_COMMIT` にし、失敗すると `unknown` にする。`crates/achc/src/main.rs` は `--version` で `aCHC {ACHC_COMMIT}` を出す。`.dockerignore` が `.git/` を除くので、Docker の中のビルドには git のリポジトリがなく、`git rev-parse` が失敗する。(ソースを読んで確かめた。Docker の中では動かしていない。msvc の形の `docker/Dockerfile.windows` も Docker の中でビルドするので同じはずだが、確かめていない。)

## 修正

- [ ] 回帰テスト (ビルドが外から渡されたコミットを使うこと。git がないときに版の文字が `unknown` だけにならないこと)
- [ ] 修正 (案: ビルドのスクリプトと CI が `docker build --build-arg` でコミットを渡し、`build.rs` はそれを先に読み、なければ git、なければ `unknown` とする。`cirka` と同じく、クレートの版も出す)

## メモ

- `cirka --version` はクレートの版 (`CARGO_PKG_VERSION`) を出すので、Docker の中のビルドでも正しい。
- 見つけたときの記録は FEAT-0351 の単位 5 のメモ (Windows 11 での起動の確かめ)。
