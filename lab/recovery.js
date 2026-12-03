// Begin writes in the edit handler so navigation cannot outrun an already-open database.
let connection;
let opening;

function forget(database) {
  if (connection !== database) return;
  connection = undefined;
  opening = undefined;
}

function storage() {
  opening ??= new Promise((resolve, reject) => {
    const request = indexedDB.open("iter-worldgen-studio", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("projects");
    request.onsuccess = () => {
      const database = request.result;
      connection = database;
      database.onversionchange = () => { database.close(); forget(database); };
      database.onclose = () => forget(database);
      resolve(database);
    };
    request.onerror = () => { opening = undefined; reject(request.error); };
  });
  return opening;
}

function transaction(mode, run, retry = true) {
  const database = connection;
  if (!database) return storage().then(() => transaction(mode, run, retry));
  try {
    return run(database.transaction("projects", mode));
  } catch (error) {
    // The browser can close the connection before dispatching its close event.
    if (error.name !== "InvalidStateError" || !retry) return Promise.reject(error);
    forget(database);
    return storage().then(() => transaction(mode, run, false));
  }
}

export function recover(scene) {
  return transaction("readonly", tx => new Promise((resolve, reject) => {
    const reading = tx.objectStore("projects").get(scene ? "scene/" + scene : "recovery");
    reading.onsuccess = () => resolve(reading.result);
    reading.onerror = () => reject(reading.error);
  }));
}

export function remember(project, scene) {
  return transaction("readwrite", tx => new Promise((resolve, reject) => {
    tx.objectStore("projects").put(project, scene ? "scene/" + scene : "recovery");
    tx.oncomplete = resolve;
    tx.onabort = tx.onerror = () => reject(tx.error);
    tx.commit?.();
  }));
}
