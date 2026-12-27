# 20. URL と HTTP/1.1 のクライアント (Phase 4 P4-3a)

FEAT-0333 の設計。`Std.Net` の TCP の上に、URL の解析 (`Std.Net.Url`) と HTTP/1.1 のクライアント (`Std.Net.Http`) を CirkaLang の v2 で書く。
Phase 5 の Web ブラウザが使う土台である。TLS (`https`) は FEAT-0334 (P4-3b) で足す。この文書の §9 は、その単位が実装する流れの境界を決める。
決めたこと: ADR-374 (URL)、ADR-375 (メッセージの解析・上限・誤り)、ADR-376 (リダイレクトと接続)、ADR-377 (流れの境界と TLS)。

## 1. 構成と前提

| モジュール | ファイル | 内容 |
|---|---|---|
| `Std.Net.Url` | `lib/cirkalang/std/Std/Net/Url.cirka` | 純粋。URL の解析・印字・符号化・正規化・相対参照の解決 |
| `Std.Net.Conn` | `lib/cirkalang/std/Std/Net/Conn.cirka` | 流れの境界 `Conn` と `Dialer` (§9)。平文の TCP の実装を持つ |
| `Std.Net.Http` | `lib/cirkalang/std/Std/Net/Http.cirka` | 要求の組み立て・応答の解析・リダイレクト |

- `Std.Net` (`Std/Net.cirka`) の既存の API は変えない (足すのは `sendSomeTimeout` だけ、§6.2)。`Std/Net/` の下のモジュールは `Std.Net.Url` のように、標準ライブラリの根 (`lib/cirkalang/std`) からのパスで見つかる (登録の表はない)。
- バイト列は `String` である。`String` は UTF-8 とは限らないバイト列 (`Bytes`) で、`recv` も `sendAll` も `String` を扱う。本体 (body) も `String` で持ち、別のバイト列の型は作らない。
- 非同期は `Std.Net` と同じ継続渡しである。`TcpStream` は線形な値で、操作は継続 `k` を 1 回だけ呼ぶ。サーバとクライアントは 1 つのプログラムの 1 つのイベントループ (`runLoop`) の上で動かせる。
- 能力: ネットワークに触れる関数は `erased net : Cap Network` を、時間切れの全体の期限 (§6) を測る関数は `erased clk : Cap Clock` を受け取る。`Std.Net.Url` は能力を要らない。
- すべての失敗は誤りの値 (`Result`) で返す。`panic`・範囲外の添字・整数のあふれで止まらない (長さは §6 の上限で先に切り、数は 18 桁を超えたら桁で止める)。

## 2. URL (`Std.Net.Url`、ADR-374)

### 2.1 型

```
data Host { HostName String; HostV4 String; HostV6 String; }
data Url { MkUrl (Maybe String) (Maybe String) (Maybe Host) (Maybe Int) String (Maybe String) (Maybe String); }
--         scheme   userinfo      host          port        path   query         fragment
```

- `Url` は URI 参照 (RFC 3986 の `URI-reference`) である。絶対 URI では scheme と host が `Just`、相対参照ではそれぞれ `Nothing` のことがある。
- 各成分は **符号化されたままの文字列** で持つ (パーセント符号を復号しない)。復号は利用者が `decode` で行う。復号すると `/` と `%2F` が区別できなくなるため。
- `HostV6` は角括弧を含まない文字列 (`::1`)。印字で `[` `]` を付ける。`HostV4` は `a.b.c.d`。
- path は空文字列のことがある (`http://a` の path は空)。`query`・`fragment` は `?` `#` を含まず、`?` だけの URL は `Just ""` と区別される。

### 2.2 関数

```
parse      : String -> Result UrlError Url            -- URI (scheme が要る)。なければ MissingScheme
parseRef   : String -> Result UrlError Url            -- URI 参照 (scheme は省ける)
toString   : Url -> String                            -- 成分から RFC 3986 §5.3 で組み立てる
resolve    : Url -> Url -> Result UrlError Url        -- resolve base ref (§5.2.2。strict)
normalize  : Url -> Url
decode     : String -> Result UrlError String
encode     : (Int -> Bool) -> String -> String        -- 符号化しない文字の述語
encodeComponent / encodeSegment / encodeQuery : String -> String   -- encode に決まった述語を渡したもの
defaultPort : String -> Maybe Int                     -- "http" は 80、"https" は 443
effectivePort : Url -> Maybe Int                      -- port があればそれ、なければ scheme の既定
```

誤り `UrlError` は位置 (バイトの添字) を持つ値で、`Show` と `Eq` がある: `MissingScheme`・`BadScheme Int`・`BadChar Int`・`BadPercent Int`・`BadPort Int`・`BadIPv6 Int`・`BadHost Int`・`NonAsciiHost`・`BaseNotAbsolute`。

### 2.3 解析 (RFC 3986 の文法どおり)

- 入力は **ASCII の可視文字だけ** を受け付ける。0x00–0x20、0x7F、0x80 以上は `BadChar i` (CR・LF・空白・制御文字は URL に入れない。§4 の要求の検査の 1 層目)。空白を勝手に符号化する、ブラウザの URL (WHATWG) のような寛容さは持たない。必要な利用者は先に `encode` を呼ぶ。
- scheme は `ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )`。解析は大文字小文字を保つ。`normalize` が小文字にする。
- authority は `[ userinfo "@" ] host [ ":" port ]`。userinfo は最後の `@` までで、`unreserved / pct-encoded / sub-delims / ":"` だけを許す。
- host:
  - `[` で始まれば IPv6 のリテラルで、`]` までを検査する (16 進 1〜4 桁の群・`::` は 1 回だけ・末尾の IPv4 形式・全体で 128 ビット)。ゾーン ID (`%25eth0`) と IPvFuture は `BadIPv6` で拒む。
  - 文法の `dec-octet` (先頭の 0 なし、0〜255) 4 個を `.` でつないだものは `HostV4`。それ以外 (`01.2.3.4` を含む) の `unreserved / pct-encoded / sub-delims` の並びは `HostName` (RFC の文法どおり。ブラウザのように 8 進・16 進の数として読み替えない)。
  - 空の host は `file:///` のように許す (`HostName ""`)。`Http` が使うときに誤りにする。
- **非 ASCII の host (IDNA) は扱わない。** `BadChar` ではなく `NonAsciiHost` で拒む。呼ぶ側が自分で A ラベル (punycode) にしてから渡す。変換は Phase 5 の課題 (§11)。path・query への非 ASCII も自動で符号化せず `BadChar` にする。
- port は 10 進数字だけ。値は 0〜65535 で、超えるか数字以外があれば `BadPort`。`:` の後が空なら port なし (`Nothing`) とする。数字は 18 桁を超えたら桁の数だけで `BadPort` にする (あふれを避ける)。
- `%` の後に 16 進 2 桁がなければ、どの成分でも `BadPercent i`。`decode` も同じ。復号した結果は UTF-8 とは限らない。
- path は、authority があれば空か `/` で始まる (`http://a:80b` の `b` は port の誤りで `BadPort`)。authority がなければ `//` で始まれない (`//` は authority の始まりになる)。scheme も authority もない相対参照の最初の segment は、`:` を含められない (`a:b` は scheme と読む)。
- 各成分の文字集合は §3.3 の `pchar`・query・fragment の規則に従う (`[` `]` は query に入れられない)。

### 2.4 印字と正規化

- `toString` は RFC 3986 §5.3 で組み立てる。ただし **authority がなく path が `//` で始まる値は、path の前に `/.` を付けて印字する** (`/.//x`)。付けないと `a://x` となり、`//x` が authority として読み戻される。`resolve` (`a:/b` に `/.//x` を解決すると path `//x`) と `normalize` はこの値を作れるので、印字が必要になる。
- 性質を 2 つに分ける:
  1. **`parse` が作った値 `u` について**、`toString` は **空の port (`a:`) と先頭に 0 のある port (`a:080`)** を除いて入力の文字列に戻り (port は 10 進の正規形で印字する)、`parse (toString u) == u`。
  2. **`parse`・`resolve`・`normalize` のどれかが作った値 `u` について**、`parse (toString u) ≈ u`。`≈` は「`canon` した値が等しい」で、`canon` は「host がなく path が `/.//` で始まるとき、先頭の `/.` を取る」だけである。`/.` を付けた印字は読み戻すと path が `/.//x` の別の値になるが、`canon` すると `//x` で同じになる。
  この 2 つを性質のテストにする (`/.//x` を含む)。
- `normalize` は RFC 3986 §6.2.2 と §6.2.3 を、**この順序で** 行う:
  1. `unreserved` のパーセント符号化を戻す (`%41` は `A`、`%2E%2E` は `..`、`%7e` は `~`)。残るパーセント符号の 16 進は大文字にする。
  2. scheme と reg-name・IPv6 の 16 進を小文字にする (host は 1 の後なので、`%41` が戻した `A` も小文字になる)。復号した名前が IPv4 (4 つの `dec-octet`) なら `HostV4` にする (`%31.2.3.4` は `HostV4 "1.2.3.4"`。`HostName` のままだと、印字して読み戻したときに `HostV4` になって性質 2 が破れる)。
  3. dot segment を消す (§5.2.4)。1 の後なので、`/a/b/%2E%2E/c` は `/a/c` になる (符号化された `..` も dot segment として扱う。`resolve` は復号しないので、`resolve` が作った `%2E%2E` は、後で `normalize` するまで dot segment ではない)。**ただし、scheme も authority もなく、path が `/` で始まらない相対参照 (`../g`・`./a:b`・`a/../../g`) には、この手順をしない。** §5.2.4 の手順は先頭の `../` を捨てるので、`../g` が `g` になって別の場所を指す。基になる URL がなければ dot segment の意味が決まらないので、相対参照はそのまま残す (`./a:b` もそのままなので、`a:b` と読み戻されて scheme になることもない)。
  4. `http`・`https` の既定の port を省き、authority があって path が空なら `/` にする。
  この規則で、**どの参照 `r` についても `normalize (resolve base (normalize r)) == normalize (resolve base r)`** が成り立つ (`resolve` が dot segment を消し、`normalize` の 1 の復号は `resolve` の前でも後でも同じ結果になる)。外側の `normalize` が要る例: `//g:80` は、scheme のない参照なので `normalize` の 4 (scheme に依存する既定の port と空の path) が働かず、`resolve` の後 (`http://g:80`) に初めて働く (`http://g/`)。外側の `normalize` を付けなければ、`resolve base (normalize r)` は `http://g:80` で、`normalize (resolve base r)` は `http://g/` になって等しくない。
  同じ理由で、authority がなく path が `//` で始まる値は、path に `/.` を付けて印字される (上)。
  query・fragment は触らない。テスト: `%41`・`%2E%2E`・`%2e`・`a:/.//x`、`normalize` が `../g`・`./a:b`・`a/../../g` を変えないこと、`normalize (resolve base (normalize r)) == normalize (resolve base r)` (§5.4 の例の `r` すべてと `x/%2E%2E/y`・`//g:80`・`//%31.2.3.4`)。

### 2.5 相対参照の解決

`resolve base ref` は §5.2.2 の厳密な形で、§5.2.3 の merge と §5.2.4 の remove_dot_segments を使う。`base` に scheme がなければ `BaseNotAbsolute`。
`ref` に scheme があれば `ref` の dot segment を消すだけ。RFC 3986 §5.4 の標準的な例 (normal 24 個・abnormal 8 個、base `http://a/b/c/d;p?q`) をそのままテストにする。
`..` が根を越えるときは根で止める (`../../../g` は `/g`)。これは abnormal の例の 1 つである。

## 3. HTTP/1.1 のクライアントの API (`Std.Net.Http`)

### 3.1 型

```
data Header   { MkHeader String String; }                 -- 名前, 値
data Request  { MkRequest String Url (List Header) String; } -- メソッド, URL, ヘッダ, 本体
data Response { MkResponse Int String (List Header) String (List Header) Url Int; }
--                         状態  理由   ヘッダ         本体   トレーラ       最後の URL  辿った回数
```

- **ヘッダは順序のある `List Header`** で、同じ名前が複数あってよい。名前の比較は ASCII の大文字小文字を区別しない。送るときは書いたとおりの名前と順序で出す。
  - `headerGet name hs : Maybe String` (最初のもの)、`headerGetAll name hs : List String`、`headerSet`・`headerAdd`・`headerRemove` (名前は大文字小文字を区別しない)。
  - 複数の行を `, ` でつなぐ処理は `Set-Cookie` を壊すので、`headerGet` は最初の 1 つだけ返し、つなぐのは利用者に任せる。
- `Response` の読み出しは関数で行う (`respStatus`・`respReason`・`respHeaders`・`respBody`・`respTrailers`・`respUrl` (最後の URL)・`respHops`)。トレーラ (§5.4) は `headers` に混ぜない (RFC 9110 §6.5.1: 受け手が安全と知らないトレーラをヘッダへ併合してはならない)。
- メソッドは `String` (トークン) で、`getRequest url`・`headRequest url`・`postRequest url body`・`request method url` の補助を持つ。`withHeader name value req`・`withBody body req` で足す。
- 設定 `Options` は `defaultOptions` に `withMaxBody`・`withIdleMs` のように 1 項目ずつ変える関数で変える (位置引数の構築子を直接使わせない)。項目は §6・§7・§9 にある。

### 3.2 関数

```
send  : (erased net : Cap Network, erased clk : Cap Clock, Options, Request, lin k : Result HttpError Response -> IO ()) -> IO ()
fetch : (同じ引数)                          -- send を、リダイレクトを回数を限って辿りながら繰り返す
get   : (erased net, erased clk, String, lin k : Result HttpError Response -> IO ()) -> IO ()   -- URL を解析して fetch (既定の設定・平文だけ)
```

- `send` は 1 回の往復で、3xx もそのまま返す。`fetch` は §7 に従って辿る。
- 継続 `k` は、成功でも失敗でも **ちょうど 1 回** 呼ばれる。ソケットは `k` の前に閉じる。
- **本体は全部読んでから返す** (`String` 1 つ)。上限は §6。

### 3.3 あとからストリーミングを足す形

内部の読み手を最初から「頭 (head) を読む」と「本体を 1 かたまりずつ読む」に分けておく。

```
private data Reader { Conn と、受け取って解析していないバイト (buf) }   -- 接続の状態
private data Body   { UntilClose; Remaining Int; Chunks ChunkState; Done }  -- 本体の読み出しの状態
readHead : Reader -> ... -> (Head, Body, Reader)
readBody : Reader -> Body -> ... -> (Maybe String, Body, Reader)          -- 次のかたまり
```

`fetch` はこの 2 つの上の、上限つきの繰り返しにすぎない。ストリーミングの API (`open` が頭と読み手を返し、`next` がかたまりを返す) は、この 2 つを公開して足す。HTTP の部分の書き直しは要らない。
本体を `String` の連結で作ると `O(n²)` になるので、かたまりを逆順のリストに集め、最後に `Data.String.concat` で 1 回だけ連結する。頭の解析は `maxHeaderBytes` までの小さなバッファだけを走査する。

## 4. 要求の組み立てと検査 (ADR-375)

送る前に、次を検査する。1 つでも破れば何も送らず `Err (BadRequest 理由)` を返す。

| 対象 | 規則 |
|---|---|
| メソッド | RFC 9110 の `token` (`tchar` が 1 文字以上)。空・空白・CR・LF は誤り |
| ヘッダの名前 | `token`。**CR・LF・`:`・空白・NUL を含めば誤り** (`tchar` でない文字はすべて誤り) |
| ヘッダの値 | **CR・LF・NUL とそのほかの制御文字 (HTAB を除く 0x00–0x1F、0x7F) を含めば誤り**。前後の SP・HTAB は取り除いて送る |
| URL | host があること (`NoHost`)。scheme が `http` か `https` (`UnsupportedScheme`)。送る **request-target** (`path?query`) と **Host の値** の文字を、`Url` の値を直接 `MkUrl` で作った場合に備えて、組み立て時にもう一度検査する (CR・LF・空白・制御文字・非 ASCII があれば誤り)。`parse` が通した URL では必ず通る。userinfo は送らない。fragment は送らない |
| 枠組みと接続のヘッダ | 利用者が次のヘッダを書けば誤り (枠組みと接続はクライアントが決める): `Content-Length`・`Transfer-Encoding`・**`Connection`・`Upgrade`・`Expect`・`TE`・`Trailer`・`Keep-Alive`・`Proxy-Connection`**。`Connection: keep-alive` は、送る `Connection: close` と食い違う |
| `Host` | 利用者が書いた `Host` は 1 つまで。**2 つ以上は誤り** |
| メソッド | **`CONNECT` は誤り** (2xx の応答の枠組みが別の規則になる)。そのほかの `token` は通す |
| host の名前 | `HostName` の host は、**末尾の `.` を 1 つ取った後の** 最後のラベルが **数字だけ** (`01.2.3.4`・`2130706433`・`127.1`・`127.1.`)、同じく最後のラベルが **`0x` か `0X` で始まる** (`0x7f.1`)、**`%` を含む**、**空** のものを誤りにする (`BadRequest "host"`)。`getaddrinfo` は数字だけの最後のラベルを 8 進・10 進・16 進の IPv4 と読み替えるので、URL の解析 (§2.3) の「読み替えない」が接続のところで破れる。`%` を含む名前は、符号化されたまま DNS と `Host` に届く。`HostV4` は、4 つの `dec-octet` でなければ (`MkUrl` で作った `0x7f.1`・`01.2.3.4`) 同じく誤りにする。`HostV6` は 16 進・`:`・`.` だけを通す。リダイレクトの `Location` の host にも同じ検査をかける |

- 検査を `Url.parse` だけに任せない理由: `Url` の構築子が公開されており、`Location` の値はサーバが決める (敵対的な入力) ので、送る直前の 1 か所で検査すれば、要求の分割 (request splitting) の道が構造的にふさがる。
- クライアントが足すヘッダ: `Host` (host と、既定でない port のとき `:port`。IPv6 は `[::1]:8080`)、`Connection: close`、`User-Agent` (利用者が書かなければ `cirkalang-http/0.1`)。`Host` を利用者が書いていればそれを使う (リダイレクトでは使わない、§7)。
- 本体: 空でなければ、あるいはメソッドが `POST`・`PUT`・`PATCH` なら `Content-Length: n` を付けて本体をそのまま送る。要求ではチャンクを使わない。
- `Accept-Encoding` は送らない。`Content-Encoding` のついた応答は **復号せずそのまま** 返す (圧縮の復号は範囲の外)。
- 要求の頭は 1 つの `String` に組み立てて本体と合わせ、`sendAllTimeout` で送る。

## 5. 応答の解析とメッセージの区切り (RFC 9112、ADR-375)

### 5.1 状態行と頭

- 行の終わりは **CRLF だけ** (裸の LF は `BadStatusLine`・`BadHeader`)。RFC 9112 §2.2 は受け手が裸の LF を受け付けてよいとするが、要求の密輸 (smuggling) の入口なので受け付けない。
- 状態行は `HTTP/1.0` か `HTTP/1.1`、SP、3 桁の数字 (100〜599)、(SP と理由)。それ以外は `BadStatusLine`。理由は空でもよい (`HTTP/1.1 200` + CRLF は理由が空)。
- 1xx の中間の応答 (`100 Continue` など) は読み飛ばして次の状態行を読む (8 個まで。超えれば `BadStatusLine`)。**`101` は `BadStatusLine`** (Upgrade は扱わない)。
- ヘッダの行は `名前 ":" OWS 値 OWS`。名前は `token` で、**`:` の前に空白があれば `BadHeader`**。行頭が SP・HTAB の行 (obs-fold) は `BadHeader`。値は NUL・CR を含めば `BadHeader`。頭は空行で終わる。

### 5.2 本体の長さの決め方 (RFC 9112 §6.3 の順序)

1. 要求が `HEAD` の応答、`1xx`・`204`・`304` の応答は、ヘッダが何を言っても **本体なし**。
2. **`Transfer-Encoding` があるとき:**
   - `Content-Length` もあれば **誤り (`BadFraming`)**。値が `chunked` でも `identity` でも同じ。RFC 9112 §6.1 は「誤りか、接続を閉じる」とするが、密輸の防止のため一律に誤りにする。
   - 値 (複数の行・`,` 区切りを合わせたもの) の最後で唯一の符号化が `chunked` でなければ (`gzip, chunked`・`gzip`・`chunked, identity`) 誤り (`BadFraming "transfer coding"`)。`HTTP/1.0` の応答に `Transfer-Encoding` があれば誤り。
   - 本体は §5.3 のチャンク。
3. **`Content-Length` があるとき:**
   - 同じ名前の行すべてと、1 行の中の `,` 区切りのすべての値が `1*DIGIT` (符号・空白・16 進・小数なし) で、**すべて同じ数値でなければ誤り** (`5, 5` は 5 とみなし、`5, 6` と、2 行の `5` と `6` は誤り)。
   - 数が `maxBody` を超えるか 18 桁を超えれば、**本体を読まずに** `BodyTooLarge`。
   - その数のバイトを読む。数に足りないうちに流れが終われば `Truncated`。数より多く届いたバイトは捨てる (接続は 1 回で閉じる、§8)。
4. どれもなければ **接続の終わりまで** 読む (close-delimited)。終わりは §9 の規則で「正しい終わり」でなければならない (TLS では `close_notify` が要る)。`maxBody` を超えれば `BodyTooLarge`。

### 5.3 チャンク

`chunk = size [ ";" 拡張 ] CRLF データ CRLF` の繰り返しの後に、`0 [拡張] CRLF`・トレーラ・空行が来る。

- `size` は 16 進で、**先頭の 0 を除いて 15 桁まで** (大文字小文字どちらも)。0 桁、先頭の 0 を除いて 15 桁を超えるもの、16 進でない文字は `BadChunk`。16 桁の `7FFFFFFFFFFFFFFF` は符号つき 64 ビットの `Int` に収まるが、`8000000000000000` 以上は負になって上限の検査をすり抜けるので、桁数で先に拒む (15 桁なら `Int` の最大より小さい)。
- 上限の比較は **足し算でなく引き算** で行う: 読んだ本体が `received` バイトのとき `size > maxBody - received` なら、データを読む前に `BodyTooLarge` (`received + size` を作らない。`maxBody` が 0 以上で `received <= maxBody` は不変)。
- 拡張 (`;` から行末まで) は **読み飛ばす** (中身は意味を読まないが、改行 (CR・LF) と制御文字 (HTAB を除く) があれば `BadChunk`。「行の終わりは CRLF だけ」を保つため)。行の長さは `maxLine` (§6) までで、超えれば `BadChunk`。サイズと `;` の間の SP・HTAB は許す。
- データの後は CRLF でなければ `BadChunk`。データの途中で流れが終われば `Truncated`。
- **枠組みのバイトの総量に上限を置く。** 各チャンクについて、チャンクの大きさの行 (拡張を含む)・データの後の CRLF・最後のチャンクの行の枠組みのバイト (トレーラは別の予算、§5.4) のうち **最初の 16 バイトは数えず、超えた分だけ** を予算に足す。予算の合計が `64 KiB + received` (`received` は受け取った本体のバイト数) を超えたら `BadChunk`。1〜4 バイトのチャンクを流すサーバ (枠組みは 5〜8 バイト) は、超過が 0 なので通る。上限がないと、1 バイトのチャンクごとに 8 KiB の拡張をつける相手に、`maxBody` が 16 MiB でも約 128 GiB を読まされ、約 1600 万個の断片を持たされる。この上限なら、拡張を長くつけたチャンクは、8 KiB の拡張なら 約 8 個で止まる。16 バイトまでの枠組みは数えないが、どのチャンクも本体を 1 バイト以上運ぶ (大きさ 0 は最後) ので、読む量は `maxBody` の 17 倍 + 64 KiB (約 270 MiB) までで、無限には読まされない。
- **小さな断片は、集めてからリストに入れる。** データの断片を「保留のリスト」に足し (1 回 `O(1)`)、合計が 4 KiB に達したら 1 回だけつないで 1 つの断片にしてリストに移す (リストの長さは `maxBody / 4 KiB` + 1 以下)。
- **受け取ったバイトは (buf, pos) の組で読み進め、コピーは受信のたびの 1 回に限る。** チャンクごとに残りを `sub` で切り出すと、1 バイトのチャンクの列 (64 KiB の受信に約 1 万個) で 2 乗になる。`pos` を進めるだけにし、残りを新しい `buf` にコピーするのは、次の受信を足すときだけにする (そのとき残りは 1 つ分の端数である)。トレーラの `\r\n\r\n` の探索も、前回の続きから始める。テスト: 1 バイトのチャンクを 262144 個 (256 KiB) まとめて送る。

### 5.4 トレーラ

最後のチャンク (`0`) の後のヘッダの行は、§5.1 と同じ文法で読み、`Response` の `trailers` に入れる。個数と大きさは頭と同じ上限だが、予算は頭とは別に数える。トレーラを持つ応答はテストにする。

## 6. 上限・時間切れ・誤り (ADR-375)

### 6.1 上限 (`Options` の項目と既定値)

| 項目 | 既定 | 超えたとき |
|---|---|---|
| `maxLine` (状態行・チャンクの行・各ヘッダの行) | 8192 バイト | `StatusLineTooLong`・`HeaderTooLarge`・`BadChunk` |
| `maxHeaderBytes` (頭全体。トレーラも別に) | 65536 | `HeaderTooLarge` |
| `maxHeaderCount` | 100 | `TooManyHeaders` |
| `maxBody` (復号した後の本体) | 16 MiB | `BodyTooLarge` |
| `maxRedirects` | 10 | `TooManyRedirects` (§7) |

頭を探す (`\r\n\r\n` を探す) とき、バッファが `maxHeaderBytes` を超えて空行が見つからなければ、それ以上読まずに `HeaderTooLarge` を返す。**受信のたびに先頭から探し直さない**: 前回までの長さ − 3 の位置から探す (1 バイトずつ届くと、先頭からでは `O(n²)` になる)。上限は **読み込みのたびに** 検査する (全部読んでから比べない)。

### 6.2 時間切れ

| 項目 | 既定 | 内容 |
|---|---|---|
| `connectMs` | 10000 | **接続の待ち 1 回** (`Std.Net.connectTimeout` の `ms`)。名前解決は含まない (下) |
| `idleMs` | 30000 | 受信 1 回・送信の待ち 1 回の上限 |
| `totalMs` | **300000** (5 分) | `fetch` 全体 (リダイレクトを含む) の期限。0 は **明示したときだけ** 「なし」 |

- **全体の期限は、接続・送信・受信のすべてにかかる。** `fetch` は始めに `Std.Time.monotonic` で期限 (開始 + `totalMs`) を決め、待ちの前ごとに残りを計り、その待ちの `ms` を `min(その段階の上限, 残り)` にする。残りが 0 以下なら `Timeout Total`。受信・接続はこれで足りる (受信は 1 回で返る)。
- **送信は、小さく区切って、1 回ごとに残りを計り直す。** `Std.Net.sendAllTimeout` の `ms` は「待ち 1 回ごと」の上限で、全体ではないので、そのままでは 1 バイトずつ受け取る相手が長く引き止められる。そこで `Std.Net` に 1 つ足す (許されている追加):
  ```
  sendSomeTimeout : (lin s : TcpStream, d : String, off : Int, ms : Int,
                     lin k : (lin s : TcpStream) -> Result IOError Int -> IO ()) -> IO ()   -- d の off から、1 回で送れた分 (1 以上) を返す
  ```
  内部の `sendFrom` と同じで、最初に 1 バイト以上送れたところで継続する。`Conn` の `sendOp` も同じ形にし (§9.1)、HTTP は「残りを計る → 送る → 進んだ分だけ進める」を繰り返す。これで全体の期限の超過は、1 回の送信の呼び出し 1 つ分に収まる。
- **名前解決は、どの時間切れにも含まれない。** `Std.Net.resolve` はスレッドプールの `getaddrinfo` で、期限がない (`connectTimeout` の `ms` は接続の待ちだけにかかり、数値でないホストの解決は `ms` の前に走る)。`connectMs` と `totalMs` はこれを束縛できない。解決の期限は `Std.Net` の課題として残し (§11)、この単位のテストは数値のアドレスだけを使う。
- 既定の `totalMs` が 0 だと、29 秒ごとに 1 バイトを送る相手が、頭の上限 (64 KiB) まで約 22 日、`idleMs` を破らずに引き止められる。既定で 5 分を置く理由はこれである (大きな本体を遅い回線で取る用途は `withTotalMs` で伸ばす)。

時間切れは `Timeout 段階` (`Connect`・`Send`・`Recv`・`Total`) になる (`Std.Net.timedOut` の `ETIMEDOUT` を段階つきに写す)。

### 6.3 誤り

```
data HttpError {
  BadRequest String;  UnsupportedScheme String;  NoHost;
  BadUrl UrlError;                      -- Location の解析 (§7)
  Timeout Stage;  Io IOError;           -- 接続・送受信の OS の誤り (Std.IO.IOError)
  BadStatusLine;  BadHeader;  BadChunk;  BadFraming String;
  StatusLineTooLong;  HeaderTooLarge;  TooManyHeaders;  BodyTooLarge;
  Truncated;                            -- 本体が約束の長さより前で、または正しい終わりなしで切れた
  TooManyRedirects Int;  InsecureRedirect Url;
}
```

`Show` と `Eq` を持ち、`show` は決定的で、アドレスや時刻を含まない (テストが比べる)。**URL を持つ誤り (`InsecureRedirect`) の `show` は userinfo (`user:pass@`) を出さない** (ログに資格情報が残らない。URL は userinfo を除いて印字する)。ほかの誤りは URL を持たない。**どの失敗も誤りの値で、パニックしない。** 不正な入力はすべて、上の構築子のどれかに写る。

## 7. リダイレクト (ADR-376)

`fetch` は、状態が 301・302・303・307・308 で `Location` があるときに辿る。`Options.maxRedirects` (既定 10、0 なら辿らない) 回まで。11 回目に出会えば `TooManyRedirects 10`。ループは回数の上限で止める (訪れた URL の集合は持たない)。

- **`Location` がなければ、その応答をそのまま返す** (300・304・305 も辿らない)。`Location` が解析できなければ `BadUrl e`。
- `Location` は `Url.parseRef` で読み、現在の URL に `Url.resolve` で解決する (相対参照を許す)。`Location` が fragment を持たなければ、元の URL の fragment を引き継ぐ (RFC 9110 §10.2.2。送らないので `finalUrl` にだけ現れる)。解決後の URL は §4 の検査をもう一度通る。scheme が `http`・`https` 以外なら `UnsupportedScheme`。
- **メソッド (RFC 9110 §15.4):**

  | 状態 | `POST` | `HEAD` | そのほか |
  |---|---|---|---|
  | 301・302 | `GET` にして本体を捨てる | そのまま | そのまま |
  | 303 | `GET` にして本体を捨てる | そのまま | `GET` にして本体を捨てる |
  | 307・308 | そのまま (本体も同じものを送り直す) | そのまま | そのまま |

  `GET` にしたときは、`Content-` で始まるヘッダと `Transfer-Encoding` を落とす。
- **別の origin へのリダイレクトでは `Authorization`・`Proxy-Authorization`・`Cookie` を落とす**。origin は (scheme の小文字, host の `normalize` した形, 実効の port) の組で、host だけでなく scheme と port も比べる。レビューの要求は「別の host」だが、別の port (別のサービス) と http→https への変更でも、認証の情報を引き継ぐべきでないので、より厳しい origin にした (代替: host だけを比べる)。`Host` ヘッダを利用者が書いていれば、リダイレクトのたびに捨てて組み直す。
- **https から http への リダイレクトは、既定で拒む (`InsecureRedirect url`)**。`withAllowDowngrade True` を明示したときだけ辿る (そのとき、上の資格情報はもちろん落ちる)。http から https は辿る。
- **一度落とした資格情報は、同じ `fetch` の中で戻さない。** 落とすときに、作業用のヘッダの並びから消した後の並びで置き換え、以降のホップはその並びから作る (元の要求のヘッダから組み直さない)。したがって A → B → A のように元の origin に戻る鎖でも、A への 2 回目の要求は `Authorization`・`Proxy-Authorization`・`Cookie` を持たない (B が戻させたリダイレクトに資格情報を預けない)。テストにする。
- 辿った回数は `Response` の `hops` に、最後の URL は `finalUrl` に入る。

## 8. 接続 (ADR-376)

- **1 回の要求につき 1 つの接続** で、`Connection: close` を送り、応答を読み終えたら閉じる。送信側の `shutdownWrite` は使わない (半閉じを中断とみなすサーバがあるため)。
- 接続: `https` は `Dialers` (§9) の https の `Dialer` で、`http` は平文の `Dialer` でつなぐ。名前は `Std.Net.connectTimeout` の解決に任せる (`resolve` は最初のアドレス 1 つ)。`setNodelay` を on にする。
- **keep-alive の足し方 (この単位では作らない):**
  1. §3.3 の `Reader` は最初から「Conn と、受け取ったが解析していないバイト」の組なので、本体を読み終えた後に残ったバイトが次の応答の頭になる。
  2. `Pool` (origin ごとの空き `Conn` の並び) を `Options` か `Client` の値に持たせる。
  3. 再利用できる条件は、HTTP/1.1 で `Connection: close` なし・本体の長さが Content-Length かチャンクで決まっていて読み切った・誤りなし。
  4. 再利用した接続が相手に閉じられていた場合の 1 回の再試行は、冪等なメソッド (`GET`・`HEAD`・`PUT`・`DELETE`) だけにする。
  5. `Connection: close` の送出を、プールを使うときだけやめる。
  
  `Conn` と `Reader` の形は、この足し方で変わらない。

### 8.1 送信が途中で失敗したとき (早く応答して閉じる相手)

413 を返して要求の本体を読まずに閉じる相手には、送信が `EPIPE` か `ECONNRESET` で失敗しうる。`Std.Net` は errno をそのまま `IOError` に入れて返す (`cirka_sock_send` は `-errno` を返し、`sendFrom` は `Err (MkIOError errno)`) ので、`Std.IO.errorCode` で `EPIPE` (32) と `ECONNRESET` (104) を見分けられ、`Std.Net` に足すものはない。次の条件をすべて満たすときだけ、応答を 1 回だけ読んでみる:

1. 送信の誤りが `EPIPE` か `ECONNRESET` である。**時間切れ (`ETIMEDOUT`) や、ほかの誤りでは試さない。**
2. 読みは通常の読み手・上限・残りの時間で行う (別の経路を作らない)。
3. 頭と本体を **完全に** 読めて、状態が **300 以上** のときだけ、その応答を `send` の結果として返す。それ以外 (読めない・途中で切れた・2xx) は **元の送信の誤り** を返す。要求が最後まで送られていないのに 2xx が成功に見えることを避けるため。
4. この応答の 3xx は `fetch` で辿らない (そのまま返す。送られていない要求の再送や、リダイレクト先への転送をしない)。

テストは、決定的にするため、偽の `Conn` (`sendOp` が先に `EPIPE` を返し、`recvOp` が決まった応答を返す) で行う: 413 は返り、200 は元の誤りになり、`ETIMEDOUT` では読まない。実際の socket の競合 (RST が応答を捨てるか) には依存させない。


## 9. 流れの境界と TLS (ADR-377)

HTTP のコードが TCP と TLS の違いを知らないように、通信路を `Conn` (線形な値) にする。TLS (FEAT-0334) は `Dialer` を 1 つ足すだけで、`Std.Net.Http` は変わらない。

### 9.1 インターフェース (`Std.Net.Conn`)

```
data Conn -> LType { MkConn : Handle -> Handle -> (many ops : Ops) -> Conn; }   -- 下の socket, 状態 (平文では同じ Handle), 操作の表
data Ops { MkOps recvOp sendOp closeOp; }                         -- 関数の値 (非線形)
--  recvOp  : Handle -> Handle -> Int -> Int -> (lin k : Result IOError String -> IO ()) -> IO ()   -- socket 状態 n ms
--  sendOp  : Handle -> Handle -> String -> Int -> Int -> (lin k : Result IOError Int -> IO ()) -> IO ()   -- socket 状態 d off ms。1 回で送れた分 (1 以上)
--  closeOp : Handle -> Handle -> IO ()                        -- 閉じる (TLS は close_notify を 1 回だけ試す)

recvConn  : (lin c : Conn) -> Int -> Int -> (lin k : (lin c : Conn) -> Result IOError String -> IO ()) -> IO ()
sendConn  : (lin c : Conn) -> String -> Int -> Int -> (lin k : (lin c : Conn) -> Result IOError Int -> IO ()) -> IO ()   -- d off ms
closeConn : (lin c : Conn) -> IO ()
fromTcp   : (lin s : TcpStream) -> Conn

data Dialer  { MkDialer ((erased net : Cap Network) -> String -> Int -> Int -> (lin k : (lin r : Result IOError Conn) -> IO ()) -> IO ()); }  -- host port ms
data Dialers { MkDialers Dialer (Maybe Dialer); }              -- 平文, https (なければ UnsupportedScheme)
plainDialer : Dialer;   httpOnly : Dialers
truncated : IOError                                             -- `MkIOError 71` (EPROTO)。下記
```

- 操作の表の欄は `many` (多重度 ω) にする。線形な `Conn` を分解した欄は、宣言がなければ多重度 1 で束縛される (§4.3 の QTT の規則)。
  表を取り出して呼び、同じ表で `Conn` を組み直すには、表を ω で束縛する必要がある。表は関数の値 (`Type`) なので ω に置ける (U-Bind)。
  Prelude の `MkUr : (many x : a) -> Ur a` と同じ書き方。型の確かめの試験 (CI run 52079073180) で、宣言なしでは E0303 になることを確かめた。

- `recvConn` は `Std.Net.recvTimeout` と同じ約束を守る: 空の `Ok ""` が **正しい終わり**、時間切れは `Err timedOut` で `Conn` は使えるまま返る。`sendConn` は 1 回で送れた分 (1 以上) で継続する (全部送る繰り返しと全体の期限の計算は HTTP が行う、§6.2)。
- **正しくない終わり** は `Err truncated` (`EPROTO`) で返す。平文の TCP には「正しくない終わり」を区別する信号がない (FIN だけ) ので、`Std.Net` の `recv` の結果をそのまま使う。
- 平文の実装は、`Handle` から `MkTcpStream h` を組み直して `Std.Net` の `recvTimeout`・`sendSomeTimeout` (§6.2 で足す)・`close` を呼ぶ (`TcpStream` の構築子は公開されている)。`Std.Net` に足すのは `sendSomeTimeout` だけである。`fromTcp` は `MkTcpStream h` を `MkConn h h plainOps` にする。
- `Conn` を捨てると、中の `Handle` が解放されて閉じる (Std.Net のソケットと同じ。リーク 0 を保つ)。TLS の状態の `Handle` も、解放で `SSL` を解放する終了処理を持つこと。
- HTTP のコードは `Dialers` を `Options` で受け取り (`withDialers`、既定は `httpOnly`)、scheme で選ぶ。`https` で https の `Dialer` がなければ `Err (UnsupportedScheme "https")`。**`Std.Net.Http` は `https` の存在を、この選択のほかには知らない。**

### 9.2 TLS (FEAT-0334) が満たすこと

`Std.Net.Tls` は `Dialers` の値 (`Std.Net.Tls.dialers : Dialers`、平文は `plainDialer`、https は TLS の `Dialer`) を提供し、次を満たす。FEAT-0334 の受け入れ条件に加える。

1. **TLS 1.2 以上。** `SSL_CTX_set_min_proto_version(TLS1_2_VERSION)`。1.1 以下と SSL 3.0 は有効にしない。
2. **証明書とホスト名を既定で検証する** (SNI、`SSL_set1_host`。host が IP のリテラルなら IP アドレスの照合で、SNI は付けない)。検証を黙って無効にする関数・オプションは作らない (試験用の CA は「信頼する CA を足す」だけ)。
3. **本体の長さが分からないとき、`close_notify` なしで切れたら誤り。** TLS の `recvOp` は、`close_notify` を受けてから終わったときだけ `Ok ""` を返し、TCP の FIN が `close_notify` の前に来たら `Err truncated` を返す (OpenSSL 3 の `SSL_OP_IGNORE_UNEXPECTED_EOF` は **付けない**)。HTTP は close-delimited の本体で `Err truncated` を受けて `Truncated` にする。`Content-Length` を読み切った後・最後のチャンクの後の `close_notify` なしは、読み終えているので誤りにしない (切られていない)。
4. **libssl は `Std.Net.Tls` を使うプログラムにだけリンクする。** `extern "C" link "ssl"`・`link "crypto"` は `Std/Net/Tls.cirka` の中だけに書く。`Std.Net.Conn` と `Std.Net.Http` は libssl のシンボルに一切触れない。FEAT-0334 は「`Std.Net.Http` だけを使うプログラムの実行ファイルが libssl に依存しない」ことを (`ldd` か、結合の引数で) 試験する。
5. **相手が切っても SIGPIPE で止まらない。** 実装は、`SSL` を **メモリ BIO の対** (`BIO_s_mem` 2 つ) で動かし、暗号文の入出力を `Std.Net` の `recvTimeout`・`sendSomeTimeout` に任せる。これで (a) 待ち (イベントループ・時間切れ) が TCP の層の 1 つにまとまる、(b) 書き込みはランタイムの `send(MSG_NOSIGNAL)` を通る (`cirka_sock_send`。libssl が `write(2)` を呼ばない) ので SIGPIPE が起きない、(c) libssl が記述子に触れない。`SSL_set_fd` で socket を直接渡す案は、`write(2)` が SIGPIPE を起こすので採らない。

### 9.3 この単位で試すこと

TLS がなくても、`Dialers` の分岐は試せる。試験の `Dialer` は、平文の TCP でループバックの試験のサーバにつなぎ、`Conn` を作るだけの「https のふりをする」もの (つなぎ先を数える)。これで、scheme による選択・`UnsupportedScheme`・https から http のリダイレクトの拒否 (§7) と、`Err truncated` を返す `Conn` による close-delimited の `Truncated` (§5.2) を、TLS なしで検査できる。

## 10. テスト (ADR-374〜377)

`tests/cirkalang/run/v010/` の v2 の実行テスト (`-- syntax: v2`)。サーバとクライアントは 1 つのプログラムの `runLoop` の中で動かす (`listen` を port 0 で、`listenerPort` で番号を得る。スレッドは使わない)。ソケットとイベントループは MIR のインタプリタが動かさないので、`-- skip-backend: interp` を付ける (`http_echo.cirka` と同じ)。出力は決定的 (アドレス・時刻・errno の数値を出さない)。リーク検査あり。実行テストは警告があると失敗する。

| ファイル | 内容 |
|---|---|
| `net_url.cirka` | 解析と印字の往復 (§2.4 の性質)、各成分、IPv6 のリテラル (`::`・IPv4 の末尾・不正)、不正な port、パーセント符号の誤り、`NonAsciiHost`、`BadChar`、`encode`・`decode`、`normalize` |
| `net_url_resolve.cirka` | RFC 3986 §5.4 の normal と abnormal の例すべて (base `http://a/b/c/d;p?q`) |
| `net_http_request.cirka` | §4: CR・LF のあるヘッダの名前・値・メソッド・`MkUrl` で作った URL、`NoHost`、`UnsupportedScheme`、`Content-Length`・`Connection`・`Upgrade`・`Expect`・`TE`・`Trailer`・`Keep-Alive`・`Proxy-Connection` を書いた要求、`Host` が 2 つ、メソッド `CONNECT`、数字だけの最後のラベルの host (`01.2.3.4`・`2130706433`)・`0x7f.1`・`%` のある host・`HostV4` の通過が、**何も送らずに** `Err` になること (サーバの受け付けた数が 0) |
| `net_http_basic.cirka` | `Content-Length` の本体、チャンク (複数・拡張・トレーラ)、close-delimited、404 と本体、`HEAD`・204・304 の本体なし、ヘッダの大文字小文字、重複ヘッダ |
| `net_http_framing.cirka` | `Content-Length` と `Transfer-Encoding: chunked` の両方、食い違う `Content-Length` (`5, 6`・2 行)、同じ値の重複 (`5, 5`、成功)、`gzip, chunked`、不正なチャンクの長さ (**16 桁の `7FFFFFFFFFFFFFFF`・`8000000000000000`・`FFFFFFFFFFFFFFFF` が、いずれも `BadChunk`**。先頭の 0 を除いた 15 桁までは通り、`maxBody` を超えれば `BodyTooLarge`)、**1 バイトのチャンクごとに 8 KiB の拡張を付ける相手が、枠組みの上限で `BadChunk` になり、読んだ量が上限の近くで止まること**、1 バイトのチャンク 200 個 (成功)、約束の長さの前の切断 (`Truncated`)、壊れた状態行・ヘッダ (obs-fold・`:` の前の空白・裸の LF)、`101` |
| `net_http_limits.cirka` | 状態行・ヘッダの大きさ・個数・本体 (`Content-Length` の宣言とチャンクの合計・close-delimited) の上限。いずれも `Err` の値で、サーバが送り続けても読まない |
| `net_http_redirect.cirka` | 鎖 (301→302→200)、相対の `Location`、303 で `POST` が `GET` になる、307 で本体が残る、ループが上限で止まる、`Location` なしの 3xx がそのまま返る、別の origin で `Authorization`・`Cookie` が落ち同じ origin で残る (サーバが受けたヘッダを返す)、**A → B → A で、A への 2 回目の要求も資格情報を持たない** (2 つのループバックのサーバ、port が違えば origin が違う)、https から http の拒否 (§9.3 の偽の https) と許可 |
| `net_http_timeout.cirka` | 答えない相手 (受け付けて黙る) に `idleMs` を短くして `Timeout Recv`。接続できない port に `Io` (つながらない)。`totalMs` を短くして、遅く 1 バイトずつ送る相手で `Timeout Total`、読まない相手へ大きな要求を送る途中の `Timeout Total` (送信の残りの計り直し)。既定の `totalMs` が 300000 であることと、`0` を明示したときだけ期限がないこと |
| `net_http_transport.cirka` | 偽の https の `Dialer` の選択、https の `Dialer` がなければ `UnsupportedScheme`、`Err truncated` の close-delimited が `Truncated`、**相手が先に閉じたときに大きな要求 (32 MiB。ソケットの緩衝を確実に超える) を送って、SIGPIPE で止まらず `Err` になる**、§8.1 の 4 つの場合 (偽の `Conn`) |
| `net_conn_types.cirka` | 型の確認 (§11)。ライブラリより先に書く。メモリ上の `Conn`・`Ops`・`Dialer` |

期待する `.stdout` は、確実に分かるものだけを手で書き、分からないものは bless の実行に回す (報告に挙げる)。

## 11. 限界と未決

- IDNA・URL の WHATWG の寛容な解析・非 ASCII のパスの自動符号化は、Phase 5 の課題。この単位は RFC 3986 の厳密な形だけ。
- 圧縮 (`gzip`・`deflate`・`br`)、Cookie の保持、認証の自動処理、プロキシ、HTTP/2、`Expect: 100-continue`、`Upgrade`、`CONNECT` は扱わない。
- 名前の解決は最初のアドレスだけ (`Std.Net.resolve`)。複数のアドレスの試行 (Happy Eyeballs) はしない。
- 名前の解決に期限をかけられない (§6.2)。`Std.Net.resolve` に期限を足すのは `Std.Net` の課題として残す。
- **型の確認 (probe)。** `Conn` の `Ops` (関数の値のフィールド) と `Dialer` (`erased` の束縛子と `lin` の継続を持つ関数の型) が v2 の型検査器で書けるかは、ライブラリを書く前に `tests/cirkalang/run/v010/net_conn_types.cirka` で確かめる (メモリ上の通信路で、この文書の `Conn`・`Ops`・`Dialer` と同じ形を定義して動かす)。書けなければ **代わりの形に変えず**、診断を添えて報告し、設計の見直しを決めてから進める (閉じた `Conn` に TLS の変種を足す案は、`Conn` が TLS の操作を呼ぶので `Http` だけのプログラムが `Std.Net.Tls` に依存し、libssl を避けられないので、退路にしない)。
