'use strict';

const $ = (id) => document.getElementById(id);
const root = document.documentElement;
const calm = matchMedia('(prefers-reduced-motion: reduce)');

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

async function request(path, body, patience = 10000) {
  const post = body !== undefined;
  let response;
  try {
    response = await fetch(`/api/${path}`, {
      method: post ? 'POST' : 'GET',
      body: post ? JSON.stringify(body) : undefined,
      signal: AbortSignal.timeout?.(patience),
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
/** When the TV was last heard of. */
let heard = 0;

function connect() {
  if (events || document.hidden) return;
  events = new EventSource('/api/events');
  heard = performance.now();
  events.addEventListener('alive', () => (heard = performance.now()));
  events.onmessage = ({ data }) => {
    state = JSON.parse(data);
    received = heard = performance.now();
    root.classList.remove('offline');
    showApp();
    render();
  };
  events.onerror = () => {
    root.classList.add('offline');
    $('connection').textContent = 'Reconnecting';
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

// A TV that falls asleep may leave the connection open but silent, and the browser would wait forever.
// The TV says something every 20 seconds.
setInterval(() => {
  if (!events || performance.now() - heard < 50000) return;
  root.classList.add('offline');
  $('connection').textContent = 'Reconnecting';
  disconnect();
  connect();
}, 5000);

document.addEventListener('visibilitychange', () => {
  if (document.hidden) disconnect();
  else if ($('pair').hidden) connect();
});

// Pairing

function showPairing() {
  if (!$('pair').hidden) return;
  disconnect();
  $('app').hidden = true;
  document.querySelectorAll('dialog[open]').forEach((dialog) => dialog.close());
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

function showDigits(input) {
  const digits = input.value;
  input.parentElement.querySelectorAll('.slots i').forEach((slot, index) => {
    slot.textContent = digits[index] ?? '';
    slot.classList.toggle('current', index === Math.min(digits.length, 5));
  });
}

$('code').addEventListener('input', async () => {
  const input = $('code');
  input.value = input.value.replace(/\D/g, '');
  showDigits(input);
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
  showDigits(input);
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

/**
 * OK and Back do something else in many apps when they are held, so there they wait for the finger:
 * what it is, a tap or a long press, is only known then. telka itself needs no waiting.
 */
function onTapOrHold(button, key) {
  let timer;
  let phase = '';
  const begin = (event) => {
    if (event.button !== 0) return;
    button.setPointerCapture(event.pointerId);
    button.classList.add('pressed');
    navigator.vibrate?.(8);
    if (state.foreground) {
      enqueue('key', { key });
      return;
    }
    phase = 'tap';
    timer = setTimeout(() => {
      phase = 'hold';
      navigator.vibrate?.(16);
      enqueue('key', { key, hold: 'start' });
    }, 450);
  };
  const end = (event) => {
    clearTimeout(timer);
    button.classList.remove('pressed');
    if (phase === 'hold') enqueue('key', { key, hold: 'end' });
    else if (phase === 'tap' && event.type === 'pointerup') enqueue('key', { key });
    phase = '';
  };
  button.addEventListener('pointerdown', begin);
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) button.addEventListener(type, end);
  button.addEventListener('contextmenu', (event) => event.preventDefault());
  button.addEventListener('click', (event) => event.detail === 0 && enqueue('key', { key }));
}

const ARROWS = ['up', 'down', 'left', 'right'];

for (const button of document.querySelectorAll('[data-key]')) {
  const { key } = button.dataset;
  if (key === 'ok' || key === 'back') onTapOrHold(button, key);
  else onPress(button, (repeat) => enqueue('key', { key, repeat }, repeat), ARROWS.includes(key));
}

let volumeCheck;
for (const button of document.querySelectorAll('[data-volume]')) {
  const action = button.dataset.volume;
  onPress(button, (repeat) => {
    const before = JSON.stringify(state.volume);
    enqueue('volume', { action }, repeat);
    clearTimeout(volumeCheck);
    // The keys of the TV's remote service may also reach a soundbar, whose volume nobody reports.
    if (state.system?.status === 'ready') return;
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
  if (!key || $('app').hidden || $('remote').hidden || state.power === 'asleep' || document.querySelector('dialog[open]') || event.target !== document.body) return;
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

// Power. A TV with "Fast Boot" still answers while it is off, and telka can wake it.

/** A second tap would undo the first, so none counts until the TV has settled. The TV ignores it too. */
const POWER_PAUSE = 2300;
let switching = '';
let powerFailed = '';

async function setPower(on) {
  if (switching) return;
  switching = on ? 'on' : 'off';
  powerFailed = '';
  navigator.vibrate?.(8);
  if (!on) toast('Turning the TV off');
  renderPower();
  try {
    const answer = await request('power', { on }, 20000);
    state.power = answer.state;
    // Another phone was faster, or the TV asks first.
    if (!on && answer.state === 'on') toast('The TV is still on');
  } catch (error) {
    if (on) powerFailed = error.message;
    else if (error.status !== 401) toast(error.message);
  }
  if (switching === 'on') switching = 'done';
  if (!$('app').hidden) render();
  setTimeout(() => {
    switching = '';
    renderPower();
  }, POWER_PAUSE);
}

$('power').addEventListener('click', () => setPower(state.power === 'asleep'));
$('turn-on').addEventListener('click', () => setPower(true));

function renderPower() {
  const asleep = state.power === 'asleep';
  if (!asleep) powerFailed = '';
  root.classList.toggle('asleep', asleep);
  $('off').hidden = !asleep;
  for (const part of [$('remote'), $('launch'), document.querySelector('nav')]) part.inert = asleep;
  document.querySelector('#menu [data-front]').disabled = asleep;
  if (asleep) for (const sheet of sheets) if (sheet.open) sheet.close();

  // Without its remote service the TV can be turned on from here, but not off.
  $('power').hidden = !asleep && !['ready', 'connecting', 'unavailable'].includes(state.system.status);
  $('power').disabled = Boolean(switching);
  $('power').ariaLabel = asleep ? 'Turn the TV on' : 'Turn the TV off';
  $('turn-on').disabled = Boolean(switching);
  $('turn-on').textContent = switching === 'on' ? 'Turning on' : 'Turn on';
  note('off-text', powerFailed || 'It sleeps, but still listens to this phone.', Boolean(powerFailed));
}

// The TV's own remote service, which telka uses to control other apps

const sheets = document.querySelectorAll('dialog');
for (const sheet of sheets) {
  sheet.querySelector('[data-close]')?.addEventListener('click', () => sheet.close());
  sheet.addEventListener('click', (event) => event.target === sheet && sheet.close());
}

window.visualViewport?.addEventListener('resize', () => {
  const { height, offsetTop } = visualViewport;
  root.style.setProperty('--keyboard', `${Math.max(0, Math.round(innerHeight - height - offsetTop))}px`);
});

function note(id, text, isError = false) {
  $(id).textContent = text;
  $(id).classList.toggle('error', isError);
}

let controlAttempt = 0;
async function askForControlCode() {
  const attempt = ++controlAttempt;
  $('control-code').value = '';
  showDigits($('control-code'));
  $('control-again').disabled = true;
  note('control-note', 'Asking the TV for a code');
  try {
    // The first time, telka also makes a key for itself, which is slow on a TV.
    await request('system/pair/start', {}, 60000);
    if (attempt === controlAttempt) note('control-note', 'Type the six characters that the TV shows now.');
  } catch (error) {
    if (attempt === controlAttempt) note('control-note', error.message, true);
  }
  if (attempt === controlAttempt) $('control-again').disabled = false;
}

$('control-start').addEventListener('click', () => {
  $('control-sheet').showModal();
  // At once, because iOS opens its keyboard only in answer to a tap.
  $('control-code').focus();
  askForControlCode();
});
$('control-again').addEventListener('click', () => {
  $('control-code').focus();
  askForControlCode();
});
$('control-code').addEventListener('input', async () => {
  const input = $('control-code');
  input.value = input.value.toUpperCase().replace(/[^0-9A-F]/g, '');
  showDigits(input);
  if (input.value.length < 6) return;
  try {
    await request('system/pair', { code: input.value }, 30000);
    controlAttempt = 0;
    $('control-sheet').close();
    toast('Connected. The pad now works in every app.');
  } catch (error) {
    note('control-note', error.message, true);
  }
  input.value = '';
  showDigits(input);
});
$('control-sheet').addEventListener('close', () => {
  // Takes the code off the TV.
  if (controlAttempt) request('system/pair/cancel', {}, 30000).catch(() => {});
  controlAttempt = 0;
});

// Typing. The field here and the one on the TV start out equal in what was typed here, so only the
// difference is sent. One request at a time, and each takes along everything typed meanwhile.

let typed = '';
let entered = false;
let typing = false;

async function sendText() {
  if (typing) return;
  typing = true;
  const input = $('text');
  while (input.value !== typed || entered) {
    const target = input.value;
    const enter = entered;
    entered = false;
    const [before, after] = [[...typed], [...target]];
    let same = 0;
    while (same < before.length && before[same] === after[same]) same++;
    typed = target;
    try {
      await request('text', { delete: before.length - same, text: after.slice(same).join(''), enter });
      renderTyping();
    } catch (error) {
      note('type-note', error.message, true);
    }
    if (enter) {
      input.value = input.value.startsWith(target) ? input.value.slice(target.length) : '';
      typed = '';
    }
  }
  typing = false;
}

function renderTyping() {
  const field = state.system?.field;
  if (field) note('type-note', field.label ? `Typing into “${field.label}”` : 'Typing into the field on the TV');
  else note('type-note', 'The TV reports no text field. If nothing appears, select one with the pad first.');
}

/** Also deletes what was in the field on the TV before. */
function erase() {
  const input = $('text');
  if (input.value) {
    input.value = [...input.value].slice(0, -1).join('');
    sendText();
  } else {
    enqueue('text', { delete: 1 }, true);
  }
}

$('type').addEventListener('click', () => {
  $('text').value = typed = '';
  renderTyping();
  $('type-sheet').showModal();
  $('text').focus();
});
$('text').addEventListener('input', sendText);
$('text').addEventListener('keydown', (event) => {
  if (event.key === 'Backspace' && !$('text').value) erase();
});
$('type-form').addEventListener('submit', (event) => {
  event.preventDefault();
  entered = true;
  sendText();
});
onPress($('erase'), erase, true);
// Otherwise the tap would take the focus from the field and close the keyboard.
$('erase').addEventListener('pointerdown', (event) => event.preventDefault());

function renderSystem() {
  const { status, missing_relay: relay, field } = state.system;
  root.classList.toggle('controls', !state.foreground && ['ready', 'connecting'].includes(status));
  root.classList.toggle('has-field', Boolean(field));

  $('control').hidden = !['unpaired', 'refused', 'unavailable'].includes(status);
  // Connecting again would not help.
  const noRelay = status === 'unavailable' && Boolean(relay);
  $('control-start').hidden = noRelay;
  $('control-text').textContent = {
    unpaired: 'So far the pad moves only telka. Connect it to the TV’s own remote service once.',
    refused: 'The TV and telka no longer trust each other. Connect them again.',
    unavailable: noRelay ? `The relay at ${relay} does not answer. telka needs it to reach the TV’s remote service. Check that it is running.` : 'The TV’s remote service does not answer. It may be disabled in the TV’s settings, under Apps, or have forgotten telka.',
  }[status] ?? '';

  renderScreen();
  if ($('type-sheet').open && !typing && !$('type-note').classList.contains('error')) renderTyping();
}

// What is on screen

const TELKA = { package: 'telka', title: 'telka' };
let shownScreen = '';
let screenTimer;

/** The app in front, or nothing if the TV has not told which one it is. */
function onScreen() {
  if (state.foreground) return TELKA;
  const { app } = state.system;
  return apps.find((other) => other.package === app)
    ?? (app && state.media?.package === app ? { package: app, title: state.media.app } : undefined);
}

function renderScreen() {
  const app = onScreen();
  if (app) {
    clearTimeout(screenTimer);
    screenTimer = undefined;
    showScreen(app);
  } else {
    // The name often follows a moment later, and two changes in a row would flicker.
    screenTimer ??= setTimeout(() => {
      screenTimer = undefined;
      showScreen(onScreen() ?? { title: 'Another app' });
    }, 600);
  }
}

function showScreen(app) {
  const key = `${app.package} ${app.title}`;
  if (key === shownScreen) return;
  const first = !shownScreen;
  shownScreen = key;

  let frame;
  if (app === TELKA) {
    const mark = icon('telka');
    mark.classList.add('filled');
    frame = make('span', { className: 'picture' }, make('span', { className: 'stand-in' }, mark));
  } else if (app.package) {
    frame = picture(app, 'eager');
  } else {
    frame = make('span', { className: 'picture' }, make('span', { className: 'stand-in' }, icon('tv')));
  }
  const next = make('div', { className: 'on-screen' }, frame, make('div', {}, make('small', {}, 'On screen'), make('p', {}, app.title)));

  const old = $('on-screen').lastElementChild;
  // One that is already leaving would only be in the way.
  $('on-screen').replaceChildren(...(old ? [old] : []), next);
  if (first) return;
  const away = (y) => ({ opacity: 0, transform: calm.matches ? 'none' : `translateY(${y}px)` });
  const easing = 'cubic-bezier(0.23, 1, 0.32, 1)';
  old.ariaHidden = 'true';
  old.animate([{}, away(-4)], { duration: 120, easing, fill: 'forwards' }).onfinish = () => old.remove();
  next.animate([away(4), {}], { duration: 200, easing });
}

// Now playing

/** telka's own player, if it is open, or the app that Android says is playing. */
function playing() {
  if (state?.player) {
    return { ...state.player, own: true, app: 'telka', artist: '', speed: state.player.playing && !state.player.loading ? 1 : 0, canSeek: true };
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

let shownArt = '';

/** Shows the first of these pictures that loads, then the icon of the app, then only the glyph. */
async function renderArt(media) {
  const pictures = [...media?.art ?? []];
  if (media?.package) pictures.push(`/api/apps/icon?package=${encodeURIComponent(media.package)}`);
  const key = pictures.join(' ');
  if (key === shownArt) return;
  shownArt = key;
  const covers = media?.art?.length ?? 0;
  for (const [index, url] of pictures.entries()) {
    const image = make('img', { alt: '', referrerPolicy: 'no-referrer', src: url });
    // The phone may have no way to the internet.
    const loaded = await Promise.race([image.decode().then(() => true, () => false), new Promise((give) => setTimeout(give, 5000, false))]);
    // Something else plays by now.
    if (key !== shownArt) return;
    if (!loaded) continue;
    if (index >= covers) image.className = 'app-icon';
    else if (/^https?:\/\/[^/]*\.ytimg\.com\//.test(url) && image.naturalWidth < image.naturalHeight * 1.5) image.className = 'barred';
    showArt(make('span', {}, image));
    return;
  }
  showArt();
}

function showArt(next) {
  const old = [...$('art').querySelectorAll('span')];
  const fade = { duration: 200, easing: 'ease' };
  if (next) {
    $('art').append(next);
    next.animate([{ opacity: 0 }, { opacity: 1 }], fade).onfinish = () => old.forEach((other) => other.remove());
  } else {
    for (const other of old) other.animate([{ opacity: 1 }, { opacity: 0 }], fade).onfinish = () => other.remove();
  }
}

function renderPlaying() {
  const media = playing();
  // Without access to sessions, media keys still work and Android tells whether there is sound.
  const byKey = !media && !state.foreground && state.system.status === 'ready';
  const blind = !media && (byKey || !state.mediaAccess);
  root.classList.toggle('is-playing', media ? media.playing : blind && state.sounding);
  $('title').textContent = media ? media.title || media.app : blind && state.sounding ? 'Something is playing' : 'Nothing is playing';
  $('artist').textContent = media ? media.artist : byKey ? 'The buttons go to the app on screen' : blind ? 'Play, pause and skip still work' : 'Start something from Apps';
  // The app on screen is named below already.
  const here = media && (media.own ? state.foreground : !state.foreground && media.package === state.system.app);
  $('source').textContent = media && !here ? media.app : '';

  document.querySelector('.transport').classList.toggle('has-six', byKey);
  for (const action of ['rewind', 'forward']) document.querySelector(`[data-media=${action}]`).hidden = !byKey;
  $('seek').disabled = !media?.canSeek || !media.duration;
  for (const button of document.querySelectorAll('[data-media]')) {
    const { media: action } = button.dataset;
    button.disabled = !(
      blind || (media && (action === 'next' ? media.canNext : action === 'previous' ? media.canPrevious : true))
    );
  }

  // telka's own player has no picture, but telka has a sign.
  $('art').querySelector('svg').classList.toggle('filled', Boolean(media?.own));
  $('art').querySelector('use').setAttribute('href', media?.own ? '#i-telka' : '#i-tv');
  renderArt(media);

  $('no-access').hidden = state.mediaAccess;
  $('no-access-text').textContent = state.lowRam
    ? 'telka cannot see what is playing. Android 10 and older refuse this permission on devices with little memory, so this command may have no effect:'
    : 'telka cannot see what is playing. Allow it once from a computer:';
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

/** The icon in its frame, or the first letter of the name if the app has none. */
function picture(app, loading = 'lazy') {
  const image = make('img', { alt: '', loading });
  const frame = make('span', { className: 'picture', ariaHidden: 'true' }, image);
  image.addEventListener('load', () => {
    image.classList.toggle('banner', image.naturalWidth > image.naturalHeight);
    image.classList.add('loaded');
  });
  image.addEventListener('error', () => {
    frame.replaceChildren(make('span', { className: 'stand-in' }, [...app.title][0]?.toUpperCase() ?? ''));
  });
  image.src = `/api/apps/icon?package=${encodeURIComponent(app.package)}`;
  return frame;
}

const tiles = new Map();
function tile(app) {
  if (!tiles.has(app.package)) {
    const button = make('button', {
      className: 'tile',
      onclick: async () => (await tell('apps/launch', { package: app.package })) && toast(`Opening ${app.title}`),
    }, picture(app), make('span', {}, app.title));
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
  renderScreen();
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
    item.hide = action('eye', 'Hide');
    item.home = make('small', {}, 'Home screen');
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
  item.hide.ariaLabel = `${app.hidden ? 'Show' : 'Hide'} ${app.title}`;
  item.hide.querySelector('use').setAttribute('href', app.hidden ? '#i-eye-off' : '#i-eye');
  item.up.onclick = () => move(app, -1);
  item.down.onclick = () => move(app, 1);
  item.pin.onclick = () => setPinned(app.pinned ? pinned().filter((name) => name !== app.package) : [...pinned(), app.package]);
  item.hide.onclick = () => change('apps/hide', { package: app.package, hidden: !app.hidden }, () => {
    app.hidden = !app.hidden;
    if (app.hidden) app.pinned = false;
  });
  return item;
}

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
  // No input is left alone in a row.
  const sockets = inputs.filter((input) => !input.parent).length;
  $('inputs').style.setProperty('--columns', { 1: 1, 2: 2, 4: 2 }[sockets] ?? 3);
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
  renderPower();
  renderSystem();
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
showDigits($('code'));
showDigits($('control-code'));
connect();
