// The front page: an AI works, a person decides, and how the app keeps the two apart.
// `public/home.js` moves it. Without a script everything here can still be read.
import { FILES, REPO, address, layout, words } from "./layout.mjs";

const ENVIRONMENTS = [
  ["development", "개발", "Development"],
  ["test", "테스트", "Test"],
  ["staging", "스테이징", "Staging"],
  ["production", "운영", "Production"],
];
const UPDATE = "UPDATE orders SET status = 'shipped' WHERE status = 'paid' AND ordered_at &lt; '<time>2026-10-08</time>'";
const COUNT = "SELECT status, count(*) FROM orders GROUP BY 1 ORDER BY 1";

// Lucide, ISC license, as in the app.
const icon = (name) => `<svg viewBox="0 0 24 24" aria-hidden="true">${{
  pencil: '<path d="M21.17 6.81a1 1 0 0 0-3.98-3.98L3.84 16.18a2 2 0 0 0-.5.83l-1.32 4.35a.5.5 0 0 0 .62.62l4.35-1.32a2 2 0 0 0 .83-.5zM15 5l4 4"/>',
  done: '<circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/>',
  turning: '<path d="M21 12a9 9 0 1 1-6.2-8.56"/>',
  close: '<path d="M18 6 6 18M6 6l12 12"/>',
}[name]}</svg>`;

/** The name of an environment on its color. Only the app does this, so only its screens. */
function tag(t, environment) {
  const [key, ...names] = ENVIRONMENTS.find(([key]) => key === environment);
  return `<span class="tag ${key}">${t(...names)}</span>`;
}

/** Where `stage.js` draws, and the pictures for those who cannot see that. */
const scene = (lang, act, narrow = 999) => `<div class="scene" data-act="${act}"><noscript><picture>
      <source media="(max-width: ${narrow}px)" srcset="/scenes/${act}-${lang}-narrow.webp"><img src="/scenes/${act}-${lang}.webp" alt="">
    </picture></noscript></div>`;

/** A window of the app in the language of the page. The build adds its size. */
const shot = (lang, name, alt, more = "") =>
  `<img src="/shots/${name}-${lang}-dark.webp" alt="${alt}" loading="lazy" decoding="async"${more}>`;

/** All an AI gets when it asks for the databases, word for word. */
const databases = (t) => `Databases of the project ${t("쇼핑몰", "Shop")}:
<span>- development/orders (PostgreSQL): read; writes with the person's approval</span>
<span>- development/catalog (SQLite): read; writes with the person's approval</span>
<span>- test/orders (PostgreSQL): read; writes with the person's approval</span>
<span>- staging/orders (PostgreSQL): read only</span>`;

/** The app before it runs a change: the place, the SQL and what it would do. */
const change = (t, environment) => `
        <p class="place">${tag(t, environment)}<span>${t("쇼핑몰", "Shop")}</span><b>orders</b></p>`;
const sql = (t) => `
        <pre><code>${UPDATE}</code></pre>
        <p class="hit">${icon("pencil")}<span><code>orders</code> ${t("데이터 변경", "Changes data")}<small>${t("지금 28행이 해당합니다", "Matches 28 rows right now")}</small></span></p>`;

function first(lang, t) {
  // What happens when I or an AI changes data there.
  const rules = {
    development: [t("바로 실행", "Runs at once"), t("앱에서 승인하면 실행", "Runs once you approve it")],
    test: [t("바로 실행", "Runs at once"), t("앱에서 승인하면 실행", "Runs once you approve it")],
    staging: [t("쓰기 잠금을 풀고 매번 확인", "Unlock writes, then confirm"), t("열어 주기 전까지 막힘", "Blocked until you allow it")],
    production: [t("쓰기 잠금을 풀고 매번 DB 이름을 입력", "Unlock writes, then type its name"), t("열어 주기 전까지 막힘", "Blocked until you allow it")],
  };
  const steps = ENVIRONMENTS.map(([key, ko, en], i) => `
        <li${i ? "" : ' class="on"'}>
          <h3><button type="button">${t(ko, en)}</button></h3>
          <dl>
            <div><dt>${t("내가 바꿀 때", "My changes")}</dt><dd>${rules[key][0]}</dd></div>
            <div><dt>${t("AI가 바꿀 때", "AI changes")}</dt><dd>${rules[key][1]}</dd></div>
          </dl>
        </li>`);
  const windows = ENVIRONMENTS.map(([key, ko, en]) => shot(lang, key, t(
    `${ko} 환경의 orders 테이블을 연 앱 화면. 환경 탭과 표 위의 이름표, 창 아래 표시줄에 ${ko}이라고 적혀 있다.`,
    `The orders table of ${en.toLowerCase()} in the app. The tab, the tag above the table and the bar along the bottom say ${en}.`,
  ), key === "development" ? ` class="on" data-after="/shots/approved-${lang}-dark.webp"` : ""));
  return `
<section class="first">
  <div class="pin">
    ${scene(lang, "first")}
    <div class="words">
      <h1>${t("AI가 일하고,<br>결정은 내가 합니다", "The AI works.<br>You decide.")}</h1>
      <p class="lead">${t(
        "DopeDB는 여러 프로젝트의 DB를 환경별로 나눠 두는 네이티브 앱입니다. 내가 쓰는 AI는 비밀번호를 모르는 채로 일하고, 데이터를 바꿀 때는 나를 기다립니다.",
        "DopeDB is a native app that keeps the databases of all your projects apart by environment. The AI you already use works on them without knowing a password, and waits for you before it changes anything.",
      )}</p>
      <p class="actions">
        <a class="button" href="#download" data-download data-macos="${t("macOS용 다운로드", "Download for macOS")}" data-windows="${t("Windows용 다운로드", "Download for Windows")}">${t("다운로드", "Download")}</a>
        <a class="quiet" href="${REPO}">${t("GitHub에서 코드 보기", "Read the code on GitHub")}</a>
      </p>
      <p class="note">${t("무료 오픈소스. Apple Silicon Mac과 Windows에서 씁니다.", "Free and open source, for Macs with Apple silicon and Windows.")}</p>
    </div>
    <div class="stand">
      <div class="card" role="group" aria-label="${t("Claude Code의 쓰기 요청", "A write request from Claude Code")}">
        <p class="head"><b>Claude Code · ${t("쓰기 요청", "write request")} f3c0a8</b><span>~/code/shop-web</span><time>14:20</time></p>${change(t, "development")}
        <p class="why"><span>${t("AI가 적은 이유", "The AI says")}</span>${t("10월 8일 전에 결제된 주문은 모두 발송되어 상태를 맞춥니다.", "Everything paid before 8 October has been shipped, so the status should say so.")}</p>${sql(t)}
        <div class="answer" data-waiting>
          <input type="text" autocomplete="off" disabled aria-label="${t("거절한다면 AI에게 전할 말 (선택)", "If you decline, a word for the AI (optional)")}" placeholder="${t("거절한다면 AI에게 전할 말 (선택)", "If you decline, a word for the AI (optional)")}">
          <button type="button" class="decline" disabled>${t("거절", "Decline")}</button>
          <button type="button" class="approve" disabled>${t("승인하고 실행", "Approve and run")}</button>
        </div>
        <div class="answer running" data-running hidden>
          ${icon("turning")}<span>${t("실행 중…", "Running…")}</span>
          <button type="button" class="stop">${t("중지", "Stop")}</button>
        </div>
      </div>
      <div class="after" aria-live="polite">
        <div class="toast" hidden>${icon("done")}<p><b>${t("쇼핑몰 · 개발 · orders", "Shop · Development · orders")}</b>${t("28행을 바꿨습니다. 결과는 AI에게도 전달했습니다.", "28 rows changed. The AI was told too.")}</p></div>
        <div class="heard" hidden><p class="label">${t("AI가 받은 답", "What the AI was told")}</p><pre><code></code></pre></div>
        <button type="button" class="again" hidden>${t("처음부터 다시", "Start over")}</button>
      </div>
      <p class="note">${t("솟아 있는 28행이 이 SQL로 바뀔 행입니다.", "The 28 raised rows are the ones this SQL would change.")} <span class="live">${t("직접 눌러 보세요.", "Press a button and see.")}</span></p>
    </div>
    <div class="places">
      <h2>${t("지금 어느 DB인지<br>늘 보입니다", "You always see<br>where you are")}</h2>
      <p>${t(
        "이름이 같은 DB도 환경의 이름과 색이 탭과 표 위, 창 아래에 늘 붙어 있습니다. 규칙도 환경마다 다릅니다.",
        "Databases that share a name still carry their environment, by name and color, on the tab, above the table and along the bottom of the window. The rules change with it.",
      )}</p>
      <ol>${steps.join("")}
      </ol>
    </div>
    <div class="window">${windows.join("")}</div>
  </div>
</section>`;
}

function told(lang, t) {
  return `
<section class="told grid" id="ai">
  ${scene(lang, "told", 1239)}
  <div>
    <h2>${t("AI는 DB를 쓰지만<br>비밀번호는 모릅니다", "Your AI gets the data,<br>not the password")}</h2>
    <p class="lead">${t(
      "Claude Code와 Codex는 버튼 하나로, 다른 MCP 도구는 설정을 붙여넣어 연결합니다.",
      "Claude Code and Codex connect with one button, other MCP tools by pasting a few lines.",
    )}</p>
  </div>
  <div class="right">
    <p class="label">${t("AI가 DB 목록을 물었을 때 받는 답의 전부", "Everything an AI gets when it asks for the databases")}</p>
    <pre><code>${databases(t)}</code></pre>
    <p class="note">${t(
      "호스트, 사용자 이름, 비밀번호는 없습니다. 다만 AI가 읽은 구조와 결과는 그 AI 서비스로 전송되니, 보내면 안 되는 DB는 AI 권한을 ‘막음’으로 두세요.",
      "No host, no user name, no password. The structure and results an AI reads do go on to its provider, so set a database that must not leave to “Blocked”.",
    )}</p>
  </div>
</section>`;
}

function calls(lang, t) {
  const call = (tool, database, text) =>
    `<pre class="call"><code><b>${tool}</b>${database ? ` ${database}\n${text}` : ""}</code></pre>`;
  const reply = (text) => `<pre class="reply"><code>${text}</code></pre>`;
  const rows = [
    [
      t("처음 한 번은 앱이 묻습니다", "The first time, the app asks you"),
      t("코드 폴더에서 AI가 처음 DB를 찾으면, 그 폴더에 열어 줄 프로젝트와 환경을 고릅니다. 운영은 직접 고르기 전까지 빠져 있습니다.",
        "When an AI first looks for databases from a code folder, you pick the project and the environments to open to that folder. Production stays out until you tick it."),
      call("list_databases"),
      `<figure class="ask">${shot(lang, "ask", t(
        "DB 접근 요청 카드. 쇼핑몰 프로젝트와 개발, 테스트, 스테이징이 선택되어 있고 운영은 빠져 있다.",
        "A request to use databases. The project Shop with development, test and staging is chosen; production is not.",
      ))}</figure>`,
    ],
    [
      t("읽기는 바로 답합니다", "Reads are answered at once"),
      t("한 문장씩 읽기 전용 트랜잭션에서 실행합니다. 200행이 넘으면 잘라서 보내고, 잘렸다고 알려 줍니다.",
        "One statement at a time, in a read-only transaction. More than 200 rows are cut, and the AI is told so."),
      call("query", "development/orders", COUNT),
      reply(`Columns: status order_status, count int8
["pending", 38]
["paid", 65]
["shipped", 27]
["delivered", 56]
["cancelled", 54]
5 rows.`),
    ],
    [
      t("쓰기는 내 답을 기다립니다", "Writes wait for your answer"),
      t("SQL 전문과 AI가 적은 이유, 지금 해당하는 행 수를 보고 정합니다. 거절하며 적은 말은 그대로 전해집니다.",
        "You see the whole SQL, the reason the AI gave and how many rows it matches right now. What you write when you decline is passed on as it is."),
      call("execute", "development/orders", UPDATE),
      reply(`The person declined this request. Nothing was changed. They said: ${t("10월 5일 전 것만 바꿔 주세요", "Only the ones before 5 October, please")}`),
    ],
    [
      t("열어 주지 않은 DB는 없는 DB입니다", "What you did not open does not exist"),
      t("이름을 알고 불러도 없다는 답만 받습니다. AI는 그 DB가 있는지조차 알 수 없습니다.",
        "Even when an AI guesses the name, the answer is that there is no such database. It cannot tell that it is there."),
      call("query", "production/orders", COUNT),
      reply(`There is no database production/orders for this folder.
<small>${databases(t)}</small>`),
    ],
  ];
  return `
<section class="calls grid">
  <h2 class="left">${t("읽기는 바로,<br>쓰기는 승인한 뒤에", "Reads run at once.<br>Writes wait for you.")}</h2>
  <p class="lead right">${t(
    "AI가 보낸 SQL은 모두 이 앱이 검사하고 실행합니다. AI가 부른 것과 돌아온 것을 그대로 옮겼습니다.",
    "This app checks and runs every query an AI sends. Here is what an AI calls and what comes back, word for word.",
  )}</p>
  <div class="talk">
    <p class="labels" aria-hidden="true"><span>${t("AI가 부른 것", "What the AI calls")}</span><span>${t("돌아온 것", "What comes back")}</span></p>
    <ol>${rows.map(([title, text, called, answered]) => `
      <li><div><h3>${title}</h3><p>${text}</p></div>${called}${answered}</li>`).join("")}
    </ol>
  </div>
  <figure class="history">
    <div class="window">${shot(lang, "history", t(
      "앱의 기록 화면. Claude Code와 내가 실행한 SQL이 시각, 환경, 결과와 함께 있고, 거절하거나 막은 UPDATE에는 실행 안 함이라고 적혀 있다.",
      "The activity page of the app. It lists the SQL that Claude Code and I ran with its time, environment and outcome. The updates that were declined or refused say that they did not run.",
    ))}</div>
    <figcaption>${t("AI와 내가 실행한 SQL은 물론, 거절하거나 막은 SQL도 기록에 남습니다.", "The history keeps the SQL that you and your AI ran, and the SQL that was declined or refused.")}</figcaption>
  </figure>
</section>`;
}

function rules(lang, t) {
  const atOnce = `<td role="cell" class="free">${t("바로 실행", "Runs at once")}</td>`;
  const asks = (text) => `<td role="cell">${text}</td>`;
  const rows = [
    [t("내가 읽을 때", "When I read"), atOnce, atOnce, atOnce],
    [
      t("내가 바꿀 때", "When I change data"),
      asks(t("바로 실행. 조건 없는 수정·삭제와 구조 변경은 한 번 확인", "Runs at once. Changing every row or a table’s structure asks first")),
      asks(t("쓰기 잠금을 풀고 매번 확인", "Unlock writes, then confirm every time")),
      asks(t("쓰기 잠금을 풀고 매번 DB 이름을 입력", "Unlock writes, then type the database name every time")),
    ],
    [
      t("AI가 읽을 때", "When an AI reads"), atOnce, atOnce,
      asks(t("폴더에 운영을 열어 준 경우에만 실행", "Runs only from folders where you opened production")),
    ],
    [
      t("AI가 바꿀 때", "When an AI changes data"),
      asks(t("앱에서 승인하면 실행", "Runs once you approve it")),
      asks(t("막혀 있음. 열어 주면 승인할 때마다 실행", "Blocked. Once you allow it, every change needs your approval")),
      asks(t("막혀 있음. 열어 주면 DB 이름을 입력해 승인", "Blocked. Once you allow it, you approve by typing the database name")),
    ],
  ];
  const heads = [t("개발, 테스트", "Development, test"), t("스테이징", "Staging"), t("운영", "Production")];
  return `
<section class="rules grid" id="rules">
  <h2 class="left">${t("환경이<br>규칙을 정합니다", "The environment<br>sets the rules")}</h2>
  <p class="lead right">${t("처음에는 이렇게 시작하고, DB마다 더 엄격하거나 느슨하게 바꿀 수 있습니다.", "This is how every database starts. You can make each one stricter or looser.")}</p>
  <table role="table">
    <thead role="rowgroup"><tr role="row"><td role="cell"></td>${heads.map((head) => `<th role="columnheader" scope="col">${head}</th>`).join("")}</tr></thead>
    <tbody role="rowgroup">${rows.map(([head, ...cells]) => `
      <tr role="row"><th role="rowheader" scope="row">${head}</th>${cells.map((cell, i) => cell.replace("<td", `<td data-in="${heads[i]}"`)).join("")}</tr>`).join("")}
    </tbody>
  </table>
  <div class="try left">
    <h3>${t("운영에서는 DB 이름까지 적어야 실행됩니다", "On production, you type its name to go on")}</h3>
    <p>${t("위에서 AI가 보낸 것과 같은 SQL입니다. 내가 운영에서 실행하면 이 창이 나옵니다.", "It is the SQL the AI sent above. This is what you see when you run it on production yourself.")} <span class="live">${t("직접 입력해 보세요.", "Go ahead and type.")}</span></p>
  </div>
  <div class="desk right">
    <form class="card dialog" aria-labelledby="run-title">
      <button type="button" class="close" aria-label="${t("닫기", "Close")}" disabled>${icon("close")}</button>
      <h4 id="run-title">${t("운영 DB에서 실행할까요?", "Run this on Production?")}</h4>${change(t, "production")}${sql(t)}
      <label for="run-name">${t("계속하려면 DB 이름 ‘orders’을 입력하세요", "Type the database name “orders” to go on")}</label>
      <input id="run-name" type="text" placeholder="orders" autocomplete="off" autocapitalize="off" spellcheck="false" disabled>
      <div class="answer"><button type="button" class="cancel" disabled>${t("취소", "Cancel")}</button><button class="run" disabled>${t("실행", "Run")}</button></div>
    </form>
    <div class="ran" aria-live="polite">
      <p class="bar" hidden><b>${t("운영", "Production")}</b> ${t("쇼핑몰", "Shop")} · orders · PostgreSQL · ${t("쓰기 열림", "Writes open")}<span>${t("28행 바뀜", "28 rows changed")} · 2 ms</span></p>
      <p class="not" hidden>${t("실행하지 않았습니다. 운영 DB는 그대로입니다.", "Nothing was run. Production is as it was.")}</p>
      <button type="button" class="again" hidden>${t("다시 해 보기", "Try again")}</button>
    </div>
  </div>
</section>`;
}

function views(lang, t) {
  const list = [
    ["sql", "SQL",
      t("테이블과 컬럼을 자동 완성하고, 서식을 정리하고, 실행 기록을 남깁니다.", "Completes tables and columns, tidies the formatting and keeps a history."),
      t("개발 환경의 SQL 탭. 위쪽 편집기에 등급별 주문을 모으는 쿼리가, 아래쪽 표에 결과 5행이 있다.", "A SQL tab in development, with a query over orders in the editor and its five result rows below.")],
    ["table", t("테이블", "Tables"),
      t("조건과 정렬을 걸고, 행 하나를 펼쳐 보고, CSV로 저장합니다. 보던 그대로 다른 환경에서도 엽니다.", "Filter and sort, open a row, save as CSV, and see the same view in another environment."),
      t("orders 테이블에서 status가 paid인 행만 금액이 큰 순서로 본 화면. 오른쪽에 고른 행의 모든 값이 있다.", "The orders table with only the paid rows, the dearest first. On the right are all values of the chosen row.")],
    ["structure", t("구조", "Structure"),
      t("컬럼과 인덱스, 외래 키, 이 테이블을 참조하는 곳까지 한 화면에서 봅니다.", "Columns, indexes, foreign keys and what refers to the table, on one page."),
      t("orders 테이블의 구조 화면. 컬럼 여섯 개와 인덱스, 외래 키, 참조하는 곳이 있다.", "The structure of the orders table: six columns, its indexes, foreign keys and references.")],
    ["jump", t("빠른 이동", "Jump"),
      t("<kbd>⌘ K</kbd> 또는 <kbd>Ctrl K</kbd>로 어느 프로젝트의 DB든 바로 엽니다.", "<kbd>⌘ K</kbd> or <kbd>Ctrl K</kbd> opens any database of any project."),
      t("orders를 찾은 빠른 이동 창. 이름이 같은 DB 네 개가 환경 이름표와 함께 있다.", "The jump list for “orders”. Four databases of that name stand there with their environments.")],
    ["board", t("프로젝트", "Projects"),
      t("프로젝트가 행이고 환경이 열입니다. DB마다 자리가 하나씩 있습니다.", "Projects are rows, environments are columns, and every database has one place."),
      t("프로젝트 화면. 쇼핑몰, 회원 앱, 사내 통계의 DB가 네 환경에 나뉘어 있다.", "The projects page. The databases of three projects are spread over four environments.")],
  ];
  const home = address(lang, "home");
  return `
<section class="views">
  <div class="grid">
    <h2 class="left">${t("직접 조회할 때도<br>빠릅니다", "Quick when you<br>query by hand, too")}</h2>
    <nav class="right" aria-label="${t("앱 화면", "Screens of the app")}">${list.map(([id, name]) => `<a href="${home}#view-${id}">${name}</a>`).join("")}</nav>
  </div>
  <div class="strip" tabindex="0" role="group" aria-label="${t("앱 화면", "Screens of the app")}">${list.map(([id, name, text, alt]) => `
    <figure id="view-${id}">
      <div class="window">${shot(lang, id, alt)}</div>
      <figcaption><b>${name}</b> ${text}</figcaption>
    </figure>`).join("")}
  </div>
  <dl class="facts grid">
    <div><dt>${t("지원하는 DB", "Databases")}</dt><dd>PostgreSQL, MySQL${t("·", ", ")}MariaDB, SQLite, Cloudflare D1</dd></div>
    <div><dt>SSH</dt><dd>${t("<code>~/.ssh/config</code>에 적어 둔 별칭 그대로 연결", "Connects through the aliases in your <code>~/.ssh/config</code>")}</dd></div>
    <div><dt>${t("비밀번호", "Passwords")}</dt><dd>${t("macOS 키체인이나 Windows 자격 증명 관리자에만 저장", "Kept only in the macOS Keychain or Windows Credential Manager")}</dd></div>
    <div><dt>${t("화면", "Appearance")}</dt><dd>${t("한국어와 영어, 밝은 화면과 어두운 화면", "Korean and English, light and dark")}</dd></div>
  </dl>
</section>`;
}

function questions(lang, t) {
  const list = [
    [t("연결 정보는 어디에 저장되나요?", "Where are my connection details stored?"),
      t("모두 이 컴퓨터에 있습니다. 비밀번호는 macOS 키체인이나 Windows 자격 증명 관리자에, 프로젝트와 DB 주소, SQL, 실행 기록은 앱 폴더에 둡니다. 계정도 서버도 없고, 사용 통계도 보내지 않습니다.",
        "All of them stay on this computer. Passwords are in the macOS Keychain or Windows Credential Manager; projects, addresses, SQL and history are in the app’s folder. There is no account, no server and no usage tracking.")],
    [t("AI 요금을 따로 내나요?", "Do I pay for the AI separately?"),
      t("아니요. 이미 쓰는 Claude Code나 Codex가 자기 계정으로 일합니다. DopeDB는 AI 서비스에 접속하지 않고, 로그인 정보도 읽지 않습니다.",
        "No. The Claude Code or Codex you already have works with its own account. DopeDB never contacts an AI provider and never reads your sign-in.")],
    [t("0.8 이하 버전에서 만든 연결을 옮길 수 있나요?", "Can I bring connections over from version 0.8?"),
      t("네. 앱을 처음 열 때나 설정에서 이전 버전의 연결을 골라 가져옵니다. 이전 버전의 데이터는 읽기만 합니다. MongoDB와 BigQuery 연결, 팀 워크스페이스는 새 앱에 없습니다. 이전 버전의 자동 업데이트로는 새 앱이 설치되지 않으니 직접 내려받으세요.",
        "Yes. On first start, or later in Settings, you choose which ones to bring over. The data of the earlier version is only read. MongoDB, BigQuery and team workspaces are not part of the new app. The old version does not update itself to it, so download it here.")],
    [t("없는 기능은 무엇인가요?", "What does it not do?"),
      t("표에서 값을 직접 고치기, ERD, 서버 모니터링, 팀 공유는 없습니다. 데이터는 SQL로 바꾸고, 그 SQL은 AI에게 부탁할 수 있습니다.",
        "It has no editing inside the table, no ER diagrams, no server monitoring and no team sharing. You change data with SQL, and you can ask your AI to write it.")],
    [t("Windows에서 설치할 때 경고가 나옵니다", "Windows shows a warning when I install it"),
      t("Windows 설치 파일에는 아직 코드 서명이 없습니다. GitHub 릴리스에서 받은 파일이 맞다면 ‘추가 정보’를 누르고 ‘실행’을 고르세요. macOS 앱은 서명과 Apple 공증을 거칩니다.",
        "The Windows installer is not code-signed yet. If the file came from the GitHub release, choose “More info”, then “Run anyway”. The macOS app is signed and notarized by Apple.")],
  ];
  return `
<section class="questions grid" id="questions">
  <h2 class="left">${t("자주 묻는 질문", "Questions")}</h2>
  <div class="right">${list.map(([question, answer]) => `
    <details><summary>${question}</summary><p>${answer}</p></details>`).join("")}
  </div>
</section>`;
}

function download(lang, t) {
  const file = (name, needs, address, key, text) => `
    <div><h3>${name}</h3><p>${needs}</p><a class="button" href="${address}" data-file="${key}">${text}</a></div>`;
  return `
<section class="last grid" id="download">
  ${scene(lang, "last")}
  <h2 class="left">${t("일은 맡기고,<br>결정은 직접 하세요", "Hand over the work.<br>Keep the last word.")}</h2>
  <div class="files right">${file(
    "macOS", t("Apple Silicon, macOS 15 이상", "Apple silicon, macOS 15 or later"),
    FILES.macos, "macos_arm64_dmg", t("DMG 받기", "Get the DMG"),
  )}${file(
    "Windows", t("x64, Windows 10 이상", "x64, Windows 10 or later"),
    FILES.windows, "windows_x64_installer", t("설치 파일 받기", "Get the installer"),
  )}
    <p class="note">${t("무료 오픈소스입니다. Intel Mac용은 만들지 않습니다.", "Free and open source. There is no build for Intel Macs.")} <a href="${REPO}/releases" data-file="latest_release">${t("다른 버전 보기", "Other versions")}</a></p>
  </div>
</section>`;
}

export function home(lang) {
  const t = words(lang);
  return layout({
    lang,
    page: "home",
    title: t("DopeDB: 프로젝트와 환경을 나누는 DB 앱", "DopeDB: a database app that keeps environments apart"),
    description: t(
      "여러 프로젝트의 DB를 개발, 테스트, 스테이징, 운영으로 나눠 두고, 내가 쓰는 AI가 비밀번호 없이 안전하게 다루게 하는 네이티브 앱.",
      "A native app that keeps the databases of your projects apart by environment and lets your own AI work on them without ever seeing a password.",
    ),
    head: ["home", "stage", "scene", "tables"].map((name) =>
      (name === "home" ? `<script type="module" src="/home.js"></script>\n` : `<link rel="modulepreload" href="/${name}.js">\n`)).join(""),
    body: [first, told, calls, rules, views, questions, download].map((part) => part(lang, t)).join("\n"),
  });
}
