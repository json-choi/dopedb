// The frame around every page, and the addresses they share.
export const SITE = "https://dopedb.dev";
export const REPO = "https://github.com/json-choi/dopedb";
export const FILES = {
  macos: `${REPO}/releases/latest/download/DopeDB-macos-arm64.dmg`,
  windows: `${REPO}/releases/latest/download/DopeDB-windows-x64-setup.exe`,
};

/** Picks one of two texts, which stand next to each other in every page. */
export const words = (lang) => (ko, en) => (lang === "ko" ? ko : en);

export const address = (lang, page) =>
  `${lang === "ko" ? "/ko" : ""}${page === "home" ? "" : `/${page}`}` || "/";

/** `head` is what only this page needs: its own script, or a word for search engines. */
export function layout({ lang, page, title, description, body, head = "" }) {
  const t = words(lang);
  const home = address(lang, "home");
  const other = lang === "ko" ? "en" : "ko";
  const picture = `${SITE}/share-${lang}.png`;
  return `<!doctype html>
<html lang="${lang}">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>${title}</title>
<meta name="description" content="${description}">
<link rel="canonical" href="${SITE}${address(lang, page)}">
<link rel="alternate" hreflang="en" href="${SITE}${address("en", page)}">
<link rel="alternate" hreflang="ko" href="${SITE}${address("ko", page)}">
<link rel="alternate" hreflang="x-default" href="${SITE}${address("en", page)}">
<meta property="og:type" content="website">
<meta property="og:site_name" content="DopeDB">
<meta property="og:title" content="${title}">
<meta property="og:description" content="${description}">
<meta property="og:url" content="${SITE}${address(lang, page)}">
<meta property="og:image" content="${picture}">
<meta property="og:image:width" content="1200">
<meta property="og:image:height" content="630">
<meta name="twitter:card" content="summary_large_image">
<meta name="color-scheme" content="dark">
<meta name="theme-color" content="#0c0f0d">
<link rel="icon" href="/favicon.ico" sizes="any">
<link rel="apple-touch-icon" href="/apple-touch-icon.png">
<link rel="stylesheet" href="/site.css">
<script type="module" src="/site.js"></script>
${head}</head>
<body data-page="${page}">
<a class="skip" href="#main">${t("본문으로 가기", "Skip to content")}</a>
<header class="top">
  <a class="logo" href="${home}"><img src="/icon.webp" alt="" width="26" height="26">DopeDB</a>
  <nav aria-label="${t("주요 메뉴", "Main")}">
    <a href="${home}#ai">${t("AI 연결", "AI")}</a>
    <a href="${home}#rules">${t("실행 규칙", "Rules")}</a>
    <a href="${home}#questions">${t("질문", "Questions")}</a>
    <a href="${REPO}">GitHub</a>
  </nav>
  <a class="get" href="${home}#download">${t("다운로드", "Download")}</a>
  <a class="language" href="${address(other, page)}" hreflang="${other}" lang="${other}">${t("English", "한국어")}</a>
</header>
<main id="main">
${body}
</main>
<footer class="bottom">
  <p>${t("DopeDB는 MIT 라이선스로 공개한 오픈소스입니다.", "DopeDB is open source under the MIT license.")}</p>
  <nav aria-label="${t("바닥 메뉴", "Footer")}">
    <a href="${REPO}">GitHub</a>
    <a href="${REPO}/releases">${t("모든 버전", "All versions")}</a>
    <a href="${REPO}/issues">${t("문제 알리기", "Report a problem")}</a>
    <a href="${address(lang, "privacy")}">${t("개인정보처리방침", "Privacy")}</a>
    <a href="${address(lang, "terms")}">${t("이용약관", "Terms")}</a>
  </nav>
</footer>
</body>
</html>
`;
}
