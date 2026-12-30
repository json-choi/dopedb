<p align="right"><a href="./README.md">English</a> · <strong>한국어</strong></p>

<p align="center">
  <a href="https://dopedb.dev/ko"><img src="./assets/brand/dopedb-icon.svg" width="88" height="88" alt="DopeDB" /></a>
</p>

<h1 align="center">운영 DB를 개발 DB로 착각하지 않도록</h1>

<p align="center">
  DopeDB는 프로젝트마다 DB를 네 환경으로 나눠 두는 네이티브 앱입니다.<br />
  내가 쓰는 AI도 같은 칸 안에서, 비밀번호를 모르는 채로 DB를 조회하고 바꿉니다.
</p>

<p align="center">
  <a href="https://dopedb.dev/ko">소개 사이트</a> ·
  <a href="#다운로드">다운로드</a> ·
  <a href="#내-ai-연결하기">내 AI 연결하기</a> ·
  <a href="./CONTRIBUTING.md">기여하기</a>
</p>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/board-ko-dark.webp" />
  <img src="./site/public/shots/board-ko-light.webp" alt="DopeDB의 전체 보기 화면. 프로젝트가 줄로, 개발·테스트·스테이징·운영 환경이 칸으로 놓여 있고 DB가 제자리에 들어 있다" />
</picture>

## 하는 일

- **모든 DB에 자리가 하나씩 있습니다.** 프로젝트, 환경, DB 순서입니다. 환경의 이름과 색이 탭과 표
  위, 모든 확인 창과 기록에 따라다닙니다.
- **스테이징과 운영은 잠긴 채로 시작합니다.** 잠긴 동안 SQL은 DB가 직접 강제하는 읽기 전용
  트랜잭션에서만 실행됩니다.
- **AI는 DB를 쓰지만 비밀번호는 모릅니다.** Claude Code, Codex 같은 MCP 도구가 켜져 있는 앱에
  부탁합니다. 앱이 SQL을 검사하고 실행하며, 바꾸는 SQL은 내가 승인할 때까지 기다립니다.
- **모든 것이 이 컴퓨터에 있습니다.** 비밀번호는 macOS 키체인이나 Windows 자격 증명 관리자에
  둡니다. 계정도 서버도 없고, 사용 통계도 보내지 않습니다.

PostgreSQL 12 이상, MySQL과 MariaDB, SQLite, 그리고 내 Wrangler를 거치는 Cloudflare D1에
연결합니다. SSH 터널은 `~/.ssh/config`에 적어 둔 별칭을 그대로 씁니다. D1에는 읽기 전용 트랜잭션이
없어서, 잠긴 동안에는 읽기가 확실한 SQL만 실행합니다.

## 환경이 규칙을 정합니다

처음에는 이렇게 시작하고, DB마다 더 엄격하거나 느슨하게 바꿀 수 있습니다.

| | 개발, 테스트 | 스테이징 | 운영 |
| --- | --- | --- | --- |
| 내가 읽을 때 | 바로 실행 | 바로 실행 | 바로 실행 |
| 내가 바꿀 때 | 바로 실행. 조건 없는 수정·삭제와 구조 변경은 한 번 확인 | 쓰기 잠금을 풀고 매번 확인 | 쓰기 잠금을 풀고 매번 DB 이름을 입력 |
| AI가 읽을 때 | 바로 실행 | 바로 실행 | 폴더에 운영을 열어 준 경우에만 실행 |
| AI가 바꿀 때 | 앱에서 승인하면 실행 | 열어 주기 전까지 막힘 | 열어 주기 전까지 막힘 |

## 내 AI 연결하기

DopeDB의 **AI** 화면에서 Claude Code나 Codex 옆의 **연결**을 누릅니다. 다른 도구를 쓴다면 그
화면에 나오는 설정을 복사해 붙여넣습니다.

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/ask-ko-dark.webp" />
        <img src="./site/public/shots/ask-ko-light.webp" alt="DB 접근 요청 카드. 쇼핑몰 프로젝트와 개발, 테스트, 스테이징이 선택되어 있고 운영은 빠져 있다." />
      </picture>
      <p><strong>폴더 하나에 프로젝트 하나를 엽니다.</strong> 코드 폴더에서 AI가 처음 DB를 찾으면 어느 프로젝트의 어느 환경까지 열지 앱이 묻습니다. 운영은 직접 고르기 전까지 빠져 있습니다.</p>
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="./site/public/shots/approve-ko-dark.webp" />
        <img src="./site/public/shots/approve-ko-light.webp" alt="쓰기 요청 카드. SQL과 이유, 해당하는 행 수, 거절과 승인 버튼이 있다." />
      </picture>
      <p><strong>바꾸는 SQL은 내 승인을 기다립니다.</strong> SQL 전문과 AI가 적은 이유, 지금 해당하는 행 수를 보고 정합니다. 거절하며 적은 말은 AI에게 전해집니다.</p>
    </td>
  </tr>
</table>

AI가 보는 것은 환경, DB 이름과 종류, 테이블 구조, 자기가 보낸 쿼리의 결과입니다. DopeDB는
호스트, 사용자 이름, 비밀번호를 AI에게 알려 주지 않습니다. AI가 받은 내용은 그 AI 서비스로
전송되니, 보내면 안 되는 DB는 AI 권한을 **막음**으로 두세요. DopeDB는 AI 서비스에 접속하지 않고
로그인 정보도 읽지 않습니다.

## 다운로드

| | |
| --- | --- |
| macOS 15 이상, Apple Silicon | [DopeDB-macos-arm64.dmg](https://github.com/json-choi/dopedb/releases/latest/download/DopeDB-macos-arm64.dmg) |
| Windows 10 이상, x64 | [DopeDB-windows-x64-setup.exe](https://github.com/json-choi/dopedb/releases/latest/download/DopeDB-windows-x64-setup.exe) |

macOS 앱은 서명과 Apple 공증을 거칩니다. Windows 설치 파일에는 아직 코드 서명이 없어서 처음
실행할 때 SmartScreen이 물을 수 있습니다.

**0.8 이하 버전을 쓰고 있었다면** 여기서 새로 내려받으세요. 0.9는 새로 만든 앱이라 이전 버전의
자동 업데이트로는 설치되지 않습니다. 처음 열면 이전 버전의 연결을 골라 가져올 수 있습니다. 팀
워크스페이스와 MongoDB, BigQuery는 새 앱에 없습니다. 이전 버전의 데이터는 읽기만 하고 바꾸지
않습니다.

## 직접 빌드하기

Rust(`rust-toolchain.toml`에 버전이 정해져 있습니다)와 Xcode 명령줄 도구 또는 Visual Studio의 C++
도구가 필요합니다.

```sh
cargo run -p dopedb-app            # 설치한 DopeDB와 데이터가 섞이지 않습니다
cargo test --workspace             # 시험용 PostgreSQL 서버를 띄우므로 initdb가 필요합니다
packaging/macos.sh                 # dist/DopeDB.app과 디스크 이미지
```

| | |
| --- | --- |
| [제품](./docs/PRODUCT.md) | DopeDB가 하는 일과 하지 않는 일, 그 이유 |
| [구조](./docs/ARCHITECTURE.md) | crate와, SQL이 DB까지 가는 길 |
| [릴리스](./docs/RELEASE.md) | 앱과 소개 사이트를 내보내는 방법 |
| [기여 안내](./CONTRIBUTING.md) | 함께 작업하는 방법 |

DopeDB는 [MIT 라이선스](./LICENSE)로 공개합니다.
