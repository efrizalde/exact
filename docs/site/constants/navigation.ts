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
        description: 'Build exactly what you want. Ultra high speed native apps across web, iOS, macOS, Android, Windows, Linux, and more. Complete control over every detail. Built for agents.',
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
        description: 'Install the exact command, create an app from Hello and run it on each platform your computer can build for.',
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
        route: 'iosHaptics',
        path: '/docs/learn/ios-haptics',
        source: 'site/pages/ios-haptics.md',
        description: 'Bind iOS haptic cues to custom AHAP files in app.json, validate patterns with exact check ios, and fall back cleanly to UIKit.',
      },
      {
        route: 'testing',
        path: '/docs/learn/testing',
        source: 'site/pages/testing.md',
        description: 'Write Contract tests, run them without a device, and let exact verify walk every screen and request.',
      },
    ],
  },
  {
    title: 'Games',
    tab: 'learn',
    pages: [
      {
        route: 'game',
        path: '/docs/learn/games',
        source: '@main/game/GUIDE.md',
        description: 'Create a Rust game, simulate it one tick at a time and verify its behavior.',
      },
      {
        route: 'gamesSpatial',
        path: '/docs/learn/games-3d',
        source: '@main/game/guide/SPATIAL.md',
        description: 'Build 3D compound bodies, sealed meshes, calibrated lighting and per-view culling in Exact games.',
      },
      {
        route: 'aseprite',
        path: '/docs/learn/aseprite',
        source: '@main/game/asset-bake/ASEPRITE.md',
        description: 'Import Aseprite sprite sheets, layered outfits, animation timelines and pivot or hitbox channels into a game.',
      },
      {
        route: 'twoFinger',
        path: '/docs/learn/two-finger-input',
        source: '@main/game/guide/TWO-FINGER.md',
        description: 'Let a game world on iOS read two contacts in one view, so one thumb steers while the other jumps.',
      },
    ],
  },
  {
    title: 'Platforms',
    tab: 'learn',
    pages: [
      {
        route: 'platforms',
        path: '/docs/platforms',
        source: 'site/pages/platforms/index.md',
        description: 'Compare the platforms Exact builds for, what each one needs and what waits until after the beta.',
      },
      {
        route: 'platformIos',
        path: '/docs/platforms/ios',
        source: 'site/pages/platforms/ios.md',
        description: 'Run an app in the iOS Simulator with live reload, and set its bundle identity and oldest iOS version.',
      },
      {
        route: 'platformAndroid',
        path: '/docs/platforms/android',
        source: 'site/pages/platforms/android.md',
        description: 'Build an Android APK, install it on an emulator or phone and see what Android shows today.',
      },
      {
        route: 'platformMacos',
        path: '/docs/platforms/macos',
        source: 'site/pages/platforms/macos.md',
        description: 'Run a native macOS app while you edit, then build it, sign it and notarize it for sharing.',
      },
      {
        route: 'platformLinux',
        path: '/docs/platforms/linux',
        source: 'site/pages/platforms/linux.md',
        description: 'Check an app against the Linux alpha, then run it in a GTK 4 window and package it for Debian.',
      },
      {
        route: 'platformWindows',
        path: '/docs/platforms/windows',
        source: 'site/pages/platforms/windows.md',
        description: 'Compile an app to a plan and open it in the Windows preview, a Win32 window drawn by the CPU painter.',
      },
      {
        route: 'platformTerminal',
        path: '/docs/platforms/terminal',
        source: 'site/pages/platforms/terminal.md',
        description: 'Write a view in character cells, run it in a terminal with live reload and build one executable.',
      },
    ],
  },
  {
    title: 'Modules',
    tab: 'learn',
    pages: [
      {
        route: 'packages',
        path: '/docs/packages',
        source: '@main/modules/PACKAGES.md',
        description: 'Add a standard @exact package to an app and call its operations from Contract.',
      },
      {
        route: 'builtins',
        path: '/docs/builtins',
        source: '@main/modules/BUILTINS.md',
        description: 'Read the time and screen size, open links, copy text and keep the screen on without a package.',
      },
      {
        route: 'modules',
        path: '/docs/modules',
        source: '@main/modules/AUTHORING.md',
        description: 'Define an interface in Contract and implement it on each host.',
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
      {
        route: 'shop',
        path: '/docs/examples/shop',
        source: 'site/pages/shop.md',
        description: 'Browse a shop app with collections, search, products and a cart, and answer its requests from files.',
      },
      {
        route: 'sdui',
        path: '/docs/examples/sdui',
        source: 'site/pages/sdui.md',
        description: 'Run the server-driven UI demo: screens and widgets a server streams, and a sandboxed web artifact.',
      },
      {
        route: 'terminalHarness',
        path: '/docs/examples/terminal-harness',
        source: 'site/pages/terminal-harness.md',
        description: 'Run a terminal app that reloads its Contract layout and TypeScript while it keeps its scrollback.',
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
        split: true,
        sectionDescriptions: {
          'help-and-feedback': 'Print help, the version and the operation table, explain a diagnostic ID, list the designs that govern a path, and send authoring feedback.',
          'set-up-and-develop': 'Check host prerequisites, move the toolchain pin, serve an app with live reload, create native modules and print the Exact 2 migration checklist.',
          'check-format-and-fix': 'Check Contract files and host admission, format a Contract file, and apply the machine-applicable fixes from diagnostic records.',
          'drive-a-session': "Open a URL in the app's session, press, type, go back, scroll, advance the clock, wait for a condition, read screen text and close the session.",
          'inspect-and-edit': 'Select a node, trace it to its source, read its styles and tokens, set a Forma token or a style literal, and undo the last source edit.',
          'requests-records-and-checkpoints': "List and answer the app's outstanding requests, read what turns did and why, read or reopen a checkpoint, and list leases and long-running work.",
          'studio-scenarios': 'Declare Studio scenarios, make them live, send them input and token edits, refresh stale previews and read the board as JSON.',
          'test-and-verify': "Run authored Contract tests in fresh hostless sessions, and check an app's hostless facts to print a receipt.",
          'build-and-release': 'Build for the web, Mac or Linux, export mobile packages, inspect, sign or stage a mobile release, publish updates and resolve fault records.',
        },
      },
      {
        route: 'diagnostics',
        path: '/docs/reference/diagnostics',
        source: '@main/diag/REFERENCE.md',
        description: 'Find an error by its diagnostic ID and compare failing and corrected examples.',
        split: true,
        sectionDescriptions: {
          'command-line': 'Refusals from the command parser, output and internal CLI errors, and the IDs that explain, governs and feedback report, each with a failing command and its fix.',
          compiler: 'Contract compiler findings: a read after an assignment, controls with no accessible name, press on a non-control, list-step limits and inherited Forma dials.',
          'checks-and-fixes': 'What check, fmt, fix and verify report: compiler errors and warnings, unformatted files, fixes that cannot apply and facts the app does not hold.',
          sessions: 'Refusals from a running session: no app or session, a missing test ID or selection, a stale or refused edit, a missed wait and checkpoint replays.',
          'studio-boards': 'Studio board refusals: an unknown or duplicate scenario, no launcher for its host, the live bound, a selection that does not reproduce and a refused token edit.',
          'development-and-delivery': 'Refusals from dev, build and push: no app to serve, missing build prerequisites, signing or producers, iOS stamping, and OTA updates that cannot publish.',
        },
      },
      {
        route: 'compilerDiagnostics',
        path: '/docs/reference/compiler-diagnostics',
        source: '@main/contract/reference/DIAGNOSTICS.md',
        description: 'Find a Contract compiler error by its ID and see a program the compiler refuses with it.',
        split: true,
        sectionDescriptions: {
          syntax: 'Parse errors: unquoted values with units, misplaced provide, slot and task forms, duplicate declarations, retired keywords and method forms, and expressions nested too deep.',
          types: 'Type errors: unknown names, fields and functions, wrong argument counts and types, records, persisted slots, task keys, callbacks, let bindings and branches that disagree.',
          analysis: 'Analysis errors: an unknown action, handler and action arity, props or routes outside the root, and task gates or sequences that read the clock.',
          routes: 'Route errors: duplicate, shadowed and invalid patterns, a parent parameter a route cannot supply, the first tab root, unknown routes and computed paths.',
          lowering: 'Lowering errors: unknown tags, attributes and classes, attribute values and types, timers, styles and keyframes, route placement, iframes, tables and resource options.',
          'imports-and-blocks': 'Imports of files that are not Contract or that need their own path, and the bodies of task, sequence and style blocks.',
          'first-frame': 'Errors from baking the first frame: a declared field that exactViewport, exactPage, exactTransport or a MIDI port does not answer.',
        },
      },
      {
        route: 'contractFunctions',
        path: '/docs/reference/contract-functions',
        source: '@main/contract/reference/docs/contract-grammar.md',
        description: 'Look up each standard Contract function with its result and an example, and the forms that read and write a collection.',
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
      {
        route: 'appManifest',
        path: '/docs/reference/app-json',
        source: '@main/contract/reference/APP-JSON.md',
        description: 'Look up every top-level app.json key, the capabilities a module requires and the grant lines a data module declares.',
        split: true,
        sectionDescriptions: {
          'identity-and-install': "Set the app's identity, name, icons, launch colors, appearance and store categories in app.json.",
          'system-integration': 'Declare shortcuts, URL schemes, file types, share targets, widgets, Live Activities and in-app purchases.',
          'packages-and-modules': 'Name the packages and native modules an app links, their settings, hatch words and data attributes.',
          'module-capabilities': 'Grant a module capability such as the camera, the clipboard or push notifications in app.json.',
          'grant-lines': 'Check which grants work in named TypeScript sources and look up the syntax for data module grants.',
          'device-grants': 'Look up the purpose key, iOS usage descriptions and Android permissions for each device grant.',
          'data-build-and-run': 'Configure build settings, string tables, TypeScript and Rust placement, app commands and sign-in.',
          'hosts-and-release': 'Set per-platform host settings, install methods and the update channel, and leave toolchain keys alone.',
          'static-web-build': 'Tune the static web build: route publication, pre-rendered entries, drawers, settings and shortcuts.',
        },
      },
      {
        route: 'gameInput',
        path: '/docs/reference/game-input',
        source: '@main/web/GAME-INPUT.md',
        description: 'Handle message queue limits, capacity signals and per-send input acceptance outcomes on web game mounts.',
      },
      {
        route: 'replay',
        path: '/docs/reference/replay',
        source: '@main/game/replay/REPLAY.md',
        description: 'Look up how a game recording is kept, the capsule format and every replay and rollback refusal.',
      },
      {
        route: 'security',
        path: '/docs/reference/security',
        source: '@main/security-philosophy.md',
        description: 'Read the threat model, trust boundaries and the security controls that run today, and what is still planned.',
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
        description: 'Choose where code goes, drive a running app from the terminal, and check Contract from an MCP client.',
      },
      {
        route: 'contractCard',
        path: '/docs/agents/contract-card',
        source: '@main/contract/reference/CARD.md',
        description: 'Every Contract function, tag, part and test step on one page, as contract vocab prints it.',
      },
    ],
  },
];

export const searchSuggestions: { title: string; routes: string[] }[] = [
  { title: 'Get started', routes: ['startHere', 'startHereSite', 'migration'] },
  { title: 'Learn', routes: ['contractForHumans', 'platforms', 'data', 'interactions', 'forma', 'motion', 'packages', 'modules'] },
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
    description: 'Install the exact command, create an app from Hello and run it on each platform your computer can build for.',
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
