'use strict';

const $ = id => document.getElementById(id);
const canvas = $('spectrum');
const player = $('player');
const MAX_REGIONS = 128;
const MAX_PROJECT = 8 * 1024 * 1024;
const MAX_AUDIO = 12 * 1024 * 1024;
const PREVIEW_MIME = 'application/vnd.morpheus.preview-v1';
const MAX_PREVIEW_HEADER = 2 * MAX_PROJECT + 64 * 1024;
let clip, original, edited, busy = false, comparing = false, dirty = false;
let project, projectText, pending, fixture;
let activeOperation;
let matchLevel = false;
let familyIndex = -1, historyIndex;
let brushes = [], selected = -1, drag = null;
let recovery, recoveryAvailable = false, keepPrevious = false;

function status(message, error = false) {
  $('status').textContent = message;
  $('status').classList.toggle('warning', error);
}

function controls() {
  for (const id of ['play', 'stop', 'seek', 'source', 'edited', 'matchLevel', 'export', 'load',
    'save', 'region', 'apply', 'start', 'end', 'low', 'high', 'db', 'relink', 'saveProject']) {
    $(id).disabled = busy || !clip;
  }
  for (const id of ['open', 'openProject', 'linkPending', 'cancelPending', 'refreshRecovery']) {
    $(id).disabled = busy;
  }
  $('relink').disabled ||= Boolean(pending);
  $('vary').disabled = busy || !clip || (availableFamily() < 0 && brushes.length >= MAX_REGIONS);
  for (const button of $('choices').querySelectorAll('button')) {
    button.disabled = busy || (button.id === 'branch' && brushes.length >= MAX_REGIONS);
  }
  $('undo').disabled = busy || !project?.undo.length;
  $('redo').disabled = busy || !project?.redo.length;
  $('clear').disabled = busy || !brushes.length;
  $('remove').disabled = busy || selected < 0;
  $('families').disabled = busy || !project?.groups.length;
  $('revisions').disabled = busy || !project;
  $('checkout').disabled = busy || !project || historyIndex === project.head;
  for (const id of ['fork', 'rename', 'decision', 'revisionLabel']) {
    $(id).disabled = busy || !project;
  }
  $('saveRecovery').disabled = busy || !project || !recoveryAvailable;
  $('recoverCurrent').disabled = busy || !recovery?.current;
  $('recoverPrevious').disabled = busy || !recovery?.previous;
  $('clearRecovery').disabled = busy || !recovery;
  $('cancelPreview').hidden = !activeOperation?.abort;
  document.body.classList.toggle('busy', busy);
  canvas.style.cursor = busy ? 'progress' : 'crosshair';
}

function linkState() {
  const el = $('linkState');
  el.classList.toggle('unlinked', Boolean(pending));
  el.textContent = pending ? 'Open project awaits its source WAV' :
    (clip ? 'Source verified · ' + (dirty ? 'Unsaved changes' : 'Project ready') : 'Choose a WAV to begin');
  $('pending').hidden = !pending;
  if (pending) {
    const source = pending.project.source;
    $('pendingSource').textContent = 'Select the original bytes for “' + source.display_name +
      '” (' + source.sha256.slice(0, 12) + '…). The filename can differ.';
  }
}

// Publish the new project and preview together, after the request completes.
// In-flight work never commits after a later selection.
async function operation(work, message = 'Rendering…', cancelable = false) {
  if (busy) return;
  const job = { abort: cancelable ? new AbortController() : null, focus: document.activeElement };
  activeOperation = job;
  busy = true;
  drag = null;
  overlay();
  player.pause();
  $('cursor').hidden = true;
  controls();
  status(message);
  try {
    const result = await work(job);
    if (activeOperation === job) {
      status(result || (familyIndex >= 0 ? 'Each choice adds one cut to the parent. Branch again from the current edit.' :
        'Click the time ruler to seek. Space plays or pauses. A and B switch views.'));
    }
  } catch (err) {
    if (activeOperation === job) status(err.message, true);
  } finally {
    if (activeOperation === job) finishOperation();
  }
}

function finishOperation() {
  activeOperation = null;
  busy = false;
  linkState();
  controls();
}

function requireActive(job) {
  if (activeOperation !== job) throw new DOMException('Preview superseded.', 'AbortError');
}

$('cancelPreview').onclick = () => {
  const job = activeOperation;
  if (!job?.abort) return;
  finishOperation();
  job.abort.abort();
  status('Preview canceled. Kept the current edit.');
  job.focus?.focus({ preventScroll: true });
};

function bytes(base64) {
  if (Uint8Array.fromBase64) return Uint8Array.fromBase64(base64);
  const binary = atob(base64);
  const result = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) result[i] = binary.charCodeAt(i);
  return result;
}

function parsePreviewPacket(buffer) {
  if (buffer.byteLength < 4) throw Error('Incomplete preview header.');
  const length = new DataView(buffer).getUint32(0, true);
  let offset = 4 + length;
  if (!length || length > MAX_PREVIEW_HEADER || offset > buffer.byteLength) {
    throw Error('Invalid preview header length.');
  }
  const packet = new Uint8Array(buffer);
  const header = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });
  const data = JSON.parse(header.decode(packet.subarray(4, offset)));
  if (!data || typeof data !== 'object' || Array.isArray(data)) throw Error('Invalid preview header.');
  for (const section of [data.preview, data.original]) {
    if (section == null) continue;
    if (typeof section !== 'object' || Array.isArray(section)) throw Error('Invalid preview section.');
    const audioSize = section.audio_bytes;
    const pixelSize = section.pixel_bytes;
    if (!Number.isSafeInteger(audioSize) || audioSize < 46 || audioSize > MAX_AUDIO ||
        pixelSize !== canvas.width * canvas.height || 'audio' in section || 'pixels' in section) {
      throw Error('Invalid preview payload size.');
    }
    const end = offset + audioSize + pixelSize;
    if (end > packet.length) throw Error('Incomplete preview payload.');
    section.audio = packet.subarray(offset, offset + audioSize);
    section.pixels = packet.slice(offset + audioSize, end);
    offset = end;
  }
  if (offset !== packet.length) throw Error('Unexpected bytes after the preview.');
  return data;
}

async function request(path, fields, job) {
  requireActive(job);
  if (fields.audio?.size > MAX_AUDIO) throw Error('Choose a WAV up to 12 MiB.');
  const body = new FormData();
  for (const [key, value] of Object.entries(fields)) {
    // Blob parts preserve the project's exact serialized JSON through FormData,
    // including newline style and the spelling of floating-point values.
    body.append(key, key === 'project' || key === 'command' ? new Blob([value]) : value);
  }
  const response = await fetch('/project/' + path, {
    method: 'POST', body, signal: job.abort?.signal, headers: { Accept: PREVIEW_MIME }
  });
  let data;
  if (response.ok && response.headers.get('Content-Type') === PREVIEW_MIME) {
    const expected = Number(response.headers.get('Content-Length'));
    const limit = 4 + MAX_PREVIEW_HEADER + 2 * (MAX_AUDIO + canvas.width * canvas.height);
    if (!Number.isSafeInteger(expected) || expected < 4 || expected > limit) {
      throw Error('Invalid preview response length.');
    }
    const received = await response.arrayBuffer();
    requireActive(job);
    if (received.byteLength !== expected) throw Error('Incomplete preview response.');
    data = parsePreviewPacket(received);
  } else {
    data = await response.json();
  }
  requireActive(job);
  if (!response.ok || data.error) throw Error(data.error || 'Could not complete this project operation.');
  return data;
}

function readPreview(data) {
  const pixels = data.pixels instanceof Uint8Array ? data.pixels : bytes(data.pixels);
  if (pixels.length !== canvas.width * canvas.height) throw Error('Unexpected spectrum size.');
  const wav = data.audio instanceof Uint8Array ? data.audio : bytes(data.audio);
  const audio = new Blob([wav], { type: 'audio/wav' });
  return {
    url: URL.createObjectURL(audio), audio, pixels,
    peak: data.peak, clipped: data.clipped_samples,
    rate: data.sample_rate, duration: data.frames / data.sample_rate, channels: data.channels
  };
}

function replaceAllowed() {
  return !dirty || confirm('This project has unsaved changes. Open a different project?');
}

function revision(id) {
  return project.revisions[id - 1];
}

function setProject(text) {
  project = JSON.parse(text);
  projectText = text;
  brushes = revision(project.head).recipe.brushes;
  historyIndex = project.head;
  $('name').textContent = project.source.display_name;
  $('name').title = clip.name;
}

function installProject(data, file, modified = false) {
  const next = readPreview(data.preview);
  let source;
  try {
    source = data.original ? readPreview(data.original) : next;
  } catch (err) {
    URL.revokeObjectURL(next.url);
    throw err;
  }
  if (original) URL.revokeObjectURL(original.url);
  if (edited && edited !== original) URL.revokeObjectURL(edited.url);
  clip = file;
  original = source;
  edited = next;
  dirty = modified;
  pending = null;
  setProject(data.project);
  familyIndex = availableFamily();
  $('meta').textContent = [next.rate / 1000 + ' kHz', next.channels === 1 ? 'Mono' : 'Stereo',
    next.duration.toFixed(3) + ' s'].join(' · ');
  $('seek').max = next.duration;
  renderHistory();
  showFamily();
  selectRegion(brushes.length - 1);
  view(false, 0);
}

function openClip(file) {
  operation(async job => {
    const builtin = !file;
    if (builtin) {
      const response = await fetch('/fixture.wav', { signal: job.abort?.signal });
      if (!response.ok) throw Error('Fixture unavailable. Open a WAV to begin.');
      file = new File([await response.blob()], 'Diagnostic sweep.wav', { type: 'audio/wav' });
    }
    const data = await request('init', { audio: file, label: file.name || 'Source.wav' }, job);
    requireActive(job);
    if (!replaceAllowed()) return 'Kept the current project.';
    installProject(data, file);
    if (builtin) fixture = { file, sha256: project.source.sha256 };
  }, 'Opening WAV…', Boolean(file));
}

function applyCommand(command, options = {}) {
  operation(job => executeCommand(command, options, job), options.message, options.requiresAudio !== false);
}

async function executeCommand(command, options, job) {
  const data = await request('apply', {
    project: projectText,
    command: typeof command === 'string' ? command : JSON.stringify(command),
    ...(options.requiresAudio === false ? {} : { audio: clip })
  }, job);
  requireActive(job);
  const previousHead = project.head;
  const next = data.preview ? readPreview(data.preview) : edited;
  if (next !== edited && edited !== original) URL.revokeObjectURL(edited.url);
  edited = next;
  setProject(data.project);
  dirty = true;
  if (options.historyIndex !== undefined) historyIndex = options.historyIndex;
  if (options.family === 'generated') familyIndex = project.groups.length - 1;
  else if (options.family === 'follow') familyIndex = availableFamily();
  else if (options.family === 'close') familyIndex = -1;
  renderHistory();
  showFamily();
  if (options.index !== undefined || previousHead !== project.head) {
    const index = options.index ?? brushes.length - 1;
    selectRegion(Math.min(index, brushes.length - 1));
  }
  if (data.preview || previousHead !== project.head) view(false);
  return options.status;
}

function change(regions, index = regions.length - 1) {
  applyCommand({ op: 'edit', recipe: { version: 1, brushes: regions } }, { index, family: 'close' });
}

function availableFamily() {
  if (!project) return -1;
  const sibling = project.groups.findIndex(group => group.children.includes(project.head));
  return sibling >= 0 ? sibling : project.groups.findLastIndex(group => group.parent === project.head);
}

function showFamily() {
  const family = project?.groups[familyIndex];
  $('choices').hidden = !family;
  $('vary').setAttribute('aria-expanded', Boolean(family));
  $('vary').textContent = family ? 'Hide variations' :
    (availableFamily() >= 0 ? 'Show variations' : 'Six variations');
  if (!family) return;
  $('seed').textContent = 'Seed ' + family.seed + ' · Parent r' + family.parent;
  $('parent').setAttribute('aria-pressed', project.head === family.parent);
  family.children.forEach((id, i) => {
    const button = $('take' + (i + 1));
    const annotation = project.annotations.find(item => item.revision === id);
    button.setAttribute('aria-pressed', project.head === id);
    button.setAttribute('aria-label', 'Take ' + (i + 1));
    button.title = String(revision(id).recipe.brushes.at(-1).gain_db) + ' dB' +
      (annotation ? ' · ' + annotation.decision : '');
    button.onclick = () => checkout(id);
  });
}

function checkout(id, family) {
  if (id !== project.head) applyCommand({ op: 'checkout', revision: id }, { family });
}

function branch() {
  let seed = 2112n;
  for (const group of project.groups) {
    const savedSeed = BigInt(group.seed);
    if (savedSeed >= seed) seed = savedSeed + 1n;
  }
  // An imported project can already contain u64::MAX. Start at a free
  // low seed in that case rather than coercing through a JS Number.
  if (seed > 18446744073709551615n) {
    const used = new Set(project.groups.map(group => group.seed));
    seed = 2112n;
    while (used.has(String(seed))) seed++;
  }
  applyCommand({ op: 'generate', seed: String(seed) }, { family: 'generated', message: 'Finding six variations…' });
}

$('parent').onclick = () => checkout(project.groups[familyIndex].parent);
$('done').onclick = () => {
  applyCommand({ op: 'choose', revision: project.head }, {
    family: 'close', requiresAudio: false, status: 'Current edit kept. All sibling takes remain in Branch history.'
  });
};
$('vary').onclick = () => {
  if (familyIndex >= 0) familyIndex = -1;
  else {
    familyIndex = availableFamily();
    if (familyIndex < 0) return branch();
  }
  renderHistory();
  showFamily();
  controls();
};
$('branch').onclick = branch;

function renderHistory() {
  $('historyCount').textContent = String(project.revisions.length);
  const families = $('families');
  families.replaceChildren(new Option('Choose a family', '-1'));
  project.groups.forEach((group, index) => families.add(
    new Option('Family ' + (index + 1) + ' · r' + group.parent + ' · seed ' + group.seed, index)
  ));
  families.value = familyIndex;
  const annotations = new Map(project.annotations.map(item => [item.revision, item]));
  const takes = new Map(project.groups.flatMap(group => group.children.map((id, i) => [id, i + 1])));
  const revisions = $('revisions');
  revisions.replaceChildren(...project.revisions.toReversed().map(entry => {
    const label = annotations.get(entry.id)?.label;
    const kind = takes.has(entry.id) ? 'Take ' + takes.get(entry.id) : entry.kind;
    return new Option('r' + entry.id + ' · ' + (label || kind) + (entry.parent ? ' ← r' + entry.parent : ''), entry.id);
  }));
  revisions.value = historyIndex;
  const current = annotations.get(historyIndex);
  $('revisionLabel').value = current?.label ?? '';
  $('decision').value = current?.decision ?? 'unreviewed';
  controls();
}

$('families').onchange = () => {
  familyIndex = Number($('families').value);
  showFamily();
};
$('revisions').onchange = () => {
  historyIndex = Number($('revisions').value);
  renderHistory();
};
$('checkout').onclick = () => checkout(historyIndex, 'follow');
$('fork').onclick = () => applyCommand({ op: 'fork', revision: historyIndex }, { family: 'close' });
$('annotation').onsubmit = event => {
  event.preventDefault();
  applyCommand({ op: 'rename', revision: historyIndex, label: $('revisionLabel').value },
    { requiresAudio: false, historyIndex, status: 'Revision label saved in the project.' });
};
$('decision').onchange = () => applyCommand({
  op: 'decision', revision: historyIndex, decision: $('decision').value
}, { requiresAudio: false, historyIndex, status: 'Artist decision recorded in the project.' });

// Compact coordinates for display without quantizing unrelated fields when
// the artist changes only the gain of an existing region.
function field(id, value) {
  const el = $(id);
  el.value = Number(value.toPrecision(8));
  el.dataset.displayed = el.value;
  el.dataset.exact = Object.is(value, -0) ? '-0' : String(value);
}
function coordinate(id) {
  const el = $(id);
  return el.value === el.dataset.displayed ? Number(el.dataset.exact) : el.valueAsNumber;
}

function editBrush(brush, index = -1) {
  const fields = Object.entries(brush).map(([key, value]) =>
    JSON.stringify(key) + ':' + (Object.is(value, -0) ? '-0.0' : JSON.stringify(value)));
  const prefix = index < 0 ? '"op":"add_brush"' : '"op":"edit_brush","index":' + index;
  applyCommand('{' + prefix + ',"brush":{' + fields.join(',') + '}}',
    { index: index < 0 ? brushes.length : index, family: 'close' });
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
  editBrush({
    t0: coordinate('start'), t1: coordinate('end'),
    low_hz: coordinate('low'), high_hz: coordinate('high'),
    gain_db: coordinate('db')
  }, selected);
};
$('gain').oninput = () => {
  const gain = $('gain').valueAsNumber;
  $('gainValue').value = (gain > 0 ? '+' : '') + gain + ' dB';
  if (selected < 0) field('db', gain);
};
$('remove').onclick = () => applyCommand({ op: 'delete_brush', index: selected }, { index: selected, family: 'close' });
$('clear').onclick = () => change([]);
$('undo').onclick = () => applyCommand({ op: 'undo' }, { family: 'follow' });
$('redo').onclick = () => applyCommand({ op: 'redo' }, { family: 'follow' });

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
  editBrush({
    t0: Math.min(start.x, x) * duration, t1: Math.max(start.x, x) * duration,
    low_hz: (1 - Math.max(start.y, y)) * hz, high_hz: (1 - Math.min(start.y, y)) * hz,
    gain_db: $('gain').valueAsNumber
  });
};

function rms(preview) {
  // Every studio preview, including A, is exported as a minimal PCM16 WAV.
  preview.rms ??= preview.audio.arrayBuffer().then(buffer => {
    const samples = new DataView(buffer, 44);
    let squares = 0;
    for (let offset = 0; offset < samples.byteLength; offset += 2) {
      const sample = samples.getInt16(offset, true);
      squares += sample * sample;
    }
    return Math.sqrt(squares / (samples.byteLength / 2));
  });
  return preview.rms;
}

async function setMonitorGain() {
  const gain = $('monitorGain');
  gain.hidden = !matchLevel;
  if (!matchLevel) {
    player.volume = 1;
    return;
  }
  const a = original;
  const b = edited;
  const inSource = comparing;
  gain.value = 'Measuring…';
  let level = 1;
  let value = 'Silent view · 0 dB';
  try {
    const [sourceRms, editRms] = await Promise.all([rms(a), rms(b)]);
    if (sourceRms > 0 && editRms > 0) {
      level = Math.min(sourceRms, editRms) / (inSource ? sourceRms : editRms);
      value = (20 * Math.log10(level)).toFixed(1) + ' dB audition';
    }
  } catch {
    value = 'Level match unavailable';
  }
  if (!matchLevel || a !== original || b !== edited || inSource !== comparing) return;
  player.volume = level;
  gain.value = value;
}

$('matchLevel').onclick = () => {
  matchLevel = !matchLevel;
  $('matchLevel').setAttribute('aria-pressed', matchLevel);
  setMonitorGain();
};

function view(source, position = player.currentTime) {
  const resume = !player.paused;
  comparing = source;
  const data = source ? original : edited;
  setMonitorGain();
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

function downloadJSON(text, suffix) {
  const url = URL.createObjectURL(new Blob([text], { type: 'application/json' }));
  download(url, suffix);
  setTimeout(() => URL.revokeObjectURL(url), 30000);
}

$('export').onclick = () => download(edited.url, '-edited.wav');
$('save').onclick = () => {
  downloadJSON(JSON.stringify({ version: 1, brushes }, null, 2), '.morpheus.json');
};
$('load').onclick = () => $('recipeFile').click();
$('recipeFile').onchange = event => {
  const file = event.target.files[0];
  event.target.value = '';
  if (!file) return;
  operation(async job => {
    if (file.size > 65536) throw Error('Recipe is too large.');
    const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer());
    const recipe = JSON.parse(text);
    if (recipe?.version !== 1 || !Array.isArray(recipe.brushes) || Object.keys(recipe).length !== 2)
      throw Error('Choose a version 1 Morpheus recipe.');
    return executeCommand('{"op":"edit","recipe":' + text + '}', {
      family: 'close', index: recipe.brushes.length - 1
    }, job);
  }, 'Loading recipe…', true);
};

$('saveProject').onclick = () => {
  downloadJSON(projectText, '.morpheus-project.json');
  dirty = false;
  linkState();
  status('Project download requested. Keep the original WAV to reopen it.');
};

async function inspectProject(text, previous, job) {
  if (new Blob([text]).size > MAX_PROJECT) throw Error('Project exceeds the 8 MiB limit.');
  const response = await request('inspect', { project: text }, job);
  requireActive(job);
  const document = JSON.parse(response.project);
  const digest = document.source.sha256;
  const known = project?.source.sha256 === digest ? clip : (fixture?.sha256 === digest ? fixture.file : null);
  if (!known) {
    pending = { text: response.project, project: document, previous };
    return 'Project validated. Choose its original WAV to finish opening.';
  }
  const data = await request('open', { project: response.project, audio: known }, job);
  requireActive(job);
  if (!replaceAllowed()) return 'Kept the current project.';
  installProject(data, known);
  if (previous) keepPrevious = true;
  return 'Opened project and verified its source WAV.';
}

$('openProject').onclick = () => $('projectFile').click();
$('projectFile').onchange = event => {
  const file = event.target.files[0];
  event.target.value = '';
  if (!file) return;
  operation(async job => {
    if (file.size > MAX_PROJECT) throw Error('Project exceeds the 8 MiB limit.');
    const text = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer());
    return inspectProject(text, false, job);
  }, 'Checking project…', true);
};
$('relink').onclick = $('linkPending').onclick = () => $('relinkFile').click();
$('cancelPending').onclick = () => {
  pending = null;
  linkState();
  status('Kept the current project.');
};
$('relinkFile').onchange = event => {
  const file = event.target.files[0];
  event.target.value = '';
  if (!file) return;
  operation(async job => {
    const text = pending?.text ?? projectText;
    const label = (pending?.project ?? project).source.display_name;
    const fields = { project: text, audio: file };
    if (file.name !== label) fields.label = file.name;
    const result = await request('open', fields, job);
    requireActive(job);
    if (pending && !replaceAllowed()) return 'Kept the current project.';
    const recoveryPrevious = pending?.previous;
    installProject(result, file, Boolean(fields.label) || (!pending && dirty));
    if (recoveryPrevious) keepPrevious = true;
    return 'Source verified. The project history is ready.';
  }, 'Verifying source WAV…', true);
};

function recoveryStatus(message) {
  $('recoveryStatus').textContent = message;
}

async function refreshRecovery() {
  try {
    const latest = await recoveryStore.read();
    if (latest?.token !== recovery?.token) keepPrevious = false;
    recovery = latest;
    recoveryAvailable = true;
    recoveryStatus(recovery?.current ? 'Recovery points store project history in this browser. Keep the original WAV.' :
      'Save a recovery point to keep a copy of this project in this browser.');
  } catch (err) {
    recoveryAvailable = false;
    recoveryStatus('Browser recovery unavailable. Use Save project to download a copy.');
  }
  controls();
}

$('refreshRecovery').onclick = refreshRecovery;
$('saveRecovery').onclick = () => operation(async () => {
  try {
    recovery = await recoveryStore.save(projectText, recovery?.token ?? null, keepPrevious);
  } catch (err) {
    recoveryStatus('Recovery point could not be saved. Use Save project to download a copy.');
    throw err;
  }
  keepPrevious = false;
  dirty = false;
  recoveryStatus('Saved in this browser. Keep the original WAV.');
  return 'Recovery point saved.';
}, 'Saving recovery point…');
$('recoverCurrent').onclick = () => operation(job => inspectProject(recovery.current, false, job),
  'Checking latest recovery point…', true);
$('recoverPrevious').onclick = () => operation(job => inspectProject(recovery.previous, true, job),
  'Checking previous recovery point…', true);
$('clearRecovery').onclick = () => {
  if (!confirm('Clear the recovery points stored in this browser?')) return;
  operation(async () => {
    recovery = await recoveryStore.clear(recovery.token);
    keepPrevious = false;
    recoveryStatus('Recovery points cleared. Save a recovery point to create a new copy.');
    return 'Recovery points cleared.';
  });
};

window.addEventListener('beforeunload', event => {
  if (dirty) {
    event.preventDefault();
    event.returnValue = true;
  }
});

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
  if (event.key === 'Escape' && activeOperation?.abort) {
    event.preventDefault();
    $('cancelPreview').click();
    return;
  }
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

refreshRecovery();
openClip();
