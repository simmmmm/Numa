'use strict';

const picked = { ids: new Set(), anchor: null, mode: false };
const libraryOf = id => Math.floor(id / 2 ** 32);

function pick(event, id) {

  if (event.currentTarget?.dataset.held) { delete event.currentTarget.dataset.held; return true; }

  if (picked.swallow) return true;
  const choosing = picked.mode || picked.ids.size > 0 || event.shiftKey || event.ctrlKey || event.metaKey || event.target.closest?.('.check');
  if (!choosing) return false;
  const order = state.sections.flatMap(section => section.photos || []).map(photo => photo.id);
  if (event.shiftKey && picked.anchor != null && order.includes(picked.anchor)) {
    const [a, b] = [order.indexOf(picked.anchor), order.indexOf(id)].sort((x, y) => x - y);
    order.slice(a, b + 1).forEach(one => picked.ids.add(one));

    getSelection()?.removeAllRanges();
  } else {
    if (picked.ids.has(id)) picked.ids.delete(id); else picked.ids.add(id);
    picked.anchor = id;
  }
  paintPicked();
  return true;
}

function holdToChoose(el, id) {
  let timer = null, from = null, touch = false;
  const cancel = () => { clearTimeout(timer); timer = null; };
  el.addEventListener('pointerdown', event => {
    touch = event.pointerType !== 'mouse';
    if (!touch) return;
    from = { x: event.clientX, y: event.clientY };
    timer = setTimeout(() => {
      timer = null;
      el.dataset.held = '1';
      picked.ids.add(id);
      picked.anchor = id;
      paintPicked();
      navigator.vibrate?.(10);
    }, 450);
  });
  el.addEventListener('pointermove', event => { if (timer && Math.hypot(event.clientX - from.x, event.clientY - from.y) > 10) cancel(); });
  el.addEventListener('pointerup', cancel);
  el.addEventListener('pointercancel', cancel);
  el.addEventListener('contextmenu', event => touch ? event.preventDefault() : chosenMenu(event, el, id));
  return el;
}

document.addEventListener('pointerdown', down => {
  if (down.pointerType !== 'mouse' || down.button !== 0 || state.viewer || !down.target.closest?.('main .month, main > .grid')) return;
  const page = event => ({ x: event.clientX + scrollX, y: event.clientY + scrollY });
  const from = page(down);
  const kept = down.ctrlKey || down.metaKey || down.shiftKey ? new Set(picked.ids) : new Set();
  let box = null, last = down, frame = 0;
  const cover = () => {
    const to = page(last);
    const [left, right, top, bottom] = [Math.min(from.x, to.x), Math.max(from.x, to.x), Math.min(from.y, to.y), Math.max(from.y, to.y)];
    Object.assign(box.style, { left: left - scrollX + 'px', top: top - scrollY + 'px', width: right - left + 'px', height: bottom - top + 'px' });
    picked.ids = new Set(kept);
    for (const tile of document.querySelectorAll('main .tile[data-id]')) {
      const r = tile.getBoundingClientRect();
      const inside = r.right + scrollX > left && r.left + scrollX < right && r.bottom + scrollY > top && r.top + scrollY < bottom;
      if (inside) picked.ids.add(Number(tile.dataset.id));
      tile.classList.toggle('picked', picked.ids.has(Number(tile.dataset.id)));
    }
  };
  const along = () => {
    const edge = last.clientY < 100 ? -1 : last.clientY > innerHeight - 60 ? 1 : 0;
    if (edge) { scrollBy(0, edge * 16); cover(); }
    frame = requestAnimationFrame(along);
  };
  const move = event => {
    last = event;
    if (!box) {
      if (Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 6) return;
      box = h('div', { class: 'marquee' });
      document.body.append(box);
      document.body.classList.add('dragging', 'picking');
      frame = requestAnimationFrame(along);
    }
    cover();
  };
  const up = () => {
    removeEventListener('pointermove', move);
    removeEventListener('pointerup', up);
    if (!box) return;
    cancelAnimationFrame(frame);
    box.remove();
    document.body.classList.remove('dragging');
    picked.swallow = true;
    setTimeout(() => { picked.swallow = false; });
    paintPicked();
  };
  addEventListener('pointermove', move);
  addEventListener('pointerup', up);
});

document.addEventListener('dragstart', event => { if (event.target.closest?.('main .tile') && !event.target.closest('.album-page')) event.preventDefault(); });

const COPY_EDGES = [4096, 2048, 1080];
let copyEdge = COPY_EDGES[0];
const keepCopyEdge = edge => { try { localStorage.setItem('numa-copy-edge', edge); } catch (_) {  } };
try { copyEdge = COPY_EDGES.find(edge => edge === Number(localStorage.getItem('numa-copy-edge'))) || copyEdge; } catch (_) {  }

function adoptCopyEdge(me) {
  if (!COPY_EDGES.includes(me?.copy_edge)) return;
  copyEdge = me.copy_edge;
  keepCopyEdge(copyEdge);
}
const COPY_KEY = /Mac|iPhone|iPad/.test(navigator.userAgent) ? '⌘C' : 'Ctrl+C';
const copyTip = () => phrase('copyTip', { edge: copyEdge, key: COPY_KEY });
const photoOf = id => state.sections.flatMap(section => section.photos || []).find(photo => photo.id === id);

let lastCopied = null;

const copyItems = photo => COPY_EDGES.map(edge => h('button', { class: edge === copyEdge ? 'chosen' : null, role: 'menuitemradio', 'aria-checked': String(edge === copyEdge),
  title: edge === copyEdge ? COPY_KEY : null, onclick: () => {
    copyEdge = edge;
    keepCopyEdge(edge);
    if (state.viewer?.copyButton) state.viewer.copyButton.title = copyTip();
    copyPhoto(photo, state.viewer?.copyButton);
    if (state.me) state.me.copy_edge = edge;
    api('me', { method: 'PUT', body: JSON.stringify({ copy_edge: edge }), quiet: true }).catch(() => {});
  } }, phrase('copyEdge', { edge })));

const copyRow = photo => {
  const sizes = h('button', { class: 'sizes', 'aria-haspopup': 'menu', 'aria-label': S.copySize, title: S.copySize, onclick: click => {
    click.stopPropagation();
    const at = click.currentTarget.getBoundingClientRect();
    menuAt(at.right, at.top, copyItems(photo));
  } }, '\u203A');
  const words = h('button', { onclick: () => copyPhoto(photo, state.viewer?.copyButton),
    onkeydown: event => { if (event.key === 'ArrowRight') { event.preventDefault(); event.stopPropagation(); sizes.click(); } } }, phrase('copyAt', { edge: copyEdge }));
  return h('div', { class: 'copy-split' }, words, sizes);
};

async function copyPhoto(photo, button) {
  if (!photo || photo.video || copyPhoto.busy) return;
  copyPhoto.busy = true;
  button?.setAttribute('aria-busy', 'true');
  waiting(true, 1);
  const url = `/api/v1/photos/${photo.id}/jpeg?edge=${copyEdge}`;
  const key = versioned(url, photo.id);
  const jpeg = lastCopied?.key === key ? Promise.resolve(lastCopied.blob) : fetch(url)
    .then(answer => { if (!answer.ok) throw new Error(answer.status); return answer.blob(); })
    .then(blob => { lastCopied = { key, blob }; return blob; });
  const bitmap = jpeg.then(blob => createImageBitmap(blob));
  const size = async () => { const { width, height } = await bitmap; return `${width} × ${height}`; };
  try {
    if (window.ClipboardItem && navigator.clipboard?.write) {
      const png = bitmap.then(picture => {
        const canvas = h('canvas', { width: picture.width, height: picture.height });
        canvas.getContext('2d').drawImage(picture, 0, 0);
        return new Promise((done, failed) => canvas.toBlob(blob => blob ? done(blob) : failed(new Error('png')), 'image/png'));
      });
      await navigator.clipboard.write([new ClipboardItem({ 'image/png': png })]);
      toast(phrase('photoCopied', { size: await size() }));
    } else toast(await copyAsPage(await jpeg) ? phrase('copiedForMail', { size: await size() }) : S.copyAgain);
  } catch (_) {
    toast(S.copyFailed);
  } finally {
    copyPhoto.busy = false;
    button?.removeAttribute('aria-busy');
    waiting(true, -1);
  }
}

async function copyAsPage(blob) {
  const data = await new Promise((done, failed) => {
    const reader = new FileReader();
    reader.onload = () => done(reader.result);
    reader.onerror = failed;
    reader.readAsDataURL(blob);
  });
  const put = event => { event.preventDefault(); event.clipboardData.setData('text/html', `<img src="${data}" alt="">`); };
  document.addEventListener('copy', put);
  const copied = document.execCommand('copy');
  document.removeEventListener('copy', put);
  return copied;
}

document.addEventListener('keydown', event => {
  if (event.key.toLowerCase() !== 'c' || !(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
  if (event.target.closest?.('input, select, textarea, [contenteditable]') || !getSelection().isCollapsed || document.querySelector('dialog[open]')) return;
  const viewer = state.viewer;
  const photo = viewer ? viewer.photo : picked.ids.size === 1 && photoOf([...picked.ids][0]);
  if (!photo || photo.video) return;
  event.preventDefault();
  copyPhoto(photo, viewer?.copyButton);
});

function unpick() {
  picked.ids.clear();
  picked.anchor = null;
  picked.mode = false;
  paintPicked();
}

function paintPicked() {
  for (const tile of document.querySelectorAll('.tile[data-id]')) tile.classList.toggle('picked', picked.ids.has(Number(tile.dataset.id)));
  document.body.classList.toggle('picking', picked.mode || picked.ids.size > 0);
  document.querySelectorAll('.select-toggle').forEach(chip => chip.classList.toggle('chosen', picked.mode));
  document.querySelectorAll('.select-all').forEach(chip => { chip.hidden = !(picked.mode || picked.ids.size); });
  selectionBar();
}

async function selectAll() {
  await Promise.allSettled(state.sections.map(section => section.load?.()));
  state.sections.flatMap(section => section.photos || []).forEach(photo => picked.ids.add(photo.id));
  paintPicked();
}

function selectToggle() {
  const all = h('button', { class: 'chip select-all', hidden: !(picked.mode || picked.ids.size), onclick: selectAll }, S.selectAll);
  return h('span', { class: 'select-chips' }, all, h('button', { class: 'chip select-toggle' + (picked.mode ? ' chosen' : ''), onclick: () => {
    if (picked.mode) unpick(); else { picked.mode = true; paintPicked(); }
  } }, S.select));
}

async function mayManage(ids) {
  if (state.me.admin) return true;
  const mine = (await libraries().catch(() => [])).filter(library => library.mine || (state.me.manage && library.level === 'edit')).map(library => library.id);
  return [...ids].every(id => mine.includes(libraryOf(id)));
}

async function mayEdit(ids) {
  if (state.me.admin) return true;
  const edits = (await libraries().catch(() => [])).filter(library => library.level === 'edit').map(library => library.id);
  return [...ids].every(id => edits.includes(libraryOf(id)));
}

function chosenActions(ids, manage, own = {}) {
  const n = ids.length;
  const send = async (path, body, after) => {
    try { const answer = await api(path, { method: 'POST', body: JSON.stringify({ ids, ...body }) }); after?.(answer); } catch (error) { toast(error.message); }
  };
  const refresh = () => { unpick(); state.libraries = null; refreshAround(ids); };
  const marks = body => send('photos/marks', body, () => {
    for (const section of state.sections) section.photos?.filter(photo => ids.includes(photo.id)).forEach(photo => { if ('rating' in body) photo.rating = body.rating; if ('label' in body) photo.label = body.label; });
    remark(ids);
    toast(phrase('saidCount', { said: markSaid(body), photos: counted(n) }));
  });

  const flag = which => {
    const listed = new Map(state.sections.flatMap(section => section.photos || []).map(photo => [photo.id, photo]));
    const had = ids.map(id => listed.get(id)?.flag);
    const now = which !== 'none' && had.some(one => one !== which) ? which : 'none';
    send('photos/marks', { flag: now }, () => {
      ids.forEach(id => { const photo = listed.get(id); if (photo) photo.flag = now; });
      remark(ids);
      toast(phrase('saidCount', { said: markSaid({ flag: now }), photos: counted(n) }), had.every(Boolean) && { label: S.undo, run: () => putFlagsBack(ids, had) });
    });
  };
  const item = (label, onclick, title) => h('button', { onclick, title }, label);

  const erase = own.erase || (async () => {
    if (!await ask(phrase('trashQN', { photos: counted(n) }), S.trashTextN, n === 1 ? S.moveToTrash : phrase('moveN', { n: grouped(n) }))) return;
    const before = await trashIds();
    send('photos/delete', {}, async answer => { toast(phrase('movedN', { photos: counted(answer.trashed) }), await trashed(before)); refresh(); });
  });

  const raws = ids.filter(id => state.sections.some(section => section.photos?.some(photo => photo.id === id && photo.raw)));
  const keepJpegs = async () => {
    const m = raws.length;
    if (!await ask(m === 1 ? S.keepRawQ : phrase('keepRawsQ', { n: grouped(m) }),
      S.keepText,
      m === 1 ? S.deleteRaw : S.deleteRaws)) return;
    send('photos/keep-jpeg', { ids: raws }, answer => {
      unpick();
      if (state.viewer) leaveViewer();
      toast(phrase(answer.raws === 1 ? 'keepingOne' : 'keepingMany', { n: grouped(answer.raws) }));
      waitKept(raws);
    });
  };
  return {
    erase: manage ? erase : null,
    rate: stars => marks({ rating: stars }),
    label: label => marks({ label }),
    flag,
    album: () => item(S.albumEll, () => albumDialog(ids)),
    chapter: () => chapterItems(ids),

    trip: () => tripsOn() && item(S.makeTripFromEll, () => makeTripDialog({ ids })),

    downloads: () => downloadItems(own.edit !== false && `/api/v1/photos/zip?ids=${ids.join(',')}`, `/api/v1/photos/zip?ids=${ids.join(',')}&as=jpeg`).filter(Boolean),

    marks: () => {
      const listed = new Map(state.sections.flatMap(section => section.photos || []).map(photo => [photo.id, photo]));
      const all = key => { const values = new Set(ids.map(id => listed.get(id)?.[key])); return values.size === 1 ? [...values][0] : undefined; };
      const [rating, flagged, label] = [all('rating') || 0, all('flag'), all('label')];
      const mark = (on, child, props) => h('button', { ...props, class: [props.class, on && 'set'].filter(Boolean).join(' ') || null, 'aria-pressed': String(on) }, child);
      return [
        h('div', { class: 'mark-row', role: 'group', 'aria-label': S.starsLabel }, [1, 2, 3, 4, 5].map(stars =>
          mark(stars <= rating, icon('star'), { title: `${starsOf(stars)} (${stars})`, onclick: () => marks({ rating: stars === rating ? 0 : stars }) }))),
        h('div', { class: 'mark-row', role: 'group', 'aria-label': S.flagLabel }, [['pick', 'flag', 'P'], ['reject', 'close', 'X'], ['none', 'minus', 'U']].map(([which, symbol, key]) =>
          mark(which !== 'none' && flagged === which, icon(symbol), { class: which, title: `${which === 'none' ? S.clearFlag : FLAGS[which]} (${key})`, onclick: () => flag(which) }))),
        h('div', { class: 'mark-row', role: 'group', 'aria-label': S.colourLabel }, LABELS.map((each, at) =>
          mark(label === each, labelDot(each), { title: `${S.labels[each]} (${at + 6})`, onclick: () => marks({ label: label === each ? 'none' : each }) }))),
      ];
    },

    mark: () => [
      item(`${FLAGS.pick} (P)`, () => flag('pick')),
      item(`${FLAGS.reject} (X)`, () => flag('reject')),
      item(`${S.clearFlag} (U)`, () => flag('none')),
      h('div', { class: 'rule' }),
      ...LABELS.map((each, at) => item(`${S.labels[each]} (${at + 6})`, () => marks({ label: each }))),
      item(S.labels.none, () => marks({ label: 'none' })),
      h('div', { class: 'rule' }),
      item(`${S.noRating} (0)`, () => marks({ rating: 0 })),
    ],

    organise: () => [
      item(S.albumEll, () => albumDialog(ids)), chapterItems(ids), tripsOn() && item(S.makeTripFromEll, () => makeTripDialog({ ids })),

      ids.length === 1 && typeof coverItem === 'function' && coverItem(ids[0]),
      h('div', { class: 'rule' }),
      manage && item(S.moveToLibraryEll, () => moveDialog(ids, refresh)),
      own.edit !== false && item(S.adjustTimeEll, () => timeDialog(ids)),
      h('div', { class: 'rule' }),
      item(S.takenBy, () => byDialog(ids)),
      proofsOn() && item(S.shareProofsEll, () => shareDialog({ ids })),
      manage && item(S.removeFromLibraryEll, async () => {
        if (await ask(phrase('removeQ', { photos: counted(n) }), S.removeText, S.removeFromLibrary))
          send('photos/remove', {}, refresh);
      }),
      manage && raws.length > 0 && item(raws.length === 1 ? S.deleteRawEll : S.deleteRawsEll, keepJpegs, S.keepJpegTip),
    ].flat().filter(Boolean),
    more: () => [
      item(S.takenBy, () => byDialog(ids)),

      own.edit !== false && item(S.adjustTimeEll, () => timeDialog(ids)),
      proofsOn() && item(S.shareProofsEll, () => shareDialog({ ids })),
      manage && h('div', { class: 'rule' }),
      manage && item(S.moveToLibraryEll, () => moveDialog(ids, refresh)),
      manage && item(S.removeFromLibraryEll, async () => {
        if (await ask(phrase('removeQ', { photos: counted(n) }), S.removeText, S.removeFromLibrary))
          send('photos/remove', {}, refresh);
      }),
      manage && item(S.moveToTrashEll, erase, phrase('moveTip', { key: DELETE_KEY })),
      manage && raws.length > 0 && item(raws.length === 1 ? S.deleteRawEll : S.deleteRawsEll, keepJpegs, S.keepJpegTip),
    ].filter(Boolean),
  };
}

async function putFlagsBack(ids, had) {
  try {
    for (const value of new Set(had)) await api('photos/marks', { method: 'POST', body: JSON.stringify({ ids: ids.filter((_, at) => had[at] === value), flag: value }) });
  } catch (error) { return toast(error.message); }
  const back = new Map(ids.map((id, at) => [id, had[at]]));
  for (const section of state.sections) section.photos?.forEach(photo => { if (back.has(photo.id)) photo.flag = back.get(photo.id); });
  remark(ids);
  toast(S.flagsBack);
}

async function waitKept(ids) {
  for (;;) {
    await new Promise(done => setTimeout(done, 3000));
    const { left } = await api('photos/keep-jpeg', { quiet: true }).catch(() => ({ left: 0 }));
    if (!left) break;
  }
  state.libraries = null;
  await refreshAround(ids);
  toast(phrase('keptAs', { photos: counted(ids.length) }));
}

async function selectionBar() {
  document.querySelector('.selection')?.remove();
  picked.erase = null;
  if (!picked.ids.size && !picked.mode) return;
  const ids = [...picked.ids];
  const n = ids.length;
  const bar = h('div', { class: 'selection', role: 'toolbar', 'aria-label': S.chosenPhotos });
  document.body.append(bar);
  const close = h('button', { class: 'round small', 'aria-label': S.clearChoice, title: S.clearTip, onclick: unpick }, icon('close'));
  if (!n) {
    bar.append(close, h('span', { class: 'count' }, S.choosePhotos));
    return;
  }
  const [manage, edit] = await Promise.all([mayManage(ids), mayEdit(ids)]);
  if (!bar.isConnected) return;
  const actions = chosenActions(ids, manage, { edit });
  picked.erase = actions.erase;
  const menu = (label, items) => h('button', { class: 'chip quiet', 'aria-haspopup': 'menu', onclick: event => {
    event.stopPropagation();
    menuOver(event.currentTarget, items());
  } }, label);
  bar.append(close, h('span', { class: 'count' }, phrase('chosenN', { n: grouped(n) })),
    actions.marks()[0],

    menu(S.mark, () => matchMedia('(max-width: 560px)').matches ? [...[5, 4, 3, 2, 1].map(stars => h('button', { onclick: () => actions.rate(stars) }, `${starsOf(stars)} (${stars})`)), h('div', { class: 'rule' }), ...actions.mark()] : actions.mark()),
    menu(S.organise, actions.organise),
    actions.erase && h('button', { class: 'round small', 'aria-label': S.moveToTrashEll, title: phrase('moveTip', { key: DELETE_KEY }), onclick: actions.erase }, icon('trash')),
    h('button', { class: 'chip add', 'aria-haspopup': 'menu', title: S.downloadTip, onclick: event => {
      event.stopPropagation();
      menuOver(event.currentTarget, actions.downloads());
    } }, phrase('downloadN', { n: grouped(n) })));
}

async function chosenMenu(event, tile, id) {
  event.preventDefault();
  if (!picked.ids.has(id)) {
    picked.ids.clear();
    picked.ids.add(id);
    picked.anchor = id;
    paintPicked();
  }
  const ids = [...picked.ids];
  const actions = chosenActions(ids, await mayManage(ids));
  menuAt(event.clientX, event.clientY, [
    ids.length === 1 ? h('button', { onclick: () => { unpick(); tile.click(); } }, S.open) : h('div', { class: 'section-label' }, phrase('chosenN', { n: grouped(ids.length) })),

    h('div', { class: 'rule' }), actions.marks(),

    ids.length === 1 && photoOf(id) && !photoOf(id).video && [h('div', { class: 'rule' }), copyRow(photoOf(id))],
    h('div', { class: 'rule' }), ...actions.organise(),
    h('div', { class: 'rule' }), h('div', { class: 'section-label' }, S.download), ...actions.downloads(),
    actions.erase && [h('div', { class: 'rule' }), h('button', { onclick: actions.erase, title: phrase('moveTip', { key: DELETE_KEY }) }, S.moveToTrashEll)],
  ]);
}

async function refreshAround(ids) {
  const touched = state.sections.filter(section => section.el && section.photos?.some(photo => ids.includes(photo.id)));
  if (!touched.length) {

    const viewer = state.viewer;
    if (!viewer) return render();
    viewer.stale = true;
    for (const section of viewer.sections) section.photos = section.photos?.filter(photo => !ids.includes(photo.id));
    return keepShown(viewer);
  }
  await Promise.allSettled(touched.map(section => { section.loading = null; return section.load(); }));
  const count = document.querySelector('main .count');
  if (count) count.textContent = counted(state.sections.reduce((sum, section) => sum + section.count, 0));
  if (state.viewer) await keepShown(state.viewer);
}

document.addEventListener('keydown', event => {
  if (state.viewer || event.target.closest?.('input, select, textarea, [contenteditable]') || document.querySelector('dialog[open]')) return;
  if (event.key === 'Escape' && openMenu) closeMenu();
  else if (event.key === 'Escape' && (shelved.ids.size || shelved.mode)) unshelve();
  else if (event.key === 'Escape' && (picked.ids.size || picked.mode)) unpick();
  else if ((event.key === 'Delete' || event.key === 'Backspace') && picked.ids.size && picked.erase) picked.erase();
  else if (event.key === 'a' && (event.ctrlKey || event.metaKey) && state.sections.length) {
    event.preventDefault();
    selectAll();
  }

  else if (picked.ids.size && !event.ctrlKey && !event.metaKey && !event.altKey) {
    const key = event.key.toLowerCase();
    const flag = { p: 'pick', x: 'reject', u: 'none' }[key];
    if (!flag && !/^[0-9]$/.test(key)) return;
    event.preventDefault();
    const ids = [...picked.ids];
    mayManage(ids).then(manage => {
      const actions = chosenActions(ids, manage);
      if (flag) actions.flag(flag); else if (key >= '6') actions.label(LABELS[Number(key) - 6]); else actions.rate(Number(key));
    });
  }
});

window.addEventListener('hashchange', () => { if (route().path !== '/') unpick(); unshelve(); });

function toast(text, action) {
  clearTimeout(toasts.timer);
  const el = h('div', { class: 'toast' }, h('span', {}, text),
    action && h('button', { class: 'undo', onclick: () => { toasts.replaceChildren(); action.run(); } }, action.label));
  toasts.replaceChildren(el);
  toasts.timer = setTimeout(() => { el.classList.add('leaving'); setTimeout(() => el.remove(), 160); }, Math.max(action ? (action.ms || 6000) : 2200, text.length * 70));
}

const trashIds = () => api('trash', { quiet: true }).then(list => new Set(list.map(item => item.id)), () => null);
async function trashed(before) {
  const now = await trashIds();
  const ids = before && now ? [...now].filter(id => !before.has(id)) : [];
  return ids.length > 0 && { label: S.undo, run: async () => {
    try { await api('trash/restore', { method: 'POST', body: JSON.stringify({ ids }) }); state.libraries = null; render(); toast(S.putBack); } catch (error) { toast(error.message); }
  } };
}

const markSaid = change => 'rating' in change
  ? (change.rating ? phrase('rated', { stars: starsOf(change.rating) }) : S.ratingCleared)
  : 'label' in change ? S.labelled[change.label]
  : { pick: S.picked, reject: S.rejected, none: S.flagCleared }[change.flag];

function dialog(title, text, fields, button) {
  return new Promise(resolve => {
    const done = answer => { box.close(); box.remove(); holdLoupe(); resolve(answer); };

    const form = h('form', { onsubmit: event => { event.preventDefault(); done(Object.fromEntries(new FormData(form))); } },
      h('h2', {}, title), text && h('p', { class: 'body' }, text), ...fields,
      h('div', { class: 'buttons' },
        h('button', { class: 'chip', type: 'button', onclick: () => done(null) }, S.cancel),
        h('button', { class: 'primary', type: 'submit' }, button)));
    const box = h('dialog', { class: 'ask', oncancel: event => { event.preventDefault(); done(null); } }, form);
    document.body.append(box);
    box.showModal();
  });
}
const ask = async (title, text, button) => (await dialog(title, text, [], button)) !== null;

async function typedAsk(title, text, button) {
  const field = h('input', { type: 'text', name: 'word', required: true, autocomplete: 'off', autocapitalize: 'off', spellcheck: 'false', 'aria-label': S.typeDelete, placeholder: S.typeDelete });
  const shown = dialog(title, text, [field], button);
  const submit = field.closest('form').querySelector('button[type=submit]');
  const check = () => { submit.disabled = field.value.trim().toLowerCase() !== S.deleteWord; };
  field.addEventListener('input', check);
  check();
  field.focus();
  return (await shown)?.word?.trim().toLowerCase() === S.deleteWord;
}

async function albumDialog(ids) {
  const list = await api('albums').catch(() => []);
  const select = h('select', { name: 'album', 'aria-label': S.album }, list.filter(album => album.add !== false).map(album => h('option', { value: album.key }, album.name)), h('option', { value: '' }, S.albumOption));
  const name = h('input', { type: 'text', name: 'name', placeholder: S.newAlbumName, hidden: list.length > 0 });
  select.addEventListener('change', () => { name.hidden = select.value !== ''; });
  const out = h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'out' }), S.takeOut);
  const asked = await dialog(phrase('albumAnd', { photos: counted(ids.length) }), null, [select, name, list.length > 0 && out].filter(Boolean), S.done);
  if (!asked) return;
  const body = { ids, inside: !asked.out, ...(asked.album ? { album: asked.album } : { name: (asked.name || '').trim() }) };
  try { await api('photos/album', { method: 'POST', body: JSON.stringify(body) }); toast(asked.out ? S.outOfAlbum : S.inAlbum); } catch (error) { toast(error.message); }
}

async function deleteAlbum(album) {
  const at = 'albums/' + encodeURIComponent(album.key);
  const losses = await api(at + '/losses').catch(() => ({}));

  if (!await (losses.typed !== false ? typedAsk : ask)(phrase('deleteAlbumQ', { name: album.name }), S.deleteAlbumText, S.deleteAlbum)) return;
  try { await api(at, { method: 'DELETE' }); } catch (error) { return toast(error.message); }
  navLists.album = null;
  gridAlbums.delete(album.key);
  go('/albums');
  toast(phrase('albumDeletedNamed', { name: album.name }), { label: S.undo, ms: 10000, run: async () => {
    try { await api(at + '/restore', { method: 'POST' }); navLists.album = null; go('/', { album: album.key }); } catch (error) { toast(error.message); }
  } });
}

function chapterItems(ids) {
  const album = new URLSearchParams(location.search).get('album');
  const page = album && gridAlbums.get(album);
  if (!page || page.may_change === false) return null;
  const at = 'albums/' + encodeURIComponent(album);
  const again = () => { gridAlbums.delete(album); unpick(); render(); };
  const move = async (chapter, name) => {
    try {
      const answer = await api(at + '/move', { method: 'POST', body: JSON.stringify({ ids, chapter }) });
      again();
      toast(phrase('movedTo', { photos: counted(answer.was.length), name }), { label: S.undo, run: async () => {
        try { await api(at + '/move', { method: 'PUT', body: JSON.stringify({ was: answer.was }) }); again(); } catch (error) { toast(error.message); }
      } });
    } catch (error) { toast(error.message); }
  };
  const fresh = async () => {
    const asked = await dialog(S.newChapter, null, [h('input', { type: 'text', name: 'name', placeholder: S.chapterName, required: true, maxlength: 80, autocomplete: 'off' })], S.add);
    const name = (asked?.name || '').trim();
    if (!name) return;
    try { const chapter = await api(at + '/chapters', { method: 'POST', body: JSON.stringify({ name }) }); await move(chapter.key, chapter.name); } catch (error) { toast(error.message); }
  };
  return h('button', { 'aria-haspopup': 'menu', onclick: event => {
    event.stopPropagation();
    const box = event.currentTarget.closest('.menu')?.getBoundingClientRect() || event.currentTarget.getBoundingClientRect();
    menuAt(box.left, box.top, [
      ...(page.chapters || []).map(chapter => h('button', { onclick: () => move(chapter.key, chapter.name) }, chapter.name)),
      h('button', { onclick: () => move(null, S.inNoChapter) }, S.inNoChapter),
      h('div', { class: 'rule' }),
      h('button', { onclick: fresh }, S.newChapterEll),
    ]);
  } }, S.moveToChapter + ' ›');
}

function dividerMenu(month) {
  const again = () => { gridAlbums.delete(month.album); render(); };
  return h('button', { class: 'album-more', 'aria-label': S.more, title: S.more, 'aria-haspopup': 'menu', onclick: event => {
    event.stopPropagation();
    const at = event.currentTarget.getBoundingClientRect();
    menuAt(at.left, at.bottom + 6, [
      h('button', { onclick: async () => {
        const asked = await dialog(S.renameChapter, null, [h('input', { type: 'text', name: 'name', value: month.title, required: true, maxlength: 80, autocomplete: 'off' })], S.rename);
        const name = (asked?.name || '').trim();
        if (!name || name === month.title) return;
        try { await api(`chapters/${month.chapter}`, { method: 'PUT', body: JSON.stringify({ name }) }); again(); } catch (error) { toast(error.message); }
      } }, S.renameEll),
      h('button', { onclick: async () => {
        if (!await ask(phrase('removeChapterQ', { name: month.title }), S.removeChapterText, S.removeChapter)) return;
        try { await api(`chapters/${month.chapter}`, { method: 'DELETE' }); again(); toast(S.chapterRemoved); } catch (error) { toast(error.message); }
      } }, S.removeChapterEll),
    ]);
  } }, icon('more'));
}

const albumItems = album => {
  const rename = h('button', { onclick: async () => {
    const asked = await dialog(S.renameAlbum, null, [h('input', { type: 'text', name: 'name', value: album.name, required: true, autocomplete: 'off' })], S.rename);
    const name = (asked?.name || '').trim();
    if (!name || name === album.name) return;
    try { await api('albums/' + encodeURIComponent(album.key), { method: 'PUT', body: JSON.stringify({ name }) }); navLists.album = null; render(); } catch (error) { toast(error.message); }
  } }, S.renameEll);
  const remove = h('button', { onclick: () => deleteAlbum(album) }, S.deleteAlbumEll);
  if (album.empty) return [rename, remove];
  return [

    ...(album.may_change === false ? [] : kindItems(album)),
    h('button', { onclick: () => shareSheet(album) }, S.tripShareEll),
    ...(shownKind(album.kind) === 'trip' && album.count > 0 ? [h('button', { onclick: () => cardDialog(album.key) }, S.shareCardEll)] : []),

    proofsOn() && h('button', { onclick: () => collectDialog({ album: album.key, name: album.name }) }, S.collectEll),
    rename, remove,
  ].filter(Boolean);
};

async function newAlbum() {
  const asked = await dialog(S.newAlbum, null, [h('input', { type: 'text', name: 'name', placeholder: S.albumName, required: true, autocomplete: 'off' })], S.create);
  const name = (asked?.name || '').trim();
  if (!name) return;
  try {
    const { album } = await api('photos/album', { method: 'POST', body: JSON.stringify({ ids: [], inside: true, name }) });
    go('/', { album });
  } catch (error) { toast(error.message); }
}

const wallClock = seconds => new Date(seconds * 1000).toISOString().slice(0, 16);
const wallSaid = seconds => new Date(seconds * 1000).toLocaleString(undefined, { timeZone: 'UTC', dateStyle: 'medium', timeStyle: 'short' });
const ZONES = [...Array(53).keys()].map(at => (at - 24) * 30).concat([345, 525, 765]).sort((a, b) => a - b)
  .map(at => `${at < 0 ? '-' : '+'}${String(Math.floor(Math.abs(at) / 60)).padStart(2, '0')}:${String(Math.abs(at) % 60).padStart(2, '0')}`);

async function timeDialog(ids) {
  const first = await api(`photos/${ids[0]}`).catch(() => null);
  if (!first) return;
  const n = ids.length;
  const how = h('select', { name: 'how', 'aria-label': S.adjustHow },
    h('option', { value: 'set' }, S.timeSet), h('option', { value: 'shift' }, S.timeShift),
    (first.adjusted || n > 1) && h('option', { value: 'reset' }, S.resetTime));
  const at = h('input', { type: 'datetime-local', name: 'at', value: wallClock(first.taken), 'aria-label': S.dateAndTime });
  const amount = (name, most) => h('label', { class: 'amount' }, h('span', {}, S['shift' + name[0].toUpperCase() + name.slice(1)]),
    h('input', { type: 'number', name, min: -most, max: most, step: 1, value: 0, inputmode: 'numeric' }));
  const shift = h('div', { class: 'time-shift', hidden: true }, amount('days', 3650), amount('hours', 23), amount('minutes', 59),
    h('p', { class: 'caption' }, S.earlierNote));
  const zone = h('select', { name: 'zone', 'aria-label': S.timeZone },
    h('option', { value: 'keep' }, S.keepZone), h('option', { value: '' }, S.noZone),
    ZONES.map(one => h('option', { value: one, selected: one === first.zone }, `UTC${one}`)));
  const preview = h('p', { class: 'caption' });
  const form = [how, at, shift, h('label', { class: 'amount' }, h('span', {}, S.timeZone), zone), preview];
  const seconds = () => {
    const field = name => Number(shift.querySelector(`[name=${name}]`).value) || 0;
    return field('days') * 86400 + field('hours') * 3600 + field('minutes') * 60;
  };
  const say = () => {
    at.hidden = how.value !== 'set';
    shift.hidden = how.value !== 'shift';
    zone.disabled = how.value === 'reset';
    const to = how.value === 'set' ? Date.parse(at.value + 'Z') / 1000 : how.value === 'shift' ? first.taken + seconds() : (first.file_taken ?? first.taken);
    preview.textContent = `${wallSaid(first.taken)} → ${Number.isFinite(to) ? wallSaid(to) : '…'}${n > 1 ? ' · ' + counted(n) : ''}`;
  };
  for (const field of [how, at, zone, ...shift.querySelectorAll('input')]) field.addEventListener('input', say);
  say();
  const asked = await dialog(n === 1 ? S.adjustTime : phrase('adjustTimeN', { photos: counted(n) }), S.adjustTimeText, form, S.adjust);
  if (!asked) return;
  const body = { ids, ...(asked.zone !== 'keep' && asked.how !== 'reset' ? { zone: asked.zone } : {}) };
  if (asked.how === 'reset') body.reset = true;
  else if (asked.how === 'shift') body.shift = seconds();
  else body.set = Date.parse(asked.at + 'Z') / 1000;
  if (body.set !== undefined && !Number.isFinite(body.set)) return toast(S.noTimeSaid);

  const undo = body.shift !== undefined && body.zone === undefined ? { ids, shift: -body.shift }
    : n === 1 ? (first.adjusted ? { ids, set: first.taken, zone: first.zone || '' } : { ids, reset: true }) : null;
  const send = async (asked, said) => {
    try { await api('photos/time', { method: 'POST', body: JSON.stringify(asked) }); } catch (error) { return toast(error.message); }
    state.libraries = null;
    await refreshAround(ids);
    return said;
  };
  const said = await send(body, body.reset ? S.timeReset : S.timeAdjusted);
  if (said) toast(n > 1 ? phrase('saidCount', { said, photos: counted(n) }) : said, undo && { label: S.undo, run: () => send(undo, S.timeBack).then(back => back && toast(back)) });
}

async function setBy(ids, account) {
  await api('photos/by', { method: 'POST', body: JSON.stringify({ ids, account: account || null }) });
}

async function byDialog(ids) {
  const users = await api('users').catch(() => []);
  const select = h('select', { name: 'account', 'aria-label': S.photographer },
    users.map(user => h('option', { value: user.name }, user.name)), h('option', { value: '' }, S.asCamera));
  const asked = await dialog((ids.length === 1 ? S.whoTookOne : S.whoTookMany), S.whoTookText, [select], S.done);
  if (!asked) return;
  try { await setBy(ids, asked.account); toast(asked.account ? phrase('byName', { name: asked.account }) : S.asCamera); } catch (error) { toast(error.message); }
}

async function byPicker(photo) {
  const users = await api('users').catch(() => []);
  const select = h('select', { class: 'by-pick', 'aria-label': S.photographer, onchange: async () => {
    try { await setBy([photo.id], select.value); photo.by = select.value || null; photo.chosen = !!select.value; } catch (error) { toast(error.message); }
  } }, h('option', { value: '' }, photo.chosen || !photo.by ? S.asCamera : phrase('byAsCamera', { name: photo.by })),
  users.map(user => h('option', { value: user.name, selected: photo.chosen && user.name === photo.by }, user.name)));
  return select;
}

async function moveDialog(ids, after) {
  const list = (await libraries().catch(() => [])).filter(library => state.me.admin || state.me.manage || library.mine);

  const name = h('input', { type: 'text', name: 'name', placeholder: S.name, autocomplete: 'off', hidden: true });
  const select = h('select', { name: 'library', 'aria-label': S.library, onchange: () => { name.hidden = select.value !== 'new'; name.required = !name.hidden; if (!name.hidden) name.focus(); } },
    list.map(library => h('option', { value: library.id, selected: library.id === libraryOf(ids[0]) }, libraryName(library))),
    state.me.admin ? h('option', { value: 'new' }, S.newLibraryEll) : null);
  const dir = h('input', { type: 'text', name: 'dir', placeholder: S.folderOption, autocomplete: 'off' });
  const asked = await dialog(phrase('moveTitle', { photos: counted(ids.length) }), S.moveText, [select, name, dir], S.moveBtn);
  if (!asked) return;
  try {
    let library = Number(asked.library);
    if (asked.library === 'new') {
      library = (await api('libraries', { method: 'POST', body: JSON.stringify({ name: asked.name.trim(), year: null }) })).id;
      state.libraries = null;
    }
    const answer = await api('photos/move', { method: 'POST', body: JSON.stringify({ ids, library, dir: asked.dir.trim() }) });
    toast(phrase('moved', { photos: counted(answer.moved) }));
    after();
  } catch (error) { toast(error.message); }
}

function libraryCommands(list) {
  const row = h('div', { class: 'filters' });
  if (state.me.admin) {
    row.append(h('button', { class: 'chip', onclick: newLibrary }, S.newLibraryEll), h('button', { class: 'chip', onclick: addFolder }, S.addFolderEll), librarySelectToggle());
  }
  return row;
}

async function newLibrary() {
  const year = h('input', { type: 'text', name: 'year', value: String(new Date().getFullYear()), inputmode: 'numeric', pattern: '\\d{4}', maxlength: 4, 'aria-label': S.year, class: 'year' });
  const inYear = h('label', { class: 'check' }, h('input', { type: 'checkbox', name: 'inyear', checked: true, onchange: event => { year.disabled = !event.target.checked; } }), S.inYear, year);
  const asked = await dialog(S.newLibrary, S.newLibraryText,
    [h('input', { type: 'text', name: 'name', placeholder: S.name, required: true, autocomplete: 'off' }), inYear], S.makeLibrary);
  if (!asked) return;
  try {
    const made = await api('libraries', { method: 'POST', body: JSON.stringify({ name: asked.name.trim(), year: asked.inyear ? asked.year : null }) });
    state.libraries = null;
    toast(phrase('isLibrary', { name: made.name }));
    render();
  } catch (error) { toast(error.message); }
}

async function addFolder() {
  let folders;
  try { folders = await api('libraries/folders'); } catch (error) { return toast(error.message); }
  if (!folders.length) return ask(S.addFolder, S.addFolderNone, S.ok);
  const asked = await dialog(S.addFolder, S.addFolderText,
    [h('select', { name: 'folder', 'aria-label': S.folder }, folders.map(one => h('option', { value: one.folder }, one.folder)))], S.add);
  if (!asked) return;
  try { await api('libraries', { method: 'POST', body: JSON.stringify({ folder: asked.folder }) }); state.libraries = null; render(); } catch (error) { toast(error.message); }
}

const shelved = { ids: new Set(), anchor: null, mode: false };
const librariesCounted = n => `${grouped(n)} ${n === 1 ? S.libraryOne : S.librariesMany}`;

function folderCard(library, open, grouped) {
  const card = library.card || { mosaic: [] };
  const el = h('div', { class: `stack folder mosaic-${card.mosaic.length}` },
    h('div', { class: 'print' }, card.mosaic.map(id => h('img', { src: thumb(id, 256), loading: 'lazy', alt: '' }))));
  return h('button', { class: 'place', onclick: open }, el,
    h('div', {}, h('div', { class: 'name' }, libraryName(library)),
      h('div', { class: 'caption numeric facts' }, ((grouped ? card.facts : card.factsAlone) || counted(library.count)).split(' · ').map(line => h('div', {}, line)))));
}

function libraryShelf(library, list, grouped) {
  const place = folderCard(library, event => {
    if (!chooseLibrary(event, library, list)) go('/', { library: library.id });
  }, grouped);
  place.dataset.library = library.id;
  place.querySelector('.caption').after(syncedWith(library.id));
  place.classList.toggle('picked', shelved.ids.has(library.id));
  if (state.me.admin && !library.mine) place.querySelector('.stack').append(h('span', { class: 'check', 'aria-hidden': 'true' }));
  return h('div', { class: 'shelf' }, place);
}

function chooseLibrary(event, library, list) {
  const choosing = shelved.mode || shelved.ids.size > 0 || event.shiftKey || event.ctrlKey || event.metaKey || event.target.closest?.('.check');
  if (!choosing || !state.me.admin || library.mine) return false;
  const order = list.filter(one => !one.mine).map(one => one.id);
  if (event.shiftKey && shelved.anchor != null && order.includes(shelved.anchor)) {
    const [a, b] = [order.indexOf(shelved.anchor), order.indexOf(library.id)].sort((x, y) => x - y);
    order.slice(a, b + 1).forEach(one => shelved.ids.add(one));
  } else {
    if (shelved.ids.has(library.id)) shelved.ids.delete(library.id); else shelved.ids.add(library.id);
    shelved.anchor = library.id;
  }
  paintShelved(list);
  return true;
}

function unshelve() {
  if (!shelved.ids.size && !shelved.mode) return;
  shelved.ids.clear();
  shelved.anchor = null;
  shelved.mode = false;
  paintShelved();
}

function paintShelved(list) {
  for (const place of document.querySelectorAll('.place[data-library]')) place.classList.toggle('picked', shelved.ids.has(Number(place.dataset.library)));
  document.body.classList.toggle('picking', shelved.mode || shelved.ids.size > 0);
  document.querySelectorAll('.library-select').forEach(chip => chip.classList.toggle('chosen', shelved.mode));
  libraryBar(list);
}

function librarySelectToggle() {
  return h('button', { class: 'chip library-select' + (shelved.mode ? ' chosen' : ''), onclick: () => {
    if (shelved.mode) unshelve(); else { shelved.mode = true; paintShelved(); }
  } }, S.select);
}

async function libraryBar(list) {
  document.querySelector('.selection')?.remove();
  if (!shelved.ids.size && !shelved.mode) return;
  list = list || await libraries().catch(() => []);
  const chosen = list.filter(library => shelved.ids.has(library.id));
  const ids = chosen.map(library => library.id);
  const n = ids.length;
  const bar = h('div', { class: 'selection', role: 'toolbar', 'aria-label': S.chosenLibraries });
  document.body.append(bar);
  const close = h('button', { class: 'round small', 'aria-label': S.clearChoice, title: S.clearTip, onclick: unshelve }, icon('close'));
  const button = (label, onclick) => h('button', { class: 'chip', onclick }, label);
  const item = (label, onclick) => h('button', { onclick }, label);
  const everything = button(S.selectAll, () => { list.filter(library => !library.mine).forEach(library => shelved.ids.add(library.id)); paintShelved(list); });
  if (!n) {
    bar.append(h('div', { class: 'lead' }, close, h('span', { class: 'count' }, S.chooseLibraries), everything));
    return;
  }
  const send = async (path, body, said) => {
    try {
      const answer = await api(path, { method: 'POST', body: JSON.stringify(body) });
      toast(said(answer));
      unshelve();
      state.libraries = null;
      render();
    } catch (error) { toast(error.message); }
  };
  const names = chosen.length === 1 ? chosen[0].name : librariesCounted(n);
  bar.append(h('div', { class: 'lead' }, close, h('span', { class: 'count' }, phrase('librariesChosen', { libraries: librariesCounted(n) })), everything), h('div', { class: 'acts' }, ...[
    n === 1 && button(S.open, () => go('/', { library: ids[0] })),
    n === 1 && button(S.renameEll, () => renameLibrary(chosen[0])),
    h('button', { class: 'round small', 'aria-label': S.more, title: S.more, onclick: event => { event.stopPropagation(); menuOver(event.currentTarget, [
      n === 1 && state.me.admin && !chosen[0].mine && item(S.whoSeesEll, () => whoSees(chosen[0])),
      item(S.combineEll, () => combineDialog(chosen, list.filter(library => !library.mine), send)),
      h('div', { class: 'rule' }),
      item(S.removeFromNumaEll, async () => {
        if (await ask(phrase('removeNumaQ', { names }), S.removeNumaText, S.removeFromNuma))
          send('libraries/remove', { ids }, answer => phrase('removed', { libraries: librariesCounted(answer.removed) }));
      }),
      item(S.moveToTrashEll, async () => {
        if (await typedAsk(phrase('trashLibQ', { names }), S.trashLibText, S.moveToTrash))
          send('libraries/delete', { ids }, answer => phrase('movedLibs', { libraries: librariesCounted(answer.trashed) }));
      }),
    ]); } }, icon('more'))].filter(Boolean)));
}

function nameIdeas(asked, field) {
  const box = h('div', { class: 'ideas' }, h('span', { class: 'caption' }, S.lookingWhere));
  asked.then(answer => {
    if (!answer?.names?.length) return box.remove();
    box.replaceChildren(h('span', { class: 'caption' }, answer.from === 'borrowed' ? S.sameHours : S.whereTaken),
      ...answer.names.map(name => h('button', { type: 'button', class: 'chip small', onclick: () => {
        field.value = name;
        field.dispatchEvent(new Event('input'));
      } }, name)));
  }, () => box.remove());
  return box;
}

async function renameLibrary(library) {
  const field = h('input', { type: 'text', name: 'name', value: library.name, required: true, autocomplete: 'off' });
  const ideas = nameIdeas(api(`libraries/${library.id}/names`, { wait: 120, quiet: true }), field);
  const asked = await dialog(S.renameLibrary, S.renameText, [field, ideas], S.rename);
  if (!asked) return;
  try { await api('libraries/' + library.id, { method: 'PUT', body: JSON.stringify({ name: asked.name.trim() }) }); unshelve(); state.libraries = null; render(); } catch (error) { toast(error.message); }
}

async function combineDialog(chosen, archive, send) {
  const choices = chosen.length > 1 ? chosen : archive.filter(library => library.id !== chosen[0].id);
  if (!choices.length) return ask(S.combine, S.combineNone, S.ok);
  const select = h('select', { name: 'into', 'aria-label': S.into }, choices.map(library => h('option', { value: library.id }, library.name)));
  const asked = await dialog(chosen.length > 1 ? phrase('combineN', { libraries: librariesCounted(chosen.length) }) : phrase('combineWith', { name: chosen[0].name }),
    S.combineText, [select], S.combine);
  if (!asked) return;
  send('libraries/combine', { ids: chosen.map(library => library.id), into: Number(asked.into) }, answer => phrase('combined', { photos: counted(answer.moved) }));
}

async function trashPage(main) {
  let list;
  try { list = await api('trash'); } catch (error) { return main.append(empty(S.trash, error.message, true)); }
  const dropped = state.me.admin ? await api('trash/libraries').catch(() => []) : [];
  if (!main.isConnected) return;
  if (!list.length && !dropped.length) return main.append(empty(S.trashEmpty, S.trashEmptyText));

  if (dropped.length) main.append(h('div', { class: 'import-page dropped' }, h('h1', {}, S.librariesInTrash), dropped.map(row => h('div', { class: 'shoot' }, h('div', { class: 'head' },
    h('span', { class: 'name' }, row.name), h('span', { class: 'caption' }, phrase('folderDays', { folder: row.folder, days: `${row.left} ${row.left === 1 ? S.day : S.days}` })),
    h('button', { class: 'chip', onclick: async () => {
      try { const answer = await api('trash/libraries/restore', { method: 'POST', body: JSON.stringify({ ids: [row.id] }) }); if (!answer.restored) throw new Error(phrase('folderBack', { folder: row.folder })); toast(phrase('libPutBack', { name: row.name })); state.libraries = null; render(); } catch (error) { toast(error.message); }
    } }, S.putBackBtn))))));
  if (!list.length) return;
  const chosen = new Set();
  const restore = h('button', { class: 'primary', disabled: true, onclick: async () => {
    try { const answer = await api('trash/restore', { method: 'POST', body: JSON.stringify({ ids: [...chosen] }) }); toast(phrase('photosPutBack', { photos: counted(answer.restored) })); render(); } catch (error) { toast(error.message); }
  } }, S.putBackBtn);
  const count = h('span', { class: 'caption count' }, counted(list.length));
  const names = new Map((await libraries().catch(() => [])).map(library => [library.id, libraryName(library)]));
  main.append(h('div', { class: 'import-page' },
    h('div', { class: 'top' }, h('div', {}, h('h1', {}, S.trash), h('p', { class: 'body' }, S.trashText)),
      h('div', { class: 'act' }, count, restore)),
    h('div', { class: 'grid' }, list.map(item => {
      const image = h('img', { src: `/api/v1/trash/${item.id}/thumb`, loading: 'lazy', alt: '' });
      image.addEventListener('load', () => image.classList.add('in'));
      return h('button', { class: 'tile', title: `${names.get(item.library) || ''}/${item.path}`, onclick: event => {
        if (chosen.has(item.id)) chosen.delete(item.id); else chosen.add(item.id);
        event.currentTarget.classList.toggle('ticked', chosen.has(item.id));
        restore.disabled = !chosen.size;
        count.textContent = chosen.size ? phrase('chosenN', { n: grouped(chosen.size) }) : counted(list.length);
      } }, image, h('span', { class: 'check', 'aria-hidden': 'true' }), h('span', { class: 'badge' }, `${item.left} ${item.left === 1 ? S.day : S.days}`));
    }))));
}
