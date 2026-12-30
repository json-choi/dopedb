# 구조

Rust 작업 공간 하나에 crate 네 개가 있고, 소개 사이트는 따로 있다.

| 위치 | 하는 일 |
| --- | --- |
| `crates/dopedb-core` | 화면 없는 DopeDB. 저장, 비밀번호, 연결, 실행, 안전 규칙, AI 허용과 승인 |
| `crates/dopedb-ipc` | 앱과 명령이 주고받는 메시지와 로컬 소켓 |
| `crates/dopedb-cli` | `dopedb` 명령. AI 도구가 `dopedb mcp`로 실행한다 |
| `crates/dopedb` | 데스크톱 앱 `dopedb-app`. GPUI 화면 |
| `site` | `dopedb.dev`. 정적 페이지 |

## SQL 한 줄이 지나가는 길

```mermaid
flowchart LR
    P["사람 · 앱 화면"] --> A
    T["내 AI · Claude Code, Codex, …"] -->|MCP, 표준 입출력| C["dopedb mcp"]
    C -->|로컬 소켓| S["core::ai<br/>폴더 허용 · DB별 AI 권한 · 쓰기 승인"]
    S --> A["core::app"]
    A --> R["core::safety<br/>무슨 SQL인지, 확인이 필요한지"]
    R --> E["core::exec<br/>트랜잭션 하나에서 실행"]
    E --> D[("DB")]
```

- 화면과 AI는 모두 `core::app`을 거친다. 안전 규칙, 기록, 캐시를 건너뛰는 길이 없다.
- `dopedb` 명령은 연결 정보를 갖지 않고 아무것도 정하지 않는다. 받은 호출을 켜져 있는
  앱에 넘기고 앱의 답을 돌려준다.
- 소켓은 앱 폴더에 있고(Windows는 named pipe) 같은 컴퓨터의 같은 사용자만 연다. AI와
  이야기하는 데 네트워크 포트를 쓰지 않는다.

## 안전을 지키는 층

1. `safety::classify`와 `kinds`가 SQL을 해석해 읽기, 변경, 스키마, 권한, 서버, 세션,
   트랜잭션, 알 수 없음으로 나눈다. 확신이 없으면 읽기라고 하지 않는다. 서버 자체나 DB
   밖에 영향을 주는 문장과 함수는 `kinds`에 이름이 있다. 3번이 막지 못하는 것이라 이
   목록이 유일한 층이다.
2. `safety::policy`의 함수들이 사람과 AI 각각의 규칙을 정한다. 규칙은 여기에만 있다.
3. `exec`가 읽기를 읽기 전용 트랜잭션에서 실행하고 항상 되돌린다. 해석이 틀려도 데이터는
   DB가 지킨다. D1에는 이 층이 없어서 1번 결과가 확실할 때만 읽기로 실행한다.
4. `app`은 사람이 무엇을 확인했는지 함께 받는다. 화면에 실수가 있어도 확인하지 않은
   쓰기는 실행하지 않는다.

## 저장하는 것

| 무엇 | 어디 |
| --- | --- |
| 비밀번호 | macOS 키체인, Windows 자격 증명 관리자. 서비스 이름은 `dev.dopedb.desktop` |
| 프로젝트, DB 주소, AI 허용, SQL 탭, 기록(최근 2만 건) | 앱 폴더의 `dopedb.sqlite3` |
| 앱과 명령을 잇는 소켓 | 앱 폴더의 `dopedb.sock`. Windows는 named pipe |

앱 폴더는 macOS에서 `~/Library/Application Support/dopedb`다. 개발 빌드는
`dopedb-dev`를 쓰므로 설치한 앱의 데이터를 건드리지 않는다. `DOPEDB_HOME`으로 다른
폴더를 지정할 수 있고, 시험할 때는 꼭 임시 폴더를 지정한다. 경로가 길면 소켓을 만들
수 없으니 짧게 둔다.

0.8 이하 버전의 `app.db`는 같은 폴더에 있다. `core::import`가 읽기만 한다.

## 화면

- 상태는 코어가 가진다. 바뀌면 코어가 이벤트를 보내고 화면이 다시 읽는다.
- 화면은 `cx.work(...)`로 Tokio에서 코어를 부르고 결과를 화면 스레드에서 받는다.
- 색과 글자 크기는 `look.rs`와 `assets/theme.json`에만 있다. 환경 색은 `look.rs`에만
  있다.
- 화면의 모든 글은 `text!("한국어", "English")`처럼 두 언어를 나란히 쓴다.

## 외부 프로그램

- SSH 터널은 시스템 `ssh`를 `~/.ssh/config`의 별칭으로 실행한다. 키와 암호문구는 앱이
  다루지 않는다.
- Cloudflare D1은 사용자가 설치하고 로그인한 `wrangler`로 접속한다. 앱은 Cloudflare
  토큰을 갖지 않는다.
- AI 도구에 DopeDB를 등록할 때는 `claude mcp add`, `codex mcp add`를 실행한다. 그 도구의
  설정 파일이나 로그인 정보를 직접 읽거나 쓰지 않는다.
