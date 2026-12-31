// Draws the stage of the front page with WebGL2: a table whose rows are milled bars, lit from
// behind and above, seen through a lens. It knows nothing about the page. `draw` gets a frame,
// which says where the camera is, how high each row stands and how much light falls on it.
//
// x runs along a row, y is up, and z goes from the last row to the first, away from the
// camera. A row is 26 units deep, as many pixels as a row of the app's own grid.

const ROW = 26;
// A letter on the sheet: the side of its cell, the size of the font, where it starts.
const CELL = 128;
const INK = 88;
const LEFT = 20;
const LINE = 94;
const SHEET = 16;

const COMMON = `#version 300 es
precision highp float;
uniform vec3 uEye, uX, uY, uZ;  // where the camera is, and its axes
uniform vec2 uLens;
uniform sampler2D uRows;        // for each row: how high it stands, how much light it gets
uniform vec4 uKey;              // towards the light, and how far a unit of height throws a shadow
uniform vec4 uBox;              // what the bars reflect: strength, size, share of flat and of high rows
uniform vec3 uPool;             // where the light falls: x, z, radius
uniform vec2 uShade;            // the shadow that lies across the rows: x of its edge, softness
uniform float uFlat;            // 0 is the stage, 1 the even light of the app
const float ROW = ${ROW}.;
const vec3 WARM = vec3(.955, 1.025, .965);

float front(float row) { return -(row + .5) * ROW; }
vec2 bar(float row) { return texelFetch(uRows, ivec2(int(clamp(row, 0., 255.)), 0), 0).rg; }

vec4 seen(vec3 p) {
  vec3 q = p - uEye;
  vec3 v = vec3(dot(q, uX), dot(q, uY), dot(q, uZ));
  return vec4(v.xy * uLens, v.z * 1.002 - 16., v.z);
}

// 1 in the light, less where a higher row behind stands in its way.
float open(float row, float z, float y, float own) {
  float dark = 0.;
  if (own > .5) for (int j = 1; j <= 3; j++) {
    float over = bar(row - float(j)).x - y;
    if (over <= .5) continue;
    float away = front(row - float(j)) - z, reach = over * uKey.w;
    dark = max(dark, (1. - smoothstep(reach * .55, reach * 1.25 + 1., away)) * min(over / 9., 1.));
  }
  return 1. - dark;
}

float light(vec3 p, float row, float own) {
  vec2 d = p.xz - uPool.xy;
  float shade = smoothstep(uShade.x - uShade.y, uShade.x + uShade.y, p.x);
  return exp(-dot(d, d) / (2. * uPool.z * uPool.z)) * (1. - shade) * (own > .5 ? bar(row).y : 1.);
}
`;

const BAR_VERTEX = `${COMMON}
layout(location = 0) in vec3 corner;
layout(location = 1) in vec3 facing;
layout(location = 2) in vec4 slab;  // left, width, row, whether it can rise
out vec3 vAt, vFacing;
flat out vec4 vSlab;
flat out float vTop;
void main() {
  float top = slab.w > .5 ? bar(slab.z).x : 0.;
  vec3 p = vec3(slab.x + corner.x * slab.y, corner.y > .5 ? top : -46., front(slab.z) + .55 + corner.z * (ROW - 1.1));
  vAt = p; vFacing = facing; vSlab = slab; vTop = top;
  gl_Position = seen(p);
}`;

const BAR_FRAGMENT = `${COMMON}
in vec3 vAt, vFacing;
flat in vec4 vSlab;
flat in float vTop;
out vec4 color;
float hash(float n) { return fract(sin(n * 91.7) * 43758.5453); }
vec3 lamp(vec3 d) { return WARM * (uBox.x * exp((max(dot(d, uKey.xyz), 0.) - 1.) / uBox.y) + .010); }
void main() {
  vec3 d = normalize(vAt - uEye), n = vFacing;
  // No two bars lie perfectly level, so each one reflects a little differently.
  if (n.y > .5) n = normalize(vec3((hash(vSlab.z + vSlab.x) - .5) * .016, 1., (hash(vSlab.z * 1.7 + 3.) - .5) * .030));
  float spot = light(vAt, vSlab.z, vSlab.w), lit = open(vSlab.z, vAt.z, vAt.y, vSlab.w);
  float from = vAt.z - front(vSlab.z) - .55;
  vec3 base = vec3(.0078, .0098, .0084), c;
  if (vFacing.y > .5) {
    float edge = min(from, 1.4) / 1.4, up = min(vTop / 20., 1.);
    float glance = .05 + .95 * pow(1. - clamp(dot(-d, n), 0., 1.), 5.);
    c = base * (.22 + 1.5 * max(dot(n, uKey.xyz), 0.) * lit * spot);
    c += lamp(reflect(d, n)) * glance * (.18 + .82 * lit) * mix(.22, 1., spot) * mix(uBox.z, uBox.w, up);
    c += vec3(.19, .205, .19) * (1. - edge) * spot * (.07 + .93 * up) * mix(.4, 1., lit);  // the chamfer
    // In the app a row is flat and ends in a line.
    c = mix(c, mix(vec3(.0242, .0307, .0252), vec3(.0075, .0097, .0080), smoothstep(.1, 1.1, from)), uFlat);
  } else {
    float deep = clamp((vTop - vAt.y) / 20., 0., 1.);
    c = base * (vFacing.z < -.5 ? .55 : .35) * mix(1., .16, deep) * mix(.3, 1.4, spot) + vec3(.012, .0135, .012) * (1. - deep) * spot;
  }
  color = vec4(c, 1.);
}`;

const LETTER_VERTEX = `${COMMON}
layout(location = 0) in vec2 corner;
layout(location = 1) in vec4 place;  // anchor, row, distance from the anchor in em, whether the row can rise
layout(location = 2) in vec3 look;   // quiet, 1 until or 2 since the rows changed, which letter
uniform float uDone;                 // seconds since the person approved, or less than 0
uniform float uHeat;                 // how much lime stays on what has changed
uniform float uEm;
uniform float uNearest;              // the change runs from this row to the back
out vec2 vCell;
out vec4 vInk;
void main() {
  float cell = uEm * ${(CELL / INK).toFixed(5)}, y = place.w > .5 ? bar(place.y).x : 0.;
  vec3 p = vec3(
    place.x + place.z * uEm + (corner.x - ${(LEFT / CELL).toFixed(5)}) * cell,
    y + .12,
    front(place.y) + ROW * .5 - uEm * .355 + (corner.y - ${((CELL - LINE) / CELL).toFixed(5)}) * cell);
  gl_Position = seen(p);
  float age = uDone < 0. ? -1. : uDone - max(uNearest - place.y, 0.) * .011;
  float alpha = look.y == 0. ? 1. : look.y == 1. ? 1. - smoothstep(.06, .2, age) : smoothstep(.18, .4, age);
  float hot = look.y == 2. ? mix(uHeat, 1., exp(-max(age - .9, 0.) * .7)) : 0.;
  float spot = light(p, place.y, place.w), lit = open(place.y, p.z, y, place.w);
  const vec3 LIME = vec3(.62, .90, .148);
  vec3 ink = (look.x == 1. ? vec3(.10, .118, .102) : vec3(.40, .43, .395)) * (1. + y / 20. * 1.15);
  ink = mix(ink, LIME * 1.15, hot) * (.035 + spot) * mix(.35, 1., lit);
  vec3 even = mix(look.x == 1. ? vec3(.18, .21, .18) : vec3(.79, .82, .77), LIME, hot);
  vInk = vec4(mix(ink, even, uFlat), alpha);
  vCell = (vec2(mod(look.z, ${SHEET}.), floor(look.z / ${SHEET}.)) + vec2(corner.x, 1. - corner.y)) / ${SHEET}.;
}`;

const LETTER_FRAGMENT = `#version 300 es
precision highp float;
in vec2 vCell;
in vec4 vInk;
uniform sampler2D uSheet;
out vec4 color;
void main() {
  float a = texture(uSheet, vCell).r * vInk.a;
  color = vec4(vInk.rgb * a, a);
}`;

const LENS_VERTEX = `#version 300 es
layout(location = 0) in vec2 corner;
void main() { gl_Position = vec4(corner, 0., 1.); }`;

// The lens blurs what is out of focus. The rows lie in one plane, so the height on the screen
// is enough to know how far away a point is. Then the edges fade into the page.
const LENS_FRAGMENT = `#version 300 es
precision highp float;
uniform sampler2D uPicture;
uniform vec2 uSize, uTilt;     // the picture in pixels; sine and cosine of the camera's pitch
uniform float uTall, uHigh;    // the lens, and how high the camera is
uniform vec3 uBlur;            // the distance in focus, strength, most
uniform vec3 uPage;
uniform vec4 uDim;             // from, to, tilt at the lower edge; width at the left edge
uniform vec3 uTop;             // from, to, strength at the upper edge
uniform float uFlat, uOpen, uOut;
uniform vec4 uKeep;            // while uOut grows, only this part of the picture stays
out vec4 color;
float blur(float y) {
  float at = (y / uSize.y * 2. - 1.) / uTall, down = uTilt.x - at * uTilt.y;
  if (down < .02) return uBlur.z;
  float away = uHigh / down;
  return min(uBlur.y * abs(away - uBlur.x) / away, uBlur.z);
}
float noise(vec2 p) {
  vec3 q = fract(vec3(p.xyx) * .1031);
  q += dot(q, q.yzx + 33.33);
  return fract((q.x + q.y) * q.z);
}
void main() {
  vec2 at = gl_FragCoord.xy, s = at / uSize;
  float reach = blur(at.y), turn = noise(at) * 6.2832, weight = 0.;
  vec3 c = vec3(0.);
  int taps = reach < .7 ? 1 : 56;
  for (int i = 0; i < taps; i++) {
    float k = taps == 1 ? 0. : sqrt((float(i) + .5) / float(taps)) * reach, a = float(i) * 2.39996 + turn;
    vec2 o = vec2(cos(a), sin(a)) * k;
    float w = smoothstep(-1.5, 1.5, blur(at.y + o.y) - k + 1.);
    c += texture(uPicture, (at + o) / uSize).rgb * w;
    weight += w;
  }
  c /= max(weight, .001);
  float shown = smoothstep(uDim.x, uDim.y, s.y + uDim.z * (s.x - .5)) * smoothstep(-.02, uDim.w, s.x);
  shown *= 1. - smoothstep(uTop.x, uTop.y, s.y) * uTop.z;
  vec2 off = max(max(uKeep.xy - at, at - uKeep.zw), 0.);
  float kept = 1. - uOut * smoothstep(0., mix(uSize.y * .12, 6., uOut * uOut), length(off));
  c = mix(uPage, c, mix(shown, 1., uOpen) * kept);
  c = c / (1. + c * .35 * (1. - uFlat));
  c = mix(c * 12.92, 1.055 * pow(max(c, 0.), vec3(1. / 2.4)) - .055, step(.0031308, c));
  color = vec4(c + (noise(at + 7.) - .5) * (2.4 / 255.), 1.);
}`;

/** The five sides of a bar that can be seen: a corner and where that side faces. */
const BAR = [
  [[0, 1, 0], [1, 1, 0], [1, 1, 1], [0, 1, 1], [0, 1, 0]],
  [[0, 0, 0], [1, 0, 0], [1, 1, 0], [0, 1, 0], [0, 0, -1]],
  [[0, 0, 0], [0, 1, 0], [0, 1, 1], [0, 0, 1], [-1, 0, 0]],
  [[1, 0, 0], [1, 0, 1], [1, 1, 1], [1, 1, 0], [1, 0, 0]],
].flatMap(([a, b, c, d, facing]) => [a, b, c, a, c, d].flatMap((corner) => [...corner, ...facing]));

/** Every letter the tables use, drawn once in the site's own typefaces. */
async function sheet(shapes) {
  const plain = (shape) => shape.at(-1);
  const hangul = (shape) => plain(shape) > "\u2fff";
  await Promise.all([
    document.fonts.load(`500 ${INK}px "Geist Mono"`),
    document.fonts.load(`500 ${INK}px "Pretendard Variable"`, shapes.filter(hangul).join("") || "A"),
  ]);
  const canvas = document.createElement("canvas");
  canvas.width = canvas.height = CELL * SHEET;
  const pen = canvas.getContext("2d");
  pen.fillStyle = "#fff";
  shapes.forEach((shape, i) => {
    const slant = shape.length > 1 ? "italic " : "";
    pen.font = `${slant}${hangul(shape) ? 500 : 480} ${INK}px "${hangul(shape) ? "Pretendard Variable" : "Geist Mono"}"`;
    pen.fillText(plain(shape), (i % SHEET) * CELL + LEFT, Math.floor(i / SHEET) * CELL + LINE);
  });
  return canvas;
}

/**
 * Prepares `canvas` for these tables, or returns null where a graphics card cannot draw them.
 * A frame names the table it shows; `rows` holds two numbers for each of 256 rows.
 */
export async function scene(canvas, tables) {
  const gl = canvas.getContext("webgl2", {
    alpha: false, antialias: false, powerPreference: "high-performance", failIfMajorPerformanceCaveat: true,
  });
  if (!gl) return null;
  const deep = gl.getExtension("EXT_color_buffer_float") || gl.getExtension("EXT_color_buffer_half_float");

  function program(vertex, fragment) {
    const made = gl.createProgram();
    for (const [kind, source] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
      const shader = gl.createShader(kind);
      gl.shaderSource(shader, source);
      gl.compileShader(shader);
      gl.attachShader(made, shader);
    }
    gl.linkProgram(made);
    if (!gl.getProgramParameter(made, gl.LINK_STATUS)) {
      const said = gl.getAttachedShaders(made).map((shader) => gl.getShaderInfoLog(shader)).join("\n");
      throw new Error(said || gl.getProgramInfoLog(made));
    }
    const places = new Map();
    const place = (name) => {
      if (!places.has(name)) places.set(name, gl.getUniformLocation(made, name));
      return places.get(name);
    };
    /** Numbers and lists go to uniforms of that many parts, textures to `[unit]`. */
    return (values) => {
      gl.useProgram(made);
      for (const [name, value] of Object.entries(values)) {
        if (name === "uRows" || name === "uSheet" || name === "uPicture") gl.uniform1i(place(name), value);
        else if (typeof value === "number") gl.uniform1f(place(name), value);
        else gl[`uniform${value.length}fv`](place(name), value);
      }
    };
  }
  const bars = program(BAR_VERTEX, BAR_FRAGMENT);
  const text = program(LETTER_VERTEX, LETTER_FRAGMENT);
  const lens = program(LENS_VERTEX, LENS_FRAGMENT);

  function texture(unit, near, far = near) {
    const made = gl.createTexture();
    gl.activeTexture(gl.TEXTURE0 + unit);
    gl.bindTexture(gl.TEXTURE_2D, made);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, near);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, far);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
    return made;
  }
  const [SHEET_UNIT, ROWS_UNIT, PICTURE_UNIT] = [0, 1, 2];
  const shapes = [...new Set(Object.values(tables).flatMap(({ letters }) => letters.map(({ shape }) => shape)))];
  const letters = await sheet(shapes);
  texture(SHEET_UNIT, gl.LINEAR, gl.LINEAR_MIPMAP_LINEAR);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.R8, gl.RED, gl.UNSIGNED_BYTE, letters);
  gl.generateMipmap(gl.TEXTURE_2D);
  const slanted = gl.getExtension("EXT_texture_filter_anisotropic");
  if (slanted) gl.texParameterf(gl.TEXTURE_2D, slanted.TEXTURE_MAX_ANISOTROPY_EXT, Math.min(16, gl.getParameter(slanted.MAX_TEXTURE_MAX_ANISOTROPY_EXT)));
  texture(ROWS_UNIT, gl.NEAREST);
  gl.texImage2D(gl.TEXTURE_2D, 0, gl.RG32F, 256, 1, 0, gl.RG, gl.FLOAT, null);
  const picture = texture(PICTURE_UNIT, gl.LINEAR);

  function fill(data) {
    gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
    gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(data), gl.STATIC_DRAW);
  }
  function attribute(slot, parts, stride, from, each) {
    gl.enableVertexAttribArray(slot);
    gl.vertexAttribPointer(slot, parts, gl.FLOAT, false, stride * 4, from * 4);
    gl.vertexAttribDivisor(slot, each);
  }
  /** What is in the buffers of one kind of thing. */
  function shape(make) {
    const made = gl.createVertexArray();
    gl.bindVertexArray(made);
    make();
    return made;
  }
  const kept = Object.fromEntries(Object.entries(tables).map(([name, table]) => [name, {
    bars: table.bars.length,
    letters: table.letters.length,
    solid: shape(() => {
      fill(BAR);
      attribute(0, 3, 6, 0, 0);
      attribute(1, 3, 6, 3, 0);
      fill(table.bars.flat());
      attribute(2, 4, 4, 0, 1);
    }),
    written: shape(() => {
      fill([0, 0, 1, 0, 0, 1, 1, 1]);
      attribute(0, 2, 2, 0, 0);
      fill(table.letters.flatMap((letter) => [
        letter.anchor, letter.row, letter.at, Number(letter.own),
        Number(letter.quiet), letter.phase, shapes.indexOf(letter.shape),
      ]));
      attribute(1, 4, 7, 0, 1);
      attribute(2, 3, 7, 4, 1);
    }),
  }]));
  const whole = shape(() => {
    fill([-1, -1, 3, -1, -1, 3]);
    attribute(0, 2, 2, 0, 0);
  });

  // Drawn with several samples a pixel, then put together in a texture for the lens.
  const [fine, flat] = [gl.createFramebuffer(), gl.createFramebuffer()];
  const [paint, depth] = [gl.createRenderbuffer(), gl.createRenderbuffer()];
  const format = deep ? gl.RGBA16F : gl.RGBA8;
  const samples = Math.min(4, gl.getParameter(gl.MAX_SAMPLES));
  function resize(width, height) {
    canvas.width = width;
    canvas.height = height;
    gl.activeTexture(gl.TEXTURE0 + PICTURE_UNIT);
    gl.texImage2D(gl.TEXTURE_2D, 0, format, width, height, 0, gl.RGBA, deep ? gl.HALF_FLOAT : gl.UNSIGNED_BYTE, null);
    gl.bindFramebuffer(gl.FRAMEBUFFER, flat);
    gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, picture, 0);
    gl.bindFramebuffer(gl.FRAMEBUFFER, fine);
    for (const [buffer, kind, slot] of [[paint, format, gl.COLOR_ATTACHMENT0], [depth, gl.DEPTH_COMPONENT24, gl.DEPTH_ATTACHMENT]]) {
      gl.bindRenderbuffer(gl.RENDERBUFFER, buffer);
      gl.renderbufferStorageMultisample(gl.RENDERBUFFER, samples, kind, width, height);
      gl.framebufferRenderbuffer(gl.FRAMEBUFFER, slot, gl.RENDERBUFFER, buffer);
    }
  }

  /** `width` and `height` are the canvas in CSS pixels, `sharp` the pixels in each of them. */
  return function draw({ table, camera, rows, light, letter, lens: glass, edge }, width, height, sharp) {
    const size = [Math.round(width * sharp), Math.round(height * sharp)];
    if (!size[0] || !size[1] || gl.isContextLost()) return;
    if (size[0] !== canvas.width || size[1] !== canvas.height) resize(...size);
    gl.activeTexture(gl.TEXTURE0 + ROWS_UNIT);
    gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 256, 1, gl.RG, gl.FLOAT, rows);

    const { bars: many, letters: count, solid, written } = kept[table];
    const common = {
      uEye: camera.eye, uX: camera.x, uY: camera.y, uZ: camera.z,
      uLens: [camera.lens * height / width, camera.lens],
      uRows: ROWS_UNIT, uKey: light.key, uPool: light.pool, uShade: light.shade, uFlat: light.flat,
    };
    gl.bindFramebuffer(gl.FRAMEBUFFER, fine);
    gl.viewport(0, 0, ...size);
    gl.depthMask(true);
    gl.clearColor(...edge.page, 1);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    bars({ ...common, uBox: light.box });
    gl.bindVertexArray(solid);
    gl.drawArraysInstanced(gl.TRIANGLES, 0, 24, many);
    text({ ...common, uSheet: SHEET_UNIT, uDone: letter.done, uHeat: letter.heat, uEm: letter.em, uNearest: letter.nearest });
    gl.bindVertexArray(written);
    gl.depthMask(false);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    gl.disable(gl.BLEND);
    gl.disable(gl.DEPTH_TEST);

    gl.bindFramebuffer(gl.READ_FRAMEBUFFER, fine);
    gl.bindFramebuffer(gl.DRAW_FRAMEBUFFER, flat);
    gl.blitFramebuffer(0, 0, ...size, 0, 0, ...size, gl.COLOR_BUFFER_BIT, gl.NEAREST);
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    const grain = size[1] / 900;
    lens({
      uPicture: PICTURE_UNIT, uSize: size, uTilt: camera.tilt, uTall: camera.lens, uHigh: camera.eye[1],
      uBlur: [glass.focus, glass.strength * grain, glass.most * grain],
      uPage: edge.page, uDim: edge.dim, uTop: edge.top, uFlat: light.flat,
      uOpen: edge.open, uOut: edge.out, uKeep: edge.keep.map((at) => at * sharp),
    });
    gl.bindVertexArray(whole);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  };
}
