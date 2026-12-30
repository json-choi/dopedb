// Publishes the committed site, and ends well only when dopedb.dev really serves it.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { setTimeout as sleep } from "node:timers/promises";

const site = import.meta.dirname;
const run = (command, ...args) =>
  execFileSync(command, args, { cwd: site, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] });
const wrangler = (...args) => run("node_modules/.bin/wrangler", ...args);
const stop = (reason) => {
  console.error(reason);
  process.exit(1);
};

if (run("git", "status", "--porcelain", "--", ".").trim()) {
  stop("The site has changes that are not committed. Commit them first, so the public page can be traced.");
}
const commit = run("git", "rev-parse", "HEAD").trim();

const account = readFileSync(`${site}/wrangler.jsonc`, "utf8").match(/"account_id": "(\w+)"/)[1];
const login = JSON.parse(wrangler("whoami", "--json"));
if (!login.accounts?.some(({ id }) => id === account)) {
  stop("Wrangler is not logged in to the Cloudflare account of this site.");
}

run(process.execPath, "build.mjs");
const deployed = wrangler("deploy", "--message", `git-${commit.slice(0, 8)}`);
console.log(deployed);
const version = deployed.match(/Current Version ID:\s+([\w-]{36})/)?.[1];
if (!version) stop("Wrangler did not say which version it uploaded.");

let reason;
for (let attempt = 0; attempt < 10; attempt += 1) {
  const { versions } = JSON.parse(wrangler("deployments", "status", "--json"));
  const served = await fetch(`https://dopedb.dev/api/deployment?expected=${version}`, { cache: "no-store" })
    .then((answer) => answer.json())
    .catch(() => ({}));
  const everyone = versions.length === 1 && versions[0].version_id === version && versions[0].percentage === 100;
  if (everyone && served.versionId === version) {
    console.log(`https://dopedb.dev serves ${version}, built from ${commit}.`);
    process.exit(0);
  }
  reason = `dopedb.dev serves ${served.versionId ?? "nothing readable"} instead of ${version}.`;
  await sleep(3_000);
}
stop(reason);
