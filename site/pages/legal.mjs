// The privacy policy and the terms. `workspace-service.json` holds the text for the
// hosted workspace service and the desktop app up to 0.8. That service still runs at
// app.dopedb.dev, so its text has to stay public until the service is switched off.
import service from "./workspace-service.json" with { type: "json" };
import { REPO, layout, words } from "./layout.mjs";

// The day a change of the policy goes live. Set it when the site is deployed.
const PRIVACY_FROM = "2026-12-30";
const TERMS_FROM = "2026-08-04";
const CONTACT = "cjs5241@gmail.com";

const link = (text) =>
  text.replace(/https:\/\/[\w./-]*[\w/-]/g, (url) => `<a href="${url}">${url}</a>`)
    .replaceAll(CONTACT, `<a href="mailto:${CONTACT}">${CONTACT}</a>`);

const section = ({ title, paragraphs, items }) =>
  (title ? `<h3>${title}</h3>` : "") + (items ? `<ul>${items.map((item) => `<li>${link(item)}</li>`).join("")}</ul>`
    : paragraphs.map((text) => `<p>${link(text)}</p>`).join(""));

const day = (lang, date) =>
  new Date(`${date}T00:00:00Z`).toLocaleDateString(lang === "ko" ? "ko-KR" : "en-US", { dateStyle: "long", timeZone: "UTC" });

const article = (lang, title, from, body) => `<article class="text">
<h1>${title}</h1>
<p class="small">${words(lang)("시행일", "Effective")}: <time datetime="${from}">${day(lang, from)}</time></p>
${body}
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
    ["workspace", t("워크스페이스 서비스와 0.8 이하 앱", "The workspace service and the app up to 0.8"), service[lang].privacy],
    ["rights", t("권리와 문의", "Your rights and contact"), [
      { paragraphs: [t(
        `개인정보처리자이자 개인정보 보호책임자는 대한민국의 개인 운영자 최재송입니다. 이용자 또는 적법한 대리인은 ${CONTACT}으로 개인정보 열람, 정정, 삭제, 처리 정지·제한, 동의 철회 또는 해당 정보의 사본을 요청할 수 있습니다. 요청이 거절되면 이의를 제기할 수 있습니다. 처리 전에 신원과 권한을 확인할 수 있으며, 법률상 요청을 거절해야 하거나 거절할 수 있으면 그 이유를 설명합니다.`,
        `The data controller and privacy officer is Jaesong Choi, an individual operator in the Republic of Korea. You or an authorized representative may request access, correction, deletion, suspension or restriction of processing, withdrawal of consent, or a copy of applicable personal information by emailing ${CONTACT}. You may object when a request is denied. We may verify identity and authority and will explain a refusal required or permitted by law.`,
      ), t(
        "워크스페이스 서비스에서는 연동을 해제하고, Google 계정에서 DopeDB 권한을 철회하고, 세션에서 로그아웃하고, 워크스페이스 관리자에게 멤버십 변경이나 삭제를 요청할 수도 있습니다.",
        "In the workspace service you can also disconnect an integration, revoke DopeDB in Google Account permissions, sign out a session, or ask a workspace administrator to change or remove your membership.",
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
  const contents = parts.map(([id, name]) => `<li><a href="#${id}">${name}</a></li>`).join("");
  const body = `<ul class="contents">${contents}</ul>` + parts.map(([id, name, sections]) =>
    `<section id="${id}"><h2>${name}</h2>${sections.map(section).join("")}</section>`).join("");
  return layout({
    lang,
    page: "privacy",
    title: `${title} · DopeDB`,
    description: t("DopeDB 앱, 웹사이트, 워크스페이스 서비스가 정보를 처리하는 방식.", "How the DopeDB app, website and workspace service handle information."),
    body: article(lang, title, PRIVACY_FROM, body),
  });
}

export function terms(lang) {
  const t = words(lang);
  const title = t("서비스 이용약관", "Terms of service");
  const body = `<p>${t(
    `이 약관은 app.dopedb.dev의 워크스페이스 서비스와 그 관리형 연동에 적용됩니다. DopeDB 앱 0.9 이상은 이 서비스를 쓰지 않으며, 앱에는 <a href="${REPO}/blob/main/LICENSE">MIT 라이선스</a>만 적용됩니다.`,
    `These terms govern the workspace service at app.dopedb.dev and its managed integrations. The DopeDB app from version 0.9 does not use that service; only the <a href="${REPO}/blob/main/LICENSE">MIT license</a> applies to it.`,
  )}</p>` + service[lang].terms.map(section).join("").replaceAll("<h3>", "<h2>").replaceAll("</h3>", "</h2>");
  return layout({
    lang,
    page: "terms",
    title: `${title} · DopeDB`,
    description: t("DopeDB 워크스페이스 서비스의 이용약관.", "Terms of the DopeDB workspace service."),
    body: article(lang, title, TERMS_FROM, body),
  });
}
