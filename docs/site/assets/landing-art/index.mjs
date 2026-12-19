import { ACESFilmicToneMapping, PerspectiveCamera, Quaternion, Scene, Vector3, WebGLRenderer } from 'three';
import { bloom } from './bloom.mjs';
import { gridTrace, gridRevealDuration } from './grid-trace.mjs';
import { styleBlend } from './style-blend.mjs';

const transitionDuration = 0.42;

class LandingArt {
  constructor(element) {
    this.element = element;
    this.document = element.ownerDocument;
    this.window = this.document.defaultView;
    this.listeners = new AbortController();
    this.canvas = this.document.createElement('canvas');
    this.canvas.setAttribute('aria-hidden', 'true');
    this.canvas.style.cssText = 'display:none;width:100%;height:100%;pointer-events:none;opacity:1';
    this.canvas.hidden = true;
    element.append(this.canvas);
    this.motion = this.window.matchMedia('(prefers-reduced-motion: reduce)');
    this.reducedMotion = this.motion.matches;
    this.colorScheme = this.window.matchMedia('(prefers-color-scheme: dark)');
    this.rotation = { x: 0, y: 0 };
    this.dragRotation = new Quaternion();
    this.dragDelta = new Quaternion();
    this.target = { x: 0, y: 0 };
    this.styles = ['Chrome', 'Holographic', 'Yellow balloon', '8-bit', 'ASCII', 'Voxel', 'Oil paint', 'Line skeleton', 'Clay', 'Cell', 'Poké Ball', 'Pixel hologram'];
    this.styleIndex = 0;
    this.styleElapsed = 0;
    this.transition = null;
    this.queuedStyle = false;
    this.updateAriaLabel();
    this.setInteractive(false);
    this.elapsed = 0;
    this.idleAngle = 0;
    this.idleAxis = new Vector3(0.45, 0.75, 0.25).normalize();
    this.frame = 0;
    this.visible = false;
    this.width = this.height = 0;
    this.tick = time => this.draw(time);
    this.selectStyle = mode => this.flowers.update(mode);
    const options = { signal: this.listeners.signal };
    this.motion.addEventListener('change', () => {
      this.reducedMotion = this.motion.matches;
      this.elapsed = 0;
      this.idleAngle = 0;
      this.styleElapsed = 0;
      this.transition = null;
      this.queuedStyle = false;
      this.update();
    }, options);
    this.colorScheme.addEventListener('change', () => this.update(), options);
    this.themeObserver = new MutationObserver(() => this.update());
    this.themeObserver.observe(this.document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    this.document.addEventListener('visibilitychange', () => {
      if (this.document.hidden) this.endDrag();
      this.update();
    }, options);
    this.window.addEventListener('blur', () => this.endDrag(), options);
    this.window.addEventListener('resize', () => { this.resize(); this.update(); }, options);
    this.element.addEventListener('pointerdown', event => {
      if (!this.interactive || this.drag || event.button !== 0) return;
      this.element.setPointerCapture(event.pointerId);
      const box = this.element.getBoundingClientRect();
      this.drag = { id: event.pointerId, box, start: this.trackball(event, box),
        rotation: this.dragRotation.clone() };
      this.element.classList.add('pointer-rotation');
      this.element.style.cursor = 'grabbing';
      this.element.focus({ preventScroll: true });
      event.preventDefault();
    }, options);
    this.element.addEventListener('pointermove', event => {
      const drag = this.drag;
      if (!drag || event.pointerId !== drag.id) return;
      this.dragDelta.setFromUnitVectors(drag.start, this.trackball(event, drag.box));
      this.dragRotation.multiplyQuaternions(this.dragDelta, drag.rotation).normalize();
      if (this.reducedMotion) this.update();
      event.preventDefault();
    }, options);
    for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
      this.element.addEventListener(type, event => this.endDrag(event.pointerId), options);
    }
    this.element.addEventListener('keydown', event => {
      this.element.classList.remove('pointer-rotation');
      if (!this.interactive || event.altKey || event.ctrlKey || event.metaKey) return;
      if (event.key === 'Escape') { this.endDrag(); return; }
      if (event.key === ' ' || event.key === 'Enter') {
        if (!event.repeat) { this.advanceStyle(); this.update(); }
        event.preventDefault();
        return;
      }
      const directions = { ArrowLeft: [0, -0.15], ArrowRight: [0, 0.15], ArrowUp: [-0.15, 0], ArrowDown: [0.15, 0] };
      const direction = directions[event.key];
      if (!direction) return;
      this.target.x = Math.max(-1.2, Math.min(1.2, this.target.x + direction[0]));
      this.target.y += direction[1];
      this.update();
      event.preventDefault();
    }, options);
    this.canvas.addEventListener('webglcontextlost', event => {
      event.preventDefault();
      this.failed = true;
      this.release();
    }, options);
    this.canvas.addEventListener('webglcontextrestored', () => {
      this.failed = false;
      this.update();
    }, options);
    this.sizeObserver = new ResizeObserver(([entry]) => {
      this.width = entry.contentRect.width;
      this.height = entry.contentRect.height;
      this.resize();
      this.update();
    });
    this.sizeObserver.observe(element);
    this.intersection = new IntersectionObserver(([entry]) => {
      this.visible = entry.isIntersecting;
      this.update();
    });
    this.intersection.observe(element);
    const gridImage = this.document.getElementById('landing-grid');
    if (gridImage) {
      gridTrace(gridImage, this.listeners.signal).then(trace => {
        if (this.destroyed) { trace.dispose(); return; }
        this.grid = trace;
        this.grid.update(this.elapsed, this.reducedMotion || this.failed);
        this.update();
      }).catch(() => {});
    }
    this.update();
  }

  trackball(event, box) {
    const radius = box.width * 137.1785 / 522;
    const x = (event.clientX - box.left - box.width * 261.5985 / 522) / radius;
    const y = (box.top + box.height * 262.8045 / 524.411 - event.clientY) / radius;
    const distance = x * x + y * y;
    const z = distance <= 0.5 ? Math.sqrt(1 - distance) : 0.5 / Math.sqrt(distance);
    return new Vector3(x, y, z).normalize();
  }

  updateAriaLabel() {
    const current = this.styles[this.styleIndex];
    const next = this.styles[(this.styleIndex + 1) % this.styles.length];
    this.element.setAttribute('aria-label', `${current} sphere. Drag or use arrow keys to rotate. Press Space or Enter for ${next}.`);
  }

  advanceStyle() {
    if (this.transition && !this.reducedMotion) { this.queuedStyle = true; return; }
    const from = this.styleIndex;
    this.styleIndex = (this.styleIndex + 1) % this.styles.length;
    this.flowers?.revealStyle(this.styleIndex);
    this.styleElapsed = 0;
    this.transition = this.reducedMotion ? null : { from, elapsed: 0 };
    this.updateAriaLabel();
  }

  setInteractive(enabled) {
    if (this.interactive === enabled) return;
    this.interactive = enabled;
    if (!enabled) this.endDrag();
    this.element.style.touchAction = enabled ? 'pinch-zoom' : 'auto';
    this.element.style.cursor = enabled ? 'grab' : 'default';
  }

  endDrag(pointerId) {
    const drag = this.drag;
    if (!drag || pointerId !== undefined && pointerId !== drag.id) return;
    this.drag = null;
    if (this.element.hasPointerCapture(drag.id)) this.element.releasePointerCapture(drag.id);
    this.element.style.cursor = this.interactive ? 'grab' : 'default';
  }

  update() {
    this.stop();
    this.grid?.update(this.elapsed, this.reducedMotion || this.failed);
    if (this.destroyed || this.failed || !this.visible || this.document.hidden || !this.width || !this.height) return;
    if (!this.renderer) this.initialize();
    if (!this.renderer) { this.grid?.update(this.elapsed, true); return; }
    this.render();
    if (!this.warmed) {
      this.warmed = true;
      this.blend.prepare(this.scene, this.camera).catch(() => {});
    }
    if (!this.reducedMotion) this.frame = this.window.requestAnimationFrame(this.tick);
  }

  initialize() {
    const context = this.canvas.getContext('webgl2', { alpha: true, antialias: true, powerPreference: 'low-power' });
    if (!context) { this.failed = true; return; }
    try {
      this.renderer = new WebGLRenderer({ canvas: this.canvas, context, alpha: true, antialias: true });
      this.renderer.setClearColor(0, 0);
      this.renderer.toneMapping = ACESFilmicToneMapping;
      this.scene = new Scene();
      this.camera = new PerspectiveCamera(40, 522 / 524.411, 1, 2000);
      this.camera.position.z = 760;
      this.flowers = bloom(this.renderer);
      this.blend = styleBlend(this.renderer, this.flowers.uniforms.lightMode);
      this.warmed = false;
      // Match the innermost SVG ring's center at the stage's reference size.
      this.flowers.group.position.set(0.631395988, -0.631923470, 0);
      this.scene.add(this.flowers.group);
      this.resize();
    } catch {
      this.failed = true;
      this.release();
    }
  }

  resize() {
    if (!this.renderer || !this.width || !this.height) return;
    const ratio = Math.min(this.window.devicePixelRatio || 1, 2);
    this.renderer.setPixelRatio(ratio);
    this.renderer.setSize(this.width, this.height, false);
    this.blend.resize(this.width * ratio, this.height * ratio);
    this.camera.aspect = this.width / this.height;
    this.camera.updateProjectionMatrix();
    this.flowers.uniforms.pixelScale.value = this.width / 522 * ratio;
  }

  render() {
    const { group, uniforms, duration } = this.flowers;
    const still = this.reducedMotion;
    this.grid?.update(this.elapsed, still);
    group.visible = still || this.elapsed >= gridRevealDuration;
    uniforms.reveal.value = still ? duration : Math.max(0, this.elapsed - gridRevealDuration);
    const theme = this.document.documentElement.dataset.theme;
    uniforms.lightMode.value = (theme ? theme === 'dark' : this.colorScheme.matches) ? 0 : 1;
    const follow = still ? 1 : 0.18;
    this.rotation.x += (this.target.x - this.rotation.x) * follow;
    this.rotation.y += (this.target.y - this.rotation.y) * follow;
    group.rotation.set(this.rotation.x, this.rotation.y, 0);
    group.rotateOnWorldAxis(this.idleAxis, still ? 0 : this.idleAngle);
    group.quaternion.premultiply(this.dragRotation);
    const progress = this.transition ? Math.min(1, this.transition.elapsed / transitionDuration) : 0;
    const compression = Math.min(1, progress / 0.36);
    const rebound = Math.max(0, (progress - 0.36) / 0.64);
    uniforms.squeeze.value = progress < 0.36
      ? 1 - 0.05 * compression * compression * (3 - 2 * compression)
      : 1 - 0.05 * (1 - rebound) ** 3;
    const change = Math.max(0, Math.min(1, (progress - 0.24) / 0.40));
    const eased = change * change * (3 - 2 * change);
    this.blend.render(this.scene, this.camera, this.selectStyle,
      this.transition?.from ?? this.styleIndex, this.styleIndex, eased, group.quaternion);
    this.canvas.hidden = false;
    this.canvas.style.display = 'block';
    this.setInteractive(group.visible);
  }

  draw(time) {
    this.frame = 0;
    if (!this.renderer || this.destroyed) return;
    const delta = this.lastTime === undefined ? 0 : Math.max(0, time - this.lastTime);
    this.lastTime = time;
    const previousElapsed = this.elapsed;
    this.elapsed += delta / 1000;
    if (!this.drag) {
      this.styleElapsed += Math.max(0, this.elapsed - gridRevealDuration) - Math.max(0, previousElapsed - gridRevealDuration);
      if (this.transition) {
        this.transition.elapsed += delta / 1000;
        if (this.transition.elapsed >= transitionDuration) {
          this.transition = null;
          if (this.queuedStyle) { this.queuedStyle = false; this.advanceStyle(); }
        }
      }
      if (this.styleElapsed >= 4 && !this.transition) this.advanceStyle();
    }
    const entrance = Math.max(0, Math.min((this.elapsed - gridRevealDuration - this.flowers.rotationStartsAt) / 0.6, 1));
    const spin = entrance * entrance * (3 - 2 * entrance);
    if (!this.drag) this.idleAngle += delta / 1000 * 0.22 * spin;
    this.render();
    this.frame = this.window.requestAnimationFrame(this.tick);
  }

  stop() {
    if (this.frame) this.window.cancelAnimationFrame(this.frame);
    this.frame = 0;
    this.lastTime = undefined;
  }

  release() {
    this.stop();
    this.grid?.update(this.elapsed, true);
    this.setInteractive(false);
    this.canvas.hidden = true;
    this.canvas.style.display = 'none';
    this.flowers?.dispose();
    this.blend?.dispose();
    this.renderer?.dispose();
    this.flowers = this.blend = this.renderer = this.scene = null;
  }

  destroy() {
    if (this.destroyed) return;
    this.destroyed = true;
    this.listeners.abort();
    this.grid?.dispose();
    this.grid = null;
    this.themeObserver.disconnect();
    this.sizeObserver.disconnect();
    this.intersection.disconnect();
    const renderer = this.renderer;
    this.release();
    renderer?.forceContextLoss();
    this.canvas.remove();
  }
}

const element = document.getElementById('landing-art');
if (element) {
  let artwork = new LandingArt(element);
  window.addEventListener('pagehide', () => {
    artwork?.destroy();
    artwork = null;
  });
  window.addEventListener('pageshow', event => {
    if (event.persisted && !artwork) artwork = new LandingArt(element);
  });
}
