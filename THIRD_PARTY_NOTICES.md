# 使っている部品とライセンス

Akari 自身のコードは MIT License です。Akari は次の部品を使っています。

## ソースからビルドして組み込むもの

| 部品 | 用途 | ライセンス |
|---|---|---|
| [llama.cpp / ggml](https://github.com/ggml-org/llama.cpp)（`native/LLAMA_VERSION` の版） | AI の推論 | MIT |
| [Three.js](https://threejs.org/) 0.187.0 | 3D 空間（アプリ用に `/lib` でも配信） | MIT |
| [Vite](https://vite.dev/) | 画面のビルド（ビルド時のみ） | MIT |
| Rust のクレート（tokio, axum, tower-http, serde, serde_json, minijinja, minijinja-contrib, reqwest, rustls, libloading, chrono, uuid, tracing ほか） | システム層 | MIT または Apache-2.0（各クレートの記載に従います。一覧は `Cargo.lock`） |

## USB イメージに入る Ubuntu のパッケージ

イメージは Ubuntu 26.04 LTS の公式パッケージから作ります。主なもの:
Linux カーネル（GPL-2.0）、systemd（LGPL-2.1+）、X.Org（MIT/X11）、Openbox（GPL-2.0+）、
Fcitx 5（LGPL-2.1+）、Mozc（BSD-3-Clause）、Noto CJK フォント（SIL Open Font License 1.1）、
GRUB（GPL-3.0+、Canonical 署名版）、shim（BSD-2-Clause、Microsoft 署名版）、linux-firmware（各ファームウェアのライセンス）。
各パッケージのライセンス全文は、イメージ内の `/usr/share/doc/<パッケージ名>/copyright` にあります。

Firefox は Mozilla の公式 APT リポジトリの版を、変更せずに使います（Mozilla Public License 2.0）。設定は Firefox の公式の仕組み（policies.json と user.js）で行っています。

### USB イメージを配るときのソースコード

USB イメージ（Releases の `akari.img.xz`）には、上の Ubuntu のパッケージがバイナリのまま入っています。
入っているパッケージとその版の一覧は、同じ Release の `packages.txt`（イメージ内では `/usr/share/doc/akari/packages.txt`）にあります。
それぞれのソースコードは Ubuntu の公式アーカイブから入手できます。
例: `apt-get source <パッケージ名>`、または `https://launchpad.net/ubuntu/+source/<ソースパッケージ名>`。
Akari のソースコードは、このリポジトリそのものです。

Akari は Canonical や Mozilla とは関係のない個人のプロジェクトです。
Ubuntu は Canonical Ltd. の、Firefox は Mozilla Foundation の、NVIDIA・CUDA・RTX は NVIDIA Corporation の商標です。

## 含めていないもの（初回起動時に PC 自身がダウンロード）

| 部品 | 配布元 | ライセンス |
|---|---|---|
| NVIDIA ドライバ | Ubuntu の公式アーカイブ（`ubuntu-drivers` で導入） | NVIDIA のライセンス（オープンカーネルモジュールは MIT/GPL-2.0） |
| CUDA ランタイム（cudart, cuBLAS） | Ubuntu の公式アーカイブ（multiverse） | NVIDIA CUDA Toolkit EULA |
| AI モデル Qwen3.8-27B（Unsloth による GGUF 量子化） | Hugging Face `unsloth/Qwen3.8-27B-GGUF` | Apache-2.0（元モデル `Qwen/Qwen3.8-27B`） |

AI モデルが書いた文章やアプリの扱いは、使う人の責任になります。
