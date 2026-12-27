# FEAT-0330: 密数値配列とカーネルの性能の計測 (Rust・C の -O3 との比較) (Phase 4 P4-1c)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0329, FEAT-1046
- 設計: [19-dense-simd.md](../../design/19-dense-simd.md)・[16-performance.md](../../design/16-performance.md)

## 概要

P4-1 のカーネルを使う CirkaLang のプログラムが、同じ算法を Rust (`-C opt-level=3`) と C (`-O3`) で素直に書いたものと同等以上に速いことを、`bench/` のマイクロベンチで確かめる。GFLOP/s と比を記録する。

## 作業内容

- [ ] `bench/dense/`: `sgemm` (256・512・1024 の正方など)・`Q4_0` の行列とベクトルの積 (4096×4096 など)・`dot`・`axpy`・`softmax`・`rmsnorm` の、CirkaLang・Rust・C の版
- [ ] CI での計測の方法 (`ci-bench` を広げるか、別の制御行にするか) と、結果の表の形。Rust・C も同じ CPU の機能 (x86-64-v3) を使ってよい
- [ ] 結果を 16-performance.md と 19-dense-simd.md に書く

## 受け入れ条件

- [ ] `sgemm` と `Q4_0` の積で、CirkaLang の版の速さが Rust・C の `-O3` の版の 0.9 倍以上 (同じ CI の走者で計測)
- [ ] 既存のプログラムの IR と `ci-bench` が回帰しない
- [ ] テストを追加し `scripts/ci.sh` が通る (GitHub CI)

## メモ
