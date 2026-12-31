'use strict';

const $ = id => document.getElementById(id);
const canvas = $('spectrum');
const player = $('player');
const MAX_REGIONS = 128;
let family = null, nextSeed = 2112;
let clip, original, edited, busy = false, comparing = false;
let brushes = [], undo = [], redo = [], selected = -1, drag = null;

function status(message, error = false) {
  $('status').textContent = message;
  $('status').classList.toggle('warning', error);
}

function controls() {
  for (const id of ['play', 'stop', 'seek', 'source', 'edited', 'export', 'load',
    'save', 'region', 'apply', 'start', 'end', 'low', 'high', 'db']) {
    $(id).disabled = busy || !clip;
  }
  $('open').disabled = busy;
  $('vary').disabled = busy || !clip || (!family && brushes.length >= MAX_REGIONS);
  for (const button of $('choices').querySelectorAll('button')) {
    button.disabled = busy || (button.id === 'branch' && brushes.length >= MAX_REGIONS);
  }
  $('undo').disabled = busy || !undo.length;
  $('redo').disabled = busy || !redo.length;
  $('clear').disabled = busy || !brushes.length;
  $('remove').disabled = busy || selected < 0;
  document.body.classList.toggle('busy', busy);
  canvas.style.cursor = busy ? 'progress' : 'crosshair';
}

// Keep the last successful render usable if a file or a proposed edit fails.
// A single in-flight operation owns the transition, including reading files.
async function operation(work) {
  if (busy) return;
  busy = true;
  drag = null;
  overlay();
  player.pause();
  $('cursor').hidden = true;
  controls();
  status('Rendering…');
  try {
    await work();
    status(family ? 'Each choice adds one cut to the parent. Branch again from the current edit.' :
      'Click the time ruler to seek. Space plays or pauses. A and B switch views.');
  } catch (err) {
    status(err.message, true);
  } finally {
    busy = false;
    controls();
  }
}

function bytes(base64) {
  return Uint8Array.from(atob(base64), c => c.charCodeAt(0));
}

async function request(file, regions, path) {
  if (file.size > 12 * 1024 * 1024) throw Error('Choose a WAV up to 12 MiB.');
  if (regions.length > MAX_REGIONS) throw Error('A recipe can have up to 128 regions.');
  const body = new FormData();
  body.append('audio', file, 'source.wav');
  body.append('brushes', JSON.stringify(regions));
  const response = await fetch(path, { method: 'POST', body });
  const data = await response.json();
  if (!response.ok || data.error) throw Error(data.error || 'Could not process this WAV.');
  return data;
}

async function processClip(file, regions) {
  const data = await request(file, regions, '/process');
  const pixels = bytes(data.pixels);
  if (pixels.length !== canvas.width * canvas.height) throw Error('Unexpected spectrum size.');
  const audio = new Blob([bytes(data.audio)], { type: 'audio/wav' });
  return {
    url: URL.createObjectURL(audio), pixels,
    peak: data.peak, clipped: data.clipped_samples,
    rate: data.sample_rate, duration: data.frames / data.sample_rate, channels: data.channels
  };
}

function openClip(file) {
  operation(async () => {
    if (!file) {
      const response = await fetch('/fixture.wav');
      if (!response.ok) throw Error('Fixture unavailable. Open a WAV to begin.');
      file = new File([await response.blob()], 'Diagnostic sweep.wav', { type: 'audio/wav' });
    }
    const next = await processClip(file, []);
    if (original) URL.revokeObjectURL(original.url);
    if (edited && edited !== original) URL.revokeObjectURL(edited.url);
    closeFamily();
    nextSeed = 2112;
    clip = file;
    original = edited = next;
    brushes = [];
    undo = [];
    redo = [];
    $('name').textContent = file.name;
    $('meta').textContent = [next.rate / 1000 + ' kHz', next.channels === 1 ? 'Mono' : 'Stereo',
      next.duration.toFixed(3) + ' s'].join(' · ');
    $('seek').max = next.duration;
    selectRegion(-1);
    view(false, 0);
  });
}

function change(regions, action = 'edit', index = regions.length - 1) {
  operation(async () => {
    if (typeof regions === 'function') regions = await regions();
    const next = regions.length ? await processClip(clip, regions) : original;
    if (action === 'take') {
      // All six siblings share a single undo step. Returning to the parent
      // removes that step without losing the ability to compare the siblings.
      if (brushes === family.parent && regions !== family.parent) undo.push(brushes);
      if (regions === family.parent && brushes !== family.parent) undo.pop();
      if (undo.length > MAX_REGIONS) undo.shift();
      redo = [];
    } else if (action === 'undo') {
      undo.pop();
      redo.push(brushes);
    } else {
      if (action === 'redo') redo.pop();
      else redo = [];
      undo.push(brushes);
      if (undo.length > MAX_REGIONS) undo.shift();
    }
    if (edited !== original) URL.revokeObjectURL(edited.url);
    edited = next;
    brushes = regions;
    if (action === 'take') highlightTake();
    else closeFamily();
    selectRegion(Number.isInteger(index) ? index : brushes.length - 1);
    view(false);
  });
}

function closeFamily() {
  family = null;
  $('choices').hidden = true;
  $('vary').setAttribute('aria-expanded', 'false');
  $('vary').textContent = 'Six variations';
}

function highlightTake() {
  $('parent').setAttribute('aria-pressed', brushes === family.parent);
  family.takes.forEach((regions, index) => {
    const button = $('take' + (index + 1));
    button.setAttribute('aria-pressed', brushes === regions);
    button.title = regions.at(-1).gain_db + ' dB';
    button.onclick = () => { if (regions !== brushes) change(regions, 'take'); };
  });
}

function branch() {
  operation(async () => {
    const seed = nextSeed;
    const result = await request(clip, brushes, '/suggest/' + seed);
    if (!Array.isArray(result) || result.length !== 6) throw Error('Unable to generate variations.');
    family = {parent: brushes, takes: result.map(r => r.brushes)};
    nextSeed = (seed + 1) >>> 0;
    $('seed').textContent = 'Seed ' + seed;
    $('choices').hidden = false;
    $('vary').setAttribute('aria-expanded', 'true');
    $('vary').textContent = 'Hide variations';
    highlightTake();
    view(false);
  });
}

$('parent').onclick = () => { if (family && brushes !== family.parent) change(family.parent, 'take'); };
$('done').onclick = () => {
  closeFamily();
  controls();
  status('Current edit kept. Undo returns to the previous edit.');
};
$('vary').onclick = () => family ? $('done').click() : branch();
$('branch').onclick = branch;

// Compact coordinates for display without quantizing unrelated fields when
// the artist changes only the gain of an existing region.
function field(id, value) {
  const el = $(id);
  el.value = Number(value.toPrecision(8));
  el.dataset.displayed = el.value;
  el.dataset.exact = String(value);
}
function coordinate(id) {
  const el = $(id);
  return el.value === el.dataset.displayed ? Number(el.dataset.exact) : el.valueAsNumber;
}

function selectRegion(index) {
  selected = index;
  const selector = $('region');
  selector.replaceChildren(new Option('New region', '-1'));
  brushes.forEach((_, i) => selector.add(new Option('Region ' + (i + 1), i)));
  selector.value = index;
  $('count').textContent = brushes.length;
  const b = brushes[index];
  field('start', b?.t0 ?? 0);
  field('end', b?.t1 ?? original.duration);
  field('low', b?.low_hz ?? 0);
  field('high', b?.high_hz ?? original.rate / 2);
  field('db', b?.gain_db ?? $('gain').valueAsNumber);
  $('apply').textContent = b ? 'Apply' : 'Add';
  controls();
  overlay();
}

$('region').onchange = () => selectRegion(Number($('region').value));
$('inspector').onsubmit = event => {
  event.preventDefault();
  if (!clip || busy) return;
  const next = brushes.slice();
  const index = selected < 0 ? next.length : selected;
  next[index] = {
    t0: coordinate('start'), t1: coordinate('end'),
    low_hz: coordinate('low'), high_hz: coordinate('high'),
    gain_db: coordinate('db')
  };
  change(next, 'edit', index);
};
$('gain').oninput = () => {
  const gain = $('gain').valueAsNumber;
  $('gainValue').value = (gain > 0 ? '+' : '') + gain + ' dB';
  if (selected < 0) field('db', gain);
};
$('remove').onclick = () => change(brushes.filter((_, i) => i !== selected));
$('clear').onclick = () => change([]);
$('undo').onclick = () => change(undo.at(-1), 'undo');
$('redo').onclick = () => change(redo.at(-1), 'redo');

// Both views display the same dBFS range. Do not normalize per clip.
const stops = ['#080813', '#161332', '#3e247f', '#7733b2', '#c4478e', '#ff8852', '#fff2a8'];
const ramp = document.createElement('canvas');
ramp.width = 256;
ramp.height = 1;
const ctx = ramp.getContext('2d');
const gradient = ctx.createLinearGradient(0, 0, ramp.width, 0);
stops.forEach((c, i) => gradient.addColorStop(i / (stops.length - 1), c));
ctx.fillStyle = gradient;
ctx.fillRect(0, 0, 256, 1);
const colors = ctx.getImageData(0, 0, 256, 1).data;
document.querySelector('.legend i').style.background = 'linear-gradient(to right,' + stops.join(',') + ')';

function axis(id, divisions, position, text) {
  $(id).replaceChildren();
  for (let i = 0; i <= divisions; i++) {
    const label = document.createElement('span');
    label.style[position] = 100 * i / divisions + '%';
    label.textContent = text(i / divisions);
    $(id).append(label);
  }
}

function draw() {
  if (!clip) return;
  const data = comparing ? original : edited;
  const context = canvas.getContext('2d');
  const image = context.createImageData(canvas.width, canvas.height);
  const palette = new Uint32Array(colors.buffer);
  const pixels = new Uint32Array(image.data.buffer);
  data.pixels.forEach((intensity, i) => { pixels[i] = palette[intensity]; });
  context.putImageData(image, 0, 0);
  const divisions = canvas.clientWidth < 480 ? 4 : 8;
  axis('freq', 6, 'top', y => +(data.rate * (1 - y) / 2000).toFixed(2) + 'kHz');
  axis('times', divisions, 'left', x => +(data.duration * x).toPrecision(4) + 's');
  context.fillStyle = 'rgba(255,255,255,0.09)';
  for (let i = 1; i < divisions; i++) context.fillRect(canvas.width * i / divisions, 0, 1, canvas.height);
  for (let i = 1; i < 6; i++) context.fillRect(0, canvas.height * i / 6, canvas.width, 1);
  overlay();
}

function overlay() {
  const layer = $('overlay');
  layer.replaceChildren();
  function box(x, y, w, h, active) {
    const div = document.createElement('div');
    Object.assign(div.style, {
      left: x * 100 + '%', top: y * 100 + '%', width: w * 100 + '%', height: h * 100 + '%'
    });
    if (active) div.className = 'selected';
    layer.append(div);
  }
  if (!comparing) brushes.forEach((b, i) => {
    const hz = original.rate / 2;
    box(b.t0 / original.duration, 1 - b.high_hz / hz, (b.t1 - b.t0) / original.duration,
      (b.high_hz - b.low_hz) / hz, i === selected);
  });
  if (drag) box(Math.min(drag.x, drag.toX), Math.min(drag.y, drag.toY),
    Math.abs(drag.toX - drag.x), Math.abs(drag.toY - drag.y), true);
}
new ResizeObserver(draw).observe(canvas);

function point(event) {
  const rect = canvas.getBoundingClientRect();
  const clamp = v => Math.min(1, Math.max(0, v));
  return { x: clamp((event.clientX - rect.left) / rect.width), y: clamp((event.clientY - rect.top) / rect.height) };
}

canvas.onpointerdown = event => {
  if (busy || !clip || event.button !== 0 || drag) return;
  const { x, y } = point(event);
  canvas.setPointerCapture(event.pointerId);
  drag = { id: event.pointerId, x, y, toX: x, toY: y };
};
canvas.onpointermove = event => {
  if (busy || !clip || (drag && drag.id !== event.pointerId)) return;
  const { x, y } = point(event);
  const cursor = $('cursor');
  cursor.hidden = false;
  cursor.textContent = (x * original.duration).toFixed(3) + ' s · ' + Math.round((1 - y) * original.rate / 2) + ' Hz';
  cursor.style.left = Math.min(canvas.clientWidth - cursor.offsetWidth, x * canvas.clientWidth + 12) + 'px';
  cursor.style.top = Math.max(0, y * canvas.clientHeight - 32) + 'px';
  if (drag) {
    drag.toX = x;
    drag.toY = y;
    overlay();
  }
};
canvas.onpointerleave = () => { $('cursor').hidden = true; };
canvas.onlostpointercapture = event => {
  if (drag?.id === event.pointerId) {
    drag = null;
    overlay();
  }
};
canvas.onpointerup = event => {
  if (drag?.id !== event.pointerId) return;
  const start = drag;
  const { x, y } = point(event);
  drag = null;
  $('cursor').hidden = true;
  const duration = original.duration, hz = original.rate / 2;
  if (Math.abs(x - start.x) * canvas.clientWidth < 2 || Math.abs(y - start.y) * canvas.clientHeight < 2) {
    let match = -1;
    if (!comparing) brushes.forEach((b, i) => {
      if (b.t0 <= x * duration && x * duration <= b.t1 &&
          b.low_hz <= (1 - y) * hz && (1 - y) * hz <= b.high_hz) match = i;
    });
    selectRegion(match);
    player.currentTime = x * duration;
    return;
  }
  change([...brushes, {
    t0: Math.min(start.x, x) * duration, t1: Math.max(start.x, x) * duration,
    low_hz: (1 - Math.max(start.y, y)) * hz, high_hz: (1 - Math.min(start.y, y)) * hz,
    gain_db: $('gain').valueAsNumber
  }]);
};

function view(source, position = player.currentTime) {
  const resume = !player.paused;
  comparing = source;
  const data = source ? original : edited;
  $('source').setAttribute('aria-pressed', source);
  $('edited').setAttribute('aria-pressed', !source);
  if (player.src !== data.url) {
    player.src = data.url;
    player.currentTime = position;
    if (resume) play();
  }
  $('peak').classList.toggle('warning', data.clipped > 0);
  $('peak').textContent = data.clipped ? data.clipped + ' clipped samples · Reduce gain' :
    'Peak ' + (data.peak ? (20 * Math.log10(data.peak)).toFixed(1) : '−∞') + ' dBFS';
  draw();
  playhead();
}
function playhead() {
  if (!clip) return;
  $('clock').value = player.currentTime.toFixed(3) + ' s';
  $('seek').value = player.currentTime;
  $('head').style.left = Math.min(100, player.currentTime / original.duration * 100) + '%';
}
let animation;
function playback() {
  cancelAnimationFrame(animation);
  $('play').classList.toggle('playing', !player.paused);
  $('play').setAttribute('aria-label', player.paused ? 'Play' : 'Pause');
  playhead();
  if (!player.paused) animation = requestAnimationFrame(playback);
}
function play() {
  player.play().catch(err => {
    if (err.name !== 'AbortError') status('Playback failed. ' + err.message, true);
  });
}
player.onplay = player.onpause = playback;
player.ontimeupdate = playhead;
$('play').onclick = () => player.paused ? play() : player.pause();
$('stop').onclick = () => { player.pause(); player.currentTime = 0; playhead(); };
$('loop').onclick = () => {
  player.loop = !player.loop;
  $('loop').setAttribute('aria-pressed', player.loop);
};
$('seek').oninput = () => { player.currentTime = $('seek').valueAsNumber; playhead(); };
$('source').onclick = () => view(true);
$('edited').onclick = () => view(false);

function download(url, suffix) {
  const link = document.createElement('a');
  link.href = url;
  link.download = clip.name.replace(/\.wav$/i, '') + suffix;
  link.click();
}
$('export').onclick = () => download(edited.url, '-edited.wav');
$('save').onclick = () => {
  const recipe = JSON.stringify({ version: 1, brushes }, null, 2);
  const url = URL.createObjectURL(new Blob([recipe], { type: 'application/json' }));
  download(url, '.morpheus.json');
  setTimeout(() => URL.revokeObjectURL(url), 30000);
};
$('load').onclick = () => $('recipeFile').click();
$('recipeFile').onchange = event => {
  const file = event.target.files[0];
  event.target.value = '';
  if (!file) return;
  change(async () => {
    if (file.size > 65536) throw Error('Recipe is too large.');
    const recipe = JSON.parse(await file.text());
    if (recipe?.version !== 1 || !Array.isArray(recipe.brushes) || Object.keys(recipe).length !== 2)
      throw Error('Choose a version 1 Morpheus recipe.');
    return recipe.brushes;
  });
};
$('open').onclick = () => $('audioFile').click();
$('audioFile').onchange = event => {
  const file = event.target.files[0];
  event.target.value = '';
  if (file) openClip(file);
};
document.ondragover = event => {
  event.preventDefault();
  if (!busy) document.body.classList.add('drop');
};
document.ondragleave = event => {
  if (!event.relatedTarget) document.body.classList.remove('drop');
};
document.ondrop = event => {
  event.preventDefault();
  document.body.classList.remove('drop');
  if (event.dataTransfer.files.length) openClip(event.dataTransfer.files[0]);
};
document.onkeydown = event => {
  if (event.target.matches('input,select') || event.repeat || event.altKey) return;
  const key = event.key.toLowerCase();
  const command = event.ctrlKey || event.metaKey;
  if (key === 'escape' && drag) {
    drag = null;
    overlay();
  }
  if (key === ' ' && event.target.matches('button')) return;
  const action = command ? (key === 'z' ? (event.shiftKey ? 'redo' : 'undo') : null)
    : ({ ' ': 'play', a: 'source', b: 'edited' })[key];
  if (action) {
    event.preventDefault();
    $(action).click();
  }
};

openClip();
