# FEAT-0348: 配布のイメージ (linux・windows・macos 向けにクロスビルドできる 1 つの Docker イメージ)

- 状態: todo
- トラック: 第二段階
- マイルストーン: P2
- 優先度: P1
- 依存: FEAT-0346, FEAT-0347, ドライバの単位 D1・D2・D3・実機の確認 D4 (起票後に番号を書く)
- 設計: [23-distribution.md](../../design/23-distribution.md) §9・§10 (ADR-407・408)

## 概要

`docker run --rm -v "$PWD:/work" <image> build --target <t> hello.cirka` で、linux・macos 向けのビルドが (同梱の Open SDK で) 環境変数なしで終わり、windows 向けは初回に受諾の動作をしたあと同じように終わる、1 つのイメージを作る。`docker buildx bake` の named context で今の Dockerfile をつなぎ、新しい `docker/Dockerfile.dist` は名指ししたファイルだけを取る。Release のアーカイブと同じ成果物を使う。**この実装は公開しない** (公開は FEAT-0347 の「公開」と同じ条件)。

## 作業内容

- [ ] `docker/docker-bake.hcl` (`dev`・`linux`・`windows`・`macos`・`dist`)、`docker/Dockerfile.linux`、`docker/Dockerfile.dist`
  - 今の `Dockerfile`・`docker/Dockerfile.windows`・`docker/Dockerfile.macos` の中身を写さない。既存のステージを変えない
  - `ci-cross` と `scripts/build-cross.sh` が今のまま動く
- [ ] 最後のステージ: digest で固定した `ubuntu:24.04`、非 root のユーザ、`/opt/cirka`、`VOLUME /sdk`、`ENTRYPOINT`、OCI のラベル
- [ ] bake が使えないときの代案 (成果物のディレクトリをビルドコンテキストに置く) の確認と、使えるかの記録
- [ ] OCI の tar を 1 回作り、試験と公開が同じ tar を使う仕組み (SBOM・来歴を付ける。`skopeo` の有無の確認)
- [ ] 試験のスクリプトと CI のジョブ (イメージの試験は網なし。windows の前段だけ網あり)
- [ ] 層とアーカイブの検査 (FEAT-0347 の `dist-scan.py` を使う)
- [ ] README (使い方・受諾の流れ・Apple Silicon でのエミュレーション・GUI は含まないこと・`--user`・`SDKROOT`)
- [ ] 公開のジョブ (`packages: write`、環境 `release`、`skopeo copy --all`)

## 受け入れ条件

- [ ] `docker buildx bake dist` が、今の 3 つの Dockerfile の中身を写さずに、イメージを作る。`Dockerfile.dist` の `COPY --from` がすべて名指しのパスで、`cacher` のステージを名指さない (試験)
- [ ] 公開するイメージそのもの (OCI の tar を `docker load` したもの) で、次が通る:
  - [ ] `--network none` で、linux 向けの hello と、標準ライブラリを使う例題がビルドでき、実行して出力が合う。出力の `GLIBC_2.x` の最大が、測って決めた定数 (見込み 2.34) 以下
  - [ ] `--network none` で、macos arm64・x86_64 向けの hello と例題が、同梱の Open SDK (`SDKROOT` なし) でビルドでき、Mach-O のヘッダ・CPU・arm64 のコード署名・`LC_LOAD_DYLIB` が `/usr/lib/libSystem.B.dylib` だけであること・SDK 由来のオブジェクトがないこと・`nm -u` の記号が 23 §5.5 の一覧に収まることを `check-cross-artifacts.py` の検査が確かめる。`SDKROOT` を渡したときは、その SDK が使われる
  - [ ] 受諾なし・空のボリューム・`--network none` の windows 向けのビルドが、終了コード 1 で止まり、メッセージに `https://go.microsoft.com/fwlink/?LinkId=2086102` と `--accept-microsoft-license` を含み、ボリュームに何も作らない。網がある実行でも何も取らない
  - [ ] 前段 (網あり) で受諾して取った SDK のボリュームをつけて、`--network none` で windows 向けの hello と例題がビルドでき、PE のヘッダと import 表を今の検査が確かめる
  - [ ] `id -u` が 0 でなく、`--user` で渡した利用者が、出力ファイルの持ち主になる
- [ ] 層の検査: イメージのすべての層と 4 つのアーカイブで、`lib/cirka/sysroot/macos/` の下が Open SDK の一覧 (パスと SHA-256) と一致し、それ以外に Microsoft・Apple の SDK のファイルが名前でもハッシュでもない。ハッシュの一覧は、CI が取った SDK と、`docker/Dockerfile.macos` のベースイメージの SDK から、その場で作る (Open SDK の一覧に載るファイルは先に許す。23 §10.5)
- [ ] `share/licenses/open-sdk/` にライセンス文と `SOURCE-OFFER.txt` がある
- [ ] CI が取った SDK (ボリューム・`/xwin-cache`・zig のキャッシュ) が、成果物・公開するキャッシュ・層に入らない。ボリュームはジョブの最後に消える (`if: always()`)
- [ ] イメージに Rust・cargo・GHC・valgrind・ソース木・`.env` がない (試験)
- [ ] イメージの大きさが記録され、1.5 GiB 以下 (測って定数を決め直してよい)
- [ ] SBOM と来歴がイメージに付く。試験したものと公開するものの digest が同じ
- [ ] テストを追加し `scripts/ci.sh` が通る

## 公開 (このチケットの完了の条件ではない。レビューのあと、所有者の許可が要る)

- [ ] FEAT-0347 の「公開」の条件がそろった
- [ ] 環境 `release` を承認し、`ghcr.io/<owner>/cirka` に `<版>` と `latest` が置かれた。パッケージの公開範囲を所有者が決めた
- [ ] 公開したイメージで、windows と macos の出力を今の手順 (遠隔・手動) で実機に確かめた (macOS は Open SDK でリンクしたものを本物の Mac で動かす D4 の結果を含む)

## メモ

- 取得する SDK を層に入れない理由は 23 §4・§9 を見る。macOS の SDK は、今の `docker/Dockerfile.macos` のベースイメージが第三者の置き場から取っていて、公開するイメージは真似ず、Open SDK を使う (23 §5)。ビルド用イメージの置き換えは D5 (公開の条件ではない)。
- bake の named context が CI の Docker で使えるかは、最初に確かめる (23 §14 の 13)。
