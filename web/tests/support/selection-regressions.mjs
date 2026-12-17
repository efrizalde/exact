import {fixtureReady} from './browser.mjs';
import {expect, test} from 'bun:test';

export function registerSelectionRegressions({mode, app, column, page, key, activeTestId, read, readLog, press, patch}) {
  test(`${mode} calendar edits update a live heading and keep the field's bounds`, async () => {
    const source = `component App:
  state day = "2026-01-01"
  action edited(value: string):
    day = value
  view:
    column:
      input type="date" aria-label="Date" min="2026-01-01" value=day id="field" change=edited
      text day role="heading" aria-level=(day == "2026-01-01" ? 2 : 3) id="title"
`;
    await page(mode, source, async p => {
      expect(await p.evaluate('[field.type,field.min,field.value]')).toEqual(['date','2026-01-01','2026-01-01']);
      await p.evaluate("field.value='2026-02-04';field.dispatchEvent(new Event('change',{bubbles:true}))");
      expect(await p.evaluate("[title.textContent,title.getAttribute('aria-level')]")).toEqual(['2026-02-04','3']);
    });
  });

  test(`${mode} scrollend sees the final coalesced position`, async () => {
    const source = `component App:
  state offset = 0
  state last = 0
  action moved(x: number, y: number):
    offset = y
  action finished:
    last = offset
  action move:
    scrollBy("pane", 0, 75)
  view:
    column:
      button "Move" press=move id="go"
      scroll id="pane" height=100 scroll=moved scrollend=finished:
        box height=500 flex-shrink=0
      text last id="result"
`;
    await page(mode, source, async p => {
      await press(p, '#go');
      await fixtureReady(p, 'scrollend', "result.textContent==='75'");
    });
  }, 30000);

  test(`${mode} keyed reveal mounts a distant row before focusing it`, async () => {
    const source = `component App:
  state count = 120
  state started = false
  action start:
    started = true
  action move:
    scrollIntoView("pane", 80, block="start", offset=3, behavior="instant")
    focus("item80")
  task reveal when started key=started:
    after(5, move)
  view:
    column:
      button "Move" press=start id="go"
      list id="pane" virtualized=true estimated-item-height=24 listStyle="none" display="block" height=120 overflow-y="auto":
        for item in range(count) key=item:
          button "Item" height=24 id=("item" + item.toString())
`;
    await page(mode, source, async p => {
      await press(p, '#go');
      await fixtureReady(p,'reveal','document.activeElement.id==="item80"');
      expect(await p.evaluate('pane.scrollTop')).toBeGreaterThan(1800);
    });
  }, 30000);

  test(`${mode} selection geometry leaves the field alone until its range command commits`, async () => {
    const source = `component App:
  state width = 0
  action selectPart:
    width = rangeFrame("entry", 1, 4).width
    setSelectionRange("entry", 1, 4, "backward")
  view:
    column:
      textarea id="entry" aria-label="Text" value="abcdef"
      button "Select" id="choose" press=selectPart
      text width id="result"
`;
    await page(mode, source, async p => {
      await press(p, '#choose');
      expect(await p.evaluate("Number(result.textContent)")).toBeGreaterThan(0);
      expect(await p.evaluate("[entry.selectionStart,entry.selectionEnd,entry.selectionDirection]")).toEqual([1,4,'backward']);
    });
  }, 30000);

  test(`${mode} a routed editor keeps the next key when its hint disappears`, async () => {
    // Plain and persisted drafts use different control writers.
    for (const storage of ['', ' persist']) {
      const source = `routes nav:
  home "/" render=build
component App:
  state draft = ""${storage}
  action edit(value: string):
    draft = value
  view:
    column:
      if draft == "":
        text "Add a reading" id="hint"
      textarea id="entry" value=draft input=edit aria-label="Gauge"
      text draft id="echo"
`;
      await page(mode, source, async p => {
        expect(await p.evaluate('entry.previousElementSibling?.id')).toBe('hint');
        await press(p, '#entry');
        await key(p, '5', 'Digit5', 53);
        await key(p, '2', 'Digit2', 50);
        expect(await p.evaluate(`[document.activeElement === entry, entry.selectionStart, entry.selectionEnd,
          entry.value, echo.textContent, document.getElementById('hint')]`)).toEqual([true, 2, 2, '52', '52', null]);
      });
    }
  });

  for (const tag of ['input', 'textarea']) {
    test(`${mode} ${tag} settles a rewrite when composition ends without compositionend`, async () => {
      const source = app + `  state draft = "ab"
  state events = ""
  action edit(v: string):
    draft = v
    events = events + "edit;"
  action rewrite:
    draft = "XY"
${column}      ${tag} id="entry" value=draft input=edit aria-label="Draft"
      button "Rewrite" testId="rewrite" press=rewrite retainFocus=true
      text draft testId="draft"
` + readLog;

      for (const end of ['blur', 'input']) {
        const missing = end === 'blur'
          ? "if(!document.hidden)finish({type:'compositionend',stopPropagation(){}});"
          : 'if(n.composing&&!e.isComposing)return finish(e);';
        for (const seeded of [false, true]) await page(mode, source, async p => {
          await key(p, 'Tab', 'Tab', 9);
          await key(p, 'Home', 'Home', 36);
          await key(p, 'ArrowRight', 'ArrowRight', 39);
          // Interrupt delivery of the browser's compositionend to the editor.
          await p.evaluate("addEventListener('compositionend', e => e.stopPropagation(), {capture:true, once:true})");
          await p.send('Input.imeSetComposition', {text:'日', selectionStart:1, selectionEnd:1});
          await press(p, '[data-testid=rewrite]');
          expect(await read(p)).toMatchObject({active:'entry', value:'a日b', draft:'XY', events:'edit;'});
          if (end === 'blur') {
            await key(p, 'Tab', 'Tab', 9);
          } else {
            await p.send('Input.insertText', {text:'日'});
            await p.evaluate("document.getElementById('entry').dispatchEvent(new InputEvent('input', {bubbles:true}))");
          }
          expect(await read(p), end).toMatchObject({value:seeded ? 'a日b' : 'XY', draft:'XY', events:'edit;'});
          if (seeded) return;
          await p.evaluate("document.getElementById('entry').dispatchEvent(new CompositionEvent('compositionend', {bubbles:true}))");
          if (end === 'blur') await key(p, 'Tab', 'Tab', 9, 8);
          await key(p, 'End', 'End', 35);
          await key(p, 'z', 'KeyZ', 90);
          expect(await read(p)).toMatchObject({value:'XYz', draft:'XYz', events:'edit;edit;'});
        }, {seed:seeded ? patch(missing, '') : undefined});
      }
    }, 20000);
  }

  test(`${mode} selectText replaces only the calling row's text`, async () => {
    const source = app + `  action activate:
    selectText("entry")
${column}      for item in ["one", "two"] key=item:
        input id="entry" testId=\`field-\${item}\` focus=activate value="time" aria-label="Entry"
`;
    for (const seeded of [false,true]) await page(mode, source, async p => {
      await key(p, 'Tab', 'Tab', 9);
      await key(p, 'Tab', 'Tab', 9);
      expect(await activeTestId(p)).toBe('field-two');
      await key(p, '3', 'Digit3', 51);
      expect(await p.evaluate('Array.from(document.querySelectorAll("input"), n=>n.value)')).toEqual(['time', seeded ? 'time3' : '3']);
    }, {seed:seeded ? patch('node.select?.();', 'node.setSelectionRange(node.value.length,node.value.length);') : undefined});
  });

  test(`${mode} selectText selects once on focus and ignores a removed target`, async () => {
    for (const field of ['type="text"', 'type="number"', 'inputmode="decimal"']) {
      const source = app + `  state events = ""
  action activate:
    selectText("entry")
  action tick:
    events = "tick"
  action remove:
    events = "removed"
    selectText("entry")
${column}      if events != "removed":
        input id="entry" focus=activate ${field} value="1.25" aria-label="Time"
      button "Tick" press=tick retainFocus=true testId="tick"
      button "Remove" press=remove testId="remove"
` + readLog;
      await page(mode, source, async p => {
        await key(p, 'Tab', 'Tab', 9);
        await key(p, '3', 'Digit3', 51);
        expect(await read(p)).toMatchObject({active:'entry', value:'3'});
        await press(p, '#entry');
        await press(p, '[data-testid=tick]');
        await key(p, '4', 'Digit4', 52);
        expect(await read(p)).toMatchObject({active:'entry', value:'34', events:'tick'});
        await press(p, '[data-testid=remove]');
        expect((await read(p)).tag).toBeNull();
      });
    }
  }, 20000);
}
