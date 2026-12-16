{
  const root = document.currentScript.parentElement;
  let current, timer;
  const observer = new MutationObserver(() => {
    if (current && !valid(current)) dismiss();
  });
  function tooltipFor(anchor) {
    for (const attribute of ['aria-controls', 'aria-describedby']) {
      for (const id of anchor.getAttribute(attribute)?.split(/\s+/) ?? []) {
        const tip = document.getElementById(id);
        if (tip?.matches('[role=tooltip][popover=manual]') && root.contains(tip)) return tip;
      }
    }
  }
  /*chord{*/function shortcutLabel(anchor) {
    const chords = anchor.getAttribute('aria-keyshortcuts')?.trim().split(/\s+/);
    if (!chords?.length) return '';
    const apple = /Mac|iPad|iPhone|iPod/i.test(navigator.platform);
    const modifier = apple ? 'Meta' : 'Control';
    const chord = chords.find(c => c.split('+').includes(modifier)) ?? chords[0];
    const names = new Map(apple ? [['Meta','⌘'],['Control','⌃'],['Shift','⇧'],['Alt','⌥']] : [['Control','Ctrl']]);
    const plus = chord === '+' || chord.endsWith('++');
    const parts = (plus ? chord.slice(0,-1).replace(/\+$/, '') : chord).split('+').filter(Boolean);
    if (plus) parts.push('Plus');
    return parts.map(key => names.get(key) ?? (key === 'Plus' ? '+' : key)).join(apple ? '' : '+');
  }/*}else{*//*}chord*/
  function hasContent(tip) {
    return tip.textContent.trim() || tip.querySelector('img,svg,math,canvas,video,audio[controls],[role=img]');
  }
  function valid({anchor, tip, dialog}) {
    return root.contains(anchor) && tooltipFor(anchor) === tip && anchor.getClientRects().length &&
      anchor.closest('dialog') === dialog && (!dialog || dialog.open && dialog.contains(tip)) && hasContent(tip);
  }
  function restoreLimits(entry) {
    for (const [property, previous, limit] of entry?.limits ?? []) {
      if (entry.tip.style[property] === limit) entry.tip.style[property] = previous;
    }
    if (entry) entry.limits = undefined;
  }
  function dismiss() {
    clearTimeout(timer);
    observer.disconnect();
    if (current?.tip.matches(':popover-open')) current.tip.hidePopover();
    /*chord{*/current?.tip.removeAttribute('data-tooltip-shortcut');/*}else{*//*}chord*/
    restoreLimits(current);
    /*follow{*/resizeObserver?.disconnect(); cancelAnimationFrame(tracking);/*}else{*//*}follow*/
    current = undefined;
  }
  function position(entry) {
    const {anchor, tip} = entry;
    const rect = anchor.getBoundingClientRect();
    /*follow{*/entry.rect = rect;/*}else{*//*}follow*/
    const viewport = window.visualViewport;
    const width = viewport?.width ?? document.documentElement.clientWidth;
    const height = viewport?.height ?? document.documentElement.clientHeight;
    const inset = Math.min(/*inset*/0, width / 2, height / 2);
    const left = (viewport?.offsetLeft ?? 0) + inset, top = (viewport?.offsetTop ?? 0) + inset;
    const right = left + width - 2 * inset, bottom = top + height - 2 * inset;
    let size = tip.getBoundingClientRect();
    for (const [dimension, property, available] of [
      ['width', 'maxWidth', right - left], ['height', 'maxHeight', bottom - top],
    ]) {
      if (size[dimension] <= available) continue;
      const limit = available + 'px';
      (entry.limits ??= []).push([property, tip.style[property], limit]);
      tip.style[property] = limit;
      size = tip.getBoundingClientRect();
    }
    const above = rect.top - size.height - 6, below = rect.bottom + 6;
    const y = /*below{*/below + size.height <= bottom ? below : above/*}else{*/above >= top ? above : below/*}below*/;
    tip.style.left = Math.max(left, Math.min(right - size.width, rect.left + (/*center{*/rect.width <= /*centerWidth*/0 ? 0.5 : /*}else{*//*}center*/entry.fraction) * rect.width - size.width / 2)) + 'px';
    tip.style.top = Math.max(top, Math.min(bottom - size.height, y)) + 'px';
  }
  /*follow{*/let resizeObserver, tracking;
  function trackPosition() {
    if (!current || !current.tip.matches(':popover-open')) return dismiss();
    const {left, top} = current.anchor.getBoundingClientRect();
    if (left !== current.rect.left || top !== current.rect.top) follow();
    if (current) tracking = requestAnimationFrame(trackPosition);
  }
  function follow() {
    if (!current) return;
    const {anchor, keyboard, tip} = current;
    if (!valid(current) || !anchor.matches(keyboard ? ':focus-visible' : ':hover')) return dismiss();
    if (tip.matches(':popover-open')) {
      restoreLimits(current);
      position(current);
    }
  }/*}else{*//*}follow*/
  function arm(event, keyboard) {
    const anchor = event.target.closest?.('[aria-controls],[aria-describedby]');
    /*background{*/if (!keyboard && !anchor && current?.keyboard && event.target.getClientRects().length) return dismiss();/*}else{*//*}background*/
    if (!anchor || keyboard && !anchor.matches(':focus-visible')) return;
    if (current?.anchor === anchor && current.keyboard === keyboard) return;
    if (!keyboard && !current && event.relatedTarget?.closest?.('[aria-controls],[aria-describedby]') === anchor) return;
    dismiss();
    const tip = tooltipFor(anchor);
    if (!tip || typeof tip.showPopover !== 'function') return;
    const rect = anchor.getBoundingClientRect();
    const fraction = keyboard || !rect.width ? 0.5 : Math.min(1, Math.max(0, (event.clientX - rect.left) / rect.width));
    const entry = {anchor, tip, keyboard, fraction, dialog: anchor.closest('dialog')};
    current = entry;
    timer = setTimeout(() => {
      if (!valid(entry)) return dismiss();
      /*chord{*/if (anchor.getAttribute('aria-controls')?.split(/\s+/).includes(tip.id)) {
        const label = shortcutLabel(anchor);
        if (label) tip.setAttribute('data-tooltip-shortcut',label);
      }/*}else{*//*}chord*/
      tip.showPopover();
      position(entry);
      /*follow{*/tracking = requestAnimationFrame(trackPosition);
      resizeObserver = new ResizeObserver(follow);
      resizeObserver.observe(anchor);
      resizeObserver.observe(tip, {box:'border-box'});
      if (anchor.parentElement) resizeObserver.observe(anchor.parentElement);/*}else{*//*}follow*/
      observer.observe(root, {subtree: true, childList: true, characterData: true, attributes: true, attributeFilter: ['aria-controls','aria-describedby','id','open','popover','role','hidden']});
    }, keyboard ? /*focus*/180 : /*hover*/380);
  }
  function leave(event, keyboard) {
    if (current?.keyboard === keyboard && current.anchor.contains(event.target) &&
        !current.anchor.contains(event.relatedTarget instanceof Node ? event.relatedTarget : null)) dismiss();
  }
  let pointerX, pointerY;
  function hover(event) {
    if (event.pointerType === 'touch') return;
    const moved = event.clientX !== pointerX || event.clientY !== pointerY;
    pointerX = event.clientX;
    pointerY = event.clientY;
    // Layout can fire pointerover under a still pointer. After dismissal, wait for a new entry.
    /*drag{*/if (event.buttons) return;/*}else{*//*}drag*/
    if (current?.keyboard ? moved && !event.buttons : event.type === 'pointerover') arm(event, false);
  }
  /*background{*/// Below a short body, the browser targets the document element.
  const pointerRoot = root === document.body ? document.documentElement : root;
  pointerRoot.addEventListener('pointerover', hover);
  pointerRoot.addEventListener('pointermove', hover);/*}else{*/root.addEventListener('pointerover', hover);
  root.addEventListener('pointermove', hover);/*}background*/
  root.addEventListener('pointerout', event => leave(event, false));
  root.addEventListener('focusin', event => arm(event, true));
  root.addEventListener('focusout', event => leave(event, true));
  for (const type of ['pointerdown', 'pointercancel', 'scroll', 'close'])
    root.addEventListener(type, dismiss, true);
  root.addEventListener('keydown', event => {
    /*keydown{*/if (current) dismiss();/*}else{*/if (event.key !== 'Escape' || !current) return;
    if (current.tip.matches(':popover-open')) event.preventDefault();
    dismiss();/*}keydown*/
  }, true);
  for (const type of ['blur', 'pagehide']) window.addEventListener(type, dismiss);
  window.addEventListener('resize', /*follow{*/follow/*}else{*/dismiss/*}follow*/);
  /*follow{*/window.visualViewport?.addEventListener('resize', follow);/*}else{*//*}follow*/
  window.addEventListener('scroll', dismiss);
}
