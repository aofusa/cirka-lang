# BUG-0338: 最後のフレームを PNG に書くと、1920×1440 の絵で Mac のスタックがあふれる (`Vulkan.Image.png` がバイトごとに再帰する)

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0343 (U6c の Mac の確認、`platformer_sdl`、2026-12-29、a42 = 実行 52521592183 の `cross-macos`)
- 関連: FEAT-0343, FEAT-0342

## 現象

U6c の Mac の確認 (`scripts/mac-gui-smoke.sh … platformer_sdl platformer_replay`) で、横スクロールの窓のアプリ `platformer_sdl` が、`CIRKA_GAME_FRAMES=120` と `CIRKA_GAME_PNG` を付けた実行の終わりに `stack overflow` (終了コード 2) で止まった。終わりの行 `platformer-sdl: level N, steps K, score C` も PNG も出ない。窓は 960×720 で、Mac の倍率 2.0 のためスワップチェーンは 1920×1440 になる。

同じバイナリを同じ環境で動かした結果:

| 実行 | `CIRKA_GAME_PNG` | `CIRKA_STACK_SIZE` | 終了コード | 結果 |
|---|---|---|---|---|
| 確認 (smoke) | あり | 既定 (512M) | 2 | `stack overflow` |
| d1 | なし | 既定 | 0 | `platformer-sdl: level 1, steps 119, score 0`。`allocs=2853742`、`max_live=420544` |
| d2 | あり | 2G | 0 | `steps 130`。PNG は 11061548 バイト。`allocs=83045336`、`max_live=33339305` |

d2 の PNG の大きさは、格納だけの deflate の形から計算した値と一致する (生のバイト 1440 × (1 + 4 × 1920) = 11060640、ブロック 169)。これまでの Mac の窓の絵で一番大きいのは 1920×1080 (ダンジョン、U4c) で、既定のスタックで書けていた。

## 再現手順

Mac で、`cross-macos` の `cirka` で作った `platformer_sdl` を、`CIRKA_GAME_FRAMES=120` と `CIRKA_GAME_PNG=<ファイル>` を付けて動かす (`scripts/mac-gui-smoke.sh` の `platformer_sdl`)。`CIRKA_STACK_SIZE=2G` を付けると通る。

## 期待される動作

PNG の書き出し (読み戻し・符号化・ファイルへの書き込み) が、絵の大きさによらない一定のスタックで終わる。4K (3840×2160) の絵でも既定のスタックであふれない。

## 原因

`Game.Run` の `readBack` は、`Vulkan.Image.png` で絵をバイトの `List Int` にし、`Vulkan.Image.writeBytes` で書く。

- `png` は、ファイルの長さのリストに Prelude の `append` を何度もかける (`chunk` の `append body …`、`zlib` の `append (storedBlocks …) …`、外側の `append`)。`append` は `x :: append xs ys` で、末尾呼び出しではない。
- `writeBytes` は `pokeArray p (map MkCUChar bytes)` で、`map` も末尾呼び出しではない。

どれも再帰の深さがファイルのバイト数になる。1920×1440 の RGBA は 11060640 バイトで、既定のスタック 512 MiB は 1 段 48.5 バイトで尽きる。1920×1080 (8295480 バイト) は 1 段 64.7 バイトまで入る。1 段が 48.5〜64.7 バイトなら、両方の結果に合う (推測。aarch64 での 1 段の大きさは測っていない)。

同じ形の再帰は、取り込みの道のほかの所にもある: `picture` の `A.fromList (map …)` (絵の語の数)、`readBytes` の `map unbyte` (ファイルのバイト数)。CirkaLang のリストの関数には、末尾呼び出しに直す最適化 (コンス剰余の末尾再帰) が無い。

## 修正

- [ ] 回帰テスト: スタックを小さくした実行テスト (`-- runtime-env: CIRKA_STACK_SIZE=…`) で、修正前のコードならあふれる大きさの絵を PNG にして書き、長さと CRC-32 を、Python の独立した模型で計算した値と比べる
- [ ] `png`・`writeBytes`・`readBytes`・`picture` を、長さに比例する深さの再帰なしにする (公開の型と、`png` の出力のバイトは変えない)
- [ ] Mac で `platformer_sdl` を既定のスタックで動かし、絵が書けることを確かめる

## メモ

- U6c の Mac の確認 (22-games-2d.md §10) は、この票が直るまで `CIRKA_STACK_SIZE=2G` で行った。
- d2 の `max_live` (3334 万) は d1 (42 万) の約 80 倍で、PNG の道はメモリも多く使う。
