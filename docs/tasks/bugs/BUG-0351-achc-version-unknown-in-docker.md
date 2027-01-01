# BUG-0351: Docker の中で作った `achc` の `--version` が `aCHC unknown` を出す

- 状態: done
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

Docker の中で作った `achc` も、作ったコミットを示す (`unknown` ではなく)。aCHC には版を付けない (ADR-024) ので、出すのはコミットだけ。`achc` は配布のアーカイブに入らない (23 §8.3) が、クロスビルドの成果物は遠隔の Windows・macOS での確かめに使う。

## 原因

`crates/achc/build.rs` は `git rev-parse --short HEAD` の出力を `ACHC_COMMIT` にし、失敗すると `unknown` にする。`crates/achc/src/main.rs` は `--version` で `aCHC {ACHC_COMMIT}` を出す。`.dockerignore` が `.git/` を除くので、Docker の中のビルドには git のリポジトリがなく、`git rev-parse` が失敗する。(ソースを読んで確かめた。Docker の中では動かしていない。msvc の形の `docker/Dockerfile.windows` も Docker の中でビルドするので同じはずだが、確かめていない。)

## 修正

- [x] 回帰テスト (ビルドが外から渡されたコミットを使うこと。git がないときに版の文字が `unknown` だけにならないこと)
- [x] 修正 (案: ビルドのスクリプトと CI が `docker build --build-arg` でコミットを渡し、`build.rs` はそれを先に読み、なければ git、なければ `unknown` とする。クレートの版は出さない: aCHC には版を付けない (ADR-024)。最初の実装は版を足したが、レビューの指摘で戻した)

## メモ

- `cirka --version` はクレートの版 (`CARGO_PKG_VERSION`) を出すので、Docker の中のビルドでも正しい。
- 見つけたときの記録は FEAT-0351 の単位 5 のメモ (Windows 11 での起動の確かめ)。
- **修正 (2026-12-31。実装は書いた。この機では何もビルドも実行もしていない。CI の実行で確かめる):**
  - `crates/achc/build.rs` は環境変数 `CIRKA_COMMIT` を先に読み (空は未設定)、`cargo:rerun-if-env-changed=CIRKA_COMMIT` を出す。なければ git、なければ `unknown`。D2 の規則 (`build.rs` は常に監視、git のパスは `git rev-parse --git-path` からだけ、ないパスは監視しない) は守った。`.env.sample` に `CIRKA_COMMIT` を書いた (通常は未設定)。
  - `achc --version` は今までどおり `aCHC <コミット>` を出す。指示書は `cirka` と同じくクレートの版も出すとしたが、aCHC には版を付けない (ADR-024。`docs/design/01-architecture.md` の `achc --version` の行) ので、レビューの指摘で戻した。
  - Docker: `docker/Dockerfile.windows` の `builder`、`docker/Dockerfile.windows-mingw` の `compilers` と `maps`、`docker/Dockerfile.macos` の `builder` が、`achc` を作る cargo の `RUN` の直前に `ARG CIRKA_COMMIT=` を宣言する (環境に出るので、cargo と `build.rs` が読む。`maps` は `FROM compilers` でも ARG を引き継がないので自分で宣言する)。ほかのステージは見ない。macOS のベースイメージとダイジェストは変えていない。
  - `scripts/build-cross.sh` は `git rev-parse --short HEAD` を `--build-arg CIRKA_COMMIT=` で全ての系に渡し (git が失敗すれば空。ビルドは止めない)、`DIR/commit.txt` に書く。
  - `scripts/check-cross-artifacts.py` は `windows`・`windows-mingw`・`macos` で `commit.txt` のバイト列が `achc` に入っていることを見る。`ok` の行は `ok   DIR/commit.txt: achc.exe holds the commit <コミット>`。ファイルがない・空・入っていないときは失敗。自己試験に 6 件。旗 `--no-commit-check` は、手で作ったファイルを使う既存の試験 (`tests/cross_build.rs` の `check`) のためだけにあり、CI は渡さない (試験が確かめる)。CI のアップロードは出力ディレクトリ全体なので、`commit.txt` は成果物に入る。
  - 試験: `tests/cross_build.rs` に 8 件 (`build.rs` の順序、`--version` の行 (版を出さないこと)、ARG の位置とステージ、`build-cross.sh` の引数と `commit.txt`、git が失敗したとき、検査の 3 つの形と mingw の形、自己試験)。`tests/workspace.rs` の `versions` は変えていない (`aCHC ` で始まることを見る)。
  - 設計書: `docs/design/23-distribution.md` §4.4、`docs/design/10-testing.md` §6.3。
  - **確かめていないこと:** Docker の中で `achc.exe --version` が実際にコミットを出すこと。`ci-cross: windows,macos,windows-mingw` の実行の `check-*.log` の `commit.txt` の `ok` の行と、Windows 11 での `achc.exe --version` で確かめる。msvc の形 (`docker/Dockerfile.windows`) も同じ修正で直るはずだが、Docker の中では動かしていない。
- **レビュー (2026-12-31): FAIL、3 件を直した。** (1) `--version` の行の試験は、rustfmt が `println!` を複数の行に分けるので通らなかった。版を戻したので、試験は 1 行の `println!("aCHC {}", env!("ACHC_COMMIT"));` と、`CARGO_PKG_VERSION` を使わないことを見る。(2) `docs/design/01-architecture.md` の「`aCHC <コミットハッシュ>` を表示する (aCHC には版を付けない: ADR-024)」は正しかった。ADR-024 は利用者の指定なので、実装のほうを戻した。(3) 23 の最後の文 (配布の版の確認が `achc --version` を見る) は誤りだった: `achc` はアーカイブに入らない (23 §8.3)。版の確認は `cirka --version` だけと書き直した。
- **閉じる (2027-01-01):** 全体の実行 53057731885 (クロスの 4 つを含む) がすべて緑 (bench は skip)。検査の記録 (`check-windows.log`・`check-windows-mingw.log` と、macOS の 2 つの形の `check-macos.log`) のそれぞれに `commit.txt: … holds the commit 5816102` の `ok` の行がある (5816102 は CI が作ったコミット)。`tests/cross_build.rs` の試験は 147 件から 156 件 (足した 9 件)。遠隔の Windows で、この実行の `cross-windows-mingw` と `cross-windows` の `achc.exe --version` がどちらも `aCHC 5816102` を出した (`scripts/remote.sh win put`・`run`)。2 回目のレビューは PASS。main へのマージ 1426a4ae。
