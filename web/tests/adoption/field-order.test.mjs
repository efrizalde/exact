import {afterAll, expect, test} from 'bun:test';
import {observedBrowser} from './observed-browser.mjs';
import {contract} from './shapes.mjs';
import {activateLoaded, publications, site} from './sites.mjs';

const base=contract({field:'enabled',next:'press',transition:'keep'},'request')
  .replace('button "Press"', 'button "Press" retainFocus=true')
  .replace('    editing = true','    submitted = draft\n    editing = true');
const submit=base.replace('input value=draft input=edit','input value=draft input=edit submit=send');
const docs=publications({
  submit,
  edits:base,
  independent:base.replace('  state presses', '  state other = "b"\n  state presses')
    .replace('    submitted = draft\n    editing', '    submitted = draft + other\n    editing')
    .replace('  action edit(', '  action another(value: string)\n    other = value\n  action edit(')+
    '      input value=other input=another aria-label="Second" testId="second"\n      text other testId="other"\n',
  pair:submit+'      input value=draft input=edit aria-label="Second" testId="second"\n',
  caret:base.replace('state draft = "a"','state draft = "abc"').replace('    draft = ""\n',''),
  'single-cancelled':base,
  'shared-cancelled':base+'      input type="checkbox" checked=checked change=check aria-label="Check"\n',
  single:base.replace('state draft = "a"','state draft = ""'),
  shared:base.replace('state draft = "a"','state draft = ""')+
    '      input type="checkbox" checked=checked change=check aria-label="Check"\n',
});
afterAll(()=>docs.close());

async function frame(page) {
  return page.evaluate(()=>{
    const by=id=>document.querySelector('[data-testid="'+id+'"]'), field=by('field');
    return [by('submitted').textContent, by('model').textContent, field.value, by('counts').textContent];
  });
}

for (const mode of ['release','development']) {
  for(const engine of ['chromium','firefox']) for(const act of ['click','submit','two fields','before click','plain object']){
    test([engine,mode,'default sample',act].join('/'),async()=>{
      const kind=act==='two fields'?'independent':act==='submit'||act==='plain object'?'submit':'edits';
      const origin=site(docs.dirs.get(kind+'/'+mode),'script');
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});await origin.requested;
        const assign=n=>{n.value='z';};
        if(act==='plain object'){
          await press.evaluate(n=>{
            for(let root=n;root;root=root.parentElement)if(root._log){
              const object={isTrusted:true,stopPropagation(){},preventDefault(){}};
              root._log.push([n,object],[root.querySelector('[data-submit]'),object]);
              break;
            }
          });
        }else{
          if(act==='before click')await field.evaluate(assign);
          if(act==='submit')await field.press('Enter');else await press.click();
          if(act!=='before click')await field.evaluate(assign);
          if(act==='two fields')await page.getByTestId('second').evaluate(n=>{n.value='y';});
        }
        origin.release();await page.waitForLoadState();
        const expected={
          click:['a','z','z','1/0'],submit:['a','z','z','0/1'],
          'before click':['z','z','z','1/0'],'two fields':['ab','z','z','1/0'],
          'plain object':['','a','a','0/0'],
        };
        expect(await frame(page)).toEqual(expected[act]);
        if(act==='two fields')expect([await page.getByTestId('other').textContent(),await page.getByTestId('second').inputValue()]).toEqual(['y','y']);
      }finally{await browser.close().finally(origin.close);}
    },15000);
  }
  for (const engine of ['chromium','firefox']) for (const editor of ['single','shared']) for (const act of ['confirmed','open','cancelled','live-paste']) {
    test([engine,mode,editor,engine==='chromium'?'native':'direct composition',act].join('/'),async()=>{
      const early=act!=='live-paste', origin=site(docs.dirs.get((editor+(act==='cancelled'?'-cancelled':''))+'/'+mode),early?'script':undefined);
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try {
        await page.goto(origin.url,{waitUntil:early?'commit':'load'});
        if(early)await origin.requested;
        await field.focus();
        const cdp=engine==='chromium'?await page.context().newCDPSession(page):null;
        const initial=await field.inputValue();
        const compose=text=>cdp?cdp.send('Input.imeSetComposition',{text,selectionStart:text.length,selectionEnd:text.length}):
          field.evaluate((n,[value,text])=>{
            if(text)n.dispatchEvent(new CompositionEvent('compositionstart',{bubbles:true}));
            n.value=value+text;
            n.dispatchEvent(new InputEvent('input',{bubbles:true,isComposing:true}));
            if(!text)n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true}));
          },[initial,text]);
        const confirm=()=>cdp?cdp.send('Input.insertText',{text:'ka'}):
          field.evaluate(n=>n.dispatchEvent(new CompositionEvent('compositionend',{bubbles:true})));
        if(act==='cancelled')await field.press('End');
        await compose('ka');
        if(act==='cancelled')await compose('');
        else if(act!=='open')await confirm();
        if(act!=='open')await press.click();
        origin.release();
        await page.waitForLoadState();
        if(act==='open'){
          expect(await frame(page)).toEqual(['','ka','ka','0/0']);
          await confirm();
          await press.click();
        }
        if(act==='live-paste'){
          await field.selectText();
          if(cdp){
            await page.context().grantPermissions(['clipboard-read','clipboard-write']);
            await page.evaluate(()=>navigator.clipboard.writeText('paste'));
            await field.press('ControlOrMeta+v');
          }else await field.evaluate(n=>{
            n.value='paste';n.dispatchEvent(new InputEvent('input',{bubbles:true,inputType:'insertFromPaste'}));
          });
          expect(await frame(page)).toEqual(['ka','paste','paste','1/0']);
        } else {
          expect(await frame(page)).toEqual(act==='cancelled'?['a','a','a','1/0']:['ka','ka','ka','1/0']);
          await field.selectText();
          await page.keyboard.insertText('x');
          expect(await field.inputValue()).toBe('x');
          expect(await page.getByTestId('model').textContent()).toBe('x');
        }
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }
  test(['chromium',mode,'recreated text before Save'].join('/'),async()=>{
    const origin=site(docs.dirs.get('edits/'+mode),'back-loaded');
    const browser=await observedBrowser('chromium'),page=await browser.newPage();
    const field=page.getByTestId('field');
    try{
      await page.goto(origin.url);
      await field.fill('k');
      await page.goto(origin.url+'outside');
      await page.goBack();
      await origin.requested;
      expect(await field.inputValue()).toBe('k');
      await page.getByTestId('press').click();
      await field.press('End');
      await page.keyboard.insertText('x');
      await activateLoaded(page);
      expect(await frame(page)).toEqual(['k','kx','kx','1/0']);
    } finally {await browser.close().finally(origin.close);}
  },15000);
  for(const act of ['silent before other submit','untrusted edit after other field','silent edit after other field']){
    test(['chromium',mode,act].join('/'),async()=>{
      const origin=site(docs.dirs.get('pair/'+mode),'script');
      const browser=await observedBrowser('chromium'),page=await browser.newPage();
      const field=page.getByTestId('field'),second=page.getByTestId('second');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});await origin.requested;
        if(act==='silent before other submit'){
          await second.evaluate(n=>{n.value='k';});
          await field.press('Enter');
          await second.press('End');
          await page.keyboard.insertText('x');
        }else{
          await field.fill('first');
          await second.fill('second');
          await field.evaluate((n,event)=>{n.value='last';if(event)n.dispatchEvent(new InputEvent('input',{bubbles:true}));},act.startsWith('untrusted'));
          await page.getByTestId('press').click();
        }
        origin.release();await page.waitForLoadState();
        expect(await page.getByTestId('submitted').textContent()).toBe('');
      }finally{await browser.close().finally(origin.close);}
    },15000);
  }
  for(const engine of ['chromium','firefox']) for(const act of ['untrusted-input','silent','caret','restored-click-edit','forged','forged-entry','silent-tail','silent after Save']){
    test([engine,mode,'before activation',act].join('/'),async()=>{
      const origin=site(docs.dirs.get((act==='caret'?'caret':act.startsWith('forged')?'submit':'edits')+'/'+mode),'script');
      const browser=await observedBrowser(engine),page=await browser.newPage();
      const field=page.getByTestId('field'),press=page.getByTestId('press');
      try{
        await page.goto(origin.url,{waitUntil:'commit'});
        await origin.requested;
        await field.focus();
        if(act==='caret'){
          await field.evaluate(n=>n.setSelectionRange(1,1));
          await page.keyboard.insertText('X');
          await press.click();
          await field.evaluate(n=>n.setSelectionRange(2,2));
          await field.press('Backspace');
          await field.evaluate(n=>{
            const value=Object.getOwnPropertyDescriptor(HTMLInputElement.prototype,'value');
            n.writes=0;
            Object.defineProperty(n,'value',{get:value.get,set(v){this.writes++;value.set.call(this,v);}});
          });
        } else if(act==='silent after Save'){
          await field.fill('saved');
          await press.click();
          await field.evaluate(n=>{n.value='later';});
        } else if(act==='silent-tail'){
          await press.click();
          await field.press('End');
          await page.keyboard.insertText('b');
          await field.evaluate(n=>{n.value='a';});
        } else if(act==='forged-entry'){
          await field.evaluate(n=>{
            const button=document.querySelector('[data-testid=press]');
            for(let r=n;r;r=r.parentElement)if(r._log){
              r._log.push([button,new MouseEvent('click')],[n,new SubmitEvent('submit')]);
              break;
            }
          });
        } else if(act==='forged'){
          await press.evaluate(n=>n.dispatchEvent(new MouseEvent('click',{bubbles:true})));
          await field.evaluate(n=>n.form.dispatchEvent(new SubmitEvent('submit',{bubbles:true,cancelable:true})));
        } else if(act==='restored-click-edit'){
          await field.evaluate(n=>{n.value='k';});
          await press.click();
          await field.press('End');
          await page.keyboard.insertText('x');
        } else {
          await field.press('End');
          await page.keyboard.insertText('b');
          await field.evaluate((n,event)=>{n.value='abc';if(event)n.dispatchEvent(new InputEvent('input',{bubbles:true}));},act==='untrusted-input');
          await press.click();
        }
        origin.release();await page.waitForLoadState();
        if(act==='caret'){
          expect(await field.evaluate(n=>[n.selectionStart,n.selectionEnd,n.writes])).toEqual([1,1,0]);
          expect(await frame(page)).toEqual(['aXbc','abc','abc','1/0']);
        } else if(act.startsWith('forged'))expect(await frame(page)).toEqual(['','a','a','0/0']);
        else if(act==='silent after Save')expect(await frame(page)).toEqual(['saved','later','later','1/0']);
        else if(act==='silent-tail')expect(await frame(page)).toEqual(['a','a','a','1/0']);
        else if(act==='restored-click-edit')expect(await frame(page)).toEqual(['k','kx','kx','1/0']);
        else expect(await frame(page)).toEqual(['abc','abc','abc','1/0']);
      } finally {await browser.close().finally(origin.close);}
    },15000);
  }
}
