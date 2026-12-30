# FEAT-1056: 結合解析の規則 R1〜R4 を、worker/wrapper・投機・CPR の評価済みの事実にも足す

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: BUG-0344, FEAT-1055
- 関連: BUG-0113
- 設計: [06-ir.md](../../design/06-ir.md) §1.9、ADR-421

## 概要

BUG-0344 の修正 (ADR-421) は、規則 R1 (積の結合)・R2 (case の対象の変数)・R3 (`let!` で強制した変数)・R4 (再帰でない λ) を、結合解析 (`ww::whnf_params_and_results_counted`) だけに足した。`params_at_calls` と `results_from` の `joint` の旗が true のときだけ効く。

worker/wrapper の `evaluated_params`、投機・CPR の `whnf_params`、`whnf_results[_with|_counted]` は、旗を false で呼ぶので今までと同じである。これらにも規則を足すと、引数の unboxing (遅延の位置での組み立て直し)・投機・CPR の判断が変わる。評価済みでない欄を評価済みと見なすと健全でなくなるため (BUG-0340)、別の変更として敵対的な査読を経て入れる。

## 作業内容

- [ ] 各消費者 (`evaluated_params`・`whnf_params`・`whnf_results` と、その呼び出し元の worker/wrapper・`strict.rs` の投機・`cpr.rs`) に R1〜R4 を足したときの判断の変化を調べる
- [ ] MIR の判断より強くならないこと (env ⊆ MIR の `Val{whnf:true}`) を、消費者ごとに確かめる
- [ ] 設計を書き、独立した査読を受ける
- [ ] 実装し、IR の門 (`IRHASH`・`IRTHUNKS`・`IRTHUNKFN`・`IRFLOATIN`・`IRSEEDLOST`) で基準と比べる

## 受け入れ条件

- [ ] 消費者ごとの健全性の議論が設計にあり、査読を通っている
- [ ] BUG-0340 の試験 (評価済みと示せない値を強制する形) が通り続ける
- [ ] IR の門で、サンクとコードの大きさが増えるプログラムがない
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-30 BUG-0344 の設計 (docs/artifacts/b344/design-v5.md §3.1・§9.1) で、範囲を限って分けた後続の票。
