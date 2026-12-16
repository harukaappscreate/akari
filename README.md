# Akari（灯）

> **状態: テスト中** — 実機での動作確認をしている段階です。うまく動かないところがあるかもしれません。

USB メモリから起動する、ローカル AI のための OS です。
起動すると夜の水面に「灯」が浮かぶ 3D 空間が広がり、その中で AI と話したり、AI が作った小さなアプリを使ったりできます。
AI はすべてこの PC の中（GPU）で動き、会話の内容が外へ送られることはありません。

- **AI**: Qwen3.8 27B（Apache-2.0）を llama.cpp で NVIDIA の GPU に載せて動かします
- **画面**: Three.js で描いた 3D 空間。会話・アプリ・PC の状態を窓として並べます
- **道具**: AI は USB の `files` フォルダの読み書き、アプリ作り、空間の雰囲気の変更、PC の状態の確認ができます。上書きと削除の前には必ず確認が出ます
- **日本語**: 画面は日本語、日本語入力（Mozc）つき
- **安全**: PC の内蔵ディスク（Windows）には一切触れません。USB を抜けば、いつもの Windows が起動します

## しくみ

```
USB メモリ
├─ 起動部分        UEFI → 署名付き shim / GRUB → Linux カーネル（Ubuntu 26.04 LTS）
├─ システム層      Rust  crates/   AI エージェント・道具・権限・保存・API
├─ ネイティブ層    C     native/   llama.cpp の組み込み（CUDA）・GPU の監視
├─ 画面            Three.js ui/    3D 空間のデスクトップ（Firefox のキオスク表示）
└─ データ領域      exFAT           モデル・ファイル・会話・アプリ・記録（Mac / Windows からも読めます）
```

| フォルダ | 中身 |
|---|---|
| `native/` | C の層。`libakari_native_cuda.so`（RTX 用）と `libakari_native_cpu.so`（予備）を作ります |
| `crates/akari-native` | C の層を実行時に読み込む Rust 側の窓口 |
| `crates/akari-agent` | チャットテンプレート、出力の読み取り、道具を使うループ |
| `crates/akari-tools` | AI が使える道具（ここにないことは AI にはできません） |
| `crates/akari-store` | 設定・会話・アプリの保存 |
| `crates/akari-models` | モデルの指定と、再開できるダウンロード |
| `crates/akari-system` | CPU・メモリ・USB の状態、初回セットアップの状態、電源 |
| `crates/akari-core` | 上をまとめて動かすサービス（HTTP / WebSocket） |
| `ui/` | 3D デスクトップ（Three.js + Vite） |
| `os/` | USB イメージの作り方（Dockerfile、起動時のサービス、ディスクの組み立て） |

## 必要なもの

- x86-64 の PC（UEFI 起動）と NVIDIA の GPU（VRAM 24GB 以上）
- USB メモリ 32GB 以上（64GB 以上あると余裕があります。モデルだけで約 18GB あります）
- 初回だけインターネット（有線 LAN）。GPU ドライバと AI モデルを PC 自身がダウンロードします

GPU がない PC でも CPU で動きますが、とても遅くなります。

## 使い方

### 1. USB イメージを作る

このリポジトリを GitHub に置くと、GitHub Actions が USB イメージ（`akari.img.xz`、約 2GB）を作り、
リポジトリの「Releases」に「Akari USB イメージ #番号」として置きます（新しいもの 3 つだけ残ります）。
ファイルが分割されている場合は、`cat akari.img.xz.part-* > akari.img.xz` でつなげてください。

### 2. USB メモリに書き込む

Windows なら [Rufus](https://rufus.ie/)、Mac なら [balenaEtcher](https://etcher.balena.io/) で `akari.img.xz` を USB メモリに書き込みます（USB の中身はすべて消えます）。
書き込むのは最初の 1 回だけです。そのあとの新しい版は「設定 > アップデート」で入れられます（下の「アップデート」）。

### 3. USB から起動する

PC に USB を挿して電源を入れ、起動メニューで USB を選びます（起動メニューを出すキーは PC によって違います。F11・F12・Esc など）。
Secure Boot はオンのままで起動できるように作っています。

### 4. 初回セットアップ（自動）

初めての起動では、画面に進み具合が表示され、次のことが自動で進みます。

1. USB の残りの領域をデータ用にする
2. Ubuntu の公式配布元から NVIDIA ドライバと CUDA ランタイムを入れる
3. AI モデル（約 18GB）を Hugging Face からダウンロードする
4. 再起動する

再起動のあとは 3D 空間が開き、すぐに話しかけられます。

## 操作

- `Enter` で送信、`Shift + Enter` で改行、`Esc` で応答を止めます
- `半角/全角` キーで日本語入力のオン・オフ
- 画面下の帯から、会話の記録・アプリ・PC の状態・設定を開けます
- 設定で「Web を使う」をオンにすると、AI が Wikipedia を検索したり Web ページを読んだりできます（初期状態はオフライン）
- 設定で「ほかの PC から使う」をオンにすると、同じネットワークの Mac などのブラウザから、表示されるアクセスコードで灯を開けます
- 窓は上の帯をドラッグすると動かせます。右下の角をドラッグすると大きさを変えられます。上の帯をダブルクリックすると元の位置に戻ります
- 画面下の帯の「画面を保存」か `PrintScreen` キーで、画面全体を USB の `files/スクリーンショット` フォルダに PNG で保存します

## アップデート

「設定 > アップデート」の「新しい版を確かめる」を押すと、GitHub の Releases に新しい版があるか調べます。
「アップデートする」を押すと、新しい版の Akari をダウンロードして入れ替え、自動で再起動します。
AI モデル・会話・ファイル・アプリはそのまま残るので、USB を書き直す必要はありません。

- インターネットにつなぐのはボタンを押したときだけです
- ダウンロードしたファイルは、Releases に一緒に置かれた SHA-256 と照らし合わせてから使います
- 入れ替えるのは Akari 自身のファイルと設定です。新しい版で Ubuntu のパッケージが増えた場合は、それも入れます

## 困ったとき

記録が USB のデータ領域の `logs` フォルダに 1 分ごとに保存されます。USB を Mac や Windows に挿すと読めます。
アップデートがうまくいかなかったときは、元の版のまま使えます（記録の `akari-update` の行に理由が残ります）。
GRUB のメニュー（起動直後）で「safe mode」を選ぶと、NVIDIA ドライバを使わずに起動できます。

## 開発

```sh
# C の層（CPU 版）
git clone --depth 1 --branch "$(cat native/LLAMA_VERSION)" https://github.com/ggml-org/llama.cpp ext/llama.cpp
cmake -S native -B build/native-cpu -DLLAMA_DIR=ext/llama.cpp && cmake --build build/native-cpu -j

# Rust の層
cargo test --workspace
cargo build -p akari-core

# 画面
(cd ui && npm ci && npm run build)

# 動かしてみる（GGUF モデルを /tmp/akari-data/models に置く）
AKARI_DATA=/tmp/akari-data AKARI_UI=ui/dist AKARI_LIB=build/native-cpu AKARI_NO_DOWNLOAD=1 \
  ./target/debug/akari-core
# → http://127.0.0.1:7860/
```

`tools/ws-chat.mjs` は、画面を使わずに会話を試すための小さな道具です。

## ライセンス

Akari のソースコードは MIT License です（`LICENSE`）。Copyright (c) 2026 haruka_apps

AI モデル、NVIDIA ドライバ、CUDA ランタイムはこのリポジトリにも USB イメージにも含まれていません。
初回起動時に、PC 自身がそれぞれの配布元からダウンロードします。使っている部品のライセンスは `THIRD_PARTY_NOTICES.md` にまとめています。
