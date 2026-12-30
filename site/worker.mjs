// Serves the finished pages, sends www to the apex, and counts page views and
// downloads. A count is made of words from the lists below and nothing else: no
// address, visitor, referrer, device or place.
const LANGUAGES = ["en", "ko"];
const PAGES = ["home", "privacy", "terms"];
const FILES = ["macos_arm64_dmg", "windows_x64_installer", "latest_release"];
const PLACES = ["hero", "download_section"];
const LARGEST = 512;

/** What a browser reported, as the fixed columns of the dataset, or null. */
export function count(event) {
  const only = (...names) => Object.keys(event).sort().join() === ["event", ...names].sort().join();
  if (!event || typeof event !== "object" || Array.isArray(event)) return null;
  if (event.event === "Page Viewed" && only("page", "language")
    && PAGES.includes(event.page) && LANGUAGES.includes(event.language)) {
    return [event.event, event.page, event.language, ""];
  }
  if (event.event === "Download Clicked" && only("source", "target")
    && PLACES.includes(event.source) && FILES.includes(event.target)) {
    return [event.event, event.source, event.target, ""];
  }
  return null;
}

async function siteEvent(request, env) {
  const answer = (status) => new Response(null, { status, headers: { "cache-control": "no-store" } });
  if (request.method !== "POST") return answer(405);
  if (request.headers.get("origin") !== "https://dopedb.dev"
    || request.headers.get("sec-fetch-site") !== "same-origin") return answer(403);
  if (Number(request.headers.get("content-length") ?? LARGEST + 1) > LARGEST) return answer(413);
  const point = count(await request.json().catch(() => null));
  if (!point) return answer(400);
  // The address only limits how often one visitor can count; it is not kept.
  const { success } = await env.SITE_ANALYTICS_LIMITER.limit({
    key: request.headers.get("cf-connecting-ip") ?? "unknown",
  });
  if (!success) return answer(429);
  env.SITE_ANALYTICS.writeDataPoint({ indexes: [point[0]], blobs: point, doubles: [1] });
  return answer(204);
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.hostname === "www.dopedb.dev") {
      url.hostname = "dopedb.dev";
      return Response.redirect(url.href, 308);
    }
    if (url.pathname === "/api/site-events") return siteEvent(request, env);
    // Lets `deploy.mjs` see which version the public address really serves.
    if (url.pathname === "/api/deployment") {
      return Response.json(
        { service: "dopedb-site", versionId: env.CF_VERSION_METADATA.id },
        { headers: { "cache-control": "no-store" } },
      );
    }
    // Google looks for its proof of ownership at exactly this address, while pages are
    // served without their ending.
    if (/^\/google\w+\.html$/.test(url.pathname)) url.pathname = url.pathname.slice(0, -5);
    return env.ASSETS.fetch(new Request(url, request));
  },
};
