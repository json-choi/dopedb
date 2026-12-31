// The three acts of the stage: where the camera is, where the light falls and how the rows
// move. `first` opens the page and can travel into the app's window. `told` is what an AI
// gets to know. `last` ends the page.
import { scene } from "./scene.js";
import { TOLD, connections, orders } from "./tables.js";

const TURN = Math.PI / 180;
const clamp = (x) => Math.min(Math.max(x, 0), 1);
const smooth = (x) => clamp(x) ** 2 * (3 - 2 * clamp(x));
const mix = (a, b, t) => a + (b - a) * t;

// #0c0f0d, the color of the page, as amounts of light.
const PAGE = [0.00368, 0.00478, 0.00403];
const GLOSS = [1.45, 0.1, 0.4, 1.65];
// Where the grid is in the app: a window 1200 wide, its first column, the line above row 1.
const APP = { width: 1200, left: 309.75, zero: 109.3, letter: 10.45, side: 264, head: 122 };

// The camera sees the point `at` of the table where `on` is: a share of the canvas, or in
// the first act of the card. `pool` is the light, `dim` and `top` fade the edges.
const LOOKS = {
  first: {
    wide: {
      pitch: 40, yaw: -23, high: 670, at: [380, -2028], on: [0.1, -0.25],
      blur: [13, 16], pool: [60, 40, 560], dim: [0.34, 0.74, 0.3, 0.25], top: [0.77, 0.965, 0.92],
    },
    tall: {
      pitch: 40, yaw: -21, high: 760, at: [240, -2010], on: [0.5, -0.12],
      blur: [11, 13], pool: [40, 40, 420], dim: [0.27, 0.46, 0, 0.02], top: [0.79, 0.92, 1],
    },
  },
  told: {
    wide: {
      pitch: 33, yaw: 34, high: 235, at: [24, -1326], on: [0.1, 0.69],
      blur: [13, 16], pool: [120, 10, 400], dim: [0.08, 0.46, -0.42, 0.02], top: [0.66, 0.97, 1],
    },
    tall: {
      pitch: 38, yaw: 28, high: 400, at: [24, -1326], on: [0.07, 0.7],
      blur: [11, 13], pool: [120, 10, 400], dim: [0, 0.3, 0, 0.02], top: [0.6, 0.95, 1],
    },
  },
  last: {
    wide: {
      pitch: 14, yaw: -6, high: 215, at: [420, -2100], on: [0.5, 0.9],
      blur: [13, 16], pool: [0, 240, 560], dim: [0, 0.12, 0, 0.02], top: [0.42, 0.64, 1],
    },
    tall: {
      pitch: 20, yaw: -10, high: 330, at: [330, -2100], on: [0.5, 0.92],
      blur: [11, 13], pool: [0, 200, 480], dim: [0, 0.12, 0, 0.02], top: [0.26, 0.48, 1],
    },
  },
};

function axes(yaw, pitch) {
  const [sy, cy, sp, cp] = [Math.sin(yaw), Math.cos(yaw), Math.sin(pitch), Math.cos(pitch)];
  return { yaw, pitch, x: [cy, 0, -sy], y: [sy * sp, cp, cy * sp], z: [sy * cp, -sp, cy * cp], tilt: [sp, cp] };
}

/** A camera that sees the point `at` of the table at the pixel `on`, turned a little. */
function camera({ pitch, yaw, high, at }, on, width, height, [side, up]) {
  const lens = 1 / Math.tan(15 * TURN);
  const turned = axes((yaw + side) * TURN, (pitch + up) * TURN);
  const h = ((on[0] / width) * 2 - 1) * (width / height) / lens;
  const v = (1 - (on[1] / height) * 2) / lens;
  const ray = [0, 1, 2].map((k) => turned.x[k] * h + turned.y[k] * v + turned.z[k]);
  const away = high / -ray[1];
  return { ...turned, eye: [at[0] - ray[0] * away, high, at[1] - ray[2] * away], at, lens, away };
}

/** On the way from there to straight above the rows of the app's window at `app`. */
function travelling(from, app, width, height, go) {
  if (!go) return from;
  const scale = app.width / APP.width;
  const long = from.eye[1] / from.tilt[0];
  const start = [from.eye[0] + from.z[0] * long, from.eye[2] + from.z[2] * long];
  const end = [(width / 2 - app.left) / scale - APP.left, APP.zero - (height / 2 - app.top) / scale];
  const over = (from.lens * height) / (2 * scale);
  const turned = axes(mix(from.yaw, 0, go), mix(from.pitch, 90 * TURN, go));
  const at = [mix(start[0], end[0], go), mix(start[1], end[1], go)];
  const away = Math.exp(mix(Math.log(long), Math.log(over), go));
  const eye = [at[0] - turned.z[0] * away, turned.tilt[0] * away, at[1] - turned.z[2] * away];
  return { ...from, ...turned, eye, at, away: mix(from.away, over, go) };
}

/** Light from behind the rows, 34 degrees high, a little to one side of the camera. */
function key(yaw) {
  const [side, high] = [22 * TURN + yaw, 34 * TURN];
  return [Math.sin(side) * Math.cos(high), Math.sin(high), Math.cos(side) * Math.cos(high), 1 / Math.tan(high)];
}

const NEAREST = 84;
const LIFT = 26;
// So many seconds after an answer nothing moves any more.
const SETTLED = 9;

/** How high a row stands after the answer. The change runs from the front to the back. */
function height(answer, seconds, row) {
  if (!answer) return 1;
  const t = seconds - Math.max(NEAREST - row, 0) * 0.011;
  if (answer === "no") return 1 - smooth(t / 0.9);
  return 1 + 0.45 * smooth(t / 0.32) * (1 - smooth((t - 0.5) / 0.7)) - smooth((t - 0.95) / 0.95);
}

/**
 * Puts the tables on `canvas`, or returns null where a graphics card cannot draw them.
 * With `calm`, nothing moves by itself.
 */
export async function stage(canvas, lang, calm) {
  const tables = { orders: orders(lang), connections: connections(lang) };
  const draw = await scene(canvas, tables);
  if (!draw) return null;
  const rows = new Float32Array(512);
  // What the page asked for: the act, where things are on the canvas, how far the page has
  // travelled into the window or past the act, and whether the light has narrowed.
  const now = { act: "first", wide: true, size: null, box: null, app: null, travel: 0, pass: 0, narrow: false };
  let [answer, since, earlier, shade] = [null, SETTLED, null, 0];
  let [lean, aim] = [[0, 0], [0, 0]];

  /** How high the rows of the change stand now, on their way from the answer before. */
  function raise(share) {
    const way = smooth(since / 0.3);
    for (const row of tables.orders.raised) {
      const from = way < 1 && earlier ? height(...earlier, row) : 0;
      rows[row * 2] = LIFT * share * mix(from, height(answer, since, row), way);
    }
  }

  /** What the three acts have in common. */
  function frame(table, look, seen) {
    return {
      table, rows, camera: seen,
      light: {
        key: key(seen.yaw), box: GLOSS, shade: [1e5, 1], flat: 0,
        pool: [look.at[0] + look.pool[0], look.at[1] + look.pool[1], look.pool[2]],
      },
      letter: { done: answer === "yes" ? since : -1, heat: 0.5, em: 13, nearest: NEAREST },
      lens: { focus: seen.away, strength: look.blur[0], most: look.blur[1] },
      edge: { page: PAGE, dim: look.dim, top: look.top, open: 0, out: 0, keep: [0, 0, 1e5, 1e5] },
    };
  }

  const acts = {
    first(look, width, tall, turn) {
      const { box, app, travel } = now;
      const go = smooth(travel);
      const on = [box.left + box.width * look.on[0], box.top + box.height * look.on[1]];
      const seen = travelling(camera(look, on, width, tall, turn), app, width, tall, go);
      const settle = 1 - smooth((travel - 0.12) / 0.55);
      raise(settle);
      const made = frame("orders", look, seen);
      if (!go) return made;
      const { light, letter, lens, edge } = made;
      light.pool = [mix(light.pool[0], seen.at[0], go), mix(light.pool[1], seen.at[1], go), light.pool[2]];
      light.flat = smooth((travel - 0.62) / 0.36);
      Object.assign(letter, { heat: 0.5 * settle, em: mix(13, APP.letter, go) });
      Object.assign(lens, { strength: lens.strength * (1 - go), most: lens.most * (1 - go) });
      const scale = app.width / APP.width;
      const [bottom, top] = [tall - app.top - app.height, tall - app.top - APP.head * scale];
      Object.assign(edge, {
        open: smooth((travel - 0.08) / 0.5),
        out: smooth((travel - 0.55) / 0.4),
        keep: [app.left + APP.side * scale, bottom, app.left + app.width, top],
      });
      return made;
    },
    told(look, width, tall, turn) {
      const seen = camera(look, [width * look.on[0], tall * look.on[1]], width, tall, turn);
      const { raised } = tables.connections;
      for (let row = 0; row < 256; row += 1) {
        if (raised.has(row)) rows[row * 2] = 16 * smooth((shade - 0.45) / 0.55);
        else rows[row * 2 + 1] = 1 - 0.97 * smooth(shade / 0.75);
      }
      const made = frame("connections", look, seen);
      made.light.shade = [mix(1400, TOLD, smooth(shade / 0.8)), mix(260, 22, smooth(shade / 0.8))];
      return made;
    },
    last(look, width, tall, turn) {
      const seen = camera(look, [width * look.on[0], tall * look.on[1]], width, tall, turn);
      raise(1);
      return frame("orders", look, seen);
    },
  };

  function paint(quality) {
    const { clientWidth: width, clientHeight: tall } = canvas;
    if (!width || !tall) return;
    // Every row lies flat and in the light until the act says otherwise.
    for (let row = 0; row < 256; row += 1) rows.set([0, 1], row * 2);
    const look = LOOKS[now.act][now.wide ? "wide" : "tall"];
    const turn = [lean[0] * 1.2 + now.pass * 5, lean[1] * 0.8 - now.pass * 2];
    const sharp = Math.min(devicePixelRatio, 2, Math.sqrt(4.4e6 / (width * tall))) * quality;
    draw(acts[now.act](look, width, tall, turn), width, tall, sharp);
  }

  // A slow graphics card gets fewer pixels while something moves, and all of them after.
  let [asked, before, slow, quality, rest] = [false, 0, 0, 1, 0];
  function tick(time) {
    asked = false;
    const step = time - before < 100 ? time - before : 16;
    before = time;
    slow = step > 26 ? slow + 1 : 0;
    if (slow > 8 && quality > 0.65) [quality, slow] = [quality * 0.8, 0];
    const seconds = calm ? SETTLED : Math.min(step / 1000, 0.05);
    since = Math.min(since + seconds, SETTLED);
    if (now.act === "told") shade = clamp(shade + (now.narrow ? seconds : -seconds) / 2.2);
    lean = lean.map((value, i) => value + (aim[i] - value) * (1 - Math.exp(-seconds * 5)));
    paint(quality);
    const busy = since < SETTLED || (now.act === "told" && shade !== Number(now.narrow))
      || lean.some((value, i) => Math.abs(value - aim[i]) > 0.003);
    clearTimeout(rest);
    if (busy) wake();
    else if (quality < 1) rest = setTimeout(paint, 160, 1);
  }
  function wake() {
    if (!asked) requestAnimationFrame(tick);
    asked = true;
  }

  return {
    show(next) {
      const changed = Object.entries(next).some(([name, value]) => JSON.stringify(now[name]) !== JSON.stringify(value));
      const moved = next.act !== undefined && next.act !== now.act;
      Object.assign(now, next);
      if (moved) shade = Number(calm);
      if (changed) wake();
      // In its new place the canvas is empty until it is drawn on.
      if (moved) paint(quality);
    },
    /** The person said "yes" or "no" to the change of the rows, or null to ask again. */
    answer(said) {
      [earlier, answer, since] = [[answer, since], said, 0];
      wake();
    },
    /** Where the pointer is, from -1 to 1 each way. */
    lean(x, y) {
      if (calm) return;
      aim = [x, y];
      wake();
    },
  };
}
