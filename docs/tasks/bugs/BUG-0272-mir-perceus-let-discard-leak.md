# BUG-0272: `cirka-mir` の Perceus が `let _` の所有の結果を解放しない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0316 (セルフホストの Perceus の判定役 `perceus_cases_agree_with_the_rust_mir_tools`)
- 関連: FEAT-0316, BUG-0271

## 現象

手で書いた MIR の `let _ = call f()` で、`f` が所有のオブジェクト (`ptr`) を返すと、`cirka-mir` の Perceus (`insert_rc`) はその結果を
`drop` しない。`Instr::Let { var: None }` は何も定義しないので、生存解析にも `drop` の挿入にも現れない。検証器 (`verify.rs`) もこれを誤りにしない。
`cirka-mir interp --perceus` はリークを報告する。

## 再現手順

```sh
cirka-mir interp --perceus selfhost/tests/inputs/perceus/discard.mir   # 1 objects leaked
```

## 期待される動作

所有の結果を捨てる `let _` の後で、その結果を `drop` する (セルフホストの Perceus は新しい名前 `_<k>` を付けて直後に `drop` する。17-selfhost.md §6)。
または、検証器が所有の結果を捨てる `let _` を誤りにする。

## 原因

`perceus.rs` の `insert_fn` が、命令の定義 (`Instr::defs`) だけを見て、使われない結果を `drop` するため。

## 修正

- [x] 回帰テストを追加
- [x] 修正

## メモ

Stage 0 のフロントエンドは `ptr` の結果を `let _` で捨てないので、手で書いた MIR とセルフホストの出力でだけ起きる。
判定役は、この入力 (`discard.mir`) の Rust の側のリークの検査を外している (`RUST_PERCEUS_LEAKS`)。直したら外す。

- 修正 (fix/bug-0271 のブランチ):
  - Perceus: `insert_rc` の最初に `name_discarded` が、所有の結果を捨てる `let _` に新しい変数 `discard%k` を付ける。後は使われない定義として、`insert_fn` が直後に `drop` する。数えない結果 (スカラー、借用の `proj` / `array_get`、引数のない構築子の `alloc`・文字列定数・`global`) は名前を付けない。手で RC を書いた関数は変えない。
  - 検証器: `let _` の結果が所有の `ptr` (呼び出し・`apply`・`extern`・`alloc` (引数のない構築子は除く)・`force`・`mkclosure`・`mkthunk`・`drop_reuse`・借用でないプリミティブ) なら、``"`let _` discards an owned result, which is never dropped (missing drop / leak)"`` を出す。
- Stage 0 の出力: `lower.rs` が `let _` を作るのは void の `extern` の呼び出しだけで、`cirkalang-lower` は Core を作る (MIR を作らない)。`uniq.rs`・`bounds.rs`・`reuse.rs` が足す命令はどれも変数を持つ。手書きの MIR (`tests/`・`bench/`・各クレートのテスト) の `let _` の結果は、整数か void だけだった。なので新しい規則で CI の既存のテストは落ちない見込み。CI で確かめる。
- テスト: `crates/cirka-mir/src/tests.rs` の `perceus_drops_the_owned_result_of_let_discard` (上の再現の入力に Perceus をかけると検証を通り、インタプリタでリーク 0)、`let_discard_of_an_owned_result_is_a_leak` (`drop` のない手書きを拒む。整数・静的オブジェクト・借用の結果は通す)、`tests/mir/fail/let_discard_owned.mir`。
- 判定役の `RUST_PERCEUS_LEAKS` から `discard.mir` を外すのは、セルフホストの系列 (feat/p3a-perceus を含む) を `feat/phase3` に合わせるときに行う。
- 設計: `docs/design/06-ir.md` §2.3 に規則を書いた。owned の結果をすべての経路で 1 回消費するという既存の規則の抜けを埋めるもので、ADR は足さない。
- CI: Phase 3 の候補 4 の全体の実行 (run 51865181920、2026-12-26) で、`mir-fail` 14 件 (この修正の 2 件を含む)・`cirka-mir` の単体試験を含む全体が通った。
