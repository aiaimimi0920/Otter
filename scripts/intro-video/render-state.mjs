// Restore omitted timeline properties to the original SVG, independent of seek history.
export function createStateRenderer(getNode) {
  const known = new Map();
  return (state) => {
    for (const [id, attrs] of Object.entries(state)) {
      if (!known.has(id)) {
        known.set(id, { node: getNode(id), defaults: new Map(), applied: new Map() });
      }
      const { node, defaults } = known.get(id);
      for (const name of Object.keys(attrs)) {
        if (!defaults.has(name)) {
          defaults.set(name, name === "text" ? node.textContent : node.getAttribute(name));
        }
      }
    }
    for (const [id, { node, defaults, applied }] of known) {
      const attrs = state[id] ?? {};
      for (const [name, original] of defaults) {
        const value = Object.hasOwn(attrs, name) ? String(attrs[name]) : original;
        if (applied.has(name) && applied.get(name) === value) continue;
        if (name === "text") node.textContent = value;
        else if (value === null) node.removeAttribute(name);
        else node.setAttribute(name, value);
        applied.set(name, value);
      }
    }
  };
}
