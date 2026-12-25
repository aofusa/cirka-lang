# BUG-0220: `show` と `print` の `Float` は、位取りの形が 64 バイトを越えると黙って切れる

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0320 (電卓 `cirka-calc`) のレビュー
- 関連: FEAT-0320

## 現象

`Float` の `show` (`showFloat`) と `print`・`printFloat` は、最短の往復できる表記を **位取りの形** (指数を使わない形) で書き、その長さが 64 バイトを越えると、先頭の 64 バイトだけを黙って返す。誤りも警告も出ない。

- 大きな値: `1.0e87` の位取りの形は 88 バイトなので、先頭の 64 桁になり、値が約 10^23 分の 1 に見える。
- 小さな値: `1.0e-87` は `0.000…` と 0 が並ぶ 64 バイトで切れ、`0.000…0` (値が 0 に見える)。

## 再現手順

```cirka
module Main;

import Std.Math as M;

fn main() -> IO () do {
  putStrLn (showFloat (M.exp 200.0));
  putStrLn (showFloat (M.exp (negateF 200.0)));
  printFloat (M.exp 200.0)
}
```

`exp 200` の位取りの形は 87 桁で、出力は 64 桁で終わる。`exp (-200)` は `0.` に 0 が並ぶだけになる。

## 期待される動作

値が正しく読める文字列を返す (長い位取りの形をそのまま返すか、指数の形に切り替える)。MIR インタプリタの書式と同じ形にする。

## 原因

`crates/cirka-runtime/src/io.rs` の `cirka_write_f64` と `cirka_f64_to_bytes` は、`[0u8; 64]` の固定の配列に `Fmt` (`core::fmt::Write`) で書く。`Fmt::write_str` は残りの長さで切って `Ok(())` を返すので、64 バイトを越える分が捨てられる。`f64` の `{}` は指数を使わず、最大で 1.8e308 なら 309 桁、5e-324 なら 330 バイトほどになる。

## 修正

- [x] 回帰テストを追加 (`tests/cirkalang/run/` に `exp 200`・`exp (-200)`・`1.0e308`・`5.0e-324` の `show`)
- [x] 修正 (バッファを 400 バイトにする、または `Fmt` が溢れたら誤りにする。インタプリタの書式と一致させる)

## メモ

- 電卓は、値が 1e-10 以上 1e21 未満 (と 0) のときだけ `showFloat` を使い、それ以外は自前の指数の形 (有効数字 15 桁) で書いて、この不具合を避ける (18-apps.md §3.3)。

## 作業メモ

- `crates/cirka-runtime/src/io.rs`: `cirka_write_f64` と `cirka_f64_to_bytes` のバッファを `F64_FMT_BYTES` (400 バイト) にした。最長は `-1.7976931348623157e308` の 310 バイトと `-5e-324` の 327 バイト。
- `Fmt` は溢れたら `Err` を返し `overflow` を立てる (黙って切らない)。`format_f64_into` はデバッグビルドで `debug_assert!` する。
- `show_hs` の `{:e}` と指数部は短いので、64 バイトと 12 バイトのまま。`cirka_f64_show_hs` は指数の形に切り替わるので、この不具合の対象外。
- 書式は MIR インタプリタの `format!("{x}")` と同じ。ランタイムの単体テスト `f64_format_matches_display_at_the_extremes` が `format!` と比べる。
- 実行テスト `tests/cirkalang/run/v010/show_float_long.cirka` (期待出力は桁数と 0 の並びだけなので手で書いた)。
