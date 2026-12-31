# The site

`dopedb.dev`: static pages in Korean and English, served by one small Worker. There is no
framework, and a page works without JavaScript.

- `pages/*.mjs` return HTML. The Korean and the English of a sentence stand next to each
  other as `t(ko, en)`, so change both.
- `pnpm dev` builds and serves it on this computer, `node build.mjs` builds it and stops on
  a broken link, `node --test` checks the Worker.
- `public/home.js` moves the front page. Its three scenes share one canvas: `stage.js` has the
  camera, the light and the rows of each, `scene.js` draws them, `tables.js` has their letters.
- The first scene stays in place while the page scrolls. The condition for that is in
  `site.css` and in `home.js`. The widths where the columns change are in both too, and in
  `pages/home.mjs` for the stills. Change them together.
- The pictures in `public/shots` are the real app with sample data:
  `python3 scripts/screens.py`. The icons come from `assets/brand/icon.py`
  and then `python3 scripts/icons.py`. Do not edit any by hand.
- `CHROME=/path/to/a/chromium node pictures.mjs` draws the stills in `public/scenes`, for
  browsers that cannot draw a scene, and the pictures of a shared link. Run it after a change
  of a scene, of the first headline or of the request next to it, and build again.
- The colors are those of the app's dark theme. The colors of the environments stay inside
  its screens, next to their names. Its lime is only for what a person approves: the button
  and the rows it changed.
- Say only what the released app does. When the app changes what a page says, publish the
  page together with the release, not before.
- `PRIVACY_FROM` in `pages/legal.mjs` is the day a changed privacy page is published.
- `pages/legal.mjs` still covers the data of the ended service at `app.dopedb.dev`. Remove that
  part when the data is deleted. The part about the app up to 0.8 stays.
- `node deploy.mjs` publishes the committed site. Only report it as published when the
  script says that `dopedb.dev` serves the new version.
