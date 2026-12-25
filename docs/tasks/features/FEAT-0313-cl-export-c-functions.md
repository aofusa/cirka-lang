# FEAT-0313: CirkaLang の `export "C" fn` (C から呼べる関数)・C の ABI の検査・C ヘッダの生成

- 状態: in-progress
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-1040, FEAT-0307
- 設計: [08-ffi.md](../../design/08-ffi.md)・[spec-v0.1.0.md](../../design/cirkalang/spec-v0.1.0.md)

## 概要

CirkaLang の関数を、C の名前と ABI で書き出す宣言 `export "C" fn name(x : A) -> R { … }` を足す。
渡せる型は C の ABI に合うもの (C のスカラー・`Ptr`・`extern` の構造体・関数ポインタ) に限り、それを検査する。`--emit-header` で C ヘッダを出力する。
C から呼ばれたときにランタイムが初期化されていない場合と、例外や panic が C へ抜ける場合を、未定義の動作なしに扱う。
Phase 2B の 2 番目の単位 (P2B-2) である。

## 作業内容

- [ ] 構文 (v2) `export "C" fn`。spec-v0.1.0.md §5.5 と 08-ffi.md を更新し、ADR を書く。版を `v0.1.1-dev` にするかどうかも ADR に記録する
- [ ] C の ABI の適合性の検査: C に合わない型・型引数・可変長引数・C の名前の衝突を、診断の誤りにする
- [ ] `--emit-header <path.h>`: `extern "C"` の囲みと構造体の定義を持つ C ヘッダ
- [ ] ランタイムが初期化されていないときの呼び出しと、C へ抜ける例外・panic の扱い (未定義の動作なし)

## 受け入れ条件

- [ ] 正常系と異常系 (C に合わない型の拒否・名前の衝突・panic の境界) のテストが CI で通る
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-24 に Phase 2B の指示 (P2B-2) で起票した。
- 2026-12-25 (P2B-2): 構文・検査・診断 (E1274〜E1276、ADR-247〜ADR-251、spec-v0.1.1.md) と、スカラー・`Ptr`・`FunPtr`・包むデータ型の C の入口・
  ランタイムの補助 (`cirka_export_enter`・`cirka_export_leave`・`cirka_export_uncaught`)・`cdylib` の版のスクリプトを実装した。
  アンワインドしない様式には「例外の欄」がないので、致命的な経路が TLS の `export` を見て同じ文言で中止する (ADR-248)。
  残り: 構造体と共用体の値渡しの C のホストのテスト、`--emit-header`、ランタイムのスレッドからのコールバックのテスト、
  `cirka_lib.h` の -2 の注記、版の表示 `v0.1.1-dev`、08-ffi §10・05 §7.1 の更新。
