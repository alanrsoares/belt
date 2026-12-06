// @ts-check
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

// GitHub Pages serves a project site under /<repo>. onrails and re-reduced
// flip a GITHUB_PAGES env var in the deploy workflow; we do the same so the
// same config can produce a root-served build for local preview.
const isPages = process.env.GITHUB_PAGES === 'true';

export default defineConfig({
  site: 'https://alanrsoares.github.io',
  base: isPages ? '/belt' : '/',
  trailingSlash: 'ignore',
  integrations: [
    starlight({
      title: 'belt',
      description:
        'Fast, zero-dependency Rust binaries for day-to-day developer workflows.',
      // The wide belt.svg illustration is illegible at nav height, so the
      // header and tab use a compact square buckle mark instead.
      // `logo.src` is resolved relative to the project root (Vite import);
      // `favicon` is a public path, so use the filename only.
      logo: {
        src: './public/logo.svg',
        alt: 'belt',
        replacesTitle: true,
      },
      favicon: 'logo.svg',
      social: [
        {
          icon: 'github',
          label: 'belt on GitHub',
          href: 'https://github.com/alanrsoares/belt',
        },
        {
          icon: 'open-book',
          label: 'Install',
          // Social hrefs are emitted verbatim, so prefix the Pages base here.
          href: isPages ? '/belt/install/' : '/install/',
        },
      ],
      sidebar: [
        {
          label: 'Overview',
          items: [
            { label: 'Welcome', link: '/' },
            { label: 'Install', link: '/install/' },
          ],
        },
        {
          label: 'Tools',
          items: [
            { label: 'belt (dispatcher & MCP)', link: '/tools/belt/' },
            { label: 'portkill', link: '/tools/portkill/' },
            { label: 'jwt', link: '/tools/jwt/' },
            { label: 'fanout', link: '/tools/fanout/' },
            { label: 'webdriver', link: '/tools/webdriver/' },
            { label: 'pr', link: '/tools/pr/' },
          ],
        },
      ],
      // Keep the theme quiet — belt's brand is the SVG mark, not a color wash.
      customCss: ['./src/styles/custom.css'],
    }),
  ],
});
