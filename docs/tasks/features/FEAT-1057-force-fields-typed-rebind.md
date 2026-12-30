# FEAT-1057: `force_fields` が開いた遅延の構築子を、型付きの値として束縛し直す

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: BUG-0344
- 関連: BUG-0340, BUG-0112
- 設計: [06-ir.md](../../design/06-ir.md) §1.9、ADR-421

## 概要

簡約器の `force_fields` は、遅延に束縛した構築子 `w = K ȳ` を開くとき、`w` を作り直さずに残す。そのため、`w` の計算するフィールドが `let!` で強制されたあとも、`w` は (I.b) の全域のサンクのまま残り、aCHC の一部の形ではシードが失われる (`IRSEEDLOST`、BUG-0344)。

`w` を値 `w'` に束縛し直せば、このシードの喪失はなくなる。BUG-0344 の設計の v4 は部分 E としてこれを入れようとし、査読のたびに穴が見つかったので、この票に分けた。

## 作業内容

- [ ] 型付きの再束縛: `typeof(w)` が `K` の型でないとき (`w : Any`。`lint.rs`・`ty.rs`) は `w' : typeof(w) = cast (K ts ū) typeof(w)` とする。`Cast` は値として見通され (`value.rs`)、`remember` の `Cast` から `Any` への枝が既知として記録する
- [ ] 3 つの呼び出し元をすべて直す: `let_strict` の `Var`、`let_strict` の `cast`、`case` から `open_unevaluated`
- [ ] 範囲を持つ `rebound: w ↦ w'` の写像を、出力のすべての原子の読み (`sub` からの原子・`force_fields` と `known_scrut` の表の原子・`K::Fields` の項目) に適用する。範囲を出るときは、外側の項目に戻す (消さない)。入れ子の再度の展開 (余分な `let! u3 = y` と 2 つ目の `K`) もなくなる
- [ ] `known[w]` を作らない (5e1f5fb2 の不変条件に戻す)

## 受け入れ条件

- [ ] `tests.rs` の `case_of_a_lazy_constructor_packed_into_any_keeps_the_force_of_its_strict_fields` (cast の経路) が通る
- [ ] BUG-0344 の試験 16 の 4 つの形で、失われたシードが 0 になる
- [ ] BUG-0340 の試験が通る
- [ ] IR の門で `IRSEEDLOST` の行が増えない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-30 BUG-0344 の設計 (docs/artifacts/b344/design-v5.md §9.1) の査読の指摘から起こした。
