const phaseDurations = Object.freeze([0.90, 0.58, 0.72, 0.82, 0.70, 0.60]);
export const gridRevealDuration = phaseDurations.reduce((sum, duration) => sum + duration, 0);

export async function gridTrace(image, signal) {
  signal.throwIfAborted();
  const response = await fetch(image.currentSrc || image.src, { signal });
  if (!response.ok) throw new Error(`Could not load the landing grid (${response.status})`);
  const document = image.ownerDocument;
  const parsed = new document.defaultView.DOMParser().parseFromString(await response.text(), 'image/svg+xml');
  if (parsed.querySelector('parsererror') || parsed.documentElement.localName !== 'svg') {
    throw new Error('The landing grid is not a valid SVG');
  }
  signal.throwIfAborted();
  const svg = document.importNode(parsed.documentElement, true);
  const ids = new Map();
  for (const [index, element] of [...svg.querySelectorAll('[id]')].entries()) {
    const id = `landing-grid-trace-${index}`;
    ids.set(element.id, id);
    element.id = id;
  }
  for (const element of svg.querySelectorAll('*')) {
    for (const attribute of [...element.attributes]) {
      attribute.value = attribute.value.replace(/url\(#([^)]*)\)/g, (value, id) => ids.has(id) ? `url(#${ids.get(id)})` : value);
    }
  }
  svg.id = 'landing-grid-trace';
  svg.setAttribute('aria-hidden', 'true');
  svg.setAttribute('focusable', 'false');
  svg.style.visibility = 'hidden';
  image.after(svg);
  let strokes;
  try {
    strokes = [...svg.querySelectorAll('rect, path')]
      .filter(element => !element.closest('defs, clipPath, mask'))
      .map(element => ({ element, length: element.getTotalLength(), progress: -1 }))
      .filter(stroke => stroke.length > 0);
    if (!strokes.length) throw new Error('The landing grid has no traceable strokes');
  } catch (error) {
    svg.remove();
    throw error;
  }
  const durations = phaseDurations;
  const starts = durations.map((_, index) => durations.slice(0, index).reduce((sum, value) => sum + value, 0));
  const phaseCounts = new Map();
  const definitions = svg.querySelector('defs');
  const box = svg.viewBox.baseVal;
  for (const [index, stroke] of strokes.entries()) {
    const phase = Number(stroke.element.closest('[data-trace-phase]')?.getAttribute('data-trace-phase') ?? 0);
    const order = phaseCounts.get(phase) ?? 0;
    phaseCounts.set(phase, order + 1);
    const stagger = phase === 2 ? order * 0.045 : 0;
    stroke.start = starts[phase] + stagger;
    stroke.duration = durations[phase] - stagger;
    const mask = document.createElementNS(svg.namespaceURI, 'mask');
    mask.id = `landing-grid-reveal-${index}`;
    mask.setAttribute('maskUnits', 'userSpaceOnUse');
    mask.setAttribute('x', String(box.x - 4));
    mask.setAttribute('y', String(box.y - 4));
    mask.setAttribute('width', String(box.width + 8));
    mask.setAttribute('height', String(box.height + 8));
    const reveal = stroke.element.cloneNode(false);
    for (const attribute of ['id', 'data-trace-phase', 'vector-effect']) reveal.removeAttribute(attribute);
    reveal.setAttribute('fill', 'none');
    reveal.setAttribute('stroke', 'white');
    reveal.setAttribute('stroke-width', '4');
    reveal.setAttribute('stroke-linecap', 'round');
    reveal.setAttribute('stroke-linejoin', 'round');
    reveal.style.strokeDasharray = `${stroke.length} ${stroke.length}`;
    mask.append(reveal);
    definitions.append(mask);
    stroke.mask = `url(#${mask.id})`;
    stroke.reveal = reveal;
  }
  const visibility = image.style.getPropertyValue('visibility');
  const priority = image.style.getPropertyPriority('visibility');
  let disposed = false, complete = false, lastElapsed = -Infinity, lastReducedMotion;
  const update = (elapsed, reducedMotion) => {
    if (disposed) return;
    const unchanged = complete && elapsed >= lastElapsed && reducedMotion === lastReducedMotion;
    lastElapsed = elapsed;
    lastReducedMotion = reducedMotion;
    if (unchanged) return;
    complete = true;
    for (const stroke of strokes) {
      const progress = reducedMotion ? 1 : Math.max(0, Math.min(1, (elapsed - stroke.start) / stroke.duration));
      complete &&= progress === 1;
      if (progress === stroke.progress) continue;
      stroke.progress = progress;
      if (progress === 1) {
        stroke.element.removeAttribute('mask');
      } else {
        // Reveal a stationary hairline through a wider mask so its edge coverage stays stable.
        stroke.element.setAttribute('mask', stroke.mask);
        stroke.reveal.style.visibility = progress === 0 ? 'hidden' : 'visible';
        const eased = progress ** 3 * (progress * (progress * 6 - 15) + 10);
        stroke.reveal.style.strokeDashoffset = String(stroke.length * (1 - eased));
      }
    }
  };
  const dispose = () => {
    if (disposed) return;
    disposed = true;
    signal.removeEventListener('abort', dispose);
    svg.remove();
    image.style.setProperty('visibility', visibility, priority);
  };
  update(0, false);
  svg.style.removeProperty('visibility');
  image.style.visibility = 'hidden';
  signal.addEventListener('abort', dispose, { once: true });
  return { update, dispose };
}
