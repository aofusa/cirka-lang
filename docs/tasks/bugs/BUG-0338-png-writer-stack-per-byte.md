# BUG-0338: 最後のフレームを PNG に書くと、1920×1440 の絵で Mac のスタックがあふれる (`Vulkan.Image.png` がバイトごとに再帰する)

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0343 (U6c の Mac の確認、`platformer_sdl`、2026-12-29、a42 = 実行 52521592183 の `cross-macos`)
- 関連: FEAT-0343, FEAT-0342

## 現象

U6c の Mac の確認 (`scripts/mac-gui-smoke.sh … platformer_sdl platformer_replay`) で、横スクロールの窓のアプリ `platformer_sdl` が、`CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG` を付けた実行の終わりに `stack overflow` (終了コード 2) で止まった。終わりの行 `platformer-sdl: level N, steps K, score C` も PNG も出ない。窓は 960×720 で、Mac の倍率 2.0 のためスワップチェーンは 1920×1440 になる。

同じバイナリを同じ環境で動かした結果:

| 実行 | フレーム | `CIRKA_GAME_PNG` | `CIRKA_STACK_SIZE` | 終了コード | 結果 |
|---|---|---|---|---|---|
| 確認 (smoke) | 180 | あり | 既定 (512M) | 2 | `stack overflow` |
| d1 | 120 | なし | 既定 | 0 | `platformer-sdl: level 1, steps 119, score 0`。`allocs=2853742`、`max_live=420544` |
| d2 | 120 | あり | 2G | 0 | `steps 130`。PNG は 11061548 バイト。`allocs=83045336`、`max_live=33339305` |

d2 の PNG の大きさは、格納だけの deflate の形から計算した値と一致する (生のバイト 1440 × (1 + 4 × 1920) = 11060640、ブロック 169)。これまでの Mac の窓の絵で一番大きいのは 1920×1080 (ダンジョン、U4c) で、既定のスタックで書けていた。

## 再現手順

Mac で、`cross-macos` の `cirka` で作った `platformer_sdl` を、`CIRKA_GAME_FRAMES=180` と `CIRKA_GAME_PNG=<ファイル>` を付けて動かす (`scripts/mac-gui-smoke.sh` の `platformer_sdl`)。`CIRKA_STACK_SIZE=2G` を付けると通る。

## 期待される動作

PNG の書き出し (読み戻し・符号化・ファイルへの書き込み) が、絵の大きさによらない一定のスタックで終わる。4K (3840×2160) の絵でも既定のスタックであふれない。

## 原因

`Game.Run` の `readBack` は、`Vulkan.readPixels` で描画先を `Picture` にし、`Vulkan.Image.png` で絵をバイトの `List Int` にし、`Vulkan.Image.writeBytes` で書く。

- `png` は、ファイルの長さのリストに Prelude の `append` を何度もかける (`chunk` の `append body …`、`zlib` の `append (storedBlocks …) …`、外側の `append`)。`append` は `x :: append xs ys` で、末尾呼び出しではない。
- `writeBytes` は `pokeArray p (map MkCUChar bytes)` で、`map` も末尾呼び出しではない。

どれも再帰の深さがファイルのバイト数になる。1920×1440 の RGBA は 11060640 バイトで、既定のスタック 512 MiB は 1 段 48.5 バイトで尽きる。1920×1080 (8295480 バイト) は 1 段 64.7 バイトまで入る。1 段が 48.5〜64.7 バイトなら、両方の結果に合う (推測。aarch64 での 1 段の大きさは測っていない)。

同じ形の再帰は、取り込みの道のほかの所にもある: `pictureFrom` の `A.fromList (map …)` (絵の画素の数)、`readPixels` の `map count` (画素の数)、`readBytes` の `map unbyte` (ファイルのバイト数)、PPM の `concatMap rgbBytes (pictureWords pic)` (画素の数。`concatMap` は `concat (map f xs)`)。CirkaLang のリストの関数には、末尾呼び出しに直す最適化 (コンス剰余の末尾再帰) が無く、Prelude の `map`・`append`・`foldr`・`range`・`concat`・`concatMap` は要素ごとにスタックを 1 段使う。`foldl`・`length`・`reverse`・`Foreign.peekArray`・`Foreign.pokeArray`・`Data.Array.fromList`・`Data.Array.toList` は末尾呼び出しで進む。1920×1440 では画素ごとの再帰 (276 万段) はまだ入ったが、3840×2160 (829 万段) では入らない。

## 修正

- [x] 回帰テスト: スタックを小さくした実行テスト (`-- runtime-env: CIRKA_STACK_SIZE=…`) で、修正前のコードならあふれる大きさの絵を PNG にして書き、長さと CRC-32 を、Python の独立した模型で計算した値と比べる
- [ ] `png`・`writeBytes`・`readBytes`・`picture` を、長さに比例する深さの再帰なしにする (公開の型と、`png` の出力のバイトは変えない)。ソースは直した。BUG-0339 の後に試験で確かめる
- [ ] Mac で `platformer_sdl` を既定のスタックで動かし、絵が書けることを確かめる

回帰テスト (`tests/cirkalang/run/v010/`、どちらも `CIRKA_STACK_SIZE=4M` でネイティブだけ。インタプリタは `CIRKA_STACK_SIZE` によらず 1 GiB のスタックで動くのでスタックを試せず、4 回の実行は長すぎる):

- `vulkan_image_png_stack`: 512×512 の、どのバイトも変わる絵を `picture` で作り、`png` で 1049236 バイトにし、`writeBytes` で書いて `readBytes` で読み戻し、両方の長さと CRC-32 (`0773e5a8`) を印字する。期待値は Python (標準ライブラリだけ) の独立した模型で計算した: 同じ画素、各行にフィルタ 0、65535 バイトまでの格納ブロック、zlib の頭 `120 1`、ビッグエンディアンの Adler-32、`zlib.crc32` のチャンク。模型は `zlib.decompress` で確かめ、`vulkan_image_codecs` の値 (3×2 の PNG と 200×110 の長さと CRC-32) も出す。模型は `docs/artifacts/` に置き、git に入れない。
- `vulkan_readback_large` (`requires: vulkan`): 1024×1024 の描画先を 1 色で消して `readPixels` で読み戻し、画素の数 (1048576) と最初と最後の画素を印字する。

修正前のコードは、どちらもスタックがあふれる (1 段 16 バイトでも 100 万段で 16 MB)。

CI での試験の実行:

- a46 (実行 52542226687、試験だけの 631175cf): 新しい 2 つの試験だけが赤 (`cirkalang-run` は 238 が通り、2 が失敗)。どちらも、ネイティブの debug の実行が 1 行目を出す前に止まった (時間切れではない)。ハーネスが標準出力の差分で止まるので、理由はログに出ない。
- a49 (実行 52552716143、631175cf にハーネスの直し b14682bc を足した、main に入れない木): 理由は `stack overflow`。2 つの試験とも終了コード 2。ハーネスの直しは、標準出力が違うときに、終了コードと標準エラーの最後の 20 行も出す。
- a47 (実行 52542517792、修正の 6ec23649): `vulkan_readback_large` は通った。`vulkan_image_png_stack` は、まだ 1 行目を出す前に止まる (理由はログに出ない)。
- a50 (実行 52554034293、修正とハーネスの直しの b14682bc): `vulkan_image_png_stack` の理由は `stack overflow` (終了コード 2)。原因は、IR から BUG-0339 と見ている (BUG-0339 の直しで試験が通ったときに確定する): FEAT-0061 の `foldl` の写しが積み上げ値を 1 要素ごとにサンクにするので、`revOnto` などは、ソースでは末尾呼び出しでも、評価のときにリストの長さの深さの再帰になる。この票のライブラリは変えず、BUG-0339 が main に入ってから、この枝に main を取り込んで試し直す。

`Vulkan.Image` と `Vulkan.cirka` の読み戻しの道で、再帰の深さが画素の数かバイトの数に比例していた関数と、その扱い:

| 関数 | 比例していた深さ | 扱い |
|---|---|---|
| `png` | ファイルのバイト数 (`chunk`・`zlib`・外側の `append`) | 直した。画素は配列の最後から取って行の生のバイトを順に作り (`rawBack`)、格納ブロック・zlib・チャンクは `foldl` で逆順に積み (`revOnto`・`storedBack`/`storedCopy`・`chunkBack`)、最後に 1 度 `reverse` する。出力のバイトは同じ |
| `ppm` | 画素の数 (`concatMap rgbBytes`) | 直した。配列の最後の画素から RGB を前に積む (`rgbBack`)。逆順の写しは作らない |
| `pictureFrom` | 画素の数 (`map` と `A.fromList`) | 直した。一意の配列 (`A.new`) に書きながら 32 ビットに切る (`fillWords`) |
| `picture` | 行の数と 1 行の幅 (`concatMap`・`map`・`range`) | 直した。最後の画素から前に積む (`wordsBack`) |
| `writeBytes` (`writeFrom`) | バイト数 (`map MkCUChar`) | 直した。添字つきの末尾呼び出しで 1 バイトずつ `MkCUChar` にして書く (`pokeBytes`)。`CUChar` のリストを作らない |
| `readBytes` (`bytesAt`) | バイト数 (`map unbyte`) | 直した。バッファの最後から 0 へ読み、読みながら `unbyte` して前に積む (`bytesDown`、`Foreign.peekDown` と同じ形) |
| `readPixels`・`presentedPicture` | 画素の数 (`map count`、`map swapRedBlue`) | 直した。最後から読み、読みながら数にする (B8G8R8A8 なら赤と青も入れ替える、`peekPixels`) |
| `texture` (読み戻しでなく送り) | 画素の数 (`map (\x => MkCUInt x)`) | 直した。1 画素ずつ `MkCUInt` にして書く (`stagingPixels`・`pokeWords`) |
| `ppmText` (`ppmRows`・`ppmRow`) | 行の数と 1 行の幅 (画素の数ではない) | 直さない。期待出力に載せる小さい絵のための文字の形式で、文字列の連結を末尾呼び出しにすると写しが増える |
| `takeN`・`dropN` | 1 行の幅 (今は `ppmRows` だけが使う) | 直さない。1 行か 65535 で抑えられる |
| `digitBytes`・`crcTable` | 桁の数・256 | 直さない。絵によらない |

## メモ

- U6c の Mac の確認 (22-games-2d.md §10) は、この票が直るまで `CIRKA_STACK_SIZE=2G` で行った。
- d2 の `max_live` (3334 万) は d1 (42 万) の約 80 倍で、PNG の道はメモリも多く使う。
- 修正後の `max_live` を Mac で d2 と比べる (値は Mac の確認のあとで記入する)。メモリを減らすことはこの票の対象にしない。
