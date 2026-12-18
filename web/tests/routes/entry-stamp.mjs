import assert from 'node:assert/strict';
import {once} from '../support/differential.mjs';

const legacy = html => once(html,'<head>',`<head><script>
navigation.updateCurrentEntry({state:{host:true,visitState:['old publication']}});
</script>`);

const compatible = html => once(html,'<head>',`<head><script>
const entry = navigation.currentEntry, state = entry.getState();
if (state?.scope) navigation.updateCurrentEntry({state:{...state,host:true,visitState:['old publication']}});
</script>`);

async function privateStamp(page, omit) {
  const record = await page.evaluate('navigation.currentEntry.getState()');
  assert.equal(record.host,true,'stamping keeps another script’s field');
  assert.ok(!record.visitState?.includes('old publication'),'the previous visit value is cleared');
  if (omit) assert.equal(Object.hasOwn(record,'visitState'),false,'a private-only stamp writes no visit field');
}

const editFromEntryListener = html => once(html,'<head>',`<head><script>
navigation.addEventListener('currententrychange',()=>{
  if(!window.editOnEntryWrite)return;
  window.editOnEntryWrite=false;
  matrix.node('increment').click();
  matrix.node('root').click();
});
</script>`);

async function hostStamp(page) {
  const after = await page.evaluate(`(()=>{
    window.editOnEntryWrite=true;
    navigation.updateCurrentEntry({state:{...navigation.currentEntry.getState(),extra:'host field'}});
    return [navigation.currentEntry.getState().extra,matrix.text('value')];
  })()`);
  assert.deepEqual(after,['host field','1'],'a rare write merges the live browser state');
}

async function privateLink(page, {wait}) {
  await page.evaluate("matrix.node('private-field').focus()");
  await page.call('Input.insertText',{text:'outgoing visit'});
  assert.equal(await page.evaluate("matrix.node('private-field').value"),'outgoing visit','trusted input reaches the field');
  await page.evaluate("matrix.node('private-link').click()");
  assert.equal(await wait(page,"matrix.text('private-url')==='/items/a'"),true,'the intercepted link reaches the next visit');
  assert.equal(await page.evaluate("matrix.node('private-field').value"),'outgoing visit','an intercepted link preserves a private root slot');
}

export function stampTests(check) {
  const reload = async page => {
    await page.reload();
    await privateStamp(page,true);
  };
  check('private-only intercepted link',privateLink,{fixture:'private'});
  check('clears a previous visit field',page=>privateStamp(page,false),{fixture:'private',seed:legacy});
  check('writes no private visit field',reload,{fixture:'private',seed:compatible});
  check('private visit field seed',reload,{
    fixture:'private',seed:html=>once(compatible(html),'delete state.visitState;',''),
    refusal:'the previous visit value is cleared',
  });
  check('merges live entry state',hostStamp,{fixture:'scalar-pop',seed:editFromEntryListener});
  check('merges live entry state seed',hostStamp,{
    fixture:'scalar-pop',seed:html=>once(editFromEntryListener(html),'published?record=readRecord():current()','current()'),
    refusal:'a rare write merges the live browser state',
  });
}
