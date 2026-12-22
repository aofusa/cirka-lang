# BUG-0126: 基の型だけを取るメタ変数の印付けが値を何度も複写し、Vulkan のゲートで推敲が 1.6 倍遅い

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0307 の Phase 1-4 のゲート (項目 5、Vulkan の `cirka check`)、7e20677
- 関連: BUG-0081, FEAT-0307, FEAT-0306, FEAT-0255

## 現象

FEAT-0307 の項目 5 のゲートは、Vulkan.Sys (宣言 4,471 個、`vulkan_core.h` 全体) を取り込むプログラムの
`cirka check` の時間を main と比べる。7e20677 (feat/cl-v010-syntax のコードの先頭) で:

- `use` (Vulkan を呼ぶプログラム、`tests/bindgen.rs` の `VULKAN_MAIN`): v2/main = 1.177。上限 1.10 を超えて失敗。
- `none` (取り込むだけ): 1.000。
- 推敲 (elaborate) の段が、どの組 (v2、legacy、ライブラリが v2) でも 3.40-3.58 秒。main と FEAT-0255 の基点では
  2.14-2.22 秒。構文解析と下ろす段は同じ。
- Phase 1-4 の始まり (24ce7d2) では main と同じなので、原因は Phase 1-4 にある。

callgrind (決定的) で `use` の検査を数えると、main 10,394,317,788 Ir、HEAD 12,367,353,292 (legacy の
プログラム) と 12,371,550,981 (v2)、つまり 1.190 倍。自身のコストの main → HEAD:

| 関数 | main | HEAD |
|------|------|------|
| `<tt::Val as Clone>::clone` | 355 M | 882 M |
| `drop_glue::<tt::Val>` | 349 M | 830 M |
| `<tt::Elim as ConvertVec>::to_vec` | 371 M | 702 M |
| `Ev::mark_base_only` | 0 | 142 M |
| `Ev::eval` | 92 M | 187 M |
| malloc / free / memcpy | | +268 M |

小さな新しいもの: `Cxt::clone` 39 M、`Ev::unalias` 15 M、`Ev::refinement` 13 M、`Elab::iterate_variances` 12 M、
`Ev::refinements` 10 M。

含めたコストでは、`Ev::propagate_base_only` (11,512 回) → `mark_base_only` (3,811 回 + 再帰 3,406 回) が、
増えた 1.97 G Ir のうち約 1.69 G Ir を占める。

## 再現手順

```sh
# FEAT-0307 の項目 5 の Vulkan のゲート (Docker 内)。callgrind:
valgrind --tool=callgrind cirka check main.cl   # Bindings = Vulkan.Sys、main.cl = VULKAN_MAIN
```

## 期待される動作

推敲の時間が main と同じ程度 (callgrind で HEAD/main が 1.05 以下、ゲートの時間の上限は 1.10)。
印を付けるメタ変数の集合は変えない。

## 原因

BUG-0081 (87f9888) の基の型だけを取るメタ変数 (base-only) の印付け `Ev::mark_base_only`
(`crates/cirkalang-elab/src/eval.rs`) が、値を何度も複写していた。

- 各段で `self.force(v.clone())` をする。値の複写は深い (引数、スパイン、閉包の環境) ので、木を一度たどるのに
  段の数だけ部分木を複写する。
- 関数型とラムダでは、閉包の本体を `self.inst(&c, Val::var(lvl))` で評価する。`inst` は環境を複写し、評価した
  本体の中の `Term::Lam` はまた環境を複写して閉包を作る。メタ変数の解は文脈の変数の上のラムダの列
  `\x0 .. xk. t` (`Ev::solve`) なので、解を一度たどるのに k² 個の値を複写する。構造体の `peek` や `==` の
  ような、フィールドの多い (`VkPhysicalDeviceLimits` は 106 個) インスタンスの本体では k が大きい。
- `match` では項を複写する (`Term::Case(c.clone())`)。
- `propagate_base_only` は base-only のメタ変数が解かれるたびに解の全体をたどり (`solve` など 3 か所)、
  `elab.rs` はトレイトの目標と定義域をたどる。同じ大きな解を何度もたどる。

## 修正

- [x] 回帰テストを追加
- [x] 修正
- [ ] callgrind で HEAD/main が 1.05 以下 (Vulkan の `use` の検査、親が測る)
- [ ] FEAT-0307 項目 5 の Vulkan のゲートが通る (親が測る)

## メモ
