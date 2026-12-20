'use strict';

const token = location.pathname.split('/')[2] || '';
const base = `/api/v1/t/${token}`;
const main = document.querySelector('main');
const ICONS = {
  close: '<path d="M18 6 6 18"/><path d="m6 6 12 12"/>',
  back: '<path d="m15 18-6-6 6-6"/>',
  on: '<path d="m9 18 6-6-6-6"/>',
  expand: '<path d="M15 3h6v6"/><path d="M9 21H3v-6"/><path d="m21 3-7 7"/><path d="m3 21 7-7"/>',
};

function h(tag, props, ...children) {
  const el = document.createElement(tag);
  for (const [key, value] of Object.entries(props || {})) {
    if (key.startsWith('on')) el.addEventListener(key.slice(2), value);
    else if (value === true) el.setAttribute(key, '');
    else if (value != null && value !== false) el.setAttribute(key, value);
  }
  el.append(...children.flat(Infinity).filter(child => child != null && child !== false));
  return el;
}
function icon(name) {
  const box = document.createElement('span');
  box.innerHTML = `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[name]}</svg>`;
  return box.firstChild;
}

const grouped = n => String(n).replace(/\B(?=(\d{3})+(?!\d))/g, '\u00a0');
const counted = n => `${grouped(n)} ${n === 1 ? S.photo : S.photos}`;
const picture = (n, edge) => `${base}/${n}?edge=${edge}`;
const altOf = photo => photo.caption || phrase('proofOpen', { n: photo.n + 1 });
const pause = ms => new Promise(done => setTimeout(done, ms));

const narrow = matchMedia('(max-width: 699px)').matches;
const part = (date, options) => date.toLocaleString(S.locale, { ...options, timeZone: 'UTC' });
const dateOf = day => new Date(day * 86400000);
const dayNumber = seconds => Math.floor(seconds / 86400);

function daysSpan(from, to) {
  const a = dateOf(from), b = dateOf(to);
  const d = date => date.getUTCDate(), y = date => date.getUTCFullYear();
  const m = date => part(date, { month: narrow ? 'short' : 'long' });
  if (y(a) !== y(b)) return `${d(a)} ${m(a)} ${y(a)} – ${d(b)} ${m(b)} ${y(b)}`;
  return from === to ? `${d(a)} ${m(a)} ${y(a)}` : m(a) === m(b) ? `${d(a)}–${d(b)} ${m(b)} ${y(b)}` : `${d(a)} ${m(a)} – ${d(b)} ${m(b)} ${y(b)}`;
}

function chapterSpan(from, to) {
  const a = dateOf(from), b = dateOf(to);
  const d = date => date.getUTCDate(), m = date => part(date, { month: narrow ? 'short' : 'long' });
  return from === to ? `${d(a)} ${m(a)}` : m(a) === m(b) ? `${d(a)}–${d(b)} ${m(b)}` : `${d(a)} ${m(a)} – ${d(b)} ${m(b)}`;
}
const dayName = text => {
  const date = new Date(text + 'T00:00:00Z');
  return `${part(date, { weekday: 'short' })} ${date.getUTCDate()} ${part(date, { month: 'short' })}`;
};
const longDate = seconds => new Date(seconds * 1000).toLocaleDateString(S.locale, { day: 'numeric', month: 'long', year: 'numeric' });
const today = () => Math.floor((Date.now() - new Date().getTimezoneOffset() * 60000) / 86400000);

function chapterLine(chapter) {
  if (!chapter.days) return '';
  const [from, to] = chapter.days;
  const now = today();
  return [chapterSpan(from, to), to > from && phrase(to - from === 1 ? 'oneNight' : 'nights', { n: to - from }), now >= from && now <= to && S.now].filter(Boolean).join(' · ');
}

function factsOf(trip) {

  const planned = trip.chapters.flatMap(chapter => chapter.days || []);
  const days = planned.length ? planned : trip.first != null ? [dayNumber(trip.first), dayNumber(trip.last)] : [];
  const bits = [];
  if (days.length) bits.push(daysSpan(Math.min(...days), Math.max(...days)));
  if (trip.route) {
    if (trip.chapters.length) bits.push(phrase('placesOfTotal', { n: trip.chapters.filter(chapter => chapter.count).length, m: trip.chapters.length }));
    if (trip.km) bits.push(phrase('km', { n: grouped(trip.km) }));
  } else bits.push(counted(trip.count));
  return bits.join(' · ');
}

function picturing(img, src, tries = 0) {
  img.addEventListener('error', async () => {
    if (tries >= 12) return;
    await pause(Math.min(1200 * (tries + 1), 9000));
    if (img.isConnected) picturing(img, src, tries + 1);
  }, { once: true });
  img.addEventListener('load', () => img.classList.add('in'), { once: true });
  img.src = src;
}

let all = [];
let opener = null;

function shot(photo, edge, ratio) {
  const img = h('img', { alt: altOf(photo), loading: 'lazy', decoding: 'async', width: Math.round(photo.aspect * 100), height: 100 });
  picturing(img, picture(photo.n, edge));
  const button = h('button', { class: 'shot', type: 'button', 'aria-label': altOf(photo), onclick: event => { opener = event.currentTarget; loupe(photo.n); } }, img);
  button.style.setProperty('--a', ratio ?? photo.aspect);
  return button;
}

function wideOf(photo) {
  const wide = h('figure', { class: 'wide' }, shot(photo, 2048, 1), photo.caption && h('figcaption', {}, photo.caption));
  wide.style.setProperty('--w', Math.min(16 / 9, Math.max(4 / 5, photo.aspect)));
  return wide;
}

function photosOf(list) {
  const parts = [];
  let run = [];
  const flush = () => {
    if (run.length === 1) parts.push(wideOf(run[0]));
    else if (run.length > 1) parts.push(sliderOf(run));
    run = [];
  };
  for (const photo of list) {
    if (photo.caption) { flush(); parts.push(wideOf(photo)); } else run.push(photo);
  }
  flush();
  return parts.length ? h('div', { class: 'photos' }, parts) : null;
}

function sliderOf(list) {
  const slides = h('div', { class: 'slides' }, list.map(photo => shot(photo, 1024)));
  const first = () => {
    const left = slides.getBoundingClientRect().left;
    const at = [...slides.children].findIndex(one => one.getBoundingClientRect().right > left + 40);
    return list[Math.max(0, at)];
  };

  const target = by => {
    const pad = parseFloat(getComputedStyle(slides).scrollPaddingLeft) || 0;
    const shots = [...slides.children];
    const view = slides.scrollLeft + slides.clientWidth;
    if (by > 0) {
      const next = shots.find(one => one.offsetLeft + one.offsetWidth > view - 1) || shots.at(-1);
      return next.offsetLeft - pad;
    }
    const back = shots.find(one => one.offsetLeft - pad >= slides.scrollLeft - slides.clientWidth + pad) || shots[0];
    return Math.min(back.offsetLeft - pad, slides.scrollLeft - 1);
  };
  const go = by => h('button', { class: 'round go ' + (by < 0 ? 'back' : 'on'), type: 'button', 'aria-label': by < 0 ? S.stripBack : S.stripOn,
    onclick: () => slides.scrollTo({ left: Math.max(0, target(by)), behavior: matchMedia('(prefers-reduced-motion: reduce)').matches ? 'auto' : 'smooth' }) }, icon(by < 0 ? 'back' : 'on'));
  const [back, on] = [go(-1), go(1)];
  const ends = () => {
    back.disabled = slides.scrollLeft < 4;
    on.disabled = slides.scrollLeft + slides.clientWidth > slides.scrollWidth - 4;
  };
  slides.addEventListener('scroll', ends, { passive: true });
  requestAnimationFrame(ends);
  const expand = h('button', { class: 'round expand', type: 'button', 'aria-label': S.tripFullScreen, title: S.tripFullScreen,
    onclick: event => { opener = event.currentTarget; loupe(first().n); } }, icon('expand'));
  return h('div', { class: 'slider' }, h('span', { class: 'count' }, counted(list.length)), expand, back, on, slides);
}

const prints = list => h('div', { class: 'stack' }, [2, 1, 0].map(at => h('div', { class: 'print' },
  list[at] && h('img', { src: picture(list[at].n, 1024), loading: 'lazy', alt: '' }))));

const textOf = blocks => blocks?.length ? h('div', { class: 'words' }, blocks.map(block => {
  const run = one => {
    let node = one.text;
    if (one.italic) node = h('i', {}, node);
    if (one.bold) node = h('b', {}, node);
    return node;
  };
  if (block.heading) return h(block.heading === 2 ? 'h2' : 'h3', {}, block.lines.map((line, at) => [at > 0 && h('br'), line.map(run)]));
  return block.list ? h('ul', {}, block.lines.map(line => h('li', {}, line.map(run))))
    : h('p', {}, block.lines.map((line, at) => [at > 0 && h('br'), line.map(run)]));
})) : null;

const told = day => day.photos.length > 0 || day.spans?.length > 0;
const dayHead = text => {
  const date = new Date(text + 'T00:00:00Z');
  return `${part(date, { weekday: 'long' })} ${date.getUTCDate()} ${part(date, { month: 'long' })}`;
};

function chapterBlock(chapter, at) {
  const days = chapter.by_day?.filter(told);
  const one = days?.length === 1 ? days[0] : null;
  return h('section', { id: `chapter-${at}`, 'data-stop': at, 'data-day': one?.day },
    h('div', { class: 'label' }, chapterLine(chapter)), h('h2', {}, chapter.name),
    chapter.spans ? textOf(chapter.spans) : chapter.words && h('p', { class: 'words' }, chapter.words),

    one ? [textOf(one.spans), photosOf(one.photos)]
      : days ? days.map(day => dayBlock(day, false, at)) : photosOf(chapter.photos));
}

function dayBlock(day, loose, at) {
  const places = loose && day.places?.length ? ' · ' + day.places.join(', ') : '';
  return h('section', { class: 'day', 'data-stop': at, 'data-day': day.day }, h('h3', {}, dayHead(day.day), places && h('span', { class: 'caption' }, places)),
    textOf(day.spans), photosOf(day.photos));
}

function inOrder(trip, shown) {
  const seen = new Set();
  const lists = [...shown.flatMap(([chapter]) => chapter.by_day ? chapter.by_day.map(day => day.photos) : [chapter.photos]), ...trip.days.map(day => day.photos)];
  return lists.flat().filter(photo => !seen.has(photo.n) && seen.add(photo.n));
}

function routeOf(trip, has) {
  const rows = trip.chapters.map((chapter, at) => h('li', { 'data-stop': at, class: has(chapter) ? '' : 'ahead' },
    h('button', { type: 'button', onclick: () => document.getElementById(`chapter-${at}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' }) },
      h('span', { class: 'n' }, String(at + 1)), h('b', {}, chapter.name), h('span', { class: 'caption' }, chapterLine(chapter) || (has(chapter) ? counted(chapter.count) : S.aheadHead)))));
  return h('nav', { class: 'route', 'aria-label': S.tripMap }, h('ol', {}, rows));
}

function render(trip) {
  const chapters = trip.chapters.map((chapter, at) => [chapter, at]);
  const has = chapter => chapter.photos.length > 0 || (chapter.by_day || []).some(told);
  const shown = chapters.filter(([chapter]) => has(chapter));
  const ahead = chapters.filter(([chapter]) => !has(chapter)).map(([chapter]) => chapter.name);
  all = inOrder(trip, shown);
  const lead = all.find(photo => photo.n === trip.cover) || all[0];
  const mapped = trip.route && chapters.some(([chapter]) => chapter.place);
  const canvas = h('div', { class: 'canvas', role: 'img', 'aria-label': S.tripMap });
  const side = mapped && h('aside', { class: 'side' }, canvas, h('div', { class: 'caption credit' }, S.osmCredit), routeOf(trip, has));
  const read = h('div', { class: 'read' },
    h('header', { class: 'column' }, h('div', { class: 'label' }, phrase('tripBy', { name: trip.by })), h('h1', {}, trip.name), h('div', { class: 'facts' }, factsOf(trip)), textOf(trip.spans)),

    h('div', { class: 'column story' },
      shown.map(([chapter, at]) => chapterBlock(chapter, at)),
      trip.days.filter(told).map(day => dayBlock(day, true, null)),
      ahead.length > 0 && h('section', {}, h('div', { class: 'label' }, S.aheadHead), h('p', { class: 'ahead-line' }, ahead.join(' · ')))),
    h('footer', {}, h('span', { class: 'made' }, h('img', { class: 'mark', src: '/icon.svg', alt: '' }), S.tripMadeWith),
      h('span', {}, phrase('tripEndsOn', { date: longDate(trip.expires) }))));
  const page = h('div', { class: mapped ? 'page mapped' : 'page' }, read, side);

  if (side && !wide()) read.querySelector('header').after(side);
  main.replaceChildren(lead && coverOf(lead), page);
  if (side) requestAnimationFrame(() => drawMap(canvas, trip));
}

const wide = () => matchMedia('(min-width: 1100px)').matches;

function coverOf(photo) {
  const button = shot(photo, 1024);
  button.classList.add('cover');
  const img = button.querySelector('img'), sharp = new Image();
  img.loading = 'eager';
  sharp.onload = () => { if (img.isConnected) img.src = sharp.src; };
  sharp.src = picture(photo.n, Math.round(Math.min(innerWidth, 2400) * (devicePixelRatio || 1)));
  return button;
}

async function drawMap(box, trip) {
  const side = box.closest('.side');
  let lib;
  try { lib = await loadMapLibre(); } catch (_) { side?.remove(); return; }
  if (!box.isConnected) return;
  try {
    const css = getComputedStyle(document.documentElement);
    const colour = name => css.getPropertyValue(`--${name}`).trim();
    const stops = trip.chapters.map((chapter, at) => ({ chapter, at, lngLat: chapter.place && [chapter.place.position[1], chapter.place.position[0]] })).filter(stop => stop.lngLat);
    const points = stops.map(stop => stop.lngLat);
    if (!points.length) { side?.remove(); return; }
    const tracks = tracksOf(trip);
    const bounds = list => [[Math.min(...list.map(p => p[0])), Math.min(...list.map(p => p[1]))], [Math.max(...list.map(p => p[0])), Math.max(...list.map(p => p[1]))]];
    const whole = bounds([...points, ...[...tracks.values()].flat()]);
    const fine = matchMedia('(pointer: fine)').matches;
    const map = new lib.Map({ container: box, style: mapStyle([`${location.origin}${base}/map/{z}/{x}/{y}`]), attributionControl: false, dragRotate: false,
      pitchWithRotate: false, touchPitch: false, renderWorldCopies: false, minZoom: 1, maxZoom: 14, bounds: whole, fitBoundsOptions: { padding: 56, maxZoom: 9 },

      cooperativeGestures: !fine });
    map.on('error', () => {});
    map.touchZoomRotate?.disableRotation();
    map.keyboard?.disableRotation();
    map.addControl(new lib.NavigationControl({ showCompass: false }), 'top-right');

    const lines = [];
    for (let at = 1; at < stops.length; at++) {
      lines.push({ type: 'Feature', properties: { ahead: !(stops[at - 1].chapter.photos.length && stops[at].chapter.photos.length) },
        geometry: { type: 'LineString', coordinates: [stops[at - 1].lngLat, stops[at].lngLat] } });
    }
    const dayLines = [...tracks].filter(([, list]) => list.length > 1).map(([day, list]) => ({ type: 'Feature', properties: { day }, geometry: { type: 'LineString', coordinates: list } }));
    const dayPoints = [...tracks].flatMap(([day, list]) => list.map(point => ({ type: 'Feature', properties: { day }, geometry: { type: 'Point', coordinates: point } })));
    let added = false;
    const draw = () => {
      if (added || !map.getStyle()) return;
      added = true;
      map.addSource('route', { type: 'geojson', data: { type: 'FeatureCollection', features: lines } });
      map.addSource('tracks', { type: 'geojson', data: { type: 'FeatureCollection', features: dayLines } });
      map.addSource('steps', { type: 'geojson', data: { type: 'FeatureCollection', features: dayPoints } });
      const layout = { 'line-cap': 'round', 'line-join': 'round' };
      map.addLayer({ id: 'route-ahead', type: 'line', source: 'route', filter: ['==', ['get', 'ahead'], true], layout, paint: { 'line-color': colour('label'), 'line-width': 2.2, 'line-dasharray': [0.1, 2.2] } });
      map.addLayer({ id: 'route-done', type: 'line', source: 'route', filter: ['==', ['get', 'ahead'], false], layout, paint: { 'line-color': colour('ink'), 'line-width': 2.4, 'line-opacity': 0.55 } });
      map.addLayer({ id: 'tracks', type: 'line', source: 'tracks', layout, paint: { 'line-color': colour('label'), 'line-width': 2 } });
      map.addLayer({ id: 'steps', type: 'circle', source: 'steps', paint: { 'circle-radius': 3, 'circle-color': colour('label'), 'circle-stroke-width': 1.5, 'circle-stroke-color': colour('ground-page') } });
      lit(current);
    };
    if (map.isStyleLoaded()) draw(); else { map.once('style.load', draw); map.once('load', draw); }
    const toChapter = at => document.getElementById(`chapter-${at}`)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
    const pins = new Map();
    for (const { chapter, at, lngLat } of stops) {
      const name = h('span', { class: 'pin-name' }, chapter.name);
      const element = chapter.photos.length
        ? h('button', { class: 'pin', type: 'button', 'aria-label': `${chapter.name}, ${counted(chapter.count)}`, onclick: () => toChapter(at) },
          prints(chapter.photos.slice(0, 3)), h('span', { class: 'count' }, grouped(chapter.count)), name)
        : h('span', { class: 'dot', role: 'img', 'aria-label': chapter.name }, name);
      pins.set(at, element);
      new lib.Marker({ element }).setLngLat(lngLat).addTo(map);
    }
    photosOnMap(lib, map, box);

    let current = null;

    let following = true;
    const follow = h('button', { class: 'chip follow', type: 'button', hidden: true, onclick: () => {
      following = true;
      follow.hidden = true;
      move(current);
    } }, S.tripFollow);
    box.append(follow);
    const byHand = () => {
      if (!following) return;
      following = false;
      follow.hidden = false;
    };
    for (const kind of ['dragstart', 'zoomstart']) map.on(kind, event => { if (event.originalEvent) byHand(); });
    box.addEventListener('handmoved', byHand);
    const lit = key => {
      if (!added) return;
      const [at, day] = key ? key.split('|') : [];
      const track = day && tracks.get(day);
      const others = ['!=', ['get', 'day'], day || ''];
      map.setPaintProperty('tracks', 'line-color', ['case', others, colour('label'), colour('ink')]);
      map.setPaintProperty('tracks', 'line-opacity', ['case', others, key ? 0.35 : 0.8, 1]);
      map.setPaintProperty('steps', 'circle-color', ['case', others, colour('label'), colour('ink')]);
      map.setPaintProperty('steps', 'circle-opacity', ['case', others, key ? 0.35 : 0.8, 1]);
      map.setPaintProperty('steps', 'circle-stroke-opacity', ['case', others, key ? 0.35 : 0.8, 1]);
    };
    const go = key => {
      if (key === current) return;
      current = key;
      box.classList.toggle('following', key != null);
      const [at, day] = key ? key.split('|') : [];
      for (const [stop, pin] of pins) pin.classList.toggle('lit', String(stop) === at);
      for (const row of side.querySelectorAll('.route li')) row.classList.toggle('lit', row.dataset.stop === at);
      side.querySelector('.route li.lit')?.scrollIntoView({ block: 'nearest' });
      lit(key);
      if (following) move(key);
    };
    const move = key => {
      const [at, day] = key ? key.split('|') : [];
      const track = day && tracks.get(day);
      const stop = stops.find(one => String(one.at) === at);
      const motion = { duration: matchMedia('(prefers-reduced-motion: reduce)').matches ? 0 : 900, essential: true };
      if (track?.length > 1) map.fitBounds(bounds(track), { padding: 64, maxZoom: 13, ...motion });
      else if (track?.length === 1 || stop) map.easeTo({ center: track?.[0] || stop.lngLat, zoom: Math.max(map.getZoom(), 10), ...motion });
      else if (!key) map.fitBounds(whole, { padding: 56, maxZoom: 9, ...motion });
    };
    if (!wide()) return;
    const reading = () => {
      const line = innerHeight * 0.4;
      let key = null;
      for (const part of document.querySelectorAll('section[data-stop]')) {
        const r = part.getBoundingClientRect();
        if (r.top <= line && r.bottom > line && part.dataset.stop !== '') key = `${part.dataset.stop}|${part.dataset.day || ''}`;
      }
      go(key);
    };
    let pending = false;
    addEventListener('scroll', () => { if (!pending) { pending = true; requestAnimationFrame(() => { pending = false; reading(); }); } }, { passive: true });
    reading();
  } catch (_) { side?.remove(); }
}

function photosOnMap(lib, map, box) {
  const placed = all.filter(photo => photo.at);
  if (!placed.length) return;
  let shown = [];
  const draw = () => {
    shown.forEach(marker => marker.remove());
    shown = [];
    const near = map.getZoom() >= 9;
    box.classList.toggle('near', near);
    if (!near) return;
    const cells = new Map();
    for (const photo of placed) {
      const at = map.project([photo.at[1], photo.at[0]]);
      const key = `${Math.floor(at.x / 64)}|${Math.floor(at.y / 64)}`;
      if (!cells.has(key)) cells.set(key, []);
      cells.get(key).push(photo);
    }
    for (const list of cells.values()) {
      const [lat, lon] = [list.reduce((sum, one) => sum + one.at[0], 0) / list.length, list.reduce((sum, one) => sum + one.at[1], 0) / list.length];
      const open = () => {
        if (list.length === 1 || map.getZoom() >= map.getMaxZoom() - 0.5) return loupe(list[0].n);
        box.dispatchEvent(new Event('handmoved'));
        const lats = list.map(one => one.at[0]), lons = list.map(one => one.at[1]);
        map.fitBounds([[Math.min(...lons), Math.min(...lats)], [Math.max(...lons), Math.max(...lats)]], { padding: 80, maxZoom: Math.min(map.getZoom() + 3, 14) });
      };
      const element = h('button', { class: 'pin photo-pin', type: 'button', 'aria-label': list.length > 1 ? counted(list.length) : S.tripLarge, onclick: open },
        prints(list.slice(0, 3)), list.length > 1 && h('span', { class: 'count' }, grouped(list.length)));
      shown.push(new lib.Marker({ element }).setLngLat([lon, lat]).addTo(map));
    }
  };
  map.on('moveend', draw);
  draw();
}

function tracksOf(trip) {
  const tracks = new Map();
  const add = day => { if (day.track?.length) tracks.set(day.day, day.track.map(([lat, lon]) => [lon, lat])); };
  for (const chapter of trip.chapters) (chapter.by_day || []).forEach(add);
  (trip.days || []).forEach(add);
  return tracks;
}

function loupe(n) {
  let at = Math.max(0, all.findIndex(photo => photo.n === n));
  const box = h('dialog', { class: 'loupe', 'aria-label': S.tripLarge });
  const stage = h('div', { class: 'stage' });
  const words = h('p', { class: 'words' });
  const where = h('div', { class: 'where caption' });
  const show = to => {
    at = (to + all.length) % all.length;
    const photo = all[at];
    const img = h('img', { alt: altOf(photo) });
    picturing(img, picture(photo.n, 2048));
    stage.replaceChildren(img);
    words.textContent = photo.caption || '';
    words.hidden = !photo.caption;
    where.textContent = `${at + 1} / ${all.length}`;
  };
  const step = by => all.length > 1 && h('button', { class: 'round step ' + (by < 0 ? 'back' : 'on'), type: 'button', 'aria-label': by < 0 ? S.proofPrevious : S.proofNext,
    onclick: () => show(at + by) }, icon(by < 0 ? 'back' : 'on'));
  box.append(stage, h('button', { class: 'round close', type: 'button', 'aria-label': S.close, onclick: () => box.close() }, icon('close')),
    step(-1), step(1), words, where);
  box.addEventListener('keydown', event => {
    if (event.key === 'ArrowLeft') show(at - 1);
    if (event.key === 'ArrowRight') show(at + 1);
  });

  const onPicture = (x, y) => {
    const img = stage.firstChild, frame = img.getBoundingClientRect();
    const k = img.naturalWidth ? Math.min(frame.width / img.naturalWidth, frame.height / img.naturalHeight) : 0;
    const [w, v] = k ? [img.naturalWidth * k, img.naturalHeight * k] : [frame.width, frame.height];
    const left = frame.left + (frame.width - w) / 2, top = frame.top + (frame.height - v) / 2;
    return x >= left && x <= left + w && y >= top && y <= top + v;
  };

  let from = null;
  stage.addEventListener('pointerdown', event => { from = [event.clientX, event.clientY]; });
  stage.addEventListener('pointerup', event => {
    if (!from) return;
    const [dx, dy] = [event.clientX - from[0], event.clientY - from[1]];
    from = null;
    if (Math.abs(dx) > 50 && Math.abs(dx) > 2 * Math.abs(dy)) return show(at + (dx < 0 ? 1 : -1));
    if (Math.abs(dx) < 8 && Math.abs(dy) < 8 && !onPicture(event.clientX, event.clientY)) box.close();
  });
  stage.addEventListener('pointercancel', () => { from = null; });
  box.addEventListener('close', () => { box.remove(); opener?.focus(); });
  document.body.append(box);
  box.showModal();
  show(at);
}

function closed() {
  document.title = S.tripClosed;
  main.className = 'closed';
  main.replaceChildren(h('img', { class: 'mark', src: '/icon.svg', alt: '' }), h('h1', {}, S.tripClosed));
}

async function asked(tries = 0) {
  const answer = await fetch(base).catch(() => null);
  if (answer?.status !== 429 || tries >= 8) return answer;
  await pause(1500 * (tries + 1));
  return asked(tries + 1);
}

async function askPassword(unlock, then) {

  const invite = await fetch(unlock).then(answer => answer.ok ? answer.json() : null).catch(() => null);
  const field = h('input', { type: 'password', name: 'password', required: true, autocomplete: 'current-password', 'aria-label': S.linkPassword, placeholder: S.linkPassword });
  const said = h('p', { class: 'caption', role: 'alert' });
  const form = h('form', { class: 'pass' }, field, h('button', { type: 'submit' }, S.linkOpen), said);
  form.addEventListener('submit', async event => {
    event.preventDefault();
    said.textContent = '';
    const answer = await fetch(unlock, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ password: field.value }) }).catch(() => null);
    if (answer?.ok) return then();
    said.textContent = answer?.status === 429 ? S.linkWait : S.linkWrong;
    field.select();
  });
  document.title = invite?.title || S.linkAsks;
  main.className = 'closed invite';
  main.replaceChildren(h('img', { class: 'mark', src: '/icon.svg', alt: '' }),
    invite ? h('p', { class: 'invited' }, phrase('tripInvite', { by: invite.by })) : null,
    h('h1', {}, invite?.title || S.linkAsks),
    h('p', { class: 'caption' }, invite ? phrase('linkAsksOf', { by: invite.by }) : ''), form);
  field.focus();
}

async function start() {
  const answer = await asked();
  if (answer?.status === 401) return askPassword(`${base}/pass`, () => { main.className = ''; start(); });
  let trip = null;
  try { trip = answer?.ok ? await answer.json() : null; } catch (_) { trip = null; }
  if (!trip || !Array.isArray(trip.chapters)) return closed();
  document.title = trip.name;
  try { render(trip); } catch (_) { closed(); }
}
start();
