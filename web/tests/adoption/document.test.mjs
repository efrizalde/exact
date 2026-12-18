import {afterAll, beforeAll, describe, expect, test} from 'bun:test';
import {suiteBrowser} from '../../../tools/browser/launch.mjs';
import {publications, site} from './sites.mjs';
import {shapes, shapeActs, shapeName, contract} from './shapes.mjs';

const documents = ['request','split'];
const published = new Map();
function documentCases(shape, doc, register) {
  const name = doc+'-'+shapeName(shape);
  // An unnamed group keeps full test names stable for exact filters.
  describe(() => {
    beforeAll(() => {
      if (!published.has(name)) published.set(name, publications({[name]:contract(shape,doc)}));
    }, 120000);
    register(mode => published.get(name).dirs.get(name+'/'+mode));
  });
}
afterAll(() => { for (const publication of published.values()) publication.close(); });

// Supply a first-turn write or a refusal through the emitted transaction.
// The first slot is the fixture's "started" binding. Its echo verifies the verdict.
function firstTurn(source, refused, act) {
  if (act === 'cold-value') source = source.replace(/<input\b[^>]*data-testid="field"[^>]*>/, tag =>
    tag.replace('value="a"', 'value="cold"'));
  const turn = /function turn\(body(?:,retry)?\)\{/;
  return source.replace(turn, match => match+
    'if(!window.firstAttempt){window.firstAttempt=true;const run=body;body=()=>{run();write(0,true);'+
    (refused ? 'throw Error("first turn refused");' : '')+'};}');
}

function frame() {
  const by = id => document.querySelector('[data-testid="'+id+'"]');
  const text = id => by(id)?.textContent;
  const field = by('field'), discrete = by('discrete');
  return {value:field?.value ?? null, disabled:field?.disabled ?? null,
    discrete:discrete ? discrete.type==='checkbox' ? discrete.checked : discrete.value : null,
    model:text('model'), choices:text('choices'), counts:text('counts'), submitted:text('submitted'),
    open:document.querySelector('#box')?.open ?? document.querySelector('#menu')?.matches(':popover-open') ?? false,
    focus:document.activeElement?.dataset.testid ?? document.activeElement?.localName,
    started:text('started'), attempted:!!window.firstAttempt};
}

async function drive(page, act, next) {
  const field=page.getByTestId('field'), get=id=>page.getByTestId(id);
  if (['type','type-clear','enter'].includes(act)) await field.fill('ka');
  if (act==='compose') {
    await field.selectText();
    const session=await page.context().newCDPSession(page);
    await session.send('Input.imeSetComposition',{text:'ka',selectionStart:2,selectionEnd:2});
    return () => session.send('Input.insertText',{text:'ka'});
  }
  if (['type-clear','press','policy'].includes(act)) await get('press').click();
  if (act==='toggle') {
    if (next==='check') await get('discrete').check();
    else await get('discrete').press('s');
  }
  if (act==='invoke' || act==='escape') {
    await get('invoker').click();
    expect((await page.evaluate(frame)).open,'native invoker opens before activation').toBe(true);
    if (act==='escape') await page.keyboard.press('Escape');
  }
}

function expected(shape, act, refused, before) {
  const {field,next,transition} = shape;
  const ordinary=next==='clear' && field!=='none';
  // A press that reveals the field puts the document outside admission: an early press or
  // choice is not replayed, an accepted boot repairs the choice and a refused one leaves it.
  const revealed=field==='conditional' && next!=='none';
  const kept=revealed && act==='toggle' && refused;
  const nativeSubmit=ordinary && act==='enter';
  const typed=!nativeSubmit && ['type','type-clear','enter','compose'].includes(act);
  const pressed=!ordinary && !revealed && (['press','policy','type-clear'].includes(act) || act==='invoke' && next==='command-action');
  const restored = act==='back' && field==='dialog';
  const edited = (typed || restored) && !refused;
  const sent = !nativeSubmit && act==='enter' && !refused;
  const chosen = act==='toggle' && !refused && !revealed;
  const cleared = next==='clear' && pressed && !refused;
  const removed = transition==='remove' && !refused;
  const absent = field==='none' || removed || field==='conditional' && !(pressed && !refused);
  const disabled = field==='disabled' || transition==='disable' && !refused;
  const value = absent ? null : cleared ? '' : typed || restored || ordinary && refused && act==='back' ? 'ka' : ordinary && refused && act==='cold-value' ? 'cold' : 'a';
  const losesFocus = (removed || transition==='disable' && !refused) && ['field','press'].includes(before.focus);
  return {value, disabled:absent ? null : disabled,
    discrete:next==='check' ? chosen||kept : next==='choice' ? (chosen||kept?'b':'a') : null,
    model:cleared ? '' : edited ? 'ka' : 'a', choices:chosen?(next==='check'?'true/a':'false/b'):'false/a',
    counts:[+(pressed && !refused),+sent].join('/'), submitted:sent ? 'ka' : '',
    open:act==='invoke', focus:nativeSubmit || losesFocus ? 'body' : before.focus,
    started:String(!refused), attempted:true};
}

async function readRow(engine, dir, shape, act, refused, mutate=s=>s, inspectHold=false) {
  let visits=0;
  const origin=site(dir, act==='back'?'back':'script',
    html=>{
      if (act==='back' && html.startsWith('<!doctype') && visits++===0) {
        // The earlier entry has an available editor. Its replacement can close or disable it.
        const at=html.lastIndexOf('<script>');
        return html.slice(0,at).replace(/<input\b[^>]*data-testid="field"[^>]*>/,tag=>tag.replace(/ disabled(?:="[^"]*")?/,''))
          .replace('<dialog ', '<dialog open ')+'<script>document.currentScript.remove()</script></body></html>';
      }
      return mutate(firstTurn(html,refused,act));
    }, act==='policy');
  const browser=await suiteBrowser(engine,engine==='firefox' ? {firefoxUserPrefs:{'browser.sessionhistory.max_total_viewers':0,'fission.bfcacheInParent':false}} : {});
  const page=await browser.newPage(), errors=[];
  page.setDefaultTimeout(6000);
  page.on('pageerror',e=>errors.push(e.message));
  try {
    await page.addInitScript(()=>{
      window.violations=[];
      addEventListener('securitypolicyviolation',e=>violations.push(e.effectiveDirective));
    });
    await page.goto(origin.url,{waitUntil:'commit'});
    if (act==='back') {
      await page.waitForLoadState();
      const field=page.getByTestId('field');
      await field.fill('ka');
      expect(await field.inputValue()).toBe('ka');
      await field.evaluate(n=>sessionStorage.saved=n.value);
      await page.goto(origin.url+'outside');
      await page.goBack({waitUntil:'commit'});
    }
    await origin.requested;
    await page.getByTestId('model').waitFor();
    if (act==='back') {
      // Browsers restore at different points relative to the last script.
      await page.getByTestId('field').evaluate(n=>{n.value=sessionStorage.saved;});
    }
    const confirm=await drive(page,act,shape.next);
    const before=await page.evaluate(frame);
    if (['type','type-clear','compose','back'].includes(act)) expect(before.value).toBe('ka');
    if (act==='cold-value') expect(before.value).toBe('cold');
    if (act==='type-clear') expect(before.focus).toBe('field');
    if (act==='escape') expect(before.open).toBe(false);
    if (act==='enter') await page.keyboard.press('Enter');
    origin.release();
    await page.waitForLoadState();
    if (confirm) await confirm();
    if (shape.transition!=='keep') await page.evaluate(()=>new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
    await page.getByTestId('counts').textContent();
    const seen={...await page.evaluate(frame),errors,violations:await page.evaluate(()=>violations),loads:origin.counts().scripts};
    const want={...expected(shape,act,refused,before),errors:[],violations:[],loads:act==='back'||act==='enter'&&shape.next==='clear'?2:1};
    if(inspectHold){seen.hold=await page.getByTestId('field').evaluate(n=>!!n._hold);want.hold=false;}
    const differences=Object.fromEntries(Object.keys(want).filter(k=>JSON.stringify(want[k])!==JSON.stringify(seen[k])).map(k=>[k,[seen[k],want[k]]]));
    return differences;
  } finally {
    await page.context().close().finally(origin.close).finally(() => browser.close());
  }
}

test.skip('Firefox driver cannot start and confirm a native composition across script delivery', () => {});

for (const shape of shapes()) for (const doc of documents) {
  documentCases(shape, doc, directory => {
    for (const act of shapeActs(shape)) for (const engine of ['chromium','firefox']) {
      // This driver exposes native composition through the Chromium protocol alone.
      if (act==='compose' && engine==='firefox') continue;
      for (const mode of ['release','development']) for (const refused of [false,true]) {
        const id=[engine, mode, doc, shapeName(shape), act, refused?'refused':'accepted'].join('/');
        test(id, async () => {
          const differences=await readRow(engine, directory(mode), shape, act, refused);
          if (Object.keys(differences).length) console.info('SHAPE '+id+' '+JSON.stringify(differences));
          expect(differences).toEqual({});
        },15000);
      }
    }
  });
}

const removals = [
  ['bound action', 'enabled','press','remove','press',false, 'if(r._log?.length)', 'if(false)', 'counts'],
  ['captured reader', 'enabled','press','remove','type',false, 'const result=read.call', "if(!n.isConnected)return;const result=read.call", 'model'],
  ['accepted hold', 'enabled','press','keep','type',false, "&&n.model===p.value)n._hold=false;", "&&false)n._hold=false;", 'hold'],
  ['native activation','enabled','command-action','keep','invoke',false, 'action.call(n,e);', 'n.click();', 'open'],
  ['model repair','enabled','check','keep','toggle',true, 'for(const run of jobs.values())run(refused);', 'if(!refused)for(const run of jobs.values())run(refused);','discrete'],
  ['composition confirmation','enabled','none','keep','compose',true,"n.composing=e.type==='compositionstart'||e.isComposing;", 'n.composing=false;', 'model'],
  ['submit cancellation','submit','none','keep','enter',false,'e.preventDefault();sample();','sample();', 'loads'],
];
for (const [name,field,next,transition,act,refused,needle,replacement,reading] of removals) {
  const shape = {field,next,transition};
  documentCases(shape, 'request', directory => {
    for (const engine of ['chromium','firefox']) for (const mode of ['release','development']) {
      if (act==='compose' && engine==='firefox') continue;
      test([engine,mode,'seed',name].join('/'),async()=>{
        const mutate=html=>{
          if(!html.startsWith('<!doctype'))return html;
          expect(html.split(needle).length,needle).toBe(2);
          return html.replace(needle,replacement);
        };
        const differences=await readRow(engine,directory(mode),shape,act,refused,mutate,reading==='hold');
        expect(differences[reading],name).toBeDefined();
      },15000);
    }
  });
}
