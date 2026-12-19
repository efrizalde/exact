import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { parseAst } from 'rolldown/parseAst';

export function* syntax(node) {
  if (!node || typeof node !== 'object') return;
  if (node.type) yield node;
  for (const value of Object.values(node)) {
    if (Array.isArray(value)) for (const child of value) yield* syntax(child);
    else yield* syntax(value);
  }
}

export function exactlyOne(matches, label) {
  if (matches.length !== 1) throw Error(`Expected one ${label}, found ${matches.length}`);
  return matches[0];
}

export function excludedVisits(test) {
  if (test.type === 'LogicalExpression' && test.operator === '||') {
    const left = excludedVisits(test.left), right = excludedVisits(test.right);
    return left && right ? [...left, ...right] : null;
  }
  return test.type === 'BinaryExpression' && test.operator === '===' &&
    test.left.type === 'MemberExpression' && test.left.computed && test.left.property.value === 1 &&
    typeof test.right.value === 'string' ? [test.right.value] : null;
}

export function guardedVisitInputs(nodes) {
  return nodes.filter(node => node.type === 'CallExpression' && node.callee.name === 'kept'
    && /^n\d+$/.test(node.arguments[0]?.value) && node.arguments[2]?.type === 'ArrayExpression')
    .flatMap(node => node.arguments[2].elements.filter(dep => dep?.type === 'ConditionalExpression'
      && dep.consequent.name === 'undefined' && excludedVisits(dep.test)));
}

export function resourceValue(node, index) {
  return node.type === 'MemberExpression' && node.property.name === 'value' &&
    node.object.type === 'MemberExpression' && (node.object.object.name === 'resources' ||
      node.object.object.object?.name === '$c' && node.object.object.property.name === 'resources') &&
    node.object.property.value === index;
}

export function withoutStartupRefusal(html) {
  return editActivation(html, nodes => {
    const activate = exactlyOne(nodes.filter(node => node.type === 'FunctionDeclaration' &&
      node.id?.name === 'activate'), 'startup activation');
    const refusal = exactlyOne([...syntax(activate.body)].filter(node => node.type === 'ThrowStatement' &&
      node.argument.object?.name === 'turn' && node.argument.property?.name === 'error'), 'startup refusal');
    return [[refusal.start, refusal.end, ';']];
  });
}

export function editActivation(text, changes) {
  const scripts = text.trimStart().startsWith('<')
    ? [...text.matchAll(/<script>([\s\S]*?)<\/script>/g)].map(match => ({
      start: match.index + '<script>'.length, source: match[1],
    }))
    : [{start: 0, source: text}];
  const activations = scripts.flatMap(({start,source}) => {
    const nodes = [...syntax(parseAst(source))];
    const libraries = nodes.filter(node => node.type === 'FunctionDeclaration' && node.id?.name === 'regionLibrary');
    if (libraries.length) return libraries.map(root => ({start,source,nodes,root}));
    const roots = nodes.filter(node => node.type === 'VariableDeclaration' && node.declarations.some(({id,init}) =>
      id.name === 'r' && init?.type === 'MemberExpression' && (
        init.property.name === 'body' && init.object.name === 'document' ||
        init.property.name === 'parentElement' && (init.object.property?.name === 'currentScript' ||
          node.declarations.some(d => d.id.name === init.object.name && d.init?.property?.name === 'currentScript'))
      )));
    return roots.map(root => ({start,source,nodes,root}));
  });
  const {start,source,nodes,root} = exactlyOne(activations,'reply activation');
  const edits = changes(nodes,root,source);
  const script = edits.sort(([a],[b]) => b-a)
    .reduce((text,[start,end,replacement]) => text.slice(0,start)+replacement+text.slice(end),source);
  return text.slice(0,start) + script + text.slice(start+source.length);
}

// Verify the release bytes first. Keep the browser's integrity checks on the edited modules.
export function pinModules(html, dir, modules, edit) {
  const hash = source => createHash('sha256').update(source).digest('base64url');
  return html.replace(/"\/regions\/([\w-]{43})\.js":"sha256-\1"/g, (pin, id) => {
    const path = '/regions/' + id + '.js';
    if (!modules.has(path)) {
      const source = readFileSync(join(dir, 'regions', id + '.js'), 'utf8');
      if (hash(source) !== id) throw Error('Module digest mismatch for ' + path);
      modules.set(path, edit(source));
    }
    return pin.replace('sha256-' + id, 'sha256-' + hash(modules.get(path)));
  });
}
