# BUG-0336: 表のセルの中の縦線が、GitHub で表の列を切る

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0342 の ADR-413 の行 (`docs/design/00-overview.md`) を読んだとき (2026-12-29、main 614995b4)
- 関連: FEAT-0342, FEAT-0308

## 現象

GitHub の Markdown (GFM) の表は、インラインのコードの中でも、`\` で逃がしていない縦線でセルを分ける。見出しの行よりセルが多い行は、はみ出したセルが捨てられ、文が途中で切れて表示される。

git 管理下の Markdown で、見出しよりセルが多い行は次のとおり (main 614995b4。ADR-413 の行は FEAT-0342 で直した):

- `docs/design/00-overview.md`: 266, 278, 380, 382, 408〜411, 455 (ADR の表)
- `docs/design/10-testing.md`: 69 (`flags=` の行)
- `docs/design/12-cirkalang.md`: 422
- `docs/design/19-dense-simd.md`: 342, 344, 345 (誤差の式の絶対値)
- `docs/design/cirkalang/spec-v0.0.1.md`: 31, 32, 126 (演算子の文字の集まり)
- `docs/guide/README.md`: 77 (利用者向けの案内)

見出しよりセルが少ない行 (`00-overview.md` の 239〜245 など) は、空のセルが補われるだけで文は欠けない。

## 再現手順

GitHub で `docs/guide/README.md` を開き、77 行目の表の行が途中で切れていることを見る。手元では、表の各行を `\` の付かない縦線で分けて、見出しの行とセルの数を比べる。

## 期待される動作

表のどの行も、見出しの行よりセルが多くない (内容の縦線は `\|` と書く)。

## 原因

表の中の絶対値・正規表現・論理和などの縦線を逃がしていない。`tests/workspace.rs` の `doc_links_resolve` はリンクとコードの柵を確かめるが、表の列の数は見ない。

## 修正

- [x] 回帰テストを追加 (`tests/workspace.rs`: 見出しよりセルが多い表の行で落ちる。わざと壊した行で落ちることを試験の中で確かめる)
- [x] 修正 (上の行の縦線を `\|` にし、表示が変わらないことを確かめる)

## メモ

- 2026-12-29: 回帰テストは `tests/workspace.rs` の `doc_table_rows_fit_their_headers` (読み取りは `tests/markdown.rs` の `tables`)。見出しよりセルが多い 18 行 (上の一覧) を直した: 内容の縦線は `\|` にし、ADR-300〜303 は余ったセル (5 つ目の ` CirkaLang`。見出しは 4 列なので GitHub では元から表示されていなかった。判断の文に `cirka-sh`・`cirka-calc` とあり、失う情報はない) を取り除いた。親が `ci-shards: lint,misc` で確かめる。
