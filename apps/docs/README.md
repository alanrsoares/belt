# belt docs

Static documentation site built with [Zola](https://www.getzola.org/) (single Rust binary, zero Node/Bun dependencies) and published to GitHub Pages.

## Local commands

From the repo root (via `Justfile`):

```sh
just docs-dev      # sync assets, generate llms.txt, and serve locally
just docs-build    # sync assets, generate llms.txt, and build into apps/docs/public
just docs-check    # validate internal links and build
```

Or directly inside `apps/docs/` (run `prepare-docs.sh` first to populate `apps/docs/static/` with the SVGs and `llms.txt` files):

```sh
../../scripts/prepare-docs.sh
zola serve
zola check
zola build
```
