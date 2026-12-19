export const literalSource = (options = {}) => {
  const {query = false, visit = false, status = false, collision = false, shared = false,
    one = false, scroller = false, parameter = false, quiet = false, draft = false, nested = false} = options;
  const path = collision || (parameter ? '/b/:id' : '/b');
  return `routes nav
  home "/" render=build
${one ? '' : `${nested ? "    " : "  "}item "${path}" render=${parameter ? "request" : "build"}\n`}component App
  state count = 0
  action increment
    count = count + 1
${parameter ? '    nav = go(nav, path("item", "two"))\n' : ''}  action follow(url: string)
    nav = go(nav, url)
${draft ? `  state draft = ""
  action edit(value: string)
    draft = value
` : ''}  view
    ${scroller ? 'scroll height=160 overflow="auto"' : 'column'} navigationKey=top(nav).id.toString() navigate=follow
      if top(nav).name == "home"
${status ? '        head title="Retry" description="Try later" status=503\n' : ''}${query ? '        text searchParam(top(nav), "q") testId="query"\n' : ''}${visit ? '        text top(nav).id.toString() testId="visit"\n' : ''}${visit && query ? '        link href="/?q=next" testId="next"\n          text "Next"\n' : ''}${draft ? '        input value=draft input=edit autocomplete="off" aria-label="Draft" testId="draft"\n        text draft height=24 min-height=24 testId="draft-text"\n' : ''}${quiet ? '' : '        button press=increment testId="increment"\n          text count.toString() testId="count"\n'}${one || collision ? '' : `        link href=path("item"${parameter ? ', "one"' : ''}) testId="open"
          text "Open item"
`}${one ? '' : `      if top(nav).name == "item"
        head title="Item" description="An item"
        text "Item" testId="item"
        link href=path("home") testId="home"
          text "Home"
${shared ? '        text count.toString() testId="destination-count"\n' : ''}${quiet ? '        button press=increment\n          text count.toString()\n' : ''}`}      text "End" height=1800
`;
};

export const admissionFixtures = {
  'cohort-literal': [true, {status: true, nested: true}],
  'full-scroller': [false, {scroller: true, nested: true}],
  'full-query': [false, {query: true, nested: true}],
  'full-visit-id': [false, {visit: true, nested: true}],
  'full-shared': [false, {shared: true, nested: true}],
  'full-parameter': [false, {parameter: true, nested: true}],
  'full-one': [false, {one: true}],
};

export function flattenedSource(sites = 2) {
  const shapes = Array.from({length: sites}, (_, i) => {
    const id = ['first', 'second'][i] ?? `shape-${i}`;
    return `        column\n          button press=choose testId="${id}"\n            text label`;
  }).join('\n');
  return literalSource({draft: true, nested: true})
    .replace('  action increment', `  state label = "Ready"
  action choose
    label = "Changed"
  action increment`)
    .replace('      if top(nav).name == "home"', `      for entry in ["One", "Two"] key=entry
        text entry testId="template-row"
      text "document.currentScript.remove();const view=" testId="authored-marker"
      if top(nav).name == "home"`)
    .replace('        text "Item" testId="item"', `        text "Item" testId="item"\n${shapes}`);
}

export function literalForm(source) {
  return source.replace('  item "/items/:id" render=request', '    item "/items/one" render=build')
    .replace('path("item", "one")', 'path("item")')
    .replace('    column', '    main navigationKey=`${top(nav).id}` navigate=follow')
    .replace('      button press=increment testId="increment":\n        text count.toString() testId="count"\n', '')
    .replace('  action increment', `  state draft = ""
  state invalid = false
  action follow(url: string)
    nav = go(nav, url)
  action edit(value: string)
    draft = value
  action validate
    invalid = draft.trim() == ""
  action increment`)
    .replace('        link href=path("item")', `        button press=increment testId="increment"
          text count.toString() testId="count"
        input value=draft input=edit aria-label="Draft" aria-invalid=invalid testId="draft"
        button press=validate testId="validate"
          text "Validate"
        link href=path("item")`);
}

export function manyRouteSource(source, count, literalBuild) {
  const indent = literalBuild ? '    ' : '  ';
  const middle = Array.from({length: count - 2}, (_, i) =>
    indent + 'other' + i + ' "/other/' + i + '" render=build').join('\n');
  const retained = Array.from({length: count}, (_, i) =>
    '      text "' + i + '" testId="retained"').join('\n');
  const input = literalBuild ? literalForm(source) : source;
  return input.replace(indent + 'item ', middle + '\n' + indent + 'item ') + retained + '\n';
}
