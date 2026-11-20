// Mount control for the Graph tab. It loads nothing by itself: app.js passes the loader
// of the renderer module, so the renderer loads only on the first Graph tab open.
//
// The module load is asynchronous. While it is pending, the user can leave the tab or a
// new snapshot can arrive. So after each await the controller checks the current view
// and snapshot again: it mounts only into a current Graph tab, with the latest snapshot.

const keyOf = (s) => JSON.stringify([s.threads, s.links]);

export function createGraphController({ load, host, view, snapshot, onSelect, onOpen, onError }) {
  let mounted = null;
  let mountedKey = "";
  let pending = null;
  const wanted = () => view() === "graph" && Boolean(snapshot()) && !snapshot().error;

  function unmount() {
    mounted?.kill();
    mounted = null;
    mountedKey = "";
  }

  function render() {
    if (!wanted()) return unmount();
    if (mounted) {
      const key = keyOf(snapshot());
      if (key !== mountedKey) {
        mountedKey = key;
        mounted.update(snapshot());
      }
      return undefined;
    }
    pending ??= (async () => {
      try {
        const graph = await load();
        if (!wanted() || mounted) return; // the tab changed while the module loaded
        const latest = snapshot();
        mounted = graph.mountGraph(host(), latest, { onSelect, onOpen });
        mountedKey = keyOf(latest);
      } catch (e) {
        onError(e);
      } finally {
        pending = null;
      }
    })();
    return pending;
  }

  return { render, unmount, mounted: () => mounted !== null };
}
