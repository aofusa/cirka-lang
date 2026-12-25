# BUG-0172: Apple の clang で musttail の末尾呼び出しが失敗する

- 状態: done
- 重大度: major
- 発見箇所: Mac での CirkaLang の実行テスト `v002/vec`
- 関連: FEAT-0053, ADR-274

## 現象

Apple clang 17 が `fatal error: error in backend: failed to perform tail call elimination on a call site marked musttail` で止まる。
`overriding the module target triple with arm64-apple-macosx15.0.0 [-Woverride-module]` の警告も出る。

## 原因

Apple の clang は -O1 から hot/cold の分割を既定で行う (上流は行わない)。`musttail call tailcc` で終わるブロックを、結果を
ポインタで返す C の `void` の `.cold.` 関数へ出すので、呼び出しの後が `ret` でなくなる。`-Xclang -fno-split-cold-code` で直る
(`-mllvm -hot-cold-split=false` は効かない)。上流の clang はこの選択肢を受け付けない。

## 修正

- [x] 回帰テストを追加 (`native::tests::apple_clang_is_known_by_its_version`・`clang_target_arguments`・`apple_clang_is_asked_once`)
- [x] 修正: macOS のターゲットで C コンパイラが Apple の clang なら選択肢を足す。モジュールのトリプルと `--target` を
  `arm64-apple-macosx11.0.0` などにそろえた (展開先 macOS 11.0)。
