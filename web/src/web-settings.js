const persistedValues = [];
// Compare lists by content without serializing unchanged scalar drafts.
function persistSnapshot(value) {
  return Array.isArray(value) ? JSON.stringify(value) : value;
}
/*settings{*/function fitsSetting(text) {
  return text.length <= 16384 && new TextEncoder().encode(text).length <= 16384;
}/*}else{*//*}settings*/
function persistHydrate(index, initial) {
  const row = PERSIST_SLOTS.find(r => r[0] === index);
  if (!row) return initial;
  const [, key, decode] = row;
  let value = initial;
  try {
    const storage = /*window{*/row[4] ? globalThis.sessionStorage : /*}else{*//*}window*/globalThis.localStorage;
    const current = storage.getItem(key);
    /*settings{*/const stable = key.startsWith('exact:settings:');
    function decoded(raw, path, legacy = false) {
      if (raw === null || (stable && !legacy && !fitsSetting(raw))) return undefined;
      try {
        let item = JSON.parse(raw);
        /*legacy{*/for (const field of path) {
          if (item === null || typeof item !== 'object' || !Object.hasOwn(item, field)) return undefined;
          item = item[field];
        }/*}else{*//*}legacy*/
        const result = decode(item);
        if (result === undefined) return undefined;
        /*legacy{*/if (legacy && !fitsSetting(JSON.stringify(result))) return undefined;/*}else{*//*}legacy*/
        return result;
      } catch { return undefined; }
    }
    if (current !== null) {
      const choice = decoded(current, []);
      if (choice !== undefined) value = choice;
    } else if (stable) {
      let imported = decoded(storage.getItem(key + ':import'), []);
      /*legacy{*/if (imported === undefined) {
        for (const [source, path] of row[3]) {
          const candidate = decoded(storage.getItem(source), path, true);
          if (candidate === undefined) continue;
          imported = candidate;
          // A choice made concurrently by another page always owns the primary key.
          try { storage.setItem(key + ':import', JSON.stringify(candidate)); } catch {}
          break;
        }
      }/*}else{*//*}legacy*/
      if (imported !== undefined) value = imported;
    }
    /*}else{*/
    if (current !== null) {
      const choice = decode(JSON.parse(current));
      if (choice !== undefined) value = choice;
    }
    /*}settings*/
  } catch {}
  persistedValues[index] = persistSnapshot(value);
  return value;
}
function persistSave() {
  const values = read();
  for (const [index, key/*window{*/, , , perWindow/*}else{*//*}window*/] of PERSIST_SLOTS) {
    try {
      const value = values[index];
      const next = persistSnapshot(value);
      if (next === undefined || persistedValues[index] === next) continue;
      const json = Array.isArray(value) ? next : JSON.stringify(value);
      if (/*settings{*/key.startsWith('exact:settings:') ? !fitsSetting(json) : /*}else{*//*}settings*/json.length > 65536) continue;
      /*window{*/(perWindow ? globalThis.sessionStorage : globalThis.localStorage)/*}else{*/globalThis.localStorage/*}window*/.setItem(key, json);
      // A refused write must still be eligible on the next accepted turn.
      persistedValues[index] = next;
    } catch {}
  }
}
