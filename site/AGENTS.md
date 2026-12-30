# The site

`dopedb.dev`: static pages in Korean and English, served by one small Worker. There is no
framework, and a page works without JavaScript.

- `pages/*.mjs` return HTML. The Korean and the English of a sentence stand next to each
  other as `t(ko, en)`, so change both.
- `pnpm dev` builds and serves it on this computer, `node build.mjs` builds it and stops on
  a broken link, `node --test` checks the Worker.
- The pictures in `public/shots` are the real app with sample data:
  `python3 scripts/screens.py`. The icons and share cards come from
  `python3 scripts/icons.py`. Do not edit either by hand.
- Color belongs to the four environments. Everything else is neutral, as in the app.
- Say only what the released app does. When the app changes what a page says, publish the
  page together with the release, not before.
- `PRIVACY_FROM` in `pages/legal.mjs` is the day a changed privacy page is published.
- `pages/workspace-service.json` covers the hosted service at `app.dopedb.dev` and DopeDB up
  to 0.8. Delete it, and the sections that show it, when that service is switched off.
- `node deploy.mjs` publishes the committed site. Only report it as published when the
  script says that `dopedb.dev` serves the new version.
