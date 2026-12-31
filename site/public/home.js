// What moves on the front page: the scenes, the request one can answer, the window that
// shows the four environments, and the question that production asks.
import { stage } from "./stage.js";

const find = (query, from = document) => from.querySelector(query);
const all = (query, from = document) => [...from.querySelectorAll(query)];
const clamp = (x) => Math.min(Math.max(x, 0), 1);
const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));
const wide = matchMedia("(min-width: 1000px)");
const wider = matchMedia("(min-width: 1240px)");
const calm = matchMedia("(prefers-reduced-motion: reduce)");
// The first act stays in place while the page scrolls. The same condition is in site.css.
const pinned = matchMedia("(min-width: 1000px) and (min-height: 600px) and (prefers-reduced-motion: no-preference) and (scripting: enabled)");

const [first, words, stand, places, frame] =
  [".first", ".words", ".stand", ".places", ".first .window"].map((query) => find(query));
const card = find(".card", stand);
const steps = all("li", places);
const pictures = all("img", frame);
const slots = all(".scene");
const canvas = document.createElement("canvas");
let acts = null;

/** Where something is on the canvas of the first act. */
function box(element) {
  return {
    left: element.offsetLeft - slots[0].offsetLeft, top: element.offsetTop - slots[0].offsetTop,
    width: element.offsetWidth, height: element.offsetHeight,
  };
}

/** How many screens the page has moved through the first act. */
const passed = () => Math.min(Math.max(-first.getBoundingClientRect().top, 0) / innerHeight, first.offsetHeight / innerHeight - 1);

function pick(step) {
  for (const list of [steps, pictures]) list.forEach((element, i) => element.classList.toggle("on", i === step));
  steps.forEach((element, i) => { find("button", element).ariaPressed = String(i === step); });
}

function show(element, share, up) {
  Object.assign(element.style, {
    opacity: share, pointerEvents: share > 0.5 ? "auto" : "none", transform: up ? `translateY(${up.toFixed(1)}px)` : "",
  });
}

/** Everything that follows from how far the page is scrolled. */
function scrolled() {
  const at = pinned.matches ? passed() : 0;
  if (pinned.matches) {
    const leave = clamp(at / 0.42);
    for (const element of [words, stand]) show(element, 1 - leave, -46 * leave);
    slots[0].style.opacity = 1 - smooth((at - 1.12) / 0.2);
    show(frame, smooth((at - 1.01) / 0.1));
    show(places, smooth((at - 1.1) / 0.22), 28 * (1 - smooth((at - 1.1) / 0.3)));
    pick(Math.min(Math.max(Math.floor((at - 1.5) / 0.5), 0), 3));
  }
  if (!acts) return;

  // One canvas serves all three acts. It moves on when nobody can see it where it is.
  const seen = slots.map((slot, i) => {
    const { top, bottom } = slot.getBoundingClientRect();
    return i === 0 && at > 1.33 ? 0 : Math.min(bottom, innerHeight) - Math.max(top, 0);
  });
  let here = slots.indexOf(canvas.parentElement);
  if (seen[here] <= 0) {
    const next = seen.findIndex((height) => height > 0);
    if (next < 0) return;
    here = next;
    slots[here].append(canvas);
    if (!calm.matches) canvas.animate([{ opacity: 0 }, { opacity: 1 }], 500);
  }
  const { top, height } = slots[here].getBoundingClientRect();
  const past = here ? (top + (height - innerHeight) / 2) / innerHeight : -passed() * 0.6;
  const on = box(stand);
  acts.show({
    act: slots[here].dataset.act,
    wide: (here === 1 ? wider : wide).matches,
    size: [canvas.clientWidth, canvas.clientHeight],
    box: { left: on.left + card.offsetLeft, top: on.top + card.offsetTop, width: card.offsetWidth, height: card.offsetHeight },
    app: box(frame),
    travel: clamp((at - 0.04) / 0.98),
    pass: calm.matches || (pinned.matches && !here) ? 0 : Math.min(Math.max(past, -1), 1),
    narrow: calm.matches || top + height / 2 < innerHeight,
  });
}

/** The size of the window or a setting changed: nothing keeps what scrolling gave it. */
function resized() {
  for (const element of [words, stand, places, frame, slots[0]]) element.removeAttribute("style");
  scrolled();
}

const toStep = (i, behavior) => scrollTo({ top: first.offsetTop + innerHeight * (1.75 + i * 0.5), behavior });
steps.forEach((step, i) => {
  find("button", step).addEventListener("click", () => (pinned.matches ? toStep(i, "smooth") : pick(i)));
});
// Whoever comes with the Tab key gets to see what they reach.
first.addEventListener("focusin", ({ target }) => {
  if (!pinned.matches) return;
  const step = steps.findIndex((element) => element.contains(target));
  if (step < 0 && passed() > 0.3) scrollTo({ top: first.offsetTop });
  if (step >= 0 && passed() < 1.3) toStep(step);
});

// The request. Approved, 28 rows change on the stage and in the picture of development.
const [waiting, running] = [find("[data-waiting]"), find("[data-running]")];
const say = find("input", waiting);
const [toast, heard, again, hint] = [".toast", ".heard", ".again", ".note"].map((query) => find(query, stand));
const [before, after] = [pictures[0].src, pictures[0].dataset.after];
let work = 0;
function finish(told, changed, byKey) {
  clearTimeout(work);
  card.style.visibility = hint.style.visibility = "hidden";
  find("code", heard).textContent = told;
  [toast.hidden, heard.hidden, again.hidden] = [!changed, false, false];
  if (byKey) again.focus({ preventScroll: true });
}
find(".approve").addEventListener("click", ({ detail }) => {
  [waiting.hidden, running.hidden] = [true, false];
  if (!detail) find(".stop").focus({ preventScroll: true });
  acts?.answer("yes");
  work = setTimeout(() => {
    pictures[0].src = after;
    finish("The person approved it.\n28 rows changed.", true, !detail);
  }, 900);
});
find(".stop").addEventListener("click", ({ detail }) => {
  acts?.answer("no");
  finish("The query was stopped.\nNothing was changed.", false, !detail);
});
find(".decline").addEventListener("click", ({ detail }) => {
  const note = say.value.trim();
  acts?.answer("no");
  finish(`The person declined this request. Nothing was changed. ${note ? `They said: ${note}` : "Ask them what they would rather do."}`, false, !detail);
});
again.addEventListener("click", ({ detail }) => {
  acts?.answer(null);
  say.value = "";
  pictures[0].src = before;
  card.style.visibility = hint.style.visibility = "";
  [waiting.hidden, running.hidden, toast.hidden, heard.hidden, again.hidden] = [false, true, true, true, true];
  if (!detail) find(".approve").focus({ preventScroll: true });
});

// The question before a change of production.
const dialog = find(".dialog");
const [name, run] = [find("input", dialog), find(".run", dialog)];
const [bar, not, retry] = [".bar", ".not", ".again"].map((query) => find(query, find(".ran")));
function decide(ran) {
  dialog.style.visibility = "hidden";
  [bar.hidden, not.hidden, retry.hidden] = [!ran, ran, false];
  retry.focus({ preventScroll: true });
}
const ready = () => name.value.trim() === name.placeholder;
name.addEventListener("input", () => { run.disabled = !ready(); });
dialog.addEventListener("submit", (event) => {
  event.preventDefault();
  if (ready()) decide(true);
});
for (const button of [find(".cancel", dialog), find(".close", dialog)]) button.addEventListener("click", () => decide(false));
retry.addEventListener("click", () => {
  dialog.reset();
  run.disabled = true;
  dialog.style.visibility = "";
  bar.hidden = not.hidden = retry.hidden = true;
  name.focus({ preventScroll: true });
});
// Without this script none of them would do anything.
for (const control of all(":disabled")) control.disabled = control === run;

// The strip of screens. Its links work by themselves; here they do not move the page.
const strip = find(".strip");
const figures = all("figure", strip);
const links = all(".views nav a");
const lead = () => figures[0].offsetLeft;
links.forEach((link, i) => link.addEventListener("click", (event) => {
  event.preventDefault();
  strip.scrollTo({ left: figures[i].offsetLeft - lead(), behavior: calm.matches ? "auto" : "smooth" });
}));
function strolled() {
  const near = figures.map((figure) => Math.abs(figure.offsetLeft - lead() - strip.scrollLeft));
  links.forEach((link, i) => link.classList.toggle("on", near[i] === Math.min(...near)));
}
strip.addEventListener("scroll", strolled, { passive: true });

// The pictures of the window are loaded when the first screen has all it needs.
const near = () => frame.classList.add("near");
addEventListener("scroll", near, { passive: true, once: true });
addEventListener("load", () => setTimeout(near, 2000));

addEventListener("scroll", scrolled, { passive: true });
addEventListener("resize", resized);
for (const setting of [pinned, wide, wider]) setting.addEventListener("change", resized);
if (matchMedia("(hover: hover)").matches) {
  addEventListener("pointermove", ({ clientX, clientY }) => acts?.lean((clientX / innerWidth) * 2 - 1, (clientY / innerHeight) * 2 - 1));
}
pick(0);
strolled();
scrolled();

/** The same pictures that a browser without scripts gets. */
function still() {
  acts = null;
  for (const slot of slots) if (find("noscript", slot)) slot.innerHTML = find("noscript", slot).textContent;
}
canvas.setAttribute("aria-hidden", "true");
canvas.addEventListener("webglcontextlost", still);
slots[0].append(canvas);
acts = await stage(canvas, document.documentElement.lang, calm.matches).catch((error) => console.error(error));
if (acts) scrolled();
else still();
