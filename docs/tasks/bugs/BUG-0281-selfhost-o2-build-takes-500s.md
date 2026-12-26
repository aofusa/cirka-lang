# BUG-0281: Stage 0 (`cirka`) は、セルフホストを `-O2` でビルドするのに約 500 秒かかる

- 状態: in-progress
- 重大度: major
- 発見箇所: FEAT-0318 の計測 (CI run 51873878534、`bootstrap/measure.sh`、2026-12-26)
- 関連: FEAT-0318, BUG-0255, FEAT-0317

## 現象

リリースビルドの `cirka` で `selfhost/` (約 2 万行の部分集合のプログラム) を `-O2` で実行ファイルまでビルドすると、hyperfine の 3 回で
490〜505 秒 (中央値 503.7 秒、ほぼすべてがユーザー時間、1 スレッド) かかる。同じ入力を Stage 1 (`cirkas`、最適化なし) は 6.0 秒でビルドする。
共通のテスト 24 本は Stage 0 の `-O2` で合わせて 7.0 秒なので、遅いのは大きいプログラム (大きい関数・多くの関数) のときだけである。

テストの判定役は共有の Stage 1 を `-O2` でビルドし、1 つのコマンドの上限は 600 秒 (`tests/selfhost.rs` の `COMMAND_LIMIT`) である。
CI の apps の段は通っているが、上限との差が小さく、遅いランナーでは打ち切りで落ちうる。

## 再現手順

```sh
cargo build --release -p cirka
time target/release/cirka build -O2 --runtime=release --build-dir=_build/b0281 -o _build/b0281/cirkas selfhost   # bootstrap/build.sh の stage0-builds-stage1
```

## 期待される動作

ビルドの時間はプログラムの大きさにほぼ比例し、セルフホストの `-O2` のビルドは数十秒の範囲に収まる。

## 原因

未調査。どの段 (Core の最適化 (CPR の走査の上限は BUG-0255 で入れた)・MIR・LLVM の `-O2`) に時間がかかるかを、段ごとの時間を出して確かめる。
BUG-0255 の調査 (CI run 51858440621) では、修正前の単純化の周回はすべて 8.3 秒で終わっていた。

## 修正

- [ ] 段ごとの時間を測る
- [ ] 回帰テストを追加 (大きいプログラムのビルドの時間の上限)
- [ ] 修正

## メモ
