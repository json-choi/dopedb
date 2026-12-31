// The privacy policy and the terms. The hosted workspace service ended on SERVICE_ENDED, and
// its data is still stored. The part about that data goes once the data is deleted. The part
// about the app up to 0.8 stays, because installed copies still send error reports.
import { REPO, layout, words } from "./layout.mjs";

// The day a change of the policy goes live. Set it when the site is deployed.
const PRIVACY_FROM = "2026-12-31";
const TERMS_FROM = "2026-12-31";
const SERVICE_ENDED = "2026-12-31";
const DATA_DELETED_BY = "2027-01-30";
// The terms that applied while the service ran.
const LAST_TERMS = `${REPO}/blob/6ed386489/site/pages/workspace-service.json`;
const CONTACT = "cjs5241@gmail.com";

const link = (text) =>
  text.replace(/(?<!")https:\/\/[\w./-]*[\w/-]/g, (url) => `<a href="${url}">${url}</a>`)
    .replaceAll(CONTACT, `<a href="mailto:${CONTACT}">${CONTACT}</a>`);

const section = ({ title, paragraphs, items }) =>
  (title ? `<h3>${title}</h3>` : "") + (items ? `<ul>${items.map((item) => `<li>${link(item)}</li>`).join("")}</ul>`
    : paragraphs.map((text) => `<p>${link(text)}</p>`).join(""));

const day = (lang, date) =>
  new Date(`${date}T00:00:00Z`).toLocaleDateString(lang === "ko" ? "ko-KR" : "en-US", { dateStyle: "long", timeZone: "UTC" });

const article = (lang, title, from, body, contents = "") => `<article class="text grid">
<header class="left">
<h1>${title}</h1>
<p class="small">${words(lang)("시행일", "Effective")}: <time datetime="${from}">${day(lang, from)}</time></p>
${contents}
</header>
<div class="right">
${body}
</div>
</article>`;

export function privacy(lang) {
  const t = words(lang);
  const title = t("개인정보처리방침", "Privacy policy");
  const parts = [
    ["app", t("DopeDB 앱 0.9 이상", "The DopeDB app, version 0.9 and later"), [
      { paragraphs: [t(
        "앱에는 계정이 없습니다. 앱은 운영자의 서버에 접속하지 않으며, 사용 통계와 오류 보고를 보내지 않습니다. 운영자는 앱에서 어떤 개인정보도 받지 않습니다.",
        "The app has no account. It does not contact any server of the operator and sends no usage statistics or error reports. The operator receives no personal information from it.",
      )] },
      { title: t("이 컴퓨터에 저장하는 것", "What is stored on your computer"), paragraphs: [t(
        "프로젝트 이름, DB의 주소와 사용자 이름, 열어 둔 SQL, 실행한 SQL과 결과의 요약, AI 도구에 허용한 폴더를 앱 폴더에 저장합니다. 비밀번호는 운영체제의 자격 증명 저장소에 저장합니다. 앱에서 프로젝트나 DB를 지우면 그 연결 정보와 열어 둔 SQL, 비밀번호도 지워집니다. 실행 기록은 최근 2만 건까지 남고, 앱 폴더를 지우면 함께 사라집니다.",
        "The app’s folder holds the names of your projects, the addresses and user names of your databases, open SQL, the SQL you ran with a summary of its outcome, and the folders you opened to an AI tool. Passwords are in the credential store of the operating system. Removing a project or a database in the app removes its connection details, open SQL and password. The latest 20,000 history entries stay until you delete the app’s folder.",
      )] },
      { title: t("AI 도구를 연결할 때", "When you connect an AI tool"), paragraphs: [t(
        "연결한 AI 도구는 허용한 DB의 이름과 종류, 테이블 구조, 조회 결과, 오류 내용을 받습니다. 도구는 받은 내용을 자기 AI 서비스로 전송할 수 있으며, 그 처리는 해당 서비스의 약관과 사용자의 계정 설정을 따릅니다. 앱은 AI 도구에 호스트, 사용자 이름, 비밀번호를 전달하지 않고, AI 서비스에 직접 접속하지 않습니다.",
        "A connected AI tool receives the names and kinds of the databases you allow, their table structure, query results and error messages. It may send them on to its own AI service, under the terms of that service and the settings of your account there. The app does not give an AI tool any host, user name or password, and does not contact AI services itself.",
      )] },
    ]],
    ["website", t("이 웹사이트", "This website"), [
      { paragraphs: [
        t("쿠키를 쓰지 않습니다. 페이지를 본 횟수와 다운로드 버튼을 누른 횟수만 세며, 페이지 이름, 언어, 누른 위치, 파일 종류만 기록합니다. 방문자 식별자, 전체 주소, 유입 경로, 기기, 위치는 기록하지 않습니다. 브라우저에서 Do Not Track이나 Global Privacy Control을 켜면 세지 않습니다. 이 기록은 Cloudflare Analytics Engine에 3개월 동안 보관됩니다.",
          "It uses no cookies. It counts page views and clicks on download buttons, and records only the name of the page, the language, where the button was and which file it was for. It records no visitor identifier, full address, referrer, device or location. It does not count browsers that send Do Not Track or Global Privacy Control. Cloudflare Analytics Engine keeps these counts for three months."),
        t("웹사이트는 Cloudflare의 분산 네트워크에서 제공됩니다. Cloudflare는 요청을 처리하고 서비스를 보호하기 위해 IP 주소 같은 접속 정보를 여러 나라에서 처리할 수 있습니다. 한 방문자가 지나치게 많이 세지 않도록 IP 주소를 잠시 확인하지만 저장하지 않습니다. 앱 설치 파일은 GitHub에서 내려받으며, 그때는 GitHub의 방침이 적용됩니다.",
          "The site is served from Cloudflare’s network, which may process connection details such as IP addresses in several countries to answer requests and protect the service. An IP address is checked for a moment so that one visitor cannot count too often, and is not stored. Installers are downloaded from GitHub, under GitHub’s own policy."),
      ] },
    ]],
    ["workspace", t("종료된 워크스페이스 서비스", "The ended workspace service"), [
      { paragraphs: [t(
        `app.dopedb.dev의 워크스페이스 서비스는 ${day(lang, SERVICE_ENDED)}에 종료되었습니다. 이제 로그인할 수 없고, 계정이나 워크스페이스 정보를 새로 받지 않습니다. 종료 안내를 보여 주는 요청은 Cloudflare가 처리합니다.`,
        `The workspace service at app.dopedb.dev ended on ${day(lang, SERVICE_ENDED)}. Nobody can sign in any more, and it takes in no new account or workspace information. Cloudflare answers requests with a notice that the service has ended.`,
      )] },
      { title: t("아직 보관하는 정보", "What is still stored"), items: [
        t("계정과 초대: Google 계정 식별자, 이메일 주소, 이름, 프로필 이미지, 워크스페이스 멤버십과 역할, 초대 기록.",
          "Accounts and invitations: Google account identifier, email address, name, profile image, workspace membership and role, and invitations."),
        t("세션과 보안: 세션 식별자와 시각, IP 주소, 사용자 에이전트, 비밀값을 뺀 감사 기록.",
          "Sessions and security: session identifiers and times, IP address, user agent, and audit records without secrets."),
        t("워크스페이스: 프로필, 비밀번호가 없는 연결 정보, 환경과 권한 설정, 게시한 문서, 연동한 클라우드 리소스의 정보, 암호화된 연동 승인과 백업.",
          "Workspaces: profiles, connection details without passwords, environment and permission settings, published documents, details of connected cloud resources, and encrypted integration approvals and backups."),
      ] },
      { title: t("보관 목적과 삭제", "Why it is kept and when it is deleted"), paragraphs: [
        t(`이 정보는 이용자의 열람·사본·삭제 요청을 처리하고, 종료 과정의 문제를 복구하고, 법적 의무를 지키는 데만 씁니다. ${day(lang, DATA_DELETED_BY)}까지 삭제하며, 그 전에도 아래 문의처로 삭제를 요청할 수 있습니다. 법률에 따라 더 보관해야 하는 기록이 있으면 그 이유를 알립니다. 공급자의 백업에 남은 사본은 백업 주기가 끝나면 사라집니다.`,
          `It is used only to answer requests for access, a copy or deletion, to recover from problems while the service is closed down, and to meet legal obligations. It will be deleted by ${day(lang, DATA_DELETED_BY)}, and you can ask for deletion earlier at the address below. If the law requires a record to be kept longer, we will say why. Copies in a provider’s backups go when its backup cycle ends.`),
        t("Google에서 받은 정보는 광고, 신용 결정, AI 모델 학습에 쓰지 않으며, 제한적 사용 요건을 포함한 Google API 서비스 사용자 데이터 정책을 따릅니다. 개인정보를 판매하지 않습니다.",
          "Information received from Google is not used for advertising, credit decisions or training AI models, and is handled under the Google API Services User Data Policy, including its Limited Use requirements. Personal information is not sold."),
      ] },
      { title: t("보관하는 곳과 국외 처리", "Where it is stored, and processing abroad"), items: [
        t("Cloudflare의 D1 데이터베이스에 저장합니다. 북미 동부 배치를 요청했지만 특정 국가가 보장되지는 않습니다. 방침: https://www.cloudflare.com/privacypolicy/.",
          "It is in a Cloudflare D1 database. Placement in Eastern North America was requested, which does not guarantee a country. Policy: https://www.cloudflare.com/privacypolicy/."),
        t("Neon, LLC의 미국 서버에는 이전 계정·워크스페이스 기록의 복구 사본이 접근을 제한한 상태로 남아 있을 수 있으며, 같은 날까지 삭제합니다. 문의: privacy@neon.tech, 방침: https://neon.com/privacy-policy.",
          "Restricted recovery copies of older account and workspace records may remain with Neon, LLC in the United States, and will be deleted by the same day. Contact: privacy@neon.tech, policy: https://neon.com/privacy-policy."),
      ] },
      { title: t("직접 정리할 것", "What to clean up yourself"), paragraphs: [t(
        "Google 계정 권한에서 DopeDB 접근을 철회할 수 있습니다. 워크스페이스에 Google Cloud, GitHub 같은 서비스를 연결했다면, 그쪽에 남은 권한과 계정은 해당 서비스에서 직접 지워야 합니다.",
        "You can revoke DopeDB in the permissions of your Google Account. If you connected Google Cloud, GitHub or another service to a workspace, remove the permissions and accounts that remain there in that service.",
      )] },
    ]],
    ["old-app", t("DopeDB 앱 0.8 이하", "The DopeDB app up to version 0.8"), [
      { paragraphs: [
        t("0.8 이하의 정식 앱은 오류가 나면 오류 종류, 코드 위치, 앱 버전과 실행 환경, 화면 구성 요소 이름, AI 도구 연결의 실패 결과를 미국에 있는 Sentry로 보냅니다. SQL, 조회 결과, DB와 테이블의 이름, 자격 증명, AI와의 대화, 파일 경로, 이메일은 넣지 않습니다. 장애를 고치는 데만 쓰며, 필요하지 않으면 삭제하거나 익명화합니다. 방침: https://sentry.io/privacy/. 앱을 0.9 이상으로 바꾸거나 지우면 더 보내지 않습니다.",
          "When something fails, release builds up to 0.8 send the kind of error, its place in the code, the app version and runtime, names of screen components and the outcome of a failed AI tool connection to Sentry in the United States. SQL, query results, database and table names, credentials, conversations with an AI, file paths and email addresses are left out. The reports are used only to fix failures, and are deleted or anonymized when no longer needed. Policy: https://sentry.io/privacy/. Moving to 0.9 or later, or removing the app, stops them."),
        t("DB 자격 증명, 연결 설정, 실행 기록은 이 컴퓨터와 운영체제의 자격 증명 저장소에 남으며, 앱에서 연결과 기록을 지우고 자격 증명 항목을 삭제하면 사라집니다. 앱에서 AI 도구를 쓰면 입력한 내용과 포함한 테이블 구조, SQL, 조회 결과가 선택한 AI 서비스로 전송되고, 그 서비스의 약관과 계정 설정을 따릅니다.",
          "Database credentials, connection settings and history stay on your computer and in the credential store of the operating system until you remove the connections and history and delete the credential items. When you use an AI tool in the app, what you write and the table structure, SQL and results you include go to the AI service you chose, under its terms and the settings of your account there."),
      ] },
    ]],
    ["rights", t("권리와 문의", "Your rights and contact"), [
      { paragraphs: [t(
        `개인정보처리자이자 개인정보 보호책임자는 대한민국의 개인 운영자 최재송입니다. 이용자 또는 적법한 대리인은 ${CONTACT}으로 개인정보 열람, 정정, 삭제, 처리 정지·제한, 동의 철회 또는 해당 정보의 사본을 요청할 수 있습니다. 요청이 거절되면 이의를 제기할 수 있습니다. 처리 전에 신원과 권한을 확인할 수 있으며, 법률상 요청을 거절해야 하거나 거절할 수 있으면 그 이유를 설명합니다.`,
        `The data controller and privacy officer is Jaesong Choi, an individual operator in the Republic of Korea. You or an authorized representative may request access, correction, deletion, suspension or restriction of processing, withdrawal of consent, or a copy of applicable personal information by emailing ${CONTACT}. You may object when a request is denied. We may verify identity and authority and will explain a refusal required or permitted by law.`,
      ), t(
        "추가 구제가 필요하면 개인정보침해 신고센터(https://privacy.kisa.or.kr) 또는 개인정보분쟁조정위원회(https://www.kopico.go.kr)에 도움을 요청할 수 있습니다.",
        "You may seek additional help from Korea’s Personal Information Infringement Report Center (https://privacy.kisa.or.kr) or the Personal Information Dispute Mediation Committee (https://www.kopico.go.kr).",
      )] },
      { title: t("아동, 방침 변경과 언어", "Children, changes and language"), paragraphs: [t(
        "DopeDB는 개발자 도구이며 만 16세 미만 아동을 대상으로 하지 않습니다. 아동의 개인정보를 고의로 수집하지 않으며, 수집한 사실을 알게 되면 삭제합니다.",
        "DopeDB is a developer tool and is not directed to children under 16. We do not knowingly collect their personal information and delete it if we learn that we have.",
      ), t(
        "제품이나 법률이 바뀌면 이 방침을 고칠 수 있습니다. 중요한 변경은 새 시행일과 함께 이 페이지에 게시하고, 법률이 요구하면 따로 알립니다. 이전 버전은 위 문의처에 요청할 수 있습니다.",
        "We may update this policy as the product or the law changes. Material changes are posted here with a new effective date, and additional notice is given when the law requires it. Earlier versions can be requested at the address above.",
      ), t(
        "한국어판과 영어판은 같은 의미로 작성되었습니다. 내용이 충돌하면 관련 법률이 허용하는 범위에서 한국어판이 우선합니다.",
        "The Korean and English versions are intended to have the same meaning. If they conflict, the Korean version controls to the extent permitted by applicable law.",
      )] },
    ]],
  ];
  const contents = `<ul class="contents">${parts.map(([id, name]) => `<li><a href="#${id}">${name}</a></li>`).join("")}</ul>`;
  const body = parts.map(([id, name, sections]) =>
    `<section id="${id}"><h2>${name}</h2>${sections.map(section).join("")}</section>`).join("");
  return layout({
    lang,
    page: "privacy",
    title: `${title} · DopeDB`,
    description: t("DopeDB 앱과 웹사이트, 종료된 워크스페이스 서비스가 정보를 처리하는 방식.", "How the DopeDB app, the website and the ended workspace service handle information."),
    body: article(lang, title, PRIVACY_FROM, body, contents),
  });
}

export function terms(lang) {
  const t = words(lang);
  const title = t("서비스 이용약관", "Terms of service");
  const body = [
    { paragraphs: [t(
      `app.dopedb.dev의 워크스페이스 서비스와 관리형 연동은 ${day(lang, SERVICE_ENDED)}에 종료되었습니다. 새로 가입하거나 이용할 수 없으므로, 이 약관에 새로 동의할 일도 없습니다.`,
      `The workspace service at app.dopedb.dev and its managed integrations ended on ${day(lang, SERVICE_ENDED)}. Nobody can sign up for or use them any more, so there is nothing new to agree to.`,
    )] },
    { title: t("DopeDB 앱과 웹사이트", "The DopeDB app and website"), paragraphs: [t(
      `DopeDB 앱에는 <a href="${REPO}/blob/main/LICENSE">MIT 라이선스</a>가 적용됩니다. 웹사이트를 보는 데에는 약관 동의가 필요하지 않습니다.`,
      `The <a href="${REPO}/blob/main/LICENSE">MIT license</a> applies to the DopeDB app. You do not have to agree to any terms to read the website.`,
    )] },
    { title: t("종료 전의 이용", "Use before the end"), paragraphs: [t(
      `종료 전에 서비스를 이용한 데에는 그때의 약관이 계속 적용됩니다. <a href="${LAST_TERMS}">마지막 약관</a>은 저장소에서 볼 수 있습니다.`,
      `The terms of that time still apply to use of the service before it ended. The <a href="${LAST_TERMS}">last terms</a> are in the repository.`,
    )] },
    { title: t("남은 데이터", "Remaining data"), paragraphs: [t(
      `계정과 워크스페이스 데이터는 ${day(lang, DATA_DELETED_BY)}까지 삭제합니다. 그 전에 사본이나 삭제를 요청하는 방법은 <a href="/ko/privacy#workspace">개인정보처리방침</a>에 있습니다.`,
      `Account and workspace data will be deleted by ${day(lang, DATA_DELETED_BY)}. The <a href="/privacy#workspace">privacy policy</a> says how to ask for a copy or for deletion before then.`,
    )] },
    { title: t("준거법과 문의", "Governing law and contact"), paragraphs: [t(
      `대한민국 법률을 준거법으로 하며, 이용자 거주지 법률의 강행적 보호는 영향을 받지 않습니다. 한국어판과 영어판의 내용이 충돌하면 관련 법률이 허용하는 범위에서 한국어판이 우선합니다. 문의는 ${CONTACT}으로 보낼 수 있습니다.`,
      `The law of the Republic of Korea governs, without affecting mandatory protection under the law where you live. If the Korean and English versions conflict, the Korean version controls to the extent permitted by applicable law. Questions go to ${CONTACT}.`,
    )] },
  ].map(section).join("").replaceAll("<h3>", "<h2>").replaceAll("</h3>", "</h2>");
  return layout({
    lang,
    page: "terms",
    title: `${title} · DopeDB`,
    description: t("종료된 DopeDB 워크스페이스 서비스의 이용약관.", "Terms of the ended DopeDB workspace service."),
    body: article(lang, title, TERMS_FROM, body),
  });
}
