<h1 align="center">EKOS</h1>

<p align="center">
  <b>コード、データベース、ドキュメントを、AI エージェントが問い合わせられるナレッジグラフに。</b><br>
  すべての事実に、読み取り元のファイルと行番号が付きます。手元のマシンで動きます。オープンソース。
</p>

<p align="center">
  <a href="README.md">English</a> · <a href="README.zh-CN.md">简体中文</a> · <b>日本語</b>
</p>

<p align="center">
  <a href="https://github.com/alexeyban/EKOS/releases/latest"><img src="https://img.shields.io/github/v/release/alexeyban/EKOS?color=86cc42" alt="最新リリース"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue" alt="MIT ライセンス"></a>
  <a href="https://github.com/alexeyban/EKOS/actions/workflows/ci.yml"><img src="https://github.com/alexeyban/EKOS/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI"></a>
  <a href="https://sonarcloud.io/summary/new_code?id=alexeyban_EKOS"><img src="https://sonarcloud.io/api/project_badges/measure?project=alexeyban_EKOS&metric=alert_status" alt="品質ゲート"></a>
  <a href="https://github.com/alexeyban/EKOS/stargazers"><img src="https://img.shields.io/github/stars/alexeyban/EKOS?style=flat" alt="GitHub stars"></a>
  <a href="https://pypi.org/project/ekos/"><img src="https://img.shields.io/pypi/v/ekos?color=86cc42" alt="PyPI"></a>
</p>

<p align="center">
  <a href="#クイックスタート">クイックスタート</a> ·
  <a href="https://ekos.dev/ja/">ウェブサイト</a> ·
  <a href="https://ekos.dev/docs/">ドキュメント（英語）</a> ·
  <a href="https://ekos.dev/demo/">デモ動画</a> ·
  <a href="#計測結果">ベンチマーク</a> ·
  <a href="docs/REFERENCE.md">リファレンス（英語）</a> ·
  <a href="https://github.com/alexeyban/EKOS/discussions">ディスカッション</a>
</p>

<p align="center">
  <img src="docs/assets/readme-overview.gif" alt="アニメーション図：EKOS がコード、ドキュメント、データベースを知識台帳に読み込み、人の承認のあと、PostgreSQL の ERP を bronze、silver、gold を経て Superset へ運ぶパイプラインを生成する" width="900"><br>
  <sub>EKOS が未知の ERP のコード、ドキュメント、データベースを読み、人が範囲と意味を承認し、EKOS Lakehouse がパイプラインを生成します：PostgreSQL から Iceberg、dbt、DuckDB マート、Superset へ。</sub>
</p>

> この文書は [README.md](README.md) の日本語訳です。ドキュメント、リファレンス、デモ動画は現在英語のみです。

実際のシステムを扱う AI エージェントは、トークンの大半をシステムの調べ直しに使います。コードを grep し、スキーマを読み直し、各部分のつながりを推測する。これをセッションのたびに繰り返します。EKOS はその作業を一度だけ行います。ソースを読み取り、テーブル、関数、ジョブ、ドキュメントとそれらのつながりを一つのグラフにコンパイルし、[MCP](https://modelcontextprotocol.io/) 経由でエージェントに提供します。

- **推測ではなく、コンパイル。** グラフはパーサーと決定的なパスが構築します。コンパイルにモデル呼び出しは不要なので、同じソースからは常に同じ結果が得られます。
- **すべての事実に出典。** 回答は、元になったファイルと行番号、SQL 文、コミットを示します。二つのソースが食い違う場合、EKOS はどちらかを選ばず、その食い違いを報告します。
- **コードだけではありません。** アプリケーションコード、SQL スキーマとストアドプロシージャ、稼働中のデータベースカタログ、ETL ジョブ（dbt、Pentaho、Talend）、ドキュメント、Git 履歴を一つのグラフで扱います。
- **ローカルで、読み取り専用。** Rust 製の単一バイナリです。ソースは手元のマシンから出ず、エージェントには読み取り専用のアクセスだけが与えられ、シークレットは保存前にマスクされます。

<p align="center">
  <a href="https://ekos.dev/semantic-layer/"><img src="docs/assets/readme-graph.png" alt="EKOS Web コンソール：会計システムのグラフで 1 つのテーブルを選択し、その読み取り元の SQL 文を横に表示" width="900"></a><br>
  <sub>リポジトリからコンパイルした LedgerSMB：12,058 オブジェクト。選択したテーブルには、読み取り元の文がファイルと行番号付きで表示されます。<br>その他のスクリーンショット、text-to-SQL の実例、ベンチマークの詳細：<a href="https://ekos.dev/semantic-layer/">ekos.dev/semantic-layer</a>（英語）</sub>
</p>

## クイックスタート

**1. インストール**（Linux、macOS）：

```bash
curl -fsSL https://raw.githubusercontent.com/alexeyban/EKOS/main/install.sh | sh
```

Windows：

```powershell
powershell -ExecutionPolicy Bypass -c "irm https://raw.githubusercontent.com/alexeyban/EKOS/main/install.ps1 | iex"
```

ブラウザでセットアップページが開きます（ページは英語です）。プロジェクトのディレクトリを尋ね、EKOS を Claude Code、Claude Desktop、VS Code に登録します。ネイティブインストーラー（`.msi`、`.pkg`、`.deb`、`.rpm`）は[リリースページ](https://github.com/alexeyban/EKOS/releases)にあります。その他のインストール方法は[インストールガイド](https://ekos.dev/docs/getting-started/installation.html)を参照してください。

**2. リポジトリをコンパイル**（最初のプロジェクトはセットアップページが行います。ターミナルから同じことをする場合）：

```bash
cd /path/to/your/repo
ekos init --detect
ekos build && ekos recover && ekos resolve && ekos compile && ekos commit
```

**3. 質問する。** エージェントから、またはターミナルから：

```bash
ekos ask "what does this system do?"
ekos query find "payment" --mode hybrid
ekos ekl "FIND Object WHERE kind = 'Table'"
```

エージェントを手動で接続する場合：

```bash
claude mcp add ekos -- ekos mcp serve --workspace /path/to/your/repo
```

**Python から。** 同じコンパイル済みグラフをプロセス内で読み取ります
（[ガイド](https://ekos.dev/docs/usage/python.html)、[サンプル](python/examples)）：

```python
import ekos                                  # pip install ekos

kb = ekos.open("/path/to/your/repo")         # 読み取り専用、プロセス内、サーバー不要
hit = kb.search("orders")[0]
print(kb.get(hit.id).evidence)               # 各事実の出典（ファイルと行）
print(kb.impact(hit.id, hops=3))             # 変更の影響が及ぶ範囲
```

## 聞けること

| 質問 | 答えるもの |
|---|---|
| `orders` テーブルを変更すると何が壊れる？ | コード、SQL、ビュー、プロシージャ、ETL ジョブをまたぐ影響分析 |
| このテーブルはどこで、どのジョブによって書き込まれる？ | SQL、dbt、Pentaho、Talend を通したデータリネージ |
| このストアドプロシージャやレガシージョブは実際に何をしている？ | ステップごとの説明。各ステップに出典付き |
| 「前四半期の顧客別売上」の SQL を書いて | スキーマ、結合、コード値を把握し、回答前に自分のクエリをチェックする SQL エージェント |
| ドキュメントはまだコードやデータと一致している？ | 食い違いの一覧。それぞれの主張と、その記述場所付き |
| 先週から何が変わった？ | テキストファイルの差分ではなく、知識そのものの差分 |

## モデルが持つもの

エージェントがクエリを書いたりテーブルを変更したりする前に、知っておくべきことが六つあります。スキーマのダンプが答えるのは、そのうちの一つだけです。

| 問い | EKOS では | 読み取り元 |
|---|---|---|
| どういう意味か | 概念とコード値の意味。人が確認するまでは仮説です | コメント、制約、初期データ、ビューやプロシージャ、ETL ステップのフィルター、用語集 |
| どこにあるか | テーブルとカラム | DDL、マイグレーションスクリプト、稼働中のカタログ、ORM モデル |
| 何とつながっているか | リレーションシップ | 宣言された外部キー。データから見つけたキーは、承認されるまで候補のままです |
| どう計算されるか | メトリクスと変換 | ビュー、ストアドプロシージャ、dbt、Pentaho、Talend、取り込んだ Apache Ossie モデル |
| どこから来たか | 根拠とリネージ | 各オブジェクトの元になったファイルと行番号、文、コミット |
| 信頼できるか | レビュー状態、食い違い、承認 | 人の判断。争いのある事実に基づく回答には `disputed` が付きます |

モデルは [Apache Ossie](https://ossie.apache.org/) と LinkML にエクスポートでき、他の人が書いた Ossie モデルも読み込めます。スクリーンショット付きの紹介：[ekos.dev/semantic-layer](https://ekos.dev/semantic-layer/)（英語）。

## 仕組み

<p align="center">
  <img src="docs/assets/readme-flow.svg" alt="ソース（コード、データベース、ドキュメント、バイナリ）が根拠付きの知識にコンパイルされ、AI エージェントが MCP 経由で問い合わせる" width="900">
</p>

1. **観測。** コネクタが各ソースをそのまま読み取ります。ファイル、Git 履歴、データベースカタログ、ドキュメント。取り込み時に要約や書き換えは行いません。
2. **コンパイル。** 決定的なパスがソースを解析し、二か所に現れる同じものを突き合わせ、オブジェクト、関係、イベントからなる一つのモデルを構築します。それぞれが自分の根拠を保持します。
3. **保存。** 結果は追記専用の台帳に書き込まれます。その場で書き換えることはないので、過去の任意の時点で何が分かっていたかを確認できます。
4. **提供。** エージェントは読み取り専用の MCP サーバーを通して台帳を読みます。人は CLI か Web コンソールを使います。

人だけが決めるべきことは、人が決めます。業務上の定義の確定、食い違いの裁定、移行の承認は、CLI またはコンソールでの操作です。エージェントが MCP 経由で行うことはできません。

## 計測結果

| テスト | 結果 |
|---|---|
| [BIRD Mini-Dev](https://alexeyban.github.io/EKOS/presentations/bird-mini-dev-benchmark.html) text-to-SQL、ホールドアウト 302 問、同一モデル（Claude Haiku 5.5） | 生のスキーマのみ **53.3%** → EKOS の知識とチェックあり **76.2%** |
| [BIRD dev](https://github.com/alexeyban/ekos-text2sql-bird) text-to-SQL、全 1,534 問、1 問につき回答 1 つ、ファインチューニングなし | Claude Haiku 5.5 で **66.2%**（費用 $3.20）、Claude Sonnet 5.5 では 300 問のサンプルで **74.3%** |
| [BIRD-CRITIC](https://bird-critic.github.io/) flash：ユーザーが壊れていると報告した SQL の修正、PostgreSQL 200 問、BIRD 公式のテストケースで採点、同一モデル（Claude Haiku 5.5） | BIRD のベースライン プロンプト **47.5%** → EKOS のサンドボックス エージェント **54.0%**（費用 $0.36） |
| 2,022 ファイルのリポジトリ（[plausible/analytics](https://github.com/plausible/analytics)）での[トークン使用量](https://alexeyban.github.io/EKOS/presentations/token-benchmark.html)、grep ベースの検索との比較 | 1 問あたり**トークン 67〜93% 削減** |
| 同じリポジトリの初回コンパイル | **34 秒** |
| 903 テーブルの Oracle ERP（iDempiere）をエンドツーエンドで分析（[動画](https://youtu.be/pnGLymT6JH0)） | コンパイル時の**モデル呼び出し 0 回** |

各リンク先に、方法、コマンド、生の出力があります。EKOS が負けたケースも含みます。

## 読み取れるもの

| ソース | 対応範囲 |
|---|---|
| コード | Rust、Python（PySpark を含む）、JavaScript/TypeScript、Java、Elixir、Perl |
| SQL ファイル | PostgreSQL、Oracle、MySQL、SQL Server、Snowflake、Databricks、ClickHouse、Trino、SQLite。ビュー、トリガー、PL/pgSQL と PL/SQL のルーチン |
| 稼働中のデータベース | Oracle、PostgreSQL、ClickHouse のカタログ（読み取り専用） |
| ETL とモデリング | dbt、Pentaho Kettle、Talend |
| ドキュメント | Markdown、PDF、DOCX、HTML、スプレッドシート、スライド、Confluence |
| 履歴 | Git コミット、GitHub の issue と pull request |

## 比較

| | grep とファイル読み込み | ベクトル RAG | コードグラフツール | EKOS |
|---|---|---|---|---|
| 一度構築し、毎セッションで再利用 | いいえ | はい | はい | はい |
| 同じ入力から同じ結果 | はい | モデル次第 | ほぼ | はい |
| 各事実にファイルと行番号 | 手作業 | チャンク単位 | 一部 | はい |
| データベース、ETL ジョブ、ドキュメントを同じグラフで扱う | いいえ | テキストのみ | 主にコード | はい |
| ソース間の食い違いを報告 | いいえ | いいえ | いいえ | はい |

## エージェント以外の機能

- **Web コンソール**：プロジェクト、グラフビュー、レビューと承認、プロジェクトとのチャット、チームとロール。[デプロイガイド](docs/deployment.md)（英語）。
- **レビューワークフロー**：何かを構築する前に、人がソースモデルを承認します。[オペレーターのワークフロー](docs/operator-workflow.md)（英語）。
- **EKOS Lakehouse**：コンパイル済みの知識から、PostgreSQL または Oracle から Apache Iceberg へのパイプラインを生成し、Pentaho と Talend のジョブを dbt に変換します。[ekos-lakehouse](https://github.com/alexeyban/ekos-lakehouse)。
- **EKOS Migrate**：PostgreSQL から ClickHouse への移行。すべてのテーブルをソースと照合します。
- **エクスポート**：生成ドキュメント、dbt モデル、LinkML、Apache Ossie のセマンティックモデル。

すべての機能のコマンドごとの説明は、[リファレンス](docs/REFERENCE.md)と [ekos.dev/docs](https://ekos.dev/docs/) にあります（いずれも英語）。

## プロジェクト

EKOS は公開の場で開発されています。すべての機能は設計文書（[RFC](ekos/docs/rfcs/)）から始まり、[開発ログ](devlogs/)に、何をリリースし何を学んだかを記録しています。各リリースの内容は [CHANGELOG.md](CHANGELOG.md) にあります。

- 質問やアイデア：[GitHub Discussions](https://github.com/alexeyban/EKOS/discussions)
- バグ：[GitHub Issues](https://github.com/alexeyban/EKOS/issues)
- ニュース：X の [@ekosproject](https://x.com/ekosproject)
- チームとロードマップ：[ekos.dev/ja](https://ekos.dev/ja/)
- ソースからビルド：`cd ekos && cargo build --workspace`。crate の構成と開発フローは [CLAUDE.md](CLAUDE.md) を参照してください。

EKOS が役に立ったら、スターを付けていただけると、他の人が見つけやすくなります。

## ライセンス

MIT。[LICENSE](LICENSE) を参照してください。
