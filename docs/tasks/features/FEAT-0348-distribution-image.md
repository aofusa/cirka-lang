# FEAT-0348: 配布のイメージ (linux・windows・macos 向けにクロスビルドできる 1 つの Docker イメージ)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0347, ドライバの単位 D1・D2・D3・実機の確認 D4 (起票後に番号を書く)
- 設計: [23-distribution.md](../../design/23-distribution.md) §6・§9・§10 (ADR-407・408)

## 概要

`docker run --rm -v "$PWD:/work" <image> build --target <t> hello.cirka` で、linux・windows (mingw-w64)・macos (同梱の Open SDK) 向けのビルドが、環境変数も `--user` も受諾もなしで終わり、出力が実行した利用者のものになる、1 つのイメージを作る。`docker buildx bake` の named context で今の Dockerfile (と新しい `Dockerfile.linux`・`Dockerfile.windows-gnu`) をつなぎ、新しい `docker/Dockerfile.dist` は名指ししたファイルだけを取る。Release のアーカイブと同じ成果物を使う。**この実装は公開しない** (公開は FEAT-0347 の「公開」と同じ条件)。

## 作業内容

- [ ] `docker/docker-bake.hcl` (`linux`・`windows`・`macos`・`dist`)、`docker/Dockerfile.linux` (`ubuntu:22.04` を digest で固定)、`docker/Dockerfile.windows-gnu` (D2 と共同)、`docker/Dockerfile.dist`
  - 今の `Dockerfile`・`docker/Dockerfile.windows`・`docker/Dockerfile.macos` の中身を写さない。既存のステージを変えない (`docker/Dockerfile.windows` は配布に使わない)
  - `ci-cross` と `scripts/build-cross.sh` が今のまま動く
- [ ] 最後のステージ: digest で固定した `ubuntu:22.04`、`/opt/cirka`、入口のスクリプト (`/work` の持ち主の uid・gid に `setpriv` で降りる。`--user` に従う。持ち主が 0 のときは降りない。`/work` がないときは終了コード 2。`HOME` は書ける場所)、`ENTRYPOINT`、OCI のラベル
- [ ] bake が使えないときの代案 (成果物のディレクトリをビルドコンテキストに置く) の確認と、使えるかの記録
- [ ] OCI の tar を 1 回作り、試験と公開が同じ tar を使う仕組み (SBOM・来歴を付ける。`skopeo` の有無の確認)
- [ ] 試験のスクリプトと CI のジョブ (イメージの試験はすべて網なし)
- [ ] 層とアーカイブの検査 (FEAT-0347 の `dist-scan.py` を使う)
- [ ] README (使い方・Apple Silicon でのエミュレーション・GUI は含まないこと・`SDKROOT`・自分の Windows の SDK の渡し方・下限の glibc)
- [ ] 公開のジョブ (`packages: write`、環境 `release`、`skopeo copy --all`、`latest` は最高の版のときだけ)

## 受け入れ条件

- [ ] `docker buildx bake dist` が、今の Dockerfile の中身を写さずに、イメージを作る。`Dockerfile.dist` の `COPY --from` がすべて名指しのパスで、途中のステージを名指さない (試験)
- [ ] 公開するイメージそのもの (OCI の tar を `docker load` したもの) で、次が通る:
  - [ ] `--network none` で、linux 向けの hello と、標準ライブラリを使う例題がビルドでき、実行して出力が合う。出力の `GLIBC_2.x` の最大が、測って決めた定数 (見込み 2.34) 以下
  - [ ] `--network none` で、windows 向けの hello と例題が、受諾も SDK のボリュームもなしでビルドでき、PE のヘッダ・import 表 (`VCRUNTIME*`・`MSVCP*`・`msvcrt.dll` がない) を `check-cross-artifacts.py` の mingw の検査が確かめる
  - [ ] `--network none` で、macos arm64・x86_64 向けの hello と例題が、同梱の Open SDK (`SDKROOT` なし) でビルドでき、Mach-O のヘッダ・CPU・arm64 のコード署名・`LC_LOAD_DYLIB` が `/usr/lib/libSystem.B.dylib` だけであること・SDK 由来のオブジェクトがないこと・`nm -u` の記号が 23 §5.5 の一覧に収まることを検査が確かめる。`SDKROOT` を渡したときは、その SDK が使われる
  - [ ] **入口:** `--user` なしで、持ち主が実在しない uid (1234) のディレクトリを `/work` にして build すると、出力ファイルの持ち主が 1234 になる。`--user 4321:4321` を付けるとそれに従う。持ち主が 0 のディレクトリでは root のまま動き、出力が 0 のものになる。`/work` がないとき終了コード 2 で止まる
  - [ ] `ubuntu:22.04` と `debian:12` のコンテナの上で、同じイメージから取り出した Linux のアーカイブ (または `cirka`) が起動し、hello のビルドと実行が通る (23 §6.1)
- [ ] 層の検査: イメージのすべての層と 3 つのアーカイブで、`lib/cirka/sysroot/macos/` の下が Open SDK の一覧 (パスと SHA-256) と一致し、それ以外に Microsoft・Apple の SDK のファイルが名前でもハッシュでもない。ハッシュの一覧は、`docker/Dockerfile.macos` のベースイメージの SDK (と、あれば CI が取った SDK) から、その場で作る (Open SDK の一覧に載るファイルは先に許す。23 §10.5)
- [ ] `share/licenses/open-sdk/` にライセンス文と `SOURCE-OFFER.txt` がある
- [ ] CI が取った SDK (macOS のビルド用イメージの SDK と、`ci-cross` の xwin のキャッシュ) が、成果物・公開するキャッシュ・層に入らない
- [ ] イメージに Rust・cargo・GHC・valgrind・ソース木・`.env` がない (試験)
- [ ] イメージの大きさが記録され、2 GiB 以下 (測って定数を決め直してよい)
- [ ] SBOM と来歴がイメージに付く。試験したものと公開するものの digest が同じ
- [ ] テストを追加し `scripts/ci.sh` が通る

## 公開 (このチケットの完了の条件ではない。レビューのあと、所有者の許可が要る)

- [ ] FEAT-0347 の「公開」の条件がそろった
- [ ] `ghcr.io/<owner>/cirka` に `<版>` が置かれ、その版が最高のときだけ `latest` が動いた。パッケージの公開範囲を所有者が決めた
- [ ] 公開したイメージで、windows と macos の出力を今の手順 (遠隔・手動) で実機に確かめた (macOS は Open SDK でリンクしたものを本物の Mac で動かす D4 の結果を含む)

## メモ

- 取得する SDK を層に入れない理由は 23 §3・§9 を見る。macOS の SDK は、今の `docker/Dockerfile.macos` のベースイメージが第三者の置き場から取っていて、公開するイメージは真似ず、Open SDK を使う (23 §5)。ビルド用イメージの置き換えは D5、CI の Windows の mingw-w64 への切り替えは D6 (どちらも公開の条件ではない)。
- bake の named context が CI の Docker で使えるかは、最初に確かめる (23 §14 の 12)。
- 入口の `setpriv` が rootless の Docker・Docker Desktop で想定どおり動くかは、試験と実機で確かめる (23 §14 の 17)。
