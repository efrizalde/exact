export const contract = `routes nav
  home "/" render=build
  item "/items/:id" render=request
  about "/about" render=build

component App
  state count = 0
  action increment
    count = count + 1
  view
    column
      if top(nav).name == "home"
        link href=path("item", "one") testId="open"
          text "Open item"
      if top(nav).name == "item"
        text "Item" testId="item"
        link href=path("about") testId="about-link"
          text "About"
      if top(nav).name == "about"
        text "About" testId="about"
        link href=path("item", "one") testId="item-link"
          text "Item"
      button press=increment testId="increment"
        text count.toString() testId="count"
      text "End" height=1800
`;

// The loader law's fixture: a contract grown to `count` routes, and the press bookkeeping
// counter a page installs before it loads. Home links to item and to the last declared route,
// which links back to item.
export const sized = (contract, count, {members = 1, params = 0} = {}) => {
  const extras = count - 3 - params;
  const once = (text, anchor) => {
    if (text.split(anchor).length !== 2) throw Error('The law fixture needs one ' + JSON.stringify(anchor));
    return text;
  };
  return once(once(contract, '          text "Open item"\n'), '          text "Item"\n')
    .replace('          text "Open item"\n', `          text "Open item"
        link href=path("extra${extras - 1}") testId="first-last"
          text "Last"
`)
    .replace('  about "/about" render=build\n', '  about "/about" render=build\n' +
      Array.from({length: params}, (_, i) => `  param${i} "/param${i}/:id" render=request\n`).join('') +
      Array.from({length: extras}, (_, i) => `  extra${i} "/extra/${i}" render=build\n`).join(''))
    .replace('          text "Item"\n', `          text "Item"
        link href=path("extra0") testId="extra-link"
          text "Extra"
        link href=path("extra${extras - 1}") testId="last-link"
          text "Last"
      if top(nav).name == "extra0"
${Array.from({length: members}, (_, i) => `        text "Extra 0 member ${i}"${i ? '' : ' testId="extra"'}\n`).join('')}        link href=path("item", "one") testId="extra-item"
          text "Item"
${Array.from({length: extras - 1}, (_, i) => `      if top(nav).name == "extra${i + 1}"
        text "Extra ${i + 1}"${i + 2 === extras ? ` testId="last"
        link href=path("item", "one") testId="last-item"
          text "Item"` : ''}
`).join('')}`);
};
// Counts each kind of bookkeeping call from a press's pointer-down until its navigation ends.
export function countBookkeeping() {
  const kinds = {'Map.get': Map.prototype.get, 'Map.set': Map.prototype.set, 'Map.has': Map.prototype.has,
    'Map.delete': Map.prototype.delete, 'Set.add': Set.prototype.add, 'Set.has': Set.prototype.has,
    'Set.delete': Set.prototype.delete, 'Array.find': Array.prototype.find};
  self.bookkeeping = null;
  for (const [kind, original] of Object.entries(kinds)) {
    const [type, method] = kind.split('.');
    self[type].prototype[method] = function (...args) {
      if (self.bookkeeping) {
        // The router reads its stack through a tab search, and the view patch keys the children it
        // reconciles: work of the router and of the view, kept apart from the loader's.
        const stack = new Error().stack;
        const counted = kind === 'Array.find' && / \[as stack\]/.test(stack) ? 'router stack'
          : /^\s+at (new Map \(<anonymous>\)\n\s+at )?patch /m.test(stack.split('\n').slice(2, 4).join('\n')) ? 'view patch' : kind;
        self.bookkeeping[counted] = (self.bookkeeping[counted] ?? 0) + 1;
      }
      return original.apply(this, args);
    };
  }
  // An array search or iteration counts each visit of its callback, so a scan of every route
  // row is counted by the rows it visits, not as one call.
  for (const method of ['find', 'findIndex', 'findLast', 'findLastIndex', 'some', 'every', 'filter',
    'forEach', 'map', 'flatMap', 'reduce', 'reduceRight']) {
    const original = Array.prototype[method];
    Array.prototype[method] = function (callback, ...rest) {
      if (!self.bookkeeping || typeof callback !== 'function') return original.call(this, callback, ...rest);
      const stack = new Error().stack;
      const kind = / \[as stack\]/.test(stack) ? 'router stack'
        : /^\s+at (routeMove|mint|routeURL|routePathname) /m.test(stack) ? 'router visits'
        : /^\s+at (new Map \(<anonymous>\)\n\s+at )?patch /m.test(stack.split('\n').slice(2, 4).join('\n')) ? 'view patch'
        : 'Array.' + method + ' visits';
      const counted = function (...args) {
        if (self.bookkeeping) self.bookkeeping[kind] = (self.bookkeeping[kind] ?? 0) + 1;
        return callback.apply(this, args);
      };
      return original.call(this, counted, ...rest);
    };
  }
  addEventListener('pointerdown', () => { self.bookkeeping = {}; }, {capture: true});
  const end = () => { self.counted = self.bookkeeping; self.bookkeeping = null; };
  addEventListener('DOMContentLoaded', () => {
    navigation.addEventListener('navigatesuccess', end);
    navigation.addEventListener('navigateerror', end);
  });
}
