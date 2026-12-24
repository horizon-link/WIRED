/**
 * Runs `work` one at a time. Calls made while it's running share a single run
 * right after, so a flood of calls doesn't pile up and the last one still counts.
 */
export function coalesce(work: () => Promise<void>, pause = 100): () => Promise<void> {
  let running: Promise<void> | null = null;
  let next: Promise<void> | null = null;
  const start = () => {
    const run = work().finally(() => {
      if (running === run) running = null;
    });
    running = run;
    return run;
  };
  return () => {
    if (!running) return start();
    next ??= running
      .catch(() => undefined)
      .then(() => new Promise<void>((done) => setTimeout(done, pause)))
      .then(() => {
        next = null;
        return start();
      });
    return next;
  };
}
