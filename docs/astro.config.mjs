// @ts-check
// kitchen's documentation: Starlight (Astro), built with Bun, in the neuro-kitchen family (the same
// structure as dsp-kitchen's and lucem's docs). Served at https://neuro-kitchen.github.io/kitchen/.
// `docs/plans/` beside this site is the plans in progress, not pages.
import { defineConfig } from 'astro/config';
import starlight from '@astrojs/starlight';

const repo = 'https://github.com/neuro-kitchen/kitchen';

export default defineConfig({
  site: 'https://neuro-kitchen.github.io',
  base: '/kitchen',
  // Fonts and images as files, not data: URIs (a Content-Security-Policy can then say 'self')
  vite: { build: { assetsInlineLimit: 0 } },
  integrations: [
    starlight({
      title: 'kitchen',
      description: 'The shared runtime, contract and interface of the neuro-kitchen apps.',
      social: [{ icon: 'github', label: 'GitHub', href: repo }],
      editLink: { baseUrl: `${repo}/edit/main/docs/` },
      lastUpdated: true,
      customCss: ['@fontsource-variable/ibm-plex-sans', '@fontsource/ibm-plex-mono/400.css', '@fontsource/ibm-plex-mono/600.css', './src/styles/neuro-kitchen.css', './src/styles/theme.css'],
      sidebar: [
        { label: 'Learn', items: ['learn/what-kitchen-is', 'learn/architecture', 'learn/using-kitchen', 'learn/performance-and-data'] },
        {
          label: 'Building an app',
          items: [
            'apps/structure',
            'apps/packages',
            'apps/ops',
            'apps/mvvm',
            'apps/shared-parts',
            'apps/panels',
            'apps/binding',
            'apps/targets',
            'apps/cli-and-tools',
            'apps/rules',
          ],
        },
        {
          label: 'Views and plots',
          items: ['views/overview', 'views/time', 'views/scenes', 'views/charts', 'views/time-panel', 'views/frames', 'views/linking'],
        },
        { label: 'Reference', items: ['reference/crates', 'reference/standard', 'reference/checks'] },
      ],
    }),
  ],
});
