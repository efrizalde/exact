import assert from 'node:assert/strict';
import {mkdtempSync, readFileSync, rmSync} from 'node:fs';
import {tmpdir} from 'node:os';
import {join} from 'node:path';
import {brotliCompressSync, constants} from 'node:zlib';
import {siteFor} from '../routes-browser.mjs';
import {serveStatic} from '../../serve/serve.mjs';
import {fixtureReady} from '../support/browser.mjs';
import {once} from '../support/differential.mjs';

const node = id => `document.querySelector('[data-testid="${id}"]')`;
const active = p => p.evaluate('document.activeElement.dataset.testid');
const focus = (p, id) => p.evaluate(`${node(id)}.focus()`);
const settle = p => p.evaluate('new Promise(done=>requestAnimationFrame(()=>requestAnimationFrame(done)))');
const click = (p, id) => p.evaluate(`${node(id)}.focus({preventScroll:true});${node(id)}.click()`);
const index = (p, id) => p.evaluate(`${node(id)}.getAttribute('tabindex')`);
const selectionWithin = (p,id) => p.evaluate(`Array.from(${node(id)}.closest('[role=tablist]').querySelectorAll('[role=tab]'),
  tab=>[tab.dataset.testid,tab.getAttribute('aria-selected')])`);
const selected = p => p.evaluate("document.querySelector('[role=tab][aria-selected=true]')?.dataset.testid");
const codes = {Tab:9, Enter:13, ArrowLeft:37, ArrowUp:38, ArrowRight:39, ArrowDown:40, Home:36, End:35, KeyA:65};

async function key(p, name, expected, modifiers = 0) {
  for (const type of ['keyDown', 'keyUp']) {
    await p.call('Input.dispatchKeyEvent', {
      ...(name==='Enter' && type==='keyDown' ? {text:'\r'} : {}),
      type, key:name === 'KeyA' ? 'a' : name, code:name, modifiers, windowsVirtualKeyCode:codes[name]
    });
  }
  if (expected !== undefined) {
    assert.equal(await active(p), expected, `focus after ${name} (${modifiers})`);
  }
}

async function walk(p, ...ids) {
  await focus(p, ids[0]);
  assert.equal(await active(p), ids[0], 'start of Tab walk');
  for (const id of ids.slice(1)) await key(p, 'Tab', id);
  for (const id of ids.slice(0,-1).reverse()) await key(p, 'Tab', id, 8);
}

async function stop(p, role, expected) {
  assert.deepEqual(await p.evaluate(`[...document.querySelectorAll('[role=${role}] button:enabled')]
    .filter(n=>n.tabIndex===0).map(n=>n.dataset.testid)`), [expected], role+' entry');
}

const recovery = {
  async 'toolbar loses its last button'(p) {
    await focus(p,'before');
    await key(p,'Tab','Bold');
    await key(p,'End','Code');
    await key(p,'Enter','Underline');
    await stop(p,'toolbar','Underline');
    await key(p,'Tab','one');
    await key(p,'Tab','Underline',8);
  },
  async 'toolbar loses its middle button'(p) {
    await focus(p,'Bold');
    await key(p,'ArrowRight','Italic');
    await key(p,'Enter','Underline');
    await stop(p,'toolbar','Underline');
  },
  async 'tab removed then neighbour disabled'(p) {
    await focus(p,'one');
    await key(p,'ArrowRight','two');
    await key(p,'Enter','three');
    assert.equal(await p.evaluate(node('two')),null);
    await stop(p,'tablist','three');
    assert.equal(await selected(p),'one');
    await key(p,'Enter','one');
    await stop(p,'tablist','one');
    await key(p,'Tab','red');
    await key(p,'Tab','one',8);
  },
  async 'disable the last tab'(p) {
    await focus(p,'one');
    await key(p,'ArrowLeft','three');
    await key(p,'Enter','two');
    assert.equal(await p.evaluate(`${node('three')}.disabled`),true);
    await stop(p,'tablist','two');
    await key(p,'ArrowLeft','one');
    await stop(p,'tablist','one');
  },
  async 'late list uses its previous order and leaves other groups alone'(p) {
    await p.evaluate(`(()=>{
      const late=document.createElement('div');
      late.role='tablist';
      for(const id of ['a','b','c','d']){
        const button=document.createElement('button');
        button.role='tab';button.dataset.testid=id;button.textContent=id;
        late.append(button);
      }
      document.body.append(late);
    })()`);
    await focus(p,'b');
    await p.evaluate(`${node('a')}.remove();${node('b')}.remove();${node('c')}.ariaDisabled='true'`);
    assert.equal(await active(p),'d');
    assert.equal(await p.evaluate(`${node('d')}.tabIndex`),0);
    await focus(p,'after');
    await p.evaluate(`${node('c')}.ariaDisabled='false';${node('d')}.remove()`);
    assert.equal(await active(p),'after');
    assert.equal(await p.evaluate(`${node('c')}.tabIndex`),0);
  },
  async 'explicit focus wins and an empty group can refill'(p) {
    await focus(p,'two');
    await p.evaluate(`${node('two')}.click();${node('after')}.focus()`);
    assert.equal(await active(p),'after');
    await p.evaluate(`${node('one')}.disabled=${node('three')}.disabled=true`);
    await p.evaluate(`${node('one')}.disabled=${node('three')}.disabled=false`);
    assert.equal(await active(p),'after');
    await stop(p,'tablist','one');
  },
  async 'radio arrows press and menu arrows only focus'(p) {
    await focus(p,'red');
    assert.equal(await canceled(p,'ArrowRight','blue'),true);
    assert.equal(await p.evaluate(`${node('blue')}.ariaChecked`),'true');
    await stop(p,'radiogroup','blue');
    await key(p,'ArrowUp','red');
    assert.equal(await canceled(p,'ArrowRight','red',8),false);
    await focus(p,'open');
    await p.evaluate(`${node('save')}.onclick=()=>self.saved=true`);
    assert.equal(await canceled(p,'ArrowDown','save'),true);
    assert.equal(await canceled(p,'ArrowRight','save'),false);
    assert.equal(await p.evaluate('!!self.saved'),false);
    await key(p,'ArrowDown','open');
    await p.evaluate(`${node('open')}.disabled=true`);
    assert.equal(await active(p),'save');
    assert.equal(await p.evaluate('!!self.saved'),false);
  }
};

const embeddedFocus = {
  async 'nested fragment rejected focus'(p) {
    await p.evaluate(`(()=>{
      const [a,b]=embeddedTabs.querySelectorAll('[role=tab]');
      self.focusTrace=[];
      b.addEventListener('focus',()=>{focusTrace.push(b.dataset.testid);a.focus()});
      a.focus();
    })()`);
    await p.evaluate("addEventListener('keydown',e=>self.consumed=e.defaultPrevented,{once:true})");
    await key(p,'ArrowRight');
    assert.equal(await p.evaluate("document.activeElement===embeddedTabs.querySelector('[role=tab]')"),true);
    assert.deepEqual(await p.evaluate('focusTrace'),['two'],'one focus attempt after the tab returns focus');
    assert.equal(await p.evaluate('consumed'),false,'a rejected move leaves the default to the host');
  },
  async 'direct shadow-root mount'(p) {
    await p.evaluate("embeddedTabs.querySelector('[data-testid=one]').focus()");
    assert.equal(await p.evaluate('embeddedTabs.activeElement.dataset.testid'),'one');
    await p.evaluate("addEventListener('keydown',e=>self.consumed=e.defaultPrevented,{once:true})");
    await key(p,'ArrowRight');
    assert.equal(await p.evaluate('embeddedTabs.activeElement.dataset.testid'),'two','arrow focus within the direct shadow-root mount');
    assert.equal(await p.evaluate('consumed'),true,'a successful move cancels scrolling');
    const {nodes}=await p.call('Accessibility.getFullAXTree');
    const focused=nodes.filter(n=>!n.ignored&&n.role?.value!=='RootWebArea'&&n.properties?.some(p=>p.name==='focused'&&p.value.value));
    assert.deepEqual(focused.map(n=>[n.role.value,n.name.value]),[['tab','Two']]);
  },
};

async function mountFragment(p, html, shadow) {
  await p.evaluate(`(()=>{
    const mount=document.createElement('div');
    mount.id='mount';
    document.body.append(mount);
    const root=${shadow} ? mount.attachShadow({mode:'open'}) : mount;
    self.embeddedTabs=root;
    const template=document.createElement('template');
    template.innerHTML=${JSON.stringify(html)};
    const scripts=[...template.content.querySelectorAll('script')];
    for(const script of scripts)script.remove();
    root.append(template.content);
    for(const source of scripts){
      const script=document.createElement('script');
      script.text=source.text;
      root.append(script);
    }
  })()`);
  await settle(p);
}

async function canceled(p, name, id, modifiers = 0) {
  await p.evaluate(`self.keyCanceled=new Promise(done=>addEventListener('keydown',
    e=>setTimeout(()=>done(e.defaultPrevented),0),{once:true,capture:true}));void 0`);
  await key(p, name, id, modifiers);
  return p.evaluate('keyCanceled');
}

const first = {
  async 'cold link with scripting disabled'(p, origin) {
    await p.call('Emulation.setScriptExecutionDisabled', {value:true});
    await p.navigate(origin+'/');
    await p.call('Emulation.setScriptExecutionDisabled', {value:false});
    await walk(p, 'before','one','two','after');
    await focus(p, 'two');
    await key(p,'Enter');
    await p.evaluate(`new Promise((done,fail)=>{
      const deadline=performance.now()+2000;
      function check(){if(location.pathname==='/two')done(true);
        else if(performance.now()>deadline)fail(Error('Enter did not open the link'));
        else requestAnimationFrame(check)}
      check();
    })`);
  },

  async 'authored ancestor receives arrow and leaves next tab reachable'(p) {
    await p.evaluate(`${node('tabs')}.addEventListener('keydown',e=>{
      if(e.key==='ArrowRight'){self.authoredKey=e.key;e.stopPropagation()}
    },true)`);
    await focus(p, 'one');
    await key(p, 'ArrowRight', 'one');
    assert.equal(await p.evaluate('authoredKey'), 'ArrowRight');
    await walk(p, 'before','one','two','inner-0');
  },

  async 'closed dialog opens and a hidden selected tab leaves its peer reachable'(p) {
    await p.evaluate(`${node('dialog')}.showModal()`);
    await walk(p, 'close','late-one','late-two');
    await p.evaluate(`${node('dialog')}.close()`);
    await walk(p, 'after','covered-two','inert-two');
  },

  async 'native field selection and select movement'(p) {
    await p.evaluate(`(()=>{
      const field=Object.assign(document.createElement('input'),{value:'abc'});
      field.dataset.testid='field';${node('one')}.append(field);
      field.focus();field.setSelectionRange(0,0);
    })()`);
    assert.equal(await canceled(p,'ArrowRight','field',8),false);
    assert.equal(await p.evaluate(`${node('field')}.selectionEnd`),1);
    assert.equal(await canceled(p,'ArrowRight','field'),false);
    assert.equal(await p.evaluate(`${node('field')}.selectionStart`),1);
    await p.evaluate(`(()=>{
      const field=document.createElement('select');field.dataset.testid='select';field.size=2;
      field.add(new Option('One'));field.add(new Option('Two'));field.selectedIndex=0;
      ${node('one')}.append(field);${node('tabs')}.ariaOrientation='vertical';field.focus();
    })()`);
    assert.equal(await canceled(p,'ArrowDown','select'),false);
    assert.equal(await p.evaluate(`${node('select')}.selectedIndex`),1);
    await walk(p, 'one','field','select','two');
  },

  async 'moved wrapper and newly authored negative index'(p) {
    await p.evaluate(`(()=>{
      ${node('after')}.before(${node('wrapper')});
      const foreign=document.createElement('button');
      foreign.dataset.testid='foreign';foreign.role='tab';foreign.tabIndex=-1;foreign.ariaSelected='true';
      ${node('tabs')}.prepend(foreign);
    })()`);
    assert.equal(await index(p,'foreign'),'-1');
    assert.equal(await index(p,'two'),null);
    await walk(p, 'inner-7','two','after');
  },

  async 'canceled Tab exposes the native indices inside the event'(p) {
    await p.evaluate(`document.addEventListener('keydown',e=>{
      if(e.key==='Tab'){
        self.entryIndices=[${node('one')}.getAttribute('tabindex'),${node('two')}.getAttribute('tabindex')];
        e.preventDefault();
      }
    },{once:true})`);
    await focus(p,'two');
    await key(p,'Tab','two');
    assert.deepEqual(await p.evaluate('entryIndices'),[null,null]);
    await walk(p, 'before','one','two','inner-0');
  },

  async 'one candidate preserves native overflow scrolling'(p) {
    await overflow(p, false);
    await focus(p,'one');
    for (const name of ['Home','End']) assert.equal(await canceled(p,name,'one'),false);
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await scrolled(p);
    await walk(p,'before','one','after');
  },

  async 'nested tab order stays independent of arrow lookup'(p) {
    const count = await p.evaluate(`${node('inner')}.children.length`);
    assert.ok(count===8 || count===64, 'nested member count');
    await walk(p, 'one','two', ...Array.from({length:count},(_,i)=>`inner-${i}`), 'after');
    await arrow(p, 'one', 'ArrowRight', 'two');
  }
};

const second = {
  async 'selection removed, hidden, disabled or made inert and a new tab added'(p) {
    await p.evaluate(`${node('one')}.style.display='none'`);
    await walk(p, 'before','two','inner-0');
    await p.evaluate(`${node('one')}.style.removeProperty('display')`);
    for (const property of ['disabled','inert']) {
      await p.evaluate(`${node('one')}.${property}=true`);
      await walk(p, 'before','two','inner-0');
      await p.evaluate(`${node('one')}.${property}=false`);
    }
    await p.evaluate(`(()=>{
      ${node('one')}.remove();
      const added=document.createElement('button');added.role='tab';added.dataset.testid='added';
      ${node('wrapper')}.prepend(added);
    })()`);
    await walk(p, 'before','added','two','inner-0');
  },

  async 'inert tab and effectively disabled fieldset leave the peer reachable'(p) {
    await walk(p,'covered-two','inert-two');
    await p.evaluate(`(()=>{
      const fieldset=document.createElement('fieldset');fieldset.disabled=true;
      const first=${node('one')};first.replaceWith(fieldset);fieldset.append(first)
    })()`);
    await walk(p, 'before','two','inner-0');
  },

  async 'reparented link, changed role, and later author index'(p) {
    await p.evaluate(`${node('one')}.after(${node('two')});${node('two')}.role='link'`);
    await walk(p, 'before','one','two','inner-0');
    await p.evaluate(`${node('after')}.after(${node('two')});${node('two')}.role='tab';${node('two')}.tabIndex=-3`);
    await walk(p, 'inner-7','after','covered-two');
    assert.equal(await index(p,'two'),'-3');
    await p.evaluate(`${node('two')}.removeAttribute('tabindex')`);
    await walk(p, 'inner-7','after','two','covered-two');
  },

  async 'window or target consumes arrow but Tab still reaches both tabs'(p) {
    for (const handler of ["addEventListener('keydown',e=>e.stopImmediatePropagation(),{capture:true,once:true})",
      `${node('one')}.addEventListener('keydown',e=>e.preventDefault(),{once:true})`]) {
      await p.evaluate(handler);
      await focus(p,'one');
      await key(p,'ArrowRight','one');
      await walk(p, 'before','one','two','inner-0');
    }
  },

  async 'ARIA disabled link stays in Tab order and retains native activation'(p) {
    await p.evaluate(`${node('two')}.ariaDisabled='true'`);
    await walk(p, 'before','one','two','inner-0');
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await p.evaluate(`${node('two')}.addEventListener('click',e=>{self.linkReached=true;e.preventDefault()})`);
    await focus(p,'two');
    await key(p,'Enter','two');
    assert.equal(await p.evaluate('linkReached'),true);
  },

  async 'overflow with a second tab keeps both native Tab stops'(p) {
    await overflow(p, true);
    await p.evaluate(`${node('one')}.addEventListener('keydown',e=>e.stopPropagation(),{once:true})`);
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    await scrolled(p);
    await walk(p, 'before','one','two','after');
    await arrow(p,'one','ArrowRight','two');
  },

  async 'generic wrapper does not gain a stop before its link'(p) {
    await p.evaluate(`${node('two')}.removeAttribute('role');${node('wrapper')}.role='tab'`);
    await walk(p, 'before','one','two','inner-0');
    await focus(p,'one');
    assert.equal(await canceled(p,'ArrowRight','one'),false);
    assert.equal(await index(p,'wrapper'),null);
  },

  async 'typing and Tab from a deeply wrapped tab preserve native order'(p) {
    await p.evaluate(`(()=>{
      let parent=${node('wrapper')};
      const link=parent.firstElementChild;
      for(let depth=0;depth<64;depth++)parent=parent.appendChild(document.createElement('div'));
      parent.append(link);
    })()`);
    await focus(p,'one');
    assert.equal(await canceled(p,'KeyA','one'),false);
    await walk(p, 'before','one','two','inner-0');
  }
};

async function overflow(p, two) {
  await p.evaluate(`Object.assign(${node('tabs')}.style,{width:'120px',overflow:'auto',display:'block'});
    Object.assign(${node('one')}.style,{width:'900px'});
    ${node('inner')}.hidden=true;${node('inner')}.style.display='none';
    ${node('wrapper')}.style.display=${two ? "''" : "'none'"};`);
}
async function scrolled(p) {
  assert.ok(await p.evaluate(`new Promise(done=>setTimeout(()=>done(${node('tabs')}.scrollLeft>0),240))`),
    'the overflowing list scrolled');
}

async function arrow(p, from, name, to) {
  await focus(p,from);
  const selection = await selectionWithin(p,from);
  assert.equal(await canceled(p,name,to),true,'arrow cancels the default after moving focus');
  assert.deepEqual(await selectionWithin(p,from),selection,'arrow preserves every tab selection');
  assert.equal(await index(p,to),null,'arrow leaves the destination in native Tab order');
}

async function listeners(p,target) {
  const {result}=await p.call('Runtime.evaluate',{expression:target});
  const {listeners}=await p.call('DOMDebugger.getEventListeners',{objectId:result.objectId});
  return listeners.filter(({type})=>type==='keydown'||type==='focusin')
    .map(({type,useCapture})=>[type,useCapture]);
}
async function oneListener(p) {
  assert.deepEqual(await listeners(p,'document'),[['keydown',false]],'one bubble arrow listener');
}

async function directions(p) {
  await arrow(p,'one','ArrowRight','two');
  await arrow(p,'one','ArrowLeft','two');
  await p.evaluate(`${node('tabs')}.style.direction='rtl';${node('tabs')}.append(${node('inner')});`);
  // A third outer member distinguishes previous from next.
  await p.evaluate(`(()=>{
    const third=document.createElement('button');third.role='tab';third.dataset.testid='third';
    ${node('tabs')}.append(third);
  })()`);
  await arrow(p,'one','ArrowRight','third');
  await arrow(p,'one','ArrowLeft','two');
  await p.evaluate(`${node('tabs')}.ariaOrientation='vertical'`);
  await arrow(p,'one','ArrowDown','two');
  await arrow(p,'one','ArrowUp','third');
  await focus(p,'one');
  for (const modifiers of [1,2,4,8]) assert.equal(await canceled(p,'ArrowDown','one',modifiers),false);
  assert.equal(await canceled(p,'ArrowRight','one'),false);
  assert.equal(await p.evaluate("document.dispatchEvent(new KeyboardEvent('keydown',{key:'ArrowLeft',bubbles:true,cancelable:true}))"),true);
  await oneListener(p);
}

async function liveMembers(p) {
  await p.evaluate(`(()=>{
    const list=${node('tabs')};
    for (const [id, tag, disabled] of [
      ['aria-disabled','button',true], ['native-disabled','button'], ['hidden','button'],
      ['inert','button'], ['unpainted','button'], ['unlinked','a'], ['generic','div'], ['last','button'],
    ]) {
      const tab=document.createElement(tag);
      tab.role='tab';tab.dataset.testid=id;tab.textContent=id;
      if(disabled)tab.ariaDisabled='true';
      if(id==='native-disabled')tab.disabled=true;
      if(id==='hidden')tab.style.visibility='hidden';
      if(id==='inert')tab.inert=true;
      if(id==='generic')tab.tabIndex=0;
      if(id==='unpainted'){
        const group=list.appendChild(document.createElement('div'));
        group.append(tab);
        tab.getBoundingClientRect();
        group.style.contentVisibility='hidden';
      }else list.append(tab);
    }
  })()`);
  await keyFrom(p,'two','Tab','inner-0');
  await arrow(p,'two','ArrowRight','last');
  await arrow(p,'aria-disabled','ArrowLeft','two');
  await arrow(p,'aria-disabled','ArrowRight','last');
  await keyFrom(p,'inner-7','Tab','aria-disabled');
  await p.evaluate(`(()=>{
    const last=${node('last')}, replacement=last.cloneNode(true);
    replacement.dataset.testid='replacement';last.replaceWith(replacement);
  })()`);
  assert.equal(await canceled(p,'ArrowRight','replacement'),true,'the second press reads the changed list');
  await arrow(p,'replacement','ArrowRight','one');
  await p.evaluate(`(()=>{
    const editor=document.createElement('span');
    editor.contentEditable='true';editor.dataset.testid='editor';editor.textContent='abc';
    ${node('one')}.append(editor);
    editor.focus();
    getSelection().collapse(editor.firstChild,0);
  })()`);
  assert.equal(await canceled(p,'ArrowRight','editor'),false);
  assert.equal(await p.evaluate('getSelection().focusOffset'),1,'the native editor moves its caret');
}

async function keyFrom(p,from,name,to) {
  await focus(p,from);
  await key(p,name,to);
}

// A press can query only its list, test at most N-1 other members and focus once.
async function arrowWork(p, count, kind, mode) {
  if(kind==='local-late')await click(p,'show');
  // The first key hydrates the cold page. Measure the inserted tabs after that turn.
  if(kind==='routed-history')await arrow(p,'role-tab-home','ArrowRight','role-tab-search');
  await p.evaluate(`(()=>{
    const list=document.querySelector('${kind==='local-fragment'?'#mount ':''}[role=tablist]');
    const makeTab=(i)=>Object.assign(document.createElement('button'),{role:'tab',textContent:'Tab '+i});
    const tabs=Array.from({length:${count}},(_,i)=>{
      const x=makeTab(i);x.dataset.testid='work-'+i;
      if(i>0&&i<${count}-1)x.ariaDisabled='true';
      return x;
    });
    const nested=document.createElement('div');nested.role='tablist';
    const closed=document.createElement('dialog');
    for(const tree of [nested,closed])for(let i=0;i<512;i++)tree.append(makeTab(i));
    list.replaceChildren(...tabs);
    tabs[0].after(nested,closed);
    self.arrowList=list;
    self.arrowWork=Array(7).fill(0);
    const record=(object,name,index,applies=()=>true)=>{
      const original=object[name];
      object[name]=function(...args){
        if(applies(this,args))arrowWork[index]++;
        return original.apply(this,args);
      };
    };
    for(const name of ['querySelector','querySelectorAll','getElementById','getElementsByTagName','getElementsByClassName','getElementsByName'])
      record(Document.prototype,name,0);
    record(Element.prototype,'querySelectorAll',1);
    record(window,'getComputedStyle',2,(_,args)=>args[0]===list);
    for(const name of ['closest','matches'])record(Element.prototype,name,3,n=>n.getAttribute('role')==='tab');
    record(Element.prototype,'checkVisibility',4);
    record(HTMLElement.prototype,'focus',5);
    const boxes=Element.prototype.getClientRects;
    Element.prototype.getClientRects=function(){
      const rects=boxes.call(this);
      arrowWork[4]++;arrowWork[6]+=rects.length;
      return rects;
    };
    addEventListener('keydown',()=>{self.arrowBegin=performance.now()},true);
    addEventListener('keydown',()=>{self.arrowMs=performance.now()-arrowBegin});
  })()`);
  async function check() {
    await focus(p,'work-0');
    await p.evaluate('arrowWork.fill(0)');
    assert.equal(await canceled(p,'ArrowRight',`work-${count-1}`),true);
    const [documentQueries,listQueries,direction,eligible,rendering,attempts,rects]=await p.evaluate('arrowWork');
    assert.equal(documentQueries,0,'arrow does no document query');
    assert.equal(listQueries,1,'one list query per arrow');
    assert.ok(direction<=1 && eligible<=count+(kind==='local-fragment'?2:1) && rendering<=2*(count-1),
      'only members of this list reach eligibility and rendering checks');
    assert.ok(rects<=count-1,'the single-box fixture examines at most one box per candidate');
    assert.equal(attempts,1,'one focus attempt on the rendered destination');
    return await p.evaluate('arrowMs');
  }
  const ms=await check();
  console.info(`TAB_ARROW_WORK ${mode}/${kind}/${count}: ${await p.evaluate('arrowWork')} ${ms.toFixed(2)} ms`);
  await focus(p,'work-0');
  await p.evaluate('arrowWork.fill(0)');
  assert.equal(await canceled(p,'ArrowRight','work-0',8),false);
  assert.deepEqual(await p.evaluate('arrowWork'),Array(7).fill(0),'a modified arrow does no list work');
  await p.evaluate(`(()=>{
    const query=Element.prototype.querySelectorAll;
    Element.prototype.querySelectorAll=function(...args){
      if(this===arrowList)document.querySelectorAll('[role=tab]');
      return query.apply(this,args);
    };
  })()`);
  await assert.rejects(check,{code:'ERR_ASSERTION',actual:1,expected:0,message:/no document query/});
}

async function history(p) {
  const home='role-tab-home', search='role-tab-search';
  async function state(id) {
    assert.equal(await selected(p),id,JSON.stringify(await p.evaluate(
      '({url:location.pathname,entries:navigation.entries().map(e=>e.url)})')));
    assert.equal(await index(p,home),null);
    assert.equal(await index(p,search),null);
    await walk(p,home,search,'load');
    await arrow(p,home,'ArrowRight',search);
  }
  await state(home);
  await click(p,'refuse');
  await settle(p);
  await state(home);
  await click(p,search);
  await settle(p);
  await state(search);
  for (const [verb,id] of [['back',home],['forward',search]]) {
    await p.evaluate(`history.${verb}()`);
    await settle(p);
    await state(id);
  }
  await p.reload();
  await settle(p);
  await state(search);
}

export function tabStopTests({test,tab,afterAll}) {
  let output, built;
  afterAll(()=>{if(output&&!process.env.EXACT_TAB_STOP_PUBLICATIONS)rmSync(output,{recursive:true,force:true});});
  async function fixtures() {
    if(process.env.EXACT_TAB_STOP_PUBLICATIONS){output=process.env.EXACT_TAB_STOP_PUBLICATIONS;return;}
    output=mkdtempSync(join(tmpdir(),'exact-tab-stops-'));
    const child=Bun.spawn(['cargo','test','-q','-p','exact-web-routes-check','--release','tab_stop_publications','--','--ignored','--nocapture'],
      {env:{...process.env,CARGO_INCREMENTAL:'0',EXACT_TAB_STOPS:output},stdout:'inherit',stderr:'inherit'});
    assert.equal(await child.exited,0,'tab list fixture publication');
  }
  async function serve(kind,mode,run,navigate=true,seed,errors=[]) {
    await (built??=fixtures());
    const site=join(output,kind,mode);
    const handler=(req,res)=>{
      if(kind.startsWith('routed'))return serveStatic(site,req,res);
      res.setHeader('Content-Type','text/html');
      const html=readFileSync(join(site,'index.html'),'utf8');
      if(kind!=='local-fragment'){res.end(html);return;}
      res.end(`<!doctype html><div role="tablist"><button role="tab" data-testid="host-one">Host one</button>
        <button role="tab" data-testid="host-two">Host two</button></div>
        <div id="mount">${html}</div>
        <div id="second">${readFileSync(join(output,'local-fragment-second',mode,'index.html'))}</div>`);


    };
    await siteFor(handler,async origin=>{
      const p=await tab();
      try {
        if(seed)await p.call('Page.addScriptToEvaluateOnNewDocument',{source:`(()=>{
          const add=document.addEventListener;
          document.addEventListener=function(type,listener,options) {
            if(type!=='keydown')return add.call(this,type,listener,options);
            if(${JSON.stringify(seed)}==='capture')return add.call(this,type,listener,true);
            if(${JSON.stringify(seed)}==='noop')return add.call(this,type,()=>{},options);
          };
        })()`});
        if (navigate) {await p.navigate(origin+'/');await settle(p);}
        if (kind.startsWith('local-static')) await p.evaluate(`(()=>{
          const button=${node('two')};
          const link=document.createElement('a');
          link.href='/';link.role='tab';link.dataset.testid='two';link.textContent=button.textContent;
          button.replaceWith(link);
        })()`);
        await run(p,origin);
        assert.deepEqual(p.errors().map(({exceptionDetails:d})=>d.exception?.description?.split('\n',1)[0]??d.text),errors);
      } finally {await p.close();}
    });
  }
  test('tab lists release focus bytes stay under the ceiling',async()=>{
    await (built??=fixtures());
    const {tab_focus:{brotli:ceiling}}=Bun.TOML.parse(
      readFileSync(new URL('../../ratchets/tab_focus.toml',import.meta.url),'utf8'));
    const brotli=body=>brotliCompressSync(body,{params:{
      [constants.BROTLI_PARAM_QUALITY]:11,[constants.BROTLI_PARAM_LGWIN]:22,
    }}).length;
    for(const kind of ['routed-history','local-static','local-live']){
      const site=join(output,kind,'release'), page=readFileSync(join(site,'index.html'),'utf8');
      const scripts=[...page.matchAll(/<script(?: data-exact-tabs)?>document\.addEventListener\((?:'keydown'|"keydown"),[\s\S]*?<\/script>/g)];
      assert.equal(scripts.length,1,`${kind} emits one arrow helper`);
      const [script]=scripts[0];
      const baseline=once(page,script,'');
      const growth=body=>brotli(body)-brotli(baseline);
      const check=body=>assert.ok(growth(body)<=ceiling,`${kind} helper Brotli growth ${growth(body)} > ${ceiling}`);
      check(page);
      const extra=Array.from({length:64},(_,i)=>Bun.hash(i.toString()).toString(16)).join('');
      const seeded=once(page,script,once(script,'</script>',`/*${extra}*/</script>`));
      assert.throws(()=>check(seeded),
        {code:'ERR_ASSERTION',message:/helper Brotli growth/});
      console.info(`TAB_ARROW_BYTES ${kind}: ${Buffer.byteLength(page)}/${brotli(page)} (+${Buffer.byteLength(script)}/${growth(page)})`);
    }
  },300000);
  for (const mode of ['release','dev']) {
    for(const [name,run] of Object.entries(recovery)){
      test(`tab lists recovery ${name}/${mode}`,()=>serve('local-recovery',mode,run),300000);
    }
    for(const shadow of [true,false]){
      test(`tab lists recovery fragment shadow=${shadow}/${mode}`,()=>serve('local-static',mode,async p=>{
        await mountFragment(p,readFileSync(join(output,'local-fragment-recovery',mode,'index.html'),'utf8'),shadow);
        await p.evaluate("embeddedTabs.querySelector('[data-testid=first]').focus()");
        await key(p,'Enter');
        assert.equal(await p.evaluate('embeddedTabs.getRootNode().activeElement?.dataset.testid'),'last');
        await walk(p,'before','one','two','inner-0');
      }),300000);
    }
    for(const [name,run] of Object.entries(embeddedFocus)){
      test(`tab lists ${name}/${mode}`,()=>serve(name==='direct shadow-root mount'?'local-plain':'local-static',mode,async p=>{
        const html=readFileSync(join(output,'local-fragment',mode,'index.html'),'utf8');
        await mountFragment(p,html,name==='direct shadow-root mount');
        await run(p);
      }),300000);
    }
    test(`tab lists live shadow-root mount/${mode}`,()=>serve('local-plain',mode,async p=>{
      await mountFragment(p,readFileSync(join(output,'local-fragment-live',mode,'index.html'),'utf8'),true);
      await p.evaluate(`embeddedTabs.querySelector('[data-testid=before]').click();
        embeddedTabs.querySelector('[data-testid=two]').focus()`);
      assert.equal(await p.evaluate("embeddedTabs.querySelector('[data-testid=one]').checkVisibility()"),false);
      await key(p,'ArrowLeft');
      assert.equal(await p.evaluate('embeddedTabs.activeElement.dataset.testid'),'key-tab');
    }),300000);
    for (const [name, run] of Object.entries(first)) {
      const cold = run===first['cold link with scripting disabled'];
      test(`tab lists first reading ${name}/${mode}`,
        ()=>serve(cold?'routed':'local-static',mode,run,!cold),300000);
    }
    for (const [name, run] of Object.entries(second)) {
      test(`tab lists second reading ${name}/${mode}`,()=>serve('local-static',mode,run),300000);
    }
    test(`tab lists awaits one Tab stop/${mode}`,()=>serve('local-static',mode,async p=>{
      await focus(p,'one');
      await assert.rejects(()=>key(p,'Tab','inner-0'),
        {code:'ERR_ASSERTION',actual:'two',expected:'inner-0'});
      await key(p,'Tab','inner-0');
    }),300000);
    test(`tab lists arrow focus in each direction/${mode}`,()=>serve('local-static',mode,directions),300000);
    test(`tab lists arrow focus uses live eligible members/${mode}`,()=>serve('local-static',mode,liveMembers),300000);
    test(`tab lists rejects missing and capturing arrow listeners/${mode}`,async()=>{
      await assert.rejects(()=>serve('local-static',mode,oneListener,true,'missing'),
        {code:'ERR_ASSERTION',actual:[],expected:[['keydown',false]],message:/one bubble arrow listener/});
      await assert.rejects(()=>serve('local-static',mode,async p=>{
        await oneListener(p);
        await directions(p);
      },true,'noop'),{code:'ERR_ASSERTION',actual:'one',expected:'two',message:/focus after ArrowRight/});
      await assert.rejects(()=>serve('local-static',mode,
        first['authored ancestor receives arrow and leaves next tab reachable'],true,'capture'),
        {code:'ERR_ASSERTION',actual:'two',expected:'one',message:/focus after ArrowRight/});
      await serve('local-static',mode,async p=>{
        await p.evaluate(`addEventListener('keydown',()=>{${node('two')}.ariaSelected='true'},{once:true})`);
        await assert.rejects(()=>arrow(p,'one','ArrowRight','two'),
          {code:'ERR_ASSERTION',message:/arrow preserves every tab selection/});
      });
    },300000);
    test(`tab lists nested members 64/${mode}`,()=>serve('local-static-large',mode,first['nested tab order stays independent of arrow lookup']),300000);
    for(const count of [8,64]) {
      for(const kind of [count===8?'local-static':'local-static-large','local-live','local-late','routed','routed-history','local-fragment']) {
        test(`tab lists arrow work/${kind}/${count}`,()=>serve(kind,mode,p=>arrowWork(p,count,kind,mode)),300000);
      }
    }
    test(`tab lists history and reload/${mode}`,()=>serve('routed-history',mode,history),300000);
    test(`tab lists authored key and live hiding/${mode}`,()=>serve('local-live',mode,async p=>{
      await focus(p,'key-tab');
      await key(p,'ArrowRight','key-tab');
      assert.equal(await p.evaluate(`${node('last-key')}.textContent`),'ArrowRight');
      await key(p,'Tab','one');
      await arrow(p,'one','ArrowRight','two');
      await walk(p,'one','two','after');
      await click(p,'before');
      await walk(p,'before','key-tab','two','after');
    }),300000);
    test(`tab lists mounted by live state/${mode}`,()=>serve('local-late',mode,async p=>{
      assert.equal(await p.evaluate("document.querySelector('[role=tablist]')===null"),true);
      await click(p,'show');
      await arrow(p,'one','ArrowRight','two');
      await walk(p,'show','one','two');
    }),300000);
    for (const kind of ['local-dead','local-dead-live','local-fixed-roles','routed-tab-elsewhere-deferred']) {
      test(`tab lists repair excludes ${kind}/${mode}`,()=>serve(kind,mode,async p=>{
        assert.equal(await p.evaluate("document.querySelector('[role=tablist]')"),null);
        assert.deepEqual(await listeners(p,'document'),[],
          'a document without a possible list ships no helper');
      }),300000);
    }
    test(`tab lists repair reaches tabs in the full session/${mode}`,()=>serve('routed-tab-elsewhere',mode,async p=>{
      await p.evaluate('self.fullTabSession = true');
      await click(p,'elsewhere-link');
      await fixtureReady(p,'routed tab list',"location.pathname==='/other'&&!!document.querySelector('[role=tablist]')");
      assert.equal(await p.evaluate('self.fullTabSession'),true);
      assert.deepEqual(await listeners(p,'document'),[['keydown',false]]);
      await arrow(p,'one','ArrowRight','two');
    }),300000);
    for(const kind of ['local-authored','local-mixed-keys']){
      test(`tab lists repair authored keys ${kind}/${mode}`,()=>serve(kind,mode,async p=>{
        for(const [id,seen] of [['one','ArrowRight'],['list-one','List ArrowRight']]){
          await focus(p,id);
          assert.equal(await canceled(p,'ArrowRight',id),false);
          assert.equal(await p.evaluate(`${node('seen')}.textContent`),seen);
        }
        if(kind==='local-authored')assert.deepEqual(await listeners(p,'document'),[]);
        else {
          await p.evaluate(`addEventListener('keydown',e=>{
            self.afterArrow=[e.defaultPrevented,${node('seen')}.textContent];
          },{once:true})`);
          await arrow(p,'free-one','ArrowRight','free-two');
          assert.deepEqual(await p.evaluate('afterArrow'),[true,'Focused']);
        }
      }),300000);
    }
    test(`tab lists repair fragment ownership/${mode}`,()=>serve('local-fragment',mode,async p=>{
      await focus(p,'host-one');
      assert.equal(await canceled(p,'ArrowRight','host-one'),false,'the host owns its arrows');
      assert.deepEqual(await listeners(p,"document.getElementById('mount')"),[['keydown',false]]);
      assert.deepEqual(await listeners(p,"document.getElementById('second')"),[['keydown',false]]);
      await p.evaluate(`(()=>{
        const root=document.getElementById('mount');
        const helper=root.querySelector('script:last-child');
        const duplicate=document.createElement('script');duplicate.text=helper.text;root.append(duplicate);
      })()`);
      assert.deepEqual(await listeners(p,"document.getElementById('mount')"),[['keydown',false]]);
      await arrow(p,'one','ArrowRight','two');
      await p.evaluate("document.getElementById('mount').remove()");
      await arrow(p,'one','ArrowRight','two');
      await focus(p,'host-one');
      assert.equal(await canceled(p,'ArrowRight','host-one'),false);
      assert.deepEqual(await listeners(p,'document'),[]);
    }),300000);
    test(`tab lists repair one focus attempt/${mode}`,()=>serve('local-static',mode,async p=>{
      await p.evaluate(`(()=>{
        const a=${node('one')}, b=${node('two')};
        const c=document.createElement('button');c.role='tab';c.dataset.testid='third';
        ${node('tabs')}.append(c);
        self.focusTrace=[];
        a.addEventListener('blur',()=>focusTrace.push('blur'));
        b.addEventListener('focus',()=>{focusTrace.push('focus');a.focus()});
        c.addEventListener('focus',()=>focusTrace.push('third'));
      })()`);
      await focus(p,'one');
      assert.equal(await canceled(p,'ArrowRight','one'),false);
      assert.deepEqual(await p.evaluate('focusTrace'),['blur','focus']);
    }),300000);
    test(`tab lists repair IME/${mode}`,()=>serve('local-static',mode,async p=>{
      await focus(p,'one');
      const press=(options)=>p.evaluate(`${node('one')}.dispatchEvent(new KeyboardEvent('keydown',
        {bubbles:true,cancelable:true,key:'ArrowRight',${options}}))`);
      for(const options of ['keyCode:229','isComposing:true']){
        assert.equal(await press(options),true,'composition keeps the arrow');
        assert.equal(await active(p),'one');
      }
    }),300000);
    for(const disabled of ['group','box']){
      test(`tab lists repair disabled ${disabled}/${mode}`,()=>serve('local-static',mode,async p=>{
        await p.evaluate(`(()=>{
          const b=${node('two')},candidate=document.createElement('button');
          candidate.role='tab';candidate.dataset.testid='candidate';
          if(${JSON.stringify(disabled)}==='group'){
            const group=document.createElement('div');group.ariaDisabled='true';group.append(candidate);
            b.before(group);
          }else{
            Object.assign(candidate.style,{width:'0',height:'0',padding:'0',border:'0'});b.before(candidate);
          }
        })()`);
        await arrow(p,'one','ArrowRight','two');
        if(disabled==='box'){
          await p.evaluate(`Object.assign(${node('candidate')}.style,{width:'0.25px',height:'0.25px'})`);
          await arrow(p,'one','ArrowRight','candidate');
        }
      }),300000);
    }
    test(`tab lists native order seed/${mode}`,()=>serve('local-static',mode,async p=>{
      await walk(p,'before','one','two','inner-0');
      await p.evaluate(`${node('two')}.tabIndex=-1`);
      await assert.rejects(()=>walk(p,'before','one','two','inner-0'),
        {code:'ERR_ASSERTION',actual:'inner-0',expected:'two'});
    }),300000);
    test(`tab lists without a tablist/${mode}`,()=>serve('local-plain',mode,async(p)=>{
      assert.equal(await p.evaluate('document.querySelector("button").textContent'),
        '[role=tablist] [role=tab] ArrowRight tabindex');
      const {result} = await p.call('Runtime.evaluate',{expression:'document'});
      const {listeners} = await p.call('DOMDebugger.getEventListeners',{objectId:result.objectId});
      assert.ok(listeners.every(({type})=>type!=='keydown' && type!=='focusin'));
    }),300000);
  }
}
