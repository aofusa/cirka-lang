# 15. GPU (Vulkan compute) と遠隔環境での GUI 検証

## 1. 方針

| 環境 | 対象 | 位置づけ |
|------|------|----------|
| **Docker (x86_64 Linux)** | **Vulkan のコンピュートシェーダによる計算のみ** (ウィンドウなし) | CirkaLang v0.0.6 の必須範囲 |
| 遠隔の macOS / Windows (ssh) | ウィンドウを開いて描画する GUI | **任意** (可能であれば行う)。v0.0.6 のリリース条件には含めない |

- ターゲットは引き続き x86_64 Linux。Docker 内には GPU も表示装置もないため、GUI は扱わない (ADR-028)。
- 遠隔ホストの接続先 (ssh のホスト名・別名) と作業ディレクトリは **環境依存の情報なので `.env` だけに書き、git で管理しない** (ADR-029)。
  設計書・チケット・スクリプト・コミットメッセージには変数名だけを書き、実際のホスト名やパスを書かない。

## 2. Vulkan compute (Docker 内、CirkaLang v0.0.6)

### 2.1 実行環境

- Mesa の **lavapipe** (CPU で動くソフトウェア Vulkan 実装) を使い、GPU なしで Docker 内でテストできるようにする。
- ホストに GPU がある場合は、デバイス (`/dev/dri`) をコンテナに渡して実機の Vulkan ドライバでも動かせる
  (任意。`CIRKA_VULKAN_ICD` で ICD を選ぶ。`scripts/env.sh` が `VK_DRIVER_FILES` / `VK_ICD_FILENAMES` にする)。
- Docker イメージへの追加パッケージ: `libvulkan-dev` (ヘッダとローダ。bindgen のテストが使うので FEAT-0048 で追加済み)。
  FEAT-0251 で `mesa-vulkan-drivers`、`vulkan-tools`、`vulkan-validationlayers`、`glslc` (GLSL → SPIR-V)、`spirv-tools` を加えた
  (Ubuntu 24.04 では lavapipe は `llvmpipe (LLVM 20.1.2)`、Vulkan 1.4)。`scripts/ci.sh` はこれらがあることを確かめる。

### 2.2 構成

| 層 | 内容 |
|----|------|
| `Vulkan.Sys` (`lib/cirkalang/vulkan/Vulkan/Sys.cirka`) | `cirka bindgen --module=Vulkan.Sys --link=vulkan` で `vulkan_core.h` から生成した extern 宣言 (FEAT-0048, 0250)。v0.1.0 (FEAT-0307) では `--syntax=v2` で作り直し、`cirkalang-fmt` で整形した v2 の出力 (30,826 行) を置く (既定の構文が v2 なので既定でも同じ)。生成物をコミットし、テストで生成し直した結果と比べる。legacy の出力とは宣言ごとに比べる (`bindgen_system_headers`) |
| `Vulkan` (安全なラッパ) | `withGpu` が作るリージョン `s` に資源 (`Gpu s` / `Buffer s e` / `Pipeline s`) の型を結び付け、作った資源の破棄の処理をリージョンの中の一覧に積んで、終わりに作った逆順に実行する (ADR-097)。構成子は非公開 (ADR-096)。バッファは host-visible・coherent のメモリを作成時からマップしておく。`dispatch` は同期 |
| シェーダ | GLSL で書き、`glslc` で SPIR-V にする。実行時にファイルから読む (`spirvFile`) か、`glslc -mfmt=c` の配列を C のファイルでリンクして埋め込む (`spirv`)。CirkaLang から SPIR-V を生成することは対象外 (第二段階で検討) |

当初の案は各ハンドルを `LType` + `Release` で包み、破棄の順序を所有関係で、マップを借用で表すものだった。
バッファがデバイスより先に破棄されることを線形型で表すには、子が親の借用を持ち続ける入れ子が要り、`Release` は親のハンドルを受け取れない。
リージョンと破棄の一覧なら、順序は積んだ順で自動的に正しく、使用後の破棄と破棄漏れは v0.0.3 のリージョンの型規則 (E1200) で防げる (ADR-097)。
API と規則の詳細は [spec-v0.0.6.md](cirkalang/spec-v0.0.6.md) §3。

### 2.3 サンプルと検証

- ベクトル加算、SAXPY、行列積、リダクション (`tests/cirkalang/run/v006/vulkan_compute.cirka`)。CPU (CirkaLang) で計算した結果と完全に一致することを確認する
  (値は整数か 2 進で正確に表せる数にして、浮動小数の誤差がないようにしている)。
- 検証レイヤー (`VK_LAYER_KHRONOS_validation`) を有効にして実行し、その出力 (標準出力) がないことを期待出力との比較で確かめる。
- ワークグループ数を部分集合型で表し (`{x : Int | 1 <= x && x <= 65535}`)、v0.0.4 の検証機能が実用 API に使えるかを評価した
  (spec-v0.0.6.md §3.5: 静的に決まる制約には向き、他の値に依存する制約は実行時の検査にした)。

## 3. 遠隔環境での GUI 検証 (任意)

### 3.1 `.env` の変数

| 変数 | 内容 |
|------|------|
| `CIRKA_REMOTE_MAC_HOST` | macOS の ssh 接続先 (`ssh <値>` で接続できる名前) |
| `CIRKA_REMOTE_MAC_WORKDIR` | macOS 上の作業ディレクトリ (指定された親ディレクトリの中に本プロジェクト用のディレクトリを作る) |
| `CIRKA_REMOTE_WIN_HOST` | Windows の ssh 接続先 |
| `CIRKA_REMOTE_WIN_WORKDIR` | Windows 上の作業ディレクトリ (同上) |

値が空なら、その遠隔検証は行わない (スキップ)。実際の値は利用者の `.env` にのみ書く。

### 3.2 前提: ターゲットの移植とクロスビルド

aCHC / CirkaLang は x86_64 Linux 向けのコードしか生成しないため、GUI を遠隔で検証するには対象 OS への移植が必要になる。

| 対象 | 必要な作業 | チケット |
|------|------------|----------|
| macOS | Mach-O 出力・ターゲットトリプル (ホストの CPU に合わせる)、ランタイムの POSIX 移植 (`mmap`・pthread はそのまま、epoll の代わりに kqueue)、Vulkan は MoltenVK (Vulkan SDK) | FEAT-0053 |
| Windows | PE/COFF 出力 (x86_64-pc-windows-msvc を第一候補)、ランタイムの Win32 移植 (`VirtualAlloc`・スレッド・コンソール I/O・スタックサイズ)、アンワインドは SEH (当面 abort) | FEAT-0054 |

#### 3.2.1 ビルドの方法 (ADR-252)

**ツールチェーン (`cirka`・`achc`) は、遠隔ホストではなく Docker (Linux) でクロスビルドする。** 遠隔ホストには、できあがった実行ファイルと、`scripts/remote.sh` が同期したリポジトリのファイル (標準ライブラリ `lib/`・テスト) だけを置く。遠隔ホストに Rust は要らない。

- 以前の判断は「macOS 向けの Docker からのクロスビルドは SDK とリンカの問題で現実的でない」だった。これを次の 2 つの理由で改める。
  - macOS: cargo-zigbuild は zig をリンカに使い、イメージに macOS の SDK が同梱されている。x86_64 と arm64 を 1 回で作り、universal2 (fat バイナリ) にまとめられる。
  - Windows: cargo-xwin が Microsoft の CRT と Windows SDK を取得し (xwin)、MSVC ABI の PE を `lld-link` でリンクする。C ランタイムは静的にリンクする (`-C target-feature=+crt-static`) ので、`VCRUNTIME140.dll` に依存しない。
  - どちらも利用者の veil-proxy で使っている (同じイメージ、同じダイジェストの固定)。
- 遠隔ホストでのネイティブビルドをやめる実際の理由は、Windows ホストに clang がないこと、macOS ホストの空きディスクが少ないこと、ビルドの再現性 (Docker のイメージは固定できる) である。ネイティブビルドは、`scripts/remote.sh <mac|win> build` で今も使える代わりの手段として残す。
- ネイティブコードを作る (`cirka run` / `build` の既定の経路) には、遠隔ホストに clang とランタイムが要る。ランタイム (`libcirka_rt.a`・`cirka_rt.lib`) の移植 (FEAT-0053 / 0054、P2C-2 の 2 回目) が終わるまでは、遠隔ホストで動かせるのは、clang もランタイムも使わない次のものだけである。
  - `cirka --version`、`cirka check <ファイル>`、`cirka run --interp <ファイル>` (バイトコード VM)。`achc` も同じ。
  - 標準出力・算術・データ型・文字列だけを使うプログラム。ディレクトリ・子プロセス・C の関数の呼び出しは、下の表のとおり動かない。
- ランタイムのステージは同じ Dockerfile の中にあるが、`BUILD_RUNTIME` が既定で 0 のため無効である。ランタイムが各ターゲットでビルドできるようになったら `scripts/build-cross.sh <os> --runtime` で有効にする。

#### 3.2.2 Docker ファイルと成果物

| ファイル | 内容 |
|----------|------|
| `docker/Dockerfile.windows` | `messense/cargo-xwin` (ダイジェストで固定)。ステージは `tool-builder` → `cacher` → `builder` → `artifact` (`FROM scratch`)。`cacher` は空のクレートを 1 度ビルドして、CRT と SDK を `/xwin-cache` に取得する (ソースを変えても取り直さない)。成果物は `cirka.exe`・`achc.exe` |
| `docker/Dockerfile.macos` | `messense/cargo-zigbuild` (ダイジェストで固定)。同じステージ。`cacher` は zig のキャッシュを温める。成果物は universal2 の `cirka`・`achc` |
| `scripts/build-cross.sh <windows\|macos> [--out DIR] [--runtime]` | `docker build --target artifact` の後、`docker create`・`docker cp`・`docker rm` で取り出す (`--output type=local` は snap 版 Docker で `lchownat` が失敗するため)。このスクリプトが付けたタグのイメージだけを消す (prune はしない)。既定の出力先は `docs/artifacts/cross/<os>/` (git 管理外) |
| `scripts/check-cross-artifacts.py` | 成果物の検査 (標準ライブラリだけの Python)。PE は machine 0x8664・コンソール・`VCRUNTIME`・`MSVCP`・`api-ms-win-crt-*` の import がないこと。Mach-O は fat の x86_64 + arm64 (または 1 つの 64 ビットのスライス) の実行ファイルで、arm64 のスライスにコード署名 (`LC_CODE_SIGNATURE`) があること |

- Rust のバージョンは `rust-toolchain.toml` の `channel` から読む (Dockerfile に書き写さない)。
- ツールチェーンのクレートは標準ライブラリだけを使う (外部のクレートがない) ので、依存だけを先にビルドする `cacher` の本来の役割はない。このため `cacher` は、取得に時間のかかる CRT / SDK と zig のキャッシュを担う。
- CI では、先頭コミットのメッセージに `ci-cross: windows,macos` を書いたときだけ動く ([10-testing.md](10-testing.md) §6.3、ADR-254)。

**ライセンス**

- xwin は Microsoft の Visual C++ CRT と Windows SDK を Microsoft のサーバーから取得し、Microsoft の条件の下で使う。cargo-xwin がライセンスへの同意を代行する (veil-proxy のイメージと同じ)。取得したファイルはビルドのキャッシュにあり、成果物 (`cirka.exe`) には含まれない。ただし `+crt-static` により、CRT のコードの一部が実行ファイルに静的に入る。再配布の条件は Microsoft の再頒布可能コードの規定に従う。
- cargo-zigbuild のイメージは macOS の SDK (MacOSX11.3.sdk) を同梱する。Apple の条件の下にあり、リンカがシステムライブラリのスタブを読むために使う。成果物には含まれない。
- CirkaLang はいずれも配布しない (Docker のイメージをレジストリに載せない。CI の成果物は `cirka`・`achc` の実行ファイルだけ)。

#### 3.2.3 コンパイラの移植 (ADR-253)

`cirka`・`achc` と使うクレートは `x86_64-pc-windows-msvc`・`x86_64-apple-darwin`・`aarch64-apple-darwin` でもビルドできる。Unix だけの部分は `cfg(unix)` / `cfg(windows)` で分け、Windows に `std` の代わりがあれば使い、なければ「このプラットフォームではまだ対応していない」と実行時に報告する (パニックしない)。Linux の動作は変えない。

| 機能 | Linux | macOS | Windows |
|------|-------|-------|---------|
| `check`・`fmt`・`lint`・`lsp`・REPL | 動く | 動く | 動く (LSP のクラッシュの印は `%LOCALAPPDATA%` の下、ファイルの権限ビットは使わない) |
| `run --interp` の出力・算術・データ型・文字列・ファイル (記述子) | 動く | 動く | 動く |
| インタプリタの C 関数呼び出し (`extern`) | x86-64 System V | x86-64 は動く。arm64 は報告 (BUG-0166) | 報告 |
| インタプリタのディレクトリ・作業ディレクトリ・ホスト名・子プロセス (`Std.Fs` の一部・`Std.Process`) | 動く | 動く (`EAGAIN`・ホスト名 (`gethostname`)・エラーの文 (`strerror_r`) は macOS の値。残りは BUG-0169) | 報告 (BUG-0165) |
| 乱数・環境変数 | `/dev/urandom`・`environ` | 同じ | システムの乱数 (`BCryptGenRandom`)・UTF-8 に直した環境変数 |
| `bindgen` (libclang の動的な読み込み) | 動く | `libclang.dylib` を探す | 報告 |
| ネイティブの実行ファイル (`run`・`build`) | 動く | ランタイムの移植後 (FEAT-0053) | ランタイムの移植後 (FEAT-0054) |

**標準ライブラリの場所** (遠隔ホストで、リポジトリの checkout から動かすとき)

- `cirka` は `CIRKA_LIB_DIR`、`achc` は `ACHC_LIB_DIR` で場所を指定できる。
- 指定がなければ、実行ファイルの隣の `../lib/cirkalang` (`../lib/cirka-base`)、ビルドしたときのソースの場所 (Docker でビルドした実行ファイルでは存在しない)、の順に探し、最後に、実行ファイルのディレクトリと現在のディレクトリのそれぞれの祖先を順にたどって `lib/cirkalang` (`lib/cirka-base`) を探す。
- `scripts/remote.sh` で同期した作業ディレクトリは checkout なので、その中 (例: `docs/artifacts/cross/windows/cirka.exe` に置いた実行ファイル、または作業ディレクトリでの起動) なら、環境変数なしで標準ライブラリが見つかる。

**モジュールのファイル名の大文字と小文字** (BUG-0179)

- macOS (APFS) と Windows (NTFS) のファイルシステムは、既定で大文字と小文字を区別しない。両フロントエンドはモジュールのファイルを
  大文字と小文字まで完全に一致する名前でだけ探す (`read_dir` の一覧と比べる) ので、`prelude.hs` や `linalg.cirka` が隣にあっても
  `Prelude`・`Linalg` を隠さない。Linux の CI では起きないので、`cirka_diagnostics::exact_case::FoldCaseFs` で模して試験する。

### 3.3 手順 (`scripts/remote.sh`、FEAT-0052)

```
scripts/remote.sh [--dry-run] <mac|win> check              # 接続・ツールの版・作業ディレクトリの空き (何も変えない)
scripts/remote.sh [--dry-run] <mac|win> sync               # git 管理下のファイルだけを作業ディレクトリへ同期
scripts/remote.sh [--dry-run] <mac|win> build [cargo の引数]  # 遠隔で cargo build (既定は --workspace)
scripts/remote.sh [--dry-run] <mac|win> run <コマンド...>    # 作業ディレクトリの中でコマンドを実行
scripts/remote.sh [--dry-run] <mac|win> fetch              # ログ・画像を docs/artifacts/remote/<mac|win>/ に回収 (_remote/in/ は除く)
scripts/remote.sh [--dry-run] <mac|win> put <ファイル...>   # ローカルのファイルを作業ディレクトリの _remote/in/ へ送る
```

- ホスト側 (`~/.ssh/config` の別名と鍵があるところ) で実行する。コンテナ内からではない。bash で書かれ、`set -euo pipefail` で動く。
- 接続先と作業ディレクトリは `scripts/env.sh` を通して `.env` の `CIRKA_REMOTE_*` から読む。すでに環境にある値が優先される。
  テスト用に `CIRKA_ENV_FILE=<ファイル>` で `.env` の代わりに読むファイルを指せる (`.env.sample` に書いてある)。
  指したファイルが無ければエラーにする。
- 選んだ側の `HOST` か `WORKDIR` が空なら、`skip: CIRKA_REMOTE_MAC_HOST is empty` のように 1 行だけ出して終了コード 0 で終わる (何も呼ばない)。
- エラーの文言に変数の値は出さない (側の名前と変数名だけ)。`--dry-run` は ssh・rsync・scp の各コマンドを実行せずに表示する
  (端末への表示なので値が出る。CI のテストは偽の値を使う)。
- 終了コードは、成功・スキップが 0、スクリプト自身の検査 (ガード・一覧・引数) の失敗が 1、使い方の誤りが 2。
  それ以外は ssh・rsync・scp の終了コード (接続できないときの 255 など) か、`run`・`build` で実行した遠隔のコマンドのものがそのまま出る。
- `ssh` と `scp` は `-o BatchMode=yes -o ConnectTimeout=15 -o ServerAliveInterval=30` で呼ぶ (パスフレーズの入力で止まらない。鍵は ssh-agent か鍵なしで使えること。長い待ちで接続が切れにくい)。

#### 作業ディレクトリ (`WORKDIR`) の規則

- 形は `~/<dir>[/<dir>...]` (または先頭の `~/` なしの相対パス)。**遠隔のホームからの相対パス**で、ssh・scp はホームで始まるので、`~/` を外してそのまま使う。
  `~` はこちらで展開しない。
- 次は拒否する (終了コード 1、何も呼ばない): 空 (これはスキップ)・`/`・`~`・`~/`、絶対パス (ホームの外)、`~user/`、
  `.` と `..` の要素、空の要素 (`//`)、`-` で始まる要素、ホーム直下の隠しディレクトリ (`~/.ssh` など)、
  英数字・`.`・`_`・`-`・`/` 以外の文字 (空白・改行・引用符・`$`・バッククォート・`;`・`&`・`|`・`*`・`\`・ドライブ文字の `:` など)。
- 遠隔のパスは `WORKDIR` + 固定の相対名 (`_remote/`、`cirka-sync.tar`、`cirka-fetch.tar`) だけで作る。macOS の遠隔のコマンドの引数は `'...'` で囲む。
  Windows の引数は、英数字と `. _ / : = , + @ \ -` だけを、引用符を付けずにそのまま渡し、空の引数と、それ以外の文字を含む引数 (空白・タブ・引用符・`$`・バッククォート・`% ! ^ & | < > ( ) ;`・非 ASCII など) は拒否する (終了コード 1、何も送らない)。
  Windows の行は `cmd /c "<行>"` で、sshd の既定のシェルが **cmd.exe でも PowerShell でも同じ意味になる**ように作る (ADR-240)。PowerShell は外側の `"..."` の中で `$名前` と `$(...)` を展開し、
  バッククォートをエスケープに使い、中の `"` で文字列を閉じ、Unicode の引用符 (U+2018〜U+201E) も引用符として扱う。外側の cmd.exe は `"` のたびに引用の状態が反転するので、引用した引数の中の `& | < > ( )` が外側で効く。
  だから行には外側の対のほかに `"` を置かず、`$`・バッククォート・非 ASCII を入れない。空白を含む引数が要るときは、コマンドを `.cmd` ファイルにしてリポジトリに置き、それを `run` する。
- 削除は、作業ディレクトリの中の固定の名前 (Windows の同期の `cirka-sync.tar`) だけ。計算したパスに `rm -rf` しない。
  ホスト名 (`HOST`) も、`-` で始まるものや英数字・`.`・`_`・`@`・`-` 以外を含むものは拒否する。

#### 同期 (`sync`)

- 送るのは `git ls-files -z` の一覧だけ。`.env`・`target/`・`_build/`・`docs/artifacts/` は送らない。一覧に `.env` (`.env.*` のうち `.env.sample` 以外) があれば、拒否して何も呼ばない。
  作業ツリーで消してあってまだコミットしていないファイルは送らない。内容は作業ツリーの現在のもの (未コミットの変更を含む)。
- macOS: 先に ssh で作業ディレクトリを作り (`mkdir -p`)、`rsync -a --files-from=- --from0 ./ <host>:<WORKDIR>/` で送る。
- Windows: 一覧から tar をこちらで作り (`tar --null --no-recursion -T - -cf`)、`scp` で作業ディレクトリへ送り、遠隔で `tar -xf` で展開して tar を `del` する。
- **古いファイルは消さない** (ADR-240)。`rsync --delete` は `--files-from` と組み合わせると余分なファイルを消さず、tar の展開も上書きだけなので、
  git から消えたファイルは遠隔に残る。消えたファイルが問題になるとき (テストの探索で拾われるなど) は、利用者が遠隔の作業ディレクトリを手で消してから `sync` し直す。

#### 実行・ビルド・回収

- 遠隔のコマンドは、macOS では `ssh <host> sh -s` の標準入力へ送る短いスクリプトで、Windows では `ssh <host> cmd /c "..."` の 1 行で実行する。
  Windows の OpenSSH の既定のシェルは cmd.exe のことも PowerShell のこともある (実機は PowerShell 7。2026-12-24 に確かめた)。`check` はレジストリの `DefaultShell` を表示する (空なら cmd.exe)。
  行はどちらのシェルでも同じ意味になるように作る (上の引数の規則。`tests/remote_script.rs` が、すべての Windows のコマンドの行に、外側以外の `"`・`$`・バッククォート・非 ASCII がないことを検査する)。
  cmd.exe 自身のメッセージは、ホストのコードページ (日本語の Windows では CP932) で返る。ssh 越しにはコンソールがなく `chcp` は効かないので、スクリプトと `fetch` はバイト列をそのまま通す。
  実行の前に `~/.cargo/bin` (Windows は `%USERPROFILE%\.cargo\bin`) と、macOS では Homebrew の `bin` を `PATH` に足す。
- `build` と `run` は、出力を作業ディレクトリの `_remote/<build|run>-<時刻>.log` に残しながら端末にも出す。終了コードは実行したコマンドのものになる
  (Windows では成功か失敗かだけ)。Windows の `build`・`run` は、コマンドが終わってからログを端末に出す (途中は何も出ない)。`run` は引数をそのまま単語として渡す (シェルの構文は使えない。必要なら `sh -c '...'` を引数にする)。
- `fetch` は `_remote/` の中身を `docs/artifacts/remote/<mac|win>/` にコピーする。`_remote/` の直下の `in/` (`put` の入力)・`rustup/`・`cargo/` (下の Rust の状態。数百 MB) は戻さない。
  macOS は `rsync -rt --exclude=/in/ --exclude=/rustup/ --exclude=/cargo/` で、遠隔のシンボリックリンクは持ち込まない。
  Windows は作業ディレクトリの直下 (`_remote/` の中ではない。中に作ると tar が自分自身を含む) に `cirka-fetch.tar` を `tar -cf cirka-fetch.tar -C _remote --exclude=./in --exclude=./rustup --exclude=./cargo .` で作り、`scp` で受け、遠隔の tar を消す (消せなければ標準エラーに警告)。
  メンバーは `./<名前>` なので `--exclude=./in` は先頭から照合される (bsdtar は、パターンをメンバー名の先頭から、`/` の境まで照合する。`./in/...` は除かれ、`./input` や `./a/in` は残る)。
  こちらでは展開の前に `tar -tvf` で調べ、通常のファイルとディレクトリだけで、相対パスで `..` を含まないときに限り展開して `cp -R` する (それ以外は終了コード 1)。
  遠隔の書き込みは `<WORKDIR>` の直下の tar と `_remote` の中だけ、こちらの書き込みは `docs/artifacts/remote/<mac|win>/` の中だけ。失敗は終了コード 1 (`fetch` は ssh・scp の状態を通さない)。遠隔のホストは利用者自身のものだが、tar の中身は検査してから使う。
- **ホストで起きることはすべて作業ディレクトリの中に収める。ツールチェーンと cargo のキャッシュも含む** (ADR-240)。
  `rust-toolchain.toml` が版を固定していると、rustup のプロキシ (`cargo` など) は、その版がなければ最初の使用で自動的にインストールする
  (ホストの既定が `stable` で同じ版でも、名前が違えば別に入れる)。環境変数なしだと、これが利用者の rustup のホームに入る。2026-12-24 の実機で `win run cargo --version` がこれを起こし、主セッションが消して確かめた (作業ディレクトリの外を変えてはならない規則への違反)。
  そこで `build` と `run` は、最初に `RUSTUP_HOME=<WORKDIR>/_remote/rustup` と `CARGO_HOME=<WORKDIR>/_remote/cargo` を設定する (macOS はスクリプトの中で `export`、Windows は `set NAME=値&&`。Windows の値はホーム (`%USERPROFILE%`) と検査済みの WORKDIR だけから作る)。
  ただし、環境変数を変えると rustup のプロキシ (`~/.cargo/bin` の `cargo.exe` など) は `error: rustup is not installed at '<WORKDIR>\_remote\cargo'` で動かなくなる (2026-12-24 の実機。プロキシは `CARGO_HOME` が自分のインストール先と違うと拒否する)。
  そこで **プロキシを使わず、ツールチェーン自身の `bin` を `PATH` の先頭に置く**: `<WORKDIR>/_remote/rustup/toolchains/<channel>-<ホストの triple>/bin` (続けて `~/.cargo/bin` (`rustup` 自身のため) と元の `PATH`)。
  `<channel>` はこちらの `rust-toolchain.toml` の `channel = "..."` から読み、`[0-9A-Za-z._-]+` (先頭は `-` と `.` 以外) だけを受け付ける (それ以外は終了コード 1、何も送らない)。
  triple は、macOS が遠隔の `uname -m` (`arm64` は aarch64-apple-darwin、`x86_64` は x86_64-apple-darwin)、Windows は x86_64-pc-windows-msvc 固定 (ARM64 の Windows は未対応)。
  `build` と、Rust のツール (`cargo`・`rustc`・`rustdoc`・`rustfmt`・`rustup`・`cargo-*`) を実行する `run` は、そのツールチェーンの `cargo` が無いときだけ、引数なしの `rustup toolchain install` (rustup 1.28 以降が必要。固定された版を入れる) を利用者のコマンドの前に実行する。
  2 回目からはネットワークに触れない。初回は `toolchain: installing the pinned toolchain under _remote/rustup (first time only)` を出す (macOS ではログにも入る)。
  **初回のビルドは固定された版を `_remote/rustup` にダウンロードする (数百 MB)**。それ以外の `run` (`uname` や `ver` など) は何も入れない。
  `build` と `run` は `RUSTUP_AUTO_INSTALL=0` も設定し、迷い込んだプロキシが何かをインストールしないようにする。
  `rustup self ...` と `rustup default ...` は実行せず、利用者の `~/.rustup` と `~/.cargo` は (`rustup` を呼ぶほかは) 触らない。
  `check` はホームで動き、ツールチェーンのファイルが効かないので、`RUSTUP_AUTO_INSTALL=0` を設定して、何もインストールできないようにする (`RUSTUP_HOME` は設定しない)。
  実機で確かめるには、ホスト自身の rustup のホームの `toolchains` ディレクトリの一覧を、実行の前後に読むだけ (`dir` や `ls`) で比べる。
- `check` の Windows の空きは、`dir` の出力が言語に依存するので PowerShell の `(Get-Item .).PSDrive.Free` (バイト数) で出す。作業ディレクトリのあるドライブ (まだ無ければホームのドライブ)。
  cmd.exe の `if ... else (...) & ...` は `else` の後ろがすべて else の枝に入るので、`if` 全体を `(...)` で囲み、後続の `echo` と PowerShell が必ず動くようにする。
- `put <ファイル...>`: ローカルの通常のファイル (シンボリックリンクと `.env`・`.env.*` は不可) を、基本名だけで `_remote/in/` へ送る (無ければ作る)。
  基本名は英数字・`.`・`_`・`-` だけで、`-` で始まらず、`.` で終わらず、重複しない。Windows のデバイス名 (`CON`・`PRN`・`AUX`・`NUL`・`COM1`〜`COM9`・`LPT1`〜`LPT9`、大文字小文字を問わず、拡張子つきも) は、どちらの側にも送れるように拒否する。ほかの場所には書かない。追跡されないクロスビルドのバイナリ (`docs/artifacts/cross/<os>/`) を送るために使う。
  macOS は `rsync -tp` (実行権限を保つ)、Windows は `scp`。相対パスは `./` を付けて渡す (`host:path` と読まれない)。

#### テスト

`tests/remote_script.rs` (`misc` の区画)。本物の `.env` は読まず、どこにも接続しない。一時的な git リポジトリ (追跡されるファイル・無視される `.env` と `target/`) に、
偽の `ssh`・`rsync`・`scp` (引数と標準入力を記録する) を `PATH` の先頭に置き、偽の環境ファイル (`CIRKA_ENV_FILE`) で `remote.sh` を実行する (ADR-241)。
ガードは `remote.sh` を `source` して関数を直接呼び、1 つずつ検査する。

### 3.4 GUI の検証方法

| 方法 | 内容 | 注意 |
|------|------|------|
| オフスクリーン描画 | 画像に描画して回収し、参照画像と比較 | ssh 経由でも確実。表示装置がなくても検証できる |
| ウィンドウの起動確認 | ウィンドウを開いて N フレーム描画して終了し、検証レイヤーのログを確認 | macOS: ログイン中のユーザーのセッションが必要。画面収録の権限がないとスクリーンショットは取れない。Windows: ssh から起動したプロセスは対話セッションに表示されないため、タスクスケジューラ (`schtasks` の対話実行) などで対話セッションに起動する |

結果 (ログ・画像) は `docs/artifacts/remote/` に置き (git 管理外)、結論だけをチケットに記録する。

## 4. チケット

| チケット | 内容 |
|----------|------|
| FEAT-0251 | Vulkan compute サンプル (Docker / lavapipe) — v0.0.6 の必須範囲 |
| FEAT-0052 | 遠隔検証スクリプト (`scripts/remote.sh`) |
| FEAT-0053 / FEAT-0054 | macOS / Windows ターゲットへの移植 |
| FEAT-0290 | 遠隔環境での GUI サンプル (ウィンドウ + 三角形描画) |
