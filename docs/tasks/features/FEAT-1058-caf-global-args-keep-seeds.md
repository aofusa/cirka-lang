# FEAT-1058: 静的な定数でない CAF の大域を渡す呼び出しで、シードを失わない

- 状態: todo
- トラック: 共通基盤
- マイルストーン: SX 共通基盤の拡張 (各トラックの必要に応じて)
- 優先度: P2
- 依存: BUG-0344
- 関連: FEAT-1057, FEAT-1006
- 設計: [06-ir.md](../../design/06-ir.md) §1.9、ADR-421

## 概要

BUG-0344 の IR の門 (52801156832) で、CirkaLang の 17 本に `IRSEEDLOST` が 96 行 (版 2 つ × (プログラム, 関数, 位置) 48。(関数, 位置) は 15 組) 出た。設計 (06-ir.md §1.9) の「CirkaLang のプログラムでシードを失うのは説明がつかない」に反する。

根はすべて、静的な定数でない CAF の大域を引数に渡す呼び出しである。結合解析 (`ww::whnf_params_and_results`) は MIR と同じく、そのような大域を値と数えない (`value.rs`)。その呼び出しは、次の 3 種類の書き換えが作る。

- (a) 展開で、`case` にかける仮引数に CAF の大域が入る。展開の後は `case G of s -> … f G …` になり、R2 (`case` にかけた変数は選択肢の中で評価済み) が効かない。束縛子 `s` は使われない。例: 12 本の net_http・net_tls の `Std.Net.Http.chunkData$io$w` 5 など (`chunkSize$io$w` が `acc := Std.Net.Http.accEmpty` で展開される)、game_font の `Game.Art.pairs` 1。
- (b) 既知の構築子の `case` が、正格な欄の CAF の大域を代入する (`let! r = K … G …` の後の `case r of K … b … -> f b` が `f G` になる)。例: net_tls_basic の `Main.bigBody`、vulkan_graphics_errors の `Vulkan.spriteAttrs` / `Vulkan.meshAttrs`、net_tls_pure の `Main.loopback`。
- (c) 簡約器の既知の大域 (`known_globals`) が、MIR では CAF である。関数の大域を遅延の欄に持つ辞書 (`Show$Dict $s8$f0 $s8$f1`) は、`value::static_shape` が静的な形と認めない。例: trait_recursive_use の `Main.impl$Show$0$show` 0・`Prelude.shownRev` 0。

失ったシードは性能の損だけである (Core → MIR は最後のプログラムの事実で force を入れる)。17 本とも `IRTHUNKFN`・`IRTHUNKS` は変わらない。(a)(b) の CAF は呼び出しの前に評価済み、(c) の辞書は評価しても失敗・発散しない。

## 作業内容

- [ ] (a) 大域を `case` にかけるときの束縛子の入れ替え: `case G of s -> e` と `let! x = G in e` の `e` の中の `G` を `s` / `x` にする
- [ ] (b) 正格な欄に入る CAF の大域を、構成の前に `let!` で束ねる (既知の構築子の `case` が、評価済みの束縛子を代入するようにする)
- [ ] (c) 関数の大域を遅延の欄に持つ構築子を、静的なオブジェクトにする (MIR の静的なオブジェクトと `value::static_shape` を一緒に広げる)。または、不変条件 (I) の (b) を「評価済みの原子の構築子だけを作る CAF の大域」に広げ、結合解析がそれを値と数える
- [ ] `lost_seeds` の doc コメントの見込み (「CirkaLang のプログラムで失うのは説明がつかない」) を直す (06-ir.md §1.9 と 10-testing.md §6.2 は起票のときに直した)

## 受け入れ条件

- [ ] IR の門で、CirkaLang の `IRSEEDLOST` が 0 行
- [ ] `IRTHUNKS`・`IRTHUNKFN` が増えない。lazy_stream・vec・net_http_transport の `cirka_force` が増えない
- [ ] (a)〜(c) の形ごとに、シードを失わないことを確かめる単体試験
- [ ] テストを追加し `scripts/ci.sh` が通る

## メモ

- 2026-12-30 BUG-0344 の `IRSEEDLOST` の調査から起こした。根の表は門の比較と最後の Core から、失った時期は最適化器の途中経過 (診断の枝、main には入れない) から求めた。
- 2026-12-30 レビューの判定: BUG-0344 の `IRSEEDLOST` (CirkaLang の 96 行・15 組) は性能の損だけなので、説明を付けて受け入れる。続きをこの票で行い、`lost_seeds` の注釈と 06-ir.md §1.9 を直す。
