/**
 * Non-overlapping periodic LAN list scanner: one immediate scan, then a fixed
 * interval (30s for the Other-connections LAN list), manual refresh without
 * waiting, and complete stop/cleanup on view exit.
 */
export interface LanListScannerOptions {
  run: (isActive: () => boolean) => Promise<void> | void;
  intervalMs: number;
  /** Injectable timers for deterministic tests. */
  schedule?: (task: () => void, ms: number) => unknown;
  cancel?: (handle: unknown) => void;
}

export interface LanListScanner {
  refresh(): void;
  stop(): void;
  isScanning(): boolean;
}

export function startLanListScanner(options: LanListScannerOptions): LanListScanner {
  const schedule =
    options.schedule ??
    ((task: () => void, ms: number) =>
      globalThis.setInterval(task, ms) as unknown);
  const cancel =
    options.cancel ??
    ((handle: unknown) => {
      globalThis.clearInterval(handle as ReturnType<typeof setInterval>);
    });
  let stopped = false;
  let inFlight = false;
  let handle: unknown = null;

  const execute = async (): Promise<void> => {
    if (stopped || inFlight) return;
    inFlight = true;
    try {
      await options.run(() => !stopped);
    } catch {
      // Discovery is best-effort; the next round retries.
    } finally {
      inFlight = false;
    }
  };

  handle = schedule(() => {
    void execute();
  }, options.intervalMs);
  void execute();

  return {
    refresh(): void {
      if (stopped || inFlight) return;
      void execute();
    },
    stop(): void {
      if (stopped) return;
      stopped = true;
      if (handle !== null) cancel(handle);
      handle = null;
    },
    isScanning(): boolean {
      return inFlight;
    },
  };
}
