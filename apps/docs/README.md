# @belt/docs

Static docs site for [belt](https://github.com/alanrsoares/belt), built with
[Astro Starlight](https://starlight.astro.build) and deployed to GitHub Pages
by `.github/workflows/docs.yml`.

## Layout

- `src/content/docs/` — Markdown pages (landing + one per tool).
- `public/` — static assets served as-is (logo, favicon).
- `astro.config.mjs` — Starlight config. `GITHUB_PAGES=true` sets the base
  path to `/belt` so the same build serves locally and on Pages.

## Local dev

```sh
bun install
bun run dev          # http://localhost:4321
bun run build        # static output in dist/
bun run preview      # serve the built dist/
```

Or via the repo's Justfile:

```sh
just docs-install
just docs-dev
just docs-build
```

## Deploy

Merging to `main` triggers `.github/workflows/docs.yml`, which builds with
`GITHUB_PAGES=true` and pushes `dist/` to GitHub Pages. No further setup —
the workflow requests `pages: write` and `id-token: write` permissions.

If this is the first Pages deploy for the repo, enable **Pages → Source →
GitHub Actions** once in the repo settings; subsequent pushes are automatic.
