'use strict';

const $ = (id) => document.getElementById(id);
const root = document.documentElement;

/** Creates an element. Children are nodes or text, never markup. */
function make(tag, properties = {}, ...children) {
  const element = Object.assign(document.createElement(tag), properties);
  element.append(...children);
  return element;
}

function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const use = document.createElementNS('http://www.w3.org/2000/svg', 'use');
  use.setAttribute('href', `#i-${name}`);
  svg.append(use);
  return svg;
}

// Talking to the TV

async function request(path, body) {
  const post = body !== undefined;
  let response;
  try {
    response = await fetch(`/api/${path}`, {
      method: post ? 'POST' : 'GET',
      body: post ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout?.(10000),
    });
  } catch {
    throw new Error('The TV does not answer. Is it on, and on the same network?');
  }
  const answer = await response.json();
  if (response.status === 401) showPairing();
  if (!response.ok) throw Object.assign(new Error(answer.error), { status: response.status });
  return answer;
}

/** For taps: failures show as a toast. Resolves to whether it worked. */
async function tell(path, body = {}) {
  try {
    await request(path, body);
    return true;
  } catch (error) {
    if (error.status !== 401) toast(error.message);
    return false;
  }
}

let toastTimer;
function toast(message) {
  $('toast').textContent = message;
  $('toast').classList.add('shown');
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => $('toast').classList.remove('shown'), 4000);
}

// Live state, over one connection that is closed while the page is not visible

let state = null;
let received = 0;
let events = null;

function connect() {
  if (events || document.hidden) return;
  events = new EventSource('/api/events');
  events.onmessage = ({ data }) => {
    state = JSON.parse(data);
    received = performance.now();
    root.classList.remove('offline');
    showApp();
    render();
  };
  events.onerror = () => {
    root.classList.add('offline');
    // The browser retries by itself unless the TV refused.
    if (events?.readyState === EventSource.CLOSED) {
      disconnect();
      request('state').catch(() => {}).finally(() => {
        if ($('pair').hidden) setTimeout(connect, 3000);
      });
    }
  };
}

function disconnect() {
  events?.close();
  events = null;
}

document.addEventListener('visibilitychange', () => {
  if (document.hidden) disconnect();
  else if ($('pair').hidden) connect();
});

// Pairing

function showPairing() {
  if (!$('pair').hidden) return;
  disconnect();
  $('app').hidden = true;
  $('sheet').close();
  $('pair').hidden = false;
  askForCode();
}

function showApp() {
  if (!$('app').hidden) return;
  $('pair').hidden = true;
  $('app').hidden = false;
}

function pairText(text, isError) {
  $('pair-text').textContent = text;
  $('pair-text').classList.toggle('error', Boolean(isError));
}

async function askForCode() {
  try {
    await request('pair/start', {});
    pairText('It is on the screen now and works for two minutes.');
    $('code').focus();
  } catch (error) {
    pairText(error.message, true);
  }
}

function showDigits() {
  const digits = $('code').value;
  document.querySelectorAll('.slots i').forEach((slot, index) => {
    slot.textContent = digits[index] ?? '';
    slot.classList.toggle('current', index === Math.min(digits.length, 5));
  });
}

$('code').addEventListener('input', async () => {
  const input = $('code');
  input.value = input.value.replace(/\D/g, '');
  showDigits();
  if (input.value.length < 6) return;
  try {
    await request('pair', { code: input.value });
    input.blur();
    $('pair').hidden = true;
    connect();
  } catch (error) {
    pairText(error.message, true);
  }
  input.value = '';
  showDigits();
});
$('pair-again').addEventListener('click', askForCode);

$('unpair').addEventListener('click', async () => {
  $('menu').hidePopover();
  if (await tell('unpair')) showPairing();
});

// Buttons that act on press, so that nothing waits for the finger to lift

let sending = Promise.resolve();
let queued = 0;

/** Sends in order. While a button is held, steps the TV cannot keep up with are dropped. */
function enqueue(path, body, droppable) {
  if (droppable && queued > 2) return;
  queued++;
  sending = sending.then(() => tell(path, body)).finally(() => queued--);
}

function onPress(button, act, repeats) {
  let timer;
  const release = () => {
    clearTimeout(timer);
    button.classList.remove('pressed');
  };
  button.addEventListener('pointerdown', (event) => {
    if (event.button !== 0) return;
    button.setPointerCapture(event.pointerId);
    button.classList.add('pressed');
    navigator.vibrate?.(8);
    act(false);
    if (!repeats) return;
    const again = () => {
      act(true);
      timer = setTimeout(again, 120);
    };
    timer = setTimeout(again, 400);
  });
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) button.addEventListener(type, release);
  button.addEventListener('contextmenu', (event) => event.preventDefault());
  // From a keyboard or a screen reader. A finger has already been handled.
  button.addEventListener('click', (event) => event.detail === 0 && act(false));
}

const ARROWS = ['up', 'down', 'left', 'right'];

for (const button of document.querySelectorAll('[data-key]')) {
  const { key } = button.dataset;
  onPress(button, (repeat) => enqueue('key', { key, repeat }, repeat), ARROWS.includes(key));
}

let volumeCheck;
for (const button of document.querySelectorAll('[data-volume]')) {
  const action = button.dataset.volume;
  onPress(button, (repeat) => {
    const before = JSON.stringify(state.volume);
    enqueue('volume', { action }, repeat);
    clearTimeout(volumeCheck);
    const { level, max } = state.volume;
    if ((action === 'up' && level >= max) || (action === 'down' && level === 0) || state.volume.fixed) return;
    volumeCheck = setTimeout(() => {
      if (JSON.stringify(state.volume) === before) toast('The TV ignored that. Its speakers may be controlled elsewhere.');
    }, 1500);
  }, action !== 'mute');
}

const KEYBOARD = { ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right', Enter: 'ok', Escape: 'back', Backspace: 'back' };
document.addEventListener('keydown', (event) => {
  const key = KEYBOARD[event.key];
  if (!key || $('app').hidden || $('remote').hidden || $('sheet').open || event.target !== document.body) return;
  event.preventDefault();
  if (!event.repeat || ARROWS.includes(key)) enqueue('key', { key, repeat: event.repeat }, event.repeat);
});

for (const button of document.querySelectorAll('[data-front]')) {
  button.addEventListener('click', () => {
    if ($('menu').matches(':popover-open')) $('menu').hidePopover();
    tell('front');
  });
}

for (const button of document.querySelectorAll('[data-copy]')) {
  button.addEventListener('click', () => {
    // The clipboard API needs HTTPS, which a TV on the local network cannot offer.
    const code = button.previousElementSibling;
    getSelection().selectAllChildren(code);
    const copied = document.execCommand('copy');
    if (copied) getSelection().removeAllRanges();
    toast(copied ? 'Copied.' : 'Selected. Copy it from the menu.');
  });
}

// Now playing

/** hearth's own player, if it is open, or the app that Android says is playing. */
function playing() {
  if (state?.player) {
    return { ...state.player, own: true, app: 'hearth', artist: '', speed: state.player.playing && !state.player.loading ? 1 : 0, canSeek: true };
  }
  return state?.media ?? null;
}

function currentPosition(media) {
  const age = media.updated ? state.now - media.updated : 0;
  const position = media.position + (age + performance.now() - received) * media.speed;
  return Math.max(0, media.duration ? Math.min(position, media.duration) : position);
}

function clock(milliseconds) {
  const seconds = Math.floor(milliseconds / 1000);
  const two = (number) => String(number).padStart(2, '0');
  const [h, m, s] = [Math.floor(seconds / 3600), Math.floor(seconds / 60) % 60, seconds % 60];
  return h ? `${h}:${two(m)}:${two(s)}` : `${m}:${two(s)}`;
}

function control(action, more) {
  return tell(playing()?.own ? 'player' : 'media', { action, ...more });
}

for (const button of document.querySelectorAll('[data-media]')) {
  button.addEventListener('click', () => control(button.dataset.media));
}

let dragging = false;
let settling = 0;

function renderPosition() {
  const media = playing();
  const duration = media?.duration ?? 0;
  if (dragging || performance.now() < settling) return;
  const position = media ? currentPosition(media) : 0;
  showPosition(position, duration);
  $('seek').value = duration ? Math.round((position / duration) * 1000) : 0;
}

function showPosition(position, duration) {
  $('position').textContent = playing() ? clock(position) : '';
  $('duration').textContent = duration ? clock(duration) : '';
  $('progress').style.transform = `scaleX(${duration ? position / duration : 0})`;
}

$('seek').addEventListener('input', () => {
  dragging = true;
  const { duration } = playing() ?? { duration: 0 };
  showPosition(($('seek').value / 1000) * duration, duration);
});
$('seek').addEventListener('change', () => {
  dragging = false;
  const media = playing();
  if (!media) return;
  // Stays where the finger left it until the app reports the new position.
  settling = performance.now() + 700;
  control('seek', { position: Math.round(($('seek').value / 1000) * media.duration) });
});
setInterval(() => document.hidden || renderPosition(), 500);

let shownArt;
$('art').addEventListener('load', () => $('art').classList.add('shown'));

function renderPlaying() {
  const media = playing();
  // Without access to sessions, media keys still work and Android tells whether there is sound.
  const blind = !media && !state.mediaAccess;
  root.classList.toggle('is-playing', media ? media.playing : blind && state.sounding);
  $('title').textContent = media ? media.title || media.app : blind && state.sounding ? 'Something is playing' : 'Nothing is playing';
  $('artist').textContent = media ? media.artist : blind ? 'Play, pause and skip still work' : 'Start something from Apps';
  $('source').textContent = media ? media.app : '';

  $('seek').disabled = !media?.canSeek || !media.duration;
  for (const button of document.querySelectorAll('[data-media]')) {
    const { media: action } = button.dataset;
    button.disabled = !(
      blind || (media && (action === 'next' ? media.canNext : action === 'previous' ? media.canPrevious : true))
    );
  }

  const art = media?.art;
  if (art !== shownArt) {
    shownArt = art;
    $('art').classList.remove('shown');
    if (art) $('art').src = `/api/media/art?v=${art}`;
  }

  $('no-access').hidden = state.mediaAccess;
  $('no-access-text').textContent = state.lowRam
    ? 'hearth cannot see what is playing. Android 10 and older refuse this permission on devices with little memory, so this command may have no effect:'
    : 'hearth cannot see what is playing. Allow it once from a computer:';
  renderTracks(media?.tracks ?? []);
  renderPosition();
}

function renderTracks(tracks) {
  const kinds = [['audio', 'Audio'], ['subtitle', 'Subtitles']];
  const groups = kinds.map(([kind, name]) => [name, tracks.filter((track) => track.kind === kind)]);
  $('tracks').hidden = tracks.length === 0;
  $('tracks').replaceChildren(...groups.filter(([, found]) => found.length).map(([name, found]) =>
    make('div', {}, make('span', {}, name), ...found.map((track) => make('button', {
      className: 'button',
      ariaPressed: String(track.selected),
      disabled: !track.supported,
      onclick: () => control('track', { id: track.id }),
    }, track.name)))));
}

// Apps

let apps = [];
let shownApps;
let shownInputs;

function picture(app) {
  const image = make('img', { alt: '', loading: 'lazy' });
  image.addEventListener('load', () => {
    image.classList.toggle('banner', image.naturalWidth > image.naturalHeight);
    image.classList.add('loaded');
  });
  image.src = `/api/apps/icon?package=${encodeURIComponent(app.package)}`;
  return image;
}

const tiles = new Map();
function tile(app) {
  if (!tiles.has(app.package)) {
    const button = make('button', {
      className: 'tile',
      onclick: async () => (await tell('apps/launch', { package: app.package })) && toast(`Opening ${app.title}`),
    }, make('span', { className: 'picture' }, picture(app)), make('span', {}, app.title));
    tiles.set(app.package, make('li', {}, button));
  }
  return tiles.get(app.package);
}

async function loadApps() {
  try {
    ({ apps } = await request('apps'));
  } catch {
    shownApps = undefined;
    return;
  }
  renderApps();
}

function renderApps() {
  $('apps').replaceChildren(...apps.filter((app) => !app.hidden).map(tile));
  renderRows();
}

/** Applies a change at once and lets the TV confirm it. */
function change(path, body, apply) {
  apply();
  // The order of the server: pinned ones, then by name, which the server knows best.
  const order = (app) => (app.pinned ? 0 : 1);
  apps.sort((a, b) => order(a) - order(b));
  renderApps();
  tell(path, body).then((worked) => worked || loadApps());
}

const pinned = () => apps.filter((app) => app.pinned).map((app) => app.package);

function setPinned(packages) {
  change('apps/pin', { pinned: packages }, () => {
    for (const app of apps) app.pinned = packages.includes(app.package);
    apps.sort((a, b) => (packages.indexOf(a.package) + 1 || 999) - (packages.indexOf(b.package) + 1 || 999));
  });
}

function move(app, by) {
  const packages = pinned();
  const from = packages.indexOf(app.package);
  packages.splice(from, 1);
  packages.splice(from + by, 0, app.package);
  setPinned(packages);
}

const rows = new Map();
function row(app, index, count) {
  if (!rows.has(app.package)) {
    const action = (name, label, className = '') => make('button', { className: `icon-button ${className}`, ariaLabel: `${label} ${app.title}` }, icon(name));
    const item = make('li', {}, make('span', {}, app.title));
    item.up = action('chevron', 'Move up');
    item.down = action('chevron', 'Move down', 'down');
    item.pin = action('pin', 'Pin');
    item.hide = make('button', { className: 'button' });
    item.home = make('small', {}, 'On the home screen');
    item.append(item.up, item.down, item.pin, item.hide, item.home);
    rows.set(app.package, item);
  }
  const item = rows.get(app.package);
  item.className = app.hidden ? 'is-hidden' : '';
  item.up.hidden = item.down.hidden = !app.pinned;
  item.up.disabled = index === 0;
  item.down.disabled = index === count - 1;
  // The config file decides about the home screen.
  item.home.hidden = !app.home;
  item.hide.hidden = app.home;
  item.pin.hidden = app.hidden || app.home;
  item.pin.ariaPressed = String(app.pinned);
  item.hide.textContent = app.hidden ? 'Show' : 'Hide';
  item.up.onclick = () => move(app, -1);
  item.down.onclick = () => move(app, 1);
  item.pin.onclick = () => setPinned(app.pinned ? pinned().filter((name) => name !== app.package) : [...pinned(), app.package]);
  item.hide.onclick = () => change('apps/hide', { package: app.package, hidden: !app.hidden }, () => {
    app.hidden = !app.hidden;
    if (app.hidden) app.pinned = false;
  });
  return item;
}

const calm = matchMedia('(prefers-reduced-motion: reduce)');

function renderRows() {
  if (!$('sheet').open) return;
  const list = $('rows');
  const before = new Map([...list.children].map((item) => [item, item.getBoundingClientRect().top]));
  const count = pinned().length;
  const visible = [...apps.filter((app) => !app.hidden), ...apps.filter((app) => app.hidden)];
  const items = visible.map((app, index) => row(app, index, count));
  // Moving a row to where it already is would take the focus away from its buttons.
  if (items.some((item, index) => item !== list.children[index]) || items.length !== list.children.length) {
    const focused = document.activeElement;
    list.replaceChildren(...items);
    focused?.focus({ preventScroll: true });
  }
  // Rows slide from where they were, so that it is clear which one went where.
  for (const item of items) {
    const distance = before.has(item) ? before.get(item) - item.getBoundingClientRect().top : 0;
    if (distance && !calm.matches) {
      item.animate([{ transform: `translateY(${distance}px)` }, { transform: 'none' }], { duration: 200, easing: 'cubic-bezier(0.23, 1, 0.32, 1)' });
    }
  }
}

$('arrange').addEventListener('click', () => {
  $('sheet').showModal();
  renderRows();
});
$('sheet-close').addEventListener('click', () => $('sheet').close());
$('sheet').addEventListener('click', (event) => event.target === $('sheet') && $('sheet').close());

// Inputs and links

async function loadInputs() {
  let inputs;
  try {
    ({ inputs } = await request('inputs'));
  } catch {
    shownInputs = undefined;
    return;
  }
  const names = new Map(inputs.map((input) => [input.id, input.label]));
  // Devices that told the TV their name come first: they are what people look for.
  const ordered = [...inputs.filter((input) => input.parent), ...inputs.filter((input) => !input.parent)];
  $('inputs-section').hidden = ordered.length === 0;
  $('inputs').replaceChildren(...ordered.map((input) => {
    const label = make('span', {}, input.label);
    if (input.parent) {
      const status = { standby: 'in standby', connected: 'connected', disconnected: 'not connected' }[input.state];
      label.append(make('small', {}, [names.get(input.parent), status].filter(Boolean).join(', ')));
    }
    const console = /playstation|ps\d|xbox|switch|nintendo/i.test(input.label);
    const button = make('button', {
      className: `input ${input.state === 'disconnected' ? 'unplugged' : ''}`,
      onclick: async () => (await tell('inputs/switch', { id: input.id })) && toast(`Switching to ${input.label}`),
    }, ...(input.parent ? [icon(console ? 'gamepad' : 'hdmi')] : []), label);
    return make('li', { className: input.parent ? 'device' : '' }, button);
  }));
}

$('link').addEventListener('submit', async (event) => {
  event.preventDefault();
  const url = $('url').value.trim();
  if (!url) {
    $('url').focus();
    return;
  }
  if (await tell('open', { url })) {
    $('url').value = '';
    $('url').blur();
    toast('Opening it on the TV');
  }
});

// Tabs

for (const tab of document.querySelectorAll('[role=tab]')) {
  tab.addEventListener('click', () => {
    for (const other of document.querySelectorAll('[role=tab]')) {
      const selected = other === tab;
      other.ariaSelected = String(selected);
      $(other.getAttribute('aria-controls')).hidden = !selected;
    }
    scrollTo(0, 0);
  });
}

function render() {
  root.classList.toggle('foreground', state.foreground);
  root.classList.toggle('background', !state.foreground);
  $('screen-text').textContent = state.foreground ? 'hearth is on screen' : 'Another app is on screen';
  $('no-start').hidden = state.mayStart;

  const { level, muted } = state.volume;
  $('level').textContent = level;
  $('mute').querySelector('use').setAttribute('href', muted || level === 0 ? '#i-muted' : '#i-volume');

  renderPlaying();
  if (state.apps !== shownApps) {
    shownApps = state.apps;
    loadApps();
  }
  if (state.inputs !== shownInputs) {
    shownInputs = state.inputs;
    loadInputs();
  }
}

// Without a touch listener, iOS never shows the pressed state of a button.
document.addEventListener('touchstart', () => {}, { passive: true });
showDigits();
connect();
