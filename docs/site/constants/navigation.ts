export type NavPage = {
  route: string;
  path: string;
  source: string;
  movedSectionsFrom?: string;
  description?: string;
  split?: boolean;
  sectionDescriptions?: Record<string, string>;
  hidden?: boolean;
  landing?: boolean;
};

export type NavTab = 'home' | 'learn' | 'reference';

export type NavSection = {
  title: string;
  tab: NavTab;
  card?: { title: string; description: string };
  pages: NavPage[];
};

export const sections: NavSection[] = [
  {
    title: 'Home',
    tab: 'home',
    pages: [
      {
        route: 'docs',
        path: '/docs',
        source: 'site/pages/home.md',
        landing: true,
        description: 'Build apps with Exact for the web, iOS and Android. Start with a working example, then add data, interactions and native features.',
      },
      {
        route: 'home',
        path: '/',
        source: 'site/pages/root.md',
        landing: true,
        description: 'Exact is an app framework from Expo for the web, iOS and Android.',
      },
    ],
  },
  {
    title: 'Get started',
    tab: 'home',
    pages: [
      {
        route: 'startHere',
        path: '/docs/start',
        source: 'site/pages/start.md',
        description: 'Build the Hello example from a fresh checkout and open the result in your browser.',
      },
      {
        route: 'startHereSite',
        path: '/docs/start-site',
        source: '@main/web/AUTHORING.md',
        description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
      },
      {
        route: 'migration',
        path: '/docs/migrate',
        source: 'site/pages/migrate.md',
        description: 'Keep an existing app on Exact 2 while you try Exact 3 in a separate checkout.',
      },
    ],
  },
  {
    title: 'Learn',
    tab: 'learn',
    pages: [
      {
        route: 'contractForHumans',
        path: '/docs/learn/contract-for-humans',
        source: 'site/pages/contract.md',
        split: true,
        description: 'Learn Contract, the language of an Exact app, from a first component to routes, data, timers and translated text.',
        sectionDescriptions: {
          'your-first-component': 'Read a counter with one state, one action and a view, then build it, serve it and check a file with the compiler.',
          'files-indentation-and-literals': 'How a Contract file is laid out: blocks and indentation, comments, the two spellings of an element, literal values and imports.',
          'values-and-types': 'Declare and update records, carry values in enum cases, choose a fallback for a missing value and bound the length of a list.',
          'expressions-and-functions': 'Operators, match as an expression, pure functions declared with fn, and the list and string methods with their web names.',
          'state-derives-and-actions': 'Why an action reads the state from before it ran, how let and nested actions work, which settings persist, and the evaluation limits.',
          'views-and-repeated-content': 'Conditions, keyed loops and empty blocks in a view, the values an event passes to an action, named styles, and virtualized lists.',
          'components-providers-and-slots': 'Child components with typed props and action props, per-row state, values passed down with provide and inject, and layouts with slot.',
          'routes-and-overlays': 'Declare screens with routes, draw them with outlet, move with push, back and go, redirect old paths, and open sheets, alerts and menus.',
          'resources-and-mutations': 'Declare HTTP sources, match the Ok, Pending and Failed cases of a resource, send mutations, and read build-time data and collections.',
          'time-and-localization': 'Run timers, read the date with exactTime, format dates and numbers, and check translations with the compiler.',
        },
      },
      {
        route: 'typescript',
        path: '/docs/learn/typescript',
        source: 'site/pages/typescript.md',
        description: 'Export TypeScript functions to Contract, return failures with codes and see what ibex allows.',
      },
      {
        route: 'forma',
        path: '/docs/learn/forma',
        source: 'site/pages/forma.md',
        description: 'Name colours, lengths and app modes in app.forma, check them on each host and edit them while the app runs.',
      },
      {
        route: 'styles',
        path: '/docs/learn/styles',
        source: 'site/pages/styles.md',
        description: 'Reuse styles, style states and parts, bundle fonts, draw symbols and lay out around safe areas and folds.',
      },
      {
        route: 'motion',
        path: '/docs/learn/motion',
        source: 'site/pages/motion.md',
        description: 'Animate changes with transitions and keyframes, respect reduced motion, and add drag, swipe and photo gestures.',
      },
      {
        route: 'studio',
        path: '/docs/learn/studio',
        source: 'site/pages/studio.md',
        description: 'Declare app states in a scenarios file, open them side by side and change a design token on all of them.',
      },
      {
        route: 'data',
        path: '/docs/learn/data',
        source: 'site/pages/data.md',
        description: 'Save settings across launches, keep records in a collection and see which hosts store them.',
      },
      {
        route: 'webData',
        path: '/docs/learn/data-on-the-web',
        movedSectionsFrom: '/docs/learn/data',
        source: '@main/web/DATA.md',
        description: 'Connect a page to files, TypeScript, collections and network requests.',
      },
      {
        route: 'signIn',
        path: '/docs/learn/sign-in',
        source: 'site/pages/sign-in.md',
        description: 'Sign in with OAuth on iOS or a cookie session on the web, and send a token with a request.',
      },
      {
        route: 'interactions',
        path: '/docs/learn/interactions',
        source: 'site/pages/interactions.md',
        description: 'Handle forms, focus, keys, dialogs, menus, scrolling, lists, drags and gestures on each host.',
      },
      {
        route: 'webInteractions',
        path: '/docs/learn/browser-interactions',
        movedSectionsFrom: '/docs/learn/interactions',
        source: '@main/web/INTERACTIONS.md',
        description: 'Build interactive controls with events, state and browser navigation.',
      },
      {
        route: 'modules',
        path: '/docs/modules',
        source: '@main/modules/AUTHORING.md',
        description: 'Define an interface in Contract and implement it on each host.',
      },
      {
        route: 'game',
        path: '/docs/learn/games',
        source: '@main/game/GUIDE.md',
        description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
      },
    ],
  },
  {
    title: 'Examples',
    tab: 'learn',
    pages: [
      {
        route: 'notes',
        path: '/docs/examples/notes',
        source: '@main/apps/notes/README.md',
        description: 'Explore account-specific local storage and offline edits in the Notes app.',
      },
      {
        route: 'stocktake',
        path: '/docs/examples/stocktake',
        source: '@main/apps/stocktake/README.md',
        description: 'Run an inventory app that counts products using a camera or a product code.',
      },
    ],
  },
  {
    title: 'Delivery',
    tab: 'learn',
    pages: [
      {
        route: 'updates',
        path: '/docs/updates',
        source: '@main/toolchain/guides/app.md',
        description: 'Check an app, inspect a release plan and stage a signed mobile update.',
      },
      {
        route: 'store',
        path: '/docs/store',
        source: '@main/toolchain/guides/store.md',
        description: 'Prepare, sign and export iOS and Android packages for distribution.',
      },
    ],
  },
  {
    title: 'Reference',
    tab: 'reference',
    pages: [
      {
        route: 'commands',
        path: '/docs/reference/cli',
        source: '@main/cli/REFERENCE.md',
        description: 'Look up Exact commands, arguments, exit codes and JSON results.',
      },
      {
        route: 'diagnostics',
        path: '/docs/reference/diagnostics',
        source: '@main/diag/REFERENCE.md',
        description: 'Find an error by its diagnostic ID and compare failing and corrected examples.',
      },
      {
        route: 'elements',
        path: '/docs/reference/elements',
        source: '@main/web/ELEMENTS-AND-STYLES.md',
        description: 'Check the elements, attributes and styles the web compiler accepts.',
      },
      {
        route: 'controls',
        path: '/docs/reference/controls',
        source: 'site/pages/controls.md',
        description: 'See which native control each host draws for a button, switch, select or slider, and how to name it.',
      },
      {
        route: 'webBuild',
        path: '/docs/reference/web',
        source: '@main/web/README.md',
        description: 'Inspect a static build, its output files and the checks the web compiler performs.',
      },
    ],
  },
  {
    title: 'Site',
    tab: 'home',
    pages: [
      {
        route: 'components',
        path: '/dev-components',
        source: 'site/fixtures/components.md',
        hidden: true,
        description: 'Every component the site renders, for its tests.',
      },
    ],
  },

  {
    title: 'For AI agents',
    tab: 'home',
    pages: [
      {
        route: 'agents',
        path: '/docs/agents',
        source: 'site/pages/agents.md',
        description: 'Give your coding agent the Exact guides, examples and command reference.',
      },
    ],
  },
];

export const searchSuggestions: { title: string; routes: string[] }[] = [
  { title: 'Get started', routes: ['startHere', 'startHereSite', 'migration'] },
  { title: 'Learn', routes: ['contractForHumans', 'data', 'interactions', 'forma', 'motion', 'modules'] },
  { title: 'Reference', routes: ['commands', 'diagnostics', 'elements', 'controls'] },
];

export const headTitles: Record<string, string> = {
  '/docs/reference/cli': 'Exact command reference',
};

export const tabs: { id: NavTab; title: string; icon: string }[] = [
  { id: 'home', title: 'Home', icon: 'symbol:icon.home' },
  { id: 'learn', title: 'Learn', icon: 'symbol:icon.book' },
  { id: 'reference', title: 'Reference', icon: 'symbol:icon.file' },
];

// Curated cards for the home page's Explore the docs grid (and its Markdown).
export const homeCards: { route: string; path: string; title: string; description: string; icon: string }[] = [
  {
    route: 'startHere',
    path: '/docs/start',
    title: 'Run your first app',
    description: 'Build the Hello example from a fresh checkout and open the result in your browser.',
    icon: 'symbol:icon.home',
  },
  {
    route: 'startHereSite',
    path: '/docs/start-site',
    title: 'Build a website',
    description: 'Create pages, define routes and choose which parts of a website need JavaScript.',
    icon: 'symbol:icon.globe',
  },
  {
    route: 'contractForHumans',
    path: '/docs/learn/contract-for-humans',
    title: 'Learn Contract',
    description: 'Learn the language of an Exact app, from a first component to routes, data and timers.',
    icon: 'symbol:icon.book',
  },
  {
    route: 'game',
    path: '/docs/learn/games',
    title: 'Write a game',
    description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
    icon: 'symbol:icon.layers',
  },
  {
    route: 'modules',
    path: '/docs/modules',
    title: 'Build a module',
    description: 'Define an interface in Contract and implement it on each host.',
    icon: 'symbol:icon.package',
  },
  {
    route: 'commands',
    path: '/docs/reference/cli',
    title: 'CLI reference',
    description: 'Look up Exact commands, arguments, exit codes and JSON results.',
    icon: 'symbol:icon.file',
  },
];

export const agentRows: { title: string; detail: string; anchor: string }[] = [
  { title: 'Start prompt', detail: 'The one file to read first', anchor: 'start-prompt' },
  { title: 'Markdown pages', detail: 'Add .md to any page URL', anchor: 'markdown-pages' },
  { title: 'llms.txt', detail: 'Every page in one index', anchor: 'llmstxt' },
  { title: 'sitemap.md', detail: 'Pages with type and prerequisites', anchor: 'sitemapmd' },
  { title: 'Terminal lookups', detail: 'Command help and diagnostics', anchor: 'terminal-lookups' },
  { title: 'Feedback', detail: 'Record an issue locally', anchor: 'feedback' },
];
