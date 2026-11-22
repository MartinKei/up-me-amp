// up-me-amp: tell Herdr which Amp thread this pane shows (opt-in; copy this file to
// ~/.config/amp/plugins/ to use it). It reports the active thread of this Amp TUI as the
// Herdr pane token `amp_thread`, with a short TTL, and clears it when no thread is active.
// up-me-amp then offers "Find in Herdr" for that thread and focuses this pane.
//
// It runs only in a local Amp inside a Herdr pane (HERDR_PANE_ID). It only runs
// `herdr pane report-metadata` for its own pane: no other command, no network call. It never
// reads or sends terminal text, and it prints nothing.

export const description =
  "up-me-amp: reports the active Amp thread of this Herdr pane to Herdr (short-lived token), for Find in Herdr.";

const SOURCE = "up-me-amp";
const TOKEN = "amp_thread";
const TTL_MS = 60000; // a stale token expires at most 1 minute after Amp stops
const REFRESH_MS = 20000;
const THREAD_ID = /^T-[0-9a-fA-F-]{1,64}$/;

export default function (amp) {
  const pane = process.env.HERDR_PANE_ID;
  if (!pane || amp.system?.executor?.kind !== "local") return;
  // Herdr may name its own binary; every value below is one shell argument (interpolated).
  const herdr = process.env.HERDR_BIN_PATH || "herdr";
  let thread = null;
  let running = false;
  let dirty = false;

  const publish = async (id) => {
    try {
      if (id) {
        await amp.$`${herdr} pane report-metadata ${pane} --source ${SOURCE} --token ${`${TOKEN}=${id}`} --ttl-ms ${TTL_MS}`;
      } else {
        await amp.$`${herdr} pane report-metadata ${pane} --source ${SOURCE} --clear-token ${TOKEN}`;
      }
    } catch {
      // Herdr is not reachable: up-me-amp then shows no Find in Herdr.
    }
  };

  // One report at a time, always of the latest state: a change during a report marks the
  // state dirty, and the loop then reports once more. Reports never overlap or reorder.
  const flush = async () => {
    if (running) {
      dirty = true;
      return;
    }
    running = true;
    try {
      do {
        dirty = false;
        await publish(thread);
      } while (dirty);
    } finally {
      running = false;
    }
  };

  const update = (active) => {
    const id = active?.id;
    thread = typeof id === "string" && THREAD_ID.test(id) ? id : null;
    void flush();
  };

  // subscribe() promises only later values: start from the current thread (also after a
  // plugin reload with a thread already selected).
  update(amp.activeThread.current);
  amp.activeThread.subscribe(update);
  setInterval(() => {
    if (thread) void flush();
  }, REFRESH_MS);
}
