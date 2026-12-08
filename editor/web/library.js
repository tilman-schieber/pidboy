const prefix = 'pidboy:workspace:1:';
const key = (kind, id) => prefix + kind + ':' + id;

export function entries(kind) {
  const section = prefix + kind + ':';
  return Object.keys(localStorage)
    .filter((name) => name.startsWith(section))
    .flatMap((name) => {
      try {
        const entry = JSON.parse(localStorage.getItem(name));
        return entry?.id && typeof entry.name === 'string' && typeof entry.source === 'string' ? [entry] : [];
      } catch {
        return [];
      }
    })
    .sort((a, b) => b.updated - a.updated);
}

export function store(kind, entry, expectedVersion = undefined) {
  const itemKey = key(kind, entry.id);
  if (expectedVersion !== undefined) {
    const current = JSON.parse(localStorage.getItem(itemKey));
    if ((current?.version ?? null) !== expectedVersion) return null;
  }
  const saved = { ...entry, version: crypto.randomUUID(), updated: Date.now() };
  localStorage.setItem(itemKey, JSON.stringify(saved));
  return saved;
}

export function forget(kind, id) {
  localStorage.removeItem(key(kind, id));
}

export function linkedExport(path, options) {
  const itemKey = key('export', path);
  if (options) localStorage.setItem(itemKey, JSON.stringify(options));
  else return JSON.parse(localStorage.getItem(itemKey)) ?? {};
}
