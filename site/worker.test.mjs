import assert from "node:assert/strict";
import { test } from "node:test";
import worker, { count } from "./worker.mjs";

/** An environment that remembers what was counted, and whether the visitor may count. */
const site = (success = true) => {
  const counted = [];
  return {
    counted,
    CF_VERSION_METADATA: { id: "v1" },
    SITE_ANALYTICS: { writeDataPoint: (point) => counted.push(point) },
    SITE_ANALYTICS_LIMITER: { limit: async () => ({ success }) },
    ASSETS: { fetch: async (request) => new Response(`page ${new URL(request.url).pathname}`) },
  };
};
const view = { event: "Page Viewed", page: "home", language: "ko" };

function report(event, env, { method = "POST", ...headers } = {}) {
  const body = method === "POST" ? JSON.stringify(event) : undefined;
  return worker.fetch(new Request("https://dopedb.dev/api/site-events", {
    method,
    body,
    headers: {
      origin: "https://dopedb.dev",
      "sec-fetch-site": "same-origin",
      "content-length": String(body?.length ?? 0),
      "cf-connecting-ip": "192.0.2.7",
      ...headers,
    },
  }), env);
}

test("a count holds words from the lists and nothing else", async () => {
  assert.deepEqual(count(view), ["Page Viewed", "home", "ko", ""]);
  const download = { event: "Download Clicked", source: "hero", target: "macos_arm64_dmg" };
  assert.deepEqual(count(download), ["Download Clicked", "hero", "macos_arm64_dmg", ""]);
  for (const wrong of [
    null, [], "Page Viewed", {}, { ...view, page: "/ko?from=mail" }, { ...view, visitor: "7" },
    { ...download, target: "https://example.com" }, { event: "Signed In" },
  ]) assert.equal(count(wrong), null, JSON.stringify(wrong));

  const env = site();
  assert.equal((await report(view, env)).status, 204);
  assert.deepEqual(env.counted, [{ indexes: ["Page Viewed"], blobs: count(view), doubles: [1] }]);
});

test("only the site's own pages may count, and not without end", async () => {
  const env = site();
  const status = async (event, headers) => (await report(event, env, headers)).status;
  assert.equal(await status(view, { method: "GET" }), 405);
  assert.equal(await status(view, { origin: "https://example.com" }), 403);
  assert.equal(await status(view, { "sec-fetch-site": "cross-site" }), 403);
  assert.equal(await status({ ...view, page: "x".repeat(600) }), 413);
  assert.equal(await status({ ...view, page: "admin" }), 400);
  assert.equal((await report(view, site(false))).status, 429);
  assert.deepEqual(env.counted, []);
});

test("addresses lead where they should", async () => {
  const open = (address) => worker.fetch(new Request(address), site());
  const moved = await open("https://www.dopedb.dev/ko/privacy?a=1");
  assert.equal(moved.status, 308);
  assert.equal(moved.headers.get("location"), "https://dopedb.dev/ko/privacy?a=1");
  assert.deepEqual(await (await open("https://dopedb.dev/api/deployment")).json(), { service: "dopedb-site", versionId: "v1" });
  assert.equal(await (await open("https://dopedb.dev/ko")).text(), "page /ko");
  assert.equal(await (await open("https://dopedb.dev/google3c3733fc1fdd3ce8.html")).text(), "page /google3c3733fc1fdd3ce8");
});
