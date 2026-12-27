# BUG-0328: `Std.Dense` の `rmsnorm` が短い長さで Rust・C より遅い (256 で約 0.27 倍)

- 状態: todo
- 重大度: minor
- 発見箇所: FEAT-0330 U7 (CI の実行 52144046127)
- 関連: FEAT-0330, FEAT-0329, [19-dense-simd.md](../../design/19-dense-simd.md) §10

## 現象

`bench/dense/rmsnorm` の計測 (AMD EPYC 7763、スレッド 1 つ、`kernelPath` は `avx2`、1 回あたりの ns の中央値) で、短い長さの CirkaLang が Rust・C より遅い。

| 長さ | CirkaLang | Rust | C | 対 Rust | 対 C |
|---:|---:|---:|---:|---:|---:|
| 256 | 188.4 | 51.8 | 51.2 | 0.275 | 0.272 |
| 4096 | 867.6 | 803.6 | 711.1 | 0.926 | 0.820 |
| 32000 | 6533.2 | 6555.0 | 6290.0 | 1.003 | 0.963 |

比較のため、同じ長さの `dot` と `axpy` (CirkaLang が Rust より遅い分): `dot` は 16・64・256 で 6.3・9.1・6.9 ns、`axpy` は 16.6・17.7・16.4 ns。この差は長さによらずほぼ一定で、呼び出しの固定の費用と見られる (内訳は計っていない)。`rmsnorm` の 256 の差は約 137 ns で、これらより大きく、固定の費用では説明できない。

## 再現手順

```sh
bench/dense/run.sh   # Docker のイメージの中。CI は制御行 ci-dense-bench: 1
```

報告 (`report.md`) の `rmsnorm` の表を見る。

## 期待される動作

`dot`・`axpy` のように、差が呼び出しの固定の費用の範囲に収まる。または、収まらない理由が分かって文書に書かれている。

## 原因

未調査 (約 137 ns の原因は分かっていない)。最初に見る所 (どれが原因とも言えない):

- 短い配列でのカーネルの経路: `crates/cirka-kernels/src/kernels.rs` の `rmsnorm`、ランタイムの `crates/cirka-runtime/src/dense/` (`mod.rs`・`x86.rs`・`abi.rs` の `rmsnorm`) の振り分けと、短い長さの端数の処理。
- 二乗和の総和と、逆数の平方根 (`rsqrt` の近似か、`sqrt` と割り算か) の計算の形。
- 1 回ごとのランタイムの呼び出しと、`Std.Dense` のラッパーの層 (`rmsnorm` も出力の配列を 1 つ使い回すので、配列の確保は見る所に入れない)。
- `bench/dense/rmsnorm/main.cirka` の計り方が、`rmsnorm` だけ他と違う費用を含んでいないか。

## 修正

- [ ] 原因を見つける
- [ ] 修正する、または文書に書く (`dot`・`axpy` と同じく固定の費用に収める、収まらない理由を 19-dense-simd.md §10.4 に書く)
- [ ] 結果を示す計測の行か試験 (`bench/dense/rmsnorm` の 256・4096 の比)

## メモ

- 2026-12-27: Phase 4 の統合の条件にはしない (レビューの決定)。基準 (FEAT-0330 の受け入れ条件) は `sgemm` と `q4gemv` だけである。
