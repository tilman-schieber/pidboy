import { create_connection, insert_element, remove_element, rename_tag, set_property } from './pkg/pidc_wasm.js';

const namespace = 'http://www.w3.org/2000/svg';
const symbolGroups = [
  ['equipment', 'Equipment', 'E'],
  ['valve', 'Valves', 'V'],
  ['instrument', 'Instruments', 'I'],
  ['junction', 'Junctions', 'J'],
  ['note', 'Notes', 'N'],
];
const propertyLabels = {
  type: 'Type', class: 'Pipe class', label: 'Label', text: 'Note text',
  from: 'From', to: 'To', attach: 'Attached to', ports: 'Ports',
  size: 'Size in grid units', location: 'Location', state: 'Normal state',
  fail: 'Failure position', actuator: 'Actuator',
};
const propertyKeys = {
  equipment: ['type', 'label', 'ports', 'attach', 'size'],
  valve: ['type', 'label', 'ports', 'actuator', 'state', 'fail'],
  instrument: ['type', 'label', 'location', 'attach'],
  note: ['text'],
  line: ['class', 'label', 'from', 'to'],
  signal: ['type', 'label', 'from', 'to'],
  group: ['label'],
  area: ['label'],
};
const human = (value) => value.replaceAll('_', ' ').replace(/^./, (char) => char.toUpperCase());

export function createAuthoring(control, editor, catalog) {
  let tool;
  let wiringFrom;
  let activeProperty;
  let pendingDeletion;
  const canvas = control('canvas');

  const isWire = () => tool?.kind === 'wire';
  const nextId = (prefix) => {
    let count = 1;
    const items = editor.items();
    while (items.has(prefix + count)) count += 1;
    return prefix + count;
  };

  function endpoints(kind) {
    return [...editor.items().values()]
      .filter((item) => item.position && ['equipment', 'valve', 'instrument', 'junction'].includes(item.kind))
      .flatMap((item) => {
        const ports = item.ports.map((p) => ({
          id: item.id + '.' + p.name,
          x: p.x ?? item.position.x,
          y: p.y ?? item.position.y,
        }));
        if (kind === 'signal' || !ports.length) {
          if (kind === 'line' && item.kind === 'instrument') return [];
          ports.push({ id: item.id, x: item.position.x, y: item.position.y });
        }
        // Unoriented ports can share the center. Arrange their hit targets around it.
        const shared = new Map();
        for (const port of ports) {
          const key = port.x + ',' + port.y;
          const list = shared.get(key) ?? [];
          list.push(port);
          shared.set(key, list);
        }
        for (const group of shared.values()) {
          if (group.length < 2) continue;
          for (const [index, port] of group.entries()) {
            const angle = 2 * Math.PI * index / group.length;
            port.x += 13 * Math.cos(angle);
            port.y += 13 * Math.sin(angle);
          }
        }
        return ports;
      });
  }

  function paintTool() {
    const svg = editor.svg();
    svg?.querySelector('.wiring-handles')?.remove();
    control('wire').setAttribute('aria-pressed', isWire());
    control('wire-kind').hidden = !isWire();
    control('tool-hint').hidden = !tool;
    canvas.classList.toggle('placing', Boolean(tool && !isWire()));
    if (!tool) return;

    if (!isWire()) {
      control('tool-message').textContent = 'Click the canvas to place ' + tool.name + ', or press Enter to place it at the center.';
      return;
    }
    control('tool-message').textContent = wiringFrom
      ? 'From ' + wiringFrom + ' · choose the destination.'
      : 'Choose the starting port or symbol.';
    if (!svg) return;
    const layer = document.createElementNS(namespace, 'g');
    layer.classList.add('wiring-handles');
    for (const endpoint of endpoints(control('wire-kind').value)) {
      const handle = document.createElementNS(namespace, 'circle');
      handle.classList.add('wire-port');
      handle.classList.toggle('chosen', endpoint.id === wiringFrom);
      handle.dataset.endpoint = endpoint.id;
      handle.setAttribute('cx', endpoint.x);
      handle.setAttribute('cy', endpoint.y);
      handle.setAttribute('r', Math.min(11, Math.max(5, 5 / editor.zoom())));
      handle.setAttribute('tabindex', '0');
      handle.setAttribute('role', 'button');
      handle.setAttribute('aria-label', endpoint.id);
      handle.setAttribute('aria-pressed', endpoint.id === wiringFrom);
      const title = document.createElementNS(namespace, 'title');
      title.textContent = endpoint.id;
      handle.append(title);
      layer.append(handle);
    }
    svg.append(layer);
  }

  function renderSymbols() {
    const search = control('palette-search').value.toLowerCase().trim();
    const panel = control('symbols');
    const active = editor.canEdit();
    panel.replaceChildren();
    for (const [kind, category, prefix] of symbolGroups) {
      const types = catalog[kind]?.type ?? [''];
      const matches = types.map((type) => ({
        kind, prefix, type, name: type ? human(type) : human(kind),
      })).filter((symbol) => (symbol.name + ' ' + category).toLowerCase().includes(search));
      if (!matches.length) continue;
      const heading = document.createElement('h3');
      heading.textContent = category;
      panel.append(heading);
      for (const symbol of matches) {
        const button = document.createElement('button');
        button.type = 'button';
        button.textContent = symbol.name;
        button.dataset.symbol = symbol.type || symbol.kind;
        button.disabled = !active;
        button.setAttribute('aria-pressed', tool?.type === symbol.type && tool?.kind === symbol.kind);
        button.addEventListener('click', () => {
          tool = symbol;
          wiringFrom = undefined;
          paintTool();
          renderSymbols();
          canvas.focus({ preventScroll: true });
          canvas.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        });
        panel.append(button);
      }
    }
    if (!panel.children.length) panel.textContent = 'No symbols match.';
  }

  function showPalette(open = control('palette').hidden, focus = true) {
    control('palette').hidden = !open;
    control('palette-toggle').setAttribute('aria-expanded', open);
    if (open) {
      renderSymbols();
      if (focus) control('palette-search').focus();
    }
    editor.fit();
  }

  function cancel() {
    if (!tool) return false;
    tool = wiringFrom = undefined;
    paintTool();
    if (!control('palette').hidden) renderSymbols();
    return true;
  }

  function place(event) {
    const symbol = tool;
    const tag = nextId(symbol.prefix);
    const { x, y } = editor.gridPoint(event);
    const label = symbol.kind === 'note' ? 'Note' : tag;
    cancel();
    try {
      editor.commit((source) => insert_element(source, tag, symbol.kind, symbol.type, label, x, y), tag);
      editor.status('Placed ' + tag + '.');
    } catch (error) {
      editor.status(error.message);
    }
  }

  function wireEndpoint(endpoint) {
    if (!wiringFrom || wiringFrom === endpoint) {
      wiringFrom = wiringFrom === endpoint ? undefined : endpoint;
      paintTool();
      if (wiringFrom) {
        const next = [...(editor.svg()?.querySelectorAll('[data-endpoint]') ?? [])]
          .find((element) => element.dataset.endpoint !== wiringFrom);
        next?.focus({ preventScroll: true });
      }
      return;
    }
    const kind = control('wire-kind').value;
    const style = kind === 'signal' ? 'electrical' : 'process';
    const id = nextId(kind === 'signal' ? 'S' : 'L');
    try {
      editor.commit((source) => create_connection(source, id, kind, style, wiringFrom, endpoint), id);
      cancel();
      editor.status('Created ' + id + '.');
    } catch (error) {
      editor.status(error.message);
    }
  }

  function pointerDown(event) {
    if (!tool || event.button !== 0 || !editor.canEdit()) return false;
    event.preventDefault();
    if (isWire()) {
      const endpoint = event.target.closest('[data-endpoint]')?.dataset.endpoint;
      if (endpoint) wireEndpoint(endpoint);
    } else {
      place(event);
    }
    return true;
  }

  function keyDown(event) {
    if (event.key === 'Escape' && cancel()) {
      event.preventDefault();
      return true;
    }
    if (!tool || !['Enter', ' '].includes(event.key)) return false;
    const endpoint = event.target.closest('[data-endpoint]')?.dataset.endpoint;
    if (isWire() && endpoint && editor.canEdit()) {
      wireEndpoint(endpoint);
    } else if (!isWire() && event.target === canvas && event.key === 'Enter' && editor.canEdit()) {
      place();
    } else return false;
    event.preventDefault();
    return true;
  }

  function properties(item) {
    activeProperty = item;
    control('property-title').textContent = 'Properties · ' + item.id;
    control('property-error').hidden = true;
    const panel = control('property-fields');
    panel.replaceChildren();
    const keys = ['tag', ...(propertyKeys[item.kind] ?? [])];
    for (const key of keys) {
      const label = document.createElement('label');
      label.textContent = key === 'tag' ? 'Tag' : propertyLabels[key];
      const choices = catalog[item.kind]?.[key];
      const current = key === 'ports'
        ? item.ports.map((port) => port.name + (port.side ? ': ' + port.side : '')).join('\n')
        : (key === 'tag' ? item.id : item.properties[key] ?? '');
      const field = document.createElement(choices ? 'select' : (key === 'ports' || key === 'text' ? 'textarea' : 'input'));
      field.name = key;
      if (choices) {
        if (!['type', 'class'].includes(key) || !current) field.add(new Option('—', ''));
        for (const option of choices) field.add(new Option(human(option), option));
        if (current && !choices.includes(current)) field.add(new Option(current, current));
      }
      field.value = current;
      field.dataset.original = current;
      if (key === 'tag' || ['type', 'class', 'from'].includes(key) || (key === 'to' && item.kind === 'signal')) field.required = true;
      label.append(field);
      const helpText = {
        ports: 'One per line. Example: inlet: west',
        size: 'Example: 4, 2. Leave blank for the default size.',
        from: 'Use a tag or tag.port.',
        to: item.kind === 'line' ? 'Leave blank for an open-ended pipe.' : 'Use a tag or tag.port.',
      }[key];
      if (helpText) {
        const help = document.createElement('span');
        help.className = 'field-help';
        help.textContent = helpText;
        label.append(help);
      }
      panel.append(label);
    }
    control('property-dialog').showModal();
  }

  function remove(item) {
    pendingDeletion = item.id;
    control('delete-title').textContent = 'Delete ' + item.id + '?';
    const connected = [...editor.items().values()].some((other) =>
      other.ends?.fromId === item.id || other.ends?.toId === item.id);
    control('delete-message').textContent = (connected ? 'Connected pipes and signals will also be removed. ' : '')
      + 'You can undo this edit.';
    control('delete-dialog').showModal();
  }

  control('delete-form').addEventListener('submit', (event) => {
    event.preventDefault();
    control('delete-dialog').close();
    try {
      editor.commit((source) => remove_element(source, pendingDeletion), null);
    } catch (error) {
      editor.status(error.message);
    }
  });

  control('property-form').addEventListener('submit', (event) => {
    event.preventDefault();
    const fields = [...control('property-fields').querySelectorAll('[name]')];
    const id = fields.find((field) => field.name === 'tag').value.trim();
    try {
      editor.commit((source) => {
        for (const field of fields) {
          if (field.name !== 'tag' && field.value !== field.dataset.original) {
            source = set_property(source, activeProperty.id, field.name, field.value);
          }
        }
        return id === activeProperty.id ? source : rename_tag(source, activeProperty.id, id);
      }, id);
      control('property-dialog').close();
    } catch (error) {
      control('property-error').textContent = error.message;
      control('property-error').hidden = false;
    }
  });

  control('palette-toggle').addEventListener('click', () => showPalette());
  control('palette-close').addEventListener('click', () => {
    showPalette(false);
    control('palette-toggle').focus();
  });
  control('palette-search').addEventListener('input', renderSymbols);
  control('wire').addEventListener('click', () => {
    if (isWire()) {
      cancel();
      return;
    }
    tool = { kind: 'wire' };
    wiringFrom = undefined;
    paintTool();
    renderSymbols();
  });
  control('wire-kind').addEventListener('change', () => {
    wiringFrom = undefined;
    paintTool();
  });
  control('cancel-tool').addEventListener('click', () => {
    cancel();
    canvas.focus();
  });
  return { cancel, endpoints, keyDown, nextId, paintTool, pointerDown, properties, remove, renderSymbols, showPalette };
}
