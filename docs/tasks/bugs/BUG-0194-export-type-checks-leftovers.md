# BUG-0194: 書き出す関数の型の検査とヘッダの、細かい残り (深さの数え方・型引数のある自己参照・名前)

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0313 の 6 回目の独立レビュー (2026-12-25、5bfaba7f)
- 関連: FEAT-0313

## 現象

1. **深さの数え方 (minor):** E1277 の検査 (`cirkalang-elab` の `export_bad_fun_ptr`) は、`CInt` のような包みの型 (`Int` を包む)
   で 1 段多く数えるが、ヘッダの `spell` はその場で `int` を返す。葉が `CInt` の `FunPtr` を 16 段入れ子にすると、`spell` は書けるのに
   E1277 (「16 段より深い」) になる。実際の上限は 15 段で、診断の文と設計書の「16 段」と合わない。安全側の誤り。
2. **型引数のある自己参照 (minor):** 循環を飛ばす条件が型引数のない包みだけなので、`data Node a { MkNode (Ptr (Node a)) }` を
   `export "C" fn f(p : Ptr (Node CInt)) -> CInt` で渡すと、以前は通ったのに「16 段より深い」の E1277 になる。ヘッダは書ける。
3. **自己参照の包みの綴り (nit):** 関数の型の中の自己参照の包みが、`spell` が深さ 17 まで進んでから `void` に落ちるので、
   `void ********` のような長い綴りになる (正しい C で ABI も同じ)。`spell` が `None` を返した所で `void *` にするとよい。
4. **共用体の欄の名前 (nit):** 欄の名前を `c_record_fields` の結果と zip している。共用体では `c_record_fields` が `filter_map` で
   型を評価できない欄を落とすので、名前と位置がずれうる。ずれるのはラベルの欄と「reached through」の注だけ。
5. **予約する名前 (nit):** `RESERVED_NAMES` に `unreachable` (C23 の `<stddef.h>` のマクロ) と `nullptr_t` がない。

## 再現手順

上の各項の入力を `cirka build --emit=staticlib --emit-header api.h` に与える。

## 期待される動作

1 は、数え方を `spell` に合わせる (`foreign_c_name` が知っている包みの段を数えない) か、文を「およそ 16 段」に直す。
2 は、型引数のある包みの循環も、ポインタを通るなら飛ばす。3〜5 は上のとおり。

## 原因

6 回目の修正 (e1b3e296・ee4cfddd) の細部。

## 修正

- [x] 回帰テストを追加 (1・2 の入力が通ること、3 の綴り、5 の名前)
  - `cirkalang-lower` の単体テスト: 16 段の `FunPtr` (葉は `CInt`) が通りヘッダが書け、17 段が E1277 (`export_depth_limit_counts_c_types_as_leaves`)。
    `Node CInt` の自己参照が通り、仮引数・欄・関数の型の中で `void *` と綴る (`header_spells_self_pointing_wrappers`)。
    引数が変わりつづける型は E1277 (`export_polymorphic_recursion_fails_closed`)。
  - `cirkalang-elab` の `pair_named` の単体テスト (前の欄が落ちても名前がずれない)、`header.rs` の予約名のテストに 2 つの名前。
- [x] 修正
  1. `foreign_c_name` の表を `cirkalang-elab` の `tt.rs` に移し、E1277 の検査はその型を葉として段を数えない。ヘッダは同じ表を使う。
  2. 循環は、ポインタを通って同じデータ型に同じ引数 (評価したあとの正規形、`Ev::data_key`) で戻ったときに飛ばす。
  3. `spell` は同じ循環の最初の繰り返しで `None` を返し、`pointee` がそこを `void` にする (`void *`)。
  4. 欄の名前と型を一緒に持ち運ぶ (`pair_named`・`c_record_named_fields`・`c_record_named_field_tys`)。
  5. `RESERVED_NAMES` に `unreachable` と `nullptr_t` を足した。

- [x] 6. (2 回目のレビュー、major) E1277 の検査は構造体・共用体の欄へ入るときに外の深さと循環の枠を持ち込んでいたので、
  外の枠で飛ばした循環をヘッダが欄の中でもう一度深く綴り、「no C type for the field `R.f`」の内部エラーになった。
  欄は、ヘッダと同じく深さ 0・空の枠で確かめ、各構造体・共用体は 1 回だけ確かめる (`walk.records`)。回帰テストは
  `export_record_fields_start_again_at_level_zero`・`export_self_pointing_struct_is_accepted`・`export_deep_record_with_shallow_fields_is_accepted`。

## メモ

- 1 と 2 の規則を 08-ffi.md §10.2 と spec-v0.1.1.md §1 に書いた (ADR は変えない)。E1277 の深さの注に「`Foreign` の C の型は数えない」を足した。
- 6 の後、`header_deep_chain.cirka` は 16 段の打ち切りではなく `S17.cb` の関数の型で E1277 になる (tests/driver.rs を直した)。検査と綴りの指数時間は BUG-0199 に分けた。
- 6 の追いのレビュー (2026-12-25): 6 の修正は確かめられた (検査と綴りが同じ深さと循環で欄を数え、各構造体の判定は会った場所によらない)。
  小 1: 配列の欄の次元を、検査 (と 08-ffi.md・spec-v0.1.1.md) は 1 段と数え、ヘッダの `record_fields` は数えていなかった (検査が 1 段厳しく、
  安全側)。ヘッダも次元ごとに 1 段を使うようにして、検査・文書と同じ数え方にした (受け入れる型は変わらない)。小 2 と細は BUG-0199 に書いた。
