<p align="right"><strong>English</strong> · <a href="./README.ko.md">한국어</a></p>

<p align="center">
  <a href="https://dopedb.dev"><img src="./assets/brand/dopedb-icon.svg" width="88" height="88" alt="DopeDB" /></a>
</p>

<h1 align="center">Never mistake production for development</h1>

<p align="center">
  DopeDB is a native app that keeps the databases of every project in four separate environments.<br />
  Your own AI works inside the same lines, and never learns a password.
</p>

<p align="center">
  <a href="https://dopedb.dev">Website</a> ·
  <a href="#download">Download</a> ·
  <a href="#connect-your-ai">Connect your AI</a> ·
  <a href="./CONTRIBUTING.md">Contribute</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/board-en-dark.webp" />
  <img src="./site/public/shots/board-en-light.webp" alt="The overview of DopeDB: projects as rows, and development, test, staging and production as columns, with the databases of each in their place" />
</picture>

## What it does

- **Every database has one place.** Project, environment, database. The name and color of the
  environment are on the tab, above the table, on every confirmation and in the history.
- **Staging and production start locked.** While a database is locked, SQL only runs in a
  read-only transaction that the database itself enforces.
- **Your AI gets the database, not the password.** Claude Code, Codex or any other MCP tool asks
  the running app. The app checks and runs the SQL, and a change waits until you approve it.
- **Everything stays on this computer.** Passwords are in the macOS Keychain or Windows Credential
  Manager. There is no account, no server and no usage tracking.

It works with PostgreSQL 12 or later, MySQL and MariaDB, SQLite, and Cloudflare D1 through your own
Wrangler. SSH tunnels use the aliases in your `~/.ssh/config`. D1 has no read-only transaction, so
there DopeDB only runs what it recognizes as a read while the database is locked.

## The environment sets the rules

This is how every database starts. You can make each one stricter or looser.

| | Development, test | Staging | Production |
| --- | --- | --- | --- |
| I read | Runs at once | Runs at once | Runs at once |
| I change data | Runs at once. Changing every row or a table’s structure asks first | Unlock writes, then confirm every time | Unlock writes, then type the database name every time |
| An AI reads | Runs at once | Runs at once | Only from folders where you opened production |
| An AI changes data | Runs once you approve it | Blocked until you allow it | Blocked until you allow it |

## Connect your AI

Open **AI** in DopeDB and press **Connect** next to Claude Code or Codex. For any other tool, copy
the settings shown there.

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/ask-en-dark.webp" />
        <img src="./site/public/shots/ask-en-light.webp" alt="A request to use databases. The project Shop with development, test and staging is chosen; production is not." />
      </picture>
      <p><strong>One folder opens one project.</strong> The first time an AI looks for a database from a code folder, the app asks you which project and which environments it may use. Production stays out until you tick it.</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/approve-en-dark.webp" />
        <img src="./site/public/shots/approve-en-light.webp" alt="A write request with the SQL, the reason, the number of rows it matches, and buttons to decline or approve." />
      </picture>
      <p><strong>Changes wait for you.</strong> You see the whole SQL, the reason the AI gave and how many rows it matches right now. If you decline, the AI gets your words.</p>
    </td>
  </tr>
</table>

The AI sees the environment, the name and the kind of a database, its structure and the results of
its queries. DopeDB never tells it a host, a user name or a password. What it receives does go on to
its provider, so set a database that must not leave to **Blocked**. DopeDB itself never contacts an
AI provider and never reads your sign-in.

## Download

| | |
| --- | --- |
| macOS 15 or later, Apple silicon | [DopeDB-macos-arm64.dmg](https://github.com/json-choi/dopedb/releases/latest/download/DopeDB-macos-arm64.dmg) |
| Windows 10 or later, x64 | [DopeDB-windows-x64-setup.exe](https://github.com/json-choi/dopedb/releases/latest/download/DopeDB-windows-x64-setup.exe) |

The macOS app is signed and notarized. The Windows installer is not code-signed yet, so SmartScreen
may ask before it runs.

**Coming from 0.8 or earlier?** Version 0.9 is a new app and the old one does not update itself to
it, so download it here. On first start it offers to bring your connections over. Team workspaces,
MongoDB and BigQuery are not part of it. The data of the earlier version is only read, never
changed.

## Build it yourself

You need Rust, which `rust-toolchain.toml` pins, and Xcode’s command line tools or Visual Studio’s
C++ tools.

```sh
cargo run -p dopedb-app            # its data stays apart from an installed DopeDB
cargo test --workspace             # starts a private PostgreSQL server, needs initdb
packaging/macos.sh                 # dist/DopeDB.app and the disk image
```

| | |
| --- | --- |
| [Product](./docs/PRODUCT.md) | What DopeDB does and does not do, and why |
| [Architecture](./docs/ARCHITECTURE.md) | The crates, and how a query gets to a database |
| [Release](./docs/RELEASE.md) | How the app and the website are published |
| [Contributing](./CONTRIBUTING.md) | How to work on it |

These documents are in Korean. DopeDB is available under the [MIT License](./LICENSE).
