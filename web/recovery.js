'use strict';

// This store holds only manually saved project documents. Updating the current
// and previous slots and checking the writer's token share one transaction.
const recoveryStore = (() => {
  async function transact(mode, update) {
    const db = await new Promise((resolve, reject) => {
      const request = indexedDB.open('morpheus-recovery', 1);
      request.onupgradeneeded = () => request.result.createObjectStore('project');
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => reject(request.error);
      request.onblocked = () => reject(Error('Recovery storage is busy in another tab.'));
    });
    try {
      return await new Promise((resolve, reject) => {
        const tx = db.transaction('project', mode);
        const store = tx.objectStore('project');
        const read = store.get('slots');
        let result, failure;
        tx.oncomplete = () => resolve(result);
        tx.onabort = () => reject(failure || tx.error || Error('Recovery save was interrupted.'));
        read.onsuccess = () => {
          try {
            result = update(read.result, store);
          } catch (err) {
            failure = err;
            tx.abort();
          }
        };
      });
    } finally {
      db.close();
    }
  }

  function assertWriter(record, token) {
    if ((record?.token ?? null) !== token) {
      throw Error('Another tab changed the recovery points. Refresh the recovery list first.');
    }
  }

  return {
    read: () => transact('readonly', record => record),
    save: (text, token, preservePrevious) => transact('readwrite', (record, store) => {
      assertWriter(record, token);
      const next = {
        token: crypto.randomUUID(), current: text,
        previous: (preservePrevious ? record?.previous : record?.current) || null
      };
      store.put(next, 'slots');
      return next;
    }),
    clear: token => transact('readwrite', (record, store) => {
      assertWriter(record, token);
      store.delete('slots');
      return undefined;
    })
  };
})();
