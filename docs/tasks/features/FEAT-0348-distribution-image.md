# FEAT-0348: 配布のイメージ (軽いイメージと、linux・windows・macos 向けにクロスビルドできるクロスイメージ)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0347, FEAT-0350 (D1)・FEAT-0351 (D2)・FEAT-0352 (D3)・FEAT-0353 (D4)
- 設計: [23-distribution.md](../../design/23-distribution.md) §6・§7・§9・§10 (ADR-407・408)

## 概要

2 つのイメージを作る。

- **軽いイメージ** (`cirka:<版>`・`cirka:latest`): cirka・標準ライブラリ・linux x86_64 のランタイム・コンパイルとリンクに要る clang と lld と libc の開発ファイル・z3・ライセンス・例題だけ。`docker run --rm -v "$PWD:/work" <image> run hello.cirka` で、linux 向けにコンパイルして動かせる。
- **クロスイメージ** (`cirka:<版>-cross`・`cirka:cross`): 軽いイメージに、windows (mingw-w64)・macos (同梱の Open SDK) のランタイムと部品を足したもの。`build --target <t> hello.cirka` で 3 つの OS 向けにビルドできる。

どちらも環境変数も `--user` も受諾もなしで動き、出力が実行した利用者のものになる。1 つの `docker/Dockerfile.dist` の 2 つのステージ (`full` は `FROM light`) で作り、`cirka`・標準ライブラリ・linux のランタイムは同じファイルである。`docker buildx bake` の named context で今の Dockerfile (と新しい `Dockerfile.linux`・`Dockerfile.windows-gnu`) をつなぐ。Release のアーカイブと同じ成果物を使う。**この実装は公開しない** (公開は FEAT-0347 の「公開」と同じ条件)。

## 作業内容

- [ ] **最初の確認 (本体の前に):** (1) bake の named context (`target:`) が CI の Docker で使えるか (23 §14 の 12)。(2) `docker/Dockerfile.linux` の `ubuntu:22.04` に、ビルドと試験に要る LLVM 23 (clang・lld) を入れられるか (第一の候補は 23 §8.1 の llvm-mingw の Linux の配布物)。結果をメモに書き、使えないときの扱いを決めてから本体に進む
- [ ] `docker/docker-bake.hcl` (`linux`・`windows`・`macos`・`light`・`full`)、`docker/Dockerfile.linux` (`ubuntu:22.04` を digest で固定)、`docker/Dockerfile.windows-gnu` (D2 と共同)、`docker/Dockerfile.dist` (ステージ `light` と、`FROM light` の `full`)
  - 今の `Dockerfile`・`docker/Dockerfile.windows`・`docker/Dockerfile.macos` の中身を写さない。既存のステージを変えない (`docker/Dockerfile.windows` は配布に使わない)
  - `light` は windows・macos の named context を名指さない
  - `ci-cross` と `scripts/build-cross.sh` が今のまま動く
- [ ] 入口のスクリプト (`light` で作り、`full` と共通): `/work` の持ち主の uid・gid に `setpriv` で降りる。`--user` に従う。持ち主が 0 のときは降りない。イメージ自身の `/work` は固定した非 root の uid:gid (例 10001:10001) の持ち物にする。`/work` が読めないとき終了コード 2。`HOME` は書ける場所
- [ ] 部品がないときの誤り (D1 と共同): 軽いイメージ・Windows と macOS のアーカイブで、欠けたターゲットの部品を名指し、クロスイメージか Linux のアーカイブを案内する (リンクの失敗にしない)
- [ ] bake が使えないときの代案 (成果物のディレクトリをビルドコンテキストに置く) の確認と、使えるかの記録
- [ ] 2 つの OCI の tar を 1 回ずつ作り、試験と公開が同じ tar を使う仕組み (SBOM・来歴を付ける。`skopeo` の有無の確認)
- [ ] サイズの計測: 各イメージの圧縮・展開したサイズと、層ごとの内訳 (ベース・libc の開発ファイル・LLVM の道具と共有ライブラリ・ランタイム・z3・mingw-w64・Open SDK・例題)。z3 の大きさ。`light` が `full` とほとんど変わらないときは、X86 だけの LLVM などの縮める案の比較を記録し、上限を決める
- [ ] 試験のスクリプトと CI のジョブ (イメージの試験はすべて網なし)
- [ ] 層とアーカイブの検査 (FEAT-0347 の `dist-scan.py` を使う)。`light` にクロスのファイルがないことの検査
- [ ] README (軽いイメージの使い方・マウントなしで同梱の例題を動かす例・クロスイメージの使い方・Apple Silicon でのエミュレーション・GUI は含まないこと・`SDKROOT`・自分の Windows の SDK の渡し方・下限の glibc・`-v` を付け忘れた出力が消えること)
- [ ] 公開のジョブ (`packages: write`、環境 `release`、`skopeo copy --all`、`latest` と `cross` は最高の版のときだけ。2 つの試験の両方が通ったときだけ置く)

## 受け入れ条件

- [ ] `docker buildx bake light full` が、今の Dockerfile の中身を写さずに、2 つのイメージを作る。`Dockerfile.dist` の `COPY --from` がすべて名指しのパスで、途中のステージを名指さず、`light` にクロスの named context の行がない (試験)
- [ ] 2 つのイメージを、公開するものそのもの (OCI の tar を `docker load` したもの) で、`--network none` で試験し、**どちらかが落ちたら、どちらも公開しない** (公開のジョブが両方の試験に依存する。試験が YAML で確かめる)
- [ ] **軽いイメージ:**
  - [ ] `run` で、hello・標準ライブラリを使う例題・証明を使う例題 (z3 を使う) がコンパイルされて動き、出力が合う。`build` で作った linux の実行ファイルがコンテナの中で動く。出力の `GLIBC_2.x` の最大が、測って決めた定数 (見込み 2.34) 以下
  - [ ] マウントなしで `run /opt/cirka/share/examples/hello.cirka` が動き、その cirka の uid が 0 でない
  - [ ] ファイルの一覧に、windows・macos のランタイム・`lib/cirka/sysroot/`・mingw-w64・Open SDK・クロスだけが要るリンカ・それらのライセンス文がない
  - [ ] `--target` が windows・macos のとき、終了コード 1 で、欠けた部品を名指し、クロスイメージ (`cirka:cross`) か Linux のアーカイブを案内する誤りが出る (リンクの失敗ではない)
- [ ] **クロスイメージ:** 軽いイメージの試験に加えて:
  - [ ] `--network none` で、windows 向けの hello と例題が、受諾も SDK のボリュームもなしでビルドでき、PE のヘッダ・import 表 (`VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` がない) を `check-cross-artifacts.py` の mingw の検査が確かめる
  - [ ] `--network none` で、macos arm64・x86_64 向けの hello と例題が、同梱の Open SDK (`SDKROOT` なし) でビルドでき、Mach-O のヘッダ・CPU・arm64 のコード署名・`LC_LOAD_DYLIB` が `/usr/lib/libSystem.B.dylib` だけであること・SDK 由来のオブジェクトがないこと・`nm -u` の記号が 23 §5.5 の一覧に収まることを検査が確かめる。`SDKROOT` を渡したときは、その SDK が使われる
  - [ ] `cirka`・標準ライブラリ・linux のランタイムが、軽いイメージと同じファイル (層の digest が同じ)
- [ ] **入口 (どちらのイメージでも同じ):** `--user` なしで、持ち主が実在しない uid (1234) のディレクトリを `/work` にして build / run すると、出力ファイルの持ち主が 1234 になる。`--user 4321:4321` を付けるとそれに従う。持ち主が 0 のディレクトリでは root のまま動き、出力が 0 のものになる。`/work` が読めないとき終了コード 2 で止まる
- [ ] `ubuntu:22.04` と `debian:12` のコンテナの上で、同じ成果物から取り出した Linux のアーカイブ (または `cirka`) が起動し、hello のビルドと実行が通る (23 §6.1)
- [ ] 層の検査: 2 つのイメージのすべての層と 3 つのアーカイブで、`lib/cirka/sysroot/macos/` の下が Open SDK の一覧 (パスと SHA-256) と一致し (クロスイメージとアーカイブだけ)、それ以外に Microsoft・Apple の SDK のファイルが名前でもハッシュでもない。ハッシュの一覧は、`docker/Dockerfile.macos` のベースイメージの SDK (と、あれば CI が取った SDK) から、その場で作る (Open SDK の一覧に載るファイルは先に許す。23 §10.5)
- [ ] 2 つのイメージに `share/licenses/` があり、クロスイメージには `share/licenses/open-sdk/` (ライセンス文と `SOURCE-OFFER.txt`)・`share/licenses/mingw-w64/` がある。SBOM と来歴が両方に付く。試験したものと公開するものの digest が同じ
- [ ] CI が取った SDK (macOS のビルド用イメージの SDK と、`ci-cross` の xwin のキャッシュ) が、成果物・公開するキャッシュ・層に入らない
- [ ] イメージに Rust・cargo・GHC・valgrind・ソース木・`.env` がない (試験)
- [ ] 2 つのイメージの z3 が、Linux のアーカイブと同じファイル (同じ SHA-256) で、Ubuntu の `z3` のパッケージが入っていない (試験。23 §8.3)
- [ ] **サイズ:** 2 つのイメージの圧縮・展開したサイズと層ごとの内訳が記録され、z3 の大きさが書かれ、上限が測ったあとに決められて試験になっている (仮: クロスイメージが展開後 2 GiB 以下)
- [ ] テストを追加し `scripts/ci.sh` が通る

## 公開 (このチケットの完了の条件ではない。レビューのあと、所有者の許可が要る)

- [ ] FEAT-0347 の「公開」の条件がそろった
- [ ] `ghcr.io/<owner>/cirka` に、軽い `<版>`・クロスの `<版>-cross` が置かれ、その版が最高のときだけ `latest`・`cross` が動いた。パッケージの公開範囲を所有者が決めた
- [ ] 公開したクロスイメージで、windows と macos の出力を今の手順 (遠隔・手動) で実機に確かめた (macOS は Open SDK でリンクしたものを本物の Mac で動かす D4 の結果を含む)

## メモ

- 軽いイメージの目的は、cirka を見たいだけの人が、大きなクロスイメージを引かずに、コンテナの中で linux 向けにコンパイルして動かせるようにすること。タグを指定しない人は軽いイメージを得る。
- 取得する SDK を層に入れない理由は 23 §3・§9 を見る。macOS の SDK は、今の `docker/Dockerfile.macos` のベースイメージが第三者の置き場から取っていて、公開するイメージは真似ず、Open SDK を使う (23 §5)。ビルド用イメージの置き換えは D5、CI の Windows の mingw-w64 への切り替えは D6 (どちらも公開の条件ではない)。
- llvm-mingw の共有ライブラリは全ターゲットを含むので、軽いイメージが小さくならないかもしれない。そのときは X86 だけの LLVM (23 §8.1 の C) などを比べる。
- bake の named context が CI の Docker で使えるかは、最初に確かめる (23 §14 の 12)。入口の `setpriv` が rootless の Docker・Docker Desktop で想定どおり動くかも確かめる (23 §14 の 17)。
- 公開前の検査の 6 (`scripts/dist-scan.py`) は、zig のライセンス文 (`share/licenses/zig/LICENSE` と `musl-COPYRIGHT`) を `light` と `full` の木には `--licences` でしか求めない (求めるのは、macos の種類と、compiler_rt の名前のあるバイナリを持つアーカイブの種類だけ。23 §10.5)。だから、zig でリンクしたバイナリ (macOS 向けの `cirka` など) を持つイメージは、この 2 つの文を `--licences` の一覧に入れて求めなければならない。
