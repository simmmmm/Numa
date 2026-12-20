'use strict';

const startPage = () => state.me?.start === 'photos' ? '/' : '/today';

const prints = ids => {
  const shown = ids.slice(0, 3);
  return h('div', { class: `stack folder mosaic-${shown.length}` }, h('div', { class: 'print' },
    shown.map(id => h('img', { src: thumb(id, 256), loading: 'lazy', alt: '' }))));
};
const openIds = (ids, at) => openFrame({ photos: ids.map(id => ({ id })) }, at);

function cameAgo(at) {
  const days = Math.floor((Date.now() / 1000 - at) / 86400);
  return days < 1 ? S.cameToday : days < 2 ? S.cameYesterday : phrase('cameDays', { n: days });
}

async function today(main, params) {
  state.sections = [];
  const day = params.get('day');
  const night = api('background', { quiet: true }).then(activity => activity.night, () => null);
  const safe = api('safe', { quiet: true }).catch(() => null);

  const trip = tripsOn() ? api('today/trip?day=' + localDay(), { quiet: true }).catch(() => null) : null;
  let found;
  try { found = await api('today' + (day ? '?day=' + encodeURIComponent(day) : '')); } catch (error) {
    return main.append(empty(S.today, error.message, true));
  }
  const [report, home, under] = await Promise.all([night, safe, trip]);
  if (!main.isConnected) return;

  const said = home && (home.attention[0]?.text || (home.devices.length > 0 && S.allHomeLine));
  const pill = said && h('a', { class: 'safe-pill', href: '#/safe' },
    h('i', { class: 'dot' + (home.attention.length ? ' attention' : '') }), said);

  const heading = (label, aside) => h('div', { class: 'head' }, h('h2', {}, label), aside && h('span', { class: 'caption' }, aside));
  const shelf = items => h('div', { class: 'places' }, items);

  const years = found.on_this_day.length > 0 && h('section', { class: 'today-part' },
    heading(S.onThisDay, S.picksFirst),
    shelf(found.on_this_day.map(year => h('button', { class: 'place', onclick: () => openIds(year.ids, 0) }, prints(year.ids),
      h('div', {}, h('div', { class: 'name' }, phrase(year.ago === 1 ? 'yearAgo' : 'yearsAgo', { n: year.ago })),
        h('div', { class: 'caption' }, `${year.name ? libraryName(year) : librariesCounted(year.libraries)} · ${counted(year.count)}`))))));

  const arrived = found.arrived.length > 0 && h('section', { class: 'today-part' },
    heading(S.justArrived),
    found.arrived.map(group => h('div', { class: 'arrival' },
      h('div', { class: 'head' }, h('span', { class: 'name' }, libraryName(group)), h('span', { class: 'caption' }, `${counted(group.count)} · ${cameAgo(group.at)}`),
        h('button', { class: 'chip', onclick: () => go('/', { library: group.library }) }, S.open)),
      h('div', { class: 'strip' }, group.ids.map((id, at) => h('button', { 'aria-label': phrase('stripPhoto', { library: libraryName(group), n: at + 1, of: group.ids.length }), onclick: () => openIds(group.ids, at) },
        h('img', { src: thumb(id, 256), loading: 'lazy', alt: '' }), group.films?.includes(id) && firstFrame({ id })))))));

  const { tidy, faces, folders } = found.waiting;
  const wait = (n, one, more, caption, label, to) => n > 0 && h('div', { class: 'wait' },
    h('div', { class: 'what' }, h('span', { class: 'name' }, `${grouped(n)} ${n === 1 ? one : more}`), h('span', { class: 'caption' }, caption)),
    h('button', { class: 'chip', onclick: () => go(to) }, label));
  const waits = [
    wait(tidy, S.setToChoose, S.setsToChoose, S.tidyUp, S.choose, '/tidy'),
    wait(faces, S.faceToName, S.facesToName, S.peopleNotNamed, S.name, '/people'),
    wait(folders, S.newFolderIn, S.newFoldersIn, S.librariesNotIn, S.takeIn, '/libraries'),
  ].filter(Boolean);
  const waiting = waits.length > 0 && h('section', { class: 'today-part waiting' }, heading(S.waitingForYou), waits);

  const lastLines = report && h('section', { class: 'today-part' },
    lastNight({ ...report, done: report.done.slice(0, 3), needs: [] }), h('a', { class: 'caption', href: '#/activity' }, S.activity));

  const libraries = found.libraries.length > 0 && h('section', { class: 'today-part' },
    heading(S.yourLibraries),
    shelf(found.libraries.map(library => h('button', { class: 'place', onclick: () => go('/', { library: library.library }) }, prints(library.ids),
      h('div', {}, h('div', { class: 'name' }, libraryName(library)), h('div', { class: 'caption' }, counted(library.count)))))));

  const parts = [years, arrived, waiting, libraries, lastLines].filter(Boolean);
  if (!under && (!found.photos || !parts.length)) return main.append(empty(S.today, S.todayEmpty));
  const date = new Date(found.date + 'T12:00:00Z').toLocaleDateString(S.locale, { weekday: 'long', day: 'numeric', month: 'long', timeZone: 'UTC' });

  const top = under
    ? [todayHero([], date, pill), h('div', { class: 'today-column' }, tripToday(under)), todayHero(found.heroes)]
    : todayHero(found.heroes, date, pill);
  main.append(h('div', { class: 'today' }, top, h('div', { class: 'today-column' }, parts)));
}

function todayHero(heroes, date, pill) {
  const head = date && h('div', { class: 'today-head' }, h('h1', {}, S.today), h('span', { class: 'caption' }, date), pill);
  if (!heroes.length) return head && h('div', { class: 'today-plain' }, head);
  let turn = 0;
  const image = h('img', { alt: '' });
  const from = h('h2', { class: 'title' });
  const when = h('p', { class: 'when' });
  const show = () => {
    const hero = heroes[turn];
    image.src = versioned(`/api/v1/photos/${hero.id}/preview`, hero.id);
    image.alt = phrase('photoOfDayFrom', { from: hero.name ? libraryName(hero) : S.today });
    from.textContent = hero.name ? libraryName(hero) : S.photoOfDay;
    when.textContent = new Date(hero.date + 'T12:00:00Z').toLocaleDateString(S.locale, { day: 'numeric', month: 'long', year: 'numeric', timeZone: 'UTC' });
  };
  show();
  return h('section', { class: head ? 'today-hero' : 'today-hero under-trip', 'aria-label': S.photoOfDay }, image, h('div', { class: 'scrim' }), head,
    h('div', { class: 'foot' },
      h('div', { class: 'say' }, h('span', { class: 'section-label' }, S.photoOfDay), from, when),
      h('div', { class: 'acts' },
        h('button', { class: 'primary', onclick: () => openIds(heroes.map(hero => hero.id), turn) }, S.open),
        heroes.length > 1 && h('button', { class: 'chip', onclick: () => { turn = (turn + 1) % heroes.length; show(); } }, S.nextOne))));
}

const localDay = () => Math.floor((Date.now() / 1000 - new Date().getTimezoneOffset() * 60) / 86400);
const dayDate = number => new Date(number * 86400000);

function routeSketch(route) {
  const points = route.map(stop => stop.at);
  if (!points.length) return null;
  const lats = points.map(at => at[0]), lons = points.map(at => at[1]);
  const [south, north, west, east] = [Math.min(...lats), Math.max(...lats), Math.min(...lons), Math.max(...lons)];

  const scale = Math.min(430 / ((east - west) || 1e-6), 156 / ((north - south) || 1e-6));
  const xy = ([lat, lon]) => [255 + (lon - (west + east) / 2) * scale, 102 - (lat - (south + north) / 2) * scale];
  const svg = (tag, attributes) => { const node = document.createElementNS('http://www.w3.org/2000/svg', tag); for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value); return node; };
  const sketch = svg('svg', { viewBox: '0 0 510 300', class: 'trip-today-route', 'aria-hidden': 'true' });
  for (let at = 1; at < route.length; at++) {
    const [[x1, y1], [x2, y2]] = [xy(route[at - 1].at), xy(route[at].at)];
    const done = route[at - 1].been && route[at].been;
    sketch.append(svg('line', { x1, y1, x2, y2, class: done ? 'done' : 'ahead' }));
  }
  route.forEach(stop => { const [x, y] = xy(stop.at); sketch.append(svg('circle', { cx: x, cy: y, r: stop.here ? 7 : 4, class: stop.here ? 'here' : 'stop' })); });
  return sketch;
}

function tripToday(trip) {
  const open = () => go('/', { album: trip.key, at: trip.today });
  const where = [phrase('dayOfTrip', { n: trip.day, m: trip.of }), trip.here, trip.here && S.hereNow].filter(Boolean).join(' · ');
  const nextDay = trip.next && dayDate(trip.next.day).toLocaleDateString(S.locale, { weekday: 'short', day: 'numeric', month: 'short', timeZone: 'UTC' });
  const next = trip.next && phrase('nextPlace', { place: trip.next.name, day: nextDay });

  const figures = [trip.places[1] > 0 && phrase('placesBeen', { n: trip.places[0], m: trip.places[1] }), trip.km > 0 && phrase('km', { n: grouped(trip.km) }), counted(trip.count), next].filter(Boolean).join(' · ');
  const cover = h('button', { type: 'button', class: 'trip-today-cover', 'aria-label': S.openTrip, onclick: open },
    trip.places[1] > 0 || !trip.photos.length ? routeSketch(trip.route) : h('img', { src: thumb(trip.photos[trip.photos.length - 1].id, 1024), alt: '' }),
    h('div', { class: 'scrim' }, h('p', { class: 'caption' }, where), h('p', { class: 'name' }, trip.name), h('p', { class: 'caption' }, figures)));
  const ids = trip.photos.map(photo => photo.id);
  const initial = who => who ? who.trim()[0].toUpperCase() : '';
  const by = {};
  trip.photos.forEach(photo => { if (photo.whose) by[photo.whose] = (by[photo.whose] || 0) + 1; });
  const whose = Object.keys(by).length > 1 ? Object.entries(by).map(([who, n]) => `${who} ${n}`).join(' · ') : '';
  const row = trip.photos.length
    ? h('div', { class: 'trip-today-row' }, trip.photos.map((photo, at) => h('button', { type: 'button', class: 'tile', 'aria-label': photo.whose ? phrase('takenByName', { name: photo.whose }) : phrase('stripPhoto', { library: trip.name, n: at + 1, of: ids.length }), onclick: () => openIds(ids, at) },
      h('img', { src: thumb(photo.id, 256), loading: 'lazy', alt: '', onload: event => event.target.classList.add('in') }), photo.whose && h('span', { class: 'who', 'aria-hidden': 'true' }, initial(photo.whose)))))
    : h('p', { class: 'caption' }, S.noPhotosToday);

  let base = trip.report;
  const view = { key: trip.key, page: { may_change: trip.writes, text_limit: trip.text_limit, text_full: trip.text_full }, keeps: new Set() };
  const weekday = dayDate(trip.today).toLocaleDateString(S.locale, { weekday: 'long', timeZone: 'UTC' });
  const words = textField(view, {
    spans: trip.spans, placeholder: phrase('writeAboutDay', { day: weekday }), label: S.dayReport,
    keep: async text => { const kept = await api(`albums/${encodeURIComponent(trip.key)}/days/${trip.today}`, { method: 'PUT', body: JSON.stringify({ chapter: trip.chapter, text, base }) }); base = kept.text; return kept; },
  });

  return h('section', { class: 'today-part trip-today' }, cover,
    h('div', { class: 'trip-today-day' },
      h('div', { class: 'head' }, h('span', { class: 'section-label' }, phrase('todayPhotos', { n: counted(trip.photos.length) })), whose && h('span', { class: 'caption' }, whose)),
      row,
      words && h('span', { class: 'section-label' }, phrase('writeAboutDay', { day: weekday })),
      words));
}
