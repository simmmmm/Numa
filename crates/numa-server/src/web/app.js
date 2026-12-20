'use strict';

const app = document.getElementById('app');
const state = { me: null, sections: [], viewer: null, libraries: null, tints: new Map() };

function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (value == null || value === false) continue;
    if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else if (key === 'class') el.className = value;
    else if (key === 'style') Object.assign(el.style, value);
    else if (typeof value === 'boolean') el[key] = value;
    else el.setAttribute(key, value);
  }
  for (const child of children.flat(Infinity)) if (child != null && child !== false) el.append(child instanceof Node ? child : String(child));
  return el;
}

function group(label, card) {
  return h('div', { class: 'group' }, label && h('div', { class: 'section-label' }, label), card);
}

const ICONS = {
  close: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  info: '<circle cx="12" cy="12" r="10"/><path d="M12 16v-4"/><path d="M12 8h.01"/>',
  copy: '<rect width="14" height="14" x="8" y="8" rx="2" ry="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  download: '<path d="M12 15V3"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/><path d="m7 10 5 5 5-5"/>',
  back: '<path d="m15 18-6-6 6-6"/>',
  on: '<path d="m9 18 6-6-6-6"/>',
  expand: '<path d="M15 3h6v6"/><path d="m21 3-7 7"/><path d="m3 21 7-7"/><path d="M9 21H3v-6"/>',
  star: '<path d="M11.525 2.295a.53.53 0 0 1 .95 0l2.31 4.679a2.123 2.123 0 0 0 1.595 1.16l5.166.756a.53.53 0 0 1 .294.904l-3.736 3.638a2.123 2.123 0 0 0-.611 1.878l.882 5.14a.53.53 0 0 1-.771.56l-4.618-2.428a2.122 2.122 0 0 0-1.973 0L6.396 21.01a.53.53 0 0 1-.77-.56l.881-5.139a2.122 2.122 0 0 0-.611-1.879L2.16 9.795a.53.53 0 0 1 .294-.906l5.165-.755a2.122 2.122 0 0 0 1.597-1.16z"/>',
  more: '<circle cx="12" cy="12" r="1"/><circle cx="19" cy="12" r="1"/><circle cx="5" cy="12" r="1"/>',
  trash: '<path d="M3 6h18"/><path d="M19 6v14c0 1-1 2-2 2H7c-1 0-2-1-2-2V6"/><path d="M8 6V4c0-1 1-2 2-2h4c1 0 2 1 2 2v2"/><line x1="10" x2="10" y1="11" y2="17"/><line x1="14" x2="14" y1="11" y2="17"/>',
  edit: '<line x1="21" x2="14" y1="4" y2="4"/><line x1="10" x2="3" y1="4" y2="4"/><line x1="21" x2="12" y1="12" y2="12"/><line x1="8" x2="3" y1="12" y2="12"/><line x1="21" x2="16" y1="20" y2="20"/><line x1="12" x2="3" y1="20" y2="20"/><line x1="14" x2="14" y1="2" y2="6"/><line x1="8" x2="8" y1="10" y2="14"/><line x1="16" x2="16" y1="18" y2="22"/>',
  turn: '<path d="M21 12a9 9 0 1 1-9-9c2.52 0 4.93 1 6.74 2.74L21 8"/><path d="M21 3v5h-5"/>',
  flag: '<path d="M4 15s1-1 4-1 5 2 8 2 4-1 4-1V3s-1 1-4 1-5-2-8-2-4 1-4 1z"/><line x1="4" x2="4" y1="22" y2="15"/>',
  plus: '<path d="M5 12h14"/><path d="M12 5v14"/>',
  minus: '<path d="M5 12h14"/>',
  upload: '<path d="M12 3v12"/><path d="m17 8-5-5-5 5"/><path d="M21 15v4a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2v-4"/>',
  filter: '<path d="M3 6h18"/><path d="M7 12h10"/><path d="M10 18h4"/>',
  image: '<rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>',

  play: '<path d="M7 4.5v15a.5.5 0 0 0 .77.42l12-7.5a.5.5 0 0 0 0-.84l-12-7.5A.5.5 0 0 0 7 4.5z"/>',
  live: '<circle cx="12" cy="12" r="2"/><circle cx="12" cy="12" r="6"/><circle cx="12" cy="12" r="10" stroke-dasharray="2 3"/>',

  route: '<circle cx="6" cy="18" r="2.3"/><circle cx="18" cy="6" r="2.3"/><path d="M8.3 18H15a3 3 0 0 0 0-6H9a3 3 0 0 1 0-6h6.7"/>',
  heart: '<path d="M19 14c1.49-1.46 3-3.21 3-5.5A5.5 5.5 0 0 0 16.5 3c-1.76 0-3 .5-4.5 2-1.5-1.5-2.74-2-4.5-2A5.5 5.5 0 0 0 2 8.5c0 2.3 1.5 4.05 3 5.5l7 7Z"/>',
  list: '<path d="M3 12h.01"/><path d="M3 18h.01"/><path d="M3 6h.01"/><path d="M8 12h13"/><path d="M8 18h13"/><path d="M8 6h13"/>',
  calendar: '<path d="M8 2v4"/><path d="M16 2v4"/><rect width="18" height="18" x="3" y="4" rx="2"/><path d="M3 10h18"/>',
  images: '<path d="M18 22H4a2 2 0 0 1-2-2V6"/><path d="m22 13-1.296-1.296a2.41 2.41 0 0 0-3.408 0L11 18"/><circle cx="12" cy="8" r="2"/><rect width="16" height="16" x="6" y="2" rx="2"/>',
  pencil: '<path d="M21.174 6.812a1 1 0 0 0-3.986-3.987L3.842 16.174a2 2 0 0 0-.5.83l-1.321 4.352a.5.5 0 0 0 .623.622l4.353-1.32a2 2 0 0 0 .83-.497z"/><path d="m15 5 4 4"/>',
  check: '<path d="M20 6 9 17l-5-5"/>',

  sliders: '<g transform="scale(1.5)" fill="currentColor" stroke="none"><path d="M1 3.25h7v1.5H1zm11 0h3v1.5h-3zM1 11.25h2v1.5H1zm6 0h8v1.5H7z"/><circle cx="10" cy="4" r="2.25"/><circle cx="5" cy="12" r="2.25"/></g>',
  bold: '<path d="M6 12h9a4 4 0 0 1 0 8H7a1 1 0 0 1-1-1V5a1 1 0 0 1 1-1h7a4 4 0 0 1 0 8"/>',
  italic: '<line x1="19" x2="10" y1="4" y2="4"/><line x1="14" x2="5" y1="20" y2="20"/><line x1="15" x2="9" y1="4" y2="20"/>',
  burst: '<path d="M9 3h11a2 2 0 0 1 2 2v9"/><path d="M6 6h11a2 2 0 0 1 2 2v9"/><path d="M4 10h2l1.5-2h3l1.5 2H14a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H4a2 2 0 0 1-2-2v-7a2 2 0 0 1 2-2z"/><circle cx="9" cy="15.5" r="2.5"/>',
};

const DELETE_KEY = /Mac|iPhone|iPad/.test(navigator.userAgent) ? S.delKeyMac : S.delKey;
function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  for (const [key, value] of Object.entries({
    viewBox: '0 0 24 24', fill: 'none', stroke: 'currentColor', 'stroke-width': '1.7', 'stroke-linecap': 'round', 'stroke-linejoin': 'round', 'aria-hidden': 'true',
  })) svg.setAttribute(key, value);
  svg.innerHTML = ICONS[name];
  return svg;
}

const pending = { reads: 0, writes: 0, timer: null };
const loader = h('div', { class: 'loader', role: 'status', hidden: true }, ring(0.25), h('span'));
const toasts = h('div', { class: 'toasts', 'aria-live': 'polite' });
document.body.append(loader, toasts);
function waiting(write, by) {
  pending[write ? 'writes' : 'reads'] += by;
  loader.lastChild.textContent = pending.writes ? S.working : S.loading;
  if (pending.reads + pending.writes) pending.timer ??= setTimeout(() => { loader.hidden = false; }, 300);
  else { clearTimeout(pending.timer); pending.timer = null; loader.hidden = true; }
}

const unreachable = h('div', { class: 'banner', role: 'status', hidden: true });
function reach(ok) {
  unreachable.hidden = ok;
  if (!ok) unreachable.textContent = phrase('unreachable', { host: location.host });
}

async function api(path, options = {}) {
  if (options.quiet) return fetched(path, options);
  const write = (options.method || 'GET') !== 'GET';
  waiting(write, 1);
  try { return await fetched(path, options); } finally { waiting(write, -1); }
}
async function fetched(path, options) {
  const headers = { ...(options.body ? { 'Content-Type': 'application/json' } : {}), ...options.headers };
  const signal = options.wait ? AbortSignal.timeout(options.wait * 1000) : undefined;
  let response;
  try { response = await fetch('/api/v1/' + path, { credentials: 'same-origin', signal, ...options, headers }); } catch (error) {
    if (error.name === 'TimeoutError') throw new Error(S.tooSlow);
    reach(false);
    throw new Error(phrase('unreachable', { host: location.host }));
  }
  reach(true);
  const text = await response.text();
  let body = null;
  try { body = text ? JSON.parse(text) : null; } catch (_) { body = null; }
  if (response.status === 401 && !['login', 'setup', 'passkey/login'].includes(path)) {
    signIn();
    throw new Error(S.signInFirst);
  }
  if (!response.ok) throw new Error((body && body.error) || phrase('serverAnswered', { status: response.status }));
  return body;
}

const grouped = n => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, '\u00a0');

const filled = fraction => ({ transform: `scaleX(${Math.min(1, Math.max(0, fraction || 0))})` });

const charCount = text => [...text].length;
function charLimit(field, most) {
  if (charCount(field.value) > most) field.value = [...field.value].slice(0, most).join('');
}
const counted = n => `${grouped(n)} ${n === 1 ? S.photo : S.photos}`;
const starsOf = n => `${n} ${n === 1 ? S.star : S.stars}`;

const versions = new Map();
const versioned = (path, id) => path + (versions.has(id) ? (path.includes('?') ? '&' : '?') + 'v=' + versions.get(id) : '');
const thumb = (id, edge) => versioned(`/api/v1/photos/${id}/thumb?edge=${edge}`, id);
function monthName(month) {
  const [year, number] = month.split('-').map(Number);
  return new Date(Date.UTC(year, number - 1, 1)).toLocaleString(S.locale, { month: 'long', year: 'numeric', timeZone: 'UTC' });
}

const dayOf = new Intl.DateTimeFormat(S.locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' });
const named = photo => photo.name ? `${photo.name}, ${dayOf.format(photo.taken * 1000)}` : S.photograph;
const when = seconds => new Date(seconds * 1000).toLocaleString(S.locale, {
  day: 'numeric', month: 'long', year: 'numeric', hour: '2-digit', minute: '2-digit', timeZone: 'UTC',
});

function route() {
  const [path, query] = (location.hash.slice(1) || '/').split('?');

  return { path: path === '/devices' ? '/sign-in' : path, params: new URLSearchParams(query || '') };
}
function go(path, params) {
  const query = new URLSearchParams(Object.entries(params || {}).filter(([, value]) => value != null && value !== '')).toString();
  location.hash = path + (query ? '?' + query : '');
}

async function start() {
  let status;
  try { status = await api('status'); } catch (error) {
    app.replaceChildren(h('div', { class: 'gate' }, unreachable.hidden ? h('p', { class: 'said' }, error.message) : unreachable));

    setTimeout(start, 5000);
    return;
  }

  if (status.setup) return firstStart('account');

  state.passkeys = status.passkeys;
  try { state.me = await api('me'); } catch (_) { return; }
  adoptCopyEdge(state.me);
  if (state.me.must_change) return renewGate();
  if (!location.hash) history.replaceState(null, '', '#' + startPage());
  render();
  if (!await appSignIn()) whatsNew();
}

function gate(text, button, submit, also) {
  const name = h('input', { type: 'text', autocomplete: 'username', placeholder: S.name, required: true, autocapitalize: 'words' });
  const password = h('input', {
    type: 'password', placeholder: S.password, required: true,
    autocomplete: button === S.signIn ? 'current-password' : 'new-password',
  });
  gateOf(S.numaHome, text, [name, password], button, () => submit(name.value.trim(), password.value), also);
}

function gateOf(heading, text, fields, button, submit, also) {
  titled(button);
  const said = h('p', { class: 'said', role: 'status' });
  const other = also && h('button', { class: 'chip', type: 'button', onclick: async () => {
    said.textContent = '';
    try { await also[1](); } catch (error) { said.textContent = error.message; }
  } }, also[0]);
  const form = h('form', {
    onsubmit: async event => {
      event.preventDefault();
      said.textContent = '';
      try { await submit(); } catch (error) { said.textContent = error.message; }
    },
  }, h('img', { class: 'mark', src: '/mark.png', alt: '' }), h('h1', {}, heading), h('p', { class: 'body' }, text),
  fields, h('button', { class: 'primary', type: 'submit' }, button), other, said);
  app.replaceChildren(h('div', { class: 'gate' }, form));
  fields[0].focus();
}

const newPasswordField = (name, placeholder) => h('input', { type: 'password', name, placeholder, required: true, minlength: 8, autocomplete: 'new-password' });
function renewGate() {
  const fresh = newPasswordField('new', S.newPasswordHint), again = newPasswordField('again', S.passwordAgain);
  gateOf(S.newPassword, S.newPasswordText, [fresh, again], S.savePassword, async () => {
    if (fresh.value !== again.value) throw new Error(S.passwordsDiffer);
    await api('me/password', { method: 'PUT', body: JSON.stringify({ new: fresh.value }) });
    state.me.must_change = false;
    if (!location.hash) history.replaceState(null, '', '#' + startPage());
    render();
  });
}

async function changePassword() {
  const old = h('input', { type: 'password', name: 'old', placeholder: S.currentPassword, required: true, autocomplete: 'current-password' });
  const asked = await dialog(S.changePassword, S.changePasswordText, [old, newPasswordField('new', S.newPasswordHint), newPasswordField('again', S.passwordAgain)], S.change);
  if (!asked) return;
  if (asked.new !== asked.again) return toast(S.passwordsDiffer);
  try { await api('me/password', { method: 'PUT', body: JSON.stringify({ old: asked.old, new: asked.new }) }); toast(S.passwordChanged); } catch (error) { toast(error.message); }
}

function browserName() {
  const agent = navigator.userAgent;
  const browser = [['Edg/', 'Edge'], ['Firefox/', 'Firefox'], ['Chrome/', 'Chrome'], ['Safari/', 'Safari']].find(([mark]) => agent.includes(mark))?.[1] || S.browser;
  const system = [['iPhone', 'iPhone'], ['iPad', 'iPad'], ['Android', 'Android'], ['Mac OS X', 'Mac'], ['Windows', 'Windows'], ['Linux', 'Linux']].find(([mark]) => agent.includes(mark))?.[1];
  return system ? phrase('browserOn', { browser, system }) : browser;
}

function signIn() {
  state.me = null;
  closeViewer(false);

  gate(S.signInText, S.signIn, signInAs, state.passkeys && window.PublicKeyCredential && [S.signInWithPasskey, signInWithPasskey]);
}

async function signInAs(name, password) {
  await signedIn(await api('login', { method: 'POST', body: JSON.stringify({ name, password, device: browserName() }) }));
}

async function signedIn(me) {
  state.me = await api('me').catch(() => ({ name: me.name, admin: me.admin, manage: false, must_change: me.must_change }));
  adoptCopyEdge(state.me);
  state.libraries = null;
  if (state.me.must_change) return renewGate();
  if (!location.hash) history.replaceState(null, '', '#' + startPage());
  render();
  if (!await appSignIn()) whatsNew();
}

const b64u = bytes => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const unb64u = text => Uint8Array.from(atob(text.replace(/-/g, '+').replace(/_/g, '/')), letter => letter.charCodeAt(0));

const passkeyAsked = made => made.catch(error => { throw new Error(error.name === 'NotAllowedError' ? S.passkeyNotUsed : error.message); });

async function signInWithPasskey() {
  const asked = await api('passkey/challenge', { method: 'POST' });
  const shown = await passkeyAsked(navigator.credentials.get({ publicKey: { challenge: unb64u(asked.challenge), rpId: asked.rp, userVerification: 'required' } }));
  const said = shown.response;
  await signedIn(await api('passkey/login', { method: 'POST', body: JSON.stringify({
    id: b64u(shown.rawId), client: b64u(said.clientDataJSON), data: b64u(said.authenticatorData), signature: b64u(said.signature), device: browserName(),
  }) }));
}

async function addPasskey() {
  const password = h('input', { type: 'password', name: 'password', placeholder: S.currentPassword, required: true, autocomplete: 'current-password' });
  const asked = await dialog(S.addPasskey, S.addPasskeyText, [password], S.continue);
  if (!asked) return false;
  const offer = await api('passkeys/options', { method: 'POST', body: JSON.stringify({ password: asked.password }) });
  const made = await passkeyAsked(navigator.credentials.create({ publicKey: {
    challenge: unb64u(offer.challenge), rp: offer.rp,
    user: { id: unb64u(offer.user.id), name: offer.user.name, displayName: offer.user.name },
    pubKeyCredParams: [{ type: 'public-key', alg: -7 }],
    authenticatorSelection: { residentKey: 'required', userVerification: 'required' },
    attestation: 'none',
    excludeCredentials: offer.exclude.map(id => ({ type: 'public-key', id: unb64u(id) })),
  } }));
  const said = made.response;
  if (!said.getPublicKey || !said.getPublicKey()) throw new Error(S.passkeyUnsupported);

  await api('passkeys', { method: 'POST', body: JSON.stringify({
    id: b64u(made.rawId), client: b64u(said.clientDataJSON), attestation: b64u(said.attestationObject),
    data: said.getAuthenticatorData ? b64u(said.getAuthenticatorData()) : undefined, key: b64u(said.getPublicKey()),
    alg: said.getPublicKeyAlgorithm(), label: browserName(),
  }) });
  toast(S.passkeyAdded);
  return true;
}

async function removePasskey(one) {
  const password = h('input', { type: 'password', name: 'password', placeholder: S.currentPassword, required: true, autocomplete: 'current-password' });
  const asked = await dialog(S.removePasskey, phrase('removePasskeyText', { label: one.label }), [password], S.remove);
  if (!asked) return false;
  await api('passkeys/remove', { method: 'POST', body: JSON.stringify({ id: one.id, password: asked.password }) });
  toast(S.passkeyRemoved);
  return true;
}

async function appSignIn() {
  const asked = new URLSearchParams(location.search);
  const challenge = asked.get('app'), to = asked.get('to') || 'numa';
  if (!challenge) return false;
  history.replaceState(null, '', location.pathname + location.hash);
  const port = Number(to);
  const back = to === 'numa' ? 'numa://home-sign-in' : Number.isInteger(port) && port >= 1024 && port <= 65535 ? `http://127.0.0.1:${port}/` : null;
  if (!back) return true;
  const device = (asked.get('device') || '').slice(0, 60) || S.aNumaApp;
  if (!await ask(S.appSignIn, phrase('appSignInText', { device, name: state.me.name }), S.allow)) return true;
  try {
    const { code } = await api('app/allow', { method: 'POST', body: JSON.stringify({ challenge }) });
    location.href = `${back}?code=${code}`;
    toast(S.appSignedIn);
  } catch (error) { toast(error.message); }
  return true;
}

async function libraries() {
  state.libraries = state.libraries || await api('libraries');
  return state.libraries;
}
const libraryName = library => library.mine ? S.sentHome : library.name;

let synced = { at: 0, asked: null };
function syncedWith(id) {
  if (Date.now() - synced.at > 30000) synced = { at: Date.now(), asked: api('sync', { quiet: true }).catch(() => ({})) };
  const line = h('div', { class: 'caption', hidden: true });
  synced.asked.then(all => {
    if (!all[id]?.length) return;
    line.textContent = phrase('syncedWith', { devices: all[id].join(', ') });
    line.hidden = false;
  });
  return line;
}

window.addEventListener('hashchange', () => { if (state.me) render(); });

const TITLES = { '/today': S.today, '/libraries': S.libraries, '/people': S.people, '/albums': S.albums, '/places': S.places, '/import': S.importPage, '/tidy': S.tidyUp, '/trash': S.trash, '/proofs': S.proofs,
  '/safe': S.settings, '/experiments': S.settings, '/reach': S.settings, '/activity': S.settings, '/accounts': S.settings, '/sign-in': S.settings, '/cameras': S.settings };
const titled = page => { document.title = page ? `${page} · ${S.numaHome}` : S.numaHome; };
function pageTitle(path, params) {
  if (['/accounts', '/cameras', '/reach'].includes(path) && !state.me.admin) path = '/';
  if (path === '/proofs' && !proofsOn()) path = '/';
  if (TITLES[path]) return TITLES[path];
  if (params.get('q')) return S.search;

  return params.get('person') || (params.get('library') && S.library) || (params.get('album') && S.album) || S.photosPage;
}

function render() {
  if (state.me.first_start) return firstStart(state.me.first_start);
  const { path, params } = route();
  const back = cameBack;
  cameBack = false;
  closeViewer(false);
  titled(pageTitle(path, params));
  const main = h('main');
  app.replaceChildren(header(path, params), placesNav(path, params), unreachable, h('div', { class: 'cardbar', hidden: true }), sendBar(), main);
  cardBar();
  activityBadge();
  const head = SAFE.includes(path) && safeHead(path);
  if (head) main.append(head);
  if (path === '/safe') return safePage(main);
  if (path === '/reach' && state.me.admin) return reachPage(main);
  if (path === '/today') return today(main, params);
  if (path === '/activity') return activityPage(main);
  if (path === '/import') return importPage(main);
  if (path === '/trash') return trashPage(main);
  if (path === '/proofs' && proofsOn()) return proofsPage(main);
  if (path === '/experiments') return experimentsPage(main);
  if (path === '/tidy') return tidyPage(main, params);
  if (path === '/people') return people(main);
  if (path === '/albums') return albums(main);
  if (path === '/places') return placesPage(main, params);
  if (path === '/libraries') return shelves(main);
  if (path === '/accounts' && state.me.admin) return accounts(main);
  if (path === '/sign-in') return signInPage(main);
  if (path === '/cameras' && state.me.admin) return cameras(main);
  if (params.get('q')) return search(main, params);
  return timeline(main, params, back);
}

function header(path, params) {

  const search = searchField(path === '/' ? params : new URLSearchParams());
  const bar = h('header', {});
  const who = h('button', { class: 'chip who', 'aria-haspopup': 'menu', onclick: event => {
    event.stopPropagation();
    menu(bar, [
      h('div', { class: 'section-label' }, state.me.name),
      h('button', { onclick: async () => {
        const start = startPage() === '/today' ? 'photos' : 'today';
        try { await api('me', { method: 'PUT', body: JSON.stringify({ start }) }); state.me.start = start; } catch (error) { toast(error.message); }
      } }, startPage() === '/today' ? S.startOnPhotos : S.startOnToday),
      h('div', { class: 'section-label' }, S.settings),
      ...settingsTabs().map(([label, to]) => h('button', { onclick: () => go(to) }, label)),
      h('button', { onclick: async () => { await api('logout', { method: 'POST' }).catch(() => {}); signIn(); } }, S.signOut),
    ]);
  } }, state.me.name);

  bar.append(h('a', { class: 'mark-link', href: '#' + startPage(), 'aria-label': S.numaHome }, h('img', { class: 'mark', src: '/mark.png', alt: '' })),
    badgeButton(), search, h('button', { class: 'chip add', title: S.addPhotosEll, 'aria-label': S.addPhotosEll, onclick: addPhotos }, icon('upload'), h('span', { class: 'what' }, S.addPhotosEll)), who);
  return bar;
}

const OWNERS = { library: '/libraries', album: '/albums', person: '/people' };
function placesNav(path, params) {
  const owner = path === '/' && Object.keys(OWNERS).find(key => params.get(key));

  const here = owner ? OWNERS[owner] : SAFE.includes(path) ? '/safe' : path;
  const place = (label, to, extra) => h('button', { class: 'place-link' + (here === to ? ' chosen' : '') + (extra ? ' extra' : ''),
    'aria-current': here === to ? 'page' : null, onclick: () => go(to) }, label);
  const rest = [
    h('div', { class: 'section-label extra' }, S.archive),
    place(S.importPage, '/import', true), place(S.tidyUp, '/tidy', true), place(S.trash, '/trash', true), proofsOn() && place(S.proofs, '/proofs', true),
  ];

  const group = (label, to, key) => {
    const open = navOpen().includes(key);
    const list = h('div', { class: 'rail' });
    const entries = h('div', { class: 'place-entries extra', inert: !open }, list);
    const fill = items => list.replaceChildren(...items.map(([value, name, count, look]) => {
      const chosen = owner === key && params.get(key) === String(value);

      const row = key === 'album' && look;
      const trip = shownKind(row?.kind) === 'trip';
      look = key === 'person' ? h('img', { class: 'face', src: thumb(look, 256), loading: 'lazy', alt: '' })
        : trip ? routeMark() : h('i', { class: 'tint', style: { background: key === 'library' ? `var(--library-tint-${look})` : null } });
      const entry = h('button', { class: 'place-entry' + (chosen ? ' chosen' : ''), 'aria-current': chosen ? 'page' : null,
        onclick: () => go('/', { [key]: value }) }, look, h('span', { class: 'name' }, name), h('span', { class: 'caption' }, grouped(count)));
      if (key === 'album') entry.addEventListener('contextmenu', event => { event.preventDefault(); menuAt(event.clientX, event.clientY, albumItems({ key: value, name, kind: row?.kind, may_change: changeable(row), count: row?.count, empty: row?.count === 0 && !row?.chapters })); });
      peekOn(entry, `${key}=${encodeURIComponent(value)}`, name, count);
      return entry;
    }));
    if (open) navEntries(key, fill);
    const link = place(label, to);

    const mark = open => {
      const chosen = here === to && !(open && owner === key && matchMedia('(min-width: 900px)').matches);
      link.classList.toggle('chosen', chosen);
      if (chosen) link.setAttribute('aria-current', 'page'); else link.removeAttribute('aria-current');
    };
    mark(open);
    const fold = h('button', { class: 'place-fold extra', 'aria-expanded': String(open), 'aria-label': phrase('everyOne', { label }),
      onclick: () => {
        const now = !box.classList.contains('open');
        navOpen(key, now);
        box.classList.toggle('open', now);
        entries.inert = !now;
        fold.setAttribute('aria-expanded', String(now));
        mark(now);
        if (now) navEntries(key, fill);
      } }, icon('on'));
    const box = h('div', { class: 'place-group' + (open ? ' open' : '') }, h('div', { class: 'place-head' }, link, fold), entries);
    return box;
  };

  const albums = group(S.albums, '/albums', 'album');
  albums.classList.add('extra');

  const places = place(S.places, '/places', true);
  const towns = h('span', { class: 'caption' }, navLists.places != null ? grouped(navLists.places) : '');
  places.append(towns);
  places.classList.add('counted');
  if (navLists.places == null) api('places?count=1', { quiet: true }).then(found => {
    towns.textContent = grouped(found.count);
    if (!found.looking) navLists.places = found.count;
  }, () => {});
  const nav = h('nav', { class: 'places-nav', 'aria-label': S.places },
    place(S.today, '/today'), place(S.photosPage, '/'), group(S.libraries, '/libraries', 'library'), group(S.people, '/people', 'person'), albums, places, rest);
  const extras = ['/albums', '/places', '/import', '/tidy', '/trash', '/proofs'];
  nav.append(h('button', { class: 'place-link more' + (extras.includes(here) ? ' chosen' : ''), 'aria-haspopup': 'menu', onclick: event => {
    event.stopPropagation();
    menu(nav, [place(S.albums, '/albums'), place(S.places, '/places'), ...rest].filter(Boolean).map(one => one.tagName === 'BUTTON'
      ? h('button', { class: one.classList.contains('chosen') ? 'chosen' : null, onclick: () => one.click() }, one.textContent)
      : h('div', { class: 'section-label' }, one.textContent)));
  } }, S.more));
  return nav;
}

function navOpen(key, open) {
  let keys = [];
  try { keys = JSON.parse(localStorage.getItem('numa-nav-open')) || []; } catch (_) {  }
  if (key === undefined) return keys;
  keys = keys.filter(one => one !== key).concat(open ? [key] : []);
  try { localStorage.setItem('numa-nav-open', JSON.stringify(keys)); } catch (_) {  }
}

const navLists = {};
function navEntries(key, fill) {
  if (navLists[key]) fill(navLists[key]);
  const asked = {
    library: () => Promise.all([libraries(), api('timeline', { quiet: true }).then(tintsOf)]).then(([list, tints]) =>
      list.filter(one => one.count || !one.mine).map(one => [one.id, libraryName(one), one.count, tints.get(one.id) ?? 0])),
    person: () => api('people').then(list => list.map(one => [one.name, one.name, one.count, one.portrait])),
    album: () => api('albums').then(list => list.map(one => [one.key, one.name, one.count, one])),
  }[key];
  asked().then(list => { navLists[key] = list; fill(list); }).catch(() => {});
}

const peeks = new Map();
function peekOn(entry, query, name, count) {
  if (!matchMedia('(hover: hover)').matches) return;
  let timer;
  entry.addEventListener('pointerenter', () => { timer = setTimeout(() => peek(entry, query, name, count), 350); });
  entry.addEventListener('pointerleave', () => { clearTimeout(timer); peeks.get(query)?.remove(); });
}
function peek(entry, query, name, count) {
  if (!peeks.has(query)) {
    const months = api('timeline?' + query, { quiet: true });
    const caption = h('div', { class: 'caption' }, counted(count));
    months.then(list => { if (list.length) caption.textContent += ' · ' + span(list.map(one => one.month).sort()); }).catch(() => {});
    peeks.set(query, h('div', { class: 'peek', 'aria-hidden': 'true' }, stack(query, months), h('div', { class: 'name' }, name), caption));
  }
  const card = peeks.get(query);
  const box = entry.getBoundingClientRect();
  card.style.top = `${Math.max(8, Math.min(innerHeight - 220, box.top + box.height / 2 - 100))}px`;
  entry.closest('nav').append(card);
}
const shortMonth = month => monthName(month).replace(/^(\w{3})\w*/, '$1');
const span = months => months[0] === months.at(-1) ? shortMonth(months[0]) : `${shortMonth(months[0])} – ${shortMonth(months.at(-1))}`;

let openMenu = null;
function closeMenu() {
  if (!openMenu) return;
  const { box, opener } = openMenu;
  openMenu = null;
  box.remove();
  if (opener?.isConnected) opener.focus({ preventScroll: true });
  holdLoupe();
}
function showMenu(box, place) {
  closeMenu();
  const opener = document.activeElement;
  place();
  openMenu = { box, opener };
  const items = () => [...box.querySelectorAll('button, a')];
  for (const item of items()) item.setAttribute('role', 'menuitem');
  for (const rule of box.querySelectorAll('.rule')) rule.setAttribute('role', 'separator');
  box.addEventListener('keydown', event => {
    const all = items();
    const at = all.indexOf(document.activeElement);
    const to = { ArrowDown: at + 1, ArrowRight: at + 1, ArrowUp: at - 1, ArrowLeft: at - 1, Home: 0, End: all.length - 1 }[event.key];
    if (event.key === 'Tab') return closeMenu();
    if (to == null) return;
    event.preventDefault();
    event.stopPropagation();
    all[(to + all.length) % all.length]?.focus();
  });
  items()[0]?.focus({ preventScroll: true });
  setTimeout(() => document.addEventListener('click', () => { if (openMenu?.box === box) closeMenu(); }, { once: true }));
}

function menu(parent, items) {
  const box = h('div', { class: 'menu', role: 'menu' }, items);
  showMenu(box, () => parent.append(box));
}

const downloadItems = (original, jpeg) => [
  original && h('a', { href: original, download: '' }, S.original),
  h('a', { href: jpeg, download: '' }, S.jpegFull),
  h('a', { href: `${jpeg}${jpeg.includes('?') ? '&' : '?'}edge=2048`, download: '' }, phrase('jpegEdge', { edge: 2048 })),
];

function menuAt(x, y, items, above) {
  const box = h('div', { class: 'menu floating', role: 'menu' }, items);
  showMenu(box, () => {
    document.body.append(box);
    const { width, height } = box.getBoundingClientRect();
    box.style.left = Math.max(8, Math.min(above ? x - width / 2 : x, innerWidth - width - 8)) + 'px';
    box.style.top = Math.max(8, Math.min(above ? y - height - 8 : y, innerHeight - height - 8)) + 'px';
  });
}
const menuOver = (button, items) => {
  const box = button.getBoundingClientRect();
  menuAt(box.left + box.width / 2, box.top, items, true);
};

const fault = message => h('p', { class: 'body fault' }, message);
function empty(title, text, failed, symbol) {
  return h('div', { class: 'empty' }, symbol && icon(symbol), h('h2', {}, title), failed ? fault(text) : h('p', { class: 'body' }, text));
}

const SIZE = { min: 120, max: 440, step: 40, rest: 200 };
let photoSize = SIZE.rest;
try { photoSize = Number(localStorage.getItem('numa-photo-size')) || SIZE.rest; } catch (_) {  }

const SORTS = {
  date: [S.sortDate, S.oldestFirst, S.newestFirst], name: [S.sortName, S.aToZ, S.zToA], rating: [S.sortRating, S.highestFirst, S.lowestFirst],
  sharpness: [S.sortSharpness, S.sharpestFirst, S.softestFirst], suggestion: [S.sortSuggestion, S.bestFirst, S.weakestFirst],
  label: [S.colourLabel, S.redFirst, S.noLabelFirst],
};
let viewSort = { sort: 'date', reversed: false };
try { Object.assign(viewSort, JSON.parse(localStorage.getItem('numa-sort') || '{}')); } catch (_) {  }
if (!SORTS[viewSort.sort]) viewSort = { sort: 'date', reversed: false };
const sortQuery = () => [viewSort.sort !== 'date' && ['sort', viewSort.sort], viewSort.reversed && ['reversed', '1']].filter(Boolean);
const rowHeight = () => innerWidth < 720 ? 110 : photoSize;

const tileWide = () => innerWidth < 720 ? 150 : Math.round(photoSize * 0.75);
document.documentElement.style.setProperty('--tile', tileWide() + 'px');
const GAP = 3;

async function timeline(main, params, back) {
  const narrowed = narrowedBy(params);

  if (await albumPage(main, params, narrowed)) return;
  const query = new URLSearchParams([...narrowed, ...sortQuery()]).toString();

  const dividers = !sortQuery().length && narrowed.every(([name]) => ['album', 'flag', 'rating'].includes(name)) && gridAlbums.get(params.get('album'))?.sections;
  const chaptered = dividers?.length ? dividers.map(section => ({ month: 'all', chapter: section.chapter, count: section.count, title: section.chapter === 'none' ? S.inNoChapter : section.name, album: params.get('album') })) : null;

  const asked = chaptered ? Promise.resolve({ months: chaptered }) : api('timeline' + (query ? '?' + query : '')).then(months => ({ months }), error => ({ error }));
  const filters = await filterRow(params, narrowed);
  main.append(filters.head, filters.row, filters.line);
  const hidden = gridAlbums.get(params.get('album'))?.hidden;
  if (hidden?.length) main.append(hiddenBlock(params.get('album'), hidden, render));
  const { months, error } = await asked;
  if (error) {
    main.append(empty(S.nothingToShow, error.message, true));
    return;
  }
  if (!main.isConnected) return;
  filters.count.textContent = counted(months.reduce((sum, month) => sum + month.count, 0));
  if (months.length && months[0].month !== 'all') filters.dates.textContent = spanOf(months);
  if (!months.length) {
    main.append(narrowed.length
      ? empty(S.nothingHere, S.noFilterMatch)
      : empty(S.noPhotosYet, S.noPhotosText));
    return;
  }
  state.sections = months.map(month => monthSection(month, query));
  main.append(...state.sections.map(section => section.el));

  if (months.length > 1 && !chaptered) {
    main.classList.add('scrubbed');
    app.append(scrubber(months, state.sections));
  }
  const near = new IntersectionObserver(entries => {
    for (const entry of entries) {
      if (!entry.isIntersecting) continue;

      state.sections.find(section => section.el === entry.target)?.load().then(() => { near.unobserve(entry.target); hold?.(); }, () => {});
    }
  }, { rootMargin: '1500px 0px' });
  const hold = back ? await returnTo(state.sections, main) : null;
  state.sections.forEach(section => near.observe(section.el));
}

let cameBack = true;
const placeKey = () => 'numa-place:' + location.hash;
const headLine = () => (document.querySelector('header')?.offsetHeight || 0) + 1;
function keepPlace() {
  const sections = state.sections?.filter(section => section.month && section.el.isConnected);
  const section = sections?.find(one => one.el.getBoundingClientRect().bottom > headLine());
  if (!section) return;
  const place = { month: section.month, into: headLine() - section.el.getBoundingClientRect().top };
  try { sessionStorage.setItem(placeKey(), JSON.stringify(place)); } catch (_) {  }
}
addEventListener('pagehide', keepPlace);
document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'hidden') keepPlace(); });

async function returnTo(sections, main) {
  let place = null;
  try { place = JSON.parse(sessionStorage.getItem(placeKey())); } catch (_) {  }
  const at = sections.findIndex(section => section.month === place?.month);
  if (at < 0) return null;
  await Promise.allSettled(sections.slice(Math.max(0, at - 1), at + 2).map(section => section.load()));
  let held = main.isConnected;
  const back = () => held && main.isConnected && scrollTo(0, sections[at].el.getBoundingClientRect().top + scrollY - headLine() + place.into);
  back();
  for (const kind of ['wheel', 'touchstart', 'keydown', 'pointerdown']) addEventListener(kind, () => { held = false; }, { once: true, passive: true });
  return back;
}

const FILTERS = ['library', 'album', 'chapter', 'person', 'place', 'region', 'camera', 'date', 'by', 'thing', 'keyword', 'flag', 'rating', 'label', 'q'];
const narrowedBy = params => FILTERS.filter(key => params.get(key)).map(key => [key, params.get(key)]);
const narrow = (params, change) => go('/', { ...Object.fromEntries(narrowedBy(params)), ...change });

const FLAGGED = { pick: S.picked, reject: S.rejected, none: S.noFlag };

const LABELS = ['red', 'yellow', 'green', 'blue'];
const labelDot = label => h('i', { class: 'label-dot ' + label, 'aria-hidden': 'true' });
const labelled = label => !!label && label !== 'none';

const rated = n => h('span', { class: 'rated' }, icon('star'), Number(n) === 5 ? '5' : phrase('orMore', { n }));
const ratedSaid = n => Number(n) === 5 ? starsOf(5) : phrase('starsOrMore', { n });

const dateName = value => value.length === 4 ? value : value.length === 7 ? monthName(value) : dayOf.format(Date.parse(value + 'T00:00:00Z') || 0);

async function filterRow(params, narrowed, page = {}) {
  const owner = Object.keys(OWNERS).find(key => params.get(key));

  const [list, albums] = await Promise.all([libraries().catch(() => []), params.get('album') ? api('albums').catch(() => []) : []]);
  const library = list.find(one => String(one.id) === params.get('library'));
  const albumRow = albums.find?.(album => album.key === params.get('album'));
  const names = {
    library: library ? libraryName(library) : S.library,
    album: albums.find(album => album.key === params.get('album'))?.name || S.album,
    person: params.get('person'),
  };
  if (owner) titled(names[owner]);
  const count = h('span', { class: 'caption count' });
  const dates = h('span');
  const flag = params.get('flag'), rating = params.get('rating');

  const said = (key, short) => {
    const value = params.get(key);
    const name = value === 'Unknown' ? S.unknown : value;
    return { library: names.library, album: names.album, chapter: chapterSaid(value), date: dateName(value), by: short ? name : phrase('takenByName', { name }),
      flag: FLAGGED[flag], rating: ratedSaid(rating), label: S.labelled[value] }[key] ?? value;
  };
  const preset = (label, on, change, spoken) => h('button', { class: 'chip preset' + (on ? ' chosen' : ''), 'aria-pressed': String(on), 'aria-label': spoken, onclick: () => narrow(params, change) }, label);

  const active = narrowed.filter(([key, value]) => key !== owner && !(key === 'flag' && value === 'pick') && !(key === 'rating' && value === '3'))
    .map(([key]) => h('button', { class: 'chip on' + (key === 'thing' ? ' numa-saw' : ''), 'aria-label': phrase('removeFilter', { name: said(key) }), onclick: () => narrow(params, { [key]: null }) },
      key === 'rating' ? rated(rating) : said(key), h('span', { class: 'x' }, icon('close'))));
  const row = h('div', { class: 'filters one' },
    h('button', { class: 'chip filter', 'aria-haspopup': 'menu', onclick: event => { event.stopPropagation(); filterMenu(event.currentTarget, params, list, said); } }, icon('filter'), S.filter),
    h('span', { class: 'divider' }),
    preset(S.all, !flag && !rating, { flag: null, rating: null }),
    preset(S.picks, flag === 'pick', { flag: flag === 'pick' ? null : 'pick' }),
    preset(rated(3), rating === '3', { rating: rating === '3' ? null : 3 }, ratedSaid(3)),
    active, count, !params.get('q') && sortButton(params), sizeSlider());
  const back = owner && { library: S.libraries, album: S.albums, person: S.people }[owner];
  const head = h('div', { class: 'collection-head' },
    back && h('button', { class: 'round small', 'aria-label': back, title: back, onclick: () => go(OWNERS[owner]) }, icon('back')),
    h('div', { class: 'titles' }, h('h1', {}, owner ? names[owner] : params.get('q') ? S.search : S.photosPage), h('div', { class: 'caption' }, dates),
      owner === 'library' && library && syncedWith(library.id)),
    h('div', { class: 'act' },

      owner === 'library' && library && tidyEntry(library),
      owner === 'library' && library && ((state.me.admin && !library.mine) || library.level === 'edit') && h('button', { class: 'round small', 'aria-label': S.more, title: S.more, 'aria-haspopup': 'menu', onclick: event => {
        event.stopPropagation();
        const at = event.currentTarget.getBoundingClientRect();
        menuAt(at.left, at.bottom + 6, [
          ...(state.me.admin && !library.mine ? [h('button', { onclick: () => renameLibrary(library) }, S.renameEll), h('button', { onclick: () => whoSees(library) }, S.whoSeesEll)] : []),

          library.level === 'edit' && tripsOn() && [state.me.admin && !library.mine && h('div', { class: 'rule' }), h('button', { onclick: () => makeTripDialog({ library: library.id }) }, S.makeTripEll)],

          h('button', { onclick: () => cameraClocksDialog(`libraries/${library.id}/cameras`, S.cameraClocksFolder, render) }, S.cameraClocksEll)]);
      } }, icon('more')),
      owner === 'album' && h('button', { class: 'round small', 'aria-label': S.more, title: S.more, 'aria-haspopup': 'menu', onclick: event => {
        event.stopPropagation();
        const at = event.currentTarget.getBoundingClientRect();

        const now = albumNow?.key === params.get('album') && albumNow.main.isConnected ? albumNow.page : null;
        const count = now ? now.count : albumRow?.count ?? page.count;
        menuAt(at.left, at.bottom + 6, albumItems({ key: params.get('album'), name: names.album, kind: now?.kind ?? page.kind ?? albumRow?.kind, may_change: page.may_change ?? changeable(albumRow),
          count, empty: now ? !now.count && !now.chapters.length : count === 0 }));
      } }, icon('more')),
      selectToggle()));

  const words = params.get('q'), tokens = tokensOf(params);
  const line = h('p', { class: 'section-label searched', hidden: !words && !tokens.some(key => key !== owner) },
    [...tokens.map(key => said(key, true)), words && `"${words}"`].filter(Boolean).join(' · '));
  return { head, row, line, count, dates };
}

const sortSaid = sort => SORTS[sort][0];
function sortButton(params) {
  const oldest = !!(params.get('library') || params.get('album'));
  const words = sort => { const [name, ahead, back] = SORTS[sort]; return sort === 'date' && !oldest ? [name, back, ahead] : [name, ahead, back]; };
  const set = change => {
    Object.assign(viewSort, change);
    try { localStorage.setItem('numa-sort', JSON.stringify(viewSort)); } catch (_) {  }
    render();
  };
  const [name, ahead, back] = words(viewSort.sort);
  return h('button', { class: 'chip' + (viewSort.sort !== 'date' || viewSort.reversed ? ' chosen' : ''), 'aria-haspopup': 'menu', title: S.sortBy, onclick: event => {
    event.stopPropagation();
    const at = event.currentTarget.getBoundingClientRect();
    const item = (label, on, change) => h('button', { class: on ? 'chosen' : null, onclick: () => set(change) }, label);
    menuAt(at.left, at.bottom + 6, [
      h('div', { class: 'section-label' }, S.sortBy),
      Object.keys(SORTS).map(sort => item(SORTS[sort][0], viewSort.sort === sort, { sort })),
      h('div', { class: 'rule' }),
      item(ahead, !viewSort.reversed, { reversed: false }),
      item(back, viewSort.reversed, { reversed: true }),
    ]);
  } }, `${name} · ${viewSort.reversed ? back : ahead}`);
}

function sizeSlider() {
  const input = h('input', { type: 'range', min: SIZE.min, max: SIZE.max, step: SIZE.step, value: photoSize, 'aria-label': S.photoSize,
    oninput: () => {
      photoSize = Number(input.value);
      try { localStorage.setItem('numa-photo-size', photoSize); } catch (_) {  }
      relayout();
    },
    ondblclick: () => { input.value = SIZE.rest; input.dispatchEvent(new Event('input')); } });
  return h('label', { class: 'size', title: S.photoSize }, icon('image'), input, icon('image'));
}

function filterMenu(button, params, list, said) {
  const asked = api('filters?' + new URLSearchParams(narrowedBy(params)), { quiet: true });
  asked.catch(() => {});
  const box = h('div', { class: 'menu floating filter-menu', role: 'menu' });

  const place = () => {
    const at = button.getBoundingClientRect(), { width, height } = box.getBoundingClientRect();
    box.style.left = Math.max(8, Math.min(at.left, innerWidth - width - 8)) + 'px';
    box.style.top = Math.max(8, Math.min(at.bottom + 6, innerHeight - height - 8)) + 'px';
  };
  const fill = items => {
    box.replaceChildren(...items.flat(Infinity).filter(Boolean));
    for (const item of box.querySelectorAll('button')) item.setAttribute('role', 'menuitem');
    place();
    (box.querySelector('button.chosen') || box.querySelector('button:not(.back)') || box.querySelector('button'))?.focus({ preventScroll: true });
  };
  const choice = (key, value, label, count, look, spoken) => {
    const on = params.get(key) === String(value);
    return h('button', { class: [on && 'chosen', look].filter(Boolean).join(' ') || null, 'aria-label': spoken, onclick: () => narrow(params, { [key]: on ? null : value }) },
      label, h('span', { class: 'caption' }, grouped(count)));
  };
  const note = text => h('div', { class: 'caption note' }, text);
  const choices = (key, data) => {
    const rows = {
      library: () => {
        const counts = new Map(data.libraries);
        return [h('button', { class: params.get('library') ? null : 'chosen', onclick: () => narrow(params, { library: null }) }, S.allLibraries),
          list.filter(one => counts.has(one.id)).map(one => choice('library', one.id, libraryName(one), counts.get(one.id)))];
      },
      person: () => data.people.map(([name, n]) => choice('person', name, name, n)),
      place: () => [data.places.map(land => [choice('place', land.country, land.country, land.count),
        land.towns.map(([town, n]) => choice('place', town, town, n, 'town'))]),
      data.looking ? note(S.lookingWhere) : !data.places.length && note(S.noPlaces)],
      camera: () => data.cameras.map(([name, n]) => choice('camera', name, name, n)),
      date: () => data.years.map(([year, n]) => choice('date', year, year, n)),
      by: () => data.by.map(([account, n]) => choice('by', account || 'Unknown', account || S.unknown, n)),
      flag: () => {
        const counts = new Map(data.flags);
        return Object.entries(FLAGGED).map(([value, label]) => choice('flag', value, label, counts.get(value) || 0));
      },
      rating: () => [1, 2, 3, 4, 5].map(n => choice('rating', n, rated(n), data.ratings.slice(n).reduce((a, b) => a + b, 0), null, ratedSaid(n))),
      label: () => {
        const counts = new Map(data.labels);
        return [...LABELS, 'none'].map(value => choice('label', value, h('span', { class: 'labelled' }, labelled(value) && labelDot(value), S.labels[value]), counts.get(value) || 0, null, S.labels[value]));
      },
      thing: () => data.things.map(([thing, n]) => choice('thing', thing, thing, n, 'numa-saw')),
    }[key]().flat(Infinity).filter(Boolean);
    return rows.length ? rows : [note(S.nothingToChoose)];
  };
  const SECTIONS = [['library', S.library], ['person', S.people], ['place', S.places], ['camera', S.cameras], ['date', S.dates],
    ['by', S.takenByHead], ['flag', S.flagLabel], ['rating', S.rating], ['label', S.colourLabel], ['thing', S.thingsNumaSaw]];
  const open = async (key, label) => {
    const head = [h('button', { class: 'back', onclick: event => { event.stopPropagation(); top(); } }, icon('back'), S.filter), h('div', { class: 'section-label' }, label)];
    fill([head, note(S.loading)]);
    let data;
    try { data = await asked; } catch (error) { return fill([head, note(error.message)]); }
    if (openMenu?.box === box) fill([head, choices(key, data)]);
  };
  const top = () => fill(SECTIONS.map(([key, label]) => h('button', { onclick: event => { event.stopPropagation(); open(key, label); } },
    label, h('span', { class: 'caption' }, params.get(key) ? (key === 'rating' ? rated(params.get(key)) : said(key, true)) : ''), icon('on'))));
  showMenu(box, () => { document.body.append(box); top(); });
}

function spanOf(months) {
  const sorted = months.map(month => month.month).sort();
  const name = (month, year) => {
    const [y, m] = month.split('-').map(Number);
    return new Date(Date.UTC(y, m - 1, 1)).toLocaleString(S.locale, { month: 'short', ...(year && { year: 'numeric' }), timeZone: 'UTC' });
  };
  const [first, last] = [sorted[0], sorted[sorted.length - 1]];
  if (first === last) return name(last, true);
  return `${name(first, first.slice(0, 4) !== last.slice(0, 4))} – ${name(last, true)}`;
}

function estimate(count, width) {
  const perRow = Math.max(1, Math.floor(width / (1.4 * rowHeight())));
  return Math.ceil(count / perRow) * (rowHeight() + GAP);
}

function monthSection(month, query) {
  const rows = h('div', { class: 'rows' });
  const caption = h('span', { class: 'caption' }, counted(month.count));

  const more = month.chapter && month.chapter !== 'none' && gridAlbums.get(month.album)?.may_change !== false && dividerMenu(month);
  const el = h('section', { class: 'month' },
    h('div', { class: 'head' }, month.chapter ? h('h2', {}, month.title) : h('span', { class: 'section-label' }, month.title || (month.month === 'all' ? sortSaid(viewSort.sort) : monthName(month.month))), caption, more),
    rows);

  if (month.chapter) query = new URLSearchParams([...new URLSearchParams(query), ['chapter', month.chapter]]).toString();
  const section = { el, rows, month: month.chapter ? 'chapter:' + month.chapter : month.month, count: month.count, photos: null, loading: null };
  requestAnimationFrame(() => { if (!section.photos) rows.style.height = estimate(month.count, rows.clientWidth || innerWidth) + 'px'; });
  section.load = () => section.loading = section.loading || api(`timeline/${month.chapter ? 'all' : month.month}` + (query ? '?' + query : '')).then(list => {
    section.photos = list;

    section.count = list.length;
    caption.textContent = counted(list.length);
    el.hidden = !list.length;
    layout(section);
    return list;
  }, error => { section.loading = null; throw error; });
  return section;
}

function layout(section) {

  if (section.arrange) return section.arrange();
  const width = section.rows.clientWidth;
  if (!width || !section.photos) return;
  const tall = rowHeight();
  const tiles = [];
  let row = [], sum = 0, top = 0;
  const place = (photos, height) => {
    let left = 0;
    for (const photo of photos) {
      const wide = aspect(photo) * height;
      tiles.push(tile(section, photo, { left: left + 'px', top: top + 'px', width: wide + 'px', height: height + 'px' }, height, wide));
      left += wide + GAP;
    }
    top += height + GAP;
  };
  for (const photo of section.photos) {
    row.push(photo);
    sum += aspect(photo);
    const height = (width - GAP * (row.length - 1)) / sum;
    if (height <= tall) { place(row, height); row = []; sum = 0; }
  }
  if (row.length) place(row, tall);
  section.rows.style.height = Math.max(0, top - GAP) + 'px';
  section.rows.replaceChildren(...tiles);
}

function lasted(seconds) {
  const whole = Math.max(0, Math.round(seconds || 0)), minutes = Math.floor(whole / 60) % 60, rest = String(whole % 60).padStart(2, '0');
  return whole >= 3600 ? `${Math.floor(whole / 3600)}:${String(minutes).padStart(2, '0')}:${rest}` : `${minutes}:${rest}`;
}
const aspect = photo => Math.min(4, Math.max(0.3, photo.aspect || 1.5));

function tile(section, photo, style, height, wide = 150) {
  const edge = height * (devicePixelRatio || 1) > 330 ? 512 : 256;

  if (photo.v && !newest.has(photo.id)) versions.set(photo.id, photo.v);
  const image = h('img', { src: thumb(photo.id, edge), loading: 'lazy', decoding: 'async', alt: '' });
  image.addEventListener('load', () => image.classList.add('in'));
  const frame = photo.video && !photo.poster && firstFrame(photo);
  const look = ['tile', picked.ids.has(photo.id) && 'picked', photo.flag === 'reject' && 'rejected', wide < 120 && 'small', wide < 72 && 'tiny'];

  return holdToChoose(h('button', { class: look.filter(Boolean).join(' '), style, 'data-id': photo.id, 'aria-label': tileName(photo),
    onclick: event => rateStar(event, photo) || pick(event, photo.id) || openViewer(section, section.photos.indexOf(photo)) },
  image, frame, h('span', { class: 'check', 'aria-hidden': 'true' }), tileMarks(photo), wide >= 120 && hoverStars(photo)), photo.id);
}

const frames = new IntersectionObserver(entries => {
  for (const entry of entries) {
    if (!entry.isIntersecting) continue;
    frames.unobserve(entry.target);
    entry.target.src = entry.target.dataset.src;
  }
}, { rootMargin: '300px' });
function firstFrame(photo) {
  const film = h('video', { muted: true, playsinline: true, preload: 'metadata', tabindex: '-1', 'aria-hidden': 'true', 'data-src': `/api/v1/photos/${photo.id}/video#t=0.1` });
  film.muted = true;
  film.playsInline = true;
  film.addEventListener('loadeddata', () => film.classList.add('in'));
  film.addEventListener('error', () => film.remove());
  frames.observe(film);
  return film;
}

function hoverStars(photo) {
  return h('span', { class: 'rate', 'aria-hidden': 'true' }, [1, 2, 3, 4, 5].map(n =>
    h('i', { 'data-n': n, class: n <= (photo.rating || 0) ? 'set' : '' }, icon('star'))));
}
function rateStar(event, photo) {
  const star = event.target.closest?.('.rate i');
  if (!star || document.body.classList.contains('picking')) return false;
  const stars = Number(star.dataset.n) === photo.rating ? 0 : Number(star.dataset.n);
  api('photos/marks', { method: 'POST', body: JSON.stringify({ ids: [photo.id], rating: stars }) }).then(() => {
    photo.rating = stars;
    remark([photo.id]);
    toast(phrase('saidCount', { said: markSaid({ rating: stars }), photos: counted(1) }));
  }, error => toast(error.message));
  return true;
}

function tileMarks(photo) {
  const pill = (where, ...inside) => h('span', { class: 'mark ' + where, 'aria-hidden': 'true' }, inside);

  const dot = labelled(photo.label) && labelDot(photo.label);
  const judged = photo.flag === 'reject' ? pill('judged rejected', icon('close'), dot)
    : (photo.rating > 0 || photo.flag === 'pick' || dot) && pill('judged', photo.rating > 0 && h('span', { class: 'stars' }, icon('star'), String(photo.rating)), photo.flag === 'pick' && h('span', { class: 'pick' }, icon('flag')), dot);
  return [judged, photo.edited && pill('edited', icon('sliders')), photo.stack > 1 && pill('burst', icon('burst'), String(photo.stack)),
    photo.video && pill('kind', icon('play'), photo.seconds != null && lasted(photo.seconds)), photo.live && pill('kind', icon('live'), S.live)].filter(Boolean);
}

const tileName = photo => [named(photo), photo.video && S.video, photo.live && S.livePhoto, photo.rating > 0 && starsOf(photo.rating), photo.flag !== 'none' && FLAGGED[photo.flag], labelled(photo.label) && S.labelled[photo.label], photo.edited && S.edited]
  .filter(Boolean).join(', ');

function remark(ids) {
  const listed = new Map(state.sections.flatMap(section => section.photos || []).map(photo => [photo.id, photo]));
  for (const id of ids) {
    const photo = listed.get(id);
    if (!photo) continue;
    for (const tile of document.querySelectorAll(`.tile[data-id="${id}"]`)) {
      tile.querySelectorAll('.mark').forEach(mark => mark.remove());
      tile.append(...tileMarks(photo));
      tile.classList.toggle('rejected', photo.flag === 'reject');
      tile.setAttribute('aria-label', tileName(photo));
      tile.querySelectorAll('.rate i').forEach((star, at) => star.classList.toggle('set', at < (photo.rating || 0)));
    }
  }
}

function relayout() {
  document.documentElement.style.setProperty('--tile', tileWide() + 'px');
  const page = document.querySelector('main')?.getBoundingClientRect();
  const kept = page && document.elementFromPoint(page.left + page.width / 2, (document.querySelector('header')?.offsetHeight || 0) + 24)?.closest('.rows .tile');
  const was = kept?.getBoundingClientRect().top;
  for (const section of state.sections) {
    if (!section.rows) continue;
    if (section.photos) layout(section);
    else section.rows.style.height = estimate(section.count, section.rows.clientWidth || innerWidth) + 'px';
  }
  const now = kept && document.querySelector(`.rows .tile[data-id="${kept.dataset.id}"]`);
  if (now) scrollBy(0, now.getBoundingClientRect().top - was);
}

let resizing;
window.addEventListener('resize', () => {
  clearTimeout(resizing);
  resizing = setTimeout(relayout, 150);
});

async function search(main, params) {
  const narrowed = narrowedBy(params);
  const filters = await filterRow(params, narrowed);
  main.append(filters.head, filters.row, filters.line);
  let found;
  try { found = await api('search?' + new URLSearchParams(narrowed)); } catch (error) {
    main.append(empty(S.searchWaits, error.message, true));
    return;
  }
  if (!main.isConnected) return;
  filters.count.textContent = counted(found.length);
  if (!found.length) return main.append(tokensOf(params).length ? empty(S.nothingHere, S.noFilterMatch) : empty(S.nothingFound, S.tryOther));
  const section = { photos: found, load: async () => section.photos };
  state.sections = [section];
  main.append(h('div', { class: 'grid' }, found.map(photo => tile(section, photo, null, tileWide()))));
}

async function people(main) {
  let list, unnamed;
  try { [list, unnamed] = await Promise.all([api('people'), api('faces').catch(() => [])]); } catch (error) { return main.append(empty(S.noPeople, error.message, true)); }
  if (!main.isConnected) return;
  if (!list.length && !unnamed.length) {
    return main.append(empty(S.noPeopleYet, S.peopleText));
  }
  if (list.length) {
    main.append(h('div', { class: 'places folders' }, list.map(person => h('button', { class: 'place', onclick: () => go('/', { person: person.name }) },
      h('div', { class: 'face' }, h('img', { src: thumb(person.portrait, 256), loading: 'lazy', alt: '' })),
      h('div', {}, h('div', { class: 'name' }, person.name), h('div', { class: 'caption' }, counted(person.count)))))));
  }
  if (unnamed.length) main.append(h('div', { class: 'section-label unnamed-label' }, S.notNamedYet), h('div', { class: 'unnamed' }, unnamed.map(nameRow)));
}

function nameRow(group) {
  const field = h('input', { type: 'text', placeholder: S.whoIsThis, 'aria-label': S.name, autocapitalize: 'words' });
  const said = h('span', { class: 'caption' });
  const send = async (path, body) => {
    try { await api(path, { method: 'POST', body: JSON.stringify(body) }); render(); } catch (error) { said.textContent = error.message; }
  };
  const portraits = group.portraits.map(({ face, photo }) => {
    const image = h('img', { src: `/api/v1/faces/${face}/portrait`, loading: 'lazy', alt: '' });
    image.addEventListener('error', () => { image.src = thumb(photo, 256); }, { once: true });
    return h('div', { class: 'face small' }, image);
  });
  return h('form', { class: 'name-row', onsubmit: event => { event.preventDefault(); if (field.value.trim()) send('faces/name', { faces: group.faces, name: field.value.trim() }); } },
    h('div', { class: 'faces' }, portraits),
    h('div', { class: 'ask' }, h('div', { class: 'caption' }, phrase('inPhotos', { photos: counted(group.photos) })), field, said),
    h('button', { class: 'chip', type: 'submit' }, S.name),
    h('button', { class: 'chip', type: 'button', title: S.nobodyTip, onclick: () => send('faces/ignore', { faces: group.faces }) }, S.nobody));
}

function stack(query, months) {
  const el = h('div', { class: 'stack' }, h('div', { class: 'print' }), h('div', { class: 'print' }), h('div', { class: 'print' }));
  const quiet = !!months;
  (async () => {
    const ids = [];
    for (const month of await (months || api('timeline?' + query))) {
      if (ids.length >= 3) break;
      ids.push(...(await api(`timeline/${month.month}?` + query, { quiet })).slice(0, 3 - ids.length).map(photo => photo.id));
    }

    ids.forEach((id, at) => el.children[2 - at].append(h('img', { src: thumb(id, 256), loading: 'lazy', alt: '' })));
  })().catch(() => {});
  return el;
}

function mosaic(query) {
  const print = h('div', { class: 'print' });
  const el = h('div', { class: 'stack folder mosaic-0' }, print);
  (async () => {
    const ids = [];
    for (const month of await api('timeline?' + query)) {
      if (ids.length >= 3) break;
      ids.push(...(await api(`timeline/${month.month}?` + query)).slice(0, 3 - ids.length).map(photo => photo.id));
    }
    el.className = `stack folder mosaic-${ids.length}`;
    print.append(...ids.map(id => h('img', { src: thumb(id, 256), loading: 'lazy', alt: '' })));
  })().catch(() => {});
  return el;
}

function collection(name, caption, query, open) {
  return h('button', { class: 'place', onclick: open }, mosaic(query),
    h('div', {}, h('div', { class: 'name' }, name), h('div', { class: 'caption' }, caption)));
}

async function shelves(main) {
  const list = await libraries().catch(error => (main.append(empty(S.noLibraries, error.message, true)), null));
  if (!list) return;
  if (!list.length) return main.append(empty(S.noLibrariesYet, S.librariesText));

  const shown = list.filter(library => library.count || !library.mine);

  main.append(libraryCommands(list));
  const years = [];
  for (const library of shown) {
    const year = library.card?.year ?? null;
    if (!years.length || years[years.length - 1].year !== year) years.push({ year, libraries: [] });
    years[years.length - 1].libraries.push(library);
  }
  for (const { year, libraries: run } of years) {
    main.append(h('div', { class: 'section-label' }, year == null ? S.noDate : String(year)),
      h('div', { class: 'places folders' }, run.map(library => libraryShelf(library, list, true))));
  }
}

async function albums(main) {
  let list;
  try { list = await api('albums'); } catch (error) { return main.append(empty(S.noAlbums, error.message, true)); }
  if (!list.length) {
    return main.append(h('div', { class: 'empty' }, h('h2', {}, S.noAlbumsYet),
      h('p', { class: 'body' }, S.albumsText),
      h('button', { class: 'primary', onclick: newAlbum }, S.newAlbumEll)));
  }
  main.append(h('div', { class: 'filters' }, h('button', { class: 'chip', onclick: newAlbum }, S.newAlbumEll)), h('div', { class: 'places folders' }, list.map(album =>
    collection(shownKind(album.kind) === 'trip' ? [routeMark(), album.name] : album.name, [(shownKind(album.kind) === 'trip' && tripSaid(album)) || counted(album.count), album.owner && !album.mine && phrase('sharedBy', { name: album.owner }), album.mine && album.people > 0 && phrase('sharedWith', { n: album.people })].filter(Boolean).join(' · '), 'album=' + encodeURIComponent(album.key), () => go('/', { album: album.key })))));
}

function rights(user, said) {
  const box = h('input', { type: 'checkbox', checked: user.manage, onchange: async () => {
    try { await api(`users/${encodeURIComponent(user.name)}`, { method: 'PUT', body: JSON.stringify({ manage: box.checked }) }); said.textContent = ''; } catch (error) {
      box.checked = !box.checked;
      said.textContent = error.message;
    }
  } });
  return h('label', { class: 'check' }, box, S.canDelete);
}

async function givePassword(user) {
  const field = h('input', { type: 'text', name: 'password', placeholder: S.passwordHint, required: true, minlength: 8, autocomplete: 'off', spellcheck: 'false' });
  const asked = await dialog(phrase('givePasswordQ', { name: user.name }), phrase('givePasswordText', { name: user.name }), [field], S.givePassword);
  if (!asked) return;
  try {
    await api(`users/${encodeURIComponent(user.name)}/password`, { method: 'PUT', body: JSON.stringify(asked) });
    toast(phrase('passwordGiven', { name: user.name }));
    render();
  } catch (error) { toast(error.message); }
}

function seesRow(label, level) {
  const sees = h('input', { type: 'checkbox', checked: level !== 'none' });
  const edits = h('input', { type: 'checkbox', role: 'switch', class: 'switch', checked: level === 'edit', 'aria-label': phrase('mayEditOf', { name: label }) });
  const may = h('label', { class: 'check may', hidden: !sees.checked }, edits, S.mayEdit);
  sees.addEventListener('change', () => { may.hidden = !sees.checked; });
  const row = h('div', { class: 'grant' }, h('label', { class: 'check' }, sees, h('span', {}, label)), may);
  row.level = () => !sees.checked ? 'none' : edits.checked ? 'edit' : 'view';
  return row;
}

const grantsOf = name => api(`users/${encodeURIComponent(name)}/grants`);

const grantsBody = given => ({
  access: given.access,
  libraries: Object.fromEntries(given.libraries.filter(library => library.level).map(library => [library.id, library.level])),
  albums: Object.fromEntries(given.albums.filter(album => album.level && album.level !== 'none').map(album => [album.key, album.level])),
});
const putGrants = (name, body) => api(`users/${encodeURIComponent(name)}/grants`, { method: 'PUT', body: JSON.stringify(body) });

async function giveAccess(user) {
  let given;
  try { given = await grantsOf(user.name); } catch (error) { return toast(error.message); }
  const libraries = given.libraries.map(library => Object.assign(seesRow(library.name, library.level || given.access), { id: library.id }));
  const shown = given.albums.filter(album => album.level && album.level !== 'none');
  const albumRow = album => Object.assign(seesRow(album.name, album.level || 'view'), { key: album.key });
  const albums = h('div', { class: 'grants-albums' }, shown.map(albumRow));
  const rest = given.albums.filter(album => !shown.includes(album));
  const add = rest.length > 0 && h('select', { 'aria-label': S.addAlbumEll, onchange: () => {
    const album = rest.find(one => one.key === add.value);
    if (album) { albums.append(albumRow(album)); add.selectedOptions[0].remove(); }
    add.value = '';
    add.hidden = add.options.length < 2;
  } }, h('option', { value: '' }, S.addAlbumEll), rest.map(album => h('option', { value: album.key }, album.name)));
  const later = seesRow(S.newLibrariesToo, given.access);
  const fields = [h('div', { class: 'grants' },
    libraries.length > 0 && h('div', { class: 'section-label' }, S.librariesLabel), libraries,
    given.albums.length > 0 && h('div', { class: 'section-label' }, S.albumsLabel), albums, add,
    h('div', { class: 'rule' }), later),
    h('p', { class: 'caption' }, S.nasNote)];
  if (!await dialog(phrase('accessQ', { name: user.name }), S.accessText, fields, S.done)) return;
  const body = { access: later.level(), libraries: {}, albums: {} };
  for (const row of libraries) body.libraries[row.id] = row.level();
  for (const row of albums.children) if (row.level() !== 'none') body.albums[row.key] = row.level();
  try {
    await putGrants(user.name, body);
    toast(phrase('accessSaved', { name: user.name }));
  } catch (error) { toast(error.message); }
}

async function whoSees(library) {
  let users, given;
  try {
    users = await api('users');
    given = await Promise.all(users.filter(user => !user.admin).map(async user => ({ user, grants: await grantsOf(user.name) })));
  } catch (error) { return toast(error.message); }
  const rows = given.map(({ user, grants }) => {
    const own = grants.libraries.find(one => one.id === library.id);
    const level = own?.level || grants.access;
    return Object.assign(seesRow(user.name, level), { user, grants, was: level });
  });
  const admins = users.filter(user => user.admin).map(user => h('div', { class: 'grant' }, h('span', {}, user.name), h('span', { class: 'caption' }, S.seesEverything)));
  const fields = [h('div', { class: 'grants' }, rows, admins, rows.length === 0 && h('p', { class: 'body' }, S.onlyAdmins)), h('p', { class: 'caption' }, S.nasNote)];
  if (!await dialog(phrase('whoSeesQ', { name: library.name }), S.whoSeesText, fields, S.done)) return;
  try {
    for (const row of rows.filter(row => row.level() !== row.was)) {
      const body = grantsBody(row.grants);
      body.libraries[library.id] = row.level();
      await putGrants(row.user.name, body);
    }
    toast(phrase('whoSeesSaved', { name: library.name }));
  } catch (error) { toast(error.message); }
}

async function accounts(main) {
  const users = await api('users').catch(error => (main.append(empty(S.accounts, error.message, true)), null));
  if (!users) return;
  const name = h('input', { type: 'text', placeholder: S.name, required: true, autocomplete: 'off' });
  const password = h('input', { type: 'password', placeholder: S.passwordHint, required: true, autocomplete: 'new-password' });
  const sees = h('select', { 'aria-label': S.otherLibraries },
    [['none', S.newSeesNone], ['view', S.newSeesView], ['edit', S.newSeesEdit]].map(([value, text]) => h('option', { value }, text)));
  const admin = h('input', { type: 'checkbox' });
  const said = h('p', { class: 'said', role: 'status', style: { textAlign: 'left' } });
  const form = h('form', { onsubmit: async event => {
    event.preventDefault();
    try {
      await api('users', { method: 'POST', body: JSON.stringify({ name: name.value.trim(), password: password.value, admin: admin.checked, access: sees.value }) });
      render();
    } catch (error) { said.textContent = error.message; }
  } }, h('div', { class: 'section-label' }, S.newAccount), name, password, sees,
  h('label', { class: 'check' }, admin, S.canMake), h('button', { class: 'primary', type: 'submit' }, S.makeAccount), said);
  main.append(h('div', { class: 'accounts' },
    h('div', {}, h('div', { class: 'section-label' }, S.accounts),
      h('ul', {}, users.map(user => h('li', {}, h('span', {}, user.name, user.must_change && h('span', { class: 'caption' }, ` · ${S.mustChange}`)),
        h('div', { class: 'acts' }, user.admin ? h('span', { class: 'caption' }, S.admin) : rights(user, said),
          !user.admin && h('button', { class: 'chip', onclick: () => giveAccess(user) }, S.accessEll),
          user.name.toLowerCase() !== state.me.name.toLowerCase() && h('button', { class: 'chip', onclick: () => givePassword(user) }, S.givePasswordEll)))))),
    form,
    h('p', { class: 'body' }, S.accountsText),
    h('p', { class: 'caption' }, S.nasNote)));
}

function openViewer(section, at) {
  closeViewer(false);
  const opener = document.activeElement;

  const scroll = scrollY;
  const tile = tileOf(section.photos[at]?.id);
  const anchor = tile && { id: section.photos[at].id, top: tile.getBoundingClientRect().top + scrollY };
  const image = h('img', { alt: '', draggable: 'false' });
  const info = h('aside', { class: 'info', hidden: true });
  const edit = h('aside', { class: 'info edit', hidden: true, 'aria-label': S.edit });
  const hud = h('div', { class: 'hud', hidden: true });
  const badge = h('div', { class: 'zoom-badge', hidden: true });
  const noticed = h('div', { class: 'noticed', hidden: true });
  const infoButton = h('button', { class: 'round', 'aria-label': S.info, title: S.infoTip, onclick: () => toggleInfo() }, icon('info'));
  const editButton = h('button', { class: 'round', 'aria-label': S.edit, title: S.editTip, onclick: () => toggleEdit() }, icon('edit'));

  const inNuma = !/Android/i.test(navigator.userAgent) && h('a', {
    class: 'chip open-in-numa', title: S.openTip,
  }, S.openInNuma);

  const copyButton = h('button', { class: 'round', 'aria-label': S.copyPhoto, title: copyTip(), onclick: event => copyPhoto(current(), event.currentTarget),
    oncontextmenu: event => { event.preventDefault(); event.stopPropagation(); menu(corner, copyItems(current())); } }, icon('copy'));
  const corner = h('div', { class: 'corner right' }, inNuma, editButton, infoButton, copyButton,
    h('button', { class: 'round', 'aria-label': S.download, onclick: event => {
      event.stopPropagation();
      const id = current().id;

      const original = state.viewer.detail?.level !== 'view' && `/api/v1/photos/${id}/original`;
      const items = current().video ? [original && h('a', { href: original, download: '' }, S.original)] : downloadItems(original, `/api/v1/photos/${id}/jpeg`);
      if (items.some(Boolean)) menu(corner, items.filter(Boolean));
    } }, icon('download')));
  const bar = h('div', { class: 'loupe-bar', role: 'toolbar', 'aria-label': S.thisPhoto });

  const tick = section.tidy && h('button', { class: 'round tick', 'aria-label': S.keepThis, title: S.keepThisTip, onclick: () => toggleTick() }, icon('check'));
  const stage = h('div', { class: 'stage' }, image, hud, badge, noticed,
    h('div', { class: 'corner left' }, h('button', { class: 'round', 'aria-label': S.close, title: S.closeTip, onclick: leaveViewer }, icon('close')), tick),
    corner, bar,
    h('button', { class: 'round step back', 'aria-label': S.previous, title: S.previousTip, onclick: () => step(-1) }, icon('back')),
    h('button', { class: 'round step on', 'aria-label': S.next, title: S.nextTip, onclick: () => step(1) }, icon('on')));
  const el = h('div', { class: 'viewer', role: 'dialog', 'aria-modal': 'true', 'aria-label': S.photograph, tabindex: '-1' }, stage, info, edit);
  document.body.append(el);

  stage.append(loader, toasts);
  holdFocus(true);
  el.focus({ preventScroll: true });
  document.body.style.overflow = 'hidden';
  document.body.classList.add('viewing');

  const mark = Date.now();
  state.viewer = { sections: state.sections, si: state.sections.indexOf(section), pi: at, photo: null, el, stage, image, info, hud, badge, noticed, infoButton, bar, edit, editButton, copyButton, mark, opener, inNuma, scroll, anchor, tick };
  history.pushState({ viewer: mark }, '');
  handle(stage, image);
  image.addEventListener('load', () => { if (state.viewer?.image === image && !state.viewer.zoom.full) fit(); });
  show();
}

function nextAhead(viewer, photo) {
  clearTimeout(viewer.ahead);
  viewer.ahead = setTimeout(() => {
    if (state.viewer !== viewer || viewer.photo.id !== photo.id) return;
    const photos = viewer.sections[viewer.si].photos || [];
    for (const by of [1, -1]) {
      const beside = photos[viewer.pi + by];
      if (beside && !beside.video) new Image().src = versioned(`/api/v1/photos/${beside.id}/preview`, beside.id);
    }
  }, 400);
}

function paintTick() {
  const viewer = state.viewer;
  const tidy = viewer?.tick && viewer.sections[viewer.si].tidy;
  if (!tidy) return;
  const kept = tidy.has(viewer.photo.id);
  viewer.tick.classList.toggle('chosen', kept);
  viewer.tick.setAttribute('aria-pressed', String(kept));
}

function toggleTick() {
  const viewer = state.viewer;
  const tidy = viewer?.tick && viewer.sections[viewer.si].tidy;
  if (!tidy) return;
  tidy.toggle(viewer.photo.id);
  paintTick();
}

const current = () => state.viewer.photo;

function show() {
  const viewer = state.viewer;
  const photo = viewer.sections[viewer.si].photos[viewer.pi];
  const sameLibrary = viewer.photo && libraryOf(viewer.photo.id) === libraryOf(photo.id);
  viewer.photo = photo;
  paintTick();
  viewer.zoom = { s: 1, tx: 0, ty: 0, full: false, aspect: null };
  viewer.detail = null;
  if (viewer.inNuma) {
    viewer.inNuma.href = `numa://home/open?server=${encodeURIComponent(location.origin)}&photo=${photo.id}`;
    viewer.inNuma.hidden = !!photo.video;
  }
  apply();
  leaveFilm(viewer);
  viewer.image.hidden = !!photo.video;
  viewer.editButton.disabled = !!photo.video;
  viewer.copyButton.hidden = !!photo.video;
  if (photo.video) playFilm(viewer, photo);
  else {

    viewer.image.src = thumb(photo.id, 512);
    const large = new Image();
    large.onload = () => {
      if (state.viewer !== viewer || viewer.photo.id !== photo.id) return;
      if (!viewer.zoom.full) viewer.image.src = large.src;
      nextAhead(viewer, photo);
    };
    large.src = versioned(`/api/v1/photos/${photo.id}/preview`, photo.id);
    if (photo.live) holdLive(viewer, photo);
  }
  leaveCrop();
  viewer.crops = null;
  viewer.image.style.filter = '';
  viewer.noticed.hidden = true;

  viewer.manage = !!(state.me.admin || state.me.manage || (sameLibrary && viewer.manage));
  paintBar();
  if (!viewer.edit.hidden) fillEdit();

  viewer.ready = Promise.all([api('photos/' + photo.id), mayManage([photo.id])]).then(([detail, manage]) => {
    if (state.viewer !== viewer || viewer.photo.id !== photo.id) return detail;
    viewer.detail = detail;
    viewer.manage = manage;

    viewer.editButton.disabled = detail.level === 'view' || !!detail.video;
    viewer.editButton.title = detail.level === 'view' ? S.onlyEditors : S.editTip;
    viewer.el.setAttribute('aria-label', named(detail));
    paintBar();
    if (!viewer.info.hidden) fillInfo();
    notice(viewer, detail);
    return detail;
  });
  viewer.ready.catch(() => {});
  holdLoupe();
}

function playFilm(viewer, photo) {
  const film = h('video', { class: 'film', controls: true, playsinline: true, preload: 'metadata', autoplay: true, poster: photo.poster ? thumb(photo.id, 512) : null, src: `/api/v1/photos/${photo.id}/video` });
  film.addEventListener('error', () => {
    if (viewer.film !== film) return;
    film.hidden = true;
    Promise.resolve(viewer.ready).catch(() => null).then(detail => {
      if (viewer.film !== film) return;
      const original = detail?.level === 'edit' && h('a', { class: 'chip', href: `/api/v1/photos/${photo.id}/original`, download: '' }, S.download);
      viewer.note = h('div', { class: 'film-note', role: 'status' }, h('h2', {}, S.cannotPlay), h('p', { class: 'body' }, S.cannotPlayText), original);
      viewer.stage.append(viewer.note);
    });
  });
  film.playsInline = true;
  viewer.film = film;
  viewer.stage.prepend(film);
}

function leaveFilm(viewer) {
  for (const film of [viewer.film, viewer.live]) {
    if (!film) continue;
    film.pause();
    film.removeAttribute('src');
    film.load();
    film.remove();
  }
  viewer.note?.remove();
  viewer.press?.remove();
  viewer.film = viewer.live = viewer.note = viewer.press = null;
}

function holdLive(viewer, photo) {
  viewer.press = h('button', { class: 'chip live', 'aria-label': S.playLive, title: S.playLive, onclick: () => {
    if (viewer.live) return;
    const moving = h('video', { class: 'hold', muted: true, playsinline: true, autoplay: true, src: `/api/v1/photos/${photo.id}/live` });
    moving.muted = true;
    moving.playsInline = true;
    const done = () => { moving.remove(); if (viewer.live === moving) viewer.live = null; };
    moving.addEventListener('ended', done);
    moving.addEventListener('error', done);
    viewer.live = moving;
    viewer.image.after(moving);
  } }, icon('live'), S.live);
  viewer.stage.append(viewer.press);
}

async function notice(viewer, detail) {
  const here = () => state.viewer === viewer && viewer.photo.id === detail.id;
  let said = detail.sharpness;
  if (!detail.measured) {
    await new Promise(done => setTimeout(done, 400));
    if (!here()) return;
    said = (await api(`photos/${detail.id}/sharpness`, { quiet: true }).catch(() => null))?.sharpness;
  }
  if (!said || !here()) return;
  viewer.noticed.textContent = said[0].toUpperCase() + said.slice(1);
  viewer.noticed.hidden = false;
}

function placeOf(viewer) {
  for (let si = 0; si < viewer.sections.length; si++) {
    const pi = viewer.sections[si].photos?.findIndex(one => one.id === viewer.photo.id) ?? -1;
    if (pi >= 0) return { si, pi };
  }
  return null;
}

async function neighbour(viewer, { si, pi }, by) {
  pi += by;
  for (;;) {
    const section = viewer.sections[si];
    if (!section) return null;
    if (!section.photos) await section.load();
    if (pi < 0) {
      if (--si < 0) return null;
      const before = viewer.sections[si];
      if (!before.photos) await before.load();
      pi = before.photos.length - 1;
    } else if (pi >= section.photos.length) {
      if (++si >= viewer.sections.length) return null;
      pi = 0;
    } else return { si, pi };
  }
}

const startOf = (viewer, by) => placeOf(viewer) || { si: viewer.si, pi: viewer.pi - (by > 0 ? 1 : 0) };

function goOn(viewer) {
  return viewer.going ||= (async () => {
    let at;
    try { at = await neighbour(viewer, startOf(viewer, 1), 1) || await neighbour(viewer, startOf(viewer, -1), -1); } catch (error) { toast(error.message); }
    if (state.viewer !== viewer) return;
    if (!at) return leaveViewer();
    Object.assign(viewer, at);
    show();
  })().finally(() => { viewer.going = null; });
}

async function keepShown(viewer) {
  if (state.viewer === viewer && !placeOf(viewer)) await goOn(viewer);
}

function holdLoupe() {
  const viewer = state.viewer;
  if (viewer && !viewer.el.contains(document.activeElement) && !document.querySelector('dialog[open]')) viewer.el.focus({ preventScroll: true });
}

function rebuilt(box, build, kind = '') {
  const same = (box.dataset.kind || '') === kind;
  const held = box.contains(document.activeElement);
  const at = same ? [...box.querySelectorAll('button, a, input')].indexOf(document.activeElement) : -1;
  build();
  box.dataset.kind = kind;
  if (at >= 0) box.querySelectorAll('button, a, input')[at]?.focus();
  else if (held && !same) { box.querySelector('[data-landing]')?.focus(); holdLoupe(); }
}

function paintBar() {
  const viewer = state.viewer;
  const photo = viewer.detail || viewer.photo;
  const stars = [1, 2, 3, 4, 5].map(n => h('button', {
    class: 'star' + (n <= (photo.rating || 0) ? ' set' : ''), 'aria-label': starsOf(n), title: phrase('starTip', { stars: starsOf(n), n }),
    onclick: () => setMarks(marks => ({ rating: marks.rating === n ? 0 : n })),
  }, icon('star')));
  const flags = ['pick', 'reject'].map(flag => h('button', {
    class: 'round small flag-' + flag + (photo.flag === flag ? ' chosen' : ''), 'aria-label': FLAGS[flag], 'aria-pressed': String(photo.flag === flag),
    title: phrase('flagTip', { flag: FLAGS[flag], key: flag === 'pick' ? 'P' : 'X' }),
    onclick: () => cull(flag),
  }, icon(flag === 'pick' ? 'flag' : 'close')));

  const labels = LABELS.map((label, at) => h('button', {
    class: 'label' + (photo.label === label ? ' set' : ''), 'aria-label': S.labels[label], 'aria-pressed': String(photo.label === label),
    title: phrase('labelTip', { label: S.labels[label], n: at + 6 }), onclick: () => toggleLabel(label),
  }, labelDot(label)));

  const actions = chosenActions([photo.id], viewer.manage, { erase: eraseShown });

  rebuilt(viewer.bar, () => viewer.bar.replaceChildren(h('div', { class: 'stars' }, stars), h('div', { class: 'labels' }, labels), h('div', { class: 'acts' }, flags,
    viewer.manage && h('button', { class: 'round small', 'aria-label': S.moveToTrash, title: phrase('moveTip', { key: DELETE_KEY }), onclick: eraseShown }, icon('trash')),
    h('button', { class: 'round small', 'aria-label': S.more, title: S.more, onclick: event => {
      event.stopPropagation();
      menuOver(event.currentTarget, [actions.album(), h('div', { class: 'rule' }), ...actions.more()]);
    } }, icon('more')))));
}

async function eraseShown() {
  const viewer = state.viewer;
  const photo = viewer?.photo;
  if (!photo || !viewer.manage) return;
  const sure = await ask(S.trashQ1, S.trashText1, S.moveToTrash);
  holdLoupe();
  if (!sure) return;
  const before = await trashIds();
  try { await api('photos/delete', { method: 'POST', body: JSON.stringify({ ids: [photo.id] }) }); } catch (error) { return toast(phrase('notMoved', { error: error.message })); }
  state.libraries = null;

  refreshAround([photo.id]);
  trashed(before).then(undo => toast(S.movedToTrash, undo));
  if (state.viewer !== viewer) return;

  const gone = viewer.photo.id === photo.id;
  if (gone) Object.assign(viewer, placeOf(viewer));
  for (const section of viewer.sections) {
    const at = section.photos?.findIndex(one => one.id === photo.id) ?? -1;
    if (at >= 0) section.photos.splice(at, 1);
  }
  if (gone) await goOn(viewer);
}

function fit() {
  const viewer = state.viewer;
  const { image, stage } = viewer;
  if (!image.naturalWidth) return;
  viewer.zoom.aspect = viewer.zoom.aspect || image.naturalWidth / image.naturalHeight;
  const W = stage.clientWidth, H = stage.clientHeight, aspect = viewer.zoom.aspect;
  const width = Math.min(W, H * aspect);
  image.style.width = width + 'px';
  image.style.height = width / aspect + 'px';
  clamp();
  apply();
}

function apply() {
  const { image, zoom, badge } = state.viewer;
  image.style.transform = `translate(${zoom.tx}px, ${zoom.ty}px) scale(${zoom.s})`;
  const zoomed = zoom.s > 1.001;
  state.viewer.stage.classList.toggle('zoomed', zoomed);

  badge.hidden = !zoomed;
  if (zoomed) badge.textContent = `${percent()}\u00a0%`;
}

function percent() {
  const { image, detail, zoom } = state.viewer;
  const sides = detail?.size?.match(/\d+/g)?.map(Number);
  const long = sides ? Math.max(...sides) : Math.max(image.naturalWidth, image.naturalHeight);
  return Math.round(zoom.s * Math.max(image.offsetWidth, image.offsetHeight) * (devicePixelRatio || 1) / long * 100);
}

function clamp() {
  const { image, stage, zoom } = state.viewer;
  const sides = [[stage.clientWidth, image.offsetLeft, image.offsetWidth, 'tx'], [stage.clientHeight, image.offsetTop, image.offsetHeight, 'ty']];
  for (const [room, at, base, key] of sides) {
    const size = base * zoom.s;
    zoom[key] = size <= room ? (base - size) / 2 : Math.min(-at, Math.max(room - size - at, zoom[key]));
  }
}

function actual() {
  const { image, detail, zoom } = state.viewer;
  const sides = detail?.size?.match(/\d+/g)?.map(Number);
  const long = zoom.full ? Math.max(image.naturalWidth, image.naturalHeight) : sides ? Math.max(...sides) : 2 * Math.max(image.naturalWidth, image.naturalHeight);
  return Math.max(1.5, long / (devicePixelRatio || 1) / Math.max(image.offsetWidth, image.offsetHeight));
}

function zoomTo(s, clientX, clientY) {
  const { image, stage, zoom } = state.viewer;
  if (state.viewer.photo.video) return;
  const box = stage.getBoundingClientRect();
  const x = clientX - box.left - image.offsetLeft, y = clientY - box.top - image.offsetTop;
  const scale = Math.min(Math.max(1, s), actual() * 2);
  const k = scale / zoom.s;
  zoom.tx = x - k * (x - zoom.tx);
  zoom.ty = y - k * (y - zoom.ty);
  zoom.s = scale;
  clamp();
  apply();
  if (scale > 1.001 && !zoom.full) wholePicture();
}

function toggleZoom(clientX, clientY) {
  if (state.viewer.zoom.s > 1.001) zoomTo(1, clientX, clientY);
  else zoomTo(actual(), clientX, clientY);
}

function wholePicture() {
  const viewer = state.viewer;
  const photo = current();
  viewer.zoom.full = true;
  const whole = new Image();
  whole.onload = () => { if (state.viewer === viewer && viewer.photo.id === photo.id) viewer.image.src = whole.src; };
  whole.src = versioned(`/api/v1/photos/${photo.id}/jpeg`, photo.id);
}

function handle(stage, image) {
  const pointers = new Map();
  let pinch = null, swipe = null, tapped = null, touched = 0;

  stage.addEventListener('dblclick', event => {
    if (event.target.closest('button, a, video, .menu, .info, .loupe-bar, .crop-tool') || Date.now() - touched < 800) return;
    const box = image.getBoundingClientRect();
    if (event.clientX >= box.left && event.clientX <= box.right && event.clientY >= box.top && event.clientY <= box.bottom) toggleZoom(event.clientX, event.clientY);
  });
  stage.addEventListener('wheel', event => {
    event.preventDefault();
    if (state.viewer.cropping) return;
    const zoom = state.viewer.zoom;

    const delta = event.deltaY * [1, 16, innerHeight][event.deltaMode || 0];
    zoomTo(zoom.s * Math.exp(-delta * 0.0015), event.clientX, event.clientY);
  }, { passive: false });

  stage.addEventListener('gesturestart', event => event.preventDefault());
  const mid = () => {
    const [a, b] = [...pointers.values()];
    return { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2, distance: Math.hypot(a.x - b.x, a.y - b.y) };
  };
  stage.addEventListener('pointerdown', event => {
    if (event.target.closest('button, a, video, .menu, .info, .loupe-bar, .crop-tool') || event.button > 0) return;
    if (event.pointerType !== 'mouse') touched = Date.now();
    try { stage.setPointerCapture(event.pointerId); } catch (_) {  }
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pointers.size === 2) pinch = { ...mid(), s: state.viewer.zoom.s };
    else if (pointers.size === 1) swipe = { x: event.clientX, y: event.clientY, on: event.target === image };
  });
  stage.addEventListener('pointermove', event => {
    const was = pointers.get(event.pointerId);
    if (!was) return;
    const zoom = state.viewer.zoom;
    pointers.set(event.pointerId, { x: event.clientX, y: event.clientY });
    if (pinch && pointers.size === 2) {

      const now = mid();
      zoom.tx += now.x - pinch.x;
      zoom.ty += now.y - pinch.y;
      Object.assign(pinch, { x: now.x, y: now.y });
      zoomTo(pinch.s * now.distance / pinch.distance, now.x, now.y);
    } else if (pointers.size === 1 && !pinch && zoom.s > 1.001) {
      zoom.tx += event.clientX - was.x;
      zoom.ty += event.clientY - was.y;
      clamp();
      apply();
    }
  });
  const up = event => {
    if (!pointers.delete(event.pointerId)) return;
    if (pointers.size) return;
    const zoom = state.viewer.zoom;
    const moved = swipe ? Math.hypot(event.clientX - swipe.x, event.clientY - swipe.y) : Infinity;
    if (swipe && !pinch && event.pointerType !== 'mouse') {
      const dx = event.clientX - swipe.x, dy = event.clientY - swipe.y;
      if (zoom.s <= 1.001 && Math.abs(dx) > 50 && Math.abs(dx) > 1.5 * Math.abs(dy)) step(dx < 0 ? 1 : -1);
      else if (moved < 10 && swipe.on) {

        const now = Date.now();
        if (tapped && now - tapped.at < 350 && Math.hypot(event.clientX - tapped.x, event.clientY - tapped.y) < 40) {
          toggleZoom(event.clientX, event.clientY);
          tapped = null;
        } else tapped = { at: now, x: event.clientX, y: event.clientY };
      }
    }
    if (event.pointerType !== 'mouse') touched = Date.now();
    pinch = null;
    swipe = null;
  };
  stage.addEventListener('pointerup', up);
  stage.addEventListener('pointercancel', up);

  new ResizeObserver(() => { if (state.viewer?.stage === stage) fit(); }).observe(stage);
}

async function step(by) {
  const viewer = state.viewer;
  if (!viewer || viewer.busy) return;
  viewer.busy = true;
  try {
    const at = await neighbour(viewer, startOf(viewer, by), by);
    if (at && state.viewer === viewer) {
      Object.assign(viewer, at);
      show();
    }
  } catch (error) { toast(error.message); } finally { viewer.busy = false; }
}

const FLAGS = { pick: S.pick, reject: S.reject, none: S.noFlag };

async function setMarks(wanted) {
  const viewer = state.viewer;
  const photo = viewer.photo;
  let detail;
  try { detail = viewer.detail || await viewer.ready; } catch (error) { return toast(phrase('notSaved', { error: error.message })); }
  if (state.viewer !== viewer || viewer.photo.id !== photo.id) return;
  const change = typeof wanted === 'function' ? wanted(detail) : wanted;
  keepMarks(detail, { ...detail, ...change }, change, true);
}

const toggleLabel = label => setMarks(marks => ({ label: marks.label === label ? 'none' : label }));

function cull(flag) {
  const viewer = state.viewer;
  const go = async () => {
    if (state.viewer !== viewer) return;
    const photo = viewer.photo;
    let on = false;
    await setMarks(marks => ({ flag: (on = marks.flag !== flag) ? flag : 'none' }));
    if (on && state.viewer === viewer && viewer.photo.id === photo.id) await step(1);
  };
  viewer.culling = (viewer.culling || Promise.resolve()).then(go, go);
}

async function keepMarks(detail, wanted, change, undo) {
  const viewer = state.viewer;
  const before = { rating: detail.rating, flag: detail.flag, label: detail.label || 'none' };
  const marks = { rating: wanted.rating, flag: wanted.flag, label: wanted.label || 'none' };
  Object.assign(detail, marks);
  const shown = () => state.viewer === viewer && viewer?.detail === detail;
  try {
    await api(`photos/${detail.id}/marks`, { method: 'PUT', body: JSON.stringify(marks) });
  } catch (error) {
    Object.assign(detail, before);
    if (shown()) paintBar();
    return toast(phrase('notSaved', { error: error.message }));
  }
  for (const section of state.sections) section.photos?.filter(photo => photo.id === detail.id).forEach(photo => Object.assign(photo, marks));
  remark([detail.id]);
  const back = Object.fromEntries(Object.keys(change).map(key => [key, before[key]]));
  toast(markSaid(change), undo && { label: S.undo, run: () => keepMarks(detail, { ...detail, ...back }, back, false) });
  if (shown()) {
    paintBar();
    if (!viewer.info.hidden) fillInfo();
  }
}

function flash(name, value) {
  const hud = state.viewer.hud;
  hud.replaceChildren(h('span', { class: 'section-label' }, name), h('span', { class: 'value' }, value));
  hud.hidden = false;
  clearTimeout(hud.timer);
  hud.timer = setTimeout(() => { hud.hidden = true; }, 900);
}

function toggleInfo() {
  const viewer = state.viewer;
  if (viewer.info.hidden && !viewer.edit.hidden) toggleEdit();
  viewer.info.hidden = !viewer.info.hidden;
  viewer.infoButton.classList.toggle('chosen', !viewer.info.hidden);
  if (!viewer.info.hidden) fillInfo();
}

function captionField(detail) {
  const label = h('div', { class: 'section-label' }, S.caption);
  if (detail.level === 'view' || detail.video) return detail.caption ? [label, h('p', { class: 'words' }, detail.caption)] : [];
  const area = h('textarea', { class: 'words', rows: 1, placeholder: S.captionHint, 'aria-label': S.caption });
  area.value = detail.caption || '';
  const fit = () => { area.style.height = 'auto'; area.style.height = `${area.scrollHeight}px`; };
  let kept = area.value.trim();
  let timer;
  const keep = async () => {
    clearTimeout(timer);
    const words = area.value.trim();
    if (words === kept) return;
    const before = kept;
    kept = words;
    try {
      await api(`photos/${detail.id}/caption`, { method: 'PUT', body: JSON.stringify({ caption: words }) });
      detail.caption = words || null;
    } catch (error) {
      kept = before;
      toast(phrase('notSaved', { error: error.message }));
    }
  };
  area.addEventListener('input', () => { charLimit(area, 2000); fit(); clearTimeout(timer); timer = setTimeout(keep, 900); });
  area.addEventListener('change', keep);
  area.addEventListener('keydown', event => { if (event.key === 'Escape') area.blur(); });
  requestAnimationFrame(fit);
  return [label, area];
}

function infoFields(detail) {
  const info = { title: '', copyright: '', location: '', keywords: [], ...detail.info };
  const FIELDS = [['title', S.infoTitle], ['keywords', S.keywords, S.keywordsHint], ['copyright', S.copyright], ['location', S.location]];
  const shown = key => key === 'keywords' ? info.keywords.join(', ') : info[key];
  const label = text => h('div', { class: 'section-label' }, text);
  if (detail.level === 'view' || detail.video) return FIELDS.filter(([key]) => shown(key)).flatMap(([key, name]) => [label(name), h('p', { class: 'words' }, shown(key))]);
  const inputs = {};
  let kept = JSON.stringify(info);
  const keep = async () => {
    const wanted = Object.fromEntries(Object.entries(inputs).map(([key, input]) => [key, input.value.trim()]));
    wanted.keywords = wanted.keywords.split(/[,;\n]/).map(one => one.trim()).filter(Boolean);
    if (JSON.stringify({ ...info, ...wanted }) === kept) return;
    try {
      const answer = await api(`photos/${detail.id}/info`, { method: 'PUT', body: JSON.stringify(wanted) });
      Object.assign(info, answer.info);
      detail.info = { ...info };
      kept = JSON.stringify(info);
      for (const [key, input] of Object.entries(inputs)) if (document.activeElement !== input) input.value = shown(key);
    } catch (error) {
      toast(phrase('notSaved', { error: error.message }));
    }
  };
  return FIELDS.flatMap(([key, name, hint]) => {
    const input = inputs[key] = h('input', { class: 'words', type: 'text', value: shown(key), placeholder: hint || null, 'aria-label': name, autocomplete: 'off' });
    input.addEventListener('change', keep);
    input.addEventListener('keydown', event => { if (event.key === 'Enter' || event.key === 'Escape') input.blur(); });
    return [label(name), input];
  });
}

async function fillInfo() {
  const viewer = state.viewer;
  const photo = viewer.detail;
  if (!photo) return;
  const library = (await libraries().catch(() => [])).find(one => one.id === photo.library);
  const albums = photo.albums.length ? await api('albums').catch(() => []) : [];
  const by = await byPicker(photo);
  if (state.viewer !== viewer || viewer.detail !== photo) return;
  const label = text => h('div', { class: 'section-label' }, text);
  const chips = (names, open) => h('div', { class: 'chips' }, names.map(name => h('button', { class: 'chip', onclick: () => open(name) }, name)));

  viewer.info.replaceChildren(...[
    h('div', { class: 'title' }, photo.name),
    h('div', { class: 'meta' }, when(photo.taken) + (photo.zone ? ` UTC${photo.zone}` : '')),

    photo.adjusted && photo.file_taken != null && h('div', { class: 'meta' }, phrase('fileSays', { time: when(photo.file_taken) })),
    ...captionField(photo),
    ...infoFields(photo),
    (photo.camera || photo.lens || photo.exposure) && label(S.camera),
    photo.camera && h('div', {}, photo.camera),
    photo.lens && h('div', { class: 'meta' }, photo.lens),
    photo.exposure && h('div', { class: 'meta' }, photo.exposure),
    photo.video?.seconds != null && label(S.length),
    photo.video?.seconds != null && h('div', { class: 'meta' }, lasted(photo.video.seconds)),
    photo.size && label(S.size),
    photo.size && h('div', { class: 'meta' }, photo.size),
    photo.people.length > 0 && label(S.people),
    photo.people.length > 0 && chips(photo.people, person => go('/', { person })),
    photo.albums.length > 0 && label(S.albums),
    photo.albums.length > 0 && chips(photo.albums, name => go('/', { album: albums.find(album => album.name === name)?.key })),
    label(S.by), by,
    library && label(S.library),
    library && h('div', {}, libraryName(library)),

    photo.position && label(S.placeLabel),
    photo.place && h('div', {}, photo.place),
    photo.position && infoMap(photo.position),
    photo.edited && h('div', { class: 'caption', style: { marginTop: '14px' } }, S.shownWithEdits),
  ].filter(Boolean));
}

const SLIDERS = [
  [S.light, [['exposure', S.exposure, -5, 5, 0.05], ['contrast', S.contrast, -100, 100, 1], ['highlights', S.highlights, -100, 100, 1], ['shadows', S.shadows, -100, 100, 1], ['whites', S.whites, -100, 100, 1], ['blacks', S.blacks, -100, 100, 1]]],
  [S.colour, [['vibrance', S.vibrance, -100, 100, 1]]],
];
const signed = (value, places) => (value > 0 ? '+' : value < 0 ? '−' : '') + Math.abs(value).toFixed(places);

function toggleEdit() {
  const viewer = state.viewer;
  if (viewer.edit.hidden && !viewer.info.hidden) toggleInfo();
  viewer.edit.hidden = !viewer.edit.hidden;
  viewer.editButton.classList.toggle('chosen', !viewer.edit.hidden);
  if (viewer.edit.hidden) leaveCrop();
  if (!viewer.edit.hidden) fillEdit();
}

async function fillEdit() {
  const viewer = state.viewer;
  const photo = current();
  if (viewer.cropping) return paintCrop();
  let now;
  try {
    now = await api(`photos/${photo.id}/edit`);

    if (viewer.before?.id !== photo.id) viewer.before = { id: photo.id, edits: (await api(`photos/${photo.id}/edits`)).edits };
  } catch (error) { return viewer.edit.replaceChildren(fault(error.message)); }
  if (state.viewer === viewer && viewer.photo.id === photo.id) paintEdit(now);
}

function paintEdit(now) {
  const viewer = state.viewer;
  const saved = now.sliders;
  const inputs = {};

  const rough = () => {
    const by = key => Number(inputs[key].value) - saved[key];
    viewer.image.style.filter = `brightness(${2 ** by('exposure')}) contrast(${1 + by('contrast') / 200}) saturate(${1 + by('vibrance') / 200})`;
  };
  const slider = ([key, name, min, max, step]) => {
    const places = step < 1 ? 2 : 0;
    const input = h('input', { type: 'range', min, max, step, value: saved[key], 'aria-label': name });
    const value = h('span', { class: 'value' });
    const fill = () => {
      const at = (Number(input.value) - min) / (max - min) * 100, zero = -min / (max - min) * 100;
      input.style.setProperty('--from', `${Math.min(at, zero)}%`);
      input.style.setProperty('--to', `${Math.max(at, zero)}%`);
      input.classList.toggle('moved', Number(input.value) !== 0);
      value.textContent = signed(Number(input.value), places);
    };
    inputs[key] = input;
    fill();
    let timer, viaKey = false;

    input.addEventListener('keydown', () => { viaKey = true; });
    input.addEventListener('pointerdown', () => { viaKey = false; });
    input.addEventListener('input', () => { fill(); rough(); if (viaKey) flash(name, value.textContent); });

    input.addEventListener('change', () => { clearTimeout(timer); timer = setTimeout(() => editPhoto({ set: { [key]: Number(input.value) } }), 250); });
    input.addEventListener('dblclick', () => { input.value = 0; fill(); rough(); editPhoto({ set: { [key]: 0 } }); });
    return h('label', { class: 'slider', title: S.doubleClickNone }, h('span', { class: 'name' }, name), value, input);
  };
  const crops = viewer.crops;
  const chosenCrop = crops && (crops.chosen === 0 ? S.asShotLong : crops.offered[crops.chosen - 1].why);
  const cropRow = crops && (crops.offered.length
    ? [h('div', { class: 'chips' }, [S.asShot, ...crops.offered.map((_, at) => String(at + 1))].map((label, at) => h('button', {
      class: 'chip small' + (crops.chosen === at ? ' chosen' : ''), title: at ? crops.offered[at - 1].why : S.asShotTip,
      onclick: () => { crops.chosen = at; editPhoto({ crop: at ? crops.offered[at - 1].rect : crops.asShot }); },
    }, label))), h('div', { class: 'caption' }, chosenCrop)]
    : h('div', { class: 'caption' }, S.noCrop));
  rebuilt(viewer.edit, () => viewer.edit.replaceChildren(...[
    h('div', { class: 'title' }, S.edit),
    h('div', { class: 'tools' },
      h('button', { class: 'chip', title: S.autoTip, onclick: () => editPhoto({ auto: true }) }, S.auto),
      h('button', { class: 'chip', title: S.straightenTip, onclick: () => straighten() }, S.straighten),
      h('button', { class: 'chip', title: S.cropTip, onclick: enterCrop, 'data-landing': '' }, S.crop),
      h('button', { class: 'round small', 'aria-label': S.turnLabel, title: S.turnTip, onclick: () => turn(1) }, icon('turn'))),
    crops && h('div', { class: 'section-label' }, S.crop), cropRow,
    SLIDERS.map(([section, list]) => [h('div', { class: 'section-label' }, section), list.map(slider)]),
    h('div', { class: 'tools foot' }, h('button', { class: 'chip', title: S.revertTip, onclick: () => revert() }, S.revert)),
    h('div', { class: 'caption' }, S.editNote),
  ].flat(Infinity).filter(Boolean)), 'edit');
}

async function editPhoto(change, photo = current()) {
  const viewer = state.viewer;
  let now;
  try { now = await api(`photos/${photo.id}/edit`, { method: 'POST', body: JSON.stringify(change) }); } catch (error) { toast(phrase('notSaved', { error: error.message })); return false; }
  if (state.viewer === viewer && viewer?.photo.id === photo.id) {

    if (change.auto) viewer.crops = { offered: now.crops, asShot: now.crop || [0, 0, 1, 1], chosen: 0 };
    else if (change.turn || change.turns || now.straightened) viewer.crops = null;
    if (!viewer.edit.hidden) paintEdit(now);
  }
  redrawn(photo, now.updated);
  if (change.auto) toast(S.autoSet);
  return now;
}

async function turn(quarters, photo = current()) {
  if (await editPhoto({ turns: quarters }, photo)) toast(quarters > 0 ? S.turned : S.turnedBack, quarters > 0 && { label: S.undo, run: () => turn(-quarters, photo) });
}

async function straighten(photo = current()) {
  let was;
  try { was = (await api(`photos/${photo.id}/edits`)).edits; } catch (error) { return toast(phrase('notSaved', { error: error.message })); }
  const now = await editPhoto({ level: true }, photo);
  if (!now) return;
  if (now.straightened == null) return toast(S.noHorizon);
  if (!now.straightened) return toast(S.alreadyLevel);
  toast(phrase('straightened', { angle: Math.abs(now.straightened).toFixed(1) }), { label: S.undo, run: () => revert(photo, was) });
}

async function revert(photo = current(), edits = state.viewer.before?.id === photo.id ? state.viewer.before.edits : null) {
  const viewer = state.viewer;
  let answer;
  try { answer = await api(`photos/${photo.id}/edits`, { method: 'PUT', body: edits ? JSON.stringify(edits) : '' }); } catch (error) { return toast(phrase('notSaved', { error: error.message })); }
  redrawn(photo, answer.updated);
  if (state.viewer === viewer && viewer?.photo.id === photo.id) {
    viewer.crops = null;
    fillEdit();
  }
}

const RATIOS = [[S.original, null], [S.free, 0], ['1:1', 1], ['5:4', 5 / 4], ['3:2', 3 / 2], ['16:9', 16 / 9]];

async function enterCrop() {
  const viewer = state.viewer;
  const photo = current();

  if (viewer.cropping || viewer.entering) return;
  viewer.entering = true;
  try { await openCrop(viewer, photo); } finally { viewer.entering = false; }
}

async function openCrop(viewer, photo) {
  waiting(false, 1);
  let response = null;
  try { response = await fetch(`/api/v1/photos/${photo.id}/frame`, { credentials: 'same-origin' }); } catch (_) {  } finally { waiting(false, -1); }
  if (!response?.ok) {
    const why = response && (await response.json().catch(() => null))?.error;
    return toast(why ? `${S.frameFail}. ${why}` : S.frameFail);
  }
  const [left, top, wide, high, angle] = (response.headers.get('X-Numa-Crop') || '0,0,1,1,0').split(',').map(Number);
  const src = URL.createObjectURL(await response.blob());
  if (state.viewer !== viewer || viewer.photo.id !== photo.id) return URL.revokeObjectURL(src);
  const image = h('img', { alt: '', draggable: 'false' });
  await new Promise(done => { image.onload = image.onerror = done; image.src = src; });
  if (!image.naturalWidth) {
    URL.revokeObjectURL(src);
    return toast(S.frameFail);
  }
  const size = [image.naturalWidth, image.naturalHeight];
  const box = h('div', { class: 'crop-box' }, ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w'].map(edge => h('i', { class: 'handle ' + edge, 'data-edge': edge })));
  const frame = h('div', { class: 'crop-frame' }, image, box);
  const tool = h('div', { class: 'crop-tool' }, frame);
  const c = { photo, view: [left, top, wide, high], wanted: [left, top, wide, high], was: { view: [left, top, wide, high], angle }, angle, ratio: 0, landscape: wide * size[0] >= high * size[1], image, box, frame, tool, size, src };
  viewer.cropping = c;
  viewer.stage.append(tool);
  viewer.el.classList.add('cropping');

  const fitFrame = () => {
    const room = tool.getBoundingClientRect();
    const sheet = viewer.edit.hidden || getComputedStyle(viewer.edit).position !== 'absolute' ? 0 : Math.max(0, room.bottom - viewer.edit.getBoundingClientRect().top);
    tool.style.paddingBottom = `${sheet}px`;

    const side = matchMedia('(pointer: coarse)').matches ? 56 : 112;
    const k = Math.max(0.01, Math.min((room.width - side) / size[0], (room.height - sheet - 112) / size[1]));
    Object.assign(frame.style, { width: `${size[0] * k}px`, height: `${size[1] * k}px` });
  };
  c.watch = new ResizeObserver(fitFrame);
  c.watch.observe(tool);
  c.watch.observe(viewer.edit);
  box.addEventListener('pointerdown', event => dragCrop(event, c));
  if (viewer.edit.hidden) toggleEdit(); else paintCrop();
  fitFrame();
  paintCropBox();
}

function leaveCrop() {
  const viewer = state.viewer;
  const c = viewer?.cropping;
  if (!c) return;
  c.watch.disconnect();
  c.tool.remove();
  URL.revokeObjectURL(c.src);
  viewer.cropping = null;
  viewer.el.classList.remove('cropping');
  if (!viewer.edit.hidden) fillEdit();
}

async function keepCrop() {
  const viewer = state.viewer;
  const c = viewer.cropping;
  if (!c || c.saving) return;
  if (c.angle === c.was.angle && c.view.every((value, at) => Math.abs(value - c.was.view[at]) < 1e-4)) return leaveCrop();
  c.saving = true;
  let now;
  try { now = await api(`photos/${c.photo.id}/edit`, { method: 'POST', body: JSON.stringify({ view: c.view, angle: c.angle }) }); } catch (error) {
    c.saving = false;
    return toast(phrase('notSaved', { error: error.message }));
  }
  if (state.viewer === viewer) {
    viewer.crops = null;
    leaveCrop();
  }
  redrawn(c.photo, now.updated);
}

function paintCropBox() {
  const c = state.viewer.cropping;
  const [x, y, w, h] = c.view;
  Object.assign(c.box.style, { left: `${x * 100}%`, top: `${y * 100}%`, width: `${w * 100}%`, height: `${h * 100}%` });
  c.image.style.transform = `rotate(${-c.angle}deg)`;
}

function onPhoto([x, y, w, h], angle, [width, height]) {
  const a = angle * Math.PI / 180, cos = Math.cos(a), sin = Math.sin(a);
  return [[x, y], [x + w, y], [x, y + h], [x + w, y + h]].every(([u, v]) => {
    const vx = (u - 0.5) * width, vy = (v - 0.5) * height;
    return Math.abs(cos * vx - sin * vy) <= width / 2 + 0.5 && Math.abs(sin * vx + cos * vy) <= height / 2 + 0.5;
  });
}

function shrunk(view, angle, size) {
  if (onPhoto(view, angle, size)) return view;
  const [x, y, w, h] = view;
  const at = k => [x + w * (1 - k) / 2, y + h * (1 - k) / 2, w * k, h * k];
  let [lo, hi] = [0, 1];
  for (let i = 0; i < 24; i++) { const mid = (lo + hi) / 2; if (onPhoto(at(mid), angle, size)) lo = mid; else hi = mid; }
  return at(lo);
}

function cropRatio(c) {
  if (c.ratio === null) return c.size[0] / c.size[1];
  if (!c.ratio) return 0;
  return c.landscape ? c.ratio : 1 / c.ratio;
}

function held([x, y, w, h], edge, ratio, [width, height]) {
  const k = ratio * height / width;
  if (edge === 'n' || edge === 's') { const across = h * k; return [x + (w - across) / 2, y, across, h]; }
  const down = w / k;
  return [x, y + (h - down) / 2, w, down];
}

function dragged([x, y, w, h], edge, p, q, c) {
  if (edge === 'move') return [x + p, y + q, w, h];
  let [l, t, r, b] = [x, y, x + w, y + h];
  if (edge.includes('w')) l += p;
  if (edge.includes('e')) r += p;
  if (edge.includes('n')) t += q;
  if (edge.includes('s')) b += q;
  const ratio = cropRatio(c);
  return ratio ? held([l, t, r - l, b - t], edge, ratio, c.size) : [l, t, r - l, b - t];
}

function cornered([x, y, w, h], edge, t, k) {
  const down = h + t, across = k * down;
  return [edge.includes('w') ? x + w - across : x, edge.includes('n') ? y + h - down : y, across, down];
}

function slide(want, near, ok) {
  const to = want + Math.sign(want) * near;
  if (ok(to)) return want;
  let [lo, hi] = [0, to];
  for (let i = 0; i < 24; i++) {
    const mid = (lo + hi) / 2;
    if (ok(mid)) lo = mid; else hi = mid;
  }
  return lo;
}

const SNAP = 6;
const SMALLEST = 0.05;

function settle(c, start, edge, dx, dy, room) {
  const ok = box => box[2] >= SMALLEST && box[3] >= SMALLEST && onPhoto(box, c.angle, c.size);
  const ratio = cropRatio(c);
  if (ratio && edge.length === 2) {

    const k = ratio * c.size[1] / c.size[0];
    const out = (edge.includes('w') ? -dx : dx) * k + (edge.includes('n') ? -dy : dy);
    const t = slide(out / (k * k + 1), SNAP / Math.max(room.height, k * room.width), value => ok(cornered(start, edge, value, k)));
    return cornered(start, edge, t, k);
  }
  const across = edge === 'move' || /[we]/.test(edge), down = edge === 'move' || /[ns]/.test(edge);
  const p = across ? slide(dx, SNAP / room.width, value => ok(dragged(start, edge, value, 0, c))) : 0;
  const q = down ? slide(dy, SNAP / room.height, value => ok(dragged(start, edge, p, value, c))) : 0;
  return dragged(start, edge, p, q, c);
}

function dragCrop(event, c) {

  if (event.button > 0 || !event.isPrimary || c.dragging) return;
  event.preventDefault();
  event.stopPropagation();
  const edge = event.target.dataset.edge || 'move';
  const room = c.frame.getBoundingClientRect();
  const from = { x: event.clientX, y: event.clientY, view: shrunk(c.view, c.angle, c.size) };
  try { c.box.setPointerCapture(event.pointerId); } catch (_) {  }
  c.dragging = true;
  c.tool.classList.add('dragging');
  const move = moved => {
    c.view = c.wanted = settle(c, from.view, edge, (moved.clientX - from.x) / room.width, (moved.clientY - from.y) / room.height, room);
    paintCropBox();
  };
  const up = () => {
    for (const type of ['pointermove', 'pointerup', 'pointercancel', 'lostpointercapture']) c.box.removeEventListener(type, type === 'pointermove' ? move : up);
    c.tool.classList.remove('dragging');
    c.dragging = false;
  };
  c.box.addEventListener('pointermove', move);
  for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) c.box.addEventListener(type, up);
}

function chooseRatio(c, ratio) {
  if (c.ratio === ratio && ratio) c.landscape = !c.landscape;
  c.ratio = ratio;
  const k = cropRatio(c) * c.size[1] / c.size[0];
  if (k) {
    const [x, y, w, h] = c.view;
    let [across, down] = k >= 1 ? [1, 1 / k] : [k, 1];
    const cx = Math.min(1 - across / 2, Math.max(across / 2, x + w / 2)), cy = Math.min(1 - down / 2, Math.max(down / 2, y + h / 2));
    c.wanted = [cx - across / 2, cy - down / 2, across, down];
    c.view = shrunk(c.wanted, c.angle, c.size);
  }
  paintCropBox();
  paintCrop();
}

function paintCrop() {
  const viewer = state.viewer;
  const c = viewer.cropping;
  const input = h('input', { type: 'range', min: -15, max: 15, step: 0.1, value: c.angle, 'aria-label': S.straighten });
  const value = h('span', { class: 'value' });
  const fill = () => {
    const at = (Number(input.value) + 15) / 30 * 100;
    input.style.setProperty('--from', `${Math.min(at, 50)}%`);
    input.style.setProperty('--to', `${Math.max(at, 50)}%`);
    input.classList.toggle('moved', Number(input.value) !== 0);
    value.textContent = `${signed(Number(input.value), 1)}°`;
  };
  let viaKey = false;
  const straighten = () => { c.angle = Number(input.value); c.view = shrunk(c.wanted, c.angle, c.size); fill(); paintCropBox(); if (viaKey) flash(S.straighten, value.textContent); };
  input.addEventListener('keydown', () => { viaKey = true; });
  input.addEventListener('pointerdown', () => { viaKey = false; });
  input.addEventListener('input', straighten);
  input.addEventListener('dblclick', () => { input.value = 0; straighten(); });
  fill();
  rebuilt(viewer.edit, () => viewer.edit.replaceChildren(
    h('div', { class: 'title' }, S.cropTitle),
    h('div', { class: 'section-label' }, S.ratio),
    h('div', { class: 'chips' }, RATIOS.map(([label, ratio]) => h('button', {
      class: 'chip small' + (c.ratio === ratio ? ' chosen' : ''), title: ratio ? S.ratioTip : label === S.original ? S.ownShape : S.anyShape,
      onclick: () => chooseRatio(c, ratio),
    }, label))),
    h('label', { class: 'slider', title: S.doubleClickNone }, h('span', { class: 'name' }, S.straighten), value, input),
    h('div', { class: 'tools' }, h('button', { class: 'chip', title: S.resetTip, onclick: () => {
      c.ratio = 0; c.angle = 0; c.view = c.wanted = [0, 0, 1, 1]; paintCropBox(); paintCrop();
    } }, S.reset)),
    h('div', { class: 'tools foot' }, h('button', { class: 'chip', title: S.cancelTip, onclick: leaveCrop }, S.cancel),
      h('button', { class: 'primary', title: S.doneTip, onclick: keepCrop }, S.done)),
    h('div', { class: 'caption' }, S.dragHint)), 'crop');
}

let redraws = 0;
const newest = new Map();
function redrawn(photo, version) {
  const viewer = state.viewer;
  const bust = `${version}.${++redraws}`;
  newest.set(photo.id, bust);
  versions.set(photo.id, bust);
  const latest = () => newest.get(photo.id) === bust;
  if (viewer) {
    const large = new Image();
    waiting(false, 1);
    large.onerror = () => waiting(false, -1);
    large.onload = () => {
      waiting(false, -1);
      if (!latest() || state.viewer !== viewer || viewer.photo.id !== photo.id) return;
      viewer.zoom = { s: 1, tx: 0, ty: 0, full: false, aspect: null };
      viewer.image.src = large.src;
      viewer.image.style.filter = '';
    };
    large.src = versioned(`/api/v1/photos/${photo.id}/preview`, photo.id);
  }
  const small = new Image();
  small.onload = () => { if (latest()) reshape(photo.id, small.naturalWidth / small.naturalHeight); };
  small.src = thumb(photo.id, 256);
  for (const img of document.querySelectorAll(`.tile[data-id="${photo.id}"] img`)) img.src = img.src.replace(/(&v=[\d.]+)?$/, `&v=${bust}`);
}

function reshape(id, shape) {
  for (const section of state.sections) {
    const photo = section.photos?.find(one => one.id === id);
    if (!photo || Math.abs(aspect(photo) / shape - 1) < 0.01) continue;
    photo.aspect = shape;
    if (section.el) layout(section);
  }
}

function holdFocus(on) {
  for (const el of [app, ...document.querySelectorAll('body > .selection')]) el.inert = on;
}

const tileOf = id => id != null && document.querySelector(`.tile[data-id="${id}"], .frame[data-id="${id}"] .look`);

function leaveViewer() {
  const viewer = state.viewer;
  if (viewer && history.state?.viewer === viewer.mark) history.back(); else closeViewer();
}

function closeViewer(back = true) {
  if (!state.viewer) return;
  const viewer = state.viewer;
  const { el } = viewer;
  leaveFilm(viewer);
  document.body.append(loader, toasts);
  if (viewer.cropping) {
    viewer.cropping.watch.disconnect();
    URL.revokeObjectURL(viewer.cropping.src);
  }
  state.viewer = null;
  holdFocus(false);
  document.body.style.overflow = '';
  document.body.classList.remove('viewing');
  el.inert = true;
  el.classList.add('leaving');
  setTimeout(() => el.remove(), 300);

  if (!back) return;

  if (viewer.stale) return Promise.resolve(render()).then(() => backToPage(viewer));
  backToPage(viewer);

  requestAnimationFrame(() => backToPage(viewer));
}

function freeBand() {
  const nav = document.querySelector('.places-nav');
  const tabs = nav && getComputedStyle(nav).position === 'fixed' && nav.offsetWidth > innerWidth / 2;
  return [document.querySelector('header')?.offsetHeight || 0, tabs ? nav.getBoundingClientRect().top : innerHeight];
}

function backToPage(viewer) {
  if (state.viewer) return;
  let y = viewer.scroll;
  const opened = viewer.anchor && tileOf(viewer.anchor.id);
  if (opened) y += opened.getBoundingClientRect().top + scrollY - viewer.anchor.top;
  scrollTo(0, Math.max(0, y));
  const last = tileOf(viewer.photo?.id);
  if (!last) return viewer.opener?.isConnected && viewer.opener.focus({ preventScroll: true });
  const [top, bottom] = freeBand();
  const box = last.getBoundingClientRect();
  if (box.top < top || box.bottom > bottom) scrollBy(0, box.top - top - Math.max(0, (bottom - top - box.height) / 2));
  last.focus({ preventScroll: true });
}

window.addEventListener('popstate', () => { if (state.viewer && history.state?.viewer !== state.viewer.mark) closeViewer(); });

document.addEventListener('keydown', event => {
  if (!state.viewer || document.querySelector('dialog[open]')) return;
  const key = event.key.toLowerCase();

  if (event.target.matches?.('input, select, textarea') && !(key === 'escape' && event.target.matches('[type=range]'))) return;
  if ((key === 'delete' || key === 'backspace') && !event.ctrlKey && !event.altKey) {
    event.preventDefault();
    return eraseShown();
  }
  if (event.ctrlKey || event.metaKey || event.altKey) return;

  if (event.target.matches?.('video') && (key === ' ' || key.startsWith('arrow'))) return;
  if (state.viewer.photo.video && ['e', 'c', 'a'].includes(key)) return;
  const zoom = state.viewer.zoom;
  if (state.viewer.cropping) {
    if (key === 'escape') leaveCrop();

    else if (key === 'enter') { if (event.target.closest?.('button, a')) return; keepCrop(); }
    else if (!key.startsWith('arrow')) return;
    return event.preventDefault();
  }

  const tidy = state.viewer.tick && !event.repeat;
  if (tidy && key === ' ') { event.preventDefault(); return leaveViewer(); }
  if (tidy && key === 'enter') { if (event.target.closest?.('button, a')) return; event.preventDefault(); return toggleTick(); }
  if (key === 'arrowright') step(1);
  else if (key === 'arrowleft') step(-1);
  else if (key === 'escape') {
    if (openMenu) closeMenu();
    else if (zoom.s > 1.001) { zoom.s = 1; clamp(); apply(); } else leaveViewer();
  } else if (key === 'i') toggleInfo();
  else if (key === 'e') toggleEdit();
  else if (key === 'c') enterCrop();
  else if (key === 'a' && !state.viewer.edit.hidden) editPhoto({ auto: true });
  else if (/^[0-5]$/.test(key)) setMarks({ rating: Number(key) });
  else if (/^[6-9]$/.test(key)) toggleLabel(LABELS[Number(key) - 6]);
  else if (key === 'p') cull('pick');
  else if (key === 'x') cull('reject');
  else if (key === 'u') setMarks({ flag: 'none' });
  else return;
  event.preventDefault();
});

async function cameras(main) {

  const waiting = h('div', { class: 'accounts cameras' }, h('div', {}, h('div', { class: 'section-label' }, S.cameras), h('p', { class: 'body' }, S.loading)));
  main.append(waiting);
  const [list, users] = await Promise.all([api('cameras', { wait: 15 }), api('users', { wait: 15 })])
    .catch(error => (waiting.replaceWith(empty(S.cameras, error.message, true)), [null, null]));
  if (!list) return;
  waiting.remove();
  const said = h('p', { class: 'said', role: 'status', style: { textAlign: 'left' } });
  const link = async (camera, account) => {
    try { await api('cameras', { method: 'PUT', body: JSON.stringify({ camera, account }) }); render(); } catch (error) { said.textContent = error.message; }
  };
  const rows = list.map(camera => {
    const select = h('select', { 'aria-label': S.whoseCamera, onchange: () => link(camera.camera, select.value || null) },
      h('option', { value: '' }, S.nobody), users.map(user => h('option', { value: user.name, selected: user.name === camera.account }, user.name)));
    const hint = camera.hint && camera.hint !== camera.account
      ? h('button', { class: 'chip', title: phrase('linkTo', { name: camera.hint }), onclick: () => link(camera.camera, camera.hint) }, phrase('artistSays', { name: camera.hint }))
      : camera.artist && !camera.hint && h('span', { class: 'caption' }, phrase('artistIs', { name: camera.artist }));
    return h('li', {}, h('div', {}, h('div', {}, [camera.make, camera.model].filter(Boolean).join(' ')),
      h('div', { class: 'caption' }, [camera.serial && phrase('serial', { n: camera.serial }), counted(camera.count)].filter(Boolean).join(' · '))),
    h('div', { class: 'link' }, hint, select));
  });
  main.append(h('div', { class: 'accounts cameras' },
    h('div', {}, h('div', { class: 'section-label' }, S.cameras),
      list.length ? h('ul', {}, rows) : h('p', { class: 'body' }, S.camerasEmpty)),
    said,
    h('p', { class: 'body' }, S.camerasText)));
}

start();
