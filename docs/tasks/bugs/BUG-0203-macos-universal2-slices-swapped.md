# BUG-0203: macOS の universal2 の `cirka` と `achc` で、arm64 のスライスが入れ替わっている

- 状態: done
- 重大度: major
- 発見箇所: FEAT-0053 の第 2b ラウンドの Mac での実行 (CI の実行 51766663532 の成果物 `cross-macos`、2026-12-25)
- 関連: FEAT-0053, FEAT-0054, ADR-286

## 現象

Docker でクロスビルドした universal2 の `cirka` を arm64 の Mac で動かすと、achc が動く。Mac のテストの一覧 (`tests/cirkalang/macos-smoke.txt`)
の 118 のビルドがすべて `achc: unsupported input file …/x.cirka` (終了コード 2) で失敗した。スライスを調べると:

| ファイル | x86_64 のスライス | arm64 のスライス |
|---|---|---|
| `cirka` | cirka | achc |
| `achc` | achc | cirka |

(各スライスの中の使い方の文 `usage: cirka <`・`usage: achc <` で判別した。)

## 再現手順

`ci-cross: macos` の成果物の `cirka` を arm64 の Mac で `cirka build x.cirka` と動かす。または、成果物のスライスの使い方の文を数える
(`check-cross-artifacts.py macos DIR` が、修正後は `the arm64 slice of cirka is achc` で失敗する)。

## 期待される動作

`cirka` のどのスライスも cirka、`achc` のどのスライスも achc。

## 原因

`docker/Dockerfile.macos` は `cargo zigbuild --target universal2-apple-darwin -p cirka -p achc` の 1 回で 2 つのパッケージを作っていた。
cargo-zigbuild は 2 つのターゲットで作った成果物を、作り終えた順に組み合わせて lipo でまとめるとみられ、2 つのターゲットで順が違うと、
別のバイナリのスライスを組み合わせる。x86_64 の Mac では正しいスライスが動くので、arm64 の Mac で初めて分かった。それまでの Mac での
確かめは、Mac の上で `cargo build -p cirka -p achc` したものを使っていた (クロスビルドの `cirka` を arm64 で動かしたのは今回が初めて)。

## 修正

- [x] 回帰テストを追加 (`check-cross-artifacts.py` の自己試験と `tests/cross_build.rs` の
  `the_checker_finds_a_slice_of_the_other_compiler`、`the_macos_build_is_universal2` の 1 回 1 パッケージの確認)
- [x] 修正 (`Dockerfile.macos` は 1 回に 1 つのパッケージを作る。1 回にバイナリが 1 つなら、組み合わせを間違えようがない)
- [x] 検査: `check-cross-artifacts.py` は、`cirka`・`achc` のどのスライスも、もう一方の使い方の文を持たないことを確かめる。
  入れ替わった実際の成果物 (実行 51766663532) は `the arm64 slice of cirka is achc`・`the arm64 slice of achc is cirka` で失敗する。
- [x] CI の `ci-cross: macos-runtime` で作り直した成果物が検査を通り、Mac でテストの一覧が動くこと (主セッションが記録する)
  (実行 51776554897、a9051907: `cirka`・`achc` の各スライスが自分の使い方の文を持つ。Mac (arm64) で 118 実行・118 通過)

## メモ

- Windows の `Dockerfile.windows` は 1 つのターゲットだけなので、組み合わせはない (`-p cirka -p achc` のまま)。
- 重大度は major: macOS の Apple シリコンで、配る `cirka`・`achc` が別のプログラムとして動く。
- 2026-12-25 CI: 実行 51776554897 (a9051907、`ci-cross: macos-runtime`) の成果物で、`check-cross-artifacts.py macos --runtime` が
  `cirka`・`achc` (arm64・x86_64、arm64 は署名あり) と 4 つのランタイムのアーカイブを通す。Mac (arm64) で、その成果物と
  `scripts/mac-run-tests.sh` (8d9a8366) で 59 のプログラム × release・debug のランタイム = 118 実行、118 通過・0 失敗・0 飛ばし (79 秒)。
  実行 51782370151 (8d9a8366、lint・misc) 成功。独立レビュー: 阻むもの・大はなし。小 (スライスが自分の文を持つことも確かめる) と細
  (fat の項の長さがファイルを超えるときの切り詰め、fat64・thin の試験) は BUG-0204 に回した。feat/phase2bc に統合した (fe2475f5)。
