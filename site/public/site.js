// The board of the first screen, the right file for this computer, and the counts.
const board = document.querySelector("[data-board]");
if (board) {
  const choose = (event) => {
    const button = event.target.closest("button");
    if (!button) return;
    for (const other of board.querySelectorAll("button")) other.ariaPressed = String(other === button);
    for (const strip of board.querySelectorAll("[data-strip]")) {
      strip.inert = strip.dataset.strip !== button.dataset.environment;
      strip.querySelector("span").textContent = strip.inert ? "" : button.dataset.place;
    }
  };
  for (const kind of ["pointerover", "focusin", "click"]) board.addEventListener(kind, choose);
}

// An iPad also calls itself a Mac, but has a touch screen.
const platform = navigator.userAgentData?.platform ?? navigator.platform;
const system = /^win/i.test(platform) ? "windows" : /^mac/i.test(platform) && navigator.maxTouchPoints < 2 ? "macos" : null;
const main = document.querySelector("[data-download]");
if (main && system) {
  const file = document.querySelector(`#download [data-file^="${system}"]`);
  main.textContent = main.dataset[system];
  main.href = file.href;
  main.dataset.file = file.dataset.file;
}

/** Tells the site that something was seen or clicked. `worker.mjs` lists all it accepts. */
function count(event) {
  const refused = navigator.globalPrivacyControl || navigator.doNotTrack === "1";
  if (location.origin !== "https://dopedb.dev" || refused) return;
  navigator.sendBeacon("/api/site-events", JSON.stringify(event));
}
const page = document.body.dataset.page;
if (page !== "missing") count({ event: "Page Viewed", page, language: document.documentElement.lang });
document.addEventListener("click", (event) => {
  const link = event.target.closest("[data-file]");
  if (link) count({ event: "Download Clicked", target: link.dataset.file, source: link === main ? "hero" : "download_section" });
});
