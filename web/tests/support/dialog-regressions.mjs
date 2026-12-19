import {expect, test} from 'bun:test';
import {createHash} from 'node:crypto';
import {readFileSync} from 'node:fs';
import {fixtureReady} from './browser.mjs';

export const dialogCopySource = readFileSync('web/tests/fixtures/dialog-copy.contract', 'utf8');
export const frameOfDialogs = ({evaluate}) => evaluate(`Array.from(document.querySelectorAll('dialog'), d =>
  [d.dataset.testid, d.id, d.open, d.getAttribute('popover'), ...Array.from(d.querySelectorAll('[commandfor]'), b => b.getAttribute('commandfor'))])`);
export const openDialogs = async p => (await frameOfDialogs(p)).filter(([, , open]) => open).map(([, id]) => id);
export const byTestId = name => `[data-testid="${name}"]`;

export function registerDialogRegressions({modes, page, publish, publisher, press, pointerAt, replaceOnce}) {
  test('data selectors read mounted ids and dates use the declared offset', async () => {
    const source = String.raw`component App
  state answer = ""
  state invalid = "button, [id]"
  state epoch = -1
  action read
    let ids = querySelectorAll("[data-testid~=\"item\"]").join(",")
    let bad = querySelectorAll(invalid).join(",")
    answer = ids + bad + formatDate(epoch, 1, "iso") + formatDate(epoch, 0, "medium")
  view
    column
      button "Read" id="read" press=read
      text "First" id="one" testId="item"
      column popover="auto" id="popup"
        text "Second" id="two" testId="item"
      text answer id="answer"
`;
    await page('release', source, async p => {
      await press(p, '#read');
      expect(await p.evaluate('answer.textContent')).toBe('one1970-01-01Dec 31, 1969');
      await p.evaluate("document.getElementById('popup').showPopover();document.getElementById('read').click()");
      expect(await p.evaluate('answer.textContent')).toBe('one,two1970-01-01Dec 31, 1969');
    });
  });
  test('a context menu anchors after its handler and restores focus after selection', async () => {
    const source = `component App:
  state menu = "choices"
  state events = ""
  state show = "closed"
  state target = ""
  state invalid = 0
  action toggled(e: ToggleEvent):
    show = e.newState
  action focused(e: FocusEvent):
    target = e.target
  action aim:
    events = "aim"
  action reveal:
    showPopover(menu, source="trigger")
    focus("first")
  action refuse:
    showPopover(menu)
    invalid = 1 / 0
  action choose(e: MouseEvent):
    preventDefault()
    events = events + (e.altKey ? " alt" : " press")
    hidePopover(menu)
    focus("trigger")
  view:
    column focusin=focused:
      button "Open" id="trigger" menuOrder="fixed" press=reveal contextPopover=menu contextmenu=aim
      button "Refuse" id="refuse" press=refuse
      column id="choices" popover="auto" toggle=toggled role="menu" position-area="bottom span-right" position-try-fallbacks="flip-block":
        button "Choose" id="first" press=choose
      text events id="events"
      text show id="status"
      text target id="target"
      text invalid
`;
    await page('release', source, async p => {
      await press(p, '#refuse');
      expect(await p.evaluate("choices.matches(':popover-open')")).toBe(false);
      expect(await p.evaluate("choices.getClientRects().length")).toBe(0);
      await press(p, '#trigger');
      await fixtureReady(p, 'menu', "document.querySelector('#status').textContent==='open'");
      expect(await p.evaluate("document.querySelector('#target').textContent")).toBe('first');
      expect(await p.evaluate("getComputedStyle(choices).positionTryFallbacks")).toBe('flip-block');
      expect(await p.evaluate("choices.getBoundingClientRect().top >= trigger.getBoundingClientRect().bottom - 1")).toBe(true);
      await press(p, '#first');
      expect(await p.evaluate('document.activeElement.id')).toBe('trigger');
      const point = await pointerAt(p, '#trigger');
      for (const type of ['mousePressed','mouseReleased'])
        await p.send('Input.dispatchMouseEvent', {type, ...point, button:'right', clickCount:1});
      expect(await p.evaluate("choices.matches(':popover-open') && document.activeElement.id==='first'")).toBe(true);
      expect(await p.evaluate("first.dispatchEvent(new MouseEvent('click',{altKey:true,bubbles:true,cancelable:true}))")).toBe(false);
      await fixtureReady(p, 'menu', "document.querySelector('#status').textContent==='closed'");
      expect(await p.evaluate("document.querySelector('#events').textContent")).toBe('aim alt');
    });
  }, 30000);

  test('an open popover focuses its new field when the button that owned focus unmounts', async () => {
    const source = `component App:
  state edit = false
  action reveal:
    showPopover("menu", source="launch")
  action choose:
    edit = true
    showPopover("menu", source="launch")
  view:
    column:
      button "Open" id="launch" press=reveal
      column id="menu" popover="auto":
        if edit:
          input autofocus=true id="query" aria-label="Search"
        else:
          button "Edit" id="pick" autofocus=true press=choose
`;
    await page('release', source, async p => {
      await press(p, '#launch');
      await press(p, '#pick');
      expect(await p.evaluate("document.activeElement.id")).toBe('query');
    });
  });

  test('mounted references follow one dynamic target and decline missing or ambiguous IDs', async () => {
    const source = `component App:
  state group = 1
  action advance:
    group = group + 1
  view:
    column:
      button "Advance" id="next" press=advance
      button "More" id="more" popovertarget=("menu-" + group.toString()) aria-controls=("menu-" + group.toString())
      if group > 1:
        column id=("menu-" + group.toString()) popover="auto" role="menu":
          text group
`;
    const product = await publish('release', source, undefined, {mountedRefs:true});
    await page('release', product, async p => {
      expect(await p.evaluate("more.hasAttribute('popovertarget')")).toBe(false);
      await press(p, '#next');
      expect(await p.evaluate("more.getAttribute('aria-controls')")).toBe('menu-2');
      await press(p, '#more');
      expect(await p.evaluate("more.popoverTargetElement.matches(':popover-open')")).toBe(true);
      await p.evaluate("more.after(more.popoverTargetElement.cloneNode())");
      expect(await p.evaluate("more.hasAttribute('popovertarget')")).toBe(false);
      expect(await p.evaluate("more.hasAttribute('aria-controls')")).toBe(false);
    });
  });

  test('a unique mounted row keeps its authored ID across duplicate visits', async () => {
    const source = `component App:
  state multiple = false
  action changeCount:
    multiple = !multiple
  view:
    column:
      button "Switch" id="swap" press=changeCount aria-controls="value"
      for item in (multiple ? ["a","b"] : ["a"]) key=item:
        text item id="value"
`;
    const product = await publish('release', source, undefined, {mountedRefs:true});
    await page('release', product, async p => {
      const inspect = () => p.evaluate("[document.getElementById('value')?.textContent??null,swap.getAttribute('aria-controls'),new Set(Array.from(document.querySelectorAll('[id^=value]'),n=>n.id)).size]");
      expect(await inspect()).toEqual(['a','value',1]);
      await press(p, '#swap');
      expect(await inspect()).toEqual([null,null,2]);
      // Route stacks retain inert visits. Only a live copy may own the public ID.
      await p.evaluate(`const [a,b]=document.querySelectorAll('[id^=value]');
        a.dataset.routeTop='false'; a.inert=true;`);
      expect(await inspect()).toEqual(['b','value',2]);
      await p.evaluate("b.dataset.routeTop='false'; b.inert=true; a.inert=false");
      expect(await inspect()).toEqual(['a','value',2]);
      await p.evaluate("b.inert=false");
      expect(await inspect()).toEqual([null,null,2]);
      await press(p, '#swap');
      expect(await inspect()).toEqual(['a','value',1]);
    });
  });

  test('mounted dialog commands find a new dialog and skip a duplicate ID', async () => {
    const source = `component App:
  state shown = false
  action reveal:
    shown = true
    showModal("notice")
  action dismiss:
    close("notice")
  view:
    column:
      button "Open" id="launch" press=reveal
      if shown:
        dialog id="notice":
          button "Close" id="done" press=dismiss
`;
    const product = await publish('release', source, undefined, {mountedRefs:true});
    await page('release', product, async p => {
      await press(p, '#launch');
      expect(await p.evaluate("notice.matches(':modal')")).toBe(true);
      await press(p, '#done');
      expect(await p.evaluate('notice.open')).toBe(false);
      await p.evaluate("notice.after(notice.cloneNode())");
      await press(p, '#launch');
      expect(await p.evaluate("!!document.querySelector('dialog:modal')")).toBe(false);
    });
  });

  const finiteDialog = readFileSync('web/tests/fixtures/dialog-finite-id.contract', 'utf8');
  // The finite target binds its observed presses before the first focus action.
  // There are no mutation writes to schedule in this fixture.
  const finiteDialogDigests = {
    release: '12fd1c7c6135b2f2aa670171146568038dd585803df235024b23de38c362bad4',
    development: 'ba5632349501f031a80c1fbd5b330a62035f388a6dcb904e150c99e0f4f22674',
  };

  for (const mode of modes) {
    test(`${mode} a native dialog close reaches its owning action after dismissal or a successful save`, async () => {
      const source = readFileSync('web/tests/fixtures/dialog-closure.contract','utf8');
      await page(mode, source, async p => {
        const click = id => press(p, byTestId(id));
        const wait = (name, condition) => fixtureReady(p, name, condition);
        const observed = n => wait('close ' + n, `document.querySelector('[data-testid="notifications"]').textContent === "${n}"`);
        const escape = async () => {
          for (const type of ['keyDown','keyUp']) await p.send('Input.dispatchKeyEvent',{type,key:'Escape',code:'Escape',windowsVirtualKeyCode:27});
        };
        await click('open');
        await click('guard');
        await escape();
        expect(await p.evaluate("first.open && document.querySelector('[data-testid=notifications]').textContent === '0'")).toBe(true);
        await escape(); await observed(1);
        expect(await p.evaluate('document.activeElement.dataset.testid')).toBe('open');
        await click('open'); await click('done'); await observed(2);
        await click('open');
        for (const type of ['mousePressed','mouseReleased']) await p.send('Input.dispatchMouseEvent',{type,x:2,y:2,button:'left',clickCount:1});
        await observed(3);
        await click('open');
        await p.evaluate(`globalThis.fetch = (url, opts) => new Promise(resolve => {
          globalThis.pendingSave = [String(url),opts.method,JSON.parse(opts.body)];
          globalThis.replyToSave = ok => resolve(Response.json({ok},{status:ok?200:503}));
        }); const field = first.querySelector('input'); field.value='edited'; field.dispatchEvent(new Event('input',{bubbles:true}));`);
        await click('save'); await wait('pending save','!!globalThis.replyToSave');
        expect(await p.evaluate('pendingSave')).toEqual(['https://draft.example/save','POST',{value:'edited'}]);
        expect(await p.evaluate('first.open')).toBe(true);
        await p.evaluate('replyToSave(false); globalThis.replyToSave=null');
        await wait('failed save',"document.querySelector('[data-testid=status]').textContent==='retry'");
        expect(await p.evaluate("first.open && first.querySelector('input').value==='edited'")).toBe(true);
        await click('save'); await wait('retry','!!globalThis.replyToSave');
        await p.evaluate('replyToSave(true)'); await observed(4);
        expect(await p.evaluate('first.open')).toBe(false);
        await click('open'); await click('next'); await observed(5);
        expect(await p.evaluate("!first.open && second.matches(':modal') && document.querySelector('[data-testid=selection]').textContent === 'second'")).toBe(true);
      });
    }, 60000);

    test(`${mode} an unconditional dialog can use a finite id expression`, async () => {
      const {status, result} = await publish(mode, finiteDialog, publisher, {inspect:true});
      expect(status, 'the unconditional finite-id dialog must publish').toBe(0);
      expect(result.findings).toEqual([]);
      const product = await publish(mode, finiteDialog);
      expect(createHash('sha256').update(product.html).digest('hex'), 'the original dialog publication bytes')
        .toBe(finiteDialogDigests[mode]);
      await page(mode, product, async p => {
        await press(p, 'button:nth-of-type(2)');
        expect(await p.evaluate("document.querySelector('dialog').id")).toBe('other');
        await press(p, byTestId('reveal'));
        expect(await openDialogs(p)).toEqual([]);
        await press(p, 'button:nth-of-type(2)');
        await press(p, byTestId('reveal'));
        expect(await openDialogs(p)).toEqual(['confirm']);
      });
    });
  }

  function retiringDialog(kind) {
    const [initial, source, write] = kind === 'conditional arm'
      ? ['true', 'if present', 'false']
      : ['["first","second"]', 'for row in present key=row', '["second"]'];
    return `component App
  state current = ${initial}
  derive present = current
  action reveal
    current = ${write}
    showModal("confirm")
  view
    column
      ${source}
        column
          button "Reveal" press=reveal
          dialog id="confirm"
            text "Confirmation"
`;
  }

  for (const mode of modes) {
    for (const kind of ['conditional arm', 'keyed row']) {
      test(`${mode} a dialog turn cannot remove its own ${kind}`, async () => {
        const source = retiringDialog(kind);
        const {status, result, outputExists, file} = await publish(mode, source, publisher, {inspect:true});
        expect(status, `the turn must refuse before a write can remove its own ${kind}`).toBe(1);
        expect(outputExists).toBe(false);
        const start = source.indexOf('showModal(');
        expect(result.findings.map(({id,message,range}) => ({id,message,range}))).toEqual([{
          id:'web.static-required',
          message:'browser Command showModal target "confirm" may be removed by this handler. Keep its arm and row unchanged while opening it.',
          range:{file, start, end:start + 'showModal'.length, line:6, column:5},
        }]);
      });
    }
  }

  const routedDialogButtons = readFileSync('web/tests/fixtures/dialog-shared-button.contract', 'utf8');

  for (const mode of modes) {
    test(`${mode} sibling button shapes keep the opening visit's row keys`, async () => {
      const control = replaceOnce(routedDialogButtons, 'showModal("confirm")', 'label = "Opened"');
      const {html} = await publish(mode, control);
      expect(html, 'the control must select shared button actions').toContain('function shapeDoor(');
      await page(mode, routedDialogButtons, async p => {
        await press(p, byTestId('next'));
        await fixtureReady(p, 'both visits are mounted', "document.querySelectorAll('dialog').length===2");
        const ids = (await frameOfDialogs(p)).map(([,id]) => id);
        expect(new Set(ids).size).toBe(2);
        await press(p, byTestId('open-two') + ':not([inert] *)');
        expect(await openDialogs(p), 'the second visit opens the dialog with its captured row keys').toEqual([ids[1]]);
      });
    });
  }

  for (const mode of modes) {
    test(`${mode} focus resolves the modal's expanded id in the current visit`, async () => {
      const source = replaceOnce(dialogCopySource, '    showModal(`${prefix}-confirmation`)\n',
        '    showModal(`${prefix}-confirmation`)\n    focus("pushed-workspace-confirmation")\n');
      await page(mode, source, async p => {
        for (let visit = 1; visit <= 2; visit++) {
          await press(p, byTestId('push-visit'));
          await fixtureReady(p, 'the pushed visits are mounted',
            `document.querySelectorAll('${byTestId('pushed-workspace-dialog')}').length===${visit}`);
        }
        const copies = (await frameOfDialogs(p)).filter(([name]) => name === 'pushed-workspace-dialog');
        const id = copies[1][1];
        await press(p, byTestId('pushed-workspace-open') + ':not([inert] *)');
        expect(await openDialogs(p)).toEqual([id]);
        expect(await p.evaluate('focusCalls'), 'focus finds the expanded alias in the opening row')
          .toContainEqual(['focus', id, true]);
        expect(await p.evaluate('document.activeElement.id')).toBe(id);
      });
    });
  }

  const conditionalDialog = readFileSync('web/tests/fixtures/dialog-conditional-copy.contract', 'utf8');

  for (const mode of modes) {
    test(`${mode} conditional dialog copies cannot share a document id`, async () => {
      const {status, result, outputExists} = await publish(mode, conditionalDialog, publisher, {inspect:true});
      expect(status, 'two conditional dialog copies sharing one id must be refused').toBe(1);
      expect(outputExists).toBe(false);
      expect(result.findings).toHaveLength(2);
      for (const {message, range} of result.findings) {
        expect(message).toBe('browser Command showModal target "shared-confirmation" is shared by more than one dialog copy. Give each copy a distinct id.');
        expect(range.start).toBe(conditionalDialog.indexOf('showModal('));
      }
    });

    test(`${mode} one conditional dialog copy retains its plain id`, async () => {
      const source = replaceOnce(conditionalDialog,
        '      if second:\n        Pane(prefix="shared", side="second")\n', '');
      const cold = await page(mode, source, p => p.evaluate("document.querySelector('dialog').id"), {cold:true});
      expect(cold).toBe('shared-confirmation');
      await page(mode, source, async p => {
        expect(await openDialogs(p)).toEqual([]);
        await press(p, byTestId('first'));
        expect(await openDialogs(p)).toEqual([cold]);
      });
    });
  }
}
