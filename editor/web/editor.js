import init, { compile, create_connection, move_node, property_catalog, rename_tag, reset_position, set_label } from './pkg/pidc_wasm.js';
import { EXAMPLE, bindMenus, updateMenus } from './workspace.js';
import { createAuthoring } from './authoring.js';
import * as library from './library.js';

const controls = new Map([...document.querySelectorAll('[id]')].map((element) => [element.id, element]));
const $ = (id) => controls.get(id);
const canvas = $('canvas');
const stage = $('stage');
const sourceInput = $('source-input');
const svgNS = 'http://www.w3.org/2000/svg';
const controlKeys = (event) => event.ctrlKey || event.metaKey;

let filename;
let linkedPath;
let documentMode;
let onHome = true;
let downloaded = false;
let settings;
let base = '';
let revision = 0;
let draft = '';
let diskConflict = null;
let diskDiagnostics = null;
let connected = true;
let ready = false;
let saving = false;
let saveQueued = false;
let saveError = '';
let checkingDisk = false;
let manualDraft = false;
let valid = false;
let compileTimer;
let history = [];
let historyIndex = 0;
let typing = false;

let selected = null;
let items = new Map();
let targets = new Map();
let svg;
let zoom = 1;
let fitMode = true;
let pointer = null;
let spaceHeld = false;
let editAction;
let exportUrl;
let catalog;
let authoring;
let paletteEditable;
let gridOrigin = { x: 0, y: 0 };
let diagnostics = [];
let diagnosticsOnDisk = false;
let goodSource = null;
let activeId = null;
let storageVersion = null;
let exportSettings = {};
let storageProblem = '';
const openDocuments = new Map();
const linkedId = 'linked';
let storageSignature = '';

function status(message) {
  $('status').textContent = message;
}

async function responseText(response) {
  // Keep the exact disk revision, including a UTF-8 BOM if one is present.
  return new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await response.arrayBuffer());
}

async function get(path) {
  const response = await fetch(path, { cache: 'no-store' });
  if (!response.ok) throw new Error(await responseText(response));
  return responseText(response);
}

function compileSource(source, options = {}) {
  const parsed = source.replace(/^\uFEFF/, '');
  const result = JSON.parse(compile(parsed, JSON.stringify({ ...settings, ...options })));
  const errors = result.diagnostics;
  if (source !== parsed) {
    for (const diagnostic of errors) {
      if (diagnostic.line !== 1) continue;
      diagnostic.start += 3;
      diagnostic.end += 3;
    }
  }
  return result;
}

function canEdit() {
  return ready && valid && !compileTimer && diskConflict === null && connected;
}

function canSave() {
  return documentMode === 'copy' ? ready : canEdit() && draft !== base;
}

function updateControls() {
  const editable = canEdit();
  $('save').disabled = !canSave() || saving;
  $('undo').disabled = !ready || historyIndex === 0 || diskConflict !== null;
  $('redo').disabled = !ready || historyIndex >= history.length - 1 || diskConflict !== null;
  const canConnect = editable && authoring?.endpoints('signal').length >= 2;
  for (const id of ['connect', 'wire']) $(id).disabled = !canConnect;
  $('find').disabled = !ready || !items.size;
  $('show-issues').disabled = !ready;
  $('save-template').disabled = !editable || !items.size;
  $('close-document').disabled = !ready || saving;
  if (paletteEditable !== editable) {
    paletteEditable = editable;
    if (!editable) authoring?.cancel();
    if (!$('palette').hidden) authoring?.renderSymbols();
  }
  $('export').disabled = !editable;
  $('save-copy').disabled = !ready;
  updateMenus($, onHome, documentMode === 'copy');
  for (const id of ['fit', 'zoom-in', 'zoom-out']) $(id).disabled = !svg;
  for (const button of $('selection').querySelectorAll('[data-edit]')) button.disabled = !editable;
  canvas.dataset.editable = editable;
  sourceInput.disabled = !ready;
  sourceInput.readOnly = diskConflict !== null;

  let text = documentMode === 'copy'
    ? (downloaded ? 'Download started' : 'Browser copy · download to save')
    : 'Saved to linked file';
  if (!ready) text = 'Editor unavailable';
  else if (diskConflict !== null) text = 'Save paused';
  else if (saveError) text = 'Save failed · draft kept';
  else if (!connected) text = 'Disconnected · draft kept';
  else if (saving) text = 'Saving…';
  else if (!valid && !compileTimer) text = 'Source has errors';
  else if (draft !== base) text = documentMode === 'copy' ? 'Edited in browser' : 'Unsaved changes';
  if (documentMode === 'copy' && storageProblem) text += ' · drafts unavailable';
  $('save-state').textContent = text;
}

function toggleIssues(open = $('issue-panel').hidden, fit = true) {
  $('issue-panel').hidden = !open;
  $('show-issues').setAttribute('aria-expanded', open);
  if (fit && fitMode) fitDiagram();
}

function showDiagnostics(next, onDisk = false) {
  const hasNewError = next.some((entry) => entry.severity === 'error')
    && next.map((entry) => entry.message).join('\n') !== diagnostics.map((entry) => entry.message).join('\n');
  diagnostics = next;
  diagnosticsOnDisk = onDisk;
  $('show-issues').textContent = 'Validation' + (next.length ? ' (' + next.length + ')' : '');
  if (hasNewError) {
    $('issue-filter').value = 'all';
    toggleIssues(true, false);
  }
  renderIssues();
}

function renderIssues() {
  const panel = $('diagnostics');
  panel.replaceChildren();
  const filter = $('issue-filter').value;
  const visible = diagnostics.filter((entry) => filter === 'all' || entry.severity === filter);
  if (!visible.length) {
    paragraph(panel, diagnostics.length ? 'No matching issues.' : 'No issues found.', 'muted');
    return;
  }
  for (const diagnostic of visible) {
    const { severity, message, line, start, end, note, help } = diagnostic;
    const element = document.createElement(line == null ? 'div' : 'button');
    element.className = 'diagnostic ' + severity;
    element.textContent = (line == null ? '' : 'Line ' + line + ' · ')
      + severity + ' · ' + message + (note ? ' — ' + note : '') + (help ? ' — ' + help : '');
    if (line != null) {
      element.addEventListener('click', () => {
        if (diagnosticsOnDisk && diskConflict !== null) {
          reviewConflict();
          jumpTo($('conflict-disk'), line, start, end);
        } else {
          openSource();
          jumpTo(sourceInput, line, start, end);
        }
      });
    }
    panel.append(element);
  }
}

function refresh(result = compileSource(draft, { interactive: true })) {
  valid = result.ok;
  showDiagnostics(diskDiagnostics ?? result.diagnostics, diskDiagnostics !== null);
  if (valid) {
    goodSource = draft;
    status('');
    if (result.items.length) render(result);
    else showBlankDiagram();
  } else {
    if (!svg) {
      stage.replaceChildren();
      paragraph(stage, 'Fix the source errors to display the diagram.', 'empty-drawing');
    }
    status(svg ? 'Showing the last valid diagram. Diagram editing is paused.' : 'Open Source to fix the diagram.');
  }
  updateControls();
  return valid;
}

function syncSourceInput() {
  if (sourceInput.value !== draft.replace(/\r\n?/g, '\n')) sourceInput.value = draft;
}

function adoptDisk(source, result) {
  base = draft = source;
  revision += 1;
  history = [source];
  historyIndex = 0;
  manualDraft = false;
  typing = false;
  saveError = '';
  syncSourceInput();
  refresh(result);
}

function clearCompileTimer() {
  window.clearTimeout(compileTimer);
  compileTimer = undefined;
}

function setDraft(source, result) {
  clearCompileTimer();
  draft = source;
  saveError = '';
  syncSourceInput();
  refresh(result);
  rememberDocument(true);
}

function record(source, replace = false) {
  if (replace) history[historyIndex] = source;
  else if (history[historyIndex] !== source) {
    history.splice(historyIndex + 1, Infinity, source);
    historyIndex += 1;
  }
}

function commitVisual(operation, selection = selected) {
  if (!canEdit()) throw new Error('Resolve the file or source issues before editing the diagram.');
  const stripped = draft.replace(/^\uFEFF/, '');
  const changed = draft.slice(0, draft.length - stripped.length) + operation(stripped);
  if (changed === draft) return;
  const result = compileSource(changed, { interactive: true });
  if (!result.ok) throw new Error(result.diagnostics.find((diagnostic) => diagnostic.severity === 'error')?.message
    ?? 'This edit could not be applied.');
  selected = selection;
  typing = false;
  record(changed);
  setDraft(changed, result);
  if (!manualDraft && documentMode === 'linked') void save();
}

function goHistory(offset) {
  const next = historyIndex + offset;
  if (!ready || onHome || diskConflict !== null || next < 0 || next >= history.length) return;
  finishPointer(false);
  historyIndex = next;
  typing = false;
  setDraft(history[next]);
  if (!manualDraft && documentMode === 'linked') void save();
}

async function save() {
  if (documentMode === 'copy' && ready) {
    saveSourceCopy(filename);
    return;
  }
  if (compileTimer) {
    clearCompileTimer();
    refresh();
  }
  if (saving) {
    saveQueued = canEdit();
    return;
  }
  if (!canSave()) return;
  saving = true;
  updateControls();
  try {
    do {
      saveQueued = false;
      const snapshot = draft;
      const response = await fetch('/save', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ base, source: snapshot }),
      });
      if (response.status === 409) {
        receiveConflict(await responseText(response));
        break;
      }
      if (!response.ok) throw new Error(await responseText(response));
      base = snapshot;
      revision += 1;
      if (draft === snapshot) manualDraft = false;
      saveError = '';
      connected = true;
    } while (saveQueued && canSave());
  } catch (error) {
    saveError = error.message;
    status(error.message + ' Your draft is still open. Use Save to retry.');
  } finally {
    saving = false;
    updateControls();
  }
}

function receiveConflict(source, result = compileSource(source, { interactive: true })) {
  finishPointer(false);
  clearCompileTimer();
  diskConflict = source;
  diskDiagnostics = result.ok ? null : result.diagnostics;
  const message = 'File changed on disk. Editing and saving are paused.'
    + (result.ok ? '' : ' The disk version has errors.');
  $('file-notice-text').textContent = message;
  $('file-notice').hidden = onHome;
  if ($('conflict-dialog').open) $('conflict-disk').value = source;
  if (diskDiagnostics) showDiagnostics(diskDiagnostics, true);
  else if (valid) showDiagnostics([]);
  updateControls();
}

function reviewConflict() {
  if (diskConflict === null) return;
  $('conflict-draft').value = draft;
  $('conflict-disk').value = diskConflict;
  if (!$('conflict-dialog').open) $('conflict-dialog').showModal();
}

function loadDisk() {
  if (diskConflict === null) return;
  const latest = diskConflict;
  diskConflict = diskDiagnostics = null;
  $('file-notice').hidden = true;
  $('conflict-dialog').close();
  adoptDisk(latest);
  if (!valid) openSource();
}

async function checkDisk() {
  if (!ready || documentMode !== 'linked' || saving || checkingDisk || pointer) return;
  checkingDisk = true;
  const expected = revision;
  try {
    const latest = await get('/source');
    if (saving || revision !== expected || pointer) return;
    if (!connected) {
      connected = true;
      status('Reconnected to the file.');
    }
    if (diskConflict !== null) {
      if (latest !== diskConflict) receiveConflict(latest);
    } else if (latest !== base) {
      const result = compileSource(latest, { interactive: true });
      if (result.ok && (draft === base || draft === latest)) {
        adoptDisk(latest, result);
        status('Reloaded the file from disk.');
      } else {
        receiveConflict(latest, result);
      }
    }
  } catch (error) {
    if (revision !== expected) return;
    connected = false;
    status(error.message + ' Your draft is still open.');
  } finally {
    checkingDisk = false;
    updateControls();
  }
}

function openSource(open = true) {
  $('source-panel').hidden = !open;
  $('source-toggle').setAttribute('aria-expanded', open);
  if (fitMode) fitDiagram();
}

function jumpTo(textarea, line, start = 0, end = undefined) {
  const lines = textarea.value.split('\n');
  const current = lines[line - 1] ?? '';
  const column = (byte) => new TextDecoder().decode(new TextEncoder().encode(current).slice(0, byte)).length;
  const offset = lines.slice(0, line - 1).reduce((count, text) => count + text.length + 1, 0);
  textarea.focus();
  textarea.setSelectionRange(offset + column(start), offset + (end == null ? current.length : column(end)));
  textarea.scrollTop = Math.max(0, (line - 3) * parseFloat(getComputedStyle(textarea).lineHeight));
  textarea.scrollLeft = 0;
}

function render(result) {
  const scroll = [canvas.scrollLeft, canvas.scrollTop];
  const initial = !svg;
  stage.innerHTML = result.svg;
  svg = stage.querySelector('svg');
  svg.dataset.grid = result.grid;
  gridOrigin = result.origin;
  items = new Map(result.items.map((item) => [item.id, item]));
  targets = new Map();
  for (const layer of svg.children) {
    if (!['frames', 'lines', 'signals', 'symbols', 'labels', 'notes'].includes(layer.id)) continue;
    for (const original of [...layer.children]) {
      const owner = original.dataset.owner;
      const item = items.get(owner ?? original.id);
      if (!item) continue;
      const targetsForItem = targets.get(item.id) ?? [];
      targets.set(item.id, targetsForItem);
      markTarget(original, item);
      targetsForItem.push(original);
      if (!owner) {
        original.setAttribute('tabindex', '0');
        original.setAttribute('role', 'button');
        original.setAttribute('aria-label', item.id + ' ' + item.kind);
      }
      const hit = hitArea(original, item, layer.id, Boolean(owner));
      markTarget(hit, item);
      targetsForItem.push(hit);
      original.before(hit);
    }
  }
  if (selected && !items.has(selected)) selected = null;
  select(selected);
  if (initial || fitMode) fitDiagram();
  else {
    applyZoom();
    [canvas.scrollLeft, canvas.scrollTop] = scroll;
  }
}

function movable(item) {
  return Boolean(item.position && !item.module);
}

function markTarget(element, item) {
  element.dataset.target = item.id;
  element.classList.add('editor-target');
  if (movable(item)) element.classList.add('editor-movable');
}

function hitArea(element, item, layer, label) {
  if (element.localName === 'polyline') {
    const line = document.createElementNS(svgNS, 'polyline');
    line.setAttribute('points', element.getAttribute('points'));
    line.style.cssText = 'stroke:transparent;stroke-width:11;vector-effect:non-scaling-stroke;fill:none;pointer-events:stroke';
    return line;
  }
  const position = item.position;
  const usePosition = layer === 'symbols' && position && !label;
  const box = usePosition
    ? { x: position.x - position.w / 2, y: position.y - position.h / 2, width: position.w, height: position.h }
    : element.getBBox();
  const pad = layer === 'frames' && !label ? 0 : 4;
  const hit = document.createElementNS(svgNS, 'rect');
  for (const [name, value] of Object.entries({
    x: box.x - pad, y: box.y - pad, width: box.width + 2 * pad, height: box.height + 2 * pad,
  })) hit.setAttribute(name, value);
  if (!usePosition && element.hasAttribute('transform')) {
    hit.setAttribute('transform', element.getAttribute('transform'));
  }
  hit.classList.add('editor-hit');
  return hit;
}

function select(id, reveal = false) {
  for (const element of targets.get(selected) ?? []) {
    element.classList.remove('editor-selected');
    if (element.hasAttribute('role')) element.setAttribute('aria-pressed', 'false');
  }
  selected = id;
  for (const element of targets.get(selected) ?? []) {
    if (!element.style.pointerEvents) element.classList.add('editor-selected');
    if (element.hasAttribute('role')) element.setAttribute('aria-pressed', 'true');
  }
  if (reveal) targets.get(id)?.find((element) => element.hasAttribute('role'))
    ?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
  showInspector(items.get(selected));
}

function paragraph(container, text, className = '') {
  const line = document.createElement('p');
  line.className = className;
  line.textContent = text;
  container.append(line);
}

function makeButton(text, callback, { edit = false, link = false } = {}) {
  const button = document.createElement('button');
  button.type = 'button';
  button.textContent = text;
  button.addEventListener('click', callback);
  if (link) button.className = 'link';
  if (edit) {
    button.dataset.edit = '';
    button.disabled = !canEdit();
  }
  return button;
}

function showInspector(item) {
  const panel = $('selection');
  panel.replaceChildren();
  if (!item) {
    paragraph(panel, 'Select a symbol, line, or module frame.', 'muted');
    return;
  }
  const name = document.createElement('h3');
  name.textContent = item.id;
  panel.append(name);
  paragraph(panel, [item.kind[0].toUpperCase() + item.kind.slice(1), item.detail?.replaceAll('_', ' ')].filter(Boolean).join(' · '), 'muted');
  if (item.label && item.label !== item.id) paragraph(panel, item.label);

  if (item.module) {
    paragraph(panel, 'Managed by module');
    panel.append(makeButton('Select ' + item.module + ' frame', () => select(item.module, true), { link: true }));
  } else if (item.position) {
    paragraph(panel, item.position.pinned
      ? 'Pinned (' + Math.round(item.position.gridX) + ', ' + Math.round(item.position.gridY) + ')'
      : 'Automatic position');
  }

  const actions = document.createElement('div');
  actions.className = 'actions';
  actions.append(makeButton('Properties', () => authoring.properties(item), { edit: true }));
  actions.append(makeButton('Delete', () => authoring.remove(item), { edit: true }));
  actions.append(makeButton('View source', () => {
    openSource();
    if (diskConflict === null && valid) jumpTo(sourceInput, item.line);
    else sourceInput.focus();
  }));
  actions.append(makeButton('Rename tag', () => editField(item, true), { edit: true }));
  if (item.kind !== 'junction') {
    actions.append(makeButton(item.kind === 'note' ? 'Edit text' : 'Edit label', () => editField(item, false), { edit: true }));
  }
  if (movable(item) && item.position.pinned) {
    actions.append(makeButton('Reset to automatic', () => {
      try { commitVisual((source) => reset_position(source, item.id)); }
      catch (error) { status(error.message); }
    }, { edit: true }));
  }
  panel.append(actions);

  if (item.ports.length) {
    paragraph(panel, 'Ports', 'muted');
    const list = document.createElement('ul');
    for (const port of item.ports) {
      const row = document.createElement('li');
      const endpoint = item.id + '.' + port.name;
      row.append(makeButton(port.name + (port.side ? ' · ' + port.side : ''), () => openConnect(endpoint), { link: true, edit: true }));
      list.append(row);
    }
    panel.append(list);
  }
  if (item.ends) {
    paragraph(panel, 'Endpoints', 'muted');
    panel.append(makeButton(item.ends.from, () => select(item.ends.fromId, true), { link: true }));
    panel.append(' → ');
    if (item.ends.to) panel.append(makeButton(item.ends.to, () => select(item.ends.toId, true), { link: true }));
    else panel.append('Open end');
  } else {
    const links = [...items.values()].filter((other) => other.ends
      && (other.ends.fromId === item.id || other.ends.toId === item.id));
    if (links.length) {
      paragraph(panel, 'Connections', 'muted');
      const list = document.createElement('ul');
      for (const other of links) {
        const row = document.createElement('li');
        row.append(makeButton(other.id + ' · ' + other.ends.from + ' → ' + (other.ends.to ?? 'open end'),
          () => select(other.id, true), { link: true }));
        list.append(row);
      }
      panel.append(list);
    }
  }
}

function applyZoom() {
  svg.style.width = Number(svg.getAttribute('width')) * zoom + 'px';
  svg.style.height = Number(svg.getAttribute('height')) * zoom + 'px';
  $('zoom-level').textContent = Math.round(100 * zoom) + '%';
  authoring?.paintTool();
}

function fitDiagram() {
  if (!svg || onHome) return;
  fitMode = true;
  zoom = Math.min(1,
    Math.max(1, canvas.offsetWidth - 48) / Number(svg.getAttribute('width')),
    Math.max(1, canvas.offsetHeight - 48) / Number(svg.getAttribute('height')));
  applyZoom();
  canvas.scrollLeft = canvas.scrollTop = 0;
}

function zoomBy(factor, clientX, clientY) {
  if (!svg || pointer) return;
  const viewport = canvas.getBoundingClientRect();
  const x = clientX ?? viewport.left + canvas.clientWidth / 2;
  const y = clientY ?? viewport.top + canvas.clientHeight / 2;
  const before = svg.getBoundingClientRect();
  const svgX = (x - before.left) / zoom;
  const svgY = (y - before.top) / zoom;
  fitMode = false;
  zoom = Math.min(4, Math.max(Math.min(zoom, 0.02), zoom * factor));
  applyZoom();
  const after = svg.getBoundingClientRect();
  canvas.scrollLeft += after.left + svgX * zoom - x;
  canvas.scrollTop += after.top + svgY * zoom - y;
}

function svgPoint(event) {
  return new DOMPoint(event.clientX, event.clientY).matrixTransform(svg.getScreenCTM().inverse());
}

function pointerDown(event) {
  if (pointer) return;
  if (event.button === 1 || (event.button === 0 && spaceHeld)) {
    pointer = { pan: true, id: event.pointerId, x: event.clientX, y: event.clientY,
      left: canvas.scrollLeft, top: canvas.scrollTop };
    canvas.classList.add('panning');
  } else if (event.button === 0) {
    if (authoring?.pointerDown(event) || !svg) return;
    const target = event.target.closest('[data-target]');
    const item = items.get(target?.dataset.target);
    select(item?.id ?? null);
    if (!item || !movable(item) || !canEdit()) return;
    const group = [item.id, ...[...items.values()].filter((other) => other.module === item.id).map((other) => other.id)];
    const visuals = group.flatMap((id) => targets.get(id) ?? []);
    pointer = {
      id: event.pointerId, item, x: event.clientX, y: event.clientY, anchor: svgPoint(event),
      visuals: visuals.map((element) => [element, element.getAttribute('transform')]),
      active: false, grid: Number(svg.dataset.grid),
    };
    visuals.find((element) => element.hasAttribute('role'))?.focus({ preventScroll: true });
  } else return;
  canvas.setPointerCapture(event.pointerId);
  event.preventDefault();
}

function pointerMove(event) {
  if (!pointer || pointer.id !== event.pointerId) return;
  const dx = event.clientX - pointer.x;
  const dy = event.clientY - pointer.y;
  if (pointer.pan) {
    canvas.scrollLeft = pointer.left - dx;
    canvas.scrollTop = pointer.top - dy;
    return;
  }
  if (!pointer.active && Math.hypot(dx, dy) < 5) return;
  pointer.active = true;
  canvas.classList.add('editor-dragging');
  const place = pointer.item.position;
  const point = svgPoint(event);
  const x = (point.x - pointer.anchor.x) / pointer.grid;
  const y = (point.y - pointer.anchor.y) / pointer.grid;
  pointer.gx = Math.round(place.gridX + x);
  pointer.gy = Math.round(place.gridY + y);
  // A move within the original grid cell should leave an automatic item automatic.
  pointer.changed = pointer.gx !== Math.round(place.gridX) || pointer.gy !== Math.round(place.gridY);
  for (const [element, original] of pointer.visuals) {
    const sx = pointer.changed ? (pointer.gx - place.gridX) * pointer.grid : 0;
    const sy = pointer.changed ? (pointer.gy - place.gridY) * pointer.grid : 0;
    element.setAttribute('transform', 'translate(' + sx + ',' + sy + ') ' + (original ?? ''));
  }
}

function finishPointer(apply) {
  if (!pointer) return;
  const current = pointer;
  pointer = null;
  if (canvas.hasPointerCapture(current.id)) canvas.releasePointerCapture(current.id);
  canvas.classList.remove('panning', 'editor-dragging');
  if (current.pan) return;
  for (const [element, original] of current.visuals) {
    if (original == null) element.removeAttribute('transform');
    else element.setAttribute('transform', original);
  }
  if (!apply || !current.changed || !canEdit()) return;
  try {
    const expected = new DOMPoint(
      current.item.position.x + (current.gx - current.item.position.gridX) * current.grid,
      current.item.position.y + (current.gy - current.item.position.gridY) * current.grid,
    ).matrixTransform(svg.getScreenCTM());
    fitMode = false;
    commitVisual((source) => move_node(source, current.item.id, current.gx, current.gy));
    const landed = items.get(current.item.id)?.position;
    if (landed) {
      const screen = new DOMPoint(landed.x, landed.y).matrixTransform(svg.getScreenCTM());
      canvas.scrollLeft += screen.x - expected.x;
      canvas.scrollTop += screen.y - expected.y;
    }
  } catch (error) {
    status(error.message);
  }
}

function editField(item, rename) {
  editAction = { item, rename };
  const title = rename ? 'Rename tag' : item.kind === 'note' ? 'Edit note text' : 'Edit label';
  $('edit-title').textContent = title;
  $('edit-field-name').textContent = rename ? 'Tag' : item.kind === 'note' ? 'Text' : 'Label';
  $('edit-value').value = rename ? item.id : item.label ?? '';
  $('edit-error').hidden = true;
  $('edit-dialog').showModal();
  $('edit-value').focus();
  if (rename) $('edit-value').select();
}

function openConnect(from) {
  if (!canEdit()) return;
  $('connection-kind').value = 'line';
  populateConnection(from);
  $('connect-dialog').showModal();
  $(from ? 'connect-to' : 'connect-from').focus();
}

function populateConnection(from) {
  const kind = $('connection-kind').value;
  const styles = kind === 'signal' ? catalog.signal.type : catalog.line.class;
  $('connection-style').replaceChildren(...styles.map((style) => new Option(style, style)));
  const endpoints = authoring.endpoints(kind).map((port) => port.id);
  for (const [select, label] of [[$('connect-from'), 'Choose a source'], [$('connect-to'), 'Choose a destination']]) {
    const prompt = new Option(label, '');
    prompt.disabled = true;
    select.replaceChildren(prompt, ...endpoints.map((port) => new Option(port, port)));
    select.value = '';
  }
  $('connect-from').value = from ?? '';
  $('line-id').value = authoring.nextId(kind === 'signal' ? 'S' : 'L');
  $('connect-error').hidden = true;
  updateConnectionOptions();
}

function updateConnectionOptions() {
  const from = $('connect-from').value;
  const to = $('connect-to');
  if (to.value === from) to.value = '';
  for (const option of to.options) option.disabled = !option.value || option.value === from;
}

function formError(id, message) {
  $(id).textContent = message;
  $(id).hidden = false;
}

function readExportSettings() {
  return {
    legend: $('export-legend').checked,
    table: $('export-table').checked,
    title: $('export-name').value.trim() || null,
    footers: $('export-footer').value.split('\n').map((line) => line.trim()).filter(Boolean),
  };
}

function fillExportSettings() {
  $('export-legend').checked = Boolean(exportSettings.legend);
  $('export-table').checked = Boolean(exportSettings.table);
  $('export-name').value = exportSettings.title ?? '';
  $('export-footer').value = (exportSettings.footers ?? []).join('\n');
}

function exportPreview() {
  if (exportUrl) URL.revokeObjectURL(exportUrl);
  exportUrl = undefined;
  $('download').disabled = true;
  const options = readExportSettings();
  try {
    const result = compileSource(draft, options);
    if (!result.ok) throw new Error('Fix the source errors to export this diagram.');
    exportUrl = URL.createObjectURL(new Blob([result.svg], { type: 'image/svg+xml;charset=utf-8' }));
    $('export-image').src = exportUrl;
    $('download').disabled = false;
    $('export-error').hidden = true;
  } catch (error) {
    $('export-image').removeAttribute('src');
    formError('export-error', error.message);
  }
}

function keyDown(event) {
  if (document.querySelector('dialog[open]')) return;
  if (!onHome && authoring?.keyDown(event)) return;
  if (event.key === 'Escape' && pointer) {
    finishPointer(false);
    event.preventDefault();
  }
  if (controlKeys(event) && event.key.toLowerCase() === 's') {
    if (!onHome) {
      event.preventDefault();
      void save();
    }
  }
  if (controlKeys(event) && event.key.toLowerCase() === 'o' && !$('open-file').disabled) {
    event.preventDefault();
    $('file-picker').click();
  }
  if (onHome) return;
  if (controlKeys(event) && event.key.toLowerCase() === 'k' && !$('find').disabled) {
    event.preventDefault();
    openFind();
  }
  if (event.target === sourceInput) return;
  if (controlKeys(event) && ['z', 'y'].includes(event.key.toLowerCase())) {
    event.preventDefault();
    goHistory(event.shiftKey || event.key.toLowerCase() === 'y' ? 1 : -1);
  }
  if (event.code === 'Space' && (event.target === document.body || event.target === canvas)) {
    event.preventDefault();
    spaceHeld = true;
  }
  if ((event.key === 'Enter' || event.code === 'Space') && event.target.dataset?.target) {
    event.preventDefault();
    select(event.target.dataset.target);
    spaceHeld = event.code === 'Space';
  }
}

function bindControls() {
  $('undo').addEventListener('click', () => goHistory(-1));
  $('redo').addEventListener('click', () => goHistory(1));
  $('save').addEventListener('click', () => void save());
  $('fit').addEventListener('click', fitDiagram);
  $('zoom-in').addEventListener('click', () => zoomBy(1.25));
  $('zoom-out').addEventListener('click', () => zoomBy(0.8));
  $('source-toggle').addEventListener('click', () => {
    const open = $('source-panel').hidden;
    openSource(open);
    if (open) sourceInput.focus();
  });
  $('close-source').addEventListener('click', () => {
    openSource(false);
    $('source-toggle').focus();
  });
  $('review-conflict').addEventListener('click', reviewConflict);
  $('load-disk').addEventListener('click', () => {
    if (draft !== base && draft !== diskConflict) reviewConflict();
    else loadDisk();
  });
  $('review-load').addEventListener('click', loadDisk);
  $('connect').addEventListener('click', () => openConnect());
  $('connect-from').addEventListener('change', updateConnectionOptions);
  $('connection-kind').addEventListener('change', () => populateConnection());
  $('find').addEventListener('click', openFind);
  $('find-query').addEventListener('input', renderFind);
  $('find-query').addEventListener('keydown', (event) => {
    if (event.key === 'Enter') $('find-results').querySelector('button')?.click();
  });
  $('show-issues').addEventListener('click', () => toggleIssues());
  $('issue-filter').addEventListener('change', () => {
    renderIssues();
    if (fitMode) fitDiagram();
  });
  $('connect-form').addEventListener('submit', (event) => {
    event.preventDefault();
    const id = $('line-id').value.trim();
    try {
      commitVisual((source) => create_connection(
        source, id, $('connection-kind').value, $('connection-style').value,
        $('connect-from').value, $('connect-to').value,
      ), id);
      $('connect-dialog').close();
    } catch (error) {
      formError('connect-error', error.message);
    }
  });
  $('edit-form').addEventListener('submit', (event) => {
    event.preventDefault();
    const { item, rename } = editAction;
    const value = $('edit-value').value;
    try {
      if (rename) {
        const tag = value.trim();
        commitVisual((source) => rename_tag(source, item.id, tag), tag);
      } else {
        commitVisual((source) => set_label(source, item.id, value), item.id);
      }
      $('edit-dialog').close();
    } catch (error) {
      formError('edit-error', error.message);
    }
  });
  for (const button of document.querySelectorAll('[data-close]')) {
    button.addEventListener('click', () => $(button.dataset.close).close());
  }

  $('export').addEventListener('click', () => {
    fillExportSettings();
    $('export-dialog').showModal();
    exportPreview();
  });
  $('export-form').addEventListener('input', () => {
    exportSettings = readExportSettings();
    if (documentMode === 'linked') {
      try { library.linkedExport(linkedPath, exportSettings); }
      catch { flagStorageProblem(); }
    } else {
      rememberDocument(true);
    }
    exportPreview();
  });
  $('export-form').addEventListener('submit', (event) => {
    event.preventDefault();
    if (!exportUrl) return;
    downloadFile(exportUrl, filename.replace(/\.pid$/i, '') + '.svg');
  });
  $('export-dialog').addEventListener('close', () => {
    if (exportUrl) URL.revokeObjectURL(exportUrl);
    exportUrl = undefined;
    $('export-image').removeAttribute('src');
  });

  sourceInput.addEventListener('input', () => {
    if (!ready || diskConflict !== null) return;
    const crlf = draft.includes('\r\n') && !/(^|[^\r])\n/.test(draft);
    draft = crlf ? sourceInput.value.replaceAll('\n', '\r\n') : sourceInput.value;
    manualDraft = true;
    saveError = '';
    record(draft, typing);
    typing = true;
    rememberDocument(true);
    clearCompileTimer();
    compileTimer = window.setTimeout(() => {
      compileTimer = undefined;
      try {
        refresh();
        rememberDocument(true);
      } catch (error) {
        valid = false;
        status(error.message);
        updateControls();
      }
    }, 160);
    updateControls();
  });
  sourceInput.addEventListener('blur', () => { typing = false; });

  canvas.addEventListener('pointerdown', pointerDown);
  canvas.addEventListener('pointermove', pointerMove);
  canvas.addEventListener('pointerup', (event) => {
    if (pointer?.id === event.pointerId) finishPointer(true);
  });
  canvas.addEventListener('lostpointercapture', (event) => {
    if (pointer?.id === event.pointerId) finishPointer(false);
  });
  canvas.addEventListener('wheel', (event) => {
    if (!controlKeys(event)) return;
    event.preventDefault();
    zoomBy(Math.exp(-event.deltaY * 0.0015), event.clientX, event.clientY);
  }, { passive: false });
  document.addEventListener('keydown', keyDown);
  document.addEventListener('keyup', (event) => {
    if (event.code === 'Space') spaceHeld = false;
  });
  window.addEventListener('blur', () => {
    spaceHeld = false;
    finishPointer(false);
  });
  window.addEventListener('beforeunload', (event) => {
    const linked = activeId !== linkedId && openDocuments.get(linkedId);
    const dirty = ready && draft !== base && (documentMode === 'linked' || storageProblem);
    const inactiveDraft = storageProblem && [...openDocuments.values()].some((doc) => doc.source !== doc.base);
    if (dirty || inactiveDraft || (linked && linked.source !== linked.base)) {
      event.preventDefault();
      event.returnValue = '';
    }
  });
  window.addEventListener('resize', () => {
    if (fitMode) fitDiagram();
  });
}

function openFind() {
  if ($('find').disabled) return;
  $('find-query').value = '';
  renderFind();
  $('find-dialog').showModal();
  $('find-query').focus();
}

function renderFind() {
  const query = $('find-query').value.trim().toLowerCase();
  const results = $('find-results');
  results.replaceChildren();
  const matches = [...items.values()].filter((item) =>
    [item.id, item.label, item.detail, item.kind].join(' ').toLowerCase().includes(query));
  for (const item of matches) {
    const text = [item.id, item.label === item.id ? '' : item.label, item.kind].filter(Boolean).join(' · ');
    results.append(makeButton(text, () => {
      $('find-dialog').close();
      $('inspector').hidden = false;
      select(item.id, true);
      if (!targets.has(item.id)) {
        openSource();
        jumpTo(sourceInput, item.line);
      }
    }));
  }
  if (!matches.length) paragraph(results, 'No matching tags.', 'muted');
}

function gridPoint(event) {
  const rect = canvas.getBoundingClientRect();
  const location = new DOMPoint(event?.clientX ?? (rect.left + rect.width / 2),
    event?.clientY ?? (rect.top + rect.height / 2));
  const point = svg
    ? location.matrixTransform(svg.getScreenCTM().inverse())
    : { x: location.x - rect.left, y: location.y - rect.top };
  const scale = Number(svg?.dataset.grid ?? settings.grid ?? 80);
  const origin = svg ? gridOrigin : { x: 0, y: 0 };
  return { x: Math.round((point.x - origin.x) / scale), y: Math.round((point.y - origin.y) / scale) };
}

function showBlankDiagram() {
  svg = undefined;
  items.clear();
  targets.clear();
  selected = null;
  showInspector();
  $('zoom-level').textContent = '—';
  const empty = document.createElement('div');
  empty.className = 'empty-drawing';
  const heading = document.createElement('h2');
  heading.textContent = 'Blank diagram';
  empty.append(heading);
  paragraph(empty, 'Choose a symbol and click the canvas to place it.', 'muted');
  empty.append(makeButton('Browse symbols', () => authoring.showPalette(true)));
  empty.append(makeButton('Open source', () => {
    openSource();
    sourceInput.focus();
  }));
  stage.replaceChildren(empty);
}

function showWorkspace(home) {
  onHome = home;
  finishPointer(false);
  if (home) authoring?.cancel();
  $('welcome').hidden = !home;
  $('editor-workspace').hidden = home;
  $('document-header').hidden = home;
  $('document-actions').hidden = home;
  $('file-notice').hidden = home || diskConflict === null;
  $('status').hidden = home;
  $('home-button').setAttribute('aria-pressed', home);
  $('resume-document').hidden = !ready;
  $('resume-name').textContent = filename ?? '';
  $('linked-file').hidden = !linkedPath || (ready && documentMode === 'linked');
  document.title = home ? 'P&ID workspace · pidboy' : filename + ' · pidboy';
  renderTabs();
  if (home) renderLibrary();
  if (!home && fitMode) fitDiagram();
  updateControls();
}

function setDocumentName(name) {
  filename = name;
  $('filename').textContent = name;
  $('filename').title = documentMode === 'linked' ? linkedPath : name;
  $('resume-name').textContent = name;
  document.title = name + ' · pidboy';
}

function workspaceError(message) {
  if (!onHome) status(message);
  $('welcome-error').textContent = message;
  $('welcome-error').hidden = !message;
}

function flagStorageProblem() {
  if (storageProblem) return;
  storageProblem = 'Browser draft storage is unavailable or full. Download your source to keep a copy.';
  $('storage-note').textContent = storageProblem;
  $('storage-note').hidden = false;
  status(storageProblem);
}

function rememberDocument(persist = false) {
  if (!ready || !activeId) return;
  const state = {
    id: activeId, name: filename, mode: documentMode, source: draft, base, downloaded,
    goodSource, manualDraft, diskConflict, diskDiagnostics, history, historyIndex, storageVersion,
    exportSettings, storageSignature, sourceOpen: !$('source-panel').hidden,
    paletteOpen: !$('palette').hidden, issuesOpen: !$('issue-panel').hidden, selection: selected,
  };
  if (persist && documentMode === 'copy') {
    const entry = {
      id: activeId, name: filename, source: draft, base, downloaded,
      goodSource: goodSource !== draft ? goodSource : null, exportSettings,
    };
    const signature = JSON.stringify(entry);
    if (signature !== storageSignature) {
      try {
        let saved = library.store('diagram', entry, storageVersion);
        if (!saved) {
          openDocuments.delete(activeId);
          activeId = entry.id = state.id = crypto.randomUUID();
          setDocumentName(filename.replace(/\.pid$/i, '') + ' (recovered).pid');
          state.name = entry.name = filename;
          saved = library.store('diagram', entry);
          status('Another tab changed this draft. Your edits are open as a recovered copy.');
        }
        state.storageVersion = storageVersion = saved.version;
        state.storageSignature = storageSignature = JSON.stringify(entry);
      } catch {
        flagStorageProblem();
      }
    }
  }
  openDocuments.set(state.id, state);
  if (state.id !== renderTabs.lastId) renderTabs();
}

function renderTabs() {
  const panel = $('document-tabs');
  panel.replaceChildren();
  panel.hidden = !openDocuments.size;
  renderTabs.lastId = activeId;
  for (const [id, doc] of openDocuments) {
    const tab = document.createElement('div');
    tab.className = 'document-tab';
    const button = makeButton(doc.name, () => activateDocument(id));
    button.dataset.documentId = id;
    button.title = doc.name;
    if (id === activeId && !onHome) button.setAttribute('aria-current', 'page');
    const close = makeButton('×', () => closeDocument(id));
    close.setAttribute('aria-label', 'Close ' + doc.name);
    tab.append(button, close);
    panel.append(tab);
  }
}

function renderLibrary() {
  try {
    for (const [kind, section, list] of [
      ['diagram', 'recent-section', 'recent-list'], ['template', 'template-section', 'template-list'],
    ]) {
      const entries = library.entries(kind);
      const target = $(list);
      target.replaceChildren();
      $(section).hidden = !entries.length;
      for (const entry of entries) {
        const row = document.createElement('li');
        const open = makeButton(entry.name, () => {
          if (kind === 'template') {
            switchDocument(templateFilename(entry.name), entry.source, 'copy');
          } else if (openDocuments.has(entry.id)) {
            activateDocument(entry.id);
          } else {
            openDocuments.set(entry.id, {
              ...entry, mode: 'copy', storageVersion: entry.version,
              history: [entry.source], historyIndex: 0,
            });
            activateDocument(entry.id);
          }
        });
        row.append(open);
        const remove = makeButton('Remove', () => {
          if (!window.confirm('Remove ' + entry.name + ' from this browser workspace?')) return;
          try {
            library.forget(kind, entry.id);
            renderLibrary();
          } catch { flagStorageProblem(); }
        });
        remove.disabled = kind === 'diagram' && openDocuments.has(entry.id);
        remove.setAttribute('aria-label', 'Remove ' + entry.name);
        row.append(remove);
        target.append(row);
      }
    }
  } catch {
    flagStorageProblem();
  }
}

function templateFilename(name) {
  return name.replace(/[\\/]/g, '-').replace(/\.pid$/i, '') + '.pid';
}

function switchDocument(name, source, mode) {
  if (saving) {
    workspaceError('Wait for the current save to finish before opening another diagram.');
    return false;
  }
  if (mode === 'linked' && openDocuments.has(linkedId)) return activateDocument(linkedId);
  if (mode === 'copy') {
    const stem = name.replace(/\.pid$/i, '');
    const existing = new Set([...openDocuments.values()].map((doc) => doc.name));
    for (let number = 2; existing.has(name); number += 1) name = stem + '-' + number + '.pid';
  }
  const id = mode === 'linked' ? linkedId : crypto.randomUUID();
  let options = {};
  if (mode === 'linked') {
    try { options = library.linkedExport(linkedPath); }
    catch { flagStorageProblem(); }
  }
  openDocuments.set(id, {
    id, name, source, mode, base: source, history: [source], historyIndex: 0, exportSettings: options,
    paletteOpen: !source.trim(), storageVersion: null,
  });
  return activateDocument(id);
}

function activateDocument(id) {
  const state = openDocuments.get(id);
  if (!state) return false;
  if (id === activeId && ready) {
    showWorkspace(false);
    return true;
  }
  if (saving) {
    workspaceError('Wait for the current save to finish before switching diagrams.');
    return false;
  }
  const compileResult = compileSource(state.source, { interactive: true });
  finishPointer(false);
  authoring.cancel();
  rememberDocument(true);
  clearCompileTimer();
  revision += 1;
  saveQueued = false;
  saveError = '';
  connected = true;
  valid = false;
  svg = undefined;
  items.clear();
  targets.clear();
  selected = state.selection ?? null;
  fitMode = true;
  base = state.base ?? state.source;
  draft = state.source;
  downloaded = Boolean(state.downloaded);
  history = state.history;
  historyIndex = state.historyIndex;
  typing = false;
  manualDraft = Boolean(state.manualDraft);
  goodSource = state.goodSource ?? null;
  diskConflict = state.diskConflict ?? null;
  diskDiagnostics = state.diskDiagnostics ?? null;
  documentMode = state.mode;
  activeId = id;
  storageVersion = state.storageVersion ?? null;
  storageSignature = state.storageSignature ?? '';
  exportSettings = state.exportSettings ?? {};
  $('zoom-level').textContent = '—';
  stage.replaceChildren();
  showInspector();
  diagnostics = [];
  ready = true;
  setDocumentName(state.name);
  $('save').textContent = documentMode === 'copy' ? 'Download .pid' : 'Save';
  workspaceError('');
  showWorkspace(false);
  openSource(Boolean(state.sourceOpen) || !compileResult.ok);
  authoring.showPalette(Boolean(state.paletteOpen), false);
  toggleIssues(Boolean(state.issuesOpen), false);
  syncSourceInput();
  if (!compileResult.ok && goodSource != null) {
    const previous = compileSource(goodSource, { interactive: true });
    if (previous.ok && previous.items.length) render(previous);
  }
  refresh(compileResult);
  if (diskConflict !== null) receiveConflict(diskConflict);
  rememberDocument(true);

  if (!valid) sourceInput.focus();
  else if (!$('palette').hidden && !compileResult.items.length) $('palette-search').focus();
  else if (svg) $('fit').focus();
  else canvas.focus();
  if (documentMode === 'linked') void checkDisk();
  return true;
}

function closeDocument(id = activeId) {
  const doc = openDocuments.get(id);
  if (!doc || (id === activeId && saving)) return;
  if (id === activeId) rememberDocument(true);
  const current = openDocuments.get(id);
  if (!current) return;
  if (current.mode === 'linked' && current.source !== current.base
      && !window.confirm('Close this linked diagram and discard your unsaved changes?')) return;
  if (current.mode === 'copy' && storageProblem
      && !window.confirm('Close this diagram? Browser draft storage is unavailable.')) return;
  openDocuments.delete(id);
  if (id === activeId) {
    ready = false;
    activeId = null;
    clearCompileTimer();
    authoring.cancel();
    revision += 1;
    const remaining = [...openDocuments.keys()].at(-1);
    if (remaining && !onHome) activateDocument(remaining);
    else {
      filename = undefined;
      showWorkspace(true);
    }
  } else {
    renderTabs();
    if (onHome) renderLibrary();
  }
}

function downloadFile(url, name) {
  const link = document.createElement('a');
  link.href = url;
  link.download = name;
  link.click();
}

function saveSourceCopy(name) {
  const url = URL.createObjectURL(new Blob([draft], { type: 'text/plain;charset=utf-8' }));
  downloadFile(url, name);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
  if (documentMode === 'copy') {
    base = draft;
    downloaded = true;
    setDocumentName(name);
    rememberDocument(true);
    renderTabs();
    updateControls();
  }
  status('Source download started.');
}

function fileName(path) {
  return path.split(/[\\/]/).pop();
}

function bindWorkspace() {
  bindMenus($);
  $('home-button').addEventListener('click', () => {
    rememberDocument(true);
    showWorkspace(true);
    $('workspace-title').focus();
  });
  $('resume-document').addEventListener('click', () => {
    showWorkspace(false);
    (svg ? $('fit') : sourceInput).focus();
  });
  $('open-file').addEventListener('click', () => $('file-picker').click());
  $('file-picker').addEventListener('change', async (event) => {
    const file = event.target.files[0];
    event.target.value = '';
    if (!file) return;
    try {
      if (!/\.pid$/i.test(file.name)) throw new Error('Choose a .pid diagram file.');
      const source = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true }).decode(await file.arrayBuffer());
      switchDocument(file.name, source, 'copy');
    } catch (error) {
      workspaceError(error.message);
    }
  });
  $('new-file').addEventListener('click', () => switchDocument('untitled.pid', '', 'copy'));
  $('sample-file').addEventListener('click', () => switchDocument('pump-and-control-valve.pid', EXAMPLE, 'copy'));
  $('linked-file').addEventListener('click', async () => {
    if (openDocuments.has(linkedId)) {
      activateDocument(linkedId);
      return;
    }
    try {
      switchDocument(fileName(linkedPath), await get('/source'), 'linked');
    } catch (error) {
      workspaceError(error.message);
    }
  });
  $('close-document').addEventListener('click', () => closeDocument());
  $('save-template').addEventListener('click', () => {
    $('template-name').value = filename.replace(/\.pid$/i, '');
    $('template-error').hidden = true;
    $('template-dialog').showModal();
    $('template-name').select();
  });
  $('template-form').addEventListener('submit', (event) => {
    event.preventDefault();
    const name = $('template-name').value.trim();
    if (!name || !canEdit()) return;
    try {
      library.store('template', { id: crypto.randomUUID(), name, source: draft });
      $('template-dialog').close();
      status('Template saved to this workspace.');
    } catch (error) {
      flagStorageProblem();
      formError('template-error', storageProblem || error.message);
    }
  });
  window.addEventListener('storage', () => { if (onHome) renderLibrary(); });
  $('inspector-toggle').addEventListener('click', () => {
    $('inspector').hidden = !$('inspector').hidden;
    if (fitMode) fitDiagram();
  });
  $('shortcuts').addEventListener('click', () => {
    const menu = $('shortcuts').closest('details');
    menu.open = false;
    menu.querySelector('summary').focus();
    $('shortcut-dialog').showModal();
  });
  $('save-copy').addEventListener('click', () => {
    $('copy-name').value = filename;
    $('copy-dialog').showModal();
    $('copy-name').select();
  });
  $('copy-form').addEventListener('submit', (event) => {
    event.preventDefault();
    const name = $('copy-name').value.trim().replace(/[\\/]/g, '-');
    if (!name) return;
    saveSourceCopy(/\.pid$/i.test(name) ? name : name + '.pid');
    $('copy-dialog').close();
  });
}

async function start() {
  bindControls();
  bindWorkspace();
  try {
    await init();
    catalog = JSON.parse(property_catalog());
    authoring = createAuthoring($, {
      canEdit, items: () => items, svg: () => svg, zoom: () => zoom, gridPoint,
      fit: () => { if (fitMode) fitDiagram(); }, commit: commitVisual, status,
    }, catalog);
    const meta = JSON.parse(await get('/meta'));
    linkedPath = meta.filename;
    settings = { strict: meta.strict, grid: meta.grid };
    for (const id of ['new-file', 'open-file', 'sample-file']) $(id).disabled = false;
    showWorkspace(true);
    if (linkedPath) switchDocument(fileName(linkedPath), await get('/source'), 'linked');
    const example = compileSource(EXAMPLE);
    if (example.ok) {
      const preview = $('welcome-preview');
      const url = URL.createObjectURL(new Blob([example.svg], { type: 'image/svg+xml;charset=utf-8' }));
      preview.addEventListener('load', () => URL.revokeObjectURL(url), { once: true });
      preview.src = url;
      preview.hidden = false;
    }
    window.setInterval(checkDisk, 1500);
  } catch (error) {
    workspaceError('Could not open the editor. ' + error.message);
    updateControls();
  }
}

void start();
