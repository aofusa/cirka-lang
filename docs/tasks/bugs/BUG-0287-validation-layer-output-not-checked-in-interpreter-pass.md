# BUG-0287: 実行試験のインタプリタの実行では、Vulkan の検証レイヤーの出力が検査されない

- 状態: done
- 重大度: minor
- 発見箇所: FEAT-0331 (c46dd972 の CI で、v006 `vulkan_compute` の誤ったパイプラインに対する `VUID-VkComputePipelineCreateInfo-layout-07987` が、試験の失敗の理由として出なかった)
- 関連: FEAT-0251, FEAT-0331

## 現象

`-- requires: vulkan` の試験は検証レイヤーを有効にして走る。レイヤーは誤りを**プロセスの標準出力**に書く。

- ネイティブの実行では、その出力がプログラムの標準出力に混ざるので、インタプリタの結果 (期待出力と比べ済み) との比較 (`check_native_linked`) で失敗になる。
- インタプリタの実行は、ハーネスのプロセスの中で走る (`libvulkan` はハーネスの中に読み込まれる)。レイヤーの出力はハーネスの標準出力へ出て、`RunResult.stdout` (捕まえる出力) には入らないので、**検査されない**。

結果として、試験が `-O0` / `-O2` のインタプリタの段階で失敗するか、ネイティブの段階に進まない場合は、検証の誤りはログに出るだけで、失敗の理由として扱われない。

## 再現手順

`vulkan_compute` (v006) の C ヘルパのシンボル名が、別の試験と重なっていた (FEAT-0331、aa122c87 で直した)。そのとき、誤りはログに出たが、誤りの出力そのものは失敗の理由にならなかった。

## 期待される動作

検証レイヤーの誤りは、どの段階でも試験の失敗になる。

## 原因

`crates/` のインタプリタ (`cirka-mir`) はハーネスと同じプロセスで FFI を呼ぶ。ライブラリ側 (`lib/cirkalang/vulkan`) に `VK_EXT_debug_utils` のメッセンジャを入れるには、C のコールバックの関数ポインタが要り、C ヘルパを全試験に足すことになる。

## 修正

- [x] ハーネスが、インタプリタを走らせる間、プロセスの記述子 1 (と 2) を一時ファイルへ向けて、検証レイヤーの出力 (`Validation Error`・`VUID-`) を見つけたら失敗にする (`tests/lib.rs` と `crates/`)、または `Vulkan` に C ヘルパ経由のメッセンジャを置く
- [x] 回帰テスト

## メモ

当面は、ネイティブの段階の標準出力の比較が検証の誤りを捕まえる (試験がネイティブの段階に進んだとき)。

- 選んだ方法: 1 つ目 (ハーネスが記述子 1 を捕まえる)。`lib/` に `VK_EXT_debug_utils` のメッセンジャを置くと、C のコールバックのために全試験へ C ヘルパを足すことになるため。`cirka_testkit::capture_stdout_fd` (一時ファイル。プロセス全体のロック。捕まえた出力は書き戻す) と `validation_errors` を `cirka_integration::run_watching_validation` で使い、`cirkalang_run` の -O0・-O2 のインタプリタと VM の実行を包む (`requires: vulkan` のケースだけ)。記述子 2 は捕まえない (設計書 10-testing.md §2)。
- 回帰テスト: `cirka-testkit` の単体試験 (`capture_finds_validation_lines`、`capture_restores_fd1_after_a_panic`)、`cirkalang_run_fails_on_vulkan_validation_errors` (`tests/cirkalang/harness/vulkan_validation_error.cirka`。`usage = 0` で `vkGetPhysicalDeviceImageFormatProperties` を呼び、`VUID-vkGetPhysicalDeviceImageFormatProperties-usage-requiredbitmask` を出す。ローダーは `vkEnumeratePhysicalDevices` の null を自分で検査するので、レイヤーまで届かない)。
- 他にこのプロセスで `requires: vulkan` のプログラムを走らせる所はない (他の実行は Vulkan を使わない)。
- コミット: 9a146bd2 (捕まえる関数)、18dae4ae (試験での使用と回帰試験)、続く docs のコミット。
