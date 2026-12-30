// The front page: what DopeDB is for, how an AI works with it, and where to get it.
import { ENVIRONMENTS, FILES, REPO, layout, tag, words } from "./layout.mjs";

const ENGINES = { PG: "PostgreSQL", MY: "MySQL", SL: "SQLite", D1: "Cloudflare D1" };

// Projects as rows, environments as columns. The screenshots show the same ones.
const BOARD = [
  [["쇼핑몰", "Shop"], ["PG orders", "SL catalog"], ["PG orders"], ["PG orders"], ["PG orders"]],
  [["회원 앱", "Member app"], ["MY members"], [], ["MY members"], ["MY members"]],
  [["사내 통계", "Internal stats"], ["SL stats"], [], [], ["D1 stats"]],
];

/** What the app does by default, for a person and for an AI. */
function rules(lang) {
  const t = words(lang);
  const atOnce = t("바로 실행", "Runs at once");
  const free = {
    mine: t("바로 실행. 조건 없는 수정·삭제와 구조 변경은 한 번 확인", "Runs at once. Changing every row or a table’s structure asks first"),
    read: atOnce,
    write: t("앱에서 승인하면 실행", "Runs once you approve it"),
  };
  return {
    development: free,
    test: free,
    staging: {
      mine: t("쓰기 잠금을 풀고 매번 확인", "Unlock writes, then confirm every time"),
      read: atOnce,
      write: t("막혀 있음. 열어 주면 승인할 때마다 실행", "Blocked. Once you allow it, every change needs your approval"),
    },
    production: {
      mine: t("쓰기 잠금을 풀고 매번 DB 이름을 입력", "Unlock writes, then type the database name every time"),
      read: t("폴더에 운영을 열어 준 경우에만 실행", "Runs only from folders where you opened production"),
      write: t("막혀 있음. 열어 주면 DB 이름을 입력해 승인", "Blocked. Once you allow it, you approve by typing the database name"),
    },
  };
}

function board(lang) {
  const t = words(lang);
  const rows = BOARD.map(([project, ...cells]) => {
    const inCells = cells.map((databases, column) => {
      const [key, ko, en] = ENVIRONMENTS[column];
      const buttons = databases.map((database) => {
        const [mark, name] = database.split(" ");
        const chosen = project[1] === "Shop" && key === "production";
        return `<button type="button" class="${key}" aria-pressed="${chosen}" data-environment="${key}" data-place="${t(...project)} · ${name} · ${ENGINES[mark]}" aria-label="${t(...project)}, ${t(ko, en)}, ${name}"><span class="engine" aria-hidden="true">${mark}</span>${name}</button>`;
      });
      return `<td role="cell">${buttons.join("")}</td>`;
    });
    return `<tr role="row"><th role="rowheader" scope="row">${t(...project)}</th>${inCells.join("")}</tr>`;
  });
  const heads = ENVIRONMENTS.map(([key, ko, en]) => `<th role="columnheader" scope="col" class="${key}">${t(ko, en)}</th>`);
  const strips = ENVIRONMENTS.map(([key, ko, en]) => {
    const { mine, write } = rules(lang)[key];
    const here = key === "production";
    return `<div class="here ${key}" data-strip="${key}"${here ? "" : " inert"}>
      <p class="strip"><strong>${t(ko, en)}</strong> <span>${here ? `${t("쇼핑몰", "Shop")} · orders · PostgreSQL` : ""}</span></p>
      <dl><div><dt>${t("내가 바꿀 때", "When I change data")}</dt><dd>${mine}</dd></div><div><dt>${t("AI가 바꿀 때", "When an AI does")}</dt><dd>${write}</dd></div></dl>
    </div>`;
  });
  return `<div class="board" data-board>
  <table role="table">
    <caption class="hidden">${t("프로젝트와 환경으로 나눈 DB의 예", "An example of databases by project and environment")}</caption>
    <thead role="rowgroup"><tr role="row"><th role="columnheader" scope="col">${t("프로젝트", "Project")}</th>${heads.join("")}</tr></thead>
    <tbody role="rowgroup">${rows.join("")}</tbody>
  </table>
  <div class="strips">${strips.join("")}</div>
</div>`;
}

/** A screenshot in the page's own language and mode. The build adds its size. */
function shot(lang, name, alt, first = false) {
  const file = (mode) => `/shots/${name}-${lang}-${mode}.webp`;
  return `<picture><source srcset="${file("dark")}" media="(prefers-color-scheme: dark)"><img src="${file("light")}" alt="${alt}"${first ? "" : ' loading="lazy"'} decoding="async"></picture>`;
}

export function home(lang) {
  const t = words(lang);
  const rule = rules(lang);
  const columns = [["development", "test"], ["staging"], ["production"]].map((keys) => `
      <article>
        <h3>${keys.map((key) => tag(lang, key)).join(" ")}</h3>
        <dl>
          <div><dt>${t("내가 읽을 때", "When I read")}</dt><dd>${t("바로 실행", "Runs at once")}</dd></div>
          <div><dt>${t("내가 바꿀 때", "When I change data")}</dt><dd>${rule[keys[0]].mine}</dd></div>
          <div><dt>${t("AI가 읽을 때", "When an AI reads")}</dt><dd>${rule[keys[0]].read}</dd></div>
          <div><dt>${t("AI가 바꿀 때", "When an AI changes data")}</dt><dd>${rule[keys[0]].write}</dd></div>
        </dl>
      </article>`);
  const headline = t(
    `<span class="whole">${tag(lang, "production")} DB를</span> <span class="whole">${tag(lang, "development")} DB로</span> 착각하지 않도록`,
    `Never mistake ${tag(lang, "production")} for ${tag(lang, "development")}`,
  );
  const body = `
<section class="hero wide">
  <div>
    <h1>${headline}</h1>
    <p class="lead">${t(
      "DopeDB는 프로젝트마다 DB를 네 환경으로 나눠 두는 네이티브 앱입니다. 내가 쓰는 AI도 같은 칸 안에서, 비밀번호를 모르는 채로 DB를 조회하고 바꿉니다.",
      "DopeDB is a native app that keeps the databases of every project in four separate environments. Your own AI works inside the same lines, and never learns a password.",
    )}</p>
    <p class="actions">
      <a class="button" href="#download" data-download data-macos="${t("macOS용 다운로드", "Download for macOS")}" data-windows="${t("Windows용 다운로드", "Download for Windows")}">${t("다운로드", "Download")}</a>
      <a class="quiet" href="${REPO}">${t("GitHub에서 코드 보기", "Read the code on GitHub")}</a>
    </p>
    <p class="small">${t("무료 오픈소스. Apple Silicon Mac과 Windows에서 씁니다.", "Free and open source, for Macs with Apple silicon and Windows.")}</p>
  </div>
  ${board(lang)}
</section>

<section class="wide" id="place">
  <h2>${t("지금 어느 DB인지 늘 보입니다", "You always see which database you are in")}</h2>
  <figure class="window">${shot(lang, "table", t(
    "운영 환경의 orders 테이블을 연 화면. 환경 탭과 표 위 이름표, 창 아래 표시줄이 모두 빨간색이고 쓰기 잠김이라고 적혀 있다.",
    "The orders table of production. The environment tab, the tag above the table and the bar along the bottom are red, and the bar says that writes are locked.",
  ), true)}</figure>
  <div class="three">
    <div>
      <h3>${t("이름과 색이 따라다닙니다", "The name and color follow you")}</h3>
      <p>${t("환경 탭과 표 위, 창 아래 표시줄에 환경의 이름과 색이 함께 붙습니다. 확인 창과 AI의 승인 요청, 실행 기록에도 똑같이 붙습니다.", "They are on the environment tab, above the table and along the bottom of the window, and again on every confirmation, AI request and history entry.")}</p>
    </div>
    <div>
      <h3>${t("보던 그대로 다른 환경에서", "The same view elsewhere")}</h3>
      <p>${t("보던 테이블은 조건과 정렬까지, 쓰던 SQL은 그대로 다른 환경에서 엽니다. 창을 옮겨 다니며 다시 찾지 않습니다.", "Open the table you are looking at in another environment, filters and order included, or the SQL you are writing. No searching for it again.")}</p>
    </div>
    <div>
      <h3>${t("스테이징과 운영은 잠긴 채로", "Staging and production start locked")}</h3>
      <p>${t("잠긴 동안에는 SQL을 읽기 전용으로만 실행합니다. 잠금은 DB마다 따로 풉니다.", "While a database is locked, SQL only runs read-only. Each one is unlocked on its own.")}</p>
    </div>
  </div>
</section>

<section class="wide ai" id="ai">
  <div class="aside">
    <h2>${t("AI는 DB를 쓰지만 비밀번호는 모릅니다", "Your AI gets the database, not the password")}</h2>
    <p class="lead">${t(
      "Claude Code와 Codex는 버튼 하나로, 다른 MCP 도구는 설정을 붙여넣어 연결합니다. AI가 보낸 SQL은 모두 이 앱이 검사하고 실행합니다.",
      "Claude Code and Codex connect with one button, other MCP tools by pasting a few lines. This app checks and runs every query they send.",
    )}</p>
    <figure class="answer">
      <figcaption>${t("AI가 DB 목록을 물었을 때 받는 답의 전부", "Everything an AI gets when it asks for the databases")}</figcaption>
      <pre><code>Databases of the project ${t("쇼핑몰", "Shop")}:
<span>- development/orders (PostgreSQL): read; writes with the person’s approval</span>
<span>- development/catalog (SQLite): read; writes with the person’s approval</span>
<span>- test/orders (PostgreSQL): read; writes with the person’s approval</span>
<span>- staging/orders (PostgreSQL): read only</span></code></pre>
    </figure>
    <p class="small">${t(
      "호스트, 사용자 이름, 비밀번호는 들어 있지 않습니다. AI가 받은 테이블 구조와 조회 결과는 그 AI 서비스로 전송되니, 보내면 안 되는 DB는 AI 권한을 ‘막음’으로 두세요.",
      "No host, user name or password is in it. The structure and results an AI receives do go on to its provider, so set a database that must not leave to “Blocked”.",
    )}</p>
  </div>
  <ol class="steps">
    <li>
      <h3>${t("폴더 하나에 프로젝트 하나를 엽니다", "One folder opens one project")}</h3>
      <p>${t("코드 폴더에서 AI가 처음 DB를 찾으면 앱이 묻습니다. 운영은 직접 고르기 전까지 빠져 있습니다.", "The first time an AI looks for a database from a code folder, the app asks you. Production stays out until you tick it.")}</p>
      <figure class="card">${shot(lang, "ask", t(
        "DB 접근 요청 카드. 쇼핑몰 프로젝트와 개발, 테스트, 스테이징이 선택되어 있고 운영은 빠져 있다.",
        "A request to use databases. The project Shop with development, test and staging is chosen; production is not.",
      ))}</figure>
    </li>
    <li>
      <h3>${t("읽기는 바로 답합니다", "Reads are answered at once")}</h3>
      <p>${t("한 문장씩 읽기 전용 트랜잭션에서 실행합니다. 결과가 길면 잘라서 보내고, 잘렸다고 알려 줍니다.", "One statement at a time, in a read-only transaction. A long result is cut, and the AI is told so.")}</p>
      <div class="talk">
        <p>${t("개발 DB에서 주문을 상태별로 세어 줘", "Count the orders by status in development")}</p>
        <pre><code><b>query</b> development/orders
SELECT status, count(*) FROM orders GROUP BY 1 ORDER BY 1

Columns: status order_status, count int8
[pending, 38]
[paid, 65]
[shipped, 27]
[delivered, 56]
[cancelled, 54]
5 rows.</code></pre>
      </div>
    </li>
    <li>
      <h3>${t("바꾸는 SQL은 내 승인을 기다립니다", "Changes wait for you")}</h3>
      <p>${t("SQL 전문과 AI가 적은 이유, 지금 해당하는 행 수를 보고 정합니다. 거절하며 적은 말은 AI에게 전해집니다.", "You see the whole SQL, the reason the AI gave and how many rows it matches right now. If you decline, the AI gets your words.")}</p>
      <figure class="card">${shot(lang, "approve", t(
        "쓰기 요청 카드. 개발 환경의 주문 상태를 바꾸는 UPDATE 문과 이유, 해당하는 28행, 거절과 승인 버튼이 있다.",
        "A write request. It shows an UPDATE of orders in development, the reason, the 28 rows it matches, and buttons to decline or approve.",
      ))}</figure>
    </li>
  </ol>
</section>

<section class="wide" id="rules">
  <div class="heading">
    <h2>${t("환경이 규칙을 정합니다", "The environment sets the rules")}</h2>
    <p class="lead">${t("처음에는 이렇게 시작하고, DB마다 더 엄격하거나 느슨하게 바꿀 수 있습니다.", "This is how every database starts. You can make each one stricter or looser.")}</p>
  </div>
  <div class="rules">${columns.join("")}
  </div>
</section>

<section class="wide work">
  <div>
    <h2>${t("직접 조회할 때도 빠릅니다", "Quick when you query by hand, too")}</h2>
    <dl class="list">
      <div><dt>SQL</dt><dd>${t("테이블과 컬럼 자동 완성, 서식 정리, 실행 기록", "Completes tables and columns, formats, keeps a history")}</dd></div>
      <div><dt>${t("테이블", "Tables")}</dt><dd>${t("조건과 정렬, 행 하나 펼쳐 보기, CSV로 저장", "Filter and sort, open one row, save as CSV")}</dd></div>
      <div><dt>${t("구조", "Structure")}</dt><dd>${t("컬럼, 인덱스, 제약 조건과 정의 SQL", "Columns, indexes, constraints and the SQL behind them")}</dd></div>
      <div><dt>${t("이동", "Jump")}</dt><dd>${t("<kbd>⌘ K</kbd> 또는 <kbd>Ctrl K</kbd>로 어느 프로젝트의 DB든 바로 열기", "<kbd>⌘ K</kbd> or <kbd>Ctrl K</kbd> opens any database of any project")}</dd></div>
      <div><dt>SSH</dt><dd>${t("<code>~/.ssh/config</code>에 적어 둔 별칭 그대로 연결", "Connects through the aliases in your <code>~/.ssh/config</code>")}</dd></div>
      <div><dt>DB</dt><dd>PostgreSQL, MySQL${t("·", ", ")}MariaDB, SQLite, Cloudflare D1</dd></div>
    </dl>
  </div>
  <figure class="window">${shot(lang, "sql", t(
    "개발 환경의 SQL 탭. 위쪽 편집기에 등급별 주문을 모으는 쿼리가, 아래쪽 표에 결과 5행이 있다.",
    "A SQL tab in development, with a query over orders in the editor and its five result rows below.",
  ))}</figure>
</section>

<section class="wide split" id="questions">
  <h2>${t("자주 묻는 질문", "Questions")}</h2>
  <div>
    <details>
      <summary>${t("연결 정보는 어디에 저장되나요?", "Where are my connection details stored?")}</summary>
      <p>${t("모두 이 컴퓨터에 있습니다. 비밀번호는 macOS 키체인이나 Windows 자격 증명 관리자에, 프로젝트와 DB 주소, SQL, 실행 기록은 앱 폴더에 둡니다. 계정도 서버도 없고, 사용 통계도 보내지 않습니다.", "All of them stay on this computer. Passwords are in the macOS Keychain or Windows Credential Manager; projects, addresses, SQL and history are in the app’s folder. There is no account, no server and no usage tracking.")}</p>
    </details>
    <details>
      <summary>${t("AI 요금을 따로 내나요?", "Do I pay for the AI separately?")}</summary>
      <p>${t("아니요. 이미 쓰는 Claude Code나 Codex가 자기 계정으로 일합니다. DopeDB는 AI 서비스에 접속하지 않고, 로그인 정보도 읽지 않습니다.", "No. The Claude Code or Codex you already have works with its own account. DopeDB never contacts an AI provider and never reads your sign-in.")}</p>
    </details>
    <details>
      <summary>${t("0.8 이하 버전에서 만든 연결을 옮길 수 있나요?", "Can I bring connections over from version 0.8?")}</summary>
      <p>${t("네. 앱을 처음 열 때나 설정에서 이전 버전의 연결을 골라 가져옵니다. 이전 버전의 데이터는 읽기만 합니다. MongoDB와 BigQuery 연결, 팀 워크스페이스는 새 앱에 없습니다. 이전 버전의 자동 업데이트로는 새 앱이 설치되지 않으니 직접 내려받으세요.", "Yes. On first start, or later in Settings, you choose which ones to bring over. The data of the earlier version is only read. MongoDB, BigQuery and team workspaces are not part of the new app. The old version does not update itself to it, so download it here.")}</p>
    </details>
    <details>
      <summary>${t("없는 기능은 무엇인가요?", "What does it not do?")}</summary>
      <p>${t("표에서 값을 직접 고치기, ERD, 서버 모니터링, 팀 공유는 없습니다. 데이터는 SQL로 바꾸고, 그 SQL은 AI에게 부탁할 수 있습니다.", "It has no editing inside the table, no ER diagrams, no server monitoring and no team sharing. You change data with SQL, and you can ask your AI to write it.")}</p>
    </details>
    <details>
      <summary>${t("Windows에서 설치할 때 경고가 나옵니다", "Windows shows a warning when I install it")}</summary>
      <p>${t("Windows 설치 파일에는 아직 코드 서명이 없습니다. GitHub 릴리스에서 받은 파일이 맞다면 ‘추가 정보’를 누르고 ‘실행’을 고르세요. macOS 앱은 서명과 Apple 공증을 거칩니다.", "The Windows installer is not code-signed yet. If the file came from the GitHub release, choose “More info”, then “Run anyway”. The macOS app is signed and notarized by Apple.")}</p>
    </details>
  </div>
</section>

<section class="wide split" id="download">
  <h2>${t("다운로드", "Download")}</h2>
  <div class="files">
    <div>
      <h3>macOS</h3>
      <p>${t("Apple Silicon, macOS 15 이상", "Apple silicon, macOS 15 or later")}</p>
      <a class="button" href="${FILES.macos}" data-file="macos_arm64_dmg">${t("DMG 받기", "Get the DMG")}</a>
    </div>
    <div>
      <h3>Windows</h3>
      <p>${t("x64, Windows 10 이상", "x64, Windows 10 or later")}</p>
      <a class="button" href="${FILES.windows}" data-file="windows_x64_installer">${t("설치 파일 받기", "Get the installer")}</a>
    </div>
    <p class="small">${t("Intel Mac용은 만들지 않습니다.", "There is no build for Intel Macs.")} <a href="${REPO}/releases" data-file="latest_release">${t("다른 버전 보기", "Other versions")}</a></p>
  </div>
</section>
`;
  return layout({
    lang,
    page: "home",
    title: t("DopeDB: 프로젝트와 환경을 나누는 DB 앱", "DopeDB: a database app that keeps environments apart"),
    description: t(
      "여러 프로젝트의 DB를 개발, 테스트, 스테이징, 운영으로 나눠 두고, 내가 쓰는 AI가 비밀번호 없이 안전하게 다루게 하는 네이티브 앱.",
      "A native app that keeps the databases of your projects apart by environment and lets your own AI work on them without ever seeing a password.",
    ),
    body,
  });
}
