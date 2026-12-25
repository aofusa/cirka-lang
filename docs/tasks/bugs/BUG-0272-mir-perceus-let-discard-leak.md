# BUG-0272: `cirka-mir` の Perceus が `let _` の所有の結果を解放しない

- 状態: todo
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

- [ ] 回帰テストを追加
- [ ] 修正

## メモ

Stage 0 のフロントエンドは `ptr` の結果を `let _` で捨てないので、手で書いた MIR とセルフホストの出力でだけ起きる。
判定役は、この入力 (`discard.mir`) の Rust の側のリークの検査を外している (`RUST_PERCEUS_LEAKS`)。直したら外す。
